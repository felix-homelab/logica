use super::*;
use logica_device::usb::replay::{ReplayTransport, Step};
use logica_device::{Trigger, TriggerCondition, TriggerLevel};

fn descriptor() -> Vec<u8> {
    let mut descriptor = vec![0u8; 18];
    descriptor[0] = 18;
    descriptor[1] = 1;
    descriptor[16] = 3;
    descriptor
}

fn serial() -> Vec<u8> {
    let mut descriptor = vec![0x16, 3];
    for unit in "0123456789".encode_utf16() {
        descriptor.extend_from_slice(&unit.to_le_bytes());
    }
    descriptor
}

fn model_reply() -> Vec<u8> {
    let mut reply = vec![
        0x0a, 0x02, 0x0d, 0x00, 0xff, 0x00, 0x01, 0x03, 0x20, 0x01, 0x00, 0x01, 0x00, 0x44, 0x4c, 0x33, 0x32,
        0x00, 0x0b,
    ];
    reply.resize(512, 0);
    reply
}

/// The same reply with the model name a DLA-16 Plus is expected to send.
fn dl16_reply() -> Vec<u8> {
    let mut reply = model_reply();
    reply[13..17].copy_from_slice(b"DL16");
    reply
}

fn request(value: u16, index: u16) -> ControlRequest {
    ControlRequest { request_type: 0x80, request: 0x06, value, index }
}

/// The `0x81` reply of firmware 1.1, as captured.
fn version_reply() -> Vec<u8> {
    let mut reply = vec![0x0a, 0x81, 0x01, 0x61, 0x01, 0x01, 0x01, 0x00, 0x01];
    reply.resize(512, 0);
    reply
}

fn identify_steps_for(model: Vec<u8>) -> Vec<Step> {
    identify_steps_with(version_reply(), model)
}

fn identify_steps_with(version: Vec<u8>, model: Vec<u8>) -> Vec<Step> {
    let mut steps = Vec::new();
    for (command, reply) in [(0x0bu8, vec![0xff; 512]), (0x81, version), (0x10, model)] {
        steps.push(Step::BulkOut { endpoint: 0x02, data: mcu::request(command, 0).to_vec() });
        steps.push(Step::BulkIn { endpoint: 0x82, len: mcu::REPLY_LEN, data: reply });
    }
    steps.push(Step::ControlIn { request: request(0x0100, 0), len: 18, data: descriptor() });
    steps.push(Step::ControlIn { request: request(0x0300, 0), len: 4, data: vec![4, 3, 0x09, 0x04] });
    steps.push(Step::ControlIn { request: request(0x0303, 0x0409), len: 255, data: serial() });
    steps
}

fn identify_steps() -> Vec<Step> {
    identify_steps_for(model_reply())
}

fn command(cmd: u8, body: Vec<u8>) -> Step {
    Step::BulkOut { endpoint: 0x02, data: Frame::new(cmd, body).unwrap().encode_padded(COMMAND_LEN).unwrap() }
}

/// The device is quiet: the four drain reads never finish.
fn quiet() -> Vec<Step> {
    vec![Step::BulkInPending { endpoint: DATA_IN, len: MAX_READ }; 4]
}

fn outputs_off() -> Vec<Step> {
    (0..4).map(|i| command(cmd::PWM, vec![PWM_CHANNEL_0 + i])).collect()
}

/// Identification, then the stop, the drain and the outputs off that every open does.
fn open_steps_for(model: Vec<u8>) -> Vec<Step> {
    let mut steps = identify_steps_for(model);
    steps.push(command(cmd::STOP, Vec::new()));
    steps.extend(quiet());
    steps.extend(outputs_off());
    steps
}

fn open_steps() -> Vec<Step> {
    open_steps_for(model_reply())
}

/// The end of every run: the stop and the drain.
fn end_steps() -> Vec<Step> {
    let mut steps = vec![command(cmd::STOP, Vec::new())];
    steps.extend(quiet());
    steps
}

fn config(mode: CaptureMode, channels: Vec<u32>, samples: u64) -> CaptureConfig {
    CaptureConfig {
        channels,
        sample_rate_hz: 10e6,
        samples,
        mode,
        threshold_volts: Some(1.65),
        trigger: None,
    }
}

fn setup_body(mode: u8, method: u8, permille: u16, samples: u64) -> Vec<u8> {
    let mut body = vec![0u8; 28];
    body[1] = mode;
    body[2] = method;
    body[3] = 1;
    body[5..9].copy_from_slice(&10_000_000u32.to_le_bytes());
    body[9] = 4; // 10 MS/s
    body[10..12].copy_from_slice(&165i16.to_le_bytes());
    body[16..18].copy_from_slice(&permille.to_le_bytes());
    body[20..25].copy_from_slice(&samples.to_le_bytes()[..5]);
    body
}

fn channels_body(instant: bool, mask: u32) -> Vec<u8> {
    let mut body = vec![0u8; 37];
    body[0] = u8::from(instant);
    body[1..5].copy_from_slice(&mask.to_le_bytes());
    body
}

fn opened(steps: Vec<Step>) -> Box<dyn Device> {
    FnirsiDla.open(Box::new(ReplayTransport::new(steps))).expect("open")
}

