//! The four PWM outputs of Logica's capture design (`docs/packed-stream.md`, "Settings frames"),
//! set between captures. An output drives its pin, so what this says about one is what the design
//! confirmed: it is on only when the design's status says so, and off only when it says that.
//!
//! The firmware switches every output off after 5 s without a command
//! ([`wire::HOST_SILENT_MS`]), so that a crashed program leaves nothing driving. While an output
//! is on, a thread of the analyser's own ([`Keeper`]) therefore asks for the MCU's ports once a
//! second whenever the analyser is idle; during a capture the running stream does that, and a
//! relay that is quiet, as while it waits for its trigger, is sent the same command
//! ([`Firmware::set_quiet_command`]).
//!
//! A computer that sleeps sends nothing, so the firmware switches them off behind the driver's
//! back. When more than those 5 s lie between two commands that went through, the design is
//! asked again ([`Outputs::look`]) before anything is said of an output.

use std::hash::{BuildHasher, RandomState};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, TryLockError};
use std::thread::JoinHandle;
use std::time::Duration;

use logica_device::{DeviceError, Output};
use logica_fnirsi_dla_protocol::design::features::{OutputCaps, SETTINGS_VERSION};
use logica_fnirsi_dla_protocol::settings::{OutputSetting, Outputs as Frame};

use crate::boot::Link;
use crate::capture::{design_status, failed};
use crate::design::Report;
use crate::ours::{DESIGN_ANSWERS_WITHIN_MS, DESIGN_ASKS, Firmware};
use crate::ours_wire::{self as wire, HSPI_AUX_PLAIN, HSPI_CFG_TOGGLE};

/// The range the app offers, which is the stock analyser's.
const LOWEST_HZ: f64 = 1.0;
const HIGHEST_HZ: f64 = 20e6;
/// How often an idle analyser with an output on is spoken to.
pub const KEEP_EVERY: Duration = Duration::from_secs(1);
const _: () = assert!(KEEP_EVERY.as_millis() * 3 < wire::HOST_SILENT_MS as u128);

/// The outputs of a design with this report, when it has them and takes our settings frames.
pub fn of_design(report: &Report) -> Option<OutputCaps> {
    report.features.settings.filter(|settings| settings.version == SETTINGS_VERSION)?;
    report.features.outputs
}

/// The design's period and high time for what was asked, each rounded to the nearest unit.
pub fn setting(output: &Output, caps: OutputCaps) -> Result<OutputSetting, DeviceError> {
    if !output.enabled {
        return Ok(OutputSetting::default());
    }
    if !(LOWEST_HZ..=HIGHEST_HZ).contains(&output.frequency_hz) {
        return Err(DeviceError::new(
            "The DLA's PWM frequency is 1 Hz to 20 MHz; choose a value in that range.",
        ));
    }
    if !(0.0..=100.0).contains(&output.duty_percent) {
        return Err(DeviceError::new(
            "The DLA's PWM duty is 0 to 100 percent; choose a value in that range.",
        ));
    }
    let period = (1e12 / (output.frequency_hz * f64::from(caps.unit_ps))).round();
    if period < 1.0 || period > f64::from(caps.most_period) {
        return Err(DeviceError::new(format!(
            "This capture design cannot make {} Hz: its periods are 1 to {} steps of {} ns.",
            output.frequency_hz,
            caps.most_period,
            f64::from(caps.unit_ps) / 1e3
        )));
    }
    // both are whole and within the period, which fits a u32
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let (period, high) = (period as u32, (period * output.duty_percent / 100.0).round() as u32);
    Ok(OutputSetting { on: true, period, high })
}

/// What the output does with `setting`: the frequency and duty it really has.
fn made(asked: Output, setting: OutputSetting, caps: OutputCaps) -> Output {
    if !setting.on {
        return Output { enabled: false, ..asked };
    }
    let period = f64::from(setting.period);
    Output {
        frequency_hz: 1e12 / (period * f64::from(caps.unit_ps)),
        duty_percent: f64::from(setting.high) * 100.0 / period,
        ..asked
    }
}

/// What the design was told and what may be said of each output.
#[derive(Debug)]
pub struct Outputs {
    caps: OutputCaps,
    /// The frame in force, as confirmed; all off after an off that was not.
    wanted: [OutputSetting; 4],
    /// Each output as the engine is told: on means confirmed on, or not confirmed off.
    shown: [Output; 4],
    unconfirmed: bool,
    nonce: u16,
}

