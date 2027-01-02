//! Device and driver traits (`docs/development/drivers.md`, ADR 0003). Drivers depend on `core` alone and hand captured
//! data to a [`BlockSink`] in one of three shapes (`docs/architecture.md`, "Ingest"); [`StoreSink`] writes them
//! into a capture store. Capabilities are data, so the UI and MCP can show valid choices and
//! reject impossible ones before touching hardware.

#![cfg_attr(test, allow(clippy::cast_possible_truncation))]

pub mod realtime;
pub mod usb;

use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use logica_core::capture::{
    CaptureMeta, CaptureState, ChannelInfo, Note, NoteLevel, Source, SourceKind, whole,
};
use logica_core::lacap::StoreTarget;
use logica_core::store::{CaptureStore, Level, Sample};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct DeviceInfo {
    /// Stable id, such as "vla/127.0.0.1:7171" or a USB serial.
    pub id: String,
    /// Driver id: "vla", "fnirsi-dla", "fx2lafw" ("synthetic" in tests).
    pub driver: String,
    pub model: String,
    pub serial: Option<String>,
    pub firmware: Option<String>,
    /// The physical port path (bus and hub ports), so two devices with the same serial differ.
    pub port: Option<String>,
    /// The link speed the device enumerated at (SuperSpeed, HighSpeed, ...).
    pub link_speed: Option<String>,
    pub channels: u32,
    /// Whether the driver can write this device's firmware while it works
    /// ([`VirtualDriver::firmware`]); a device that waits for firmware says so in `waiting`.
    #[serde(default)]
    pub updatable: bool,
    /// Why Logica cannot use the device at all, when it cannot: it is there, but it could not be
    /// opened (on Windows, another driver is bound to it). A sentence for the person that says
    /// what to do; absent for a device that can be used.
    #[serde(default)]
    pub problem: Option<String>,
    /// Why the device cannot capture as it is, when it cannot: it waits in its bootloader for
    /// firmware, or is on a USB port too slow for it. A sentence for the person; absent for a
    /// device that is ready.
    #[serde(default)]
    pub waiting: Option<String>,
    /// Whether writing firmware is what the device needs before it can capture: it waits in its
    /// bootloader, or what its firmware needs in the device is missing or does not fit. False
    /// when `waiting` has another reason, such as a slow USB port.
    #[serde(default)]
    pub needs_firmware: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum CaptureMode {
    /// Record to device memory, then download.
    Buffer,
    /// Samples arrive while capturing.
    Stream,
}

/// The fastest rate with up to `max_channels` channels enabled, and the most samples where the
/// channels share a memory.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct RateLimit {
    pub max_channels: u32,
    pub max_rate_hz: f64,
    /// The modes this limit applies to; empty means every mode.
    #[serde(default)]
    pub modes: Vec<CaptureMode>,
    /// Most samples per channel with up to `max_channels` enabled, where that depends on the
    /// channels (a buffer they share); the device's `max_samples` applies as well.
    #[serde(default)]
    pub max_samples: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Capabilities {
    /// Physical channel numbers.
    pub channels: Vec<u32>,
    /// The names the device gives its channels, in the order of `channels`; empty when it names
    /// none (then they are CH0, CH1, …).
    pub channel_names: Vec<String>,
    /// Rates offered.
    pub rates_hz: Vec<f64>,
    /// Rate limits by number of enabled channels, fewest channels first.
    pub limits: Vec<RateLimit>,
    /// Most samples per channel in one capture, where limited: a buffer's depth, or the largest
    /// count the device can be asked for. A capture "until stopped" asks for this many.
    pub max_samples: Option<u64>,
    pub modes: Vec<CaptureMode>,
    /// Adjustable threshold: lowest, highest and step in volts.
    pub threshold: Option<(f64, f64, f64)>,
    /// Outputs (PWM); added with the first device that has them (M3).
    pub outputs: u32,
    /// Hardware trigger levels the device can wait for in sequence; 0 when it has no trigger.
    #[serde(default)]
    pub trigger_levels: u32,
    /// What that trigger can do besides; clients get it from the engine (`triggerKinds`).
    #[serde(skip)]
    pub own_trigger: OwnTrigger,
}

/// What a device's own trigger can do, beyond its number of levels. The default claims nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OwnTrigger {
    /// The highest count of a level.
    pub most_count: u8,
    /// Whether it is known to see inputs that are not captured.
    pub any_input: bool,
    /// Samples a stream keeps from before the trigger, as part of the samples asked for.
    pub before: Sample,
}

impl Default for OwnTrigger {
    fn default() -> Self {
        OwnTrigger { most_count: 1, any_input: false, before: 0 }
    }
}