#[derive(Default)]
struct TestSink {
    rate: f64,
    /// Each slot's levels, one per sample.
    levels: Vec<Vec<bool>>,
    trigger: Option<Sample>,
    notes: Vec<String>,
    stop: StopSignal,
    stop_after_first: bool,
}

impl BlockSink for TestSink {
    fn begin(&mut self, channels: &[ChannelInfo], _initial: &[Level], rate: f64) -> Result<(), DeviceError> {
        self.rate = rate;
        self.levels = vec![Vec::new(); channels.len()];
        Ok(())
    }

    fn block(&mut self, block: Block<'_>) -> Result<(), DeviceError> {
        let Block::Bits { slot, start, words, count } = block else {
            return Err(DeviceError::new("The DLA test sink expected bit words."));
        };
        assert_eq!(start, self.levels[slot].len() as u64, "slot {slot} continues where it ended");
        for i in 0..count {
            self.levels[slot].push(words[(i / 64) as usize] >> (i % 64) & 1 == 1);
        }
        if self.stop_after_first {
            self.stop.stop();
        }
        Ok(())
    }

    fn note(&mut self, note: Note) {
        self.notes.push(note.message);
    }

    fn trigger(&mut self, at: Sample) {
        self.trigger = Some(at);
    }
}

/// Groups for `samples` samples where slot byte `k` repeats `pattern[k]`.
fn groups(width: usize, pattern: &[u8], samples: usize) -> Vec<u8> {
    let mut data = Vec::new();
    for _ in 0..samples.div_ceil(8) {
        for k in 0..width {
            data.push(pattern.get(k).copied().unwrap_or(0));
        }
    }
    data
}

fn bits_of(byte: u8, samples: usize) -> Vec<bool> {
    (0..samples).map(|i| byte >> (i % 8) & 1 == 1).collect()
}

#[test]
fn the_mcu_model_and_serial_identify_the_device() {
    let mut replay = ReplayTransport::new(identify_steps());
    let info = FnirsiDla.probe(&mut replay).expect("probe").expect("our device");
    assert_eq!(info.id, "usb/0123456789");
    assert_eq!(info.driver, "fnirsi-dla");
    assert_eq!(info.model, "FNIRSI DLA-32 Plus");
    assert_eq!(info.serial.as_deref(), Some("0123456789"));
    assert_eq!(info.channels, 32);
    assert_eq!(info.firmware.as_deref(), Some("1.1"));
}

#[test]
fn the_firmware_version_does_not_follow_the_usb_link() {
    // over USB 2 the `0x10` reply has `01 02 20` where USB 3 has `01 03 20`; the version stays
    let mut usb2 = model_reply();
    usb2[7] = 0x02;
    let mut replay = ReplayTransport::new(identify_steps_for(usb2));
    let info = FnirsiDla.probe(&mut replay).expect("probe").expect("our device");
    assert_eq!(info.firmware.as_deref(), Some("1.1"));
}

#[test]
fn a_version_reply_without_a_version_leaves_the_firmware_unknown() {
    let mut replay = ReplayTransport::new(identify_steps_with(vec![0; 512], model_reply()));
    let info = FnirsiDla.probe(&mut replay).expect("probe").expect("our device");
    assert_eq!(info.model, "FNIRSI DLA-32 Plus");
    assert_eq!(info.firmware, None);
}

#[test]
fn the_dl16_reply_names_the_model_and_its_channels() {
    let mut replay = ReplayTransport::new(identify_steps_for(dl16_reply()));
    let info = FnirsiDla.probe(&mut replay).expect("probe").expect("our device");
    assert_eq!(info.model, "FNIRSI DLA-16 Plus");
    assert_eq!(info.channels, 16);
    assert_eq!(info.firmware.as_deref(), Some("1.1"));
    assert_eq!(info.serial.as_deref(), Some("0123456789"));
}

#[test]
fn a_dl16_buffer_unpacks_sixteen_channels() {
    let config = config(CaptureMode::Buffer, (0..16).collect(), 20);
    let mut pattern = vec![0u8; 16];
    pattern[0] = 0x0f;
    pattern[15] = 0xa5;
    let data = groups(16, &pattern, 20);
    let mut steps = open_steps_for(dl16_reply());
    steps.push(command(cmd::SETUP, setup_body(1, 2, 0, 20)));
    steps.push(command(cmd::CHANNELS, channels_body(true, 0xffff)));
    steps.push(Step::BulkIn { endpoint: DATA_IN, len: 1024, data });
    steps.extend(end_steps());
    let mut device = opened(steps);
    device.configure(&config).unwrap();
    let mut sink = TestSink::default();
    let outcome = device.run(&mut sink, &StopSignal::new()).unwrap();
    assert_eq!(outcome.samples, 20);
    assert_eq!(sink.levels.len(), 16);
    assert_eq!(sink.levels[0], bits_of(0x0f, 20));
    assert_eq!(sink.levels[15], bits_of(0xa5, 20));
}

