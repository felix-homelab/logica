//! The host side of the packed sample stream: blocks through the decoder into the feeder, as the
//! capture does it, with random signals and damaged streams (`protocol/tests/stream_fuzz.rs`
//! tests the codec itself). The feeder must hand the engine the edges of what the analyser sent,
//! put drops where they were, and never panic on what a faulty design sends.
//!
//! Environment as in the codec's test: `LOGICA_FUZZ_ITERS` (default 40), `LOGICA_FUZZ_SEED`,
//! `LOGICA_FUZZ_SECONDS`. A soak: `CARGO_PROFILE_RELEASE_OVERFLOW_CHECKS=true \
//! LOGICA_FUZZ_SECONDS=600 cargo test --release -p logica-fnirsi-dla --test stream_fuzz`

#![allow(clippy::cast_possible_truncation)]

use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::time::{Duration, Instant};

use logica_core::Sample;
use logica_core::capture::{ChannelInfo, Note};
use logica_core::store::Level;
use logica_device::{Block, BlockSink, DeviceError};
use logica_fnirsi_dla::capture::Feeder;
use logica_fnirsi_dla_protocol::packed::{Block as Packed, Decoder, Encoder, Width};

/// SplitMix64.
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
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
    fn range(&mut self, lo: u64, hi: u64) -> u64 {
        lo + self.below(hi - lo + 1)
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

fn soak(test: &str, case: impl Fn(&mut Rng)) {
    let first = env_u64("LOGICA_FUZZ_SEED", 1);
    let seconds = env_u64("LOGICA_FUZZ_SECONDS", 0);
    let iters = env_u64("LOGICA_FUZZ_ITERS", 40);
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
            say(&format!(
                "\nFAILED {test} with seed {seed}\nReplay: LOGICA_FUZZ_SEED={seed} LOGICA_FUZZ_ITERS=1 \
                 cargo test -p logica-fnirsi-dla --test stream_fuzz -- --exact {test}\n"
            ));
            resume_unwind(e);
        }
        n += 1;
    }
    say(&format!("{test}: {n} cases in {:.1} s", started.elapsed().as_secs_f64()));
}

fn info(index: u32) -> ChannelInfo {
    ChannelInfo { index, name: format!("CH{index}"), colour: None, enabled: true, threshold_volts: None }
}

/// What the engine was handed.
#[derive(Default)]
struct Recorder {
    initial: Vec<Level>,
    edges: Vec<Vec<Sample>>,
    end: Sample,
}

impl BlockSink for Recorder {
    fn begin(&mut self, channels: &[ChannelInfo], initial: &[Level], _rate: f64) -> Result<(), DeviceError> {
        self.initial = initial.to_vec();
        self.edges = vec![Vec::new(); channels.len()];
        Ok(())
    }
    fn block(&mut self, block: Block<'_>) -> Result<(), DeviceError> {
        match block {
            Block::Transitions { slot, edges } => {
                assert!(edges.windows(2).all(|w| w[0] < w[1]), "edges go forward");
                assert!(self.edges[slot].last().is_none_or(|&last| last < edges[0]), "edges go forward");
                assert!(edges[0] >= self.end, "no edge before what was said to be known");
                self.edges[slot].extend_from_slice(edges);
            }
            Block::Advance { end } => {
                assert!(end > self.end);
                self.end = end;
            }
            _ => panic!("the feeder sends edges and advances only"),
        }
        Ok(())
    }
    fn note(&mut self, _: Note) {}
}

/// A stream of 16-channel samples where each line changes now and then, with analyser drops.
/// Returns the blocks, the value at every index (a dropped stretch holds the level before it)
/// and where the drops were.
fn stream(rng: &mut Rng, length: u64) -> (Vec<Packed>, Vec<u32>, Vec<(u64, u64)>) {
    let mut blocks = Vec::new();
    let mut encoder = Encoder::new(Width::W16);
    let mut values: Vec<u32> = Vec::new();
    let mut drops = Vec::new();
    let mut value = rng.next() as u32 & 0xFFFF;
    let busy = rng.chance(30);
    while (values.len() as u64) < length {
        if rng.chance(if busy { 60 } else { 2 }) {
            value ^= 1 << rng.below(16);
        }
        if values.len() > 10 && rng.chance(1) {
            let count = rng.range(1, 3_000);
            encoder.drop_samples(count, &mut |b| blocks.push(*b));
            drops.push((values.len() as u64, count));
            // the feeder holds the level across a drop
            values.extend(std::iter::repeat_n(*values.last().unwrap(), count as usize));
        }
        encoder.push(value, &mut |b| blocks.push(*b));
        values.push(value);
    }
    encoder.finish(&mut |b| blocks.push(*b));
    (blocks, values, drops)
}

