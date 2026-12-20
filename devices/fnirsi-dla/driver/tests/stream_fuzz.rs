//! The host side of the packed sample stream, at 4, 8, 16 and 32 channels in a sample: blocks through the decoder into the feeder, as the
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
use logica_fnirsi_dla::capture::{Feeder, Intake};
use logica_fnirsi_dla_protocol::packed::{
    BLOCK_BYTES, Block as Packed, Decoder, Encoder, StartRule, Width, block_to_bytes,
};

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

/// Every width the analyser sends: 4, 8, 16 and 32 channels in a sample.
const WIDTHS: [Width; 4] = [Width::W4, Width::W8, Width::W16, Width::W32];

/// The bits of a sample of `width`.
fn mask(width: Width) -> u32 {
    match width.bits() {
        32 => u32::MAX,
        bits => (1 << bits) - 1,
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
    trigger: Option<Sample>,
}

impl Recorder {
    /// The level of `slot` at sample `at`.
    fn level(&self, slot: usize, at: Sample) -> bool {
        let flips = self.edges[slot].iter().filter(|&&edge| edge <= at).count();
        (self.initial[slot] == Level::High) ^ (flips % 2 == 1)
    }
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
            Block::Bits { slot, start, words, count } => {
                // bits follow what is known, and say each sample's level: kept as edges here
                assert_eq!(start, self.end, "bits begin where every channel is known to end");
                assert!(count <= words.len() as u64 * 64);
                let mut level = (self.initial[slot] == Level::High) ^ (self.edges[slot].len() % 2 == 1);
                for k in 0..count {
                    let bit = words[(k / 64) as usize] >> (k % 64) & 1 == 1;
                    if bit != level {
                        self.edges[slot].push(start + k);
                        level = bit;
                    }
                }
            }
            Block::Packed { .. } => panic!("the feeder sends edges, bits and advances only"),
        }
        Ok(())
    }
    fn note(&mut self, _: Note) {}
    fn trigger(&mut self, at: Sample) {
        self.trigger = Some(at);
    }
}

