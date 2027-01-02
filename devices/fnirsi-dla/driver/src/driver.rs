//! The FNIRSI DLA-16/32 Plus driver: identification, capabilities, capture and the PWM outputs.
//!
//! The USB transport is provided by the engine; this module never opens USB itself. The
//! identification is the MCU `0x10` reply (ASCII `DL32` or `DL16`), which distinguishes the
//! analyser from other WCH devices sharing `1a86:5537`. The frames and their fields are in
//! `PROTOCOL.md`. The data on `0x81` comes in groups of eight samples: one byte per channel
//! slot, the earliest sample in the least significant bit, the enabled channels first in
//! ascending order and the group padded with the lowest disabled channels (widths below).

use std::time::{Duration, Instant};

use logica_core::Sample;
use logica_core::capture::{ChannelInfo, Note, NoteLevel};
use logica_core::store::Level;
use logica_device::{
    Block, BlockSink, Capabilities, CaptureConfig, CaptureMode, ControlRequest, Device, DeviceError,
    DeviceInfo, Output, OutputQueue, OwnTrigger, RateLimit, RunOutcome, StopSignal, Transport, TriggerKind,
    UsbDriver, UsbFilter,
};

use super::find;
use super::mcu;
use super::setup::{self, Method, Mode, RATES_HZ, Setup};
use super::trigger;
use super::wire::{Frame, cmd};

/// Commands go out here; the MCU answers on `MCU_IN` and the samples arrive on `DATA_IN`.
const COMMAND_OUT: u8 = 0x02;
const DATA_IN: u8 = 0x81;
const MCU_IN: u8 = 0x82;
/// The vendor app writes every FPGA command in a zero-padded 2048-byte buffer.
const COMMAND_LEN: usize = 2048;
const USB_TIMEOUT: Duration = Duration::from_secs(1);
/// Bulk reads are whole packets: 1024 bytes is the USB 3 packet and two USB 2 packets.
const PACKET: usize = 1024;
/// The largest bulk read; WinUSB refused 4 MiB, 1 MiB reads keep up with the device.
const MAX_READ: usize = 1 << 20;
/// Reads kept queued so the device never waits for the host.
const QUEUED_READS: usize = 16;
/// How often a waiting read gives the stop signal a chance.
const POLL: Duration = Duration::from_millis(50);
/// The buffer memory: 2^32 bits of padded sample groups (a 32-channel capture of 2^27
/// samples filled it exactly; one more group wrapped).
const BUFFER_BITS: u64 = 1 << 32;
/// The setup's five-byte sample count.
const MAX_SAMPLES: u64 = (1 << 40) - 1;
/// The fastest Stream we measured without gaps: 250 MB/s of padded groups over USB 3. Faster
/// settings lose data silently, so they are not offered.
const STREAM_BYTES_PER_SECOND: f64 = 250e6;
/// USB 2 has a quarter of that at best; not measured, so this keeps well inside it.
const STREAM_BYTES_PER_SECOND_USB2: f64 = 30e6;
/// After a Buffer download the device sends about 4 MiB of filler roughly a second later;
/// the next capture waits up to this long for it so it cannot prefix that capture's data.
const FILLER_WAIT: Duration = Duration::from_millis(2_500);
/// A stop that read at least this much after a Buffer capture has taken the filler with it;
/// less than this and the rest is still due.
const FILLER_SEEN: u64 = 1 << 20;
/// After sending data the device ignores a new setup for a while: 20 and 60 ms were too short
/// for the next capture to start, 150 ms was enough; this leaves a margin.
const SETTLE: Duration = Duration::from_millis(500);
/// The trigger position when the configuration does not choose one (the vendor app's default).
const DEFAULT_TRIGGER_PERCENT: f64 = 1.0;
/// The DLA's threshold default when the configuration does not choose one.
pub(crate) const DEFAULT_THRESHOLD_VOLTS: f64 = 1.6;
/// The threshold preset code for a custom level; the device follows the hundredths field.
const THRESHOLD_CUSTOM: u8 = 0;
/// PWM0's channel byte in the `0x17` frames; PWM1-PWM3 follow (measured).
const PWM_CHANNEL_0: u8 = 0x10;
/// The PWM frequency range (the device steps the period in 5 ns).
const PWM_MAX_HZ: f64 = 20_000_000.0;
/// The DLA-32 Plus's hardware trigger levels; the DLA-16 Plus has one (see `mcu::Model`).
const TRIGGER_LEVELS: u32 = 16;
/// The serial the firmware reports on every unit; it is a placeholder, not an identity.
const PLACEHOLDER_SERIAL: &str = "0123456789";
/// The serial our bootloader reports on every unit.
const BOOTLOADER_SERIAL: &str = "1337";
/// The PWM outputs.
const OUTPUTS: u32 = 4;

