//! Short captures with a trigger that fires before the design's window of 250 words is full
//! (issue #491): the capture still holds the sample that met the condition, with the mark on it.
//! The streams are made up as the designs send them and the trigger's sample is the one the
//! protocol's reference fires on.

use logica_fnirsi_dla_protocol::design::{Status, fast_release};
use logica_fnirsi_dla_protocol::settings::{Condition, Level as TableLevel, TriggerTable};
use logica_fnirsi_dla_protocol::trigger::Trigger as Reference;

use super::*;

/// A mode of the design: the inputs captured, the rate, the stream's width and how many sample
/// times each of its samples holds.
struct Mode {
    channels: Vec<u32>,
    rate: f64,
    width: Width,
    times: u64,
}

fn modes() -> Vec<Mode> {
    let mode = |channels: Vec<u32>, rate, width, times| Mode { channels, rate, width, times };
    vec![
        mode(vec![9], 100e6, Width::W4, 1),
        mode((0..8).collect(), 100e6, Width::W8, 1),
        mode((0..16).collect(), 50e6, Width::W16, 1),
        mode((0..32).collect(), 50e6, Width::W32, 1),
        mode(vec![5], 1e9, Width::W4, 4),
        mode(vec![5, 6], 1e9, Width::W4, 2),
    ]
}

/// The trigger's input at sample time `at` of a signal that rises at `fires`: busy before the
/// design looks (from `from`), low from there up to `fires`, and after it a pattern that says
/// where a sample is.
fn signal(at: u64, from: u64, fires: u64) -> bool {
    if at + 1 < from && at + 1 < fires {
        at % 6 >= 3
    } else if at < fires {
        false
    } else {
        let after = at - fires;
        after == 0 || (after * after + after / 3) % 5 < 2
    }
}

/// The sample time the design's trigger fires on, looking from `from`, as the reference says.
fn reference(from: u64, fires: u64) -> u64 {
    let mut inputs = [Condition::Off; 32];
    inputs[0] = Condition::Rising;
    let table = TriggerTable { levels: vec![TableLevel { inputs, count: 1 }], nonce: 1 };
    let samples = (0..fires + 100).map(|at| u32::from(signal(at, from, fires)));
    Reference::find(&table, from, samples).unwrap().unwrap()
}

/// The blocks a design sends for a trigger on sample time `fires`: up to 250 words before it,
/// the block that begins with it, and the sample time the first of them begins at.
fn blocks(mode: &Mode, from: u64, fires: u64) -> (Vec<Packed>, u64) {
    let lanes = 4 / mode.times;
    let per_word = u64::from(32 / mode.width.bits());
    let times_per_word = per_word * mode.times;
    // a design that fired sooner than 250 words in sends the whole words there are, and moves
    // every sample so that the trigger's begins a word
    let words = (fires / times_per_word).min(250);
    let start = fires - words * times_per_word;
    let value = |index: u64| {
        (0..mode.times).fold(0, |all, time| {
            let bit = u32::from(signal(start + index * mode.times + time, from, fires));
            all | bit << (time * lanes)
        })
    };
    let before = words * per_word;
    let mut blocks = Vec::new();
    let mut encoder = Encoder::new(mode.width);
    for index in 0..before {
        encoder.push(value(index), &mut |block| blocks.push(*block));
    }
    encoder.trigger(&mut |block| blocks.push(*block));
    for index in before..before + 200 {
        encoder.push(value(index), &mut |block| blocks.push(*block));
    }
    encoder.finish(&mut |block| blocks.push(*block));
    (blocks, start)
}

