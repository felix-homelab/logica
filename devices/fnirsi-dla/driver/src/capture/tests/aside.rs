//! Whole captures over the USB link: nothing goes to the analyser while the stream is asked for,
//! as a transfer that meets a burst of the stream breaks both (#300, firmware/usb3-research.md,
//! "Another transfer beside a stream").

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use logica_device::{ControlRequest, OutputQueue, TransferDone, Transport};
use logica_dla_firmware::commands::{HSPI, READ_PORTS};
use logica_fnirsi_dla_protocol::design::{Status, fast_release};
use logica_fnirsi_dla_protocol::ours::{STREAM_ENDPOINT, STREAM_TEST};
use logica_fnirsi_dla_protocol::settings::{OUTPUTS_FRAME, Outputs as Frame};

use super::*;
use crate::boot::UsbLink;

/// The fake firmware and design as a USB device with transfers that wait. It panics when anything
/// but the stream's own start reaches the analyser while a read of the stream waits.
struct Bus {
    bench: Bench,
    /// The reads of the stream that wait, and how much each asks for.
    reads: VecDeque<(u64, usize)>,
    finished: VecDeque<TransferDone>,
    next: u64,
    /// A relay runs: until the stream's endpoint is started again, or a command ends it.
    streams: bool,
    /// The stream fails once this many bytes of it were read.
    fails_after: usize,
    /// The analyser is pulled once this many bytes of the stream were read.
    pulled_after: usize,
    /// One up for each time it was plugged in.
    plugged: u32,
    /// Commands to an analyser that was gone, without those that keep its outputs on: they come from
    /// a thread of their own, at any time.
    in_vain: usize,
    /// The most one read of the stream brings.
    most_a_read: usize,
    /// What the person changes once so many bytes of the stream were read, and where to.
    changes: VecDeque<(usize, Output)>,
    queue: Option<OutputQueue>,
    /// Outputs frames that came while the relay ran.
    beside: usize,
}

/// With how often the analyser had been plugged in when this was opened.
#[derive(Clone)]
struct Wire(Arc<Mutex<Bus>>, u32);

impl Wire {
    fn new(blocks: &[Packed]) -> Self {
        let mut bench = Bench::new(MODEL_DLA32, blocks);
        bench.fake.chip.report = Some(fast_release(false, true).encode().unwrap());
        bench.fake.chip.status = Some(Status::default());
        bench.fake.chip.takes_table = true;
        let bus = Bus {
            bench,
            reads: VecDeque::new(),
            finished: VecDeque::new(),
            next: 0,
            streams: false,
            fails_after: usize::MAX,
            pulled_after: usize::MAX,
            plugged: 0,
            in_vain: 0,
            most_a_read: usize::MAX,
            changes: VecDeque::new(),
            queue: None,
            beside: 0,
        };
        Self(Arc::new(Mutex::new(bus)), 0)
    }

    fn bus(&self) -> MutexGuard<'_, Bus> {
        self.0.lock().unwrap()
    }

    fn open(&self) -> OurAnalyser<UsbLink<Wire>> {
        let wire = Self(Arc::clone(&self.0), self.bus().plugged);
        let firmware = Firmware::identify(UsbLink::new(wire)).unwrap();
        let mut analyser = OurAnalyser::new(firmware, dla_info()).with_report(fast_release(false, true));
        analyser.pause = |_| {};
        analyser.with_outputs_kept_every(Duration::from_millis(20)).unwrap()
    }

    /// The bus, for a transfer; an error when the analyser this was opened to is gone.
    fn there(&self) -> Result<MutexGuard<'_, Bus>, DeviceError> {
        let bus = self.bus();
        if bus.plugged == self.1 {
            return Ok(bus);
        }
        Err(DeviceError::new("The USB write to endpoint 0x02 failed: device disconnected."))
    }

    /// Pulls the analyser and plugs it in again: it starts anew.
    fn replug(&self) {
        let mut bus = self.bus();
        bus.plugged += 1;
        bus.reads.clear();
        bus.finished.clear();
        (bus.streams, bus.pulled_after, bus.bench.played) = (false, usize::MAX, 0);
    }

    /// The commands sent from `from` on, by their codes.
    fn codes(&self, from: usize) -> Vec<u8> {
        self.bus().bench.codes[from..].to_vec()
    }
}

