//! The driver against scripted USB traffic.
//!
//! The traffic is **made up** by this file from the maker's description of the protocol
//! (`devices/weact-la/docs/PROTOCOL.md`). None of it was recorded from a device; recorded
//! fixtures replace it once there is a device check (#324, step 5).

use std::collections::HashSet;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use logica_core::capture::{ChannelInfo, Note, NoteLevel};
use logica_core::store::Level;
use logica_device::usb::replay::{ReplayTransport, Step};
use logica_device::{
    Block, BlockSink, CaptureConfig, CaptureMode, ControlRequest, Device, DeviceError, RunOutcome,
    StopSignal, TransferDone, Transport, UsbDriver,
};
use logica_weact_la::{WeactLa, is_this_analyser};

const DEPTH: usize = 32;

// ------------------------------------------------------------------ the scripted device

fn descriptor_read(value: u16, index: u16, len: usize, data: Vec<u8>) -> Step {
    let request = ControlRequest { request_type: 0x80, request: 6, value, index };
    Step::ControlIn { request, len, data }
}

struct Names {
    maker: Option<&'static str>,
    product: Option<&'static str>,
}

const OURS: Names = Names { maker: Some("WeAct Studio"), product: Some("Logic Analyzer V2") };

fn device_descriptor(bcd_usb: u16, names: &Names) -> Vec<u8> {
    let [low, high] = bcd_usb.to_le_bytes();
    vec![
        18,
        1,
        low,
        high,
        0xff,
        0x80,
        0x55,
        9,
        0x86,
        0x1a,
        0x37,
        0x55,
        2,
        0,
        u8::from(names.maker.is_some()),
        if names.product.is_some() { 2 } else { 0 },
        3,
        1,
    ]
}

fn string_descriptor(text: &str) -> Vec<u8> {
    let units: Vec<u8> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let mut data = vec![u8::try_from(units.len() + 2).unwrap(), 3];
    data.extend(units);
    data
}

fn command(head: &[u8]) -> Step {
    let mut data = head.to_vec();
    data.resize(64, 0);
    Step::BulkOut { endpoint: 0x01, data }
}

fn reply(head: &[u8]) -> Step {
    let mut data = head.to_vec();
    data.resize(32, 0);
    Step::BulkIn { endpoint: 0x81, len: 1024, data }
}

fn quiet(endpoint: u8) -> Step {
    Step::BulkInPending { endpoint, len: 1024 }
}

/// Identification up to the names: only standard requests.
fn names_script(bcd_usb: u16, names: &Names) -> Vec<Step> {
    let mut steps = vec![descriptor_read(0x0100, 0, 18, device_descriptor(bcd_usb, names))];
    for (index, text) in [(1, names.maker), (2, names.product)] {
        if let Some(text) = text {
            steps.push(descriptor_read(0x0300 | index, 0x0409, 255, string_descriptor(text)));
        }
    }
    steps
}

fn open_script(bcd_usb: u16, software: u8) -> Vec<Step> {
    let mut steps = names_script(bcd_usb, &OURS);
    steps.push(descriptor_read(0x0303, 0x0409, 255, string_descriptor("TEST0001")));
    steps.extend([quiet(0x81), command(&[0xac]), reply(&[0xbc, 3, 0, software, 1])]);
    steps
}

/// One capture: `setup` are the data bytes of `0xA0`, `len` the size of a sample read, `chunks`
/// what arrives before the device goes quiet, and `reads_after` how many of the first of them
/// are followed by another read.
fn capture_script(setup: [u8; 3], len: usize, chunks: &[Vec<u8>], reads_after: usize) -> Vec<Step> {
    let [width, rate, button] = setup;
    let mut steps = vec![
        quiet(0x81),
        command(&[0xac]),
        reply(&[0xbc, 3, 0, 2, 1]),
        command(&[0xa3]),
        quiet(0x82),
        command(&[0xa0, 3, width, rate, button]),
        reply(&[0xb0, 1, 0]),
    ];
    let read = |k: usize| match chunks.get(k) {
        Some(data) => Step::BulkIn { endpoint: 0x82, len, data: data.clone() },
        None => Step::BulkInPending { endpoint: 0x82, len },
    };
    steps.extend((0..DEPTH).map(read));
    steps.push(command(&[0xa2]));
    steps.extend((DEPTH..DEPTH + reads_after).map(read));
    steps.extend([command(&[0xa3]), quiet(0x82), quiet(0x81)]);
    steps
}

