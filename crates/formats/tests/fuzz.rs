//! Seeded mutation fuzzing of every importer (`docs/development/testing.md`).
//!
//! Valid inputs (the committed fixtures and files built here) are mutated with a small
//! deterministic PRNG: bit flips, truncation, extension, duplicated and swapped ranges, hostile
//! length fields and, for text, huge numbers. For each input an importer must not panic, must not
//! hang, must not ask the allocator for an absurd block, and must say why when it fails.
//!
//! `LOGICA_FUZZ_ITERATIONS` sets the iterations per importer (default 300, fast enough for CI),
//! `LOGICA_FUZZ_SECONDS` runs for that long instead, `LOGICA_FUZZ_SEED` is the first seed
//! (default 1). A failure prints `seed=<n> importer=<name>`; replay it with
//! `LOGICA_FUZZ_SEED=<n> LOGICA_FUZZ_ITERATIONS=1` and add `LOGICA_FUZZ_DUMP=<dir>` to write the
//! input there. A soak: `LOGICA_FUZZ_SECONDS=14400 cargo test --release -p logica-formats --test fuzz`.

// The tracking allocator below is the one unsafe item: it forwards to `System`.
#![allow(clippy::cast_possible_truncation, unsafe_code)]

use std::alloc::{GlobalAlloc, Layout, System};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use logica_core::io::MemFile;
use logica_formats::zip::ZipArchive;
use logica_formats::{self as import, ImportError, Imported, StoreTarget};

/// Largest single allocation a case may ask for. Inputs here are a few kilobytes.
const MAX_ALLOC: usize = 256 << 20;
/// A case slower than this is a hang.
const MAX_CASE: Duration = Duration::from_secs(30);

thread_local! {
    /// The largest block this thread has asked for since the last reset (const-initialised, so it never allocates).
    static BIGGEST: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

fn note(n: usize) {
    let _ = BIGGEST.try_with(|b| b.set(b.get().max(n)));
}

struct Tracking;
// SAFETY: forwards every call to the system allocator and only records sizes.
unsafe impl GlobalAlloc for Tracking {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        note(l.size());
        unsafe { System.alloc(l) }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        unsafe { System.dealloc(p, l) }
    }
    unsafe fn alloc_zeroed(&self, l: Layout) -> *mut u8 {
        note(l.size());
        unsafe { System.alloc_zeroed(l) }
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, n: usize) -> *mut u8 {
        note(n);
        unsafe { System.realloc(p, l, n) }
    }
}
#[global_allocator]
static ALLOC: Tracking = Tracking;

/// SplitMix64.
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    fn below(&mut self, n: usize) -> usize {
        if n == 0 { 0 } else { (self.next() % n as u64) as usize }
    }
}

const HOSTILE: [u64; 12] = [
    0,
    1,
    0xFF,
    0xFFFF,
    0x7FFF_FFFF,
    0x8000_0000,
    0xFFFF_FFFF,
    0x1_0000_0000,
    1 << 40,
    1 << 62,
    u64::MAX,
    0x7FFF,
];