impl Bus {
    fn unasked(&self, what: &str) {
        assert!(self.reads.is_empty(), "{what} while {} reads of the stream wait", self.reads.len());
    }

    fn id(&mut self) -> u64 {
        self.next += 1;
        self.next
    }
}

impl Transport for Wire {
    fn gone(&mut self) -> bool {
        self.bus().plugged != self.1
    }

    fn control_in(&mut self, _: ControlRequest, _: usize, _: Duration) -> Result<Vec<u8>, DeviceError> {
        self.bus().unasked("a control request");
        Err(DeviceError::new("No control requests here."))
    }

    fn control_out(&mut self, _: ControlRequest, _: &[u8], _: Duration) -> Result<(), DeviceError> {
        self.bus().unasked("a control request");
        Err(DeviceError::new("No control requests here."))
    }

    fn submit_bulk_in(&mut self, endpoint: u8, len: usize) -> Result<u64, DeviceError> {
        let mut bus = self.there()?;
        let id = bus.id();
        if endpoint == STREAM_ENDPOINT {
            bus.reads.push_back((id, len));
        } else if let Some(data) = (&mut bus.bench).receive(Duration::ZERO)? {
            // the command before it was checked, and the start's reply comes before its stream
            bus.finished.push_back(TransferDone { id, data });
        }
        Ok(id)
    }

    fn submit_bulk_out(&mut self, _: u8, data: Vec<u8>) -> Result<u64, DeviceError> {
        if self.gone() && data.get(1) != Some(&READ_PORTS) {
            self.bus().in_vain += 1;
        }
        let mut bus = self.there()?;
        let start = data.get(1) == Some(&STREAM_TEST);
        if start {
            assert!(!bus.streams, "a stream is started while one runs");
            bus.streams = true;
        } else {
            bus.unasked(&format!("the command {:02x?}", &data[..data.len().min(8)]));
            bus.streams &= during_relay(&data) != DuringRelay::EndsIt;
            let outputs = data.get(..8) == Some(&[0x0A, HSPI, 7, 9, 5, 0, 0, 0]);
            bus.beside += usize::from(bus.streams && outputs);
        }
        (&mut bus.bench).send(&data)?;
        let id = bus.id();
        bus.finished.push_back(TransferDone { id, data: Vec::new() });
        Ok(id)
    }

    fn reap(&mut self, _: Duration) -> Result<Option<TransferDone>, DeviceError> {
        let mut bus = self.there()?;
        if let Some(done) = bus.finished.pop_front() {
            return Ok(Some(done));
        }
        let (played, all) = (bus.bench.played, bus.bench.stream.len());
        while let Some((_, output)) = bus.changes.pop_front_if(|(at, _)| *at <= played) {
            bus.queue.as_ref().unwrap().push(output).unwrap();
        }
        if bus.bench.waits_first > 0 {
            bus.bench.waits_first -= 1;
        } else if played >= bus.pulled_after {
            drop(bus);
            self.replug();
            return Err(DeviceError::new("The USB read from endpoint 0x82 failed: transfer was cancelled."));
        } else if played >= bus.fails_after {
            return Err(DeviceError::new("Not responding."));
        } else if played < all
            && let Some((id, len)) = bus.reads.pop_front()
        {
            let end = all.min(played + len.min(bus.most_a_read));
            bus.bench.played = end;
            return Ok(Some(TransferDone { id, data: bus.bench.stream[played..end].to_vec() }));
        }
        Ok(None)
    }

    fn cancel_all(&mut self) {
        let mut bus = self.bus();
        bus.reads.clear();
        bus.finished.clear();
    }

    fn take_back(&mut self, endpoint: u8) -> Result<Vec<TransferDone>, DeviceError> {
        assert_eq!(endpoint, STREAM_ENDPOINT);
        self.bus().reads.clear();
        Ok(Vec::new())
    }

    fn clear_halt(&mut self, endpoint: u8) -> Result<(), DeviceError> {
        let mut bus = self.bus();
        bus.unasked("a cleared halt");
        // the firmware ends its relay then
        bus.streams &= endpoint != STREAM_ENDPOINT;
        Ok(())
    }
}