/// The FNIRSI DLA-16/32 Plus driver.
pub struct FnirsiDla;

impl UsbDriver for FnirsiDla {
    fn id(&self) -> &str {
        "fnirsi-dla"
    }

    fn name(&self) -> &str {
        "FNIRSI DLA-16/32 Plus"
    }

    fn filters(&self) -> &[UsbFilter] {
        &find::USB_IDS
    }

    fn probe(&self, transport: &mut dyn Transport) -> Result<Option<DeviceInfo>, DeviceError> {
        identify(transport)
    }

    fn open(&self, transport: Box<dyn Transport>) -> Result<Box<dyn Device>, DeviceError> {
        let mut transport = transport;
        let info = identify(&mut *transport)?
            .ok_or_else(|| DeviceError::new("The USB device did not identify as an FNIRSI DLA."))?;
        let capabilities = capabilities(&info);
        let mut device = FnirsiDlaDevice {
            transport,
            info,
            capabilities,
            config: None,
            filler_until: None,
            ready_at: Instant::now(),
            queue: OutputQueue::new(|output| output_frame(output).map(|_| ())),
            unconfirmed: Vec::new(),
        };
        // A previous program may have left a capture running or data waiting, and the vendor
        // app leaves the outputs on: start from a quiet device with every output off.
        write_frame(&mut *device.transport, &Frame::new(cmd::STOP, Vec::new()).map_err(wire)?)?;
        device.drain(Duration::from_millis(100));
        device.outputs_off()?;
        // The frames above keep the device busy for a moment; a setup sent now is ignored and
        // the capture would run with whatever was configured before (measured).
        device.ready_at = Instant::now() + SETTLE;
        Ok(Box::new(device))
    }
}

/// Sends the three MCU identification packets and reads the replies on `0x82`.
fn identify(transport: &mut dyn Transport) -> Result<Option<DeviceInfo>, DeviceError> {
    let mut model_reply = None;
    let mut firmware = None;
    for &command in &mcu::IDENTIFY_COMMANDS {
        let id = transport.submit_bulk_out(COMMAND_OUT, mcu::request(command, 0).to_vec())?;
        finish(transport, id, "an identification request")?;
        let id = transport.submit_bulk_in(MCU_IN, mcu::REPLY_LEN)?;
        let reply = finish(transport, id, "an identification reply")?;
        match command {
            mcu::VERSION => firmware = mcu::firmware(&reply),
            0x10 => model_reply = Some(reply),
            _ => {}
        }
    }
    let Some(reply) = model_reply else {
        return Ok(None);
    };
    let Some(model) = mcu::model(&reply) else {
        return Ok(None);
    };
    let serial = read_serial(transport);
    let port = transport.port_path();
    let id = identity(serial.as_deref(), port.as_deref());
    Ok(Some(DeviceInfo {
        id,
        driver: "fnirsi-dla".to_string(),
        model: format!("FNIRSI {}", model.name()),
        serial,
        firmware,
        port,
        link_speed: transport.link_speed(),
        channels: model.channels(),
        // through our own bootloader, if the analyser has it (`adapter.rs`)
        updatable: true,
        problem: None,
        waiting: None,
        needs_firmware: false,
    }))
}

/// Whether a serial number tells one analyser from another. FNIRSI's firmware reports
/// `0123456789` on every unit, our bootloader (and our firmware before it read the chip's ID)
/// `1337`. Our firmware's own numbers have ten digits too: the one chip in 10^10 that gets
/// `0123456789` is known by its port.
pub(crate) fn is_real_serial(serial: &str) -> bool {
    !serial.is_empty() && serial != PLACEHOLDER_SERIAL && serial != BOOTLOADER_SERIAL
}

/// FNV-1a, 32 bits: the short form of a serial number in the device id.
fn short_hash(serial: &str) -> u32 {
    serial.bytes().fold(0x811C_9DC5, |hash, byte| (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193))
}

/// The device id.
///
/// A real serial number survives replugging and names the device. The id carries a short hash
/// of it, not the number: the id reaches MCP answers, the history and logs, and the number
/// identifies one piece of hardware. A placeholder cannot tell two analysers apart; the
/// physical port does, and is used instead. Without either the id stays generic.
pub(crate) fn identity(serial: Option<&str>, port: Option<&str>) -> String {
    match (serial, port) {
        (Some(serial), _) if is_real_serial(serial) => format!("usb/sn-{:08x}", short_hash(serial)),
        (_, Some(port)) => format!("usb/{port}"),
        (Some(serial), None) if !serial.is_empty() => format!("usb/{serial}"),
        _ => "usb/fnirsi-dla".to_string(),
    }
}

