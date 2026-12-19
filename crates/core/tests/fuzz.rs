//! Seeded mutation fuzzing of `.lacap` reading (`docs/development/testing.md`); the sibling of the
//! importer fuzz in `crates/formats/tests/fuzz.rs`.
//!
//! Valid files are built here (one save, several saves, a quiet channel, a busy one, and format 1.1 files with
//! run records), then mutated with a small deterministic PRNG: bit flips, truncation as after an interrupted
//! save, extension, duplicated and swapped ranges, hostile length fields, huge numbers in the JSON index, and
//! run records and record counts changed behind a right checksum. Opening a file, reading every
//! channel of what opened and saving it again must not panic, must not hang, must not ask the allocator for an
//! absurd block, and must say why when it fails.
//!
//! `LOGICA_FUZZ_ITERATIONS` sets the iterations (default 300, fast enough for CI), `LOGICA_FUZZ_SECONDS` runs
//! for that long instead, `LOGICA_FUZZ_SEED` is the first seed (default 1). A failure prints `seed=<n>`;
//! replay it with `LOGICA_FUZZ_SEED=<n> LOGICA_FUZZ_ITERATIONS=1` and add `LOGICA_FUZZ_DUMP=<dir>` to write the
//! input there. A soak: `LOGICA_FUZZ_SECONDS=600 cargo test --release -p logica-core --test fuzz`.

// The tracking allocator below is the one unsafe item: it forwards to `System`.
#![allow(clippy::cast_possible_truncation, unsafe_code)]

mod common;

use std::alloc::{GlobalAlloc, Layout, System};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use common::{C, Model, mixed_model};
use logica_core::Level;
use logica_core::capture::{CaptureMeta, CaptureState, ChannelInfo, Source, SourceKind};
use logica_core::io::MemFile;
use logica_core::lacap::{self, LacapError};

/// Largest single allocation a case may ask for. Inputs here are a few hundred kilobytes.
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