// ------------------------------------------------------------------ the transport and sink

#[derive(Default)]
struct Trouble {
    /// Press stop after this many sample transfers.
    stop_after: Option<(usize, StopSignal)>,
    /// The device is unplugged after this many sample transfers.
    unplugged_after: Option<usize>,
}

#[derive(Default)]
struct Seen {
    /// Every write: the endpoint and the bytes.
    writes: Vec<(u8, Vec<u8>)>,
    unused_steps: bool,
}

struct Rig {
    replay: ReplayTransport,
    seen: Arc<Mutex<Seen>>,
    trouble: Trouble,
    sample_reads: HashSet<u64>,
    samples_reaped: usize,
}

impl Rig {
    fn new(steps: Vec<Step>, trouble: Trouble) -> (Box<Self>, Arc<Mutex<Seen>>) {
        let seen = Arc::new(Mutex::new(Seen::default()));
        let rig = Rig {
            replay: ReplayTransport::new(steps),
            seen: seen.clone(),
            trouble,
            sample_reads: HashSet::new(),
            samples_reaped: 0,
        };
        (Box::new(rig), seen)
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        self.seen.lock().unwrap().unused_steps = !self.replay.finished();
    }
}

impl Transport for Rig {
    fn control_in(&mut self, r: ControlRequest, len: usize, t: Duration) -> Result<Vec<u8>, DeviceError> {
        self.replay.control_in(r, len, t)
    }
    fn control_out(&mut self, r: ControlRequest, data: &[u8], t: Duration) -> Result<(), DeviceError> {
        self.replay.control_out(r, data, t)
    }
    fn submit_bulk_in(&mut self, endpoint: u8, len: usize) -> Result<u64, DeviceError> {
        let id = self.replay.submit_bulk_in(endpoint, len)?;
        if endpoint == 0x82 {
            self.sample_reads.insert(id);
        }
        Ok(id)
    }
    fn submit_bulk_out(&mut self, endpoint: u8, data: Vec<u8>) -> Result<u64, DeviceError> {
        self.seen.lock().unwrap().writes.push((endpoint, data.clone()));
        self.replay.submit_bulk_out(endpoint, data)
    }
    fn reap(&mut self, t: Duration) -> Result<Option<TransferDone>, DeviceError> {
        if self.trouble.unplugged_after == Some(self.samples_reaped) {
            self.trouble.unplugged_after = None;
            return Err(DeviceError::new("The USB transfer failed: device disconnected."));
        }
        let done = self.replay.reap(t)?;
        if done.as_ref().is_some_and(|d| self.sample_reads.contains(&d.id)) {
            self.samples_reaped += 1;
            if let Some((after, stop)) = &self.trouble.stop_after
                && *after == self.samples_reaped
            {
                stop.stop();
            }
        }
        Ok(done)
    }
    fn cancel_all(&mut self) {
        self.replay.cancel_all();
    }
}

#[derive(Default)]
struct Sink {
    channels: Vec<ChannelInfo>,
    data: Vec<u8>,
    unit: usize,
    bits: Vec<u32>,
    samples: u64,
    notes: Vec<Note>,
    refuse: bool,
}

impl BlockSink for Sink {
    fn begin(&mut self, channels: &[ChannelInfo], _: &[Level], _: f64) -> Result<(), DeviceError> {
        self.channels = channels.to_vec();
        Ok(())
    }
    fn block(&mut self, b: Block<'_>) -> Result<(), DeviceError> {
        if self.refuse {
            return Err(DeviceError::new("The disk is full."));
        }
        let Block::Packed { start, unit_size, data, bits } = b else { panic!("only packed blocks") };
        assert_eq!(start, self.samples, "blocks follow each other");
        assert!(data.len().is_multiple_of(unit_size), "whole samples");
        self.samples += (data.len() / unit_size) as u64;
        self.unit = unit_size;
        self.bits = bits.to_vec();
        self.data.extend_from_slice(data);
        Ok(())
    }
    fn note(&mut self, note: Note) {
        self.notes.push(note);
    }
}

impl Sink {
    fn warnings(&self) -> Vec<&str> {
        self.notes.iter().filter(|n| n.level == NoteLevel::Warning).map(|n| n.message.as_str()).collect()
    }
}