/// Waits for transfer `id`, which must be the next to finish, and returns its data.
fn finish(transport: &mut dyn Transport, id: u64, what: &str) -> Result<Vec<u8>, DeviceError> {
    match transport.reap(USB_TIMEOUT)? {
        Some(done) if done.id == id => Ok(done.data),
        Some(_) => Err(DeviceError::new(format!("The DLA finished {what} out of order."))),
        None => {
            transport.cancel_all();
            Err(DeviceError::new(format!(
                "The DLA did not answer {what} within {} ms; unplug it and plug it in again.",
                USB_TIMEOUT.as_millis()
            )))
        }
    }
}

/// Reads the USB serial descriptor; it is optional.
///
/// A placeholder that every unit reports is shown but does not identify the device
/// (`is_real_serial`).
pub(crate) fn read_serial(transport: &mut dyn Transport) -> Option<String> {
    let descriptor = read_descriptor(transport, 0x0100, 0, 18)?;
    if descriptor.len() < 18 {
        return None;
    }
    let index = descriptor[16];
    if index == 0 {
        return None;
    }
    let language = read_descriptor(transport, 0x0300, 0, 4)?;
    if language.len() < 4 {
        return None;
    }
    let language_id = u16::from_le_bytes([language[2], language[3]]);
    let text = read_descriptor(transport, 0x0300 | u16::from(index), language_id, 255)?;
    let length = usize::from(*text.first()?);
    if length < 2 || length > text.len() {
        return None;
    }
    let units: Vec<u16> =
        text[2..length].as_chunks::<2>().0.iter().map(|bytes| u16::from_le_bytes(*bytes)).collect();
    String::from_utf16(&units).ok().filter(|serial| !serial.is_empty())
}

fn read_descriptor(transport: &mut dyn Transport, value: u16, index: u16, len: usize) -> Option<Vec<u8>> {
    transport
        .control_in(ControlRequest { request_type: 0x80, request: 0x06, value, index }, len, USB_TIMEOUT)
        .ok()
}

/// Whether the device enumerated at USB 2 speed or slower.
fn is_usb2(info: &DeviceInfo) -> bool {
    info.link_speed.as_deref().is_some_and(|speed| speed.contains("Mbit"))
}

/// What the device can do (measured on the DLA-32 Plus 2026-12-03): fifteen rates, Buffer and
/// Stream, a -5 V to +5 V threshold and four PWM outputs; the trigger is 16 levels on the
/// DLA-32 Plus and one on the DLA-16 Plus. The limits are cut to the model's channel count.
fn capabilities(info: &DeviceInfo) -> Capabilities {
    let channels = info.channels;
    let rates_hz: Vec<f64> = RATES_HZ.iter().map(|&r| f64::from(r)).collect();
    // The Buffer caps its rate by channel count (the device silently caps faster settings to
    // these, so they are offered as the limits) and shares its memory between the channel
    // slots, so more channels hold fewer samples; the Stream is limited by bytes per second.
    let buffer = |max_channels: u32, max_rate_hz: f64| RateLimit {
        max_channels,
        max_rate_hz,
        modes: vec![CaptureMode::Buffer],
        max_samples: Some(buffer_capacity(group_width(CaptureMode::Buffer, max_channels as usize))),
    };
    let mut limits: Vec<RateLimit> = [(1, 1e9), (8, 1e9), (16, 500e6), (32, 250e6)]
        .into_iter()
        .filter(|&(max_channels, _)| max_channels <= channels)
        .map(|(max_channels, max_rate_hz)| buffer(max_channels, max_rate_hz))
        .collect();
    let ceiling = if is_usb2(info) { STREAM_BYTES_PER_SECOND_USB2 } else { STREAM_BYTES_PER_SECOND };
    for n in [1u32, 2, 4, 8, 16, 32].into_iter().filter(|&n| n <= channels) {
        let width = group_width(CaptureMode::Stream, n as usize) as f64;
        let max = rates_hz.iter().copied().filter(|&r| r * width / 8.0 <= ceiling).fold(0.0, f64::max);
        limits.push(RateLimit {
            max_channels: n,
            max_rate_hz: max,
            modes: vec![CaptureMode::Stream],
            max_samples: None,
        });
    }
    Capabilities {
        channels: (0..channels).collect(),
        channel_names: Vec::new(),
        rates_hz,
        limits,
        // the setup's sample count; a Buffer capture is further limited by the memory, which
        // depends on the channels (`configure`)
        max_samples: Some(MAX_SAMPLES),
        modes: vec![CaptureMode::Buffer, CaptureMode::Stream],
        threshold: Some((-5.0, 5.0, 0.01)),
        outputs: OUTPUTS,
        // The 16-channel DLA-16 Plus has the versatile single-level trigger; the 32-channel
        // DLA-32 Plus has the advanced 16-level trigger. `channels` comes from the model.
        trigger_levels: if channels > 16 { TRIGGER_LEVELS } else { 1 },
        // a stream starts at the trigger; whether it sees inputs that are off is not known
        own_trigger: OwnTrigger { most_count: u8::MAX, ..OwnTrigger::default() },
    }
}

