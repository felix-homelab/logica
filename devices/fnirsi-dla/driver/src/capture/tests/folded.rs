//! Captures of 1 and 2 channels at 1 GS/s from the fast design's folded blocks: 4-lane samples
//! that each hold 2 or 4 sample times, which the driver unfolds onto the channels in time order.
//! Every sample is checked against what the channels held, through blocks that carry runs and
//! plain samples, across block and buffer boundaries, with samples dropped, with blocks lost and
//! with a report from before the folds.

#![allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]

use super::*;
use crate::design::{Memory, Mode, Report};
use logica_fnirsi_dla_protocol::packed::Taken;

fn report(folds: bool) -> Report {
    let mode = |lanes, least_divide, only_top, folds| Mode {
        lanes,
        needs_memory: lanes < 32,
        least_divide,
        only_top,
        folds,
    };
    Report {
        name: "fast".to_string(),
        version: [0, 1, 0],
        base_rate_hz: 1_000_000_000,
        most_divide: fpga_wire::MOST_DIVIDE,
        modes: vec![
            mode(4, 2, true, folds),
            mode(8, 4, true, false),
            mode(16, 8, true, false),
            mode(32, 16, true, false),
        ],
        packs: Vec::new(),
        inputs: 32,
        any_inputs: true,
        window_words: Some(4_096),
        memory: Some(Memory { present: true, calibrated: true, mebibytes: 512 }),
        rates_offered: None,
        features: Default::default(),
    }
}

/// A folded stream of 4-lane values: runs of every length, of a constant value, of values whose
/// sample times differ (a run of those is a signal that repeats), and single samples, from a
/// fixed seed.
fn folded_signal(count: usize, seed: u32) -> Vec<u32> {
    let mut state = 0x9E37_79B9_u32 ^ seed;
    let mut next = move || {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        state
    };
    let mut out = Vec::with_capacity(count);
    while out.len() < count {
        let value = next() & 0xF;
        let length = match next() % 6 {
            0 => 1,
            1 => 2 + next() % 3,
            2 => 20 + next() % 60,
            3 => 300 + next() % 700,
            4 => 5_000 + next() % 6_000,
            _ => 1,
        } as usize;
        out.extend(std::iter::repeat_n(value, length.min(count - out.len())));
    }
    out
}

/// A busy signal: a new value at nearly every sample, so that blocks hold plain samples and a
/// block holds about 2,000.
fn busy_signal(count: usize, seed: u32) -> Vec<u32> {
    let mut state = 0x2545_F491_u32 ^ seed;
    (0..count)
        .map(|index| {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            if index % 5 == 4 { 0 } else { state & 0xF }
        })
        .collect()
}

/// The sample times in order, as the design's channels held them: for each time the bits of the
/// channels, lowest first.
fn unfolded(folded: &[u32], times: u32) -> Vec<u32> {
    folded.iter().flat_map(|&value| fpga_wire::unfold(value, times)).collect()
}

fn blocks_of(folded: &[u32]) -> Vec<Packed> {
    let mut blocks = Vec::new();
    let mut encoder = Encoder::new(Width::W4);
    for &value in folded {
        encoder.push(value, &mut |block| blocks.push(*block));
    }
    encoder.finish(&mut |block| blocks.push(*block));
    blocks
}

fn bytes_of(blocks: &[Packed]) -> Vec<u8> {
    blocks.iter().flat_map(block_to_bytes).collect()
}

/// Each slot's level at every one of the first `count` samples.
fn levels(sink: &Recorder, slot: usize, count: usize) -> Vec<bool> {
    let mut level = sink.initial[slot] == Level::High;
    let mut edges = sink.edges[slot].iter().peekable();
    (0..count as u64)
        .map(|at| {
            while edges.peek() == Some(&&at) {
                level = !level;
                edges.next();
            }
            level
        })
        .collect()
}

/// The channels as the capture asked for them, and each one's lane in a sample time: its place
/// among the inputs in order.
fn lanes(channels: &[u32]) -> Vec<u32> {
    let mut sorted = channels.to_vec();
    sorted.sort_unstable();
    channels.iter().map(|channel| sorted.iter().position(|c| c == channel).unwrap() as u32).collect()
}

fn check(sink: &Recorder, channels: &[u32], reference: &[u32], what: &str) {
    for (slot, lane) in lanes(channels).into_iter().enumerate() {
        let seen = levels(sink, slot, reference.len());
        for (at, (&level, &sample)) in seen.iter().zip(reference).enumerate() {
            assert_eq!(level, sample >> lane & 1 == 1, "{what}: channel {}, sample {at}", channels[slot]);
        }
    }
}

