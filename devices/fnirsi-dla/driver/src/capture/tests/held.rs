//! The look for held inputs and the reload that frees them, against the fake firmware. What a
//! held input reads is made up here: these blocks stand for what the design sends at the highest
//! threshold.

use crate::fpga_wire;
use logica_dla_firmware::identity::MODEL_DLA16;
use logica_fnirsi_dla_protocol::fpga::InputsSetting;

use super::*;
use crate::capture::held::HIGHEST;

/// Every input of `model` at a steady level, HIGH where `mask` has a bit.
fn steady(model: u8, mask: u32) -> Bench {
    let width = if model == MODEL_DLA16 { Width::W16 } else { Width::W32 };
    let mut blocks: Vec<Packed> = Vec::new();
    let mut encoder = Encoder::new(width);
    for _ in 0..2_000 {
        encoder.push(mask, &mut |block| blocks.push(*block));
    }
    encoder.finish(&mut |block| blocks.push(*block));
    let mut bench = Bench::new(model, &blocks);
    bench.from_the_start = true;
    bench
}

fn of_model(bench: &mut Bench, model: u8) -> OurAnalyser<&mut Bench> {
    let mut device = analyser(bench);
    if model == MODEL_DLA16 {
        device.capabilities.channels = (0..16).collect();
        device.info.channels = 16;
    }
    device
}

/// The thresholds of the starts sent, in order.
fn thresholds(bench: &Bench) -> Vec<(u16, bool)> {
    let starts = bench.fake.chip.sent.iter().filter(|(user, _)| *user == fpga_wire::START);
    starts.map(|(_, words)| (u16::try_from(words[1] & 0x7FF).unwrap(), words[1] & 0x800 != 0)).collect()
}

#[test]
fn the_look_names_the_inputs_high_at_the_highest_threshold_and_sets_the_threshold_back() {
    for (model, mask, held) in [
        (MODEL_DLA32, 1 << 3 | 1 << 31, vec![3, 31]),
        (MODEL_DLA32, 0, vec![]),
        (MODEL_DLA16, 1 << 15, vec![15]),
        (MODEL_DLA16, 0, vec![]),
    ] {
        let mut bench = steady(model, mask);
        assert_eq!(of_model(&mut bench, model).held_inputs().unwrap(), Some(held));
        let back = (InputsSetting::AT_1V6.duty, InputsSetting::AT_1V6.sign);
        assert_eq!(thresholds(&bench), [HIGHEST, back]);
        assert!(bench.fake.chip.supply.is_empty(), "a look leaves the supply alone");
    }
}

#[test]
fn a_look_sets_back_the_threshold_of_the_last_capture() {
    let mut bench = steady(MODEL_DLA32, 0);
    let mut device =
        analyser(&mut bench).with_report(logica_fnirsi_dla_protocol::design::fast_release(false, true));
    device
        .configure(&CaptureConfig {
            threshold_volts: Some(2.5),
            ..stream_config((0..32).collect(), 1e6, 100)
        })
        .unwrap();
    device.run(&mut Recorder::default(), &StopSignal::new()).unwrap();
    device.held_inputs().unwrap();
    drop(device);
    let set = thresholds(&bench);
    assert_eq!((set[1], set[2]), (HIGHEST, set[0]));
    assert_ne!(set[0], (InputsSetting::AT_1V6.duty, InputsSetting::AT_1V6.sign));
}

#[test]
fn a_look_that_fails_claims_nothing_and_a_model_without_a_measured_threshold_is_not_asked() {
    let mut bench = Bench::new(MODEL_DLA32, &[]);
    assert!(analyser(&mut bench).held_inputs().is_err(), "as when it was unplugged in the middle");

    let mut bench = steady(MODEL_DLA32, 1);
    let mut device = analyser(&mut bench);
    device.board = None;
    assert_eq!(device.held_inputs().unwrap(), None);
    assert!(!device.can_reload() && device.reload_fpga().is_err());
    drop(device);
    assert_eq!((thresholds(&bench), bench.fake.chip.supply.len()), (vec![], 0));
}

#[test]
fn a_reload_switches_the_supply_off_and_on_and_sets_the_threshold_again() {
    for model in [MODEL_DLA32, MODEL_DLA16] {
        let mut bench = steady(model, 0);
        let mut device = of_model(&mut bench, model);
        assert!(device.can_reload());
        device.reload_fpga().unwrap();
        drop(device);
        assert_eq!(bench.fake.chip.supply, [false, true]);
        assert_eq!(thresholds(&bench), [(InputsSetting::AT_1V6.duty, InputsSetting::AT_1V6.sign)]);
    }
}

#[test]
fn a_look_waits_once_and_the_next_capture_waits_for_the_threshold_set_back() {
    let mut bench = steady(MODEL_DLA32, 0);
    let mut device = analyser(&mut bench);
    device.pause = threshold::wait;
    threshold::waits();
    device.held_inputs().unwrap();
    assert_eq!(threshold::waits().len(), 1, "setting back does not wait");
    device.configure(&stream_config((0..32).collect(), 1e6, 100)).unwrap();
    for waits in [1, 0] {
        device.run(&mut Recorder::default(), &StopSignal::new()).unwrap();
        assert_eq!(threshold::waits().len(), waits);
    }
}

#[test]
fn a_look_leaves_the_note_about_an_unread_report_to_the_next_capture() {
    let mut bench = steady(MODEL_DLA32, 0);
    let mut device = analyser(&mut bench);
    device.unread_report = Some("made up: no report".into());
    device.held_inputs().unwrap();
    device.configure(&stream_config((0..32).collect(), 1e6, 100)).unwrap();
    let mut sink = Recorder::default();
    device.run(&mut sink, &StopSignal::new()).unwrap();
    assert!(sink.notes.iter().any(|note| note == "made up: no report"), "{:?}", sink.notes);
}

#[test]
fn a_look_at_a_silent_design_gives_up_after_a_second() {
    let mut bench = Bench::new(MODEL_DLA32, &[]);
    let error = analyser(&mut bench).held_inputs().unwrap_err();
    assert!(error.0.contains("for 1 s"), "{error:?}");
}