/// Bytes per group of eight samples (one per channel slot). The Stream pads the enabled
/// channels to a power of two; the Buffer to 8, 16 or 32 slots, except a single channel.
fn group_width(mode: CaptureMode, channels: usize) -> usize {
    let width = channels.next_power_of_two();
    match mode {
        CaptureMode::Stream => width,
        CaptureMode::Buffer if channels == 1 => 1,
        CaptureMode::Buffer => width.max(8),
    }
}

/// The most samples a Buffer capture holds with `width`-byte groups.
fn buffer_capacity(width: usize) -> u64 {
    BUFFER_BITS / (width as u64)
}

/// An opened DLA.
pub struct FnirsiDlaDevice {
    transport: Box<dyn Transport>,
    info: DeviceInfo,
    capabilities: Capabilities,
    config: Option<CaptureConfig>,
    /// The Buffer's trailing filler may still arrive until then.
    filler_until: Option<Instant>,
    /// The device ignores a setup sent sooner than this after a stop (measured 2026-12-06: the
    /// first capture after opening otherwise ran with the previous session's settings).
    ready_at: Instant,
    /// Output settings the engine hands over while a capture runs.
    queue: OutputQueue,
    /// Output frames written during a capture whose completion has not been seen.
    unconfirmed: Vec<(u64, Output)>,
}

/// How one capture reads and unpacks its data.
struct Plan {
    width: usize,
    /// For each configured channel (slot), its byte within a group.
    positions: Vec<usize>,
    samples: u64,
    /// The bytes that hold `samples` (whole groups) and the bytes to read (whole packets).
    bytes: u64,
    read_bytes: u64,
    read_len: usize,
    /// How long to wait for the first data (`None`: until stopped) and between later reads.
    first_wait: Option<Duration>,
    stall: Duration,
}

impl Plan {
    fn new(config: &CaptureConfig, link_usb2: bool) -> Plan {
        let width = group_width(config.mode, config.channels.len());
        let mut sorted = config.channels.clone();
        sorted.sort_unstable();
        let positions = config
            .channels
            .iter()
            .map(|ch| sorted.iter().position(|x| x == ch).expect("every channel is in its own sorted list"))
            .collect();
        let groups = config.samples.div_ceil(8);
        let bytes = groups * width as u64;
        let read_bytes = bytes.next_multiple_of(PACKET as u64);
        let seconds = config.samples as f64 / config.sample_rate_hz;
        let (read_len, first_wait, stall) = match config.mode {
            // the download runs at USB speed once the memory is full
            CaptureMode::Buffer => {
                let first = config.trigger.is_none().then(|| Duration::from_secs_f64(seconds + 3.0));
                (MAX_READ, first, Duration::from_secs(3))
            }
            // reads of about 1/20 s keep the live view moving at slow rates
            CaptureMode::Stream => {
                let per_second = config.sample_rate_hz * width as f64 / 8.0;
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                let len = ((per_second / 20.0) as usize / PACKET * PACKET).clamp(PACKET, MAX_READ);
                let read_time = len as f64 / per_second;
                let first = config.trigger.is_none().then(|| Duration::from_secs_f64(read_time + 3.0));
                let stall = if link_usb2 { 4.0 } else { 2.0 };
                (len, first, Duration::from_secs_f64(read_time + stall))
            }
        };
        Plan { width, positions, samples: config.samples, bytes, read_bytes, read_len, first_wait, stall }
    }
}

/// Unpacks sample groups into per-channel bit words, keeping a partial group for the next read.
struct Unpacker {
    width: usize,
    positions: Vec<usize>,
    carry: Vec<u8>,
    start: Sample,
    words: Vec<u64>,
}