/// 40,000 samples of input 0, and a trigger after 2,000.
fn blocks() -> Vec<Packed> {
    let mut blocks = Vec::new();
    let mut encoder = Encoder::new(Width::W4);
    for index in 0..40_000 {
        if index == 2_000 {
            encoder.trigger(&mut |block| blocks.push(*block));
        }
        encoder.push(u32::from(index % 20 < 10), &mut |block| blocks.push(*block));
    }
    encoder.finish(&mut |block| blocks.push(*block));
    blocks
}

fn waits_for_a_trigger() -> CaptureConfig {
    let mut config = stream_config(vec![0], 1e6, 1_000);
    config.trigger = Some(level(&[(0, TriggerKind::Rising)]));
    config.trigger.as_mut().unwrap().position_percent = None;
    config
}

fn switched_on() -> Output {
    Output { index: 0, enabled: true, frequency_hz: 1e3, duty_percent: 50.0 }
}

#[test]
fn a_capture_that_waits_for_its_trigger_is_spoken_to_only_while_its_stream_is_not_asked_for() {
    let wire = Wire::new(&blocks());
    let mut device = wire.open();
    device.set_output(switched_on()).unwrap();
    device.configure(&waits_for_a_trigger()).unwrap();
    // 10 s of quiet in looks of 250 ms: a command every 2.5 s
    wire.bus().bench.waits_first = 40;
    let from = wire.codes(0).len();
    let mut sink = Recorder::default();
    device.run(&mut sink, &StopSignal::new()).unwrap();
    assert_eq!(sink.end, 1_000);
    let codes = wire.codes(from);
    let started = codes.iter().position(|&code| code == STREAM_TEST).unwrap();
    let kept = codes[started..].iter().take_while(|&&code| code != HSPI).filter(|&&code| code == READ_PORTS);
    assert!(kept.count() >= 3, "{codes:02x?}");
}

#[test]
fn every_way_a_capture_ends_takes_the_stream_s_reads_back_before_the_design_is_stopped() {
    let wire = Wire::new(&blocks());
    let mut device = wire.open();
    device.configure(&stream_config(vec![0], 1e6, 1_000)).unwrap();
    let mut run = |stop: &StopSignal| {
        wire.bus().bench.played = 0;
        let from = wire.codes(0).len();
        let result = device.run(&mut Recorder::default(), stop);
        let codes = wire.codes(from);
        let started = codes.iter().position(|&code| code == STREAM_TEST).unwrap();
        assert!(codes[started + 1..].contains(&HSPI), "the design is stopped: {codes:02x?}");
        let bus = wire.bus();
        assert!(bus.reads.is_empty(), "nothing is asked for any more");
        assert!(!bus.streams, "the relay has ended: {codes:02x?}");
        result
    };
    // at its length, with reads still waiting
    run(&StopSignal::new()).unwrap();
    // by the person
    let stop = StopSignal::new();
    stop.stop();
    run(&stop).unwrap();
    // by a stream that fails, and the next capture runs
    wire.bus().fails_after = 0;
    let error = run(&StopSignal::new()).unwrap_err();
    assert!(error.0.contains("Not responding."), "{error}");
    wire.bus().fails_after = usize::MAX;
    run(&StopSignal::new()).unwrap();
}

#[test]
fn an_analyser_that_was_pulled_says_so_is_left_alone_and_captures_once_opened_again() {
    let wire = Wire::new(&blocks());
    let config = stream_config(vec![0], 1e6, 30_000);
    for in_a_capture in [true, false] {
        let mut device = wire.open();
        device.configure(&config).unwrap();
        assert!(!device.gone());
        let mut sink = Recorder::default();
        if in_a_capture {
            let half = wire.bus().bench.stream.len() / 2;
            wire.bus().pulled_after = half;
            let error = device.run(&mut sink, &StopSignal::new()).unwrap_err();
            assert!(error.0.contains("cancelled") && !error.0.contains("output"), "{}", error.0);
            assert!(sink.end > 0, "what came before is kept");
        } else {
            device.set_output(switched_on()).unwrap();
            wire.replug();
        }
        assert!(device.gone(), "in a capture: {in_a_capture}");
        let asked = wire.bus().in_vain;
        device.close();
        drop(device);
        assert_eq!(wire.bus().in_vain, asked, "a closing handle asks nothing of it");

        let mut device = wire.open();
        device.configure(&config).unwrap();
        let mut sink = Recorder::default();
        device.run(&mut sink, &StopSignal::new()).unwrap();
        assert_eq!(sink.end, 30_000);
        assert!(!device.gone());
        wire.bus().bench.played = 0;
    }
}