fn mutate(rng: &mut Rng, base: &[u8], text: bool) -> Vec<u8> {
    let mut b = base.to_vec();
    for _ in 0..1 + rng.below(4) {
        let len = b.len();
        match rng.below(if text { 9 } else { 8 }) {
            0 if len > 0 => {
                let i = rng.below(len);
                b[i] ^= 1 << rng.below(8);
            }
            1 if len > 0 => {
                let i = rng.below(len);
                b[i] = rng.next() as u8;
            }
            2 => b.truncate(rng.below(len + 1)),
            3 => {
                for _ in 0..1 + rng.below(64) {
                    b.push(rng.next() as u8);
                }
            }
            4 if len > 1 => {
                let (s, n) = (rng.below(len), 1 + rng.below(64));
                let end = (s + n).min(len);
                let chunk = b[s..end].to_vec();
                let at = rng.below(len);
                b.splice(at..at, chunk);
            }
            5 if len > 4 => {
                let n = 1 + rng.below(16.min(len / 2));
                let (x, y) = (rng.below(len - n), rng.below(len - n));
                for k in 0..n {
                    b.swap(x + k, y + k);
                }
            }
            6 | 7 if len >= 8 => {
                // A hostile length field: 1, 2, 4 or 8 bytes of an interesting value.
                let w = [1usize, 2, 4, 8][rng.below(4)];
                let at = rng.below(len - w + 1);
                let mut v = HOSTILE[rng.below(HOSTILE.len())];
                if rng.below(3) == 0 {
                    v = v.wrapping_add(rng.below(3) as u64).wrapping_sub(1);
                }
                b[at..at + w].copy_from_slice(&v.to_le_bytes()[..w]);
            }
            8 => {
                // Text: replace a digit run with a huge number.
                if let Some(start) =
                    (0..len).map(|k| (k + rng.below(len)) % len).find(|&i| b[i].is_ascii_digit())
                {
                    let mut end = start;
                    while end < len && b[end].is_ascii_digit() {
                        end += 1;
                    }
                    let huge: &[&str] = &[
                        "99999999999999999999999",
                        "4294967296",
                        "-1",
                        "0",
                        "1e308",
                        "18446744073709551615",
                    ];
                    let h = huge[rng.below(huge.len())];
                    b.splice(start..end, h.bytes());
                }
            }
            _ => {}
        }
    }
    b
}

type Importer = fn(
    &dyn logica_core::io::RandomAccess,
    &str,
    &StoreTarget,
    import::Progress<'_>,
) -> Result<Imported, ImportError>;

fn fixtures() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures")
}

fn files_in(dir: &str, ext: &str) -> Vec<Vec<u8>> {
    let mut names: Vec<_> = std::fs::read_dir(fixtures().join(dir))
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == ext))
        .collect();
    names.sort();
    names.iter().map(|p| std::fs::read(p).unwrap()).collect()
}

fn crc(data: &[u8]) -> u32 {
    crc32fast::hash(data)
}

/// A ZIP with stored or deflated entries, built here.
fn zip(entries: &[(&str, &[u8])], deflate: bool) -> Vec<u8> {
    let (mut out, mut dir) = (Vec::new(), Vec::new());
    for (name, data) in entries {
        let (method, body) = if deflate {
            (8u16, miniz_oxide::deflate::compress_to_vec(data, 6))
        } else {
            (0u16, data.to_vec())
        };
        let at = out.len() as u32;
        let mut h = vec![0x50, 0x4b, 3, 4, 20, 0, 0, 0];
        h.extend_from_slice(&method.to_le_bytes());
        h.extend_from_slice(&[0; 4]);
        h.extend_from_slice(&crc(data).to_le_bytes());
        h.extend_from_slice(&(body.len() as u32).to_le_bytes());
        h.extend_from_slice(&(data.len() as u32).to_le_bytes());
        h.extend_from_slice(&(name.len() as u16).to_le_bytes());
        h.extend_from_slice(&[0, 0]);
        h.extend_from_slice(name.as_bytes());
        out.extend_from_slice(&h);
        out.extend_from_slice(&body);
        let mut c = vec![0x50, 0x4b, 1, 2, 20, 0, 20, 0, 0, 0];
        c.extend_from_slice(&method.to_le_bytes());
        c.extend_from_slice(&[0; 4]);
        c.extend_from_slice(&crc(data).to_le_bytes());
        c.extend_from_slice(&(body.len() as u32).to_le_bytes());
        c.extend_from_slice(&(data.len() as u32).to_le_bytes());
        c.extend_from_slice(&(name.len() as u16).to_le_bytes());
        c.extend_from_slice(&[0; 12]);
        c.extend_from_slice(&at.to_le_bytes());
        c.extend_from_slice(name.as_bytes());
        dir.extend_from_slice(&c);
    }
    let dir_at = out.len() as u32;
    out.extend_from_slice(&dir);
    out.extend_from_slice(&[0x50, 0x4b, 5, 6, 0, 0, 0, 0]);
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    out.extend_from_slice(&(dir.len() as u32).to_le_bytes());
    out.extend_from_slice(&dir_at.to_le_bytes());
    out.extend_from_slice(&[0, 0]);
    out
}