fn through_intake(folded: &[u32], times: u32, wanted: Sample, pieces: usize) -> (Recorder, Intake) {
    let bytes = bytes_of(&blocks_of(folded));
    let lines: Vec<u32> = (0..4 / times).collect();
    let feeder =
        Feeder::new(lines.clone(), lines.iter().map(|&l| info(l)).collect(), 1e9, wanted).folded(times);
    let mut intake = Intake::new(Width::W4, StartRule::FromZero, feeder);
    let mut sink = Recorder::default();
    for part in bytes.chunks(pieces) {
        if intake.feeder.done() {
            break;
        }
        intake.push(part, &mut sink).unwrap();
    }
    (sink, intake)
}

#[test]
fn every_sample_time_of_one_and_two_channels_lands_in_order_at_every_length() {
    for (times, channels) in [(2, vec![17, 4]), (4, vec![9]), (2, vec![0, 1]), (4, vec![0])] {
        let folded = folded_signal(60_000, times);
        let reference = unfolded(&folded, times);
        let total = reference.len() as u64;
        // the whole stream, one short of it (inside a sample), one sample time, and a length
        // that ends inside the buffer of 16,384 samples the feeder gathers
        for wanted in [total, total - 1, 1, 16_384, 16_385, 40_001] {
            for pieces in [1_000, 4_096, 1 << 20] {
                let (sink, intake) = through_intake(&folded, times, wanted, pieces);
                let what = format!("{times} times, wanted {wanted}, pieces {pieces}");
                assert_eq!(intake.feeder.samples(), wanted, "{what}");
                assert_eq!(sink.end, wanted, "{what}");
                let lines: Vec<u32> = (0..4 / times).collect();
                for (slot, &lane) in lines.iter().enumerate() {
                    let seen = levels(&sink, slot, wanted as usize);
                    for (at, &level) in seen.iter().enumerate() {
                        assert_eq!(level, reference[at] >> lane & 1 == 1, "{what}: lane {lane}, sample {at}");
                    }
                }
            }
        }
        assert!(channels.len() as u32 * times == 4);
    }
}

fn run_capture(channels: &[u32], blocks: &[Packed], wanted: Sample) -> (Vec<Vec<u32>>, Recorder, RunOutcome) {
    let mut bench = Bench::new(MODEL_DLA32, blocks);
    let mut sink = Recorder::default();
    let outcome = {
        let mut device = analyser(&mut bench).with_report(report(true));
        device.configure(&stream_config(channels.to_vec(), 1e9, wanted)).unwrap();
        device.run(&mut sink, &StopSignal::new()).unwrap()
    };
    let sent = bench.fake.chip.sent.iter().map(|sent| sent.1.clone()).collect();
    (sent, sink, outcome)
}

#[test]
fn a_capture_of_one_or_two_channels_at_1_gs_starts_the_fold_and_the_lane_map() {
    for (channels, times) in [(vec![17u32, 4], 2u32), (vec![9], 4), (vec![0, 1], 2), (vec![0], 4)] {
        let folded = folded_signal(30_000, 7);
        let reference = unfolded(&folded, times);
        let wanted = reference.len() as u64 - 3;
        let (sent, sink, outcome) = run_capture(&channels, &blocks_of(&folded), wanted);
        assert_eq!(outcome.samples, wanted);
        assert!(!outcome.stopped);
        assert_eq!(sink.rate, 1e9, "the rate is of sample times, not of the blocks' samples");
        let word = fpga_wire::fast_rate_word(1, channels.len() as u32).unwrap();
        assert_eq!(sent[0][0], word, "{channels:?}");
        assert_eq!(word >> 24 & 3, 3, "4 lanes in a block");
        assert_eq!(fpga_wire::times_of(word), times);
        let mut inputs: Vec<u8> = channels.iter().map(|&c| c as u8).collect();
        inputs.sort_unstable();
        let map = fpga_wire::LaneMap::folded(&inputs).unwrap();
        if map.is_first() {
            assert_eq!(sent[0].len(), 2, "the first inputs need no map");
        } else {
            assert_eq!(sent[0][6..], map.words(), "{channels:?}");
        }
        check(&sink, &channels, &reference[..wanted as usize], &format!("{channels:?}"));
        assert!(!sink.notes.iter().any(|note| note.contains("dropped") || note.contains("did not come")));
    }
}