fn output(index: u32, enabled: bool) -> Output {
    Output { index, enabled, ..switched_on() }
}

/// An analyser whose firmware passes outputs frames on, and output 0 on. Its capture is changed as
/// `changes` say, each once so many bytes of the stream were read.
fn changed_in_a_capture(changes: &[(usize, Output)]) -> (Wire, OurAnalyser<UsbLink<Wire>>) {
    let wire = Wire::new(&blocks());
    wire.bus().bench.fake.sets_relaying = true;
    let mut device = wire.open();
    device.set_output(switched_on()).unwrap();
    device.configure(&stream_config(vec![0], 1e6, 30_000)).unwrap();
    let mut bus = wire.bus();
    bus.queue = device.output_queue();
    bus.changes = changes.iter().copied().collect();
    bus.most_a_read = 4 * BLOCK_BYTES;
    drop(bus);
    (wire, device)
}

fn last_frame(wire: &Wire) -> Frame {
    let bus = wire.bus();
    let sent = &bus.bench.fake.chip.sent;
    Frame::from_words(&sent.iter().rfind(|sent| sent.0 == OUTPUTS_FRAME).unwrap().1).unwrap()
}

fn on(device: &OurAnalyser<UsbLink<Wire>>) -> Vec<bool> {
    (0..4).map(|index| device.output_state(index).unwrap().enabled).collect()
}

/// What the capture said of the outputs.
fn said_of_outputs(sink: &Recorder) -> String {
    sink.notes.iter().filter(|note| note.contains("output")).cloned().collect::<Vec<_>>().join(" ")
}

#[test]
fn outputs_changed_in_a_capture_reach_the_design_and_cost_no_sample() {
    let (_, mut device) = changed_in_a_capture(&[]);
    let mut plain = Recorder::default();
    device.run(&mut plain, &StopSignal::new()).unwrap();

    let at = 8 * BLOCK_BYTES;
    // two at once go as one frame, the later word on an output stands, and what cannot be is refused
    let changes =
        [(at, output(1, true)), (at, output(0, false)), (at, output(2, true)), (at, output(2, false))];
    let (wire, mut device) = changed_in_a_capture(&changes);
    let queue = device.output_queue().unwrap();
    assert!(queue.push(output(4, true)).unwrap_err().0.contains("no output 4"));
    assert!(queue.push(Output { frequency_hz: 1e9, ..output(1, true) }).is_err());
    let mut sink = Recorder::default();
    device.run(&mut sink, &StopSignal::new()).unwrap();
    assert_eq!((sink.end, &sink.initial, &sink.edges), (plain.end, &plain.initial, &plain.edges));
    assert_eq!(wire.bus().beside, 1);
    assert_eq!(last_frame(&wire).outputs.map(|output| output.on), [false, true, false, false]);
    assert!(!last_frame(&wire).align, "the others keep their phase");
    assert_eq!(on(&device), [false, true, false, false]);
    assert_eq!(said_of_outputs(&sink), "");
    // what is set next leaves it as it is
    device.set_output(output(3, true)).unwrap();
    assert_eq!(on(&device), [false, true, false, true]);
}

#[test]
fn an_output_is_changed_while_the_capture_waits_for_its_trigger() {
    let (wire, mut device) = changed_in_a_capture(&[(0, output(3, true))]);
    device.configure(&waits_for_a_trigger()).unwrap();
    wire.bus().bench.waits_first = 3;
    let mut sink = Recorder::default();
    device.run(&mut sink, &StopSignal::new()).unwrap();
    assert_eq!((sink.end, wire.bus().beside), (1_000, 1));
    assert_eq!(on(&device), [true, false, false, true]);
}

