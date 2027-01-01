//! The trigger table: what goes to the design, and how the capture it sends is read.

use logica_fnirsi_dla_protocol::design::{Status, fast_release};
use logica_fnirsi_dla_protocol::fpga as fpga_wire;
use logica_fnirsi_dla_protocol::settings::{self, Condition, TriggerTable};

use super::*;

/// The release build's design as the fake plays it: it takes trigger tables and says so.
fn release(blocks: &[Packed]) -> Bench {
    let mut bench = Bench::new(MODEL_DLA32, blocks);
    bench.fake.chip.report = Some(fast_release(false, true).encode().unwrap());
    bench.fake.chip.status = Some(Status::default());
    bench.fake.chip.takes_table = true;
    bench
}

fn device(bench: &mut Bench) -> OurAnalyser<&mut Bench> {
    analyser(bench).with_report(fast_release(false, true))
}

fn one(conditions: &[(u32, TriggerKind)], count: u8) -> TriggerLevel {
    TriggerLevel {
        conditions: conditions.iter().map(|&(channel, kind)| TriggerCondition { channel, kind }).collect(),
        count,
        continuous: false,
    }
}

fn config(channels: Vec<u32>, rate: f64, samples: Sample, levels: Vec<TriggerLevel>) -> CaptureConfig {
    let mut config = stream_config(channels, rate, samples);
    config.trigger = Some(Trigger { levels, position_percent: None });
    config
}

fn rising(channel: u32) -> Vec<TriggerLevel> {
    vec![one(&[(channel, TriggerKind::Rising)], 1)]
}

#[test]
fn the_table_goes_before_the_start_with_a_new_nonce() {
    use TriggerKind::{Change, Falling, High, Low, Rising};
    let kinds = [(0, Low), (1, High), (2, Rising), (30, Falling), (31, Change)];
    // 16 levels, the last counting to 255, on inputs the capture does not read
    let mut levels = vec![one(&kinds, 1); 16];
    levels[15].count = 255;
    let mut bench = release(&[]);
    let stop = StopSignal::new();
    stop.stop();
    {
        let mut device = device(&mut bench);
        assert_eq!(device.capabilities().trigger_levels, 16);
        device.configure(&config(vec![9], 50e6, 1_000, levels)).unwrap();
        device.run(&mut Recorder::default(), &stop).unwrap();
    }
    let sent = &bench.fake.chip.sent;
    let kinds: Vec<u32> = sent.iter().map(|(user, _)| *user).collect();
    let (describe, table) = (fpga_wire::DESCRIBE, settings::TRIGGER_TABLE);
    // and after the stop it is asked how far the trigger got
    assert_eq!(kinds, [table, describe, fpga_wire::START, fpga_wire::STOP, describe]);
    let read = TriggerTable::from_words(&sent[0].1).unwrap();
    assert_ne!(read.nonce, 0);
    assert_eq!(read.levels.len(), 16);
    assert_eq!((read.levels[0].count, read.levels[15].count), (1, 255));
    let mut inputs = [Condition::Off; 32];
    for (input, condition) in [
        (0, Condition::Low),
        (1, Condition::High),
        (2, Condition::Rising),
        (30, Condition::Falling),
        (31, Condition::Change),
    ] {
        inputs[input] = condition;
    }
    assert!(read.levels.iter().all(|level| level.inputs == inputs));
    let start = &sent[2].1;
    assert_eq!(start.len(), 12);
    assert_eq!(start[11], 1 | u32::from(read.nonce) << 16, "wait for the table, with its nonce");
}

#[test]
fn a_trigger_that_fires_after_a_minute_still_gives_the_capture() {
    let blocks = triggered(Width::W4, 2_000, |index| u32::from(index >= 8_000));
    let mut bench = release(&blocks);
    // a read of 250 ms that brings nothing, 240 times
    bench.waits_first = 240;
    let mut device = device(&mut bench);
    device.configure(&config(vec![0], 1e6, 1_000, rising(0))).unwrap();
    let outcome = device.run(&mut Recorder::default(), &StopSignal::new()).unwrap();
    assert_eq!(outcome, RunOutcome { samples: 1_000, stopped: false });
}

