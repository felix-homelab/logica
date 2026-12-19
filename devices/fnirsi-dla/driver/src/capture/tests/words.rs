//! Busy blocks go to the engine as the bits of each channel, many samples a step (`Feeder::block`).
//! They must give what the same stream gives as edges, one run at a time (`Feeder::edges_only`),
//! sample for sample: through a sink that keeps edges, and through the capture store itself.

// sample indices in these tests are far below any integer's limit
#![allow(clippy::cast_possible_truncation)]

use super::*;
use logica_core::lacap::StoreTarget;
use logica_device::StoreSink;
use logica_fnirsi_dla_protocol::packed::stream_pattern;

/// A seeded generator, as the fuzz tests have.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        self.0 >> 33
    }
}

/// Samples whose runs are short for a while, then long, so that blocks fall on both sides of
/// the run length where bits give way to edges, and runs end exactly at block ends.
fn varied(rng: &mut Rng, length: usize, mask: u32) -> Vec<u32> {
    let mut out = Vec::with_capacity(length);
    let mut value = 0u32;
    while out.len() < length {
        let (longest, stretch) = match rng.next() % 4 {
            0 => (3, 5_000),
            1 => (70, 3_000),
            2 => (6_000, 12_000),
            _ => (1, 2_500),
        };
        let stop = out.len() + stretch;
        while out.len() < stop.min(length) {
            value = (value ^ (rng.next() as u32 | 1)) & mask;
            let run = 1 + rng.next() as usize % longest;
            out.extend(std::iter::repeat_n(value, run.min(length - out.len())));
        }
    }
    out
}

fn bytes_of_samples(width: Width, samples: &[u32]) -> Vec<u8> {
    let mut bytes = Vec::new();
    let mut encoder = Encoder::new(width);
    for &sample in samples {
        encoder.push(sample, &mut |block| bytes.extend(block_to_bytes(block)));
    }
    encoder.finish(&mut |block| bytes.extend(block_to_bytes(block)));
    bytes
}

fn through(
    width: Width,
    lines: &[u32],
    wanted: Sample,
    bytes: &[u8],
    pieces: usize,
    edges_only: bool,
) -> (Recorder, Intake) {
    let mut feeder = Feeder::new(lines.to_vec(), lines.iter().map(|&l| info(l)).collect(), 1e6, wanted);
    if edges_only {
        feeder = feeder.edges_only();
    }
    let mut intake = Intake::new(width, StartRule::FromZero, feeder);
    let mut sink = Recorder::default();
    for part in bytes.chunks(pieces) {
        if intake.feeder.done() {
            break;
        }
        intake.push(part, &mut sink).unwrap();
    }
    (sink, intake)
}

fn the_same(width: Width, lines: &[u32], wanted: Sample, bytes: &[u8], pieces: usize, what: &str) {
    let (words, a) = through(width, lines, wanted, bytes, pieces, false);
    let (edges, b) = through(width, lines, wanted, bytes, pieces, true);
    assert_eq!(words.initial, edges.initial, "{what}: initial levels");
    assert_eq!(words.edges, edges.edges, "{what}: edges");
    assert_eq!(words.end, edges.end, "{what}: end");
    assert_eq!(a.feeder.samples(), b.feeder.samples(), "{what}: samples");
    assert_eq!(a.feeder.loss_note(), b.feeder.loss_note(), "{what}: loss note");
    assert_eq!(a.feeder.drop_note(), b.feeder.drop_note(), "{what}: drop note");
}

#[test]
fn bits_and_edges_give_the_same_levels_for_runs_of_every_length_and_every_set_of_lines() {
    let sets: [(Width, &[u32]); 5] = [
        (Width::W4, &[0, 1, 2, 3]),
        (Width::W4, &[1, 3]),
        (Width::W8, &[0, 1, 2, 3, 4, 5, 6, 7]),
        (Width::W8, &[0, 2, 7]),
        (Width::W8, &[5]),
    ];
    for (width, lines) in sets {
        let mask = width.mask();
        for seed in 1..=4 {
            let samples = varied(&mut Rng(seed), 60_000, mask);
            let bytes = bytes_of_samples(width, &samples);
            for pieces in [1_000, 1_024, 5_000, 1 << 20] {
                the_same(
                    width,
                    lines,
                    60_000,
                    &bytes,
                    pieces,
                    &format!("{width:?} {lines:?} seed {seed} pieces {pieces}"),
                );
            }
        }
    }
}