/// Captures `wanted` samples of `blocks` and checks them against the signal. `lost` leaves
/// block 0 out.
fn check(mode: &Mode, from: u64, fires: u64, wanted: u64, lost: bool) {
    let window = from + 32;
    let (blocks, start) = blocks(mode, from, fires);
    if lost && (blocks.len() < 2 || fires < mode.times * u64::from(32 / mode.width.bits())) {
        return;
    }
    let mut bench = Bench::new(MODEL_DLA32, &blocks[usize::from(lost)..]);
    bench.fake.chip.report = Some(fast_release(false, true).encode().unwrap());
    bench.fake.chip.status = Some(Status::default());
    bench.fake.chip.takes_table = true;
    let mut sink = Recorder::default();
    let mut config = stream_config(mode.channels.clone(), mode.rate, wanted);
    config.trigger = Some(Trigger {
        levels: vec![TriggerLevel {
            conditions: vec![TriggerCondition { channel: mode.channels[0], kind: TriggerKind::Rising }],
            count: 1,
            continuous: false,
        }],
        position_percent: None,
        ..Trigger::default()
    });
    let mut device = analyser(&mut bench).with_report(fast_release(false, true));
    device.configure(&config).unwrap();
    let outcome = device.run(&mut sink, &StopSignal::new()).unwrap();

    // the trigger's sample in the stream, and where the capture begins in it
    let trigger = fires - start;
    let kept = 32.min(wanted - 1);
    let base = (window - kept).min(trigger);
    let mark = trigger - base;
    let what = format!(
        "{:?} at {} sample times, fires at {fires}, {wanted} samples, block 0 lost: {lost}",
        mode.width, mode.times
    );
    assert_eq!(outcome, RunOutcome { samples: wanted, stopped: false }, "{what}");
    assert_eq!(sink.trigger, Some(mark), "{what}");
    assert!(mark < wanted, "the mark is in the capture: {what}");
    // what was in a lost block 0 is not there
    for at in (if lost { mark } else { 0 })..wanted {
        assert_eq!(sink.level(0, at), signal(start + base + at, from, fires), "{what}: sample {at}");
    }
}

/// Where the design begins to look, in sample times: 32 before its 250 words.
fn looks_from(mode: &Mode) -> u64 {
    250 * u64::from(32 / mode.width.bits()) * mode.times - 32
}

#[test]
fn every_length_up_to_64_holds_the_sample_that_met_the_condition() {
    for mode in modes() {
        let from = looks_from(&mode);
        // the first sample looked at, some after it, the last before the window is full, the
        // window itself (where the design of firmware 0.1.0 begins to look) and later
        for offset in [0, 13, 31, 32, 33, 5_000] {
            let fires = reference(from, from + offset);
            assert_eq!(fires, from + offset);
            for wanted in 1..=64 {
                check(&mode, from, fires, wanted, false);
            }
        }
    }
}

#[test]
fn a_trigger_in_the_first_words_of_the_stream_is_held_too() {
    // no design of ours looks from so early, but the driver does not rest on that
    for mode in modes() {
        for fires in [1, 3, 9, 40, 1_000] {
            let from = looks_from(&mode);
            for wanted in [1, 2, 8, 32, 33, 64] {
                check(&mode, from, fires, wanted, false);
            }
        }
    }
}

#[test]
fn the_trigger_is_held_also_when_block_0_is_lost() {
    for mode in modes() {
        let from = looks_from(&mode);
        for offset in [0, 13, 31, 32, 5_000] {
            for wanted in [1, 2, 16, 33] {
                check(&mode, from, from + offset, wanted, true);
            }
        }
    }
}

/// The same on one thread (`Intake`), in pieces that fall inside blocks.
#[test]
fn the_intake_holds_it_too() {
    let mode = &modes()[0];
    let from = looks_from(mode);
    let (blocks, start) = blocks(mode, from, from);
    let bytes: Vec<u8> = blocks.iter().flat_map(block_to_bytes).collect();
    // two samples, of which the design's window before the trigger would leave one to keep
    let feeder = Feeder::new(vec![0], vec![info(9)], mode.rate, 2).skipping(from + 31);
    let mut intake = Intake::new(mode.width, StartRule::BeforeTrigger(from + 32), feeder);
    let mut sink = Recorder::default();
    for piece in bytes.chunks(700) {
        intake.push(piece, &mut sink).unwrap();
    }
    assert_eq!((sink.trigger, sink.end), (Some(0), 2));
    assert_eq!(intake.feeder.base(), Some(from - start));
    assert!(sink.level(0, 0));
}