#[test]
fn a_dl16_has_sixteen_channels_and_one_trigger_level() {
    let mut device = opened(open_steps_for(dl16_reply()));
    let caps = device.capabilities().clone();
    assert_eq!(caps.channels, (0..16).collect::<Vec<_>>());
    assert_eq!(caps.trigger_levels, 1);
    assert!(caps.limits.iter().all(|l| l.max_channels <= 16), "no 32-channel limits");

    let ok = |channels: u32, rate: f64, mode| {
        caps.check(&CaptureConfig {
            channels: (0..channels).collect(),
            sample_rate_hz: rate,
            samples: 1000,
            mode,
            threshold_volts: None,
            trigger: None,
        })
        .is_ok()
    };
    use CaptureMode::{Buffer, Stream};
    assert!(ok(8, 1e9, Buffer));
    assert!(ok(16, 500e6, Buffer));
    assert!(!ok(16, 1e9, Buffer));
    assert!(ok(16, 125e6, Stream));
    assert!(!ok(16, 200e6, Stream));

    let mut seventeen = config(Buffer, (0..17).collect(), 1000);
    assert!(device.configure(&seventeen).unwrap_err().0.contains("no channel 16"));
    seventeen.channels = (0..16).collect();
    assert!(caps.check(&seventeen).is_ok());
    let mut two_levels = config(Buffer, vec![0], 1000);
    two_levels.trigger =
        Some(Trigger { levels: vec![rising(0); 2], position_percent: None, ..Trigger::default() });
    assert!(device.configure(&two_levels).unwrap_err().0.contains("at most 1 level"));
}

#[test]
fn the_placeholder_serial_does_not_name_the_device() {
    assert_eq!(identity(Some("0123456789"), Some("1-2.3")), "usb/1-2.3");
    assert_eq!(identity(Some("0123456789"), None), "usb/0123456789");
    assert_eq!(identity(Some("1337"), Some("1-2.3")), "usb/1-2.3", "the bootloader's placeholder");
    // the id carries a hash of a real number, the same on every port, never the number
    let id = identity(Some("5025903542"), Some("1-2.3"));
    assert_eq!(id, identity(Some("5025903542"), None));
    assert!(id.starts_with("usb/sn-") && id.len() == "usb/sn-".len() + 8, "{id}");
    assert!(!id.contains("5025"));
    assert_ne!(id, identity(Some("5025903543"), Some("1-2.3")), "two analysers");
    // firmware from before the ten digits: its number counts too, as another analyser's
    let before = identity(Some("0123456789ABCDEF"), Some("1-2.3"));
    assert!(before.starts_with("usb/sn-") && before != id, "{before}");
    assert_eq!(identity(Some(""), Some("1-2.3")), "usb/1-2.3");
    assert_eq!(identity(None, Some("1-2.3")), "usb/1-2.3");
    assert_eq!(identity(None, None), "usb/fnirsi-dla");
}

#[test]
fn opening_a_dl16_stops_the_device_and_switches_every_output_off() {
    assert!(FnirsiDla.open(Box::new(ReplayTransport::new(open_steps_for(dl16_reply())))).is_ok());
}

#[test]
fn another_wch_device_is_not_ours() {
    let mut steps = Vec::new();
    for (command, reply) in [(0x0bu8, vec![0xff; 512]), (0x81, vec![0; 512]), (0x10, vec![0xff; 512])] {
        steps.push(Step::BulkOut { endpoint: 0x02, data: mcu::request(command, 0).to_vec() });
        steps.push(Step::BulkIn { endpoint: 0x82, len: mcu::REPLY_LEN, data: reply });
    }
    let mut replay = ReplayTransport::new(steps);
    assert_eq!(FnirsiDla.probe(&mut replay).expect("probe"), None);
}

#[test]
fn a_silent_device_is_explained() {
    let steps = vec![
        Step::BulkOut { endpoint: 0x02, data: mcu::request(0x0b, 0).to_vec() },
        Step::BulkInPending { endpoint: 0x82, len: mcu::REPLY_LEN },
    ];
    let error = FnirsiDla.probe(&mut ReplayTransport::new(steps)).unwrap_err();
    assert!(error.0.contains("did not answer"), "{error}");
}

#[test]
fn opening_stops_the_device_and_switches_every_output_off() {
    // the strict replay fails the open if the stop, the drain or an output frame differs
    assert!(FnirsiDla.open(Box::new(ReplayTransport::new(open_steps()))).is_ok());
    let mut short = open_steps();
    short.pop();
    assert!(FnirsiDla.open(Box::new(ReplayTransport::new(short))).is_err(), "output 3 must be switched off");
}

#[test]
fn the_group_widths_follow_the_measured_padding() {
    use CaptureMode::{Buffer, Stream};
    let widths = |mode| [1, 2, 3, 4, 5, 8, 9, 16, 17, 32].map(|n| group_width(mode, n));
    assert_eq!(widths(Stream), [1, 2, 4, 4, 8, 8, 16, 16, 32, 32]);
    assert_eq!(widths(Buffer), [1, 8, 8, 8, 8, 8, 16, 16, 32, 32]);
}