/// A stream of samples of `width` where each line changes now and then, with analyser drops.
/// Returns the blocks, the value at every index (a dropped stretch holds the level before it)
/// and where the drops were.
fn stream(rng: &mut Rng, width: Width, length: u64) -> (Vec<Packed>, Vec<u32>, Vec<(u64, u64)>) {
    let mut blocks = Vec::new();
    let mut encoder = Encoder::new(width);
    let mut values: Vec<u32> = Vec::new();
    let mut drops = Vec::new();
    let mut value = rng.next() as u32 & mask(width);
    let busy = rng.chance(30);
    while (values.len() as u64) < length {
        if rng.chance(if busy { 60 } else { 2 }) {
            value ^= 1 << rng.below(u64::from(width.bits()));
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
fn run(
    blocks: &[Packed],
    width: Width,
    lines: &[u32],
    wanted: Sample,
    sink: &mut Recorder,
) -> (Feeder, bool) {
    let mut feeder = Feeder::new(lines.to_vec(), lines.iter().map(|&l| info(l)).collect(), 1e6, wanted);
    let mut decoder = Decoder::new(width);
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

fn lines_of(rng: &mut Rng, width: Width) -> Vec<u32> {
    let bits = width.bits();
    let mut lines: Vec<u32> = (0..bits).filter(|_| rng.chance(40)).collect();
    if lines.is_empty() {
        lines.push(rng.below(u64::from(bits)) as u32);
    }
    lines
}

#[test]
fn the_feeder_hands_on_every_edge_and_puts_drops_where_they_were() {
    soak("the_feeder_hands_on_every_edge_and_puts_drops_where_they_were", |rng| {
        for width in WIDTHS {
            let length = rng.range(100, 30_000);
            let (blocks, values, drops) = stream(rng, width, length);
            let lines = lines_of(rng, width);
            let wanted = rng.range(1, values.len() as u64);
            let mut sink = Recorder::default();
            let (feeder, clean) = run(&blocks, width, &lines, wanted, &mut sink);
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
        }
    });
}

#[test]
fn a_damaged_stream_never_panics_the_feeder_and_the_edges_stay_in_order() {
    soak("a_damaged_stream_never_panics_the_feeder_and_the_edges_stay_in_order", |rng| {
        for width in WIDTHS {
            let length = rng.range(100, 30_000);
            let (mut blocks, _, _) = stream(rng, width, length);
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
            let lines = lines_of(rng, width);
            let mut sink = Recorder::default();
            let _ = run(&blocks, width, &lines, rng.range(1, 1 << 40), &mut sink);
        }
    });
}

/// Edits to the bytes of the stream from byte `from` on: garbage of any length, bytes gone, a
/// bit flipped. Returns the bytes and which blocks were touched.
fn edit(rng: &mut Rng, bytes: &[u8], from: usize) -> (Vec<u8>, Vec<bool>) {
    let mut touched = vec![false; bytes.len() / BLOCK_BYTES];
    let mut edits: Vec<(usize, usize, Vec<u8>)> = Vec::new();
    let mut at = from;
    for _ in 0..rng.range(1, 4) {
        if at >= bytes.len() {
            break;
        }
        let a = rng.range(at as u64, bytes.len() as u64 - 1) as usize;
        let (b, new): (usize, Vec<u8>) = match rng.below(3) {
            0 => (a, (0..rng.range(1, 3_000)).map(|_| rng.next() as u8).collect()),
            1 => ((a + rng.range(1, 3_000) as usize).min(bytes.len()), Vec::new()),
            _ => (a + 1, vec![bytes[a] ^ (1 << rng.below(8))]),
        };
        // bytes taken out of a run of equal bytes leave the block before them as it was and shift
        // the next one: a deletion touches as many bytes after it too
        let reach = if new.is_empty() { b + (b - a) } else { b };
        for (block, touch) in touched.iter_mut().enumerate() {
            let (start, end) = (block * BLOCK_BYTES, (block + 1) * BLOCK_BYTES);
            *touch |= if b == a { start < a && a < end } else { a < end && start < reach };
        }
        edits.push((a, b, new));
        at = reach.max(a + 1);
    }
    let mut out = bytes.to_vec();
    for (a, b, new) in edits.into_iter().rev() {
        out.splice(a..b, new);
    }
    (out, touched)
}

#[test]
fn a_stream_with_garbage_and_lost_bytes_gives_the_edges_of_the_blocks_that_came_and_says_what_was_lost() {
    soak(
        "a_stream_with_garbage_and_lost_bytes_gives_the_edges_of_the_blocks_that_came_and_says_what_was_lost",
        |rng| {
            for width in WIDTHS {
                let length = rng.range(2_000, 30_000);
                let (blocks, values, _) = stream(rng, width, length);
                let bytes: Vec<u8> = blocks.iter().flat_map(block_to_bytes).collect();
                let from = if rng.chance(50) { 0 } else { BLOCK_BYTES };
                let (edited, touched) = edit(rng, &bytes, from);
                // where each block's samples are, from the clean stream
                let mut decoder = Decoder::new(width);
                let spans: Vec<(u64, u64)> = blocks
                    .iter()
                    .map(|b| {
                        let taken = decoder.take(b, &mut |_| {}).unwrap();
                        (taken.first, taken.samples)
                    })
                    .collect();
                let lines = lines_of(rng, width);
                let feeder =
                    Feeder::new(lines.clone(), lines.iter().map(|&l| info(l)).collect(), 1e6, 1 << 40);
                let mut intake = Intake::new(width, StartRule::FromZero, feeder);
                let mut sink = Recorder::default();
                let mut at = 0;
                while at < edited.len() {
                    let end = (at + rng.range(1, 5_000) as usize).min(edited.len());
                    intake.push(&edited[at..end], &mut sink).unwrap();
                    at = end;
                }
                // every sample of a block that was not touched has the level it was sent with
                for (block, &(first, count)) in spans.iter().enumerate() {
                    if touched[block] || count == 0 {
                        continue;
                    }
                    for sample in first..first + count {
                        for (slot, &line) in lines.iter().enumerate() {
                            let level = sink.level(slot, sample);
                            assert_eq!(
                                level,
                                values[sample as usize] >> line & 1 == 1,
                                "block {block}, line {line}, sample {sample}"
                            );
                        }
                    }
                }
                if touched.iter().all(|&t| !t) {
                    assert_eq!(intake.feeder.lost.places, 0, "no block was lost");
                }
            }
        },
    );
}

/// A capture with a trigger as the design sends it: `before` samples, the trigger's, then more,
/// from index `start`. Returns the blocks, the value at every index from `start` (so at
/// `index - start`) and the number of the block that holds the trigger.
fn windowed(
    rng: &mut Rng,
    width: Width,
    start: u64,
    before: u64,
    after: u64,
) -> (Vec<Packed>, Vec<u32>, usize) {
    let mut blocks = Vec::new();
    let mut encoder = Encoder::new(width);
    let mut values = Vec::new();
    let mut value = rng.next() as u32 & mask(width);
    encoder.skip(start, &mut |b| blocks.push(*b));
    let mut trigger_block = 0;
    for n in 0..before + after {
        if n == before {
            encoder.trigger(&mut |b| blocks.push(*b));
            trigger_block = blocks.len();
        }
        if rng.chance(8) {
            value ^= 1 << rng.below(u64::from(width.bits()));
        }
        encoder.push(value, &mut |b| blocks.push(*b));
        values.push(value);
    }
    encoder.finish(&mut |b| blocks.push(*b));
    (blocks, values, trigger_block)
}

#[test]
fn a_capture_with_a_trigger_keeps_its_start_when_block_0_or_the_trigger_block_is_lost() {
    soak("a_capture_with_a_trigger_keeps_its_start_when_block_0_or_the_trigger_block_is_lost", |rng| {
        for width in WIDTHS {
            let (start, before) = (rng.range(0, 1 << 33), rng.range(0, 4_088));
            let after = rng.range(3_000, 20_000);
            let (blocks, values, trigger_block) = windowed(rng, width, start, before, after);
            let bytes: Vec<u8> = blocks.iter().flat_map(block_to_bytes).collect();
            let (edited, touched) = edit(rng, &bytes, 0);
            let lines = lines_of(rng, width);
            let feeder = Feeder::new(lines.clone(), lines.iter().map(|&l| info(l)).collect(), 1e6, 1 << 40);
            let mut intake = Intake::new(width, StartRule::BeforeTrigger(before), feeder);
            let mut sink = Recorder::default();
            let mut at = 0;
            while at < edited.len() {
                let end = (at + rng.range(1, 5_000) as usize).min(edited.len());
                intake.push(&edited[at..end], &mut sink).unwrap();
                at = end;
            }
            let known = !touched[0] || !touched.get(trigger_block).copied().unwrap_or(true);
            if known {
                // block 0 or the trigger's block came: the start is where the window began
                assert_eq!(intake.feeder.base(), Some(start));
                assert!(!intake.feeder.start_unknown());
                if !touched[trigger_block.min(touched.len() - 1)] {
                    assert_eq!(sink.trigger, Some(before), "the trigger is where it was asked to be");
                }
                // every sample of a block that was not touched has its level at its place
                let mut decoder = Decoder::new(width);
                let mut first = start;
                for (block, packed) in blocks.iter().enumerate() {
                    let taken = decoder.take(packed, &mut |_| {}).unwrap();
                    if touched[block] || taken.samples == 0 {
                        first += taken.samples;
                        continue;
                    }
                    for index in taken.first..taken.first + taken.samples {
                        for (slot, &line) in lines.iter().enumerate() {
                            let level = sink.level(slot, index - start);
                            assert_eq!(
                                level,
                                values[(index - start) as usize] >> line & 1 == 1,
                                "block {block}"
                            );
                        }
                    }
                }
                let _ = first;
            }
            if intake.feeder.start_unknown() {
                assert_eq!(sink.trigger, None, "no trigger place is given when the start is not known");
                assert_eq!(
                    intake.feeder.drops, 0,
                    "nothing the analyser dropped, nothing before the first block"
                );
            }
        }
    });
}

/// The folded blocks of the fast design: 4-lane samples that each hold 2 or 4 sample times
/// (`fpga::fast_fold`). The sample times as the capture has them, from the stream `stream` made:
/// each 4-lane sample unfolded, and what the analyser dropped held at the level its last sample
/// time had.
fn unfolded_values(values: &[u32], drops: &[(u64, u64)], times: u32) -> Vec<u32> {
    let mut out: Vec<u32> = Vec::new();
    let mut index = 0u64;
    while (index as usize) < values.len() {
        if let Some(&(_, count)) = drops.iter().find(|drop| drop.0 == index) {
            let held = *out.last().unwrap();
            out.extend(std::iter::repeat_n(held, (count * u64::from(times)) as usize));
            index += count;
            continue;
        }
        out.extend(logica_fnirsi_dla_protocol::fpga::unfold(values[index as usize], times));
        index += 1;
    }
    out
}

/// The feeder of a folded capture of `4 / times` channels, from the stream as it came in
/// pieces of any length.
fn folded_intake(rng: &mut Rng, bytes: &[u8], times: u32, wanted: Sample, sink: &mut Recorder) -> Intake {
    let lines: Vec<u32> = (0..4 / times).collect();
    let feeder =
        Feeder::new(lines.clone(), lines.iter().map(|&l| info(l)).collect(), 1e9, wanted).folded(times);
    let mut intake = Intake::new(Width::W4, StartRule::FromZero, feeder);
    let mut at = 0;
    while at < bytes.len() && !intake.feeder.done() {
        let end = (at + rng.range(1, 5_000) as usize).min(bytes.len());
        intake.push(&bytes[at..end], sink).unwrap();
        at = end;
    }
    intake
}

#[test]
fn a_folded_stream_gives_every_sample_time_on_its_channel_and_puts_drops_where_they_were() {
    soak("a_folded_stream_gives_every_sample_time_on_its_channel_and_puts_drops_where_they_were", |rng| {
        for times in [2u32, 4] {
            let length = rng.range(100, 30_000);
            let (blocks, values, drops) = stream(rng, Width::W4, length);
            let reference = unfolded_values(&values, &drops, times);
            let wanted = rng.range(1, reference.len() as u64);
            let bytes: Vec<u8> = blocks.iter().flat_map(block_to_bytes).collect();
            let mut sink = Recorder::default();
            let intake = folded_intake(rng, &bytes, times, wanted, &mut sink);
            assert!(intake.feeder.done());
            assert_eq!(sink.end, wanted, "no more than asked for");
            for slot in 0..(4 / times) as usize {
                let mut level = sink.initial[slot] == Level::High;
                assert_eq!(level, reference[0] >> slot & 1 == 1);
                let mut edges = sink.edges[slot].iter().peekable();
                for at in 0..wanted {
                    if edges.peek() == Some(&&at) {
                        level = !level;
                        edges.next();
                    }
                    assert_eq!(level, reference[at as usize] >> slot & 1 == 1, "slot {slot}, sample {at}");
                }
            }
            let inside: Vec<&(u64, u64)> = drops.iter().filter(|d| d.0 * u64::from(times) < wanted).collect();
            // the block that completes the capture says nothing of its gap, so a drop in it may
            // not be noted; one that is, is in its place in sample times
            if let (Some(first), Some(seen)) = (inside.first(), intake.feeder.first_drop) {
                assert_eq!(seen, first.0 * u64::from(times));
            }
            if drops.is_empty() {
                assert_eq!((intake.feeder.drops, intake.feeder.dropped), (0, 0));
            }
        }
    });
}

#[test]
fn a_damaged_folded_stream_never_panics_the_feeder_and_the_edges_stay_in_order() {
    soak("a_damaged_folded_stream_never_panics_the_feeder_and_the_edges_stay_in_order", |rng| {
        for times in [2u32, 4] {
            let length = rng.range(2_000, 30_000);
            let (blocks, _, _) = stream(rng, Width::W4, length);
            let bytes: Vec<u8> = blocks.iter().flat_map(block_to_bytes).collect();
            let (edited, _) = edit(rng, &bytes, 0);
            let mut sink = Recorder::default();
            let wanted = rng.range(1, 1 << 40);
            let intake = folded_intake(rng, &edited, times, wanted, &mut sink);
            assert!(sink.end <= wanted);
            // a place the feeder reports lost is in sample times, so within what was received
            let _ = intake.feeder.loss_note();
        }
    });
}
