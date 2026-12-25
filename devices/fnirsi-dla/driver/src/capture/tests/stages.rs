//! The stages on threads (`capture::stages`) give the engine what the intake on one thread
//! gives it: the same edges, the same ends, the same notes, whatever the stream and the pieces.

// sample indices in these tests are far below any integer's limit
#![allow(clippy::cast_possible_truncation)]

use super::*;
use crate::capture::flow::{Tuning, Urgent};
use crate::capture::stages::Outcome;
use logica_fnirsi_dla_protocol::packed::stream_pattern;

fn busy(i: u64) -> u32 {
    (i / 3) as u32
}

fn quiet_then_busy(i: u64) -> u32 {
    if (i / 700).is_multiple_of(3) { (i as u32).wrapping_mul(0x9E37_79B9) } else { 0xA5A5_A5A5 }
}

/// The stream of `signal` at `width` as blocks.
fn stream(width: Width, signal: fn(u64) -> u32, samples: u64, trigger_at: Option<u64>) -> Vec<Packed> {
    let mut blocks = Vec::new();
    let mut encoder = Encoder::new(width);
    for index in 0..samples {
        if trigger_at == Some(index) {
            encoder.trigger(&mut |b| blocks.push(*b));
        }
        encoder.push(signal(index), &mut |b| blocks.push(*b));
    }
    encoder.finish(&mut |b| blocks.push(*b));
    blocks
}

fn bytes_of(blocks: &[Packed]) -> Vec<u8> {
    blocks.iter().flat_map(block_to_bytes).collect()
}

/// What the intake on one thread made of `bytes`, cut into `pieces`.
fn on_one_thread(
    width: Width,
    rule: StartRule,
    lines: &[u32],
    wanted: Sample,
    bytes: &[u8],
    pieces: usize,
) -> (Recorder, Feeder, bool, Option<String>) {
    let feeder = Feeder::new(lines.to_vec(), lines.iter().map(|&l| info(l)).collect(), 1e6, wanted);
    let mut intake = Intake::new(width, rule, feeder);
    let mut sink = Recorder::default();
    let mut error = None;
    for part in bytes.chunks(pieces) {
        if intake.feeder.done() {
            break;
        }
        if let Err(e) = intake.push(part, &mut sink) {
            error = Some(e.0);
            break;
        }
    }
    let fired = intake.fired();
    (sink, intake.feeder, fired, error)
}

/// The same through the stages.
fn on_threads(
    width: Width,
    rule: StartRule,
    lines: &[u32],
    wanted: Sample,
    bytes: &[u8],
    pieces: usize,
) -> (Recorder, Feeder, bool, Option<String>) {
    let feeder = Feeder::new(lines.to_vec(), lines.iter().map(|&l| info(l)).collect(), 1e6, wanted);
    let mut sink = Recorder::default();
    let ((), outcome) = crate::capture::stages::run(width, rule, feeder, &mut sink, |feed| {
        for part in bytes.chunks(pieces) {
            if !feed.push(part) {
                break;
            }
            // as the capture's read loop does: it stops once the samples asked for are all there
            // (the stages are a little behind, so wait for them where the one thread need not)
            feed.settle();
            if feed.done() {
                break;
            }
        }
    });
    (sink, outcome.feeder, outcome.fired, outcome.error.map(|e| e.0))
}

fn same(
    a: &(Recorder, Feeder, bool, Option<String>),
    b: &(Recorder, Feeder, bool, Option<String>),
    what: &str,
) {
    assert_eq!(a.0.initial, b.0.initial, "{what}: initial levels");
    assert_eq!(a.0.edges, b.0.edges, "{what}: edges");
    assert_eq!(a.0.end, b.0.end, "{what}: end");
    assert_eq!(a.0.trigger, b.0.trigger, "{what}: trigger");
    assert_eq!(a.1.samples(), b.1.samples(), "{what}: samples");
    assert_eq!(a.1.loss_note(), b.1.loss_note(), "{what}: loss note");
    assert_eq!(a.1.drop_note(), b.1.drop_note(), "{what}: drop note");
    assert_eq!(a.1.lost, b.1.lost, "{what}: losses");
    assert_eq!((a.1.dropped, a.1.drops, a.1.first_drop), (b.1.dropped, b.1.drops, b.1.first_drop), "{what}");
    assert_eq!(a.2, b.2, "{what}: fired");
    assert_eq!(a.3, b.3, "{what}: error");
}