impl Capabilities {
    /// What a device offers that cannot capture as it is ([`DeviceInfo::waiting`]): nothing.
    pub fn none() -> Self {
        Capabilities {
            channels: Vec::new(),
            channel_names: Vec::new(),
            rates_hz: Vec::new(),
            limits: Vec::new(),
            max_samples: None,
            modes: Vec::new(),
            threshold: None,
            outputs: 0,
            trigger_levels: 0,
            own_trigger: OwnTrigger::default(),
        }
    }
}

/// The level condition a trigger waits for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum TriggerKind {
    Low,
    High,
    Rising,
    Falling,
    Change,
}

/// Who looks for a trigger.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum TriggerBy {
    /// The device itself.
    Hardware,
    /// Logica, in what the device streams.
    Software,
}

/// A trigger: the capture waits until its levels have matched in order. A device gets only those it
/// is to look for itself.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Trigger {
    /// The levels fire in order; each level's conditions must all hold at once.
    pub levels: Vec<TriggerLevel>,
    /// Where the trigger sits in a Buffer capture, as a percentage of its length (the samples
    /// before it are the pre-trigger); 1 % when absent. A Stream starts at the trigger.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub position_percent: Option<f64>,
    /// Who looks for it: the device (`hardware`) or Logica (`software`), which then sees only the
    /// channels that are captured. When absent the device if it has a trigger of its own, else
    /// Logica. `triggerKinds` of a device says what each can do. Logica never switches by itself: what
    /// one cannot do is refused.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<TriggerBy>,
    /// Seconds to keep before the trigger in a Stream capture; 0 when absent. When it is above 0, and
    /// always when Logica looks, `samples` counts from the trigger on. A trigger that comes sooner
    /// starts the capture with what there is. Whole chunks are kept, so it can be a little more.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before_seconds: Option<f64>,
}

/// One trigger level of AND-ed conditions.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct TriggerLevel {
    pub conditions: Vec<TriggerCondition>,
    /// How many times this level must match before moving on; 1 by default.
    #[serde(default = "one")]
    pub count: u8,
    /// Keep triggering on this level instead of moving on; off by default.
    #[serde(default)]
    pub continuous: bool,
}

fn one() -> u8 {
    1
}

/// One trigger condition on one channel.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct TriggerCondition {
    /// The physical channel the condition is on.
    pub channel: u32,
    /// What the channel must do to start the capture.
    pub kind: TriggerKind,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct CaptureConfig {
    /// Enabled physical channels, ascending.
    pub channels: Vec<u32>,
    pub sample_rate_hz: f64,
    /// Samples per channel.
    pub samples: Sample,
    pub mode: CaptureMode,
    pub threshold_volts: Option<f64>,
    /// Wait for this trigger; capture immediately when absent.
    pub trigger: Option<Trigger>,
}

fn rate_text(hz: f64) -> String {
    if hz >= 1e9 {
        format!("{} GS/s", hz / 1e9)
    } else if hz >= 1e6 {
        format!("{} MS/s", hz / 1e6)
    } else {
        format!("{} kS/s", hz / 1e3)
    }
}