/// The capture's pipeline over `blocks`. Returns whether every block was taken.
fn run(blocks: &[Packed], lines: &[u32], wanted: Sample, sink: &mut Recorder) -> (Feeder, bool) {
    let mut feeder = Feeder::new(lines.to_vec(), lines.iter().map(|&l| info(l)).collect(), 1e6, wanted);
    let mut decoder = Decoder::new(Width::W16);
    let mut clean = true;
    for block in blocks {
        match decoder.take(block, &mut |run| {
            feeder.run(run, sink).unwrap();
        }) {
            Ok(taken) => {
                if let Some(gap) = taken.gap {
                    feeder.dropped(gap.at, gap.samples);
                }
            }
            Err(_) => clean = false,
        }
        feeder.send(sink).unwrap();
        if feeder.done() {
            break;
        }
    }
    (feeder, clean)
}

fn lines_of(rng: &mut Rng) -> Vec<u32> {
    let mut lines: Vec<u32> = (0..16).filter(|_| rng.chance(40)).collect();
    if lines.is_empty() {
        lines.push(rng.below(16) as u32);
    }
    lines
}

#[test]
fn the_feeder_hands_on_every_edge_and_puts_drops_where_they_were() {
    soak("the_feeder_hands_on_every_edge_and_puts_drops_where_they_were", |rng| {
        let length = rng.range(100, 30_000);
        let (blocks, values, drops) = stream(rng, length);
        let lines = lines_of(rng);
        let wanted = rng.range(1, values.len() as u64);
        let mut sink = Recorder::default();
        let (feeder, clean) = run(&blocks, &lines, wanted, &mut sink);
        assert!(clean);
        assert!(feeder.done());
        assert_eq!(sink.end, wanted, "no more than asked for");
        for (slot, &line) in lines.iter().enumerate() {
            let mut level = sink.initial[slot] == Level::High;
            assert_eq!(level, values[0] >> line & 1 == 1);
            let mut edges = sink.edges[slot].iter().peekable();
            for at in 0..wanted {
                if edges.peek() == Some(&&at) {
                    level = !level;
                    edges.next();
                }
                assert_eq!(level, values[at as usize] >> line & 1 == 1, "line {line} at sample {at}");
            }
        }
        // the drops that lie inside what was asked for are counted, the first one in its place
        let inside: Vec<&(u64, u64)> = drops.iter().filter(|d| d.0 < wanted).collect();
        if let Some(first) = inside.first() {
            assert_eq!(feeder.first_drop, Some(first.0));
            assert!(feeder.drops as usize >= inside.len());
        }
        if drops.is_empty() {
            assert_eq!((feeder.drops, feeder.dropped), (0, 0));
        }
    });
}

#[test]
fn a_damaged_stream_never_panics_the_feeder_and_the_edges_stay_in_order() {
    soak("a_damaged_stream_never_panics_the_feeder_and_the_edges_stay_in_order", |rng| {
        let length = rng.range(100, 30_000);
        let (mut blocks, _, _) = stream(rng, length);
        for _ in 0..rng.range(1, 4) {
            if blocks.len() < 2 {
                break;
            }
            let at = rng.below(blocks.len() as u64) as usize;
            match rng.below(6) {
                0 => {
                    blocks.remove(at);
                }
                1 => blocks.insert(at, blocks[at]),
                2 => {
                    let other = (at + 1).min(blocks.len() - 1);
                    blocks.swap(at, other);
                }
                3 => blocks[at][rng.below(256) as usize] ^= 1 << rng.below(32),
                4 => {
                    // a faulty design: a valid checksum, hostile fields
                    blocks[at][rng.below(255) as usize] = rng.next() as u32;
                    blocks[at][255] = logica_fnirsi_dla_protocol::packed::crc32(&blocks[at][..255]);
                }
                _ => blocks[at] = [rng.next() as u32; 256],
            }
        }
        let lines = lines_of(rng);
        let mut sink = Recorder::default();
        let _ = run(&blocks, &lines, rng.range(1, 1 << 40), &mut sink);
    });
}
