//! Inputs the FPGA holds HIGH (issue #449): a held input follows neither its wire nor the
//! threshold, and a healthy one reads LOW at the highest threshold the board makes. So a short
//! capture at that threshold names the held ones. A reload of the FPGA frees those whose wires
//! are off or LOW meanwhile. Only with Logica's firmware: FNIRSI's is not known to hold inputs.

use std::time::Duration;

use logica_core::capture::{ChannelInfo, Note};
use logica_core::store::Level;
use logica_device::{Block, BlockSink, CaptureConfig, CaptureMode, DeviceError, StopSignal};
use logica_fnirsi_dla_protocol::fpga::InputsSetting;
use logica_fnirsi_dla_protocol::ours::CAN_SWITCH_FPGA_SUPPLY;

use super::{OurAnalyser, failed, lock};
use crate::boot::Link;
use crate::ours::Firmware;
use crate::ours_wire::{self as wire, Supply};

/// The highest threshold there is, as duty and sign: about 9.3 V on a DLA-32 Plus. The firmware
/// sets the same before it restarts the FPGA after plugging in.
pub(super) const HIGHEST: (u16, bool) = (0, true);
/// The look: 1 ms of every input.
const RATE_HZ: f64 = 1e6;
const SAMPLES: u64 = 1_000;
/// How long a design takes to load from the flash, about 1.9 s, and how often and how long it is
/// asked for its report then.
const LOADS_IN: Duration = Duration::from_millis(2_000);
const ASKS: u32 = 20;
const BETWEEN_ASKS: Duration = Duration::from_millis(200);

/// Which channels were HIGH from the first sample to the last.
#[derive(Default)]
struct Highs {
    channels: Vec<u32>,
    high: Vec<bool>,
}

impl BlockSink for Highs {
    fn begin(&mut self, channels: &[ChannelInfo], initial: &[Level], _rate: f64) -> Result<(), DeviceError> {
        self.channels = channels.iter().map(|channel| channel.index).collect();
        self.high = initial.iter().map(|&level| level == Level::High).collect();
        Ok(())
    }

    fn block(&mut self, block: Block<'_>) -> Result<(), DeviceError> {
        match block {
            Block::Transitions { slot, edges } if !edges.is_empty() => self.high[slot] = false,
            Block::Bits { slot, words, count, .. } => {
                let low = (0..count).any(|at| words[(at / 64) as usize] >> (at % 64) & 1 == 0);
                self.high[slot] &= !low;
            }
            _ => {}
        }
        Ok(())
    }

    fn note(&mut self, _note: Note) {}
}

impl<L: Link + Send> OurAnalyser<L> {
    /// See [`logica_device::Device::held_inputs`]. `None` for a model whose threshold was not
    /// measured, and for a design this Logica cannot capture with.
    pub(super) fn look(&mut self) -> Result<Option<Vec<u32>>, DeviceError> {
        if self.board.is_none() || self.report.as_ref().and_then(|report| report.too_new()).is_some() {
            return Ok(None);
        }
        let config = CaptureConfig {
            channels: self.capabilities.channels.clone(),
            sample_rate_hz: RATE_HZ,
            samples: SAMPLES,
            mode: CaptureMode::Stream,
            threshold_volts: None,
            trigger: None,
        };
        let before = self.threshold_before();
        let mut seen = Highs::default();
        self.looking = true;
        let looked = self.capture(&config, &mut seen, &StopSignal::new());
        self.looking = false;
        let back = self.set_threshold(before);
        looked?;
        back?;
        Ok(Some(seen.channels.iter().zip(&seen.high).filter(|(_, high)| **high).map(|(c, _)| *c).collect()))
    }

    /// See [`logica_device::Device::can_reload`].
    pub(super) fn reloads(&self) -> bool {
        self.board.is_some() && lock(&self.firmware).description().capabilities & CAN_SWITCH_FPGA_SUPPLY != 0
    }

    /// See [`logica_device::Device::reload_fpga`].
    pub(super) fn reload(&mut self) -> Result<(), DeviceError> {
        if !self.reloads() {
            return Err(DeviceError::new(
                "Logica cannot reload this analyser's FPGA. Unplug it and plug it in again.",
            ));
        }
        let before = self.threshold_before();
        // switched off and said so, rather than left to vanish with the supply
        let _ = self.outputs_off();
        self.threshold_set = None;
        let design = {
            let mut firmware = lock(&self.firmware);
            firmware.fpga_supply(Supply::OffAndOn).map_err(failed)?;
            wait_for_design(&mut firmware, self.pause)
        };
        if self.report.is_some() && design != self.report {
            return Err(DeviceError::new(
                "The FPGA did not load the design it had before. Unplug the analyser, plug it in again and connect it.",
            ));
        }
        self.set_threshold(before)?;
        // the design that loaded confirms that every output is off
        self.outputs_off()
    }

    /// The threshold the design has; before the first capture of this connection the one a capture
    /// without a chosen threshold takes.
    fn threshold_before(&self) -> (u16, bool) {
        self.threshold_set.unwrap_or((self.setting.duty, self.setting.sign))
    }

    /// Sets the design's threshold without capturing: a start with no credit behind it samples
    /// nothing. It does not wait for the inputs to follow, which the next capture does.
    fn set_threshold(&mut self, (duty, sign): (u16, bool)) -> Result<(), DeviceError> {
        let setting = InputsSetting { duty, sign, ..self.setting };
        let unsettled = self.settling(setting).is_some();
        self.threshold_set = None;
        {
            let mut firmware = lock(&self.firmware);
            firmware.hspi_start(wire::HSPI_CFG_TOGGLE, wire::HSPI_AUX_PLAIN).map_err(failed)?;
            let started = firmware.fpga_start(0, setting.word());
            Self::stop_the_design(&mut firmware, true);
            started.map_err(failed)?;
        }
        self.threshold_set = Some((duty, sign));
        self.unsettled = unsettled;
        Ok(())
    }
}

/// The report of the design that loads after a reload; `None` when none comes, and with firmware
/// that cannot ask for one.
fn wait_for_design<L: Link>(
    firmware: &mut Firmware<L>,
    pause: fn(Duration),
) -> Option<logica_fnirsi_dla_protocol::design::Report> {
    pause(LOADS_IN);
    if !firmware.asks_design() {
        return None;
    }
    for _ in 0..ASKS {
        if let Ok(Some(Ok(report))) = firmware.design_report() {
            return Some(report);
        }
        pause(BETWEEN_ASKS);
    }
    None
}
