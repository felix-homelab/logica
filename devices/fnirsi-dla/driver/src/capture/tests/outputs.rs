//! The outputs between captures, against the fake firmware and design: what goes to the design,
//! what is said of an output when it confirms and when it does not, the offs at open, close, drop
//! and after errors, and the firmware's 5 s.

use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use logica_fnirsi_dla_protocol::design::features::OutputCaps;
use logica_fnirsi_dla_protocol::design::{Report, Status, fast_release};
use logica_fnirsi_dla_protocol::ours::{DESCRIBE, READ_PORTS};
use logica_fnirsi_dla_protocol::settings::{self, OutputSetting};

use super::*;
use crate::outputs::setting;

/// The bench shared with the analyser, which needs a link of its own for its outputs' thread.
#[derive(Clone)]
struct Shared(Arc<Mutex<Bench>>);

impl Shared {
    fn new(blocks: &[Packed]) -> Self {
        let mut bench = Bench::new(MODEL_DLA32, blocks);
        bench.fake.chip.report = Some(fast_release(false, true).encode().unwrap());
        bench.fake.chip.status = Some(Status::default());
        bench.fake.chip.takes_table = true;
        Self(Arc::new(Mutex::new(bench)))
    }

    fn bench(&self) -> MutexGuard<'_, Bench> {
        self.0.lock().unwrap()
    }

    /// The outputs frames sent so far.
    fn frames(&self) -> Vec<settings::Outputs> {
        let bench = self.bench();
        let sent = bench.fake.chip.sent.iter().filter(|sent| sent.0 == settings::OUTPUTS_FRAME);
        sent.map(|sent| settings::Outputs::from_words(&sent.1).unwrap()).collect()
    }

    fn on(&self) -> u8 {
        self.bench().fake.chip.status.unwrap().outputs_on
    }

    fn open_with(&self, report: Report) -> Result<OurAnalyser<Shared>, DeviceError> {
        let firmware = Firmware::identify(self.clone()).unwrap();
        let mut analyser = OurAnalyser::new(firmware, dla_info()).with_report(report);
        analyser.pause = |_| {};
        analyser.with_outputs_kept_every(Duration::from_millis(20))
    }

    fn open(&self) -> OurAnalyser<Shared> {
        self.open_with(fast_release(false, true)).unwrap()
    }
}

impl Link for Shared {
    fn gone(&mut self) -> bool {
        false
    }

    fn send(&mut self, command: &[u8]) -> Result<(), DeviceError> {
        (&mut *self.bench()).send(command)
    }

    fn receive(&mut self, timeout: Duration) -> Result<Option<Vec<u8>>, DeviceError> {
        (&mut *self.bench()).receive(timeout)
    }

    fn command_then_stream(
        &mut self,
        command: &[u8],
        answer: &mut dyn FnMut(&[u8]) -> Result<(), DeviceError>,
        stream: crate::boot::Stream,
        beside: &mut dyn crate::boot::Beside,
        take: &mut dyn FnMut(&[u8]) -> bool,
    ) -> Result<bool, DeviceError> {
        (&mut *self.bench()).command_then_stream(command, answer, stream, beside, take)
    }
}

fn output(index: u32, frequency_hz: f64, duty_percent: f64) -> Output {
    Output { index, enabled: true, frequency_hz, duty_percent }
}

fn off(index: u32) -> Output {
    Output { enabled: false, ..output(index, 1e3, 50.0) }
}

fn enabled(device: &OurAnalyser<Shared>) -> Vec<bool> {
    (0..4).map(|index| device.output_state(index).unwrap().enabled).collect()
}

const CAPS: OutputCaps = OutputCaps { outputs: 4, unit_ps: 5_000, most_period: (1 << 28) - 1 };