fn config(channels: &[u32], rate_mhz: f64, samples: u64) -> CaptureConfig {
    CaptureConfig {
        channels: channels.to_vec(),
        sample_rate_hz: rate_mhz * 1e6,
        samples,
        mode: CaptureMode::Stream,
        threshold_volts: None,
        trigger: None,
    }
}

/// The codes of the commands written, checking that each write is a whole command and that none
/// restarts the device.
fn codes(seen: &Mutex<Seen>) -> Vec<u8> {
    let seen = seen.lock().unwrap();
    seen.writes
        .iter()
        .map(|(endpoint, data)| {
            assert_eq!((*endpoint, data.len()), (0x01, 64), "only whole commands are written");
            assert_ne!(data[0], 0xae, "the restart into the bootloader is never sent");
            data[0]
        })
        .collect()
}

struct Ran {
    result: Result<RunOutcome, DeviceError>,
    sink: Sink,
    seen: Arc<Mutex<Seen>>,
}

/// Opens on USB 3, configures and runs one capture, then closes.
fn capture(
    config: &CaptureConfig,
    steps: Vec<Step>,
    trouble: Trouble,
    stop: &StopSignal,
    mut sink: Sink,
) -> Ran {
    let mut script = open_script(0x0300, 2);
    script.extend(steps);
    let (rig, seen) = Rig::new(script, trouble);
    let mut device = WeactLa.open(rig).unwrap();
    device.configure(config).unwrap();
    let result = device.run(&mut sink, stop);
    device.close();
    drop(device);
    assert_eq!(codes(&seen)[0], 0xac);
    Ran { result, sink, seen }
}

/// The transfer size at 4 MS/s with 8 channels, about 20 ms, and at 200 MS/s, the largest.
const SLOW: usize = 79 * 1024;
const FAST: usize = 256 * 1024;

// ------------------------------------------------------------------ identification

type Opened = (Result<Box<dyn Device>, DeviceError>, Arc<Mutex<Seen>>);

fn open(steps: Vec<Step>) -> Opened {
    let (rig, seen) = Rig::new(steps, Trouble::default());
    (WeactLa.open(rig), seen)
}

#[test]
fn the_analyser_is_identified_and_says_what_it_can_do() {
    let (device, seen) = open(open_script(0x0300, 2));
    let device = device.unwrap();
    let info = device.info();
    assert_eq!(info.id, "weact-la/TEST0001");
    assert_eq!((info.driver.as_str(), info.channels), ("weact-la", 16));
    assert_eq!(info.firmware.as_deref(), Some("2"));
    assert_eq!(info.link_speed.as_deref(), Some("5 Gbit/s"));
    let c = device.capabilities();
    assert_eq!(c.channels, (0..16).collect::<Vec<_>>());
    assert_eq!(c.channel_names[15], "D15");
    assert_eq!(c.rates_hz.len(), 25);
    assert_eq!((c.rates_hz[0], c.rates_hz[24]), (4e6, 200e6));
    assert_eq!(c.modes, [CaptureMode::Stream]);
    assert_eq!((c.threshold, c.outputs, c.trigger_levels), (None, 0, 0));
    assert_eq!(codes(&seen), [0xac]);
}

#[test]
fn usb_2_offers_the_lower_rates_by_width() {
    let (device, _) = open(open_script(0x0200, 1));
    let mut device = device.unwrap();
    assert_eq!(device.info().firmware.as_deref(), Some("1"), "software version 1 is taken");
    assert_eq!(device.capabilities().rates_hz.len(), 8);
    assert!(device.configure(&config(&[0, 1, 7], 40.0, 10)).is_ok());
    assert!(device.configure(&config(&[0, 9], 20.0, 10)).is_ok());
    let error = device.configure(&config(&[0, 9], 40.0, 10)).unwrap_err().0;
    assert!(error.contains("D8 to D15") && error.contains("20 MS/s"), "{error}");
    let many: Vec<u32> = (0..9).collect();
    assert!(device.configure(&config(&many, 30.0, 10)).is_err());
    assert!(device.configure(&config(&[0], 50.0, 10)).is_err(), "a USB 3 rate");
    assert!(device.run(&mut Sink::default(), &StopSignal::new()).is_err(), "a refusal leaves no setup");
}