impl Capabilities {
    /// Checks a configuration and explains what is impossible, before any hardware is touched.
    pub fn check(&self, c: &CaptureConfig) -> Result<(), DeviceError> {
        if c.channels.is_empty() {
            return Err(DeviceError::new("Enable at least one channel."));
        }
        if let Some(ch) = c.channels.iter().find(|ch| !self.channels.contains(ch)) {
            return Err(DeviceError::new(format!("This device has no channel {ch}.")));
        }
        // a channel named twice would get two places in the capture, and its samples only one
        if let Some((_, ch)) = c.channels.iter().enumerate().find(|&(i, ch)| c.channels[..i].contains(ch)) {
            return Err(DeviceError::new(format!("Channel {ch} is listed twice; name each channel once.")));
        }
        if c.samples == 0 {
            return Err(DeviceError::new("Choose how many samples to capture."));
        }
        if let Some(max) = self.max_samples
            && c.samples > max
        {
            return Err(DeviceError::new(format!(
                "This device holds at most {max} samples per channel; choose fewer."
            )));
        }
        if !self.modes.contains(&c.mode) {
            return Err(DeviceError::new("This device cannot capture in that mode."));
        }
        if !self.rates_hz.iter().any(|&r| (r - c.sample_rate_hz).abs() <= r * 1e-9) {
            return Err(DeviceError::new(format!(
                "{} is not a rate this device offers. Choose one of: {}.",
                rate_text(c.sample_rate_hz),
                self.rates_hz.iter().map(|&r| rate_text(r)).collect::<Vec<_>>().join(", ")
            )));
        }
        let n = u32::try_from(c.channels.len()).unwrap_or(u32::MAX);
        if let Some(limit) = self
            .limits
            .iter()
            .find(|l| n <= l.max_channels && (l.modes.is_empty() || l.modes.contains(&c.mode)))
            && c.sample_rate_hz > limit.max_rate_hz
        {
            // the most channels that still allow the rate, when some count of channels does
            let fewer = self
                .limits
                .iter()
                .filter(|l| l.max_rate_hz >= c.sample_rate_hz && l.max_channels < n)
                .filter(|l| l.modes.is_empty() || l.modes.contains(&c.mode))
                .map(|l| l.max_channels)
                .max();
            let advice = match fewer {
                Some(k) => format!("Use {k} channels or fewer for that rate, or lower the rate."),
                None => "Disable channels or lower the rate.".to_string(),
            };
            return Err(DeviceError::new(format!(
                "{} is not available with {n} channels; the maximum is {}. {advice}",
                rate_text(c.sample_rate_hz),
                rate_text(limit.max_rate_hz)
            )));
        }
        if let Some(t) = &c.trigger {
            let levels = u32::try_from(t.levels.len()).unwrap_or(u32::MAX);
            if self.trigger_levels == 0 {
                return Err(DeviceError::new(
                    "This device has no hardware trigger; capture without one and search the capture instead.",
                ));
            }
            if levels == 0 || t.levels.iter().any(|l| l.conditions.is_empty()) {
                return Err(DeviceError::new("Give every trigger level at least one condition."));
            }
            if levels > self.trigger_levels {
                let limit = if self.trigger_levels == 1 {
                    "1 level".to_string()
                } else {
                    format!("{} levels", self.trigger_levels)
                };
                return Err(DeviceError::new(format!(
                    "This device's trigger has at most {limit}; this one has {levels}."
                )));
            }
            if let Some(ch) = t
                .levels
                .iter()
                .flat_map(|l| &l.conditions)
                .map(|x| x.channel)
                .find(|ch| !self.channels.contains(ch))
            {
                return Err(DeviceError::new(format!(
                    "The trigger names channel {ch}, which this device does not have."
                )));
            }
            if let Some(p) = t.position_percent
                && !(p > 0.0 && p < 100.0)
            {
                return Err(DeviceError::new("The trigger position must be above 0 % and below 100 %."));
            }
        }
        if let Some(v) = c.threshold_volts {
            match self.threshold {
                None => return Err(DeviceError::new("This device has no adjustable threshold.")),
                Some((lo, hi, _)) if v < lo || v > hi => {
                    return Err(DeviceError::new(format!(
                        "The threshold must be between {lo} V and {hi} V."
                    )));
                }
                _ => {}
            }
        }
        Ok(())
    }
}

/// A device problem, worded for the person or agent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeviceError(pub String);

impl DeviceError {
    pub fn new(m: impl Into<String>) -> Self {
        DeviceError(m.into())
    }
}

impl fmt::Display for DeviceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for DeviceError {}

/// Captured data as a driver hands it over (`docs/architecture.md`, "Ingest"). Slots follow the enabled channels.
#[derive(Clone, Copy, Debug)]
pub enum Block<'a> {
    /// `unit_size` bytes per sample, little-endian; enabled channel slot k on bit `bits[k]`.
    Packed { start: Sample, unit_size: usize, data: &'a [u8], bits: &'a [u32] },
    /// `count` samples of one channel as bits, least significant first (FNIRSI style).
    Bits { slot: usize, start: Sample, words: &'a [u64], count: u64 },
    /// Level changes of one channel (synthetic device, run-length data).
    Transitions { slot: usize, edges: &'a [Sample] },
    /// Every channel is known up to `end`.
    Advance { end: Sample },
}

/// Where a device's data goes. `Send` so that a driver may feed it from a thread of its own
/// (the DLA's intake does, `docs/architecture.md`, "Ingest").
pub trait BlockSink: Send {
    /// Called once before any block: the enabled channels, their levels at sample 0 (where the
    /// device knows them) and the rate.
    fn begin(
        &mut self,
        channels: &[ChannelInfo],
        initial: &[Level],
        sample_rate_hz: f64,
    ) -> Result<(), DeviceError>;
    fn block(&mut self, b: Block<'_>) -> Result<(), DeviceError>;
    /// Something worth telling the person: dropped data, a replayed stretch, a gap.
    fn note(&mut self, note: Note);
    /// The sample the hardware trigger fired at, which becomes time 0; devices without a
    /// trigger never call it.
    fn trigger(&mut self, _at: Sample) {}
    /// The device lost `samples` from `at` on: every level is only held across them. A driver that
    /// can tell says each gap when it finds it, in order, after `begin` and before any block that
    /// reaches past `at`, so that who reads the samples as they come knows which ones to trust. The
    /// samples before `at` may still be to come. It is no replacement for the note at the end.
    fn gap(&mut self, _at: Sample, _samples: u64) {}
}

/// A device's check of an output setting (index and ranges).
type OutputCheck = dyn Fn(&Output) -> Result<(), DeviceError> + Send + Sync;

/// Output settings handed to a capture that is running: the engine queues them, the device's
/// capture applies them between reads. Cheap to clone; shared between the engine and the device.
#[derive(Clone)]
pub struct OutputQueue {
    queued: Arc<Mutex<Vec<Output>>>,
    check: Arc<OutputCheck>,
}

impl OutputQueue {
    /// A queue that refuses what `check` refuses.
    pub fn new(check: impl Fn(&Output) -> Result<(), DeviceError> + Send + Sync + 'static) -> Self {
        OutputQueue { queued: Arc::default(), check: Arc::new(check) }
    }

    /// Checks `output` and queues it for the running capture.
    pub fn push(&self, output: Output) -> Result<(), DeviceError> {
        (self.check)(&output)?;
        self.queued.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push(output);
        Ok(())
    }

    /// Everything queued since the last call, in order.
    pub fn take(&self) -> Vec<Output> {
        std::mem::take(&mut *self.queued.lock().unwrap_or_else(std::sync::PoisonError::into_inner))
    }
}

impl fmt::Debug for OutputQueue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OutputQueue").finish_non_exhaustive()
    }
}