#[test]
fn the_levels_are_what_the_samples_were_at_every_sample() {
    // the truth, not the edge path: each line's level at every sample against the input
    for width in [Width::W4, Width::W8] {
        let samples: Vec<u32> = (0..9_000u64).map(|i| stream_pattern(i) & width.mask()).collect();
        let lines: Vec<u32> = (0..width.bits()).collect();
        let bytes = bytes_of_samples(width, &samples);
        let (sink, _) = through(width, &lines, 9_000, &bytes, 700, false);
        assert_eq!(sink.end, 9_000);
        for (slot, &line) in lines.iter().enumerate() {
            let mut level = sink.initial[slot] == Level::High;
            let mut edges = sink.edges[slot].iter().peekable();
            for (at, &sample) in samples.iter().enumerate() {
                if edges.peek() == Some(&&(at as u64)) {
                    level = !level;
                    edges.next();
                }
                assert_eq!(level, sample >> line & 1 == 1, "{width:?} line {line} at sample {at}");
            }
        }
    }
}

#[test]
fn a_capture_that_asks_for_fewer_samples_stops_inside_a_run_and_inside_the_buffer() {
    // the buffer holds 16,384 samples, a block 1,000 to 2,000: ends before, at and past each
    for width in [Width::W4, Width::W8] {
        let samples: Vec<u32> = (0..40_000u64).map(|i| ((i / 3) as u32) & width.mask()).collect();
        let bytes = bytes_of_samples(width, &samples);
        let lines: Vec<u32> = (0..width.bits()).collect();
        for wanted in
            [1, 2, 3, 63, 64, 65, 999, 1_000, 1_001, 2_000, 2_001, 16_383, 16_384, 16_385, 32_768, 39_999]
        {
            the_same(width, &lines, wanted, &bytes, 3_000, &format!("{width:?} wanted {wanted}"));
        }
    }
}

#[test]
fn lost_and_damaged_blocks_leave_the_same_levels_as_edges_do() {
    for width in [Width::W4, Width::W8] {
        let lines: Vec<u32> = (0..width.bits()).collect();
        let samples = varied(&mut Rng(9), 80_000, width.mask());
        let bytes = bytes_of_samples(width, &samples);
        for seed in 1..=8 {
            let damaged = super::stages::damaged(&bytes, seed);
            for pieces in [333, 1_024, 90_000] {
                the_same(width, &lines, 80_000, &damaged, pieces, &format!("{width:?} seed {seed} {pieces}"));
            }
        }
    }
}

#[test]
fn a_run_that_ends_a_block_and_one_that_spans_the_blocks_edges_are_the_same_too() {
    // every possible alignment of the sample at which the value changes against the block
    for width in [Width::W4, Width::W8] {
        let lines: Vec<u32> = (0..width.bits()).collect();
        let per_block = width.plain_samples() as u64;
        for shift in [0, 1, 2, per_block / 2, per_block - 1, per_block, per_block + 1] {
            let samples: Vec<u32> =
                (0..per_block * 4).map(|i| (((i + shift) / 7) as u32) & width.mask()).collect();
            let bytes = bytes_of_samples(width, &samples);
            the_same(width, &lines, samples.len() as u64, &bytes, 1_024, &format!("{width:?} shift {shift}"));
        }
    }
}

#[test]
fn only_channels_that_change_in_a_stretch_are_sent_as_bits() {
    // line 2 never changes: no bits for it, yet its level is held to the end (an advance)
    struct Counts {
        bits: Vec<u64>,
        edges: usize,
        end: Sample,
    }
    impl BlockSink for Counts {
        fn begin(&mut self, _: &[ChannelInfo], initial: &[Level], _: f64) -> Result<(), DeviceError> {
            self.bits = vec![0; initial.len()];
            Ok(())
        }
        fn block(&mut self, block: Block<'_>) -> Result<(), DeviceError> {
            match block {
                Block::Bits { slot, count, .. } => self.bits[slot] += count,
                Block::Transitions { edges, .. } => self.edges += edges.len(),
                Block::Advance { end } => self.end = end,
                Block::Packed { .. } => unreachable!(),
            }
            Ok(())
        }
        fn note(&mut self, _: Note) {}
    }
    let samples: Vec<u32> = (0..8_000u64).map(|i| (i % 2) as u32 | 0b100).collect();
    let bytes = bytes_of_samples(Width::W4, &samples);
    let lines = vec![0, 2];
    let feeder = Feeder::new(lines.clone(), lines.iter().map(|&l| info(l)).collect(), 1e6, 8_000);
    let mut intake = Intake::new(Width::W4, StartRule::FromZero, feeder);
    let mut sink = Counts { bits: Vec::new(), edges: 0, end: 0 };
    intake.push(&bytes, &mut sink).unwrap();
    // the first block waits for the capture's start, which only it can say, and goes as edges
    assert_eq!(sink.bits[0], 6_000, "the line that toggles goes as bits");
    assert_eq!(sink.bits[1], 0, "the one that holds its level costs nothing");
    assert_eq!((sink.edges, sink.end), (1_999, 8_000));
}