#[test]
fn a_design_that_does_not_take_the_table_gives_an_error_and_no_capture() {
    for silent in [false, true] {
        let mut bench = release(&[]);
        bench.fake.chip.takes_table = false;
        if silent {
            bench.fake.chip.status = None;
        }
        {
            let mut device = device(&mut bench);
            device.configure(&config(vec![0], 1e6, 1_000, rising(0))).unwrap();
            let error = device.run(&mut Recorder::default(), &StopSignal::new()).unwrap_err();
            assert!(error.0.contains("did not take the trigger table"), "{}", error.0);
        }
        assert!(bench.fake.chip.sent.iter().all(|(user, _)| *user != fpga_wire::START));
        assert!(bench.fake.chip.link.is_none(), "the block is off again");
        // a design that answers gets one stop and the table once more, a silent one does not
        let tables = bench.fake.chip.sent.iter().filter(|sent| sent.0 == settings::TRIGGER_TABLE).count();
        let stops = bench.fake.chip.sent.iter().filter(|sent| sent.0 == fpga_wire::STOP).count();
        assert_eq!((tables, stops), if silent { (1, 0) } else { (2, 1) });
    }
}

/// The blocks of a triggered capture: 250 words of `width` before the trigger's sample, then
/// `after` samples; `value` gives the stream sample at an index.
fn triggered(width: Width, after: u64, value: impl Fn(u64) -> u32) -> Vec<Packed> {
    triggered_at(width, 250 * u64::from(32 / width.bits()), after, value)
}

/// As [`triggered`], with `before` samples of the stream before the trigger's.
fn triggered_at(width: Width, before: u64, after: u64, value: impl Fn(u64) -> u32) -> Vec<Packed> {
    let mut blocks = Vec::new();
    let mut encoder = Encoder::new(width);
    for index in 0..before {
        encoder.push(value(index), &mut |block| blocks.push(*block));
    }
    encoder.trigger(&mut |block| blocks.push(*block));
    for index in before..before + after {
        encoder.push(value(index), &mut |block| blocks.push(*block));
    }
    encoder.finish(&mut |block| blocks.push(*block));
    blocks
}

fn capture(blocks: &[Packed], channels: Vec<u32>, rate: f64, wanted: Sample) -> Recorder {
    let mut bench = release(blocks);
    let mut sink = Recorder::default();
    let mut device = device(&mut bench);
    let channel = channels[0];
    device.configure(&config(channels, rate, wanted, rising(channel))).unwrap();
    let outcome = device.run(&mut sink, &StopSignal::new());
    let outcome = outcome.unwrap();
    assert_eq!(outcome, RunOutcome { samples: wanted, stopped: false });
    sink
}

/// Line 0 of the stream toggles every 10 samples of its index, the others stand.
fn square(index: u64) -> u32 {
    u32::from(index / 10 % 2 == 1)
}

#[test]
fn a_capture_of_100_samples_holds_32_from_before_its_trigger() {
    // the channels, their rate, and the samples of the stream the design sends before the trigger
    let all = (0..32).collect::<Vec<_>>();
    for (channels, rate, width, before) in
        [(vec![9], 100e6, Width::W4, 2_000u64), (all, 50e6, Width::W32, 250)]
    {
        let channel = channels[0];
        let sink = capture(&triggered(width, 500, square), channels, rate, 100);
        assert_eq!(sink.trigger, Some(32), "{channel}");
        assert_eq!(sink.end, 100);
        for at in 0..100 {
            assert_eq!(sink.level(0, at), square(before - 32 + at) == 1, "input {channel} at {at}");
        }
        assert!(sink.notes.iter().all(|note| !note.contains("did not")), "{:?}", sink.notes);
    }
    // fewer samples than are kept: the trigger's is still the last
    let sink = capture(&triggered(Width::W4, 500, square), vec![9], 100e6, 10);
    assert_eq!((sink.trigger, sink.end), (Some(9), 10));
}

#[test]
fn a_trigger_within_the_first_samples_looked_at_has_fewer_before_it() {
    // The design looks from 32 samples before it holds 250 words (2,000 samples here), and block 0
    // holds the words there are. The capture then keeps from the same sample on as ever.
    for (before, mark) in [(1_968, 0), (1_984, 16), (2_000, 32)] {
        let blocks = triggered_at(Width::W4, before, 500, square);
        let sink = capture(&blocks, vec![9], 100e6, 100);
        assert_eq!((sink.trigger, sink.end), (Some(mark), 100), "{before}");
        for at in 0..100 {
            assert_eq!(sink.level(0, at), square(1_968 + at) == 1, "{before} at {at}");
        }
        // also when block 0 is lost: the trigger's block places it
        let sink = capture(&blocks[1..], vec![9], 100e6, 100);
        assert_eq!(sink.trigger, Some(mark), "{before}");
    }
}