/// Asks a running capture to stop. Cheap to clone; shared between the engine and the driver.
#[derive(Clone, Debug, Default)]
pub struct StopSignal(Arc<AtomicBool>);

impl StopSignal {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn stop(&self) {
        self.0.store(true, Ordering::Release);
    }
    pub fn is_stopped(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunOutcome {
    /// Samples per channel captured.
    pub samples: Sample,
    /// Whether the capture was stopped before its configured length.
    pub stopped: bool,
}

/// A hardware output (PWM or similar), safety class `output`.
///
/// Outputs are off by default and only the person in the app may enable one; see ADR 0008.
/// A driver that has no outputs returns `DeviceError` from `set_output`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Output {
    /// Output index, from zero.
    pub index: u32,
    /// Whether the output drives a waveform; false leaves it off/constant.
    pub enabled: bool,
    /// Waveform frequency in hertz; ignored when `enabled` is false.
    pub frequency_hz: f64,
    /// Duty cycle in percent, 0-100; ignored when `enabled` is false.
    pub duty_percent: f64,
}

/// An opened device.
pub trait Device: Send {
    fn info(&self) -> &DeviceInfo;
    fn capabilities(&self) -> &Capabilities;
    /// Accepts a configuration or explains why it is impossible.
    fn configure(&mut self, config: &CaptureConfig) -> Result<(), DeviceError>;
    /// How long the next [`Self::run`] waits before its first sample, for something that it sets and
    /// that has to settle. In a capture of several devices the others are started that much later, as
    /// they are lined up at their starts.
    fn starts_after(&self) -> Duration {
        Duration::ZERO
    }
    /// Captures with the last configuration until done or stopped.
    fn run(&mut self, sink: &mut dyn BlockSink, stop: &StopSignal) -> Result<RunOutcome, DeviceError>;
    /// Sets one hardware output. Only the app calls this after the person confirms; the
    /// default rejects it for devices without outputs.
    fn set_output(&mut self, _output: Output) -> Result<(), DeviceError> {
        Err(DeviceError::new("This device has no controllable outputs."))
    }
    /// The output as the device has it, where that may differ from what was last asked: a
    /// frequency it rounded, or one it switched off (or could not confirm off) by itself. `None`
    /// when the device says nothing beyond what was set.
    fn output_state(&self, _index: u32) -> Option<Output> {
        None
    }
    /// Asks the hardware again where its outputs may have changed without a command, as when
    /// the device switched them off while the computer slept; [`Self::output_state`] says the
    /// result. It never switches an output on.
    fn refresh_outputs(&mut self) {}
    /// The inputs the analyser holds HIGH whatever is on their wires (issue #449), found by a
    /// short look that leaves the threshold, the outputs and the settings as they were. A wire
    /// above the highest threshold reads the same. `None` when the device cannot tell. Not while
    /// a capture runs.
    fn held_inputs(&mut self) -> Result<Option<Vec<u32>>, DeviceError> {
        Ok(None)
    }
    /// Whether [`Self::reload_fpga`] is something this device does at all.
    fn can_reload(&self) -> bool {
        false
    }
    /// Loads the FPGA's design anew, which frees held inputs whose wires are off or LOW. Every
    /// output is off afterwards and stays off; the threshold and settings are as before. Only where
    /// [`Self::can_reload`] says so; not while a capture runs.
    fn reload_fpga(&mut self) -> Result<(), DeviceError> {
        Err(DeviceError::new("Logica cannot reload this device's FPGA."))
    }
    /// Whether the device is not there any more, as after it was unplugged, so that this handle will
    /// never work again; also when it was plugged in again since. Any other failure is no reason. There is no
    /// default: a driver that forgets it would keep a dead handle until Logica is restarted.
    fn gone(&mut self) -> bool;
    /// Where output settings go while a capture runs (the capture applies them between reads);
    /// `None` when the device cannot change an output during a capture.
    fn output_queue(&self) -> Option<OutputQueue> {
        None
    }
    fn close(&mut self);
}

/// A driver without a transport (the synthetic device).
pub trait VirtualDriver: Send + Sync {
    fn id(&self) -> &str;
    fn name(&self) -> &str;
    /// Whether its devices come and go (a separate program that may or may not be running), so
    /// the engine lists them again on every `device.list` instead of once.
    fn hotplug(&self) -> bool {
        false
    }
    /// The devices there are, asked while every other command waits. One that this process has open
    /// is left out when it cannot be asked at once: the engine keeps its open devices listed.
    fn enumerate(&self) -> Vec<DeviceInfo>;
    fn open(&self, id: &str) -> Result<Box<dyn Device>, DeviceError>;
    /// Opens a device to write its firmware, where the driver can do that. The device is one
    /// `enumerate` listed; it need not be able to capture.
    fn firmware(&self, _id: &str) -> Result<Box<dyn FirmwareUpdate>, DeviceError> {
        Err(DeviceError::new("Logica cannot update the firmware of this device."))
    }
    /// The most bytes a firmware file for this driver's devices can have. The engine reads no
    /// larger file.
    fn most_firmware_bytes(&self) -> u64 {
        64 << 20
    }
}

/// One image in a firmware file, compared with what the device holds.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct FirmwarePart {
    /// What it is: "MCU application", "FPGA image".
    pub name: String,
    /// What the file calls it, when it names it.
    pub label: Option<String>,
    pub bytes: u64,
    /// Whether the device holds exactly this already; such a part is not written again.
    pub installed: bool,
}

