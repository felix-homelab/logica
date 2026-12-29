//! Robustness of the firmware package (`devices/fnirsi-dla/docs/package.md`): any package is read
//! back as it was written, a damaged file is always refused, and a file whose checksums were made
//! right again after the damage never panics the reader and never gives it a package it should
//! have refused.
//!
//! Everything is deterministic: a case is a seed, drawn by a small PRNG written here. A failing
//! case prints its seed and the command that replays it.
//!
//! Environment:
//! - `LOGICA_FUZZ_ITERS`   cases per test (default 200, small enough for CI)
//! - `LOGICA_FUZZ_SEED`    first seed (default 1); a case's seed is this plus its number
//! - `LOGICA_FUZZ_SECONDS` run every test for this long instead (a soak; ignores the iteration count)
//!
//! A soak (release build, with the checks of a debug build kept on):
//! `CARGO_PROFILE_RELEASE_OVERFLOW_CHECKS=true CARGO_PROFILE_RELEASE_DEBUG_ASSERTIONS=true \
//!  LOGICA_FUZZ_SECONDS=600 cargo test --release -p logica-fnirsi-dla-protocol --test package_fuzz -- --test-threads=4`

#![allow(clippy::cast_possible_truncation)]

use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::time::{Duration, Instant};

use logica_fnirsi_dla_protocol::boot::crc32;
use logica_fnirsi_dla_protocol::design::INTERFACE;
use logica_fnirsi_dla_protocol::ours::{MODEL_DLA16, MODEL_DLA32};
use logica_fnirsi_dla_protocol::package::{MARK, MOST_APPLICATION_BYTES, Package, PackageError};

// ------------------------------------------------------------------ PRNG and the run loop

/// SplitMix64: small, fast, good enough, and the same on every platform.
struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        let mut r = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0xD1B5_4A32_D192_ED03);
        r.next();
        r
    }
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    /// Uniform in `0..n` (`n > 0`).
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
    /// Uniform in `lo..=hi`.
    fn range(&mut self, lo: u64, hi: u64) -> u64 {
        lo + self.below(hi - lo + 1)
    }
    fn bytes(&mut self, most: u64) -> Vec<u8> {
        (0..self.range(1, most)).map(|_| self.next() as u8).collect()
    }
    fn chance(&mut self, percent: u64) -> bool {
        self.below(100) < percent
    }
}

fn say(text: &str) {
    use std::io::Write;
    let _ = writeln!(std::io::stderr(), "{text}");
}

fn env_u64(key: &str, default: u64) -> u64 {
    std::env::var(key).ok().and_then(|v| v.parse().ok()).unwrap_or(default)
}

/// Runs `case` for every seed of this run. A panic is reported with its seed and how to replay it.
fn soak(test: &str, case: impl Fn(&mut Rng)) {
    let first = env_u64("LOGICA_FUZZ_SEED", 1);
    let seconds = env_u64("LOGICA_FUZZ_SECONDS", 0);
    let iters = env_u64("LOGICA_FUZZ_ITERS", 200);
    let started = Instant::now();
    let mut n = 0;
    loop {
        if seconds > 0 {
            if started.elapsed() >= Duration::from_secs(seconds) {
                break;
            }
        } else if n >= iters {
            break;
        }
        let seed = first + n;
        if let Err(e) = catch_unwind(AssertUnwindSafe(|| case(&mut Rng::new(seed)))) {
            let why = e
                .downcast_ref::<String>()
                .map(String::as_str)
                .or_else(|| e.downcast_ref::<&str>().copied())
                .unwrap_or("(no message)");
            say(&format!(
                "\nFAILED {test} with seed {seed}: {why}\nReplay: LOGICA_FUZZ_SEED={seed} LOGICA_FUZZ_ITERS=1 \
                 cargo test -p logica-fnirsi-dla-protocol --test package_fuzz -- --exact {test}\n"
            ));
            resume_unwind(e);
        }
        n += 1;
    }
    say(&format!("{test}: {n} cases in {:.1} s", started.elapsed().as_secs_f64()));
}

// ------------------------------------------------------------------ packages

/// What a package is made of; [`Package`] borrows from it.
struct Parts {
    application: Vec<u8>,
    fpga: Vec<u8>,
    name: String,
    commit: [u8; 20],
}

impl Parts {
    fn new(rng: &mut Rng) -> Self {
        let most = if rng.chance(3) { MOST_APPLICATION_BYTES as u64 } else { 600 };
        let letters = ['a', 'Z', '0', ' ', '-', 'ä', '→'];
        let name = (0..rng.range(1, 10)).map(|_| letters[rng.below(7) as usize]).collect();
        Self {
            application: rng.bytes(most),
            fpga: rng.bytes(2_000),
            name,
            commit: std::array::from_fn(|_| rng.next() as u8),
        }
    }

    fn package(&self, rng: &mut Rng) -> Package<'_> {
        let model = if rng.chance(50) { MODEL_DLA32 } else { MODEL_DLA16 };
        Package {
            model,
            version: std::array::from_fn(|_| rng.next() as u8),
            bootloader_protocol: rng.range(1, 255) as u8,
            interface: INTERFACE,
            application: &self.application,
            fpga: &self.fpga,
            design: rng.chance(50).then_some(self.name.as_str()),
            commit: rng.chance(50).then_some(self.commit),
            test: rng.chance(30),
            marked_never_ran: model == MODEL_DLA16 || rng.chance(30),
        }
    }
}

/// Where each field starts, and the end of the last one.
fn starts(file: &[u8]) -> Vec<usize> {
    let mut at = 16;
    let mut starts = vec![at];
    while at < file.len() - 4 {
        let length: [u8; 4] = file[at + 4..at + 8].try_into().unwrap();
        at += 8 + u32::from_le_bytes(length) as usize;
        starts.push(at);
    }
    starts
}