#[test]
fn a_drop_that_reaches_into_what_is_kept_before_the_trigger_is_reported_from_there_on() {
    // the trigger is the sample 2,000 of the stream, and the capture keeps 32 before it
    for (from, to, kept) in [(1_900, 1_960, 0), (1_900, 1_968, 0), (1_950, 1_990, 22), (1_970, 1_990, 20)] {
        let mut blocks = Vec::new();
        let mut encoder = Encoder::new(Width::W4);
        for index in (0..2_500).filter(|index| !(from..to).contains(index)) {
            if index == to {
                encoder.drop_samples(to - from, &mut |block| blocks.push(*block));
            }
            if index == 2_000 {
                encoder.trigger(&mut |block| blocks.push(*block));
            }
            encoder.push(square(index), &mut |block| blocks.push(*block));
        }
        encoder.finish(&mut |block| blocks.push(*block));
        let sink = capture(&blocks, vec![9], 100e6, 100);
        assert_eq!(sink.trigger, Some(32), "{from} to {to}");
        let note = sink.notes.iter().find(|note| note.contains("dropped"));
        assert_eq!(note.is_some(), kept > 0, "{from} to {to}: {note:?}");
        assert!(note.is_none_or(|note| note.contains(&format!("{kept} samples in one place"))), "{note:?}");
    }
}

#[test]
fn a_folded_capture_counts_its_trigger_in_sample_times() {
    // one channel at 1 GS/s: 4 sample times in each stream sample, the earliest lowest
    let time = |at: u64| u32::from(at / 37 % 2 == 1);
    let value = |index: u64| (0..4).fold(0, |all, k| all | time(4 * index + k) << k);
    let sink = capture(&triggered(Width::W4, 500, value), vec![5], 1e9, 200);
    assert_eq!(sink.trigger, Some(32));
    for at in 0..200 {
        assert_eq!(sink.level(0, at), time(8_000 - 32 + at) == 1, "sample {at}");
    }
}

#[test]
fn with_block_0_lost_the_trigger_block_still_places_the_capture() {
    let blocks = triggered(Width::W4, 500, square);
    let sink = capture(&blocks[1..], vec![9], 100e6, 100);
    assert_eq!(sink.trigger, Some(32));
    assert_eq!(sink.end, 100);
    let note = sink.notes.iter().find(|note| note.contains("did not come through")).unwrap();
    assert!(note.contains("32 samples in 1 place"), "{note}");
}

#[test]
fn a_trigger_that_did_not_fire_says_the_level_it_waited_at() {
    for (levels, reached, words) in [
        (3, 1, "The trigger did not fire: it was still waiting for level 2 of 3."),
        (1, 0, "The trigger did not fire."),
    ] {
        let mut bench = release(&[]);
        bench.fake.chip.reached = reached;
        let stop = StopSignal::new();
        stop.stop();
        let mut sink = Recorder::default();
        let mut device = device(&mut bench);
        let levels = vec![one(&[(0, TriggerKind::Rising)], 1); levels];
        device.configure(&config(vec![0], 1e6, 1_000, levels)).unwrap();
        let outcome = device.run(&mut sink, &stop).unwrap();
        assert_eq!(outcome, RunOutcome { samples: 0, stopped: true });
        assert!(sink.notes.iter().any(|note| note == words), "{:?}", sink.notes);
    }
}

#[test]
fn what_a_table_cannot_ask_is_refused_when_configured() {
    let mut bench = release(&[]);
    let mut device = device(&mut bench);
    let mut continuous = rising(0);
    continuous[0].continuous = true;
    for (levels, why) in [
        (continuous, "turn off continuous"),
        (vec![one(&[(0, TriggerKind::High)], 0)], "counts 1 to 255"),
        (vec![one(&[(0, TriggerKind::High), (0, TriggerKind::Low)], 1)], "asks two of input 0"),
        (vec![one(&[(0, TriggerKind::High)], 1); 17], "at most 16 levels"),
        (vec![one(&[], 1)], "at least one condition"),
    ] {
        let error = device.configure(&config(vec![0], 1e6, 1_000, levels)).unwrap_err();
        assert!(error.0.contains(why), "{}", error.0);
    }
    // the same condition twice is one
    let twice = vec![one(&[(0, TriggerKind::High), (0, TriggerKind::High)], 1)];
    device.configure(&config(vec![0], 1e6, 1_000, twice)).unwrap();
    assert!(bench.fake.chip.sent.is_empty(), "nothing goes to the design before the run");
}