#[test]
fn samples_the_design_dropped_whole_are_gaps_in_sample_times_and_the_levels_are_held() {
    for times in [2u32, 4] {
        let first = busy_signal(5_000, 11);
        let second = busy_signal(5_000, 12);
        let mut blocks = Vec::new();
        let mut encoder = Encoder::new(Width::W4);
        for &value in &first {
            encoder.push(value, &mut |block| blocks.push(*block));
        }
        // 1,000 samples of the stream, which are 1,000 times `times` sample times
        encoder.drop_samples(1_000, &mut |block| blocks.push(*block));
        for &value in &second {
            encoder.push(value, &mut |block| blocks.push(*block));
        }
        encoder.finish(&mut |block| blocks.push(*block));
        let channels: Vec<u32> = if times == 2 { vec![5, 20] } else { vec![5] };
        let first_times = unfolded(&first, times);
        let mut reference = first_times.clone();
        let held = *first_times.last().unwrap();
        reference.extend(std::iter::repeat_n(held, 1_000 * times as usize));
        reference.extend(unfolded(&second, times));
        let (_, sink, outcome) = run_capture(&channels, &blocks, reference.len() as u64);
        assert_eq!(outcome.samples, reference.len() as u64);
        check(&sink, &channels, &reference, &format!("{times} times"));
        let note = sink
            .notes
            .iter()
            .find(|note| note.contains("dropped"))
            .unwrap_or_else(|| panic!("a note on the drop: {:?}", sink.notes));
        let dropped = 1_000 * times;
        assert_eq!(sink.gaps, [(first_times.len() as u64, u64::from(dropped))]);
        assert!(note.contains(&format!("{dropped} samples in one place")), "{note}");
        let at_ms = first_times.len() as f64 / 1e9 * 1e3;
        assert!(note.contains(&format!("{at_ms:.3} ms into the capture")), "{note}");
    }
}

#[test]
fn blocks_that_did_not_arrive_leave_the_samples_after_them_at_their_own_places() {
    for times in [2u32, 4] {
        let folded = busy_signal(40_000, 21);
        let blocks = blocks_of(&folded);
        assert!(blocks.len() > 6, "{} blocks", blocks.len());
        // what the lost block held, from the decoder
        let mut decoder = Decoder::new(Width::W4);
        let takens: Vec<Taken> =
            blocks.iter().map(|block| decoder.take(block, &mut |_| {}).unwrap()).collect();
        let lost = 3;
        let (first, count) = (takens[lost].first as usize, takens[lost].samples as usize);
        let mut kept = blocks.clone();
        kept.remove(lost);
        let channels: Vec<u32> = if times == 2 { vec![2, 3] } else { vec![30] };
        let reference = unfolded(&folded, times);
        let (_, sink, outcome) = run_capture(&channels, &kept, reference.len() as u64 - 7);
        assert_eq!(outcome.samples, reference.len() as u64 - 7);
        let (from, to) = (first * times as usize, (first + count) * times as usize);
        let mut expected = reference.clone();
        // the levels are held across what is missing
        let held = reference[from - 1];
        expected[from..to].fill(held);
        check(&sink, &channels, &expected[..reference.len() - 7], &format!("{times} times"));
        let note = sink.notes.iter().find(|note| note.contains("did not come through")).expect("a note");
        assert!(note.contains(&format!("{} samples in 1 place", to - from)), "{note}");
        let ms = from as f64 / 1e9 * 1e3;
        assert!(note.contains(&format!("the first {ms:.3} ms into the capture")), "{note}");
    }
}

#[test]
fn the_trigger_falls_on_the_first_sample_time_of_the_block_that_carries_it() {
    for times in [2u32, 4] {
        let folded = folded_signal(9_000, 31);
        let mut blocks = Vec::new();
        let mut encoder = Encoder::new(Width::W4);
        for &value in &folded[..2_500] {
            encoder.push(value, &mut |block| blocks.push(*block));
        }
        encoder.trigger(&mut |block| blocks.push(*block));
        for &value in &folded[2_500..] {
            encoder.push(value, &mut |block| blocks.push(*block));
        }
        encoder.finish(&mut |block| blocks.push(*block));
        let mut decoder = Decoder::new(Width::W4);
        let at = blocks
            .iter()
            .map(|block| decoder.take(block, &mut |_| {}).unwrap())
            .find(|taken| taken.trigger)
            .unwrap()
            .first;
        assert_eq!(at, 2_500);
        let bytes = bytes_of(&blocks);
        let lines: Vec<u32> = (0..4 / times).collect();
        let feeder =
            Feeder::new(lines.clone(), lines.iter().map(|&l| info(l)).collect(), 1e9, 1 << 40).folded(times);
        let mut intake = Intake::new(Width::W4, StartRule::FromZero, feeder);
        let mut sink = Recorder::default();
        intake.push(&bytes, &mut sink).unwrap();
        assert!(intake.fired());
        assert_eq!(sink.trigger, Some(at * u64::from(times)), "{times} times");
    }
}