#[test]
fn the_rates_and_limits_are_the_measured_ones() {
    let mut device = opened(open_steps());
    let caps = device.capabilities().clone();
    assert_eq!(caps.rates_hz.len(), 15);
    assert_eq!(caps.trigger_levels, 16);
    assert_eq!((caps.own_trigger.most_count, caps.own_trigger.before), (255, 0), "a stream starts at it");
    assert_eq!(caps.threshold, Some((-5.0, 5.0, 0.01)));
    // the buffer's memory is shared by the channel slots: one channel has it alone, up to 8 share
    // it in eight slots, then 16 and 32
    let buffer_samples = |channels: u32| {
        caps.limits
            .iter()
            .find(|l| l.modes.contains(&CaptureMode::Buffer) && channels <= l.max_channels)
            .and_then(|l| l.max_samples)
    };
    assert_eq!(buffer_samples(1), Some(1 << 32));
    assert_eq!(buffer_samples(2), Some(1 << 29));
    assert_eq!(buffer_samples(8), Some(1 << 29));
    assert_eq!(buffer_samples(9), Some(1 << 28));
    assert_eq!(buffer_samples(32), Some(1 << 27));
    assert!(
        caps.limits
            .iter()
            .filter(|l| l.modes.contains(&CaptureMode::Stream))
            .all(|l| l.max_samples.is_none())
    );
    // the setup's five-byte sample count: who captures "until stopped" asks for this many
    assert_eq!(caps.max_samples, Some((1 << 40) - 1));
    let ok = |channels: u32, rate: f64, mode| {
        caps.check(&CaptureConfig {
            channels: (0..channels).collect(),
            sample_rate_hz: rate,
            samples: 1000,
            mode,
            threshold_volts: None,
            trigger: None,
        })
        .is_ok()
    };
    use CaptureMode::{Buffer, Stream};
    assert!(ok(8, 1e9, Buffer) && !ok(9, 1e9, Buffer) && ok(16, 500e6, Buffer) && ok(32, 250e6, Buffer));
    assert!(!ok(32, 500e6, Buffer));
    assert!(ok(2, 1e9, Stream) && ok(4, 500e6, Stream) && !ok(4, 1e9, Stream));
    assert!(ok(8, 250e6, Stream) && ok(16, 125e6, Stream) && !ok(16, 200e6, Stream));
    assert!(ok(32, 50e6, Stream) && !ok(32, 100e6, Stream));
    let mut odd = config(Stream, vec![0], 1000);
    odd.sample_rate_hz = 30e6;
    assert!(device.configure(&odd).unwrap_err().0.contains("not a rate"));
}

#[test]
fn a_usb2_link_offers_a_slower_stream() {
    let mut info = FnirsiDla.probe(&mut ReplayTransport::new(identify_steps())).unwrap().unwrap();
    info.link_speed = Some("480 Mbit/s".to_string());
    let caps = capabilities(&info);
    let stream_max = |n: u32| {
        caps.limits
            .iter()
            .find(|l| n <= l.max_channels && l.modes == [CaptureMode::Stream])
            .unwrap()
            .max_rate_hz
    };
    assert_eq!(stream_max(32), 5e6);
    assert_eq!(stream_max(1), 200e6);
}

#[test]
fn the_buffer_holds_four_gigabits_of_padded_groups() {
    let mut device = opened(open_steps());
    let mut full = config(CaptureMode::Buffer, (0..32).collect(), 1 << 27);
    assert!(device.configure(&full).is_ok());
    full.samples += 1;
    let error = device.configure(&full).unwrap_err().0;
    assert!(error.contains("at most 134217728 samples with 32 channels"), "{error}");
    // nine channels take sixteen slots
    assert!(device.configure(&config(CaptureMode::Buffer, (0..9).collect(), 1 << 28)).is_ok());
    assert!(device.configure(&config(CaptureMode::Buffer, (0..9).collect(), (1 << 28) + 1)).is_err());
    assert!(device.configure(&config(CaptureMode::Buffer, vec![5], 1 << 32)).is_ok(), "one channel, one bit");
}

#[test]
fn bad_configurations_are_explained() {
    let mut device = opened(open_steps());
    let error = device.configure(&config(CaptureMode::Stream, vec![1, 1], 1000)).unwrap_err().0;
    assert!(error.contains("once"), "{error}");
    let mut high = config(CaptureMode::Stream, vec![0], 1000);
    high.threshold_volts = Some(5.5);
    assert!(device.configure(&high).unwrap_err().0.contains("between"));
    high.threshold_volts = Some(-5.0);
    assert!(device.configure(&high).is_ok(), "negative thresholds are allowed");
    let mut stream = config(CaptureMode::Stream, vec![0], 2);
    assert!(device.configure(&stream).is_ok(), "a short stream is fine");
    stream.samples = (1 << 40) - 1;
    assert!(device.configure(&stream).is_ok(), "the most the device counts is accepted");
    stream.samples = 1 << 40;
    assert!(device.configure(&stream).unwrap_err().0.contains("at most"));
    // the stock protocol's five-byte count is the device's; our own path has its own ceiling
    assert_eq!(device.capabilities().max_samples, Some((1 << 40) - 1));
    assert_ne!(device.capabilities().max_samples, crate::capture::capabilities(32).max_samples);
    let mut late = config(CaptureMode::Buffer, vec![0], 1000);
    late.trigger =
        Some(Trigger { levels: vec![rising(0)], position_percent: Some(100.0), ..Trigger::default() });
    assert!(device.configure(&late).unwrap_err().0.contains("below 100 %"));
    late.trigger =
        Some(Trigger { levels: vec![rising(0); 17], position_percent: None, ..Trigger::default() });
    assert!(device.configure(&late).unwrap_err().0.contains("at most 16 levels"));
}