impl Unpacker {
    fn new(plan: &Plan) -> Self {
        Unpacker {
            width: plan.width,
            positions: plan.positions.clone(),
            carry: Vec::new(),
            start: 0,
            words: Vec::new(),
        }
    }

    /// Hands the samples in `data` (up to `limit` in all) to the sink; returns the new total.
    fn push(&mut self, data: &[u8], limit: u64, sink: &mut dyn BlockSink) -> Result<Sample, DeviceError> {
        let mut joined;
        let data = if self.carry.is_empty() {
            data
        } else {
            joined = std::mem::take(&mut self.carry);
            joined.extend_from_slice(data);
            &joined[..]
        };
        let groups = data.len() / self.width;
        self.carry.extend_from_slice(&data[groups * self.width..]);
        let count = (groups as u64 * 8).min(limit.saturating_sub(self.start));
        if count == 0 {
            return Ok(self.start);
        }
        let groups = usize::try_from(count.div_ceil(8)).expect("a read holds fewer groups than usize");
        for (slot, &position) in self.positions.iter().enumerate() {
            self.words.clear();
            self.words.resize(groups.div_ceil(8), 0);
            for (g, group) in data.chunks_exact(self.width).take(groups).enumerate() {
                self.words[g / 8] |= u64::from(group[position]) << ((g % 8) * 8);
            }
            sink.block(Block::Bits { slot, start: self.start, words: &self.words, count })?;
        }
        self.start += count;
        Ok(self.start)
    }
}

impl FnirsiDlaDevice {
    /// Reads whatever the device still sends until it is quiet for `quiet`, then cancels.
    fn drain_now(&mut self, quiet: Duration) -> u64 {
        let mut drained = 0;
        for _ in 0..4 {
            let _ = self.transport.submit_bulk_in(DATA_IN, MAX_READ);
        }
        // at most a few buffers of filler; the bound keeps a babbling device from holding us
        while drained < 64 << 20 {
            match self.transport.reap(quiet) {
                Ok(Some(done)) if !done.data.is_empty() => {
                    drained += done.data.len() as u64;
                    let _ = self.transport.submit_bulk_in(DATA_IN, MAX_READ);
                }
                _ => break,
            }
        }
        self.transport.cancel_all();
        drained
    }

    /// Reads whatever the device still sends until it is quiet for `quiet`, then cancels.
    /// When anything arrived, waits until the device takes commands again.
    fn drain(&mut self, quiet: Duration) -> u64 {
        let drained = self.drain_now(quiet);
        if drained > 0 {
            std::thread::sleep(SETTLE);
        }
        drained
    }

    /// Waits for a previous Buffer's filler (when it is still due) and discards it.
    fn flush_filler(&mut self) {
        let Some(until) = self.filler_until.take() else {
            return;
        };
        let wait = until.saturating_duration_since(Instant::now());
        if wait.is_zero() {
            self.drain(Duration::from_millis(20));
            return;
        }
        let _ = self.transport.submit_bulk_in(DATA_IN, MAX_READ);
        if let Ok(Some(_)) = self.transport.reap(wait) {
            // the filler is coming; take the rest of it
            self.drain(Duration::from_millis(200));
        } else {
            self.transport.cancel_all();
        }
    }

    /// Switches every output off (the 1-byte `0x17` frame).
    fn outputs_off(&mut self) -> Result<(), DeviceError> {
        for index in 0..self.capabilities.outputs {
            let channel = PWM_CHANNEL_0 + u8::try_from(index).expect("four outputs");
            write_frame(&mut *self.transport, &Frame::new(cmd::PWM, vec![channel]).map_err(wire)?)?;
        }
        self.ready_at = Instant::now() + SETTLE;
        Ok(())
    }

    fn setup(&self, config: &CaptureConfig) -> Result<Setup, DeviceError> {
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let rate_hz = config.sample_rate_hz.round() as u32;
        let rate_index = setup::rate_index(rate_hz)
            .ok_or_else(|| DeviceError::new("The DLA does not offer that rate."))?;
        let threshold = config.threshold_volts.unwrap_or(DEFAULT_THRESHOLD_VOLTS);
        #[allow(clippy::cast_possible_truncation)]
        let threshold_hundredths = (threshold * 100.0).round() as i16;
        let trigger_permille = match (&config.trigger, config.mode) {
            (None, _) => 0,
            // any position arms the trigger; a Stream starts at the trigger whatever it is
            (Some(_), CaptureMode::Stream) => 10,
            (Some(t), CaptureMode::Buffer) => {
                let percent = t.position_percent.unwrap_or(DEFAULT_TRIGGER_PERCENT);
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                let permille = (percent * 10.0).round().clamp(1.0, 999.0) as u16;
                permille
            }
        };
        Ok(Setup {
            mode: match config.mode {
                CaptureMode::Buffer => Mode::Buffer,
                CaptureMode::Stream => Mode::Stream,
            },
            method: if config.trigger.is_none() && config.mode == CaptureMode::Buffer {
                Method::Instant
            } else {
                Method::Normal
            },
            rate_hz,
            rate_index,
            threshold_hundredths,
            preset: THRESHOLD_CUSTOM,
            app: [0; 3],
            trigger_permille,
            samples: config.samples,
        })
    }