fn sr_seeds() -> Vec<Vec<u8>> {
    let meta = "[global]\nsigrok version=0.5.2\n[device 1]\ncapturefile=logic-1\ntotal probes=3\nsamplerate=1 MHz\nprobe1=A\nprobe2=B\nprobe3=C\nunitsize=1\n";
    let data: Vec<u8> = (0..300u32).map(|i| (i / 7) as u8).collect();
    let mut v = vec![zip(&[("version", b"2"), ("metadata", meta.as_bytes()), ("logic-1-1", &data)], false)];
    v.push(zip(&[("version", b"2"), ("metadata", meta.as_bytes()), ("logic-1-1", &data)], true));
    v.extend(files_in("formats/sr", "sr"));
    v
}

fn demo_seeds() -> Vec<Vec<u8>> {
    // Only the committed samples; the FNIRSI example files are local-only and never used here.
    files_in("captures", "demo")
}

fn vcd_seeds() -> Vec<Vec<u8>> {
    let mut v = files_in("formats/vcd", "vcd");
    v.push(
        b"$date today $end\n$timescale 1 ns $end\n$scope module top $end\n$var wire 1 ! clk $end\n$var wire 8 \" bus [7:0] $end\n$var real 1 # r $end\n$upscope $end\n$enddefinitions $end\n#0\n0!\nb00000000 \"\nr1.5 #\n#10\n1!\nb1010x1zz \"\n#20\n0!\nx\"\n#35\n$dumpvars\n1!\n$end\n"
            .to_vec(),
    );
    v
}

fn zip_seeds() -> Vec<Vec<u8>> {
    let big: Vec<u8> = (0..2000u32).map(|i| (i % 13) as u8).collect();
    vec![
        zip(&[("a.txt", b"hello"), ("dir/b.bin", &big)], false),
        zip(&[("a.txt", b"hello hello hello hello"), ("b.bin", &big)], true),
    ]
}

fn run_zip(bytes: Vec<u8>) -> Result<(), ImportError> {
    let file = MemFile::from_bytes(bytes);
    let z = ZipArchive::open(&file, "a test archive")?;
    let names: Vec<String> = z.names().map(str::to_string).collect();
    let mut last = Ok(());
    for n in names {
        if let Err(e) = z.read(&n, 1 << 20) {
            last = Err(e);
        }
        if let Err(e) = z.read_text(&n) {
            last = Err(e);
        }
    }
    last
}

fn run_importer(f: Importer, bytes: Vec<u8>) -> Result<(), ImportError> {
    let file = MemFile::from_bytes(bytes);
    f(&file, "t", &StoreTarget::memory(), &mut |_, _| {}).map(|_| ())
}

/// The seed of the case under way, for the watchdog.
fn env_u64(name: &str, default: u64) -> u64 {
    std::env::var(name).ok().and_then(|v| v.parse().ok()).unwrap_or(default)
}