fn rising(channel: u32) -> TriggerLevel {
    TriggerLevel {
        conditions: vec![TriggerCondition { channel, kind: TriggerKind::Rising }],
        count: 1,
        continuous: false,
    }
}

#[test]
fn a_buffer_capture_unpacks_the_groups_into_channels() {
    // Channels 3 and 0 in that order: the device puts channel 0 first, then 3, padded to 8.
    let config = config(CaptureMode::Buffer, vec![3, 0], 20);
    let data = groups(8, &[0x0f, 0xa5], 20);
    assert_eq!(data.len(), 24);
    let mut steps = open_steps();
    steps.push(command(cmd::SETUP, setup_body(1, 2, 0, 20)));
    steps.push(command(cmd::CHANNELS, channels_body(true, 0b1001)));
    steps.push(Step::BulkIn { endpoint: DATA_IN, len: 1024, data });
    steps.extend(end_steps());
    let mut device = opened(steps);
    device.configure(&config).unwrap();
    let mut sink = TestSink::default();
    let outcome = device.run(&mut sink, &StopSignal::new()).unwrap();
    assert_eq!(outcome, RunOutcome { samples: 20, stopped: false });
    assert_eq!(sink.rate, 10e6);
    assert_eq!(sink.levels[0], bits_of(0xa5, 20), "slot 0 is channel 3, the second byte");
    assert_eq!(sink.levels[1], bits_of(0x0f, 20), "slot 1 is channel 0, the first byte");
    assert_eq!(sink.trigger, None);
}

#[test]
fn a_capture_without_a_threshold_asks_for_1_6_volts() {
    // The documented default: a configuration with no threshold sends 160 hundredths.
    let mut configured = config(CaptureMode::Buffer, vec![0], 20);
    configured.threshold_volts = None;
    let mut body = setup_body(1, 2, 0, 20);
    body[10..12].copy_from_slice(&160i16.to_le_bytes());
    let mut steps = open_steps();
    steps.push(command(cmd::SETUP, body));
    steps.push(command(cmd::CHANNELS, channels_body(true, 1)));
    steps.push(Step::BulkIn { endpoint: DATA_IN, len: 1024, data: groups(1, &[0xff], 20) });
    steps.extend(end_steps());
    let mut device = opened(steps);
    device.configure(&configured).unwrap();
    let mut sink = TestSink::default();
    let outcome = device.run(&mut sink, &StopSignal::new()).unwrap();
    assert_eq!(outcome.samples, 20);
}

#[test]
fn a_long_buffer_reads_whole_packets_and_the_next_capture_waits_for_the_filler() {
    // 32 channels, 300 samples: 38 groups of 32 bytes, 1216 bytes, read as two packets.
    let config = config(CaptureMode::Buffer, (0..32).collect(), 300);
    let mut pattern = vec![0u8; 32];
    pattern[0] = 0xff;
    pattern[31] = 0x81;
    let data = groups(32, &pattern, 300);
    let mut steps = open_steps();
    let run = |steps: &mut Vec<Step>| {
        steps.push(command(cmd::SETUP, setup_body(1, 2, 0, 300)));
        steps.push(command(cmd::CHANNELS, channels_body(true, u32::MAX)));
        // the device sends the data rounded up to whole packets
        let mut padded = data.clone();
        padded.resize(2048, 0x55);
        steps.push(Step::BulkIn { endpoint: DATA_IN, len: 2048, data: padded });
        steps.extend(end_steps());
    };
    run(&mut steps);
    // the second capture first waits for the filler; here it arrives, then the device is quiet
    steps.push(Step::BulkIn { endpoint: DATA_IN, len: MAX_READ, data: vec![0x55; 4096] });
    steps.extend(quiet());
    run(&mut steps);
    let mut device = opened(steps);
    device.configure(&config).unwrap();
    for _ in 0..2 {
        let mut sink = TestSink::default();
        let outcome = device.run(&mut sink, &StopSignal::new()).unwrap();
        assert_eq!(outcome.samples, 300);
        assert_eq!(sink.levels.len(), 32);
        assert!(sink.levels[0].iter().all(|&b| b));
        assert_eq!(sink.levels[31], bits_of(0x81, 300));
        assert!(sink.levels[1].iter().all(|&b| !b));
    }
}

