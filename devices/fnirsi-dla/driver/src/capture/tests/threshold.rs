//! The threshold in volts, against the fake firmware and a report with **made-up** voltages, as
//! no design reports any, and with those measured on the board of the DLA-32 Plus.

use std::cell::{Cell, RefCell};

use logica_dla_firmware::identity::MODEL_DLA16;
use logica_fnirsi_dla_protocol::design::{
    Report, Status, ThresholdCaps, ThresholdLine, fast_dla16, fast_release,
};
use logica_fnirsi_dla_protocol::ours::{HSPI, STREAM_TEST};

use super::*;
use crate::threshold::board_settles;

thread_local! {
    /// The commands sent and the waits, in order, on this test's thread.
    static LOG: RefCell<Vec<Did>> = const { RefCell::new(Vec::new()) };
    /// The next frame to the design does not reach the analyser.
    static FAILS: Cell<bool> = const { Cell::new(false) };
}

/// `0xDC` with 7: sends a frame of at most a command's words (`ours::hspi_send`), here the start.
const SEND_FRAME: u8 = 7;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Did {
    /// A command's code and the byte behind it.
    Sent(u8, u8),
    Waited(Duration),
}

/// Notes a command; every [`Bench`] calls it.
pub(super) fn sent(command: &[u8]) -> Result<(), DeviceError> {
    let &[_, code, ref rest @ ..] = command else { return Ok(()) };
    let did = Did::Sent(code, rest.first().copied().unwrap_or(0));
    LOG.with_borrow_mut(|log| log.push(did));
    if did == Did::Sent(HSPI, SEND_FRAME) && FAILS.take() {
        return Err(DeviceError::new("made up: the link failed"));
    }
    Ok(())
}

pub(super) fn wait(time: Duration) {
    LOG.with_borrow_mut(|log| log.push(Did::Waited(time)));
}

/// The waits since this was last asked, each checked to lie between the start and the relay.
pub(super) fn waits() -> Vec<Duration> {
    let log = LOG.take();
    let mut waits = Vec::new();
    for (at, did) in log.iter().enumerate() {
        if let Did::Waited(time) = did {
            assert_eq!(log[at - 1], Did::Sent(HSPI, SEND_FRAME), "after the start");
            assert!(
                matches!(log[at + 1], Did::Sent(STREAM_TEST, _)),
                "before the relay, whose first credit samples"
            );
            waits.push(*time);
        }
    }
    waits
}

const SETTLE: Duration = Duration::from_millis(30);

/// **Made up**: sign 0 falls from 4 V by 4.5 mV a step, sign 1 from 5.5 V by 2 mV.
fn report() -> Report {
    let mut report = fast_release(false, true);
    report.features.threshold = Some(ThresholdCaps {
        steps: 2_048,
        settle_us: 30_000,
        lowest_uv: -5_000_000,
        highest_uv: 5_000_000,
        signs: [
            ThresholdLine { at_zero_uv: 4_000_000, per_step_uv: -4_500 },
            ThresholdLine { at_zero_uv: 5_500_000, per_step_uv: -2_000 },
        ],
    });
    report
}

fn blocks() -> Vec<Packed> {
    let mut blocks = Vec::new();
    let mut encoder = Encoder::new(Width::W4);
    for index in 0..4_000u64 {
        encoder.push(u32::from(index / 10 % 2 == 1), &mut |block| blocks.push(*block));
    }
    blocks
}

fn device(bench: &mut Bench, report: Report) -> OurAnalyser<&mut Bench> {
    bench.fake.chip.status = Some(Status::default());
    bench.from_the_start = true;
    let mut device = analyser(bench).with_report(report);
    device.pause = wait;
    device
}

/// A capture of 100 samples at a threshold, and what the capture says of it.
fn capture(device: &mut OurAnalyser<&mut Bench>, volts: Option<f64>) -> Vec<Option<f64>> {
    let mut config = stream_config(vec![0, 3], 1e6, 100);
    config.threshold_volts = volts;
    device.configure(&config).unwrap();
    let mut sink = Recorder::default();
    device.run(&mut sink, &StopSignal::new()).unwrap();
    sink.thresholds
}

/// The threshold words (word 1) of the starts sent.
fn words(bench: &Bench) -> Vec<u32> {
    bench.fake.chip.sent.iter().filter(|sent| sent.0 == fpga_wire::START).map(|sent| sent.1[1]).collect()
}

#[test]
fn a_model_that_was_not_measured_offers_no_threshold() {
    let mut bench = Bench::new(0x12, &[]);
    let mut device = device(&mut bench, fast_release(false, true));
    assert_eq!(device.capabilities().threshold, None);
    let mut asked = stream_config(vec![0], 1e6, 100);
    asked.threshold_volts = Some(1.6);
    assert_eq!(device.configure(&asked).unwrap_err().0, "This device has no adjustable threshold.");
    assert_eq!(device.setting, InputsSetting::UNMEASURED, "not a measured board's 1.6 V");
}

#[test]
fn the_dla_32_plus_takes_a_voltage_with_a_design_that_says_none() {
    let mut bench = Bench::new(MODEL_DLA32, &blocks());
    let mut device = device(&mut bench, fast_release(false, true));
    assert_eq!(device.capabilities().threshold, Some((-5.1, 5.1, 0.01)), "by the measured lines");
    assert_eq!(capture(&mut device, None), [Some(1.6), Some(1.6)], "1.6 V when none is chosen");
    assert_eq!(waits(), [board_settles()]);
    assert_eq!(capture(&mut device, Some(0.9)), [Some(0.9), Some(0.9)], "for 1.8 V logic");
    assert_eq!(waits(), [board_settles()], "a new one");
    let mut asked = stream_config(vec![0], 1e6, 100);
    for volts in [-5.11, 5.11] {
        asked.threshold_volts = Some(volts);
        assert!(device.configure(&asked).unwrap_err().0.contains("between -5.1 V and 5.1 V"));
    }
    drop(device);
    assert_eq!(words(&bench), [InputsSetting::AT_1V6.word(), 386]);
}