    /// Writes the setup, the trigger (when there is one) and the channels; the last starts it.
    fn start(&mut self, config: &CaptureConfig, setup: &Setup) -> Result<(), DeviceError> {
        write_frame(&mut *self.transport, &setup.frame().map_err(wire)?)?;
        if let Some(t) = &config.trigger {
            let levels = u8::try_from(t.levels.len()).expect("checked against the 16 levels");
            let mut frame = trigger::AdvancedTrigger::all_disabled(levels);
            for (level, part) in t.levels.iter().enumerate() {
                frame.counts[level] = part.count.max(1);
                frame.continuous[level] = part.continuous;
                for condition in &part.conditions {
                    let code = match condition.kind {
                        TriggerKind::Low => trigger::Code::Low,
                        TriggerKind::High => trigger::Code::High,
                        TriggerKind::Rising => trigger::Code::Rising,
                        TriggerKind::Falling => trigger::Code::Falling,
                        TriggerKind::Change => trigger::Code::Change,
                    };
                    frame
                        .set(level, condition.channel as usize, code)
                        .map_err(|error| DeviceError::new(error.to_string()))?;
                }
            }
            write_frame(&mut *self.transport, &frame.frame())?;
        }
        let mask = config.channels.iter().fold(0u32, |mask, &channel| mask | 1 << channel);
        let instant = setup.method == Method::Instant;
        write_frame(&mut *self.transport, &setup::channels(instant, mask))
    }

    /// Reads the capture's data and hands it to the sink; returns the samples and whether the
    /// stop signal ended it.
    fn read(
        &mut self,
        plan: &Plan,
        sink: &mut dyn BlockSink,
        stop: &StopSignal,
    ) -> Result<(Sample, bool), DeviceError> {
        let mut unpacker = Unpacker::new(plan);
        let mut queued: std::collections::VecDeque<usize> = std::collections::VecDeque::new();
        let mut requested = 0u64;
        let mut received = 0u64;
        let mut samples = 0;
        let mut last = Instant::now();
        let mut first = true;
        while samples < plan.samples {
            // the person's output changes go out between reads, without waiting for them
            for output in self.queue.take() {
                let frame = output_frame(&output)?.encode_padded(COMMAND_LEN).map_err(wire)?;
                let id = self.transport.submit_bulk_out(COMMAND_OUT, frame)?;
                self.unconfirmed.push((id, output));
            }
            if stop.is_stopped() {
                return Ok((samples, true));
            }
            while queued.len() < QUEUED_READS && requested < plan.read_bytes {
                // every read is whole packets, also after a short one
                let left = usize::try_from(plan.read_bytes - requested).unwrap_or(usize::MAX);
                let len = plan.read_len.min(left.next_multiple_of(PACKET));
                self.transport.submit_bulk_in(DATA_IN, len)?;
                queued.push_back(len);
                requested += len as u64;
            }
            let Some(done) = self.transport.reap(POLL)? else {
                let limit = if first { plan.first_wait } else { Some(plan.stall) };
                if limit.is_some_and(|limit| last.elapsed() > limit) {
                    return Err(if first {
                        DeviceError::new(
                            "The DLA sent no data; check the cable, then unplug it and plug it in again.",
                        )
                    } else {
                        DeviceError::new(format!(
                            "The DLA stopped sending after {samples} of {} samples; the capture is incomplete.",
                            plan.samples
                        ))
                    });
                }
                continue;
            };
            if let Some(k) = self.unconfirmed.iter().position(|(id, _)| *id == done.id) {
                self.unconfirmed.remove(k);
                continue;
            }
            let len = queued.pop_front().unwrap_or(0);
            // a short read leaves its remainder to a later one
            requested -= (len - done.data.len().min(len)) as u64;
            first = false;
            last = Instant::now();
            let useful = plan.bytes.saturating_sub(received).min(done.data.len() as u64);
            received += done.data.len() as u64;
            let useful = usize::try_from(useful).expect("bounded by the read length");
            samples = unpacker.push(&done.data[..useful], plan.samples, sink)?;
        }
        Ok((samples, false))
    }
}