#[test]
fn a_folded_capture_says_that_it_cannot_wait_for_a_trigger() {
    let mut bench = Bench::new(MODEL_DLA32, &[]);
    let mut device = analyser(&mut bench).with_report(report(true));
    let mut config = stream_config(vec![0, 1], 1e9, 1_000);
    config.trigger = Some(level(&[(0, TriggerKind::Rising)]));
    let error = device.configure(&config).unwrap_err();
    assert!(error.0.contains("folded capture cannot wait for a trigger"), "{error}");
    // 4 channels at 500 MS/s are not folded and take it
    config.channels = vec![0, 1, 2, 3];
    config.sample_rate_hz = 500e6;
    assert!(device.configure(&config).is_ok());
}

#[test]
fn a_design_that_folds_offers_1_and_2_channels_at_1_gs_and_says_the_rest() {
    let mut bench = Bench::new(MODEL_DLA32, &[]);
    let device = analyser(&mut bench).with_report(report(true));
    let capabilities = device.capabilities();
    assert!(capabilities.rates_hz.contains(&1e9));
    let limit = |channels: u32| {
        capabilities.limits.iter().find(|limit| limit.max_channels >= channels).unwrap().max_rate_hz
    };
    assert_eq!((limit(1), limit(2), limit(3), limit(4), limit(5)), (1e9, 1e9, 500e6, 500e6, 250e6));
    let mut bench = Bench::new(MODEL_DLA32, &[]);
    let mut device = analyser(&mut bench).with_report(report(true));
    let error = device.configure(&stream_config(vec![0, 1, 2], 1e9, 100)).unwrap_err();
    assert!(error.0.contains("500 MS/s"), "{error}");
}

#[test]
fn a_report_from_before_the_folds_offers_no_more_than_it_did() {
    let mut bench = Bench::new(MODEL_DLA32, &[]);
    let mut device = analyser(&mut bench).with_report(report(false));
    assert!(!device.capabilities().rates_hz.contains(&1e9), "no 1 GS/s without the fold");
    for channels in [vec![0], vec![0, 1]] {
        let error = device.configure(&stream_config(channels, 1e9, 100)).unwrap_err();
        assert!(error.0.contains("not a rate this device offers") || error.0.contains("500 MS/s"), "{error}");
    }
    // and what it offered still goes: 2 channels at 500 MS/s, in blocks of 4 lanes, not folded
    let plan = crate::design::plan(&[0, 1], 500e6, Some(&report(false))).unwrap();
    assert_eq!((plan.times, plan.width), (1, Width::W4));
    // a report that folds does not fold what a mode takes as it is
    let plan = crate::design::plan(&[0, 1], 500e6, Some(&report(true))).unwrap();
    assert_eq!(plan.times, 1);
    let plan = crate::design::plan(&[0, 1], 1e9, Some(&report(true))).unwrap();
    assert_eq!((plan.times, plan.divide), (2, 1));
    let plan = crate::design::plan(&[3], 1e9, Some(&report(true))).unwrap();
    assert_eq!((plan.times, plan.lane_of(3)), (4, Some(0)));
}

#[test]
fn busy_blocks_as_bits_and_runs_as_edges_give_the_same_levels_and_the_truth() {
    for times in [2u32, 4] {
        // busy stretches and quiet ones, the periodic and the constant, in turn
        let mut folded = Vec::new();
        for part in 0..6 {
            folded.extend(if part % 2 == 0 { busy_signal(7_000, part) } else { folded_signal(7_000, part) });
        }
        let reference = unfolded(&folded, times);
        let bytes = bytes_of(&blocks_of(&folded));
        let lines: Vec<u32> = (0..4 / times).collect();
        for wanted in [reference.len() as u64, 16_383, 16_384, 16_385, 20_001, 5] {
            for pieces in [999, 1 << 20] {
                let mut results = Vec::new();
                for edges_only in [false, true] {
                    let mut feeder =
                        Feeder::new(lines.clone(), lines.iter().map(|&l| info(l)).collect(), 1e9, wanted)
                            .folded(times);
                    if edges_only {
                        feeder = feeder.edges_only();
                    }
                    let mut intake = Intake::new(Width::W4, StartRule::FromZero, feeder);
                    let mut sink = Recorder::default();
                    for part in bytes.chunks(pieces) {
                        if intake.feeder.done() {
                            break;
                        }
                        intake.push(part, &mut sink).unwrap();
                    }
                    assert_eq!(sink.end, wanted);
                    results.push((sink.initial.clone(), sink.edges.clone(), sink.end));
                    for (slot, &lane) in lines.iter().enumerate() {
                        let seen = levels(&sink, slot, wanted as usize);
                        for (at, &level) in seen.iter().enumerate() {
                            assert_eq!(
                                level,
                                reference[at] >> lane & 1 == 1,
                                "{times} times, wanted {wanted}, edges only {edges_only}: sample {at}"
                            );
                        }
                    }
                }
                assert_eq!(results[0], results[1], "{times} times, wanted {wanted}, pieces {pieces}");
            }
        }
    }
}