/// What a firmware file holds and what an update with it would do to a device.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct FirmwarePlan {
    /// How the device is now, as a sentence.
    pub state: String,
    pub parts: Vec<FirmwarePart>,
    /// What the person should know before they start, each a sentence.
    pub notes: Vec<String>,
    /// What the person has to say they understood before anything is written; absent for most
    /// files.
    pub confirm: Option<FirmwareConfirm>,
}

/// What the person has to say they understood before a firmware file is written. Without it the
/// engine refuses the update.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct FirmwareConfirm {
    /// What is unusual about the file, as sentences.
    pub warning: String,
    /// What the person agrees to, in their words: the text beside the tick.
    pub tick: String,
}

/// How far an update is. `done` and `total` count the bytes of all parts that are written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FirmwareProgress {
    /// What is being done, as a sentence: "Writing the FPGA image".
    pub step: String,
    pub done: u64,
    pub total: u64,
}

/// A device opened to write its firmware ([`VirtualDriver::firmware`]).
pub trait FirmwareUpdate: Send {
    /// Reads `file` and compares it with the device. Changes nothing.
    fn plan(&mut self, file: &[u8]) -> Result<FirmwarePlan, DeviceError>;
    /// What the person has to confirm before `run` may be called with `file`, from the file alone
    /// ([`FirmwarePlan::confirm`]).
    fn confirm(&self, _file: &[u8]) -> Result<Option<FirmwareConfirm>, DeviceError> {
        Ok(None)
    }
    /// Writes what the device does not hold yet, checks it, and starts the new firmware.
    /// Returns what was done, as a sentence without its subject ("wrote the FPGA image ...").
    fn run(&mut self, file: &[u8], progress: &mut dyn FnMut(FirmwareProgress))
    -> Result<String, DeviceError>;
}

/// USB devices a driver may handle.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct UsbFilter {
    pub vendor_id: u16,
    pub product_id: Option<u16>,
}

/// A USB control request (bmRequestType, bRequest, wValue, wIndex).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ControlRequest {
    pub request_type: u8,
    pub request: u8,
    pub value: u16,
    pub index: u16,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TransferDone {
    /// Id returned when the transfer was submitted.
    pub id: u64,
    pub data: Vec<u8>,
}