#[test]
fn a_trigger_arms_the_setup_and_marks_time_zero() {
    let mut config = config(CaptureMode::Buffer, vec![0, 1], 2000);
    config.trigger = Some(Trigger {
        levels: vec![
            TriggerLevel {
                conditions: vec![TriggerCondition { channel: 0, kind: TriggerKind::Falling }],
                count: 2,
                continuous: false,
            },
            rising(1),
        ],
        position_percent: Some(25.0),
        ..Trigger::default()
    });
    let mut frame = trigger::AdvancedTrigger::all_disabled(2);
    frame.counts[0] = 2;
    frame.set(0, 0, trigger::Code::Falling).unwrap();
    frame.set(1, 1, trigger::Code::Rising).unwrap();
    let mut steps = open_steps();
    steps.push(command(cmd::SETUP, setup_body(1, 0, 250, 2000)));
    steps.push(Step::BulkOut { endpoint: 0x02, data: frame.frame().encode_padded(COMMAND_LEN).unwrap() });
    steps.push(command(cmd::CHANNELS, channels_body(false, 0b11)));
    steps.push(Step::BulkIn { endpoint: DATA_IN, len: 2048, data: groups(8, &[1, 2], 2000) });
    steps.extend(end_steps());
    let mut device = opened(steps);
    device.configure(&config).unwrap();
    let mut sink = TestSink::default();
    let outcome = device.run(&mut sink, &StopSignal::new()).unwrap();
    assert_eq!(outcome.samples, 2000);
    assert_eq!(sink.trigger, Some(500), "25 % of 2000 samples");
    assert!(sink.notes.iter().any(|n| n.contains("2000 samples asked for")), "{:?}", sink.notes);
}

#[test]
fn a_stream_is_read_to_its_length_and_then_stopped() {
    // 4 channels at 10 MS/s: 5 MB/s, so reads of 1/20 s (250 KiB); 3000 samples need 1500 bytes
    let config = config(CaptureMode::Stream, vec![0, 1, 2, 3], 3000);
    let mut steps = open_steps();
    steps.push(command(cmd::SETUP, setup_body(0, 0, 0, 3000)));
    steps.push(command(cmd::CHANNELS, channels_body(false, 0xf)));
    steps.push(Step::BulkIn { endpoint: DATA_IN, len: 2048, data: groups(4, &[1, 2, 4, 8], 4096) });
    steps.extend(end_steps());
    let mut device = opened(steps);
    device.configure(&config).unwrap();
    let mut sink = TestSink::default();
    let outcome = device.run(&mut sink, &StopSignal::new()).unwrap();
    assert_eq!(outcome, RunOutcome { samples: 3000, stopped: false });
    assert_eq!(sink.levels[3], bits_of(8, 3000));
    assert!(sink.notes.iter().any(|n| n.contains("gap cannot be detected")));
    let ended = sink.notes.iter().find(|n| n.contains("The capture ended at")).expect("why it ended");
    assert!(ended.contains("3000 samples asked for (0.300 ms)"), "{ended}");
}

#[test]
fn a_stream_keeps_partial_groups_for_the_next_read() {
    let config = config(CaptureMode::Stream, vec![0, 1], 64);
    let data = groups(2, &[0x0f, 0xf0], 64);
    let mut steps = open_steps();
    steps.push(command(cmd::SETUP, setup_body(0, 0, 0, 64)));
    steps.push(command(cmd::CHANNELS, channels_body(false, 0b11)));
    // an odd short read splits a group; the next read completes it
    steps.push(Step::BulkIn { endpoint: DATA_IN, len: 1024, data: data[..5].to_vec() });
    steps.push(Step::BulkIn { endpoint: DATA_IN, len: 1024, data: data[5..].to_vec() });
    steps.extend(end_steps());
    let mut device = opened(steps);
    device.configure(&config).unwrap();
    let mut sink = TestSink::default();
    assert_eq!(device.run(&mut sink, &StopSignal::new()).unwrap().samples, 64);
    assert_eq!(sink.levels[0], bits_of(0x0f, 64));
    assert_eq!(sink.levels[1], bits_of(0xf0, 64));
}

#[test]
fn a_stopped_stream_keeps_what_arrived() {
    let config = config(CaptureMode::Stream, vec![0], 1_000_000_000);
    let mut steps = open_steps();
    steps.push(command(cmd::SETUP, setup_body(0, 0, 0, 1_000_000_000)));
    steps.push(command(cmd::CHANNELS, channels_body(false, 1)));
    // 1 channel at 10 MS/s: 1.25 MB/s, reads of 61 KiB; sixteen are queued
    let len = 61 * 1024;
    steps.push(Step::BulkIn { endpoint: DATA_IN, len, data: vec![0xff; len] });
    steps.extend(vec![Step::BulkInPending { endpoint: DATA_IN, len }; 15]);
    steps.extend(end_steps());
    let mut device = opened(steps);
    device.configure(&config).unwrap();
    let stop = StopSignal::new();
    let mut sink = TestSink { stop: stop.clone(), stop_after_first: true, ..Default::default() };
    let outcome = device.run(&mut sink, &stop).unwrap();
    assert_eq!(outcome, RunOutcome { samples: len as u64 * 8, stopped: true });
    assert!(!sink.notes.iter().any(|n| n.contains("The capture ended at")), "the person ended it");
}