impl Outputs {
    pub fn new(caps: OutputCaps) -> Self {
        #[allow(clippy::cast_possible_truncation)]
        let nonce = RandomState::new().hash_one(1u8) as u16;
        let shown = std::array::from_fn(|index| Output {
            index: u32::try_from(index).unwrap_or(0),
            enabled: false,
            frequency_hz: 1_000.0,
            duty_percent: 50.0,
        });
        Self { caps, wanted: Default::default(), shown, unconfirmed: false, nonce }
    }

    pub fn count(&self) -> u32 {
        u32::from(self.caps.outputs)
    }

    pub fn state(&self, index: u32) -> Option<Output> {
        (index < self.count()).then(|| self.shown[index as usize])
    }

    /// Whether an output is on, or may be.
    pub fn may_be_on(&self) -> bool {
        self.shown.iter().any(|output| output.enabled)
    }

    /// Whether the firmware is to be kept from switching the outputs off: never after an off that
    /// was not confirmed, so that its own off can do what ours could not.
    pub fn keep(&self) -> bool {
        !self.unconfirmed && self.wanted.iter().any(|output| output.on)
    }

    /// Whether the last off was not confirmed.
    pub fn unconfirmed(&self) -> bool {
        self.unconfirmed
    }

    /// Sets one output, the others as they are. When the design does not confirm it, every
    /// output is switched off and the error says whether that was confirmed.
    pub fn set<L: Link>(&mut self, firmware: &mut Firmware<L>, output: Output) -> Result<(), DeviceError> {
        if output.index >= self.count() {
            return Err(DeviceError::new(format!(
                "This capture design has outputs 0 to {}; there is no output {}.",
                self.count() - 1,
                output.index
            )));
        }
        let at = output.index as usize;
        let new = setting(&output, self.caps)?;
        let mut wanted = self.wanted;
        wanted[at] = new;
        match self.send(firmware, wanted) {
            Ok(()) => {
                (self.wanted, self.unconfirmed) = (wanted, false);
                // a frame says all four, so those not on in it are off
                for (shown, wanted) in self.shown.iter_mut().zip(wanted) {
                    shown.enabled &= wanted.on;
                }
                self.shown[at] = made(output, new, self.caps);
                Ok(())
            }
            Err(why) => {
                if new.on {
                    self.shown[at] = made(output, new, self.caps);
                }
                Err(match self.off(firmware) {
                    Ok(()) => DeviceError::new(format!("{why} Every output was switched off.")),
                    Err(off) => DeviceError::new(format!("{why} {off}")),
                })
            }
        }
    }

    /// Switches every output off, and is an error unless the design confirms it.
    pub fn off<L: Link>(&mut self, firmware: &mut Firmware<L>) -> Result<(), DeviceError> {
        self.wanted = Default::default();
        let sent = self.send(firmware, self.wanted);
        self.unconfirmed = sent.is_err();
        match sent {
            Ok(()) => {
                self.shown.iter_mut().for_each(|output| output.enabled = false);
                Ok(())
            }
            Err(why) => Err(DeviceError::new(format!(
                "Logica could not confirm that the outputs are off: {why} It no longer holds them on, so the analyser switches them off once nothing has been sent to it for 5 seconds. Check what is wired to them, or unplug the analyser."
            ))),
        }
    }

    /// After a silence long enough for the firmware to have switched the outputs off
    /// ([`Firmware::was_silent`]), takes over what the design says of them. It never switches
    /// one on: what the design says is off is off from here on, and also left off by the next
    /// frame. A design that does not say is sent an off.
    pub fn look<L: Link>(&mut self, firmware: &mut Firmware<L>) {
        if !self.may_be_on() || !firmware.was_silent() {
            return;
        }
        match Self::ask(firmware) {
            Some(on) => {
                for (k, (shown, wanted)) in self.shown.iter_mut().zip(&mut self.wanted).enumerate() {
                    if on & 1 << k == 0 {
                        (shown.enabled, *wanted) = (false, OutputSetting::default());
                    }
                }
                self.unconfirmed &= self.may_be_on();
            }
            // an off that is not confirmed is kept in `unconfirmed`, and asked again
            None => drop(self.off(firmware)),
        }
        firmware.silence_seen();
    }