#[test]
fn hz_and_percent_become_period_and_high_time_at_both_ends() {
    for (hz, duty, period, high) in [
        (1.0, 50.0, 200_000_000, 100_000_000),
        (1.0, 100.0, 200_000_000, 200_000_000),
        (20e6, 50.0, 10, 5),
        (20e6, 0.0, 10, 0),
        (1e3, 33.0, 200_000, 66_000),
    ] {
        let got = setting(&output(0, hz, duty), CAPS).unwrap();
        assert_eq!(got, OutputSetting { on: true, period, high }, "{hz} Hz, {duty} %");
    }
    // off says nothing, whatever the numbers
    let nonsense = Output { enabled: false, ..output(0, -1.0, 500.0) };
    assert_eq!(setting(&nonsense, CAPS).unwrap(), OutputSetting::default());
}

#[test]
fn what_is_out_of_range_is_refused_with_the_reason() {
    for (hz, duty, why) in [
        (0.999, 50.0, "1 Hz to 20 MHz"),
        (20_000_001.0, 50.0, "1 Hz to 20 MHz"),
        (f64::NAN, 50.0, "1 Hz to 20 MHz"),
        (1e3, -0.1, "0 to 100 percent"),
        (1e3, 100.1, "0 to 100 percent"),
        (1e3, f64::NAN, "0 to 100 percent"),
    ] {
        let error = setting(&output(0, hz, duty), CAPS).unwrap_err();
        assert!(error.0.contains(why), "{hz} {duty}: {}", error.0);
    }
    let short = OutputCaps { most_period: 1_000, ..CAPS };
    let error = setting(&output(0, 1.0, 50.0), short).unwrap_err();
    assert!(error.0.contains("cannot make 1 Hz"), "{}", error.0);
}

#[test]
fn opening_switches_every_output_off_and_offers_them() {
    let shared = Shared::new(&[]);
    let device = shared.open();
    assert_eq!(device.capabilities().outputs, 4);
    assert!(device.output_queue().is_none(), "not during a capture, with this firmware");
    let frames = shared.frames();
    assert_eq!(frames.len(), 1);
    assert_eq!(frames[0].outputs, [OutputSetting::default(); 4]);
    assert_eq!(enabled(&device), [false; 4]);
}

#[test]
fn without_outputs_in_the_design_or_the_guard_in_the_firmware_none_are_offered() {
    let mut none = fast_release(false, true);
    none.features.outputs = None;
    let mut newer = fast_release(false, true);
    newer.features.settings.as_mut().unwrap().version = 2;
    for report in [none, newer] {
        let shared = Shared::new(&[]);
        let mut device = shared.open_with(report).unwrap();
        assert_eq!(device.capabilities().outputs, 0);
        assert!(device.set_output(output(0, 1e3, 50.0)).is_err());
        assert!(shared.frames().is_empty(), "nothing is sent");
    }
    // firmware that leaves an output on when the computer goes: they are still switched off
    let shared = Shared::new(&[]);
    shared.bench().fake.unguarded = true;
    let mut device = shared.open();
    assert_eq!(device.capabilities().outputs, 0);
    let error = device.set_output(output(0, 1e3, 50.0)).unwrap_err();
    assert!(error.0.contains("firmware"), "{}", error.0);
    assert_eq!(shared.frames().len(), 1);
    assert_eq!(shared.on(), 0);
}

#[test]
fn an_off_that_is_not_confirmed_at_open_is_an_error() {
    let shared = Shared::new(&[]);
    shared.bench().fake.chip.refuses_outputs = 9;
    let error = shared.open_with(fast_release(false, true)).err().unwrap();
    assert!(error.0.contains("could not confirm that the outputs are off"), "{}", error.0);
}