#[test]
fn lines_above_the_eighth_and_quiet_signals_keep_going_as_edges() {
    struct EdgesOnly;
    impl BlockSink for EdgesOnly {
        fn begin(&mut self, _: &[ChannelInfo], _: &[Level], _: f64) -> Result<(), DeviceError> {
            Ok(())
        }
        fn block(&mut self, block: Block<'_>) -> Result<(), DeviceError> {
            assert!(!matches!(block, Block::Bits { .. }), "no bits here");
            Ok(())
        }
        fn note(&mut self, _: Note) {}
    }
    // 16 channels, one of them above the eighth: the feeder cannot hold a sample in a byte
    let samples: Vec<u32> = (0..9_000u64).map(|i| (i % 2) as u32 | ((i % 4 / 2) as u32) << 9).collect();
    let bytes = bytes_of_samples(Width::W16, &samples);
    let lines = vec![0, 9];
    let feeder = Feeder::new(lines.clone(), lines.iter().map(|&l| info(l)).collect(), 1e6, 9_000);
    Intake::new(Width::W16, StartRule::FromZero, feeder).push(&bytes, &mut EdgesOnly).unwrap();
    // 8 channels that stand still for long stretches: runs, so edges
    let samples: Vec<u32> = (0..300_000u64).map(|i| u32::from(i / 5_000 % 2 == 1)).collect();
    let bytes = bytes_of_samples(Width::W8, &samples);
    let lines: Vec<u32> = (0..8).collect();
    let feeder = Feeder::new(lines.clone(), lines.iter().map(|&l| info(l)).collect(), 1e6, 300_000);
    Intake::new(Width::W8, StartRule::FromZero, feeder).push(&bytes, &mut EdgesOnly).unwrap();
}

/// A capture that crosses the store's chunk boundary (2^24 samples) through the real store:
/// the same levels from bits as from edges.
#[test]
fn the_capture_store_holds_the_same_edges_from_bits_as_from_edges_across_a_chunk() {
    let boundary = logica_core::store::CHUNK_SAMPLES;
    let wanted = boundary + 70_000;
    for width in [Width::W4, Width::W8] {
        // a counter every third sample, with a long quiet stretch around the boundary
        let at = |i: u64| -> u32 {
            if (boundary - 20_000..boundary + 3_000).contains(&i) {
                0b101
            } else {
                ((i / 3) as u32) & width.mask()
            }
        };
        let mut bytes = Vec::new();
        let mut encoder = Encoder::new(width);
        for i in 0..wanted {
            encoder.push(at(i), &mut |block| bytes.extend(block_to_bytes(block)));
        }
        encoder.finish(&mut |block| bytes.extend(block_to_bytes(block)));
        let lines: Vec<u32> = (0..width.bits()).collect();
        let store_of = |edges_only: bool| {
            let mut feeder =
                Feeder::new(lines.clone(), lines.iter().map(|&l| info(l)).collect(), 1e6, wanted);
            if edges_only {
                feeder = feeder.edges_only();
            }
            let mut intake = Intake::new(width, StartRule::FromZero, feeder);
            let mut sink = StoreSink::new(StoreTarget::memory());
            for part in bytes.chunks(350 * 1_024) {
                intake.push(part, &mut sink).unwrap();
            }
            let outcome = RunOutcome { samples: wanted, stopped: false };
            let source = logica_core::capture::Source {
                kind: logica_core::capture::SourceKind::Device,
                detail: "t".into(),
            };
            sink.finish(&outcome, source, "test").unwrap().0
        };
        let (words, edges) = (store_of(false), store_of(true));
        assert_eq!(words.sample_count(), wanted);
        for slot in 0..lines.len() {
            let mut from = 0;
            while from < wanted {
                let to = (from + (1 << 20)).min(wanted);
                assert_eq!(
                    words.edges_in(slot, from, to).unwrap(),
                    edges.edges_in(slot, from, to).unwrap(),
                    "{width:?} slot {slot} samples {from} to {to}"
                );
                from = to;
            }
            assert_eq!(words.level_at(slot, 0).unwrap(), edges.level_at(slot, 0).unwrap());
        }
    }
}