impl Device for FnirsiDlaDevice {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    /// The PWM outputs (see [`output_frame`]); while a capture runs, see `output_queue`.
    fn set_output(&mut self, output: Output) -> Result<(), DeviceError> {
        write_frame(&mut *self.transport, &output_frame(&output)?)?;
        // A setup sent right after a command frame is ignored (measured): give the device time.
        self.ready_at = Instant::now() + SETTLE;
        Ok(())
    }

    fn output_queue(&self) -> Option<OutputQueue> {
        Some(self.queue.clone())
    }

    fn capabilities(&self) -> &Capabilities {
        &self.capabilities
    }

    fn configure(&mut self, config: &CaptureConfig) -> Result<(), DeviceError> {
        self.capabilities.check(config)?;
        let mut sorted = config.channels.clone();
        sorted.sort_unstable();
        sorted.dedup();
        if sorted.len() != config.channels.len() {
            return Err(DeviceError::new("Each channel can be enabled once; remove the repeated one."));
        }
        if config.samples > MAX_SAMPLES {
            return Err(DeviceError::new(format!(
                "The DLA counts at most {MAX_SAMPLES} samples in one capture; choose fewer."
            )));
        }
        if config.mode == CaptureMode::Buffer {
            let width = group_width(config.mode, config.channels.len());
            let max = buffer_capacity(width);
            if config.samples > max {
                return Err(DeviceError::new(format!(
                    "The DLA's buffer holds at most {max} samples with {} channels enabled; choose fewer samples, fewer channels or Stream.",
                    config.channels.len()
                )));
            }
        }
        self.setup(config)?;
        self.config = Some(config.clone());
        Ok(())
    }

    fn run(&mut self, sink: &mut dyn BlockSink, stop: &StopSignal) -> Result<RunOutcome, DeviceError> {
        let config =
            self.config.clone().ok_or_else(|| DeviceError::new("Configure the DLA before capturing."))?;
        let result = self.capture(&config, sink, stop);
        if result.is_err() {
            // it can take a moment to tell, which passes here and not where the engine waits
            self.transport.gone();
        }
        result
    }

    fn gone(&mut self) -> bool {
        self.transport.gone()
    }

    fn close(&mut self) {
        self.config = None;
        if self.transport.gone() {
            // nothing can be sent to it, and without power its outputs are off
            return;
        }
        // Do not leave a capture's filler for whoever opens the device next: it arrives about
        // a second after a short capture, long after this run stopped reading, and the next
        // open would take it for the first samples of its capture (#44).
        self.flush_filler();
        // the outputs are off whenever we let go of the device
        let _ = self.outputs_off();
    }
}

