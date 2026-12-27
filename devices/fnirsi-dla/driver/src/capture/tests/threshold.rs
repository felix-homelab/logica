//! The threshold in volts, against the fake firmware and a report with **made-up** voltages: no
//! design reports any, as none has been measured.

use std::cell::{Cell, RefCell};

use logica_fnirsi_dla_protocol::design::{Report, Status, ThresholdCaps, ThresholdLine, fast_release};
use logica_fnirsi_dla_protocol::ours::{HSPI, STREAM_TEST};

use super::*;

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

fn wait(time: Duration) {
    LOG.with_borrow_mut(|log| log.push(Did::Waited(time)));
}

/// The waits since this was last asked, each checked to lie between the start and the relay.
fn waits() -> Vec<Duration> {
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
fn a_design_without_voltages_keeps_the_fixed_threshold_and_offers_none() {
    let mut bench = Bench::new(MODEL_DLA32, &blocks());
    let mut device = device(&mut bench, fast_release(false, true));
    assert_eq!(device.capabilities().threshold, None);
    assert_eq!(capture(&mut device, None), [None, None], "the capture claims no voltage");
    let mut asked = stream_config(vec![0], 1e6, 100);
    asked.threshold_volts = Some(1.6);
    assert_eq!(device.configure(&asked).unwrap_err().0, "This device has no adjustable threshold.");
    assert_eq!(waits(), [super::super::SETTLE], "what the design had before is not known");
    drop(device);
    assert_eq!(words(&bench), [InputsSetting::LOGIC_3V3.word()]);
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

/// Word 1 of the start that frees the inputs: sign 1, duty 0, the outputs off.
const FREEING: u32 = 1 << 11;
/// That of a normal start: sign 0, duty 384.
const NORMAL: u32 = 384;

/// Duty, sign and outputs of the starts sent, without the levels of the link.
fn thresholds(bench: &Bench) -> Vec<u32> {
    words(bench).iter().map(|word| word & 0x3FFF).collect()
}

/// An analyser as after plugging in, whose design sends one long run at 32 channels.
fn plugged_in(bench: &mut Bench) -> OurAnalyser<&mut Bench> {
    let mut device = device(bench, fast_release(false, true));
    device.may_be_stuck = true;
    device
}

fn long_run() -> Bench {
    Bench::new(MODEL_DLA32, &[quiet_block(0, 0, 1, 6_000_000, false)])
}

/// A capture of 1,000 samples on every channel.
fn capture_all(device: &mut OurAnalyser<&mut Bench>, stop: &StopSignal) -> Recorder {
    device.configure(&stream_config((0..32).collect(), 50e6, 1_000)).unwrap();
    let mut sink = Recorder::default();
    device.run(&mut sink, stop).unwrap();
    sink
}

#[test]
fn the_first_capture_after_plugging_in_frees_the_inputs_first() {
    let mut bench = long_run();
    let mut analyser = plugged_in(&mut bench);
    analyser.unread_report = Some("made up: no report".into());
    let sink = capture_all(&mut analyser, &StopSignal::new());
    assert_eq!(sink.end, 1_000, "only the capture asked for is handed on");
    assert!(sink.notes[0].contains("no report"), "said with the capture the person sees");
    assert_eq!(sink.notes.len(), 2, "and the count: {:?}", sink.notes);
    assert_eq!(waits(), [super::super::SETTLE], "for the normal threshold, not for the other");
    capture_all(&mut analyser, &StopSignal::new());
    assert_eq!(waits(), [], "the same threshold again");
    drop(analyser);
    assert_eq!(thresholds(&bench), [FREEING, NORMAL, NORMAL], "once per connection");

    // plugged in again: opened anew
    bench.fake.chip.sent.clear();
    let mut analyser = plugged_in(&mut bench);
    capture_all(&mut analyser, &StopSignal::new());
    drop(analyser);
    assert_eq!(thresholds(&bench), [FREEING, NORMAL]);
}

#[test]
fn beside_other_devices_the_inputs_are_freed_before_the_common_start() {
    // what a capture on its own sends
    let mut alone = long_run();
    capture_all(&mut plugged_in(&mut alone), &StopSignal::new());
    waits();

    let mut bench = long_run();
    let mut device = plugged_in(&mut bench);
    device.configure(&stream_config((0..32).collect(), 50e6, 1_000)).unwrap();
    device.prepare(&StopSignal::new());
    assert_eq!(waits(), [], "that is for the start");
    assert_eq!(device.starts_after(), super::super::SETTLE, "the others start that much later");
    capture_all(&mut device, &StopSignal::new());
    assert_eq!(waits(), [super::super::SETTLE]);
    // the next capture of the connection
    device.prepare(&StopSignal::new());
    assert_eq!(device.starts_after(), Duration::ZERO);
    drop(device);
    assert_eq!(thresholds(&bench), [FREEING, NORMAL], "once");
    assert_eq!(bench.codes, alone.codes, "the analyser is told the same as by a capture on its own");
    assert_eq!(bench.fake.chip.sent, alone.fake.chip.sent);
}

#[test]
fn a_new_analyser_frees_its_inputs() {
    let mut bench = long_run();
    let analyser = OurAnalyser::new(Firmware::identify(&mut bench).unwrap(), dla_info());
    assert!(analyser.may_be_stuck);
}

#[test]
fn a_capture_goes_on_when_freeing_the_inputs_fails() {
    let mut bench = long_run();
    let mut device = plugged_in(&mut bench);
    FAILS.set(true);
    assert_eq!(capture_all(&mut device, &StopSignal::new()).end, 1_000);
    assert!(!FAILS.get(), "the start that frees them failed");
    assert_eq!(waits(), [super::super::SETTLE], "it may have set the threshold all the same");
    capture_all(&mut device, &StopSignal::new());
    drop(device);
    assert_eq!(thresholds(&bench), [NORMAL, NORMAL], "and it is not tried again");
}

#[test]
fn a_stop_while_the_inputs_are_freed_leaves_it_to_the_next_capture() {
    let mut bench = long_run();
    let mut device = plugged_in(&mut bench);
    let stop = StopSignal::new();
    stop.stop();
    capture_all(&mut device, &stop);
    capture_all(&mut device, &StopSignal::new());
    drop(device);
    assert_eq!(thresholds(&bench), [FREEING, NORMAL, FREEING, NORMAL]);
}