#[test]
fn an_output_is_set_with_the_others_as_they_are_and_says_its_true_values() {
    let shared = Shared::new(&[]);
    let mut device = shared.open();
    device.set_output(output(0, 3e6, 50.0)).unwrap();
    device.set_output(output(2, 20e6, 33.0)).unwrap();
    assert_eq!(shared.on(), 0b0101);
    let first = device.output_state(0).unwrap();
    assert_eq!((first.frequency_hz, first.duty_percent), (1e12 / (67.0 * 5_000.0), 34.0 * 100.0 / 67.0));
    let third = device.output_state(2).unwrap();
    assert_eq!((third.frequency_hz, third.duty_percent), (20e6, 30.0));
    let last = shared.frames().pop().unwrap();
    assert_eq!(last.outputs[0], OutputSetting { on: true, period: 67, high: 34 });
    assert!(!last.align, "a running output keeps its phase");
    // the true values ask for the same again
    device.set_output(first).unwrap();
    assert_eq!(shared.frames().pop().unwrap().outputs[0], last.outputs[0]);

    device.set_output(off(0)).unwrap();
    assert_eq!(shared.on(), 0b0100);
    assert_eq!(enabled(&device), [false, false, true, false]);
    let before = shared.frames().len();
    assert!(device.set_output(output(4, 1e3, 50.0)).unwrap_err().0.contains("no output 4"));
    assert!(device.set_output(output(1, 1e9, 50.0)).is_err());
    assert_eq!(shared.frames().len(), before, "what is refused sends nothing");
}

#[test]
fn an_output_the_design_does_not_confirm_is_not_on_and_all_go_off() {
    let shared = Shared::new(&[]);
    let mut device = shared.open();
    device.set_output(output(0, 1e3, 50.0)).unwrap();
    shared.bench().fake.chip.refuses_outputs = 1;
    let error = device.set_output(output(1, 1e3, 50.0)).unwrap_err();
    assert!(error.0.contains("Every output was switched off"), "{}", error.0);
    assert_eq!(enabled(&device), [false; 4]);
    assert_eq!(shared.on(), 0);
}

#[test]
fn an_off_that_is_not_confirmed_leaves_the_output_shown_on_and_lets_the_firmware_act() {
    let shared = Shared::new(&[]);
    let mut device = shared.open();
    device.set_output(output(1, 1e3, 50.0)).unwrap();
    shared.bench().fake.chip.refuses_outputs = 2;
    let error = device.set_output(off(1)).unwrap_err();
    assert!(error.0.contains("could not confirm that the outputs are off"), "{}", error.0);
    assert_eq!(enabled(&device), [false, true, false, false]);
    std::thread::sleep(Duration::from_millis(60));
    let pings = |shared: &Shared| shared.bench().codes.iter().filter(|&&code| code == READ_PORTS).count();
    let before = pings(&shared);
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(pings(&shared), before, "it is no longer held on");
    // asked again, it goes
    device.set_output(off(1)).unwrap();
    assert_eq!(enabled(&device), [false; 4]);
}

#[test]
fn an_idle_analyser_is_spoken_to_only_while_an_output_is_on() {
    let shared = Shared::new(&[]);
    let mut device = shared.open();
    let pings = |shared: &Shared| shared.bench().codes.iter().filter(|&&code| code == READ_PORTS).count();
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(pings(&shared), 0);
    device.set_output(output(0, 1e3, 50.0)).unwrap();
    // waited for, not timed: a busy machine lets the thread run late
    for waited in 0.. {
        if pings(&shared) >= 2 {
            break;
        }
        assert!(waited < 1_000, "no two pings in 10 s");
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(!shared.bench().codes.iter().rev().take(1).any(|&code| code == DESCRIBE), "0xD0 ends a relay");
    device.set_output(off(0)).unwrap();
    std::thread::sleep(Duration::from_millis(60));
    let before = pings(&shared);
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(pings(&shared), before);
}

#[test]
fn closing_and_dropping_switch_the_outputs_off() {
    let shared = Shared::new(&[]);
    let mut device = shared.open();
    device.set_output(output(3, 1e3, 50.0)).unwrap();
    device.close();
    assert_eq!(shared.on(), 0);
    assert_eq!(enabled(&device), [false; 4]);

    let mut device = shared.open();
    device.set_output(output(3, 1e3, 50.0)).unwrap();
    drop(device);
    assert_eq!(shared.on(), 0, "dropped without a close");

    let mut device = shared.open();
    device.set_output(output(3, 1e3, 50.0)).unwrap();
    shared.bench().fake.chip.refuses_outputs = 1;
    device.close();
    assert_eq!(enabled(&device), [false, false, false, true], "not confirmed: not said to be off");
}

/// A capture of 1,000 samples whose trigger fires after 10 s of quiet, with output 0 on.
fn waits_ten_seconds(deaf: bool) -> (Shared, OurAnalyser<Shared>) {
    let mut blocks = Vec::new();
    let mut encoder = Encoder::new(Width::W4);
    for index in 0..2_000 {
        encoder.push(u32::from(index % 20 < 10), &mut |block| blocks.push(*block));
    }
    encoder.trigger(&mut |block| blocks.push(*block));
    for index in 2_000..4_000 {
        encoder.push(u32::from(index % 20 < 10), &mut |block| blocks.push(*block));
    }
    encoder.finish(&mut |block| blocks.push(*block));
    let shared = Shared::new(&blocks);
    shared.bench().waits_first = 40;
    let mut device = shared.open();
    device.set_output(output(0, 1e3, 50.0)).unwrap();
    let mut config = stream_config(vec![0], 1e6, 1_000);
    config.trigger = Some(level(&[(0, TriggerKind::Rising)]));
    config.trigger.as_mut().unwrap().position_percent = None;
    device.configure(&config).unwrap();
    if deaf {
        // a driver that sends nothing: what the firmware does then
        shared.bench().fake.unguarded = true;
        lock_firmware(&device).describe().unwrap();
    }
    device.run(&mut Recorder::default(), &StopSignal::new()).unwrap();
    (shared, device)
}

fn lock_firmware(device: &OurAnalyser<Shared>) -> MutexGuard<'_, Firmware<Shared>> {
    device.firmware.lock().unwrap()
}