fn lines_of(width: Width) -> Vec<u32> {
    (0..width.bits()).collect()
}

const WIDTHS: [Width; 4] = [Width::W4, Width::W8, Width::W16, Width::W32];
type Signal = fn(u64) -> u32;

const SIGNALS: [(&str, Signal); 3] =
    [("pattern", stream_pattern), ("plain", busy), ("mixed", quiet_then_busy)];

#[test]
fn every_width_packed_and_plain_gives_the_same_edges_on_threads_as_on_one() {
    for width in WIDTHS {
        for (name, signal) in SIGNALS {
            let blocks = stream(width, signal, 40_000, None);
            let bytes = bytes_of(&blocks);
            for pieces in [1_000, 1_024, 4_096, 350 * 1_024] {
                let lines = lines_of(width);
                let one = on_one_thread(width, StartRule::FromZero, &lines, 40_000, &bytes, pieces);
                let many = on_threads(width, StartRule::FromZero, &lines, 40_000, &bytes, pieces);
                same(&one, &many, &format!("{width:?} {name} in pieces of {pieces}"));
                assert_eq!(one.0.end, 40_000);
            }
        }
    }
}

#[test]
fn a_capture_that_asks_for_fewer_samples_ends_at_them_the_same_way() {
    for width in WIDTHS {
        let blocks = stream(width, busy, 30_000, None);
        let bytes = bytes_of(&blocks);
        for wanted in [1, 999, 10_000, 29_999] {
            let lines = lines_of(width);
            let one = on_one_thread(width, StartRule::FromZero, &lines, wanted, &bytes, 3_000);
            let many = on_threads(width, StartRule::FromZero, &lines, wanted, &bytes, 3_000);
            same(&one, &many, &format!("{width:?} wanted {wanted}"));
            assert_eq!(many.1.samples(), wanted);
        }
    }
}

/// Damage a stream in the ways a link does: lost blocks, flipped bytes, bytes that are not a
/// block, and a stream cut inside a block.
pub(super) fn damaged(bytes: &[u8], seed: u64) -> Vec<u8> {
    let mut state = seed;
    let mut next = move || {
        state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (state >> 33) as usize
    };
    let mut out = Vec::new();
    for (n, block) in bytes.chunks(BLOCK_BYTES).enumerate() {
        match next() % 11 {
            0 if n > 0 => {} // the block did not arrive
            1 => {
                let mut b = block.to_vec();
                let at = next() % b.len();
                b[at] ^= 0x5A; // damaged: the checksum no longer agrees
                out.extend(b);
            }
            2 => {
                out.extend((0..next() % 300 + 1).map(|_| next() as u8)); // not a block, before one
                out.extend(block);
            }
            3 if n > 0 => out.extend(&block[..next() % (BLOCK_BYTES - 1) + 1]), // a block that is cut
            _ => out.extend(block),
        }
    }
    out
}

#[test]
fn lost_damaged_and_cut_blocks_and_stray_bytes_come_out_the_same_on_threads() {
    for width in WIDTHS {
        for (name, signal) in SIGNALS {
            let blocks = stream(width, signal, 60_000, None);
            let bytes = bytes_of(&blocks);
            for seed in 1..=6 {
                let bytes = damaged(&bytes, seed);
                for pieces in [333, 1_024, 70_000] {
                    let lines = lines_of(width);
                    let one = on_one_thread(width, StartRule::FromZero, &lines, 60_000, &bytes, pieces);
                    let many = on_threads(width, StartRule::FromZero, &lines, 60_000, &bytes, pieces);
                    same(&one, &many, &format!("{width:?} {name} seed {seed} pieces {pieces}"));
                    let l = &one.1.lost;
                    assert!(
                        l.places > 0 && l.skipped_bytes > 0 && l.refused + l.places > 1,
                        "the damage shows in what is lost, or the test tests nothing"
                    );
                }
            }
        }
    }
}