#[test]
fn a_change_the_design_does_not_confirm_switches_all_off_and_keeps_the_capture() {
    for (refuses, off) in [(1, true), (2, false)] {
        let (wire, mut device) = changed_in_a_capture(&[(1, output(1, true))]);
        wire.bus().bench.fake.chip.refuses_outputs = refuses;
        let mut sink = Recorder::default();
        device.run(&mut sink, &StopSignal::new()).unwrap();
        assert_eq!(sink.end, 30_000);
        let said = said_of_outputs(&sink);
        assert!(said.contains("not known") && said.contains("did not confirm"), "{said}");
        if off {
            assert!(said.contains("Every output was switched off."), "{said}");
            assert_eq!(on(&device), [false; 4]);
        } else {
            // both may be on, so neither is said to be off
            assert!(said.contains("could not confirm that the outputs are off"), "{said}");
            assert_eq!(on(&device), [true, true, false, false]);
        }
    }
}

#[test]
fn a_change_that_does_not_go_out_ends_the_capture_and_switches_all_off() {
    let (wire, mut device) = changed_in_a_capture(&[(8 * BLOCK_BYTES, output(1, true))]);
    wire.bus().bench.fake.chip.keeps_outputs = true;
    let mut sink = Recorder::default();
    let error = device.run(&mut sink, &StopSignal::new()).unwrap_err();
    assert!(error.0.contains("did not reach the capture design"), "{error}");
    assert!(error.0.contains("could not confirm that the outputs are off"), "{error}");
    assert!(sink.end > 0, "what came before is kept");
    assert_eq!(on(&device), [true, true, false, false], "not confirmed off");
    wire.bus().bench.fake.chip.keeps_outputs = false;
    device.set_output(output(1, false)).unwrap();
    assert_eq!(on(&device), [false; 4]);
}

#[test]
fn a_change_too_late_for_the_capture_is_made_after_it() {
    // the second comes sooner after the first than the analyser's memory has time to empty
    let (wire, mut device) =
        changed_in_a_capture(&[(BLOCK_BYTES, output(1, true)), (12 * BLOCK_BYTES, output(1, false))]);
    device.run(&mut Recorder::default(), &StopSignal::new()).unwrap();
    assert_eq!(on(&device), [true, false, false, false]);
    assert!(wire.bus().beside >= 1);
    // the engine takes a change until it has the analyser back, and then asks for the outputs
    let queue = device.output_queue().unwrap();
    queue.push(output(2, true)).unwrap();
    device.refresh_outputs();
    assert_eq!(on(&device), [true, false, true, false]);
    // one that is there when all are switched off is not made
    queue.push(output(3, true)).unwrap();
    device.close();
    device.refresh_outputs();
    assert_eq!(on(&device), [false; 4]);
}

#[test]
fn a_change_from_right_after_the_start_is_made_and_one_of_a_failed_capture_does_not_last() {
    // the engine has handed the analyser over, and `run` has not begun yet
    let (wire, mut device) = changed_in_a_capture(&[]);
    let queue = device.output_queue().unwrap();
    queue.push(output(1, true)).unwrap();
    device.run(&mut Recorder::default(), &StopSignal::new()).unwrap();
    assert_eq!((on(&device), wire.bus().beside), (vec![true, true, false, false], 1));
    // with no output on there is nothing to switch off after a failure, and the change goes too
    for index in [0, 1] {
        device.set_output(output(index, false)).unwrap();
    }
    queue.push(output(2, true)).unwrap();
    wire.bus().bench.played = 0;
    wire.bus().fails_after = 0;
    device.run(&mut Recorder::default(), &StopSignal::new()).unwrap_err();
    wire.bus().fails_after = usize::MAX;
    device.refresh_outputs();
    wire.bus().bench.played = 0;
    device.run(&mut Recorder::default(), &StopSignal::new()).unwrap();
    assert_eq!(on(&device), [false; 4]);
}

#[test]
fn firmware_that_does_not_pass_the_frame_on_gets_no_change_during_a_capture() {
    let device = Wire::new(&blocks()).open();
    assert_eq!(device.capabilities().outputs, 4);
    assert!(device.output_queue().is_none());
}