#[test]
fn a_stop_while_the_trigger_waits_still_stops_the_device() {
    let mut config = config(CaptureMode::Stream, vec![0], 1000);
    config.trigger = Some(Trigger { levels: vec![rising(5)], position_percent: None, ..Trigger::default() });
    let mut frame = trigger::AdvancedTrigger::all_disabled(1);
    frame.set(0, 5, trigger::Code::Rising).unwrap();
    let mut steps = open_steps();
    steps.push(command(cmd::SETUP, setup_body(0, 0, 10, 1000)));
    steps.push(Step::BulkOut { endpoint: 0x02, data: frame.frame().encode_padded(COMMAND_LEN).unwrap() });
    steps.push(command(cmd::CHANNELS, channels_body(false, 1)));
    steps.extend(end_steps());
    let mut device = opened(steps);
    device.configure(&config).unwrap();
    let stop = StopSignal::new();
    stop.stop();
    let mut sink = TestSink::default();
    assert_eq!(device.run(&mut sink, &stop).unwrap(), RunOutcome { samples: 0, stopped: true });
    assert_eq!(sink.trigger, Some(0), "a stream starts at its trigger");
}

#[test]
fn a_failed_read_still_stops_the_device() {
    let config = config(CaptureMode::Buffer, vec![0, 1], 100);
    let mut steps = open_steps();
    steps.push(command(cmd::SETUP, setup_body(1, 2, 0, 100)));
    steps.push(command(cmd::CHANNELS, channels_body(true, 0b11)));
    // the scripted read has another length, so the transport refuses the driver's
    steps.push(Step::BulkIn { endpoint: DATA_IN, len: 4096, data: Vec::new() });
    steps.extend(end_steps());
    let mut device = opened(steps);
    device.configure(&config).unwrap();
    let error = device.run(&mut TestSink::default(), &StopSignal::new()).unwrap_err();
    assert!(error.0.contains("replay expected"), "{error}");
}

#[test]
fn an_output_is_driven_by_its_parameters_and_switched_off_by_its_channel() {
    let mut steps = open_steps();
    steps.push(command(cmd::PWM, pwm_body(0x12, 3_000, 50)));
    steps.push(command(cmd::PWM, vec![0x12]));
    steps.extend(outputs_off());
    let mut device = opened(steps);
    let on = Output { index: 2, enabled: true, frequency_hz: 3_000.0, duty_percent: 50.0 };
    device.set_output(on).unwrap();
    device.set_output(Output { enabled: false, ..on }).unwrap();
    device.close();
}

#[test]
fn the_pwm_body_matches_the_captured_frame() {
    // Captured 2026-12-03 from DLA-Logic 1.0.1: PWM0 at 1 kHz and 50 %, with the vendor CRC.
    let frame = Frame::new(cmd::PWM, pwm_body(0x10, 1_000, 50)).unwrap().encode_padded(2048).unwrap();
    let mut expected = vec![0u8; 8];
    expected
        .extend_from_slice(&[0x0a, 0x17, 0x0b, 0x00, 0x10, 0xe8, 0x03, 0x00, 0x00, 0x32, 0x00, 0x00, 0x00]);
    expected.extend_from_slice(&[0x0b, 0xda, 0x2a, 0x61, 0x33]);
    assert_eq!(&frame[..expected.len()], &expected[..]);
    let off = Frame::new(cmd::PWM, vec![0x10]).unwrap().encode();
    assert_eq!(&off[8..], &[0x0a, 0x17, 0x03, 0x00, 0x10, 0x0b, 0xe4, 0x3e, 0xc0, 0x2d]);
}

#[test]
fn outputs_outside_the_range_are_refused() {
    let mut device = opened(open_steps());
    let bad = |index, frequency_hz, duty_percent| Output { index, enabled: true, frequency_hz, duty_percent };
    assert!(device.set_output(bad(4, 1e3, 50.0)).unwrap_err().0.contains("no output 4"));
    assert!(device.set_output(bad(0, 0.5, 50.0)).unwrap_err().0.contains("1 Hz to 20 MHz"));
    assert!(device.set_output(bad(0, 25e6, 50.0)).unwrap_err().0.contains("1 Hz to 20 MHz"));
    assert!(device.set_output(bad(0, 1e3, 101.0)).unwrap_err().0.contains("0 to 100"));
}

#[test]
fn closing_forgets_the_configuration() {
    let mut steps = open_steps();
    steps.extend(outputs_off());
    let mut device = opened(steps);
    device.configure(&config(CaptureMode::Buffer, vec![0], 8)).unwrap();
    device.close();
    let error = device.run(&mut TestSink::default(), &StopSignal::new()).unwrap_err();
    assert!(error.0.contains("Configure the DLA before capturing"), "{error}");
}

#[test]
fn an_output_changed_during_a_stream_goes_out_between_reads() {
    let config = config(CaptureMode::Stream, vec![0, 1, 2, 3], 3000);
    let mut steps = open_steps();
    steps.push(command(cmd::SETUP, setup_body(0, 0, 0, 3000)));
    steps.push(command(cmd::CHANNELS, channels_body(false, 0xf)));
    steps.push(command(cmd::PWM, pwm_body(0x11, 2_000, 25)));
    steps.push(Step::BulkIn { endpoint: DATA_IN, len: 2048, data: groups(4, &[1, 2, 4, 8], 4096) });
    steps.extend(end_steps());
    let mut device = opened(steps);
    device.configure(&config).unwrap();
    let queue = device.output_queue().expect("the DLA takes outputs while capturing");
    queue.push(Output { index: 1, enabled: true, frequency_hz: 2_000.0, duty_percent: 25.0 }).unwrap();
    let mut sink = TestSink::default();
    assert_eq!(device.run(&mut sink, &StopSignal::new()).unwrap().samples, 3000);
    assert!(sink.notes.iter().all(|n| !n.contains("PWM")), "{:?}", sink.notes);
}