impl FnirsiDlaDevice {
    fn capture(
        &mut self,
        config: &CaptureConfig,
        sink: &mut dyn BlockSink,
        stop: &StopSignal,
    ) -> Result<RunOutcome, DeviceError> {
        let setup = self.setup(config)?;
        let plan = Plan::new(config, is_usb2(&self.info));
        self.flush_filler();
        let threshold = f64::from(setup.threshold_hundredths) / 100.0;
        let infos: Vec<ChannelInfo> = config
            .channels
            .iter()
            .map(|&index| ChannelInfo {
                index,
                name: format!("CH{index}"),
                colour: None,
                enabled: true,
                threshold_volts: Some(threshold),
            })
            .collect();
        sink.begin(&infos, &vec![Level::Low; infos.len()], config.sample_rate_hz)?;
        if config.trigger.is_some() {
            let at = match config.mode {
                CaptureMode::Stream => 0,
                CaptureMode::Buffer => config.samples * u64::from(setup.trigger_permille) / 1000,
            };
            sink.trigger(at);
        }
        if config.mode == CaptureMode::Stream {
            sink.note(Note {
                level: NoteLevel::Info,
                message: "The DLA's stream carries no counter, so a gap cannot be detected; one occurred in about 900 streams at 32 channels and 50 MS/s (2026-12-06)."
                    .to_string(),
            });
        }

        let wait = self.ready_at.saturating_duration_since(Instant::now());
        if !wait.is_zero() {
            std::thread::sleep(wait);
        }
        let result = self.start(config, &setup).and_then(|()| self.read(&plan, sink, stop));
        // Whatever happened, stop the device and leave nothing queued for the next capture.
        self.transport.cancel_all();
        let stopped_device = Frame::new(cmd::STOP, Vec::new())
            .map_err(wire)
            .and_then(|frame| write_frame(&mut *self.transport, &frame));
        // A Stream keeps sending for a while after the stop; wait until it is really quiet, or
        // the next capture reads the tail (measured: a 1.5 s settle was needed after a 2 s,
        // 32-channel stream, 0.5 s was not).
        let quiet = if config.mode == CaptureMode::Stream {
            Duration::from_millis(500)
        } else {
            Duration::from_millis(20)
        };
        let drained = self.drain(quiet);
        self.ready_at = Instant::now() + SETTLE;
        if config.mode == CaptureMode::Buffer {
            // If the filler did not come with the stop, it is still due: a short capture's
            // filler arrives about a second later. Keep its deadline so the next capture, or
            // closing, reads it rather than leaving it for the next open (#44).
            self.filler_until = (drained < FILLER_SEEN).then(|| Instant::now() + FILLER_WAIT);
        }
        // an output frame the cancel may have caught, and changes that came after the last read,
        // are written now (an output setting can be written again without harm)
        let late: Vec<Output> =
            self.unconfirmed.drain(..).map(|(_, output)| output).chain(self.queue.take()).collect();
        for output in late {
            if let Err(error) = self.set_output(output) {
                sink.note(Note { level: NoteLevel::Warning, message: error.0 });
            }
        }
        let (samples, stopped) = result?;
        stopped_device?;
        if !stopped {
            let buffer = (config.mode == CaptureMode::Buffer)
                .then(|| buffer_capacity(group_width(config.mode, config.channels.len())));
            let ceiling = if config.samples >= MAX_SAMPLES {
                Some(format!(
                    "the most the DLA counts: its setup command holds the number in five bytes ({MAX_SAMPLES}); start a new capture to go on"
                ))
            } else if buffer == Some(config.samples) {
                Some(format!("the most its buffer holds with {} channels enabled", config.channels.len()))
            } else {
                None
            };
            sink.note(super::capture::count_note(samples, config.sample_rate_hz, ceiling.as_deref()));
        }
        Ok(RunOutcome { samples, stopped })
    }
}

fn wire(error: super::wire::WireError) -> DeviceError {
    DeviceError::new(error.to_string())
}

/// Checks an output setting and builds its `0x17` frame. Measured on the device: the channel
/// byte, the frequency in Hz (LE32), the duty in percent and three zeros drive the output; the
/// channel byte alone switches it off (low). The outputs are safety class `output` (ADR 0008).
fn output_frame(output: &Output) -> Result<Frame, DeviceError> {
    if output.index >= OUTPUTS {
        return Err(DeviceError::new(format!(
            "The DLA has outputs 0 to {}; there is no output {}.",
            OUTPUTS - 1,
            output.index
        )));
    }
    let channel = PWM_CHANNEL_0 + u8::try_from(output.index).expect("four outputs");
    if !output.enabled {
        return Frame::new(cmd::PWM, vec![channel]).map_err(wire);
    }
    if !(1.0..=PWM_MAX_HZ).contains(&output.frequency_hz) {
        return Err(DeviceError::new(
            "The DLA's PWM frequency is 1 Hz to 20 MHz; choose a value in that range.",
        ));
    }
    if !(0.0..=100.0).contains(&output.duty_percent) {
        return Err(DeviceError::new(
            "The DLA's PWM duty is 0 to 100 percent; choose a value in that range.",
        ));
    }
    // The range checks above keep the frequency in 1..=20,000,000 and the duty in 0..=100.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let hz = output.frequency_hz.round() as u32;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let duty = output.duty_percent.round() as u8;
    Frame::new(cmd::PWM, pwm_body(channel, hz, duty)).map_err(wire)
}

/// The PWM body that drives an output: channel, frequency in Hz (LE32), duty, three zeros.
fn pwm_body(channel: u8, frequency_hz: u32, duty_percent: u8) -> Vec<u8> {
    let mut body = vec![channel];
    body.extend_from_slice(&frequency_hz.to_le_bytes());
    body.push(duty_percent);
    body.extend_from_slice(&[0, 0, 0]);
    body
}

/// Writes one FPGA command in a 2048-byte buffer, as the vendor app does.
fn write_frame(transport: &mut dyn Transport, frame: &Frame) -> Result<(), DeviceError> {
    let bytes = frame.encode_padded(COMMAND_LEN).map_err(wire)?;
    let id = transport.submit_bulk_out(COMMAND_OUT, bytes)?;
    finish(transport, id, "a command").map(|_| ())
}

#[cfg(test)]
mod tests;