#[test]
fn what_the_device_cannot_do_is_refused_before_anything_is_sent() {
    let (device, seen) = open(open_script(0x0300, 2));
    let mut device = device.unwrap();
    let mut threshold = config(&[0], 4.0, 10);
    threshold.threshold_volts = Some(1.0);
    assert!(device.configure(&threshold).unwrap_err().0.contains("no adjustable threshold"));
    assert!(device.configure(&config(&[16], 4.0, 10)).is_err());
    assert!(device.configure(&config(&[1, 0], 4.0, 10)).is_err());
    assert!(device.configure(&config(&[0], 5.0, 10)).is_err());
    let mut buffer = config(&[0], 4.0, 10);
    buffer.mode = CaptureMode::Buffer;
    assert!(device.configure(&buffer).is_err());
    assert_eq!(codes(&seen), [0xac]);
}

#[test]
fn another_device_with_the_same_id_is_sent_nothing() {
    let others = [
        Names { maker: Some("WCH"), product: Some("WCH USB3.0 DEVICE") },
        Names { maker: None, product: None },
        Names { maker: Some("WeAct Studio"), product: Some("Something else") },
        Names { maker: Some("Someone"), product: Some("Logic Analyzer V2") },
    ];
    for names in others {
        let (mut rig, seen) = Rig::new(names_script(0x0300, &names), Trouble::default());
        assert_eq!(WeactLa.probe(&mut *rig).unwrap(), None);
        drop(rig);
        assert!(seen.lock().unwrap().writes.is_empty());
        assert!(!seen.lock().unwrap().unused_steps);
    }
    let (result, _) = open(names_script(0x0300, &Names { maker: None, product: None }));
    assert!(result.err().unwrap().0.contains("did not identify"));
}

#[test]
fn the_names_decide() {
    assert!(is_this_analyser(Some("WeAct Studio"), Some("Logic Analyzer V2")));
    assert!(is_this_analyser(None, Some("Logic Analyzer V2")), "as Windows lists it");
    assert!(!is_this_analyser(Some("WeAct Studio"), None));
    assert!(!is_this_analyser(Some("WCH"), Some("Logic Analyzer V2")));
    assert!(!is_this_analyser(None, None));
}

#[test]
fn a_stale_reply_is_drained_and_a_wrong_answer_is_refused() {
    let mut steps = names_script(0x0300, &OURS);
    steps.push(descriptor_read(0x0303, 0x0409, 255, string_descriptor("TEST0001")));
    // a reply left from an earlier session, then quiet
    steps.extend([reply(&[0xb4, 4, 0, 8, 0, 0]), quiet(0x81), command(&[0xac]), reply(&[0xfa, 1, 0])]);
    let (result, _) = open(steps);
    let error = result.err().unwrap().0;
    assert!(error.contains("0xac") && error.contains("does not know"), "{error}");
}

#[test]
fn a_cut_descriptor_is_an_error() {
    for len in 0..18 {
        let data = device_descriptor(0x0300, &OURS)[..len].to_vec();
        let (result, seen) = open(vec![descriptor_read(0x0100, 0, 18, data)]);
        assert!(result.is_err());
        assert!(seen.lock().unwrap().writes.is_empty());
    }
}

// ------------------------------------------------------------------ captures

#[test]
fn eight_channels_stream_as_one_byte_samples() {
    let chunks = vec![vec![1, 2, 3], vec![4, 5, 6, 7], vec![8, 9]];
    // the third transfer passes the 8 samples wanted, so no read follows it
    let steps = capture_script([8, 24, 0], SLOW, &chunks, 2);
    let ran =
        capture(&config(&[0, 3], 4.0, 8), steps, Trouble::default(), &StopSignal::new(), Sink::default());
    assert_eq!(ran.result.unwrap(), RunOutcome { samples: 8, stopped: false });
    assert_eq!((ran.sink.unit, ran.sink.data.as_slice()), (1, &[1, 2, 3, 4, 5, 6, 7, 8][..]));
    assert_eq!(ran.sink.bits, [0, 3]);
    assert_eq!(ran.sink.channels[1].name, "D3");
    assert_eq!(ran.sink.channels[1].threshold_volts, None);
    assert!(ran.sink.warnings().is_empty(), "{:?}", ran.sink.notes);
    assert!(ran.sink.notes[0].message.contains("threshold"));
    assert_eq!(codes(&ran.seen)[1..], [0xac, 0xa3, 0xa0, 0xa2, 0xa3]);
    assert!(!ran.seen.lock().unwrap().unused_steps);
}