fn fuzz(name: &str, seeds: &[Vec<u8>], text: bool, run: &dyn Fn(Vec<u8>) -> Result<(), ImportError>) {
    assert!(!seeds.is_empty(), "{name}: no seed inputs");
    // The unmutated inputs must import.
    for (i, s) in seeds.iter().enumerate() {
        if let Err(e) = run(s.clone()) {
            panic!("{name}: valid seed input {i} failed: {e}");
        }
    }
    let iterations = env_u64("LOGICA_FUZZ_ITERATIONS", 300);
    let first = env_u64("LOGICA_FUZZ_SEED", 1);
    let (mut ok, mut failed) = (0u64, 0u64);
    let (case_seed, done) = (Arc::new(AtomicU64::new(u64::MAX)), Arc::new(AtomicBool::new(false)));
    watchdog(case_seed.clone(), done.clone());
    let deadline = std::env::var("LOGICA_FUZZ_SECONDS")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .map(|s| Instant::now() + Duration::from_secs(s));
    let mut ran = 0u64;
    for seed in first..first.saturating_add(if deadline.is_some() { u64::MAX / 2 } else { iterations }) {
        if deadline.is_some_and(|d| Instant::now() >= d) {
            break;
        }
        ran += 1;
        let mut rng = Rng(seed ^ (name.len() as u64) << 56);
        let base = &seeds[rng.below(seeds.len())];
        let input = mutate(&mut rng, base, text);
        if let Ok(dir) = std::env::var("LOGICA_FUZZ_DUMP") {
            let _ = std::fs::write(format!("{dir}/{name}-{seed}.bin"), &input);
        }
        BIGGEST.with(|b| b.set(0));
        case_seed.store(seed, Ordering::Relaxed);
        let t = Instant::now();
        let res = catch_unwind(AssertUnwindSafe(|| run(input.clone())));
        let (took, biggest) = (t.elapsed(), BIGGEST.with(std::cell::Cell::get));
        let replay = format!(
            "seed={seed} importer={name} (replay: LOGICA_FUZZ_SEED={seed} LOGICA_FUZZ_ITERATIONS=1; {} input bytes)",
            input.len()
        );
        match res {
            Err(_) => panic!("{replay}: the importer panicked"),
            Ok(r) => {
                assert!(took < MAX_CASE, "{replay}: took {took:?}");
                assert!(biggest < MAX_ALLOC, "{replay}: asked for one allocation of {biggest} bytes");
                match r {
                    Ok(()) => ok += 1,
                    Err(e) => {
                        assert!(!e.to_string().trim().is_empty(), "{replay}: error without a reason");
                        failed += 1;
                    }
                }
            }
        }
    }
    done.store(true, Ordering::Relaxed);
    let _ = std::io::Write::write_all(
        &mut std::io::stderr(),
        format!("fuzz {name}: {ran} iterations from seed {first}, {ok} imported, {failed} refused\n")
            .as_bytes(),
    );
}

/// Aborts, naming the seed, when one case runs far past `MAX_CASE` (a hang cannot be caught).
fn watchdog(seed: Arc<AtomicU64>, done: Arc<AtomicBool>) {
    std::thread::spawn(move || {
        let mut last = (u64::MAX, Instant::now());
        while !done.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(500));
            let s = seed.load(Ordering::Relaxed);
            if s != last.0 {
                last = (s, Instant::now());
            } else if last.1.elapsed() > MAX_CASE * 2 {
                let _ = std::io::Write::write_all(
                    &mut std::io::stderr(),
                    format!("HANG: seed={s}: one case ran for over {:?}\n", MAX_CASE * 2).as_bytes(),
                );
                std::process::abort();
            }
        }
    });
}

macro_rules! target {
    ($test:ident, $name:expr, $seeds:expr, $text:expr, $run:expr) => {
        #[test]
        fn $test() {
            fuzz($name, &$seeds, $text, &$run);
        }
    };
}

target!(fuzz_zip, "zip", zip_seeds(), false, |b| { run_zip(b) });
target!(fuzz_sr, "sr", sr_seeds(), false, |b| run_importer(import::sr::import, b));
target!(fuzz_demo, "demo", demo_seeds(), false, |b| run_importer(import::demo::import, b));
target!(fuzz_vcd, "vcd", vcd_seeds(), true, |b| run_importer(import::vcd::import, b));