#[test]
fn a_stream_cut_in_the_middle_of_a_block_keeps_what_came_before() {
    for width in WIDTHS {
        let blocks = stream(width, busy, 20_000, None);
        let bytes = bytes_of(&blocks);
        for cut in [BLOCK_BYTES * 3 + 1, BLOCK_BYTES * 3 + 500, BLOCK_BYTES * 3 - 1] {
            let lines = lines_of(width);
            let one = on_one_thread(width, StartRule::FromZero, &lines, 20_000, &bytes[..cut], 777);
            let many = on_threads(width, StartRule::FromZero, &lines, 20_000, &bytes[..cut], 777);
            same(&one, &many, &format!("{width:?} cut at {cut}"));
            assert!(many.1.samples() > 0);
        }
    }
}

#[test]
fn a_stream_with_a_trigger_and_a_lost_first_block_places_it_the_same() {
    for width in WIDTHS {
        let blocks = stream(width, busy, 20_000, Some(9_000));
        let rule = StartRule::BeforeTrigger(2_000);
        for lost in [None, Some(0), Some(1)] {
            let bytes: Vec<u8> = blocks
                .iter()
                .enumerate()
                .filter(|&(n, _)| Some(n) != lost)
                .flat_map(|(_, b)| block_to_bytes(b))
                .collect();
            let lines = lines_of(width);
            let one = on_one_thread(width, rule, &lines, 5_000, &bytes, 2_048);
            let many = on_threads(width, rule, &lines, 5_000, &bytes, 2_048);
            same(&one, &many, &format!("{width:?} lost {lost:?}"));
        }
    }
}

#[test]
fn a_stream_that_is_nothing_but_garbage_fails_once_with_the_reason_and_leaves_no_thread() {
    let garbage: Vec<u8> =
        (0..3 * 1_024 * 1_024u32).map(|i| (i.wrapping_mul(2_654_435_761) >> 24) as u8).collect();
    let lines = lines_of(Width::W8);
    let one = on_one_thread(Width::W8, StartRule::FromZero, &lines, 1_000, &garbage, 100_000);
    let many = on_threads(Width::W8, StartRule::FromZero, &lines, 1_000, &garbage, 100_000);
    assert!(many.3.as_deref().is_some_and(|e| e.contains("could not be read on")));
    // one thread stops at the first piece that fails, the stages a little later: both fail
    // with the same reason
    assert_eq!(one.3, many.3);
}

/// A sink that fails after some edges.
struct Fails {
    after: usize,
    seen: usize,
}

impl BlockSink for Fails {
    fn begin(&mut self, _: &[ChannelInfo], _: &[Level], _: f64) -> Result<(), DeviceError> {
        Ok(())
    }
    fn block(&mut self, _: Block<'_>) -> Result<(), DeviceError> {
        self.seen += 1;
        if self.seen > self.after { Err(DeviceError::new("The engine took no more.")) } else { Ok(()) }
    }
    fn note(&mut self, _: Note) {}
}

#[test]
fn a_sink_that_fails_ends_every_stage_and_reads_stop_with_its_reason() {
    let blocks = stream(Width::W16, busy, 400_000, None);
    let bytes = bytes_of(&blocks);
    let lines = lines_of(Width::W16);
    let feeder = Feeder::new(lines.clone(), lines.iter().map(|&l| info(l)).collect(), 1e6, u64::MAX >> 12);
    let mut sink = Fails { after: 5, seen: 0 };
    let mut pushed = 0;
    let ((), outcome) =
        crate::capture::stages::run(Width::W16, StartRule::FromZero, feeder, &mut sink, |feed| {
            // far more than the queues hold: the failure must reach this loop
            'reads: for _ in 0..200 {
                for part in bytes.chunks(50_000) {
                    if !feed.push(part) {
                        break 'reads;
                    }
                    pushed += 1;
                }
            }
        });
    assert_eq!(outcome.error.unwrap().0, "The engine took no more.");
    assert!(pushed < 200 * 9, "the reads were held back and then stopped, not run to the end");
    // a capture that failed says how far it was all the same
    assert!(outcome.flow.link.reads > pushed as u64 && outcome.flow.queues[0].most > 0);
}

