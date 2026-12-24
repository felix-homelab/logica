//! The start's word 10, the lanes in use: named for a design that says it takes it, so that a
//! spare lane carries nothing, and not sent to any other.

use logica_fnirsi_dla_protocol::design::{Report, Status, fast, fast_release};
use logica_fnirsi_dla_protocol::fpga as fpga_wire;
use logica_fnirsi_dla_protocol::settings;

use super::*;

/// The words of the start of a capture of `channels` at `rate` with a design of this `report`.
fn start_of(report: Report, channels: Vec<u32>, rate: f64, trigger: Option<Trigger>) -> Vec<u32> {
    let mut bench = Bench::new(MODEL_DLA32, &[]);
    bench.fake.chip.report = Some(report.encode().unwrap());
    bench.fake.chip.status = Some(Status::default());
    bench.fake.chip.takes_table = true;
    let stop = StopSignal::new();
    stop.stop();
    {
        let mut device = analyser(&mut bench).with_report(report);
        let mut config = stream_config(channels, rate, 1_000);
        config.trigger = trigger;
        device.configure(&config).unwrap();
        device.run(&mut Recorder::default(), &stop).unwrap();
    }
    let sent = bench.fake.chip.sent.iter().find(|(user, _)| *user == fpga_wire::START);
    sent.unwrap().1.clone()
}

#[test]
fn the_start_names_the_lanes_that_carry_a_channel() {
    let seventeen: Vec<u32> = (0..17).collect();
    for (channels, rate, in_use) in [
        // 3 channels on 4 lanes and 5 on 8, in the first inputs and with gaps
        (vec![0, 1, 2], 500e6, 0b111),
        (vec![4, 9, 30], 500e6, 0b111),
        (vec![0, 1, 2, 3, 4], 250e6, 0b1_1111),
        (vec![31, 2, 17, 8, 5], 250e6, 0b1_1111),
        // 32 lanes hold every input as it is, so the bits are the inputs'
        (seventeen, 50e6, 0x0001_FFFF),
        (vec![0, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 31], 50e6, 0x800F_FFE1),
        // folded, the bits are the channels'
        (vec![7], 1e9, 0b1),
        (vec![3, 20], 1e9, 0b11),
    ] {
        let words = start_of(fast(false, true), channels.clone(), rate, None);
        assert_eq!(words.len(), 12, "{channels:?}");
        assert_eq!(words[10], in_use, "{channels:?}");
        assert_eq!(words[11], 0, "no table to wait for");
        assert_eq!(words[2..6], [0; 4], "no trigger");
    }
}

#[test]
fn words_6_to_8_are_the_map_or_the_first_inputs_as_before() {
    let map = fpga_wire::LaneMap::new(&[4, 9, 30, 0]).unwrap();
    assert_eq!(start_of(fast(false, true), vec![4, 9, 30], 500e6, None)[6..9], map.words());
    let first = fpga_wire::LaneMap::new(&[0, 1, 2, 3]).unwrap();
    assert_eq!(start_of(fast(false, true), vec![0, 1, 2], 500e6, None)[6..9], first.words());
}

#[test]
fn a_trigger_in_the_starts_words_goes_with_the_lanes() {
    // a design with a window and no table: an inputs build with the modes
    let mut windowed = fast(false, true);
    windowed.window_words = Some(4_096);
    let trigger = level(&[(9, TriggerKind::High)]);
    let words = start_of(windowed, vec![4, 9, 30], 500e6, Some(trigger));
    assert_eq!(words[10], 0b111);
    assert_eq!((words[2], words[3]), (0b010, 0b010), "input 9 is on lane 1");
}

#[test]
fn a_table_still_waits_on_an_input_that_is_not_captured() {
    let trigger = level(&[(12, TriggerKind::Rising)]);
    let words = start_of(fast_release(false, true), vec![4, 9, 30], 500e6, Some(trigger));
    assert_eq!(words[10], 0b111, "input 12 takes no lane");
    assert_eq!(words[11] & 1, 1, "the start waits for the table");
    assert_ne!(words[11] >> 16, 0, "with its nonce");
}

#[test]
fn a_design_without_the_flag_is_sent_no_word_10() {
    let mut without_flag = fast(false, true);
    without_flag.features.settings.as_mut().unwrap().lanes_in_use = false;
    // and one from before the settings
    let mut without_settings = fast(false, true);
    without_settings.features.settings = None;
    for report in [without_flag, without_settings] {
        let words = start_of(report, vec![4, 9, 30], 500e6, None);
        assert!(words.len() < 11, "{words:?}");
        assert_eq!(settings::start_settings(&words).lanes, 0);
    }
}

#[test]
fn the_captured_channels_are_the_same_with_the_lanes_named() {
    // lanes 0 to 2 are inputs 4, 9 and 30; the spare lane is 0, as the design holds it
    let value = |index: u64| u32::from(index % 8 < 3) | u32::from(index % 32 < 9) << 2;
    let mut blocks = Vec::new();
    let mut encoder = Encoder::new(Width::W4);
    for index in 0..1_000 {
        encoder.push(value(index), &mut |block| blocks.push(*block));
    }
    encoder.finish(&mut |block| blocks.push(*block));
    let captured = |report: Report| {
        let mut bench = Bench::new(MODEL_DLA32, &blocks);
        let mut sink = Recorder::default();
        let mut device = analyser(&mut bench).with_report(report);
        device.configure(&stream_config(vec![4, 9, 30], 500e6, 1_000)).unwrap();
        device.run(&mut sink, &StopSignal::new()).unwrap();
        assert_eq!(sink.end, 1_000);
        (sink.initial, sink.edges)
    };
    let mut without_flag = fast(false, true);
    without_flag.features.settings = None;
    assert_eq!(captured(fast(false, true)), captured(without_flag));
}