fn mutate(rng: &mut Rng, base: &[u8]) -> Vec<u8> {
    let mut b = base.to_vec();
    for _ in 0..1 + rng.below(4) {
        let len = b.len();
        match rng.below(10) {
            0 if len > 0 => {
                let i = rng.below(len);
                b[i] ^= 1 << rng.below(8);
            }
            1 if len > 0 => {
                let i = rng.below(len);
                b[i] = rng.next() as u8;
            }
            // Truncation, as after an interrupted save: mostly near the end, where a save is appended.
            2 => {
                let cut =
                    if rng.below(2) == 0 { len.saturating_sub(rng.below(400)) } else { rng.below(len + 1) };
                b.truncate(cut);
            }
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
            // Two larger ranges swapped (a table where a blob was, an index where a table was).
            6 if len > 64 => {
                let n = 1 + rng.below((len / 4).min(4096));
                let (x, y) = (rng.below(len - n), rng.below(len - n));
                let (lo, hi) = (x.min(y), x.max(y));
                if lo + n <= hi {
                    let a = b[lo..lo + n].to_vec();
                    let c = b[hi..hi + n].to_vec();
                    b[lo..lo + n].copy_from_slice(&c);
                    b[hi..hi + n].copy_from_slice(&a);
                }
            }
            // A hostile length field: 1, 2, 4 or 8 bytes of an interesting value.
            7 | 8 if len >= 8 => {
                let w = [1usize, 2, 4, 8][rng.below(4)];
                let at = rng.below(len - w + 1);
                let mut v = HOSTILE[rng.below(HOSTILE.len())];
                if rng.below(3) == 0 {
                    v = v.wrapping_add(rng.below(3) as u64).wrapping_sub(1);
                }
                b[at..at + w].copy_from_slice(&v.to_le_bytes()[..w]);
            }
            // The JSON index: replace a digit run with a huge number.
            9 if len > 0 => {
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
                        "18446744073709551615",
                        "4611686018427387904",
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

/// Changes a few bytes of `b` in place: flips, random bytes and hostile values of 1 to 8 bytes.
fn scribble(rng: &mut Rng, b: &mut [u8]) {
    for _ in 0..1 + rng.below(4) {
        let len = b.len();
        if len == 0 {
            return;
        }
        match rng.below(3) {
            0 => b[rng.below(len)] ^= 1 << rng.below(8),
            1 => b[rng.below(len)] = rng.next() as u8,
            _ => {
                let w = [1usize, 2, 4, 8][rng.below(4)].min(len);
                let at = rng.below(len - w + 1);
                let v = HOSTILE[rng.below(HOSTILE.len())];
                b[at..at + w].copy_from_slice(&v.to_le_bytes()[..w]);
            }
        }
    }
}

fn u64_le(b: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(b[at..at + 8].try_into().unwrap())
}

/// Puts the CRC of the blob at `[at, at + len)` right again after its payload was changed.
fn fix_blob_crc(file: &mut [u8], at: usize, len: usize) {
    let crc = crc32fast::hash(&file[at + 16..at + len - 4]);
    file[at + len - 4..at + len].copy_from_slice(&crc.to_le_bytes());
}

/// A mutation that keeps every checksum right, so that the damage reaches the code behind the checks: the
/// index (re-packed and re-sealed), a channel table, or a chunk (both with their CRC recomputed). `base` must
/// end with a footer, as every seed does.
fn reseal(rng: &mut Rng, base: &[u8]) -> Vec<u8> {
    let mut f = base.to_vec();
    let end = f.len();
    let foot = end - 32;
    let (index_at, index_len) = (u64_le(&f, foot) as usize, u64_le(&f, foot + 8) as usize);
    let json = miniz_oxide::inflate::decompress_to_vec(&f[index_at..index_at + index_len]).unwrap();
    let tables: Vec<[u64; 2]> = serde_json::from_slice::<serde_json::Value>(&json).unwrap()["tables"]
        .as_array()
        .map_or(vec![], |t| t.iter().map(|p| [p[0].as_u64().unwrap(), p[1].as_u64().unwrap()]).collect());
    match rng.below(4) {
        0 => {
            let mut j = json;
            if rng.below(2) == 0 {
                // A number in the index becomes a hostile one.
                let text = String::from_utf8(j).unwrap();
                let digits: Vec<usize> =
                    text.bytes().enumerate().filter(|(_, c)| c.is_ascii_digit()).map(|(i, _)| i).collect();
                let at = digits[rng.below(digits.len())];
                let (mut a, mut z) = (at, at);
                while a > 0 && text.as_bytes()[a - 1].is_ascii_digit() {
                    a -= 1;
                }
                while z < text.len() && text.as_bytes()[z].is_ascii_digit() {
                    z += 1;
                }
                let v = HOSTILE[rng.below(HOSTILE.len())];
                j = format!("{}{}{}", &text[..a], v, &text[z..]).into_bytes();
            } else {
                scribble(rng, &mut j);
            }
            let packed = miniz_oxide::deflate::compress_to_vec(&j, 6);
            let mut footer = f[foot..].to_vec();
            footer[0..8].copy_from_slice(&(index_at as u64).to_le_bytes());
            footer[8..16].copy_from_slice(&(packed.len() as u64).to_le_bytes());
            footer[16..20].copy_from_slice(&crc32fast::hash(&packed).to_le_bytes());
            f.truncate(index_at);
            f.extend_from_slice(&packed);
            f.extend_from_slice(&footer);
        }
        1 if !tables.is_empty() => {
            let [at, len] = tables[rng.below(tables.len())];
            let (at, len) = (at as usize, len as usize);
            scribble(rng, &mut f[at + 16..at + len - 4]);
            fix_blob_crc(&mut f, at, len);
        }
        2 if !tables.is_empty() => {
            // A record of a channel table, run records first: its count, kind, levels, or the table's
            // record count.
            let [at, len] = tables[rng.below(tables.len())];
            let (at, len) = (at as usize, len as usize);
            let (chunks, records, rec) = table_shape(&f, at);
            let runs: Vec<usize> = (0..records).filter(|&k| f[at + 32 + k * rec] == 3).collect();
            let k = if runs.is_empty() || rng.below(4) == 0 {
                rng.below(records.max(1))
            } else {
                runs[rng.below(runs.len())]
            };
            let r = at + 32 + k * rec;
            if r + 40 > at + len - 4 {
                return f;
            }
            match rng.below(5) {
                0 => {
                    let n = u64_le(&f, r + 8);
                    let v = match rng.below(4) {
                        0 => n.wrapping_add(1),
                        1 => n.wrapping_sub(1),
                        2 => u64::from(chunks) - k as u64,
                        _ => HOSTILE[rng.below(HOSTILE.len())],
                    };
                    f[r + 8..r + 16].copy_from_slice(&v.to_le_bytes());
                }
                1 => f[r] = [0, 1, 2, 3, 4][rng.below(5)],
                2 => f[r + 1 + rng.below(2)] = rng.below(3) as u8,
                3 => {
                    let v = [0, 1, (records as u32).wrapping_sub(1), records as u32 + 1, chunks, u32::MAX]
                        [rng.below(6)];
                    f[at + 28..at + 32].copy_from_slice(&v.to_le_bytes());
                }
                _ => scribble(rng, &mut f[r..r + 40]),
            }
            fix_blob_crc(&mut f, at, len);
        }
        _ if !tables.is_empty() => {
            // A chunk blob, found through the records of a channel table.
            let [at, _] = tables[rng.below(tables.len())];
            let at = at as usize;
            let (_, records, rec) = table_shape(&f, at);
            let k = rng.below(records.max(1));
            let r = at + 16 + 16 + k * rec;
            let which = if rng.below(2) == 0 { 8 } else { 24 };
            if f[r] == 3 || r + which + 16 > f.len() {
                return f;
            }
            let (loc, l) = (u64_le(&f, r + which) as usize, u64_le(&f, r + which + 8) as usize);
            if l > 20 && loc + l <= f.len() {
                scribble(rng, &mut f[loc + 16..loc + l - 4]);
                fix_blob_crc(&mut f, loc, l);
            }
        }
        _ => {}
    }
    f
}

/// The chunk count, record count (format 1.1; 0 is one per chunk) and record size of the valid table at `at`.
fn table_shape(f: &[u8], at: usize) -> (u32, usize, usize) {
    let word = |o: usize| u32::from_le_bytes(f[at + 16 + o..at + 16 + o + 4].try_into().unwrap());
    let records = match word(12) {
        0 => word(4),
        n => n,
    };
    (word(4), records as usize, word(8) as usize)
}

fn meta(channels: usize) -> CaptureMeta {
    CaptureMeta {
        id: "c1".into(),
        title: "Fuzz capture".into(),
        source: Source { kind: SourceKind::Synthetic, detail: "tests".into() },
        sample_rate_hz: 100e6,
        trigger: Some(12),
        channels: (0..channels)
            .map(|i| ChannelInfo {
                index: i as u32,
                name: format!("CH{i}"),
                colour: None,
                enabled: true,
                threshold_volts: None,
            })
            .collect(),
        segments: std::iter::once(0..1000).collect(),
        notes: vec![],
        state: CaptureState::Complete,
        failure: None,
        limit: None,
        artefact: None,
        saved_decoders: vec![],
    }
}

/// A valid `.lacap` file: `saves` saves of a capture of `count` samples.
fn build(count: u64, saves: usize, seed: u64) -> Vec<u8> {
    let models: Vec<Model> = vec![
        mixed_model(seed, 0, count, Level::Low),
        Model { initial: Level::High, edges: vec![] },
        Model { initial: Level::Low, edges: vec![3, count / 2, count - 1] },
    ];
    let levels: Vec<Level> = models.iter().map(|m| m.initial).collect();
    let file = Arc::new(MemFile::new());
    let mut s = lacap::new_capture(file.clone(), &levels, 1 << 30).unwrap();
    for (slot, m) in models.iter().enumerate() {
        s.push_edges(slot, &m.edges).unwrap();
    }
    s.finish(count).unwrap();
    for i in 0..saves {
        let mut m = meta(3);
        m.title = format!("save {i}");
        lacap::save(&s, &m, &serde_json::json!({ "markers": [i] })).unwrap();
    }
    file.to_bytes()
}

fn seeds() -> Vec<Vec<u8>> {
    // A compact copy as well: one save laid out by `save_as`.
    let compact = {
        let file = Arc::new(MemFile::new());
        let big = build(2 * C + 777, 1, 5);
        let o = lacap::open(Arc::new(MemFile::from_bytes(big)), 1 << 30).unwrap();
        let out = MemFile::new();
        lacap::save_as(&o.store, &o.meta, &o.session, &out).unwrap();
        drop(file);
        out.to_bytes()
    };
    vec![
        build(C / 2, 1, 1),
        build(C + 100, 2, 2),
        build(2 * C + 4321, 3, 3),
        build(40, 1, 4),
        compact,
        build_runs(2),
        build_ring(),
    ]
}

/// A ring capture (ADR 0018): its first chunks dropped, so the index has `firstSample` and the
/// tables begin with one quiet run over what was dropped.
fn build_ring() -> Vec<u8> {
    let count = 5 * C + 99;
    let models =
        [mixed_model(9, 0, count, Level::High), Model { initial: Level::Low, edges: vec![1, 3 * C + 2] }];
    let file = Arc::new(MemFile::new());
    let mut s = lacap::new_capture(file.clone(), &[Level::High, Level::Low], 1 << 30).unwrap();
    for (slot, m) in models.iter().enumerate() {
        s.push_edges(slot, &m.edges).unwrap();
    }
    s.extend(0, count).unwrap();
    s.extend(1, count).unwrap();
    assert_eq!(s.drop_before(3 * C), 3 * C);
    s.finish(count).unwrap();
    let mut m = meta(3);
    m.channels.truncate(2);
    lacap::save(&s, &m, &serde_json::json!({})).unwrap();
    file.to_bytes()
}

/// A format 1.1 file, saved `saves` times: long enough for run records, with runs at the start, between
/// edges and at the end, a dense chunk and a channel that is quiet throughout.
fn build_runs(saves: usize) -> Vec<u8> {
    let chunks = lacap::RUNS_FROM + 6;
    let count = chunks * C - 3;
    let mid = (chunks / 2) * C;
    let mut busy: Vec<u64> = (0..3000).map(|k| mid + 7 + 3 * k).collect();
    busy.push(mid + 2 * C + 1);
    let models = [
        Model { initial: Level::Low, edges: busy },
        Model { initial: Level::High, edges: vec![] },
        Model { initial: Level::Low, edges: vec![2, C + 9, 4 * C, count - 2] },
    ];
    let levels: Vec<Level> = models.iter().map(|m| m.initial).collect();
    let file = Arc::new(MemFile::new());
    let mut s = lacap::new_capture(file.clone(), &levels, 1 << 30).unwrap();
    for (slot, m) in models.iter().enumerate() {
        s.push_edges(slot, &m.edges).unwrap();
    }
    s.finish(count).unwrap();
    for i in 0..saves {
        lacap::save(&s, &meta(3), &serde_json::json!({ "markers": [i] })).unwrap();
    }
    let bytes = file.to_bytes();
    assert_eq!(bytes[10], 1, "a seed with run records");
    bytes
}

/// Opens the file, reads every channel of what opened and saves it again.
fn run(bytes: Vec<u8>) -> Result<(), LacapError> {
    let file = Arc::new(MemFile::from_bytes(bytes));
    let _ = lacap::read_index(file.as_ref());
    let o = lacap::open(file, 1 << 30)?;
    let end = o.store.sample_count();
    let mut last: Result<(), LacapError> = Ok(());
    for slot in 0..o.store.slots() {
        let mut check = |r: Result<(), logica_core::store::StoreError>| {
            if let Err(e) = r {
                last = Err(e.into());
            }
        };
        check(o.store.edges_in(slot, 0, end).map(drop));
        check(o.store.level_at(slot, end.saturating_sub(1)).map(drop));
        check(o.store.level_at(slot, o.store.first_sample()).map(drop));
        check(o.store.transitions_in(slot, 0, end).map(drop));
        check(o.store.lod(slot, 0, (end / 64).max(1), 64).map(drop));
    }
    let out = MemFile::new();
    lacap::save_as(&o.store, &o.meta, &o.session, &out)?;
    last
}

fn env_u64(name: &str, default: u64) -> u64 {
    std::env::var(name).ok().and_then(|v| v.parse().ok()).unwrap_or(default)
}

#[test]
fn fuzz_lacap() {
    let seeds = seeds();
    // The unmutated files must open.
    for (i, s) in seeds.iter().enumerate() {
        if let Err(e) = run(s.clone()) {
            panic!("lacap: valid seed file {i} failed: {e}");
        }
    }
    let iterations = env_u64("LOGICA_FUZZ_ITERATIONS", 300);
    let first = env_u64("LOGICA_FUZZ_SEED", 1);
    let (mut ok, mut failed, mut ran) = (0u64, 0u64, 0u64);
    let (case_seed, done) = (Arc::new(AtomicU64::new(u64::MAX)), Arc::new(AtomicBool::new(false)));
    watchdog(case_seed.clone(), done.clone());
    let deadline = std::env::var("LOGICA_FUZZ_SECONDS")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .map(|s| Instant::now() + Duration::from_secs(s));
    for seed in first..first.saturating_add(if deadline.is_some() { u64::MAX / 2 } else { iterations }) {
        if deadline.is_some_and(|d| Instant::now() >= d) {
            break;
        }
        ran += 1;
        let mut rng = Rng(seed);
        let base = &seeds[rng.below(seeds.len())];
        let input = if rng.below(2) == 0 { mutate(&mut rng, base) } else { reseal(&mut rng, base) };
        if let Ok(dir) = std::env::var("LOGICA_FUZZ_DUMP") {
            let _ = std::fs::write(format!("{dir}/lacap-{seed}.lacap"), &input);
        }
        BIGGEST.with(|b| b.set(0));
        case_seed.store(seed, Ordering::Relaxed);
        let t = Instant::now();
        let res = catch_unwind(AssertUnwindSafe(|| run(input.clone())));
        let (took, biggest) = (t.elapsed(), BIGGEST.with(std::cell::Cell::get));
        let replay = format!(
            "seed={seed} (replay: LOGICA_FUZZ_SEED={seed} LOGICA_FUZZ_ITERATIONS=1; {} input bytes)",
            input.len()
        );
        match res {
            Err(_) => panic!("{replay}: reading panicked"),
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
        format!("fuzz lacap: {ran} iterations from seed {first}, {ok} read, {failed} refused\n").as_bytes(),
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