#[test]
fn many_pieces_through_small_queues_do_not_deadlock_and_keep_their_order() {
    // far more bytes than the queues hold, so every stage waits on the next many times
    let samples = 12_000_000u64;
    let width = Width::W8;
    let mut blocks = stream(width, busy, 3_000_000, None);
    let one_round = bytes_of(&blocks);
    blocks.clear();
    let lines = lines_of(width);
    let feeder = Feeder::new(lines.clone(), lines.iter().map(|&l| info(l)).collect(), 1e6, samples);
    let mut sink = Counts::default();
    let ((), outcome) = crate::capture::stages::run(width, StartRule::FromZero, feeder, &mut sink, |feed| {
        for part in one_round.chunks(100_000) {
            assert!(feed.push(part));
        }
    });
    assert!(outcome.error.is_none());
    assert_eq!(outcome.feeder.samples(), 3_000_000);
    assert_eq!(sink.last_end, 3_000_000);
    assert!(sink.in_order);
}

/// `busy` through the stages with `tuning`, the reading thread not waiting for them.
fn tuned(tuning: Tuning) -> (Counts, Outcome) {
    let width = Width::W8;
    let bytes = bytes_of(&stream(width, busy, 3_000_000, None));
    let lines = lines_of(width);
    let feeder = Feeder::new(lines.clone(), lines.iter().map(|&l| info(l)).collect(), 1e6, 12_000_000);
    let mut sink = Counts::default();
    let ((), outcome) =
        crate::capture::stages::run_tuned(width, StartRule::FromZero, feeder, &mut sink, tuning, |feed| {
            for part in bytes.chunks(4_096) {
                if !feed.push(part) {
                    break;
                }
            }
        });
    (sink, outcome)
}

#[test]
fn a_small_first_queue_holds_the_reads_back_and_a_large_one_takes_them_and_no_sample_is_lost() {
    let small = tuned(Tuning { first_queue: 8_192, ..Tuning::default() });
    let large = tuned(Tuning { first_queue: 1 << 30, ..Tuning::default() });
    for (sink, outcome) in [&small, &large] {
        assert!(outcome.error.is_none());
        assert_eq!((sink.last_end, sink.in_order), (3_000_000, true));
    }
    let (small, large) = (small.1.flow.queues[0], large.1.flow.queues[0]);
    assert_eq!((small.capacity, small.most), (8_192, 8_192));
    assert!(small.full.times > 0, "{small:?}");
    assert_eq!(large.full.times, 0, "{large:?}");
}

#[test]
fn urgent_threads_make_the_same_capture_or_say_why_they_cannot() {
    for urgent in [Urgent::Link, Urgent::All] {
        let (sink, outcome) = tuned(Tuning { urgent, ..Tuning::default() });
        if cfg!(target_os = "macos") {
            assert!(outcome.error.is_none());
            assert_eq!((sink.last_end, sink.in_order), (3_000_000, true));
        } else {
            assert!(outcome.error.unwrap().0.contains("could not be made urgent"));
        }
    }
}

#[derive(Default)]
struct Counts {
    last_end: Sample,
    last_edge: Vec<Sample>,
    in_order: bool,
    started: bool,
}

impl BlockSink for Counts {
    fn begin(&mut self, channels: &[ChannelInfo], _: &[Level], _: f64) -> Result<(), DeviceError> {
        self.last_edge = vec![0; channels.len()];
        self.in_order = true;
        self.started = true;
        Ok(())
    }
    fn block(&mut self, b: Block<'_>) -> Result<(), DeviceError> {
        match b {
            Block::Transitions { slot, edges } => {
                self.in_order &= edges[0] >= self.last_edge[slot] && edges.windows(2).all(|w| w[0] < w[1]);
                self.last_edge[slot] = *edges.last().unwrap();
            }
            Block::Advance { end } => {
                self.in_order &= end > self.last_end;
                self.last_end = end;
            }
            _ => {}
        }
        Ok(())
    }
    fn note(&mut self, _: Note) {}
}
