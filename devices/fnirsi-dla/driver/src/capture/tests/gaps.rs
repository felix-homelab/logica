//! What is missing in a stream is said when it is found (`BlockSink::gap`), before the samples behind
//! it go on: dropped in the analyser or lost on the way, at the capture's start, before a trigger, in
//! folded samples and at the capture's end. That each comes in time and in order is checked by
//! [`Recorder`] in every test of a capture, and that both intakes say the same in `stages.rs`.

use super::*;

/// 8 lines, line 0 changing every 7 samples, with `dropped` samples missing where it says.
fn blocks_with(samples: u64, dropped: &[(u64, u64)], trigger_at: Option<u64>) -> Vec<Packed> {
    let mut blocks = Vec::new();
    let mut encoder = Encoder::new(Width::W8);
    let mut index = 0;
    while index < samples {
        if let Some(&(_, count)) = dropped.iter().find(|gap| gap.0 == index) {
            encoder.drop_samples(count, &mut |block| blocks.push(*block));
            index += count;
        }
        if trigger_at == Some(index) {
            encoder.trigger(&mut |block| blocks.push(*block));
        }
        encoder.push(u32::from(index / 7 % 2 == 1), &mut |block| blocks.push(*block));
        index += 1;
    }
    encoder.finish(&mut |block| blocks.push(*block));
    blocks
}

fn feeder(wanted: Sample) -> Feeder {
    Feeder::new(vec![0], vec![info(0)], 1e6, wanted)
}

/// What the sink got of `blocks`, one at a time, and what the feeder counted.
fn through(blocks: &[Packed], rule: StartRule, feeder: Feeder) -> (Recorder, Feeder) {
    let mut intake = Intake::new(Width::W8, rule, feeder);
    let mut sink = Recorder::default();
    for block in blocks {
        intake.push(&block_to_bytes(block), &mut sink).unwrap();
    }
    (sink, intake.feeder)
}

/// The first sample of a block and how many it has.
fn extent(blocks: &[Packed], number: usize) -> (u64, u64) {
    let first = |block: &Packed| u64::from(block[2]) | u64::from(block[3]) << 32;
    (first(&blocks[number]), first(&blocks[number + 1]) - first(&blocks[number]))
}

#[test]
fn a_gap_is_said_with_the_block_behind_it_and_not_at_the_end() {
    let blocks = blocks_with(30_000, &[(10_000, 400), (20_000, 50)], None);
    let mut intake = Intake::new(Width::W8, StartRule::FromZero, feeder(30_000));
    let mut sink = Recorder::default();
    let mut known = Vec::new();
    for block in &blocks {
        intake.push(&block_to_bytes(block), &mut sink).unwrap();
        if known.last() != Some(&sink.gaps.len()) {
            known.push(sink.gaps.len());
            let reached = [9_999, 10_400, 20_050][sink.gaps.len()];
            assert!(sink.end > reached || sink.gaps.is_empty(), "{} gaps at {}", sink.gaps.len(), sink.end);
        }
    }
    assert_eq!(known, [0, 1, 2], "one after the other");
    assert_eq!(sink.gaps, [(10_000, 400), (20_000, 50)]);
    assert_eq!((intake.feeder.dropped, intake.feeder.drops), (450, 2), "as the note says");
    assert!(sink.notes.is_empty());
}

#[test]
fn a_stream_without_a_loss_says_no_gap() {
    let (sink, feeder) = through(&blocks_with(20_000, &[], None), StartRule::FromZero, feeder(20_000));
    assert_eq!((sink.end, sink.gaps.len()), (20_000, 0));
    assert!(feeder.drop_note().is_none() && feeder.loss_note().is_none());
}

#[test]
fn a_lost_first_block_is_a_gap_from_the_captures_first_sample() {
    let blocks = blocks_with(20_000, &[], None);
    let (at, samples) = extent(&blocks, 0);
    let (sink, feeder) = through(&blocks[1..], StartRule::FromZero, feeder(20_000));
    assert_eq!(sink.gaps, [(at, samples)]);
    assert_eq!((feeder.lost.samples, feeder.lost.first), (samples, Some(0)));
}

#[test]
fn what_is_missing_before_the_start_is_known_is_said_in_order_once_it_is() {
    // the trigger's block says where the capture begins: 9,000 samples before it
    let blocks = blocks_with(20_000, &[], Some(9_000));
    let rule = StartRule::BeforeTrigger(9_000);
    let trigger = (0..blocks.len()).find(|&n| extent(&blocks, n).0 == 9_000).unwrap();
    assert!(trigger > 3, "{trigger} blocks before it");
    let missing = [0, 2, trigger + 1];
    let came: Vec<Packed> = blocks
        .iter()
        .enumerate()
        .filter(|(number, _)| !missing.contains(number))
        .map(|(_, block)| *block)
        .collect();
    let (sink, feeder) = through(&came, rule, feeder(20_000));
    assert_eq!(sink.gaps, missing.map(|number| extent(&blocks, number)));
    assert_eq!(sink.gaps.iter().map(|gap| gap.1).sum::<u64>(), feeder.lost.samples);
    assert_eq!(sink.trigger, Some(9_000));
}

#[test]
fn only_what_the_capture_keeps_is_said() {
    // the capture begins 5,000 samples into the stream and is 10,000 long
    let drops = [(1_000, 100), (4_900, 300), (8_000, 40), (14_900, 500), (18_000, 10)];
    let blocks = blocks_with(20_000, &drops, None);
    let (sink, feeder) = through(&blocks, StartRule::FromZero, feeder(10_000).skipping(5_000));
    assert_eq!(sink.gaps, [(0, 200), (3_000, 40), (9_900, 100)]);
    assert_eq!((feeder.dropped, feeder.drops), (340, 3));
    assert_eq!(sink.end, 10_000);
}
