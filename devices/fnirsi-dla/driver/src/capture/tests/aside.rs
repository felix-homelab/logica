//! Whole captures over the USB link: nothing goes to the analyser while the stream is asked for,
//! as a transfer that meets a burst of the stream breaks both (#300, firmware/usb3-research.md,
//! "Another transfer beside a stream").

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use logica_device::{ControlRequest, TransferDone, Transport};
use logica_dla_firmware::commands::{HSPI, READ_PORTS};
use logica_fnirsi_dla_protocol::design::{Status, fast_release};
use logica_fnirsi_dla_protocol::ours::{STREAM_ENDPOINT, STREAM_TEST};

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
}

#[derive(Clone)]
struct Wire(Arc<Mutex<Bus>>);

impl Wire {
    fn new(blocks: &[Packed]) -> Self {
        let mut bench = Bench::new(MODEL_DLA32, blocks);
        bench.fake.chip.report = Some(fast_release(false, true).encode().unwrap());
        bench.fake.chip.status = Some(Status::default());
        bench.fake.chip.takes_table = true;
        Self(Arc::new(Mutex::new(Bus {
            bench,
            reads: VecDeque::new(),
            finished: VecDeque::new(),
            next: 0,
            streams: false,
            fails_after: usize::MAX,
        })))
    }

    fn bus(&self) -> MutexGuard<'_, Bus> {
        self.0.lock().unwrap()
    }

    fn open(&self) -> OurAnalyser<UsbLink<Wire>> {
        let firmware = Firmware::identify(UsbLink::new(self.clone())).unwrap();
        let analyser = OurAnalyser::new(firmware, dla_info()).with_report(fast_release(false, true));
        analyser.with_outputs_kept_every(Duration::from_millis(20)).unwrap()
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
    fn control_in(&mut self, _: ControlRequest, _: usize, _: Duration) -> Result<Vec<u8>, DeviceError> {
        self.bus().unasked("a control request");
        Err(DeviceError::new("No control requests here."))
    }

    fn control_out(&mut self, _: ControlRequest, _: &[u8], _: Duration) -> Result<(), DeviceError> {
        self.bus().unasked("a control request");
        Err(DeviceError::new("No control requests here."))
    }

    fn submit_bulk_in(&mut self, endpoint: u8, len: usize) -> Result<u64, DeviceError> {
        let mut bus = self.bus();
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
        let mut bus = self.bus();
        let start = data.get(1) == Some(&STREAM_TEST);
        if start {
            assert!(!bus.streams, "a stream is started while one runs");
            bus.streams = true;
        } else {
            bus.unasked(&format!("the command {:02x?}", &data[..data.len().min(8)]));
            bus.streams &= during_relay(&data) != DuringRelay::EndsIt;
        }
        (&mut bus.bench).send(&data)?;
        let id = bus.id();
        bus.finished.push_back(TransferDone { id, data: Vec::new() });
        Ok(id)
    }

    fn reap(&mut self, _: Duration) -> Result<Option<TransferDone>, DeviceError> {
        let mut bus = self.bus();
        if let Some(done) = bus.finished.pop_front() {
            return Ok(Some(done));
        }
        let (played, all) = (bus.bench.played, bus.bench.stream.len());
        if bus.bench.waits_first > 0 {
            bus.bench.waits_first -= 1;
        } else if played >= bus.fails_after {
            return Err(DeviceError::new("Not responding."));
        } else if played < all
            && let Some((id, len)) = bus.reads.pop_front()
        {
            let end = all.min(played + len);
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