#[test]
fn the_dla_16_plus_takes_a_voltage_with_a_design_that_says_none() {
    let mut bench = Bench::new(MODEL_DLA16, &blocks());
    let mut device = device(&mut bench, fast_dla16(false, true));
    assert_eq!(device.capabilities().threshold, Some((-5.1, 5.1, 0.01)));
    assert_eq!(capture(&mut device, None), [Some(1.6), Some(1.6)], "1.6 V when none is chosen");
    assert_eq!(waits(), [board_settles()]);
    for volts in [-5.1, 0.9, 5.1] {
        assert_eq!(capture(&mut device, Some(volts)), [Some(volts), Some(volts)]);
        assert_eq!(waits(), [board_settles()], "{volts} V");
    }
    let mut asked = stream_config(vec![0], 1e6, 100);
    asked.threshold_volts = Some(5.11);
    assert!(device.configure(&asked).unwrap_err().0.contains("between -5.1 V and 5.1 V"));
    drop(device);
    let sign_1 = 1 << 11;
    assert_eq!(words(&bench), [216, 1_757, 377, 953 | sign_1]);
}

#[test]
fn the_dla_32_plus_goes_from_end_to_end_and_waits_after_each_change() {
    let mut bench = Bench::new(MODEL_DLA32, &blocks());
    let mut device = device(&mut bench, fast_release(false, true));
    for volts in [-5.1, 5.1, 2.58, 2.59] {
        assert_eq!(capture(&mut device, Some(volts)), [Some(volts), Some(volts)]);
        assert_eq!(waits(), [board_settles()], "{volts} V");
    }
    drop(device);
    let sign_1 = 1 << 11;
    assert_eq!(words(&bench), [1_757, 962 | sign_1, 2, 1_535 | sign_1]);
}

#[test]
fn a_change_of_the_sign_alone_is_waited_for() {
    let mut bench = Bench::new(MODEL_DLA32, &blocks());
    let mut device = device(&mut bench, fast_release(false, true));
    let at_1v6 = InputsSetting::AT_1V6;
    device.threshold_set = Some((at_1v6.duty, !at_1v6.sign));
    capture(&mut device, None);
    assert_eq!(waits(), [board_settles()]);
    capture(&mut device, None);
    assert_eq!(waits(), [], "the same duty and sign");
}

#[test]
fn it_says_beforehand_how_long_it_waits_so_that_other_devices_start_with_it() {
    let mut bench = Bench::new(MODEL_DLA32, &blocks());
    let mut device = device(&mut bench, report());
    assert_eq!(device.starts_after(), Duration::ZERO, "nothing is configured");
    let mut config = stream_config(vec![0], 1e6, 100);
    device.configure(&config).unwrap();
    assert_eq!(device.starts_after(), SETTLE);
    capture(&mut device, None);
    assert_eq!(waits(), [SETTLE], "as it said");
    assert_eq!(device.starts_after(), Duration::ZERO, "the same threshold again");
    config.threshold_volts = Some(-2.5);
    device.configure(&config).unwrap();
    assert_eq!(device.starts_after(), SETTLE, "another one");
}

#[test]
fn a_new_threshold_goes_with_the_start_and_is_waited_for_before_the_first_credit() {
    let mut bench = Bench::new(MODEL_DLA32, &blocks());
    let mut device = device(&mut bench, report());
    assert_eq!(device.capabilities().threshold, Some((-5.0, 5.0, 0.01)));
    // what the design had before is not known: the first capture waits
    assert_eq!(capture(&mut device, None), [Some(1.6), Some(1.6)], "1.6 V when none is chosen");
    assert_eq!(waits(), [SETTLE]);
    capture(&mut device, Some(1.6));
    assert_eq!(waits(), [], "the same again");
    assert_eq!(capture(&mut device, Some(-2.5)), [Some(-2.5), Some(-2.5)]);
    assert_eq!(waits(), [SETTLE], "a new one");
    drop(device);
    let word = |duty: u32, sign: u32| duty | sign << 11;
    // 1.6 V: 3.9 V / 2 mV below sign 1's start; -2.5 V: 6.5 V / 4.5 mV below sign 0's
    assert_eq!(words(&bench), [word(1_950, 1), word(1_950, 1), word(1_444, 0)]);
}

#[test]
fn a_voltage_out_of_the_range_is_refused_before_anything_is_sent() {
    let mut bench = Bench::new(MODEL_DLA32, &[]);
    let mut device = device(&mut bench, report());
    let mut config = stream_config(vec![0], 1e6, 100);
    for volts in [-5.1, 5.1] {
        config.threshold_volts = Some(volts);
        assert!(device.configure(&config).unwrap_err().0.contains("between -5 V and 5 V"));
    }
    drop(device);
    assert_eq!(words(&bench), [0u32; 0]);
}

#[test]
fn after_a_start_that_failed_the_threshold_counts_as_not_known() {
    let mut bench = Bench::new(MODEL_DLA32, &blocks());
    let mut device = device(&mut bench, report());
    capture(&mut device, None);
    assert_eq!(waits(), [SETTLE]);
    FAILS.set(true);
    let config = stream_config(vec![0], 1e6, 100);
    device.configure(&config).unwrap();
    assert!(device.run(&mut Recorder::default(), &StopSignal::new()).is_err());
    assert_eq!(waits(), [], "nothing is captured, so nothing is waited for");
    capture(&mut device, None);
    assert_eq!(waits(), [SETTLE], "the start may have set another one");
}