/// USB access for drivers (ADR 0003): the real library ([`usb::NusbTransport`], ADR 0011), and
/// record and replay for tests ([`usb::replay`]). Drivers never use a USB library directly.
pub trait Transport: Send {
    fn control_in(
        &mut self,
        req: ControlRequest,
        len: usize,
        timeout: Duration,
    ) -> Result<Vec<u8>, DeviceError>;
    fn control_out(&mut self, req: ControlRequest, data: &[u8], timeout: Duration)
    -> Result<(), DeviceError>;
    /// Queues a bulk-in transfer; several may be outstanding. Returns its id.
    fn submit_bulk_in(&mut self, endpoint: u8, len: usize) -> Result<u64, DeviceError>;
    fn submit_bulk_out(&mut self, endpoint: u8, data: Vec<u8>) -> Result<u64, DeviceError>;
    /// The next finished transfer, or `None` when none has finished within `timeout` (they stay
    /// pending). Each endpoint's transfers finish in submission order; across endpoints the first
    /// to finish comes first. A failed transfer is an error.
    fn reap(&mut self, timeout: Duration) -> Result<Option<TransferDone>, DeviceError>;
    /// The endpoint of the transfer whose failure [`Self::reap`] returned last, when the transport
    /// can name it: with several endpoints in use the error alone does not say which one failed.
    fn failed_endpoint(&self) -> Option<u8> {
        None
    }
    /// What the read whose failure [`Self::reap`] returned last had brought before it failed, given
    /// once. A device that ends a stream with an error has sent everything before that, and one
    /// read can hold a lot of it.
    fn take_failed(&mut self) -> Vec<u8> {
        Vec::new()
    }
    /// Cancels every pending transfer and forgets it; afterwards nothing is pending.
    fn cancel_all(&mut self);
    /// Cancels the reads that are pending on one bulk-in endpoint, so that the device is asked
    /// for nothing there, and gives what they had already brought, in order; reads that brought
    /// nothing are left out. The endpoint can be read again at once. Unlike [`Self::cancel_all`]
    /// it loses no data and leaves the other endpoints alone.
    fn take_back(&mut self, endpoint: u8) -> Result<Vec<TransferDone>, DeviceError> {
        Err(DeviceError::new(format!("The reads from endpoint 0x{endpoint:02x} cannot be taken back.")))
    }
    /// Makes a bulk endpoint usable again after a transfer on it failed: the host's side is
    /// reset and the device is told (a cleared halt). Nothing may be pending on it. A
    /// transport that has no such state does nothing.
    fn clear_halt(&mut self, _endpoint: u8) -> Result<(), DeviceError> {
        Ok(())
    }
    /// The physical port path, when the transport can name it.
    fn port_path(&self) -> Option<String> {
        None
    }
    /// The enumerated link speed, when the transport can name it.
    fn link_speed(&self) -> Option<String> {
        None
    }
    /// Whether the device this was opened for has left the bus; one that came back since is
    /// another one.
    fn gone(&mut self) -> bool;
}

/// A driver for USB devices.
pub trait UsbDriver: Send + Sync {
    fn id(&self) -> &str;
    fn name(&self) -> &str;
    fn filters(&self) -> &[UsbFilter];
    /// Identifies the device behind `transport`, or says it is not ours (`None`).
    fn probe(&self, transport: &mut dyn Transport) -> Result<Option<DeviceInfo>, DeviceError>;
    fn open(&self, transport: Box<dyn Transport>) -> Result<Box<dyn Device>, DeviceError>;
}

/// Writes a device's blocks into a capture store (a working `.lacap` or memory).
pub struct StoreSink {
    target: StoreTarget,
    store: Option<CaptureStore>,
    channels: Vec<ChannelInfo>,
    rate: f64,
    notes: Vec<Note>,
    trigger: Option<Sample>,
}

impl StoreSink {
    pub fn new(target: StoreTarget) -> Self {
        StoreSink { target, store: None, channels: Vec::new(), rate: 0.0, notes: Vec::new(), trigger: None }
    }

    /// The store while capturing, for live views.
    pub fn store(&self) -> Option<&CaptureStore> {
        self.store.as_ref()
    }

    /// Ends the capture at `outcome.samples`; returns the store and its metadata.
    pub fn finish(
        mut self,
        outcome: &RunOutcome,
        source: Source,
        title: &str,
    ) -> Result<(CaptureStore, CaptureMeta), DeviceError> {
        let mut store = self.store.take().ok_or_else(|| DeviceError::new("The device delivered no data."))?;
        let end = outcome.samples.max(store.sample_count());
        store.finish(end).map_err(|e| DeviceError::new(e.to_string()))?;
        if outcome.stopped {
            self.notes.push(Note {
                level: NoteLevel::Info,
                message: format!("The capture was stopped after {end} samples."),
            });
        }
        let meta = CaptureMeta {
            id: title.to_string(),
            title: title.to_string(),
            source,
            sample_rate_hz: self.rate,
            trigger: self.trigger.filter(|&t| t < end),
            channels: self.channels,
            segments: whole(end),
            notes: self.notes,
            state: if outcome.stopped { CaptureState::Aborted } else { CaptureState::Complete },
            failure: None,
            limit: None,
            artefact: None,
            saved_decoders: Vec::new(),
        };
        Ok((store, meta))
    }

    fn store_mut(&mut self) -> Result<&mut CaptureStore, DeviceError> {
        self.store
            .as_mut()
            .ok_or_else(|| DeviceError::new("The device sent data before it began the capture."))
    }
}

impl BlockSink for StoreSink {
    fn begin(
        &mut self,
        channels: &[ChannelInfo],
        initial: &[Level],
        sample_rate_hz: f64,
    ) -> Result<(), DeviceError> {
        let store = self.target.create(initial).map_err(|e| DeviceError::new(e.to_string()))?;
        self.store = Some(store);
        self.channels = channels.to_vec();
        self.rate = sample_rate_hz;
        Ok(())
    }