#[test]
fn an_output_stays_on_through_a_capture_that_waits_long_for_its_trigger() {
    let (shared, device) = waits_ten_seconds(false);
    assert!(!shared.bench().cut, "the firmware saw the computer all along");
    assert_eq!(shared.on(), 1);
    assert!(device.output_state(0).unwrap().enabled);
    // the fake does see the difference: the firmware switches them off after its 5 s
    let (shared, _device) = waits_ten_seconds(true);
    assert!(shared.bench().cut);
}

#[test]
fn a_capture_that_fails_switches_the_outputs_off_and_says_so() {
    let shared = Shared::new(&[]);
    let mut device = shared.open();
    device.set_output(output(0, 1e3, 50.0)).unwrap();
    shared.bench().fake.chip.takes_table = false;
    let mut config = stream_config(vec![0], 1e6, 1_000);
    config.trigger = Some(level(&[(0, TriggerKind::Rising)]));
    device.configure(&config).unwrap();
    let error = device.run(&mut Recorder::default(), &StopSignal::new()).unwrap_err();
    assert!(error.0.contains("Every output was switched off"), "{}", error.0);
    assert_eq!(shared.on(), 0);
    assert_eq!(enabled(&device), [false; 4]);
}

/// A clock the test moves, and the firmware's own time with it.
struct Sleeper(Arc<Mutex<Duration>>);

impl Sleeper {
    /// Opens an analyser whose driver reads this clock.
    fn open(shared: &Shared) -> (Self, OurAnalyser<Shared>) {
        let now = Arc::new(Mutex::new(Duration::from_secs(1_000_000)));
        let device = shared.open();
        let clock = Arc::clone(&now);
        lock_firmware(&device).set_clock(move || std::time::UNIX_EPOCH + *clock.lock().unwrap());
        (Self(now), device)
    }

    /// The computer sleeps: the time passes for the driver and for the firmware, which sends
    /// its off when the sleep was long enough.
    fn sleep(&self, device: &OurAnalyser<Shared>, shared: &Shared, seconds: u64) {
        // held, so that the outputs' thread does not speak halfway through
        let _firmware = lock_firmware(device);
        *self.0.lock().unwrap() += Duration::from_secs(seconds);
        let mut bench = shared.bench();
        let fake = &mut bench.fake;
        fake.commands.tick(&mut fake.chip, u32::try_from(seconds * 1000).unwrap());
    }
}

fn asks(shared: &Shared) -> usize {
    shared.bench().fake.chip.sent.iter().filter(|sent| sent.0 == crate::fpga_wire::DESCRIBE).count()
}