/// The length and the checksum of the file made right for what is in it.
fn seal(file: &mut Vec<u8>) {
    file.resize(file.len().max(20), 0);
    let end = file.len() - 4;
    let length = file.len() as u32;
    file[12..16].copy_from_slice(&length.to_le_bytes());
    let crc = crc32(&file[..end]);
    file[end..].copy_from_slice(&crc.to_le_bytes());
}

/// What holds for whatever the reader takes.
fn sound(file: &[u8]) {
    match Package::decode(file) {
        Ok(package) => {
            assert!((1..=MOST_APPLICATION_BYTES).contains(&package.application.len()));
            assert!(!package.fpga.is_empty());
            assert!(package.bootloader_protocol > 0 && package.interface > 0);
            let _ = package.check_for(MODEL_DLA32, 1);
            let _ = package.file_name();
            // written again it is the same package; only fields that were skipped may be gone, and
            // the mark that a model needs (tag 8), which a reader does without, is there
            let marked_never_ran = package.never_ran();
            assert!(marked_never_ran || package.model == MODEL_DLA32);
            let again =
                Package { interface: INTERFACE, marked_never_ran, ..package.clone() }.encode().unwrap();
            let read = Package::decode(&again).unwrap();
            assert_eq!(read.marked_never_ran, marked_never_ran);
            let (interface, marked_never_ran) = (package.interface, package.marked_never_ran);
            assert_eq!(Package { interface, marked_never_ran, ..read }, package);
        }
        Err(error) => assert!(error.to_string().ends_with('.'), "{error}"),
    }
}

#[test]
fn any_package_is_read_back() {
    soak("any_package_is_read_back", |rng| {
        let parts = Parts::new(rng);
        let package = parts.package(rng);
        let file = package.encode().unwrap();
        assert_eq!(Package::decode(&file).unwrap(), package);
        assert_eq!(*starts(&file).last().unwrap(), file.len() - 4);
        sound(&file);
    });
}

#[test]
fn damage_is_always_refused() {
    soak("damage_is_always_refused", |rng| {
        let parts = Parts::new(rng);
        let whole = parts.package(rng).encode().unwrap();
        let length = whole.len() as u64;
        let mut file = whole.clone();
        match rng.below(5) {
            0 => file.truncate(rng.below(length) as usize),
            1 => file.extend(rng.bytes(50)),
            2 => {
                // a few flipped bits
                for _ in 0..rng.range(1, 8) {
                    file[rng.below(length) as usize] ^= 1 << rng.below(8);
                }
            }
            3 => {
                // a stretch that reads as erased or was never written
                let from = rng.below(length) as usize;
                let to = (from + rng.range(1, 512) as usize).min(file.len());
                file[from..to].fill(if rng.chance(50) { 0xFF } else { 0 });
            }
            _ => {
                // bytes lost in the middle
                let from = rng.below(length) as usize;
                let to = (from + rng.range(1, 64) as usize).min(file.len());
                file.drain(from..to);
            }
        }
        if file != whole {
            let error = Package::decode(&file).unwrap_err();
            assert!(error.to_string().ends_with('.'), "{error}");
        }
    });
}

#[test]
fn hostile_fields_with_right_checksums_never_panic() {
    soak("hostile_fields_with_right_checksums_never_panic", |rng| {
        let parts = Parts::new(rng);
        let mut file = parts.package(rng).encode().unwrap();
        for _ in 0..rng.range(1, 4) {
            let starts = starts(&file);
            let which = rng.below(starts.len() as u64 - 1) as usize;
            let (from, to) = (starts[which], starts[which + 1]);
            match rng.below(6) {
                // a wrong tag or length ends the walk over the fields, so it is the last change
                0 => {
                    file[from + rng.below(8) as usize] = rng.next() as u8;
                    break;
                }
                1 => {
                    let length = [0, 1, u32::MAX, u32::MAX - 7, file.len() as u32][rng.below(5) as usize];
                    file[from + 4..from + 8].copy_from_slice(&length.to_le_bytes());
                    break;
                }
                2 if to > from + 8 => {
                    let at = rng.range(from as u64 + 8, to as u64 - 1) as usize;
                    file[at] = rng.next() as u8;
                }
                3 => {
                    file.drain(from..to);
                    if starts.len() == 2 {
                        break;
                    }
                }
                4 => {
                    let copy = file[from..to].to_vec();
                    let to = starts[rng.below(starts.len() as u64) as usize];
                    file.splice(to..to, copy);
                }
                _ => {
                    // a field nobody knows
                    let body = rng.bytes(40);
                    let field =
                        [&(rng.next() as u32).to_le_bytes(), &(body.len() as u32).to_le_bytes(), &body[..]];
                    let to = starts[rng.below(starts.len() as u64) as usize];
                    file.splice(to..to, field.concat());
                }
            }
        }
        seal(&mut file);
        sound(&file);
    });
}

#[test]
fn garbage_never_panics() {
    soak("garbage_never_panics", |rng| {
        let mut file = rng.bytes(400);
        sound(&file);
        assert!(Package::decode(&file).is_err());
        // behind the mark, then with the format, then with a right length and checksum too
        file.splice(0..0, MARK);
        sound(&file);
        file.resize(file.len().max(20), 0);
        file[8..12].copy_from_slice(&1u32.to_le_bytes());
        sound(&file);
        seal(&mut file);
        assert!(!matches!(Package::decode(&file), Err(PackageError::Damaged { .. })));
        sound(&file);
    });
}