#[test]
fn sixteen_channel_samples_cut_at_odd_places_stay_whole() {
    let stream: Vec<u8> = (0..40).collect();
    let chunks: Vec<Vec<u8>> =
        [&stream[..3], &stream[3..8], &stream[8..9], &stream[9..]].iter().map(|c| c.to_vec()).collect();
    let steps = capture_script([16, 0, 0], FAST, &chunks, 3);
    let ran =
        capture(&config(&[0, 9], 200.0, 20), steps, Trouble::default(), &StopSignal::new(), Sink::default());
    assert_eq!(ran.result.unwrap(), RunOutcome { samples: 20, stopped: false });
    assert_eq!((ran.sink.unit, ran.sink.data), (2, stream));
    assert_eq!(ran.sink.bits, [0, 9]);
    assert!(!ran.seen.lock().unwrap().unused_steps);
}

#[test]
fn a_stop_keeps_what_arrived() {
    let stop = StopSignal::new();
    let trouble = Trouble { stop_after: Some((2, stop.clone())), ..Trouble::default() };
    let chunks = vec![vec![1; 10], vec![2; 10], vec![3; 10]];
    let steps = capture_script([8, 24, 0], SLOW, &chunks, 2);
    let ran = capture(&config(&[0], 4.0, 1000), steps, trouble, &stop, Sink::default());
    assert_eq!(ran.result.unwrap(), RunOutcome { samples: 20, stopped: true });
    assert!(ran.sink.warnings().is_empty(), "{:?}", ran.sink.notes);
    assert_eq!(codes(&ran.seen)[1..], [0xac, 0xa3, 0xa0, 0xa2, 0xa3]);
}

#[test]
fn a_device_that_stops_sending_ends_the_capture_with_the_reason() {
    let chunks = vec![vec![1; 10], Vec::new(), vec![2; 10]];
    // an empty transfer is followed by a read too
    let steps = capture_script([8, 0, 0], FAST, &chunks, 3);
    let ran =
        capture(&config(&[0], 200.0, 1000), steps, Trouble::default(), &StopSignal::new(), Sink::default());
    assert_eq!(ran.result.unwrap(), RunOutcome { samples: 20, stopped: true }, "not complete");
    let warnings = ran.sink.warnings();
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    for part in ["stopped sending after 20 of 1000 samples", "200 MS/s", "200 MB/s", "no counter"] {
        assert!(warnings[0].contains(part), "{part}: {}", warnings[0]);
    }
    assert_eq!(codes(&ran.seen).iter().filter(|&&c| c == 0xa3).count(), 2, "before and after");
}

#[test]
fn a_device_that_sends_nothing_is_an_error() {
    let steps = capture_script([8, 24, 0], SLOW, &[], 0);
    let ran =
        capture(&config(&[0], 4.0, 1000), steps, Trouble::default(), &StopSignal::new(), Sink::default());
    assert!(ran.result.unwrap_err().0.contains("sent no samples"));
    assert_eq!(codes(&ran.seen).last(), Some(&0xa3));
}

#[test]
fn unplugging_during_a_capture_is_an_error_after_the_samples() {
    let trouble = Trouble { unplugged_after: Some(1), ..Trouble::default() };
    let steps = capture_script([8, 24, 0], SLOW, &[vec![7; 10]], 1);
    let ran = capture(&config(&[0], 4.0, 1000), steps, trouble, &StopSignal::new(), Sink::default());
    assert!(ran.result.unwrap_err().0.contains("disconnected"));
    assert_eq!(ran.sink.samples, 10);
}

#[test]
fn a_refused_block_stops_the_device() {
    let sink = Sink { refuse: true, ..Sink::default() };
    let steps = capture_script([8, 24, 0], SLOW, &[vec![7; 10]], 1);
    let ran = capture(&config(&[0], 4.0, 1000), steps, Trouble::default(), &StopSignal::new(), sink);
    assert_eq!(ran.result.unwrap_err().0, "The disk is full.");
    assert_eq!(codes(&ran.seen).last(), Some(&0xa3));
}

#[test]
fn a_refused_setup_starts_nothing() {
    let mut steps = capture_script([8, 24, 0], SLOW, &[], 0);
    steps.truncate(6);
    steps.push(reply(&[0xb0, 1, 1]));
    let ran =
        capture(&config(&[0], 4.0, 1000), steps, Trouble::default(), &StopSignal::new(), Sink::default());
    assert!(ran.result.unwrap_err().0.contains("reports failure 1"));
    assert!(!codes(&ran.seen).contains(&0xa2));
}