fn two_on(shared: &Shared) -> (Sleeper, OurAnalyser<Shared>) {
    let (clock, mut device) = Sleeper::open(shared);
    device.set_output(output(0, 1e3, 50.0)).unwrap();
    device.set_output(output(2, 1e3, 50.0)).unwrap();
    (clock, device)
}

#[test]
fn outputs_the_firmware_switched_off_while_the_computer_slept_are_listed_off() {
    let shared = Shared::new(&[]);
    let (clock, mut device) = two_on(&shared);
    clock.sleep(&device, &shared, 60);
    assert_eq!(shared.on(), 0, "the firmware's off");
    // the outputs' thread gets there first: the silence is not forgotten with its command
    std::thread::sleep(Duration::from_millis(100));
    let frames = shared.frames().len();
    device.refresh_outputs();
    assert_eq!(enabled(&device), [false; 4]);
    assert_eq!(shared.frames().len(), frames, "nothing is switched on again, or sent at all");
    let asked = asks(&shared);
    device.refresh_outputs();
    assert_eq!(asks(&shared), asked, "asked once");
}

#[test]
fn a_setting_after_a_sleep_switches_on_nothing_but_what_it_says() {
    let shared = Shared::new(&[]);
    let (clock, mut device) = two_on(&shared);
    clock.sleep(&device, &shared, 60);
    device.set_output(output(1, 1e3, 50.0)).unwrap();
    assert_eq!(enabled(&device), [false, true, false, false]);
    assert_eq!(shared.on(), 0b0010);
}

#[test]
fn within_the_firmwares_limit_the_design_is_not_asked() {
    let shared = Shared::new(&[]);
    let (clock, mut device) = two_on(&shared);
    let asked = asks(&shared);
    // under the firmware's limit of 5 s, so it switched nothing off
    clock.sleep(&device, &shared, 4);
    device.refresh_outputs();
    assert_eq!(asks(&shared), asked);
    assert_eq!(enabled(&device), [true, false, true, false]);
}

#[test]
fn the_design_is_what_counts_not_the_clock() {
    let shared = Shared::new(&[]);
    let (clock, mut device) = two_on(&shared);
    // the clock was set forward, or back; the analyser heard all along
    for to in [2_000_000, 10] {
        let asked = asks(&shared);
        {
            let _firmware = lock_firmware(&device);
            *clock.0.lock().unwrap() = Duration::from_secs(to);
        }
        device.refresh_outputs();
        assert!(asks(&shared) > asked, "asked at {to}");
        assert_eq!(enabled(&device), [true, false, true, false]);
    }
}

#[test]
fn an_answer_from_before_the_sleep_is_not_believed() {
    let shared = Shared::new(&[]);
    let (clock, mut device) = two_on(&shared);
    let mut before = fast_release(false, true).encode().unwrap();
    before.extend(shared.bench().fake.chip.status.unwrap().encode());
    clock.sleep(&device, &shared, 60);
    shared.bench().fake.chip.old.push_back(Some(before));
    device.refresh_outputs();
    assert_eq!(enabled(&device), [false; 4]);
}

#[test]
fn a_design_that_does_not_say_is_sent_an_off_and_without_that_they_stay_listed_on() {
    let shared = Shared::new(&[]);
    let (clock, mut device) = two_on(&shared);
    clock.sleep(&device, &shared, 60);
    shared.bench().fake.chip.report = None;
    shared.bench().fake.chip.status = None;
    device.refresh_outputs();
    assert_eq!(enabled(&device), [true, false, true, false], "not confirmed off");
    assert_eq!(shared.frames().last().unwrap().outputs, [OutputSetting::default(); 4]);
    // it answers again: nothing is switched on, and what is off is said to be
    clock.sleep(&device, &shared, 60);
    shared.bench().fake.chip.report = Some(fast_release(false, true).encode().unwrap());
    shared.bench().fake.chip.status = Some(Status::default());
    device.refresh_outputs();
    assert_eq!(enabled(&device), [false; 4]);
}
