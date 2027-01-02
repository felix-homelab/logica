//! The stages on threads (`capture::stages`) give the engine what the intake on one thread
//! gives it: the same edges, the same ends, the same notes, whatever the stream and the pieces.

// sample indices in these tests are far below any integer's limit
#![allow(clippy::cast_possible_truncation)]

use super::*;
use logica_fnirsi_dla_protocol::packed::{ChangesEncoder, Sequencer, crc32, holds_changes, stream_pattern};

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
    assert_eq!(a.0.gaps, b.0.gaps, "{what}: gaps");
    let missing: u64 = a.0.gaps.iter().map(|gap| gap.1).sum();
    assert_eq!(missing, a.1.lost.samples + a.1.dropped, "{what}: as many as the notes say");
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

/// The block behind a gap is so long that its first samples go to the sink before its last ones are
/// fed: the gap has to be said before that ([`Recorder`] checks it).
#[test]
fn a_gap_is_said_before_a_long_block_behind_it_goes_on() {
    let (mut blocks, mut encoder) = (Vec::new(), Encoder::new(Width::W16));
    for index in 0..1_000u64 {
        encoder.push(busy(index) * 0x1111, &mut |b| blocks.push(*b));
    }
    encoder.drop_samples(500, &mut |b| blocks.push(*b));
    let before = blocks.len();
    for index in 1_500..60_000u64 {
        encoder.push(if index / 200 % 2 == 0 { 0 } else { 0xFFFF }, &mut |b| blocks.push(*b));
    }
    encoder.finish(&mut |b| blocks.push(*b));
    assert!(blocks.len() - before <= 3, "long blocks: {}", blocks.len() - before);
    let (bytes, lines) = (bytes_of(&blocks), lines_of(Width::W16));
    let one = on_one_thread(Width::W16, StartRule::FromZero, &lines, 60_000, &bytes, bytes.len());
    let many = on_threads(Width::W16, StartRule::FromZero, &lines, 60_000, &bytes, bytes.len());
    same(&one, &many, "a long block");
    assert_eq!(one.0.gaps, [(1_000, 500)]);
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

#[test]
fn a_drop_is_reported_for_what_the_capture_holds_of_it_wherever_the_capture_ends() {
    // 3,000 samples, 1,000 dropped, `after` more; the capture is stopped by hand after `blocks` blocks
    // (a ring capture always is), or full after `wanted` samples
    const NO_END: Sample = 1 << 40;
    for width in [Width::W4, Width::W8, Width::W16, Width::W32] {
        let stream = |after: u64| {
            let (mut blocks, mut encoder) = (Vec::new(), Encoder::new(width));
            for index in 0..3_000 {
                encoder.push(busy(index), &mut |b| blocks.push(*b));
            }
            encoder.drop_samples(1_000, &mut |b| blocks.push(*b));
            let before = blocks.len();
            for index in 4_000..4_000 + after {
                encoder.push(busy(index), &mut |b| blocks.push(*b));
            }
            encoder.finish(&mut |b| blocks.push(*b));
            (blocks, before)
        };
        let (blocks, before) = stream(20_000);
        let first_after = blocks[before + 1..]
            .first()
            .map(|next| u64::from(next[2]) | u64::from(next[3]) << 32)
            .expect("more than one block after the drop");
        let (empty_last, _) = stream(0);
        for (what, blocks, wanted, end, dropped) in [
            ("stopped during the drop", &blocks[..before], NO_END, 3_000, 0),
            ("stopped by the design during the drop", &empty_last[..], NO_END, 3_000, 0),
            ("stopped after the drop", &blocks[..=before], NO_END, first_after, 1_000),
            ("full before the drop", &blocks[..], 3_000, 3_000, 0),
            ("full with the drop's first sample", &blocks[..], 3_001, 3_001, 1),
            ("full with the drop's last sample", &blocks[..], 4_000, 4_000, 1_000),
            ("full after the drop", &blocks[..], 4_001, 4_001, 1_000),
        ] {
            let bytes = bytes_of(blocks);
            for pieces in [BLOCK_BYTES, 7 * BLOCK_BYTES + 100] {
                let one = on_one_thread(width, StartRule::FromZero, &lines_of(width), wanted, &bytes, pieces);
                let many = on_threads(width, StartRule::FromZero, &lines_of(width), wanted, &bytes, pieces);
                same(&one, &many, what);
                let place = (dropped > 0).then_some(3_000);
                assert_eq!((one.1.dropped, one.1.first_drop), (dropped, place), "{width:?}, {what}");
                assert_eq!(one.1.samples(), end, "{width:?}, {what}");
            }
        }
    }
}

/// The stream of `signal` at `width` as blocks of changes, with a cut before word `trigger_at`.
fn changed_stream(width: Width, signal: fn(u64) -> u32, words: u64, trigger_at: Option<u64>) -> Vec<Packed> {
    let mut blocks = Vec::new();
    let mut encoder = ChangesEncoder::new(width, 1 << 17);
    let (bits, in_word) = (width.bits(), u64::from(32 / width.bits()));
    for word in 0..words {
        if trigger_at == Some(word) {
            encoder.cut(&mut |b| blocks.push(*b));
        }
        let samples = (0..in_word).fold(0, |all, place| {
            all | (signal(word * in_word + place) & width.mask()) << (u64::from(bits) * place)
        });
        encoder.push(samples, word, &mut |b| blocks.push(*b));
    }
    encoder.finish(&mut |b| blocks.push(*b));
    blocks
}

/// A change in nearly every word, and stretches that hardly change.
fn dense_then_sparse(i: u64) -> u32 {
    if (i / 40_000).is_multiple_of(2) { (i / 3) as u32 } else { (i / 5_000) as u32 }
}

// a busy stream's blocks of changes are read on two threads and go on as words; the intake on one
// thread reads each in turn as runs, and the engine must not see a difference
#[test]
fn a_busy_stream_of_changes_gives_the_same_edges_on_threads_as_on_one() {
    for width in WIDTHS {
        let lines = lines_of(width);
        let samples = 300_000;
        let words = samples / u64::from(32 / width.bits());
        for trigger in [None, Some(words / 2)] {
            let whole = changed_stream(width, dense_then_sparse, words, trigger);
            assert!(whole.iter().filter(|b| holds_changes(b)).count() > 64, "enough to read ahead");
            // a block lost, one damaged in its contents, one whose checksum is wrong
            let mut hurt = whole.clone();
            let changes: Vec<usize> = (1..hurt.len()).filter(|&at| holds_changes(&hurt[at])).collect();
            let (lost, malformed, damaged) = (changes[3], changes[20], changes[40]);
            hurt[damaged][8] ^= 1;
            hurt[malformed][254] = (hurt[malformed][254] & !0xFF) | 251;
            hurt[malformed][255] = crc32(&hurt[malformed][..255]);
            hurt.remove(lost);
            for (what, blocks) in [("whole", &whole), ("hurt", &hurt)] {
                let bytes = bytes_of(blocks);
                let rule = StartRule::FromZero;
                let feeder = || {
                    let infos = lines.iter().map(|&l| info(l)).collect();
                    Feeder::new(lines.clone(), infos, 1e6, samples * 3 / 4)
                };
                let mut intake = Intake::new(width, rule, feeder()).reading_changes(true);
                let mut one = Recorder::default();
                for part in bytes.chunks(1 << 20) {
                    if !intake.feeder.done() {
                        intake.push(part, &mut one).unwrap();
                    }
                }
                let fired = intake.fired();
                let mut many = Recorder::default();
                let sequencer = Sequencer::with_start(width, rule).reading_changes(true);
                let ((), outcome) =
                    crate::capture::stages::run_with(sequencer, feeder(), &mut many, |feed| {
                        assert!(feed.push(&bytes));
                    });
                same(
                    &(one, intake.feeder, fired, None),
                    &(many, outcome.feeder, outcome.fired, outcome.error.map(|e| e.0)),
                    &format!("{width:?} {what}, trigger {trigger:?}"),
                );
            }
        }
    }
}