    /// The outputs the design says are on. Its first answer may be one from before the silence
    /// ([`DESIGN_ASKS`]), so the last of at least two is taken.
    fn ask<L: Link>(firmware: &mut Firmware<L>) -> Option<u8> {
        firmware.hspi_start(HSPI_CFG_TOGGLE, HSPI_AUX_PLAIN).ok()?;
        let (mut on, mut answers) = (0, 0);
        for _ in 0..DESIGN_ASKS {
            let Ok(answer) = firmware.ask_design(DESIGN_ANSWERS_WITHIN_MS) else {
                break;
            };
            if let Some(status) = answer.and_then(|words| Report::status(&words).ok()) {
                (on, answers) = (status.outputs_on, answers + 1);
            }
        }
        let _ = firmware.hspi_stop();
        (answers >= 2).then_some(on)
    }

    /// Sends one outputs frame and asks the design whether it is in force.
    fn send<L: Link>(
        &mut self,
        firmware: &mut Firmware<L>,
        outputs: [OutputSetting; 4],
    ) -> Result<(), DeviceError> {
        self.nonce = self.nonce.wrapping_add(1).max(1);
        let nonce = self.nonce;
        let frame = Frame { outputs, align: false, nonce };
        let words = frame.words().map_err(|error| DeviceError::new(error.to_string()))?;
        let on = (0..4).fold(0u8, |all, k| all | u8::from(outputs[k].on) << k);
        firmware.hspi_start(HSPI_CFG_TOGGLE, HSPI_AUX_PLAIN).map_err(failed)?;
        let confirmed = firmware
            .fpga_outputs(&words)
            .map_err(failed)
            .and_then(|_| design_status(firmware, |s| s.outputs == nonce && s.outputs_on == on));
        let stopped = firmware.hspi_stop();
        if confirmed?.is_none() {
            return Err(DeviceError::new("The capture design did not confirm the outputs."));
        }
        stopped.map_err(failed)?;
        Ok(())
    }
}

/// The lock on a firmware shared with a [`Keeper`].
pub(crate) fn lock<L: Link>(firmware: &Mutex<Firmware<L>>) -> MutexGuard<'_, Firmware<L>> {
    firmware.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The thread that speaks to an idle analyser while an output is on. When it ends, as when the
/// analyser is dropped without being closed, it switches the outputs off if any is on.
pub struct Keeper {
    tell: Option<Sender<bool>>,
    thread: Option<JoinHandle<()>>,
}

impl Keeper {
    /// Starts the thread; `caps` are for the off at its end.
    pub fn start<L: Link + Send + 'static>(
        firmware: Arc<Mutex<Firmware<L>>>,
        caps: OutputCaps,
        every: Duration,
    ) -> Result<Self, DeviceError> {
        let (tell, told) = mpsc::channel();
        let thread = std::thread::Builder::new()
            .name("dla-outputs".to_string())
            .spawn(move || {
                let mut keep = false;
                loop {
                    match told.recv_timeout(every) {
                        Ok(now) => keep = now,
                        Err(RecvTimeoutError::Timeout) if keep => match firmware.try_lock() {
                            // what fails here shows at the next command, and the firmware
                            // switches the outputs off by itself
                            Ok(mut firmware) => drop(firmware.ports()),
                            Err(TryLockError::Poisoned(firmware)) => drop(firmware.into_inner().ports()),
                            // a capture or a setting is speaking to it
                            Err(TryLockError::WouldBlock) => {}
                        },
                        Err(RecvTimeoutError::Timeout) => {}
                        Err(RecvTimeoutError::Disconnected) => break,
                    }
                }
                if keep {
                    let _ = Outputs::new(caps).off(&mut lock(&firmware));
                }
            })
            .map_err(|error| DeviceError::new(format!("The outputs' thread did not start: {error}")))?;
        Ok(Self { tell: Some(tell), thread: Some(thread) })
    }

    pub fn keep(&self, keep: bool) {
        if let Some(tell) = &self.tell {
            let _ = tell.send(keep);
        }
    }
}

impl Drop for Keeper {
    fn drop(&mut self) {
        self.tell = None;
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