    fn block(&mut self, b: Block<'_>) -> Result<(), DeviceError> {
        let s = self.store_mut()?;
        let r = match b {
            Block::Packed { start, unit_size, data, bits } => s.push_packed(start, unit_size, data, bits),
            Block::Bits { slot, start, words, count } => s.push_bits(slot, start, words, count),
            Block::Transitions { slot, edges } => s.push_edges(slot, edges),
            Block::Advance { end } => s.advance_to(end),
        };
        r.map_err(|e| DeviceError::new(e.to_string()))
    }

    fn note(&mut self, note: Note) {
        self.notes.push(note);
    }

    fn trigger(&mut self, at: Sample) {
        self.trigger = Some(at);
    }
}

/// Where a capture came from, for device captures.
pub fn device_source(info: &DeviceInfo) -> Source {
    Source {
        kind: if info.driver == "synthetic" { SourceKind::Synthetic } else { SourceKind::Device },
        detail: info.model.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn caps() -> Capabilities {
        Capabilities {
            channels: (0..32).collect(),
            channel_names: Vec::new(),
            rates_hz: vec![100e6, 250e6, 500e6, 1e9],
            limits: vec![
                RateLimit { max_channels: 8, max_rate_hz: 1e9, modes: vec![], max_samples: None },
                RateLimit { max_channels: 16, max_rate_hz: 500e6, modes: vec![], max_samples: None },
                RateLimit { max_channels: 32, max_rate_hz: 250e6, modes: vec![], max_samples: None },
            ],
            max_samples: Some(1 << 27),
            modes: vec![CaptureMode::Buffer],
            threshold: Some((-5.0, 5.0, 0.1)),
            outputs: 0,
            trigger_levels: 0,
            own_trigger: OwnTrigger::default(),
        }
    }
    fn cfg(n: u32, rate: f64) -> CaptureConfig {
        CaptureConfig {
            channels: (0..n).collect(),
            sample_rate_hz: rate,
            samples: 1000,
            mode: CaptureMode::Buffer,
            threshold_volts: None,
            trigger: None,
        }
    }

    #[test]
    fn impossible_configurations_are_explained() {
        let c = caps();
        assert!(c.check(&cfg(8, 1e9)).is_ok());
        assert_eq!(
            c.check(&cfg(20, 500e6)).unwrap_err().0,
            "500 MS/s is not available with 20 channels; the maximum is 250 MS/s. Use 16 channels or fewer for that rate, or lower the rate."
        );
        assert!(c.check(&cfg(20, 100e6)).is_ok());
        let mut one_width = caps();
        one_width.limits.clear();
        one_width.limits.push(RateLimit {
            max_channels: 32,
            max_rate_hz: 250e6,
            modes: vec![],
            max_samples: None,
        });
        assert!(
            one_width.check(&cfg(20, 500e6)).unwrap_err().0.ends_with("Disable channels or lower the rate."),
            "no width allows the rate: the old advice"
        );
        assert!(c.check(&cfg(8, 300e6)).unwrap_err().0.contains("not a rate this device offers"));
        assert!(c.check(&cfg(0, 1e9)).unwrap_err().0.contains("at least one channel"));
        let mut x = cfg(4, 1e9);
        x.channels = vec![40];
        assert_eq!(c.check(&x).unwrap_err().0, "This device has no channel 40.");
        x = cfg(4, 1e9);
        x.samples = 1 << 28;
        assert!(c.check(&x).unwrap_err().0.contains("at most"));
        x = cfg(4, 1e9);
        x.mode = CaptureMode::Stream;
        assert!(c.check(&x).is_err());
        x = cfg(4, 1e9);
        x.threshold_volts = Some(7.0);
        assert!(c.check(&x).unwrap_err().0.contains("between -5 V and 5 V"));
    }

    #[test]
    fn a_channel_named_twice_is_refused_in_any_place() {
        let c = caps();
        let with = |channels: &[u32]| c.check(&CaptureConfig { channels: channels.to_vec(), ..cfg(1, 1e8) });
        for channels in [&[3, 3][..], &[3, 5, 3], &[5, 3, 3]] {
            assert_eq!(with(channels).unwrap_err().0, "Channel 3 is listed twice; name each channel once.");
        }
        assert!(with(&[5, 2]).is_ok(), "the order of the channels is free");
    }

    #[test]
    fn a_store_sink_writes_blocks_into_a_store() {
        let mut sink = StoreSink::new(StoreTarget::memory());
        assert!(sink.block(Block::Advance { end: 5 }).is_err(), "data before begin");
        let ch = |i| ChannelInfo {
            index: i,
            name: format!("CH{i}"),
            colour: None,
            enabled: true,
            threshold_volts: None,
        };
        sink.begin(&[ch(0), ch(3)], &[Level::Low, Level::High], 1e6).unwrap();
        sink.block(Block::Transitions { slot: 0, edges: &[10, 20] }).unwrap();
        assert!(
            sink.block(Block::Packed { start: 0, unit_size: 1, data: &[0], bits: &[0, 1] }).is_err(),
            "out of order"
        );
        sink.block(Block::Advance { end: 30 }).unwrap();
        // samples 30 and 31: slot 0 on bit 0, slot 1 on bit 1
        sink.block(Block::Packed { start: 30, unit_size: 1, data: &[0b01, 0b10], bits: &[0, 1] }).unwrap();
        sink.block(Block::Bits { slot: 1, start: 32, words: &[0], count: 8 }).unwrap();
        sink.block(Block::Advance { end: 40 }).unwrap();
        let (store, meta) = sink
            .finish(
                &RunOutcome { samples: 40, stopped: true },
                Source { kind: SourceKind::Synthetic, detail: "t".into() },
                "t",
            )
            .unwrap();
        assert_eq!(store.sample_count(), 40);
        assert_eq!(store.edges_in(0, 0, 40).unwrap(), vec![10, 20, 30, 31]);
        assert_eq!(store.edges_in(1, 0, 40).unwrap(), vec![30, 31, 32]);
        assert_eq!(meta.state, CaptureState::Aborted);
        assert_eq!(meta.channels[1].index, 3);
        assert!(meta.notes[0].message.contains("stopped after 40 samples"));
        assert_eq!(meta.trigger, None);
    }

    #[test]
    fn an_output_queue_checks_then_hands_over_in_order() {
        let queue =
            OutputQueue::new(|o| if o.index < 2 { Ok(()) } else { Err(DeviceError::new("no such output")) });
        let out = |index| Output { index, enabled: true, frequency_hz: 1e3, duty_percent: 50.0 };
        let engine_side = queue.clone();
        engine_side.push(out(1)).unwrap();
        engine_side.push(out(0)).unwrap();
        assert!(engine_side.push(out(2)).is_err());
        assert_eq!(queue.take(), vec![out(1), out(0)]);
        assert!(queue.take().is_empty());
    }

    #[test]
    fn a_trigger_needs_a_device_that_has_one() {
        let rising = |channel| TriggerLevel {
            conditions: vec![TriggerCondition { channel, kind: TriggerKind::Rising }],
            count: 1,
            continuous: false,
        };
        let mut c = cfg(4, 100e6);
        c.trigger = Some(Trigger { levels: vec![rising(0)], position_percent: None, ..Trigger::default() });
        let error = caps().check(&c).unwrap_err().0;
        assert!(error.contains("no hardware trigger"), "{error}");
        let with = Capabilities { trigger_levels: 2, ..caps() };
        assert!(with.check(&c).is_ok());
        c.trigger =
            Some(Trigger { levels: vec![rising(0); 3], position_percent: None, ..Trigger::default() });
        assert!(with.check(&c).unwrap_err().0.contains("at most 2 levels"));
        let one = Capabilities { trigger_levels: 1, ..caps() };
        c.trigger =
            Some(Trigger { levels: vec![rising(0); 2], position_percent: None, ..Trigger::default() });
        assert!(one.check(&c).unwrap_err().0.contains("at most 1 level"));
        c.trigger = Some(Trigger { levels: vec![rising(99)], position_percent: None, ..Trigger::default() });
        assert!(with.check(&c).unwrap_err().0.contains("channel 99"));
        c.trigger =
            Some(Trigger { levels: vec![rising(0)], position_percent: Some(0.0), ..Trigger::default() });
        assert!(with.check(&c).unwrap_err().0.contains("above 0 %"));
        c.trigger = Some(Trigger { levels: vec![], position_percent: None, ..Trigger::default() });
        assert!(with.check(&c).unwrap_err().0.contains("at least one condition"));
    }

    #[test]
    fn the_trigger_sample_becomes_time_zero() {
        let mut sink = StoreSink::new(StoreTarget::memory());
        let ch =
            ChannelInfo { index: 0, name: "CH0".into(), colour: None, enabled: true, threshold_volts: None };
        sink.begin(&[ch], &[Level::Low], 1e6).unwrap();
        sink.trigger(25);
        sink.block(Block::Advance { end: 100 }).unwrap();
        let source = || Source { kind: SourceKind::Device, detail: "t".into() };
        let (_, meta) = sink.finish(&RunOutcome { samples: 100, stopped: false }, source(), "t").unwrap();
        assert_eq!(meta.trigger, Some(25));
        // a trigger beyond what was captured (stopped early) is not kept
        let mut sink = StoreSink::new(StoreTarget::memory());
        sink.begin(&[], &[], 1e6).unwrap();
        sink.trigger(500);
        sink.block(Block::Advance { end: 100 }).unwrap();
        let (_, meta) = sink.finish(&RunOutcome { samples: 100, stopped: true }, source(), "t").unwrap();
        assert_eq!(meta.trigger, None);
    }
}