#[test]
fn an_output_the_stop_may_have_cancelled_is_written_again() {
    let config = config(CaptureMode::Stream, vec![0], 1000);
    let mut steps = open_steps();
    steps.push(command(cmd::SETUP, setup_body(0, 0, 0, 1000)));
    steps.push(command(cmd::CHANNELS, channels_body(false, 1)));
    steps.push(command(cmd::PWM, vec![0x13]));
    steps.extend(end_steps());
    steps.push(command(cmd::PWM, vec![0x13]));
    let mut device = opened(steps);
    device.configure(&config).unwrap();
    device
        .output_queue()
        .unwrap()
        .push(Output { index: 3, enabled: false, frequency_hz: 1.0, duty_percent: 0.0 })
        .unwrap();
    let stop = StopSignal::new();
    stop.stop();
    assert!(device.run(&mut TestSink::default(), &stop).unwrap().stopped);
}

#[test]
fn the_output_queue_refuses_what_the_device_would() {
    let device = opened(open_steps());
    let queue = device.output_queue().unwrap();
    let error =
        queue.push(Output { index: 0, enabled: true, frequency_hz: 30e6, duty_percent: 50.0 }).unwrap_err();
    assert!(error.0.contains("1 Hz to 20 MHz"), "{error}");
    assert!(queue.take().is_empty());
}

#[test]
fn closing_reads_the_filler_a_short_capture_left_behind() {
    // 32 channels, 300 samples, and the filler does not come with the stop: close must wait
    // for it, or the next open reads it as the first samples of its capture (#44).
    let config = config(CaptureMode::Buffer, (0..32).collect(), 300);
    let mut padded = groups(32, &[0xff; 32], 300);
    padded.resize(2048, 0x55);
    let mut steps = open_steps();
    steps.push(command(cmd::SETUP, setup_body(1, 2, 0, 300)));
    steps.push(command(cmd::CHANNELS, channels_body(true, u32::MAX)));
    steps.push(Step::BulkIn { endpoint: DATA_IN, len: 2048, data: padded });
    steps.push(command(cmd::STOP, Vec::new()));
    steps.extend(quiet());
    // closing waits for the late filler and reads it
    steps.push(Step::BulkIn { endpoint: DATA_IN, len: MAX_READ, data: vec![0x55; 4096] });
    steps.extend(quiet());
    steps.extend(outputs_off());
    // this frame is answered only if the steps above were used in this order
    steps.push(command(cmd::PWM, vec![PWM_CHANNEL_0]));
    let mut device = opened(steps);
    device.configure(&config).unwrap();
    let outcome = device.run(&mut TestSink::default(), &StopSignal::new()).unwrap();
    assert_eq!(outcome.samples, 300);
    device.close();
    device
        .set_output(Output { index: 0, enabled: false, frequency_hz: 1.0, duty_percent: 0.0 })
        .expect("closing read the filler and switched the outputs off");
}

#[test]
fn a_filler_that_came_with_the_stop_is_not_read_again_when_closing() {
    // The stop's drain took a megabyte or more: the filler is done, so closing has nothing
    // to wait for.
    let config = config(CaptureMode::Buffer, (0..32).collect(), 300);
    let mut padded = groups(32, &[0xff; 32], 300);
    padded.resize(2048, 0x55);
    let mut steps = open_steps();
    steps.push(command(cmd::SETUP, setup_body(1, 2, 0, 300)));
    steps.push(command(cmd::CHANNELS, channels_body(true, u32::MAX)));
    steps.push(Step::BulkIn { endpoint: DATA_IN, len: 2048, data: padded });
    steps.push(command(cmd::STOP, Vec::new()));
    // the drain's four reads: the filler on the first, then quiet
    steps.push(Step::BulkIn { endpoint: DATA_IN, len: MAX_READ, data: vec![0x55; 1 << 20] });
    steps.extend(quiet());
    steps.extend(outputs_off());
    steps.push(command(cmd::PWM, vec![PWM_CHANNEL_0]));
    let mut device = opened(steps);
    device.configure(&config).unwrap();
    device.run(&mut TestSink::default(), &StopSignal::new()).unwrap();
    device.close();
    device
        .set_output(Output { index: 0, enabled: false, frequency_hz: 1.0, duty_percent: 0.0 })
        .expect("closing went straight to switching the outputs off");
}

#[test]
fn fnirsis_firmware_is_not_asked_about_held_inputs_and_gets_no_reload() {
    let mut device = opened(open_steps());
    assert_eq!(device.held_inputs().unwrap(), None);
    assert!(device.reload_fpga().is_err());
}