#[test]
fn a_table_refused_because_a_capture_still_runs_is_sent_again_after_a_stop() {
    let mut bench = release(&triggered(Width::W4, 500, square));
    bench.fake.chip.running = 1;
    let mut sink = Recorder::default();
    {
        let mut device = device(&mut bench);
        device.configure(&config(vec![9], 100e6, 100, rising(9))).unwrap();
        device.run(&mut sink, &StopSignal::new()).unwrap();
        // the design's count was not known before: only the second try is counted
        let tally = device.firmware.lock().unwrap().counted.tally();
        assert_eq!((tally.tables_again, tally.refused_frames), (1, 0));
    }
    assert!(sink.notes.iter().all(|note| !note.contains("again")), "nothing for the person");
    assert_eq!(sink.trigger, Some(32));
    let sent: Vec<u32> = bench.fake.chip.sent.iter().map(|sent| sent.0).collect();
    let (table, describe) = (settings::TRIGGER_TABLE, fpga_wire::DESCRIBE);
    // refused and asked the limited number of times, stopped, sent once more and taken
    let expected = [table, describe, describe, describe, describe, fpga_wire::STOP, table, describe];
    assert_eq!(sent[..8], expected);
    assert_eq!(sent[8], fpga_wire::START);
}

#[test]
fn a_capture_that_a_stop_does_not_end_gives_the_error_after_one_stop() {
    let mut bench = release(&[]);
    bench.fake.chip.running = 3;
    // frames refused before this program came
    bench.fake.chip.status = Some(Status { refused: 7, ..Status::default() });
    {
        let mut device = device(&mut bench);
        device.configure(&config(vec![0], 1e6, 1_000, rising(0))).unwrap();
        let error = device.run(&mut Recorder::default(), &StopSignal::new()).unwrap_err();
        assert!(error.0.contains("did not take the trigger table"), "{}", error.0);
        // the first answer is where the count starts, the second table's refusal is seen
        let tally = device.firmware.lock().unwrap().counted.tally();
        assert_eq!((tally.tables_again, tally.refused_frames), (1, 1));
    }
    assert_eq!(bench.fake.chip.running, 2, "one stop");
    assert!(bench.fake.chip.sent.iter().all(|(user, _)| *user != fpga_wire::START));
}

/// The words a design answered with before: its report and the status of an earlier capture.
fn old_status(status: Status) -> Vec<u32> {
    let mut words = fast_release(false, true).encode().unwrap();
    words.extend(status.encode());
    words
}

/// What a block of an earlier capture looks like to a reader of the design's answer.
const OLD_BLOCK: [u32; 14] = [0x504C_0001; 14];

#[test]
fn an_old_answer_after_the_table_is_asked_again_and_the_capture_goes() {
    // an earlier capture's status, which holds another table, and a block of it
    let earlier = Status { start: 7, trigger_table: 7, ..Status::default() };
    for old in [old_status(earlier), OLD_BLOCK.to_vec()] {
        let mut bench = release(&triggered(Width::W4, 500, square));
        bench.fake.chip.old = [Some(old)].into();
        let mut sink = Recorder::default();
        let mut device = device(&mut bench);
        device.configure(&config(vec![9], 100e6, 100, rising(9))).unwrap();
        device.run(&mut sink, &StopSignal::new()).unwrap();
        assert_eq!(sink.trigger, Some(32));
    }
}

#[test]
fn only_old_answers_after_the_table_start_no_capture() {
    let earlier = Status { start: 7, trigger_table: 7, ..Status::default() };
    for old in [old_status(earlier), OLD_BLOCK.to_vec()] {
        let mut bench = release(&[]);
        bench.fake.chip.old = vec![Some(old); 100].into();
        {
            let mut device = device(&mut bench);
            device.configure(&config(vec![0], 1e6, 1_000, rising(0))).unwrap();
            let error = device.run(&mut Recorder::default(), &StopSignal::new()).unwrap_err();
            assert!(error.0.contains("did not take the trigger table"), "{}", error.0);
        }
        assert!(bench.fake.chip.sent.iter().all(|(user, _)| *user != fpga_wire::START));
        assert!(bench.fake.chip.link.is_none(), "the block is off again");
    }
}

#[test]
fn an_old_status_after_the_stop_does_not_say_how_far_this_trigger_got() {
    // the table's status goes as it is; the first answer after the stop is from before it
    let earlier = Status { start: 7, trigger_table: 7, level: 2, ..Status::default() };
    let mut bench = release(&[]);
    bench.fake.chip.reached = 1;
    bench.fake.chip.old = [None, Some(old_status(earlier))].into();
    let stop = StopSignal::new();
    stop.stop();
    let mut sink = Recorder::default();
    let mut device = device(&mut bench);
    let levels = vec![one(&[(0, TriggerKind::Rising)], 1); 3];
    device.configure(&config(vec![0], 1e6, 1_000, levels)).unwrap();
    device.run(&mut sink, &stop).unwrap();
    let words = "The trigger did not fire: it was still waiting for level 2 of 3.";
    assert!(sink.notes.iter().any(|note| note == words), "{:?}", sink.notes);
}
