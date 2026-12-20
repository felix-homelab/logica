//! What a capture design offers, from its own report, and how a capture is set up for it: the
//! width, the lane map and the start word's divider. The report's layout is in
//! `logica_fnirsi_dla_protocol::design`; nothing here is remembered between sessions.
//!
//! A design that did not report itself (every design before this one) gets the fixed
//! capabilities of [`crate::capture::capabilities`] and today's setup: the first 8, 16 or 32
//! inputs and a divider of clocks of 100 MHz.

use logica_device::{Capabilities, CaptureMode, DeviceError, RateLimit};
pub use logica_fnirsi_dla_protocol::design::{Memory, Mode, Report, ReportError};
use logica_fnirsi_dla_protocol::fpga::{self as fpga_wire, LaneMap};
use logica_fnirsi_dla_protocol::packed::Width;

use crate::capture::{MAX_SAMPLES, capabilities, width_for};

/// The rates a person is offered, as far as a design's base rate and divider allow them.
const RATES_HZ: [f64; 23] = [
    1e9, 500e6, 250e6, 200e6, 125e6, 100e6, 62.5e6, 50e6, 25e6, 20e6, 10e6, 5e6, 2e6, 1e6, 500e3, 200e3,
    100e3, 50e3, 20e3, 10e3, 5e3, 2e3, 1e3,
];

/// The capabilities a report gives for an analyser with `channels` inputs: the rates that are a
/// whole number of the design's base clocks and that a width takes (only its top rate, for a
/// width that says so), and for each width it offers (with the memory as it is) the top rate for
/// that many channels. `None` when the report offers no width, in which
/// case the fixed capabilities stand.
pub fn capabilities_from(report: &Report, channels: u32) -> Option<Capabilities> {
    let modes = report.offered();
    modes.last()?;
    let inputs = channels.min(u32::from(report.inputs));
    let divider = report.most_divide.min(fpga_wire::MOST_DIVIDE);
    let rates_hz: Vec<f64> = RATES_HZ
        .iter()
        .copied()
        .filter(|&rate| {
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let hz = rate as u32;
            fpga_wire::divide_at(report.base_rate_hz, hz)
                .is_some_and(|divide| modes.iter().any(|mode| mode.takes(divide, divider)))
        })
        .collect();
    if rates_hz.is_empty() {
        return None;
    }
    // A limit holds for "at most this many channels", and the engine takes the first that fits:
    // the narrowest width first.
    let mut limits: Vec<RateLimit> = Vec::new();
    for mode in &modes {
        let max_channels = u32::from(mode.lanes).min(inputs);
        if limits.last().is_some_and(|limit| limit.max_channels >= max_channels) {
            continue;
        }
        limits.push(RateLimit {
            max_channels,
            max_rate_hz: f64::from(report.base_rate_hz) / f64::from(mode.least_divide),
            modes: Vec::new(),
            max_samples: None,
        });
    }
    // With fewer lanes than inputs, more channels than the widest width holds cannot be enabled:
    // `plan` refuses that in words.
    Some(Capabilities {
        channels: (0..inputs).collect(),
        rates_hz,
        limits,
        max_samples: Some(MAX_SAMPLES),
        modes: vec![CaptureMode::Stream],
        ..capabilities(inputs)
    })
}

/// How a capture is set up for a design.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    pub width: Width,
    /// The start word's divider: base clocks per sample.
    pub divide: u32,
    /// Which input each lane reads, when it is not the first inputs in order: the start then
    /// carries it.
    pub map: Option<LaneMap>,
    /// The lane of each channel asked for, in the order asked for.
    lanes: Vec<(u32, u32)>,
}

impl Plan {
    /// The lane that carries `channel` (its bit in a sample and in the trigger's words), if the
    /// capture reads it.
    pub fn lane_of(&self, channel: u32) -> Option<u32> {
        self.lanes.iter().find(|&&(input, _)| input == channel).map(|&(_, lane)| lane)
    }
}

/// The setup for `channels` at `rate_hz` on a design with this `report`, or on one without
/// (today's: the width of the highest input and 100 MHz clocks).
pub fn plan(channels: &[u32], rate_hz: f64, report: Option<&Report>) -> Result<Plan, DeviceError> {
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let rate = rate_hz.round() as u32;
    let Some(report) = report else {
        let divide = fpga_wire::divide(rate).ok_or_else(|| {
            DeviceError::new("Choose one of the offered sample rates: 100 MHz divided by a whole number.")
        })?;
        let lanes = channels.iter().map(|&channel| (channel, channel)).collect();
        return Ok(Plan { width: width_for(channels), divide, map: None, lanes });
    };

    let modes = report.offered();
    let mut inputs = channels.to_vec();
    inputs.sort_unstable();
    inputs.dedup();
    let Some(&highest) = inputs.last() else {
        return Err(DeviceError::new("Enable at least one channel."));
    };
    let count = u32::try_from(inputs.len()).unwrap_or(u32::MAX);
    let (wanted, why) = if report.any_inputs {
        (count, format!("{count} channels"))
    } else {
        (highest + 1, format!("channel {highest}, as this design reads only the first inputs"))
    };
    let fits: Vec<&Mode> = modes.iter().filter(|mode| u32::from(mode.lanes) >= wanted).collect();
    let Some(&&mode) = fits.first() else {
        let most = modes.last().map_or(0, |mode| mode.lanes);
        return Err(DeviceError::new(format!(
            "This design cannot capture {why}: its widest mode reads {most} lanes. Enable fewer channels."
        )));
    };
    let top = f64::from(report.base_rate_hz) / f64::from(mode.least_divide);
    if rate_hz > top * (1.0 + 1e-9) {
        return Err(DeviceError::new(format!(
            "Capturing {why} takes the {}-channel mode of this design, which samples at most {} MS/s; lower the rate{}.",
            mode.lanes,
            top / 1e6,
            if report.any_inputs { "" } else { " or use the first inputs only" },
        )));
    }
    let divide = fpga_wire::divide_at(report.base_rate_hz, rate).ok_or_else(|| {
        DeviceError::new(format!(
            "Choose one of the offered sample rates: {} MHz divided by a whole number.",
            f64::from(report.base_rate_hz) / 1e6
        ))
    })?;
    if divide > report.most_divide {
        return Err(DeviceError::new(format!(
            "This design samples at {} MS/s at the slowest; raise the rate.",
            f64::from(report.base_rate_hz) / f64::from(report.most_divide) / 1e6
        )));
    }
    // A width that samples at its top rate only takes no other: a wider one may.
    let Some(&&mode) = fits.iter().find(|mode| mode.takes(divide, report.most_divide)) else {
        let rates: Vec<String> = fits
            .iter()
            .filter(|mode| mode.only_top)
            .map(|mode| {
                format!("{} MS/s", f64::from(report.base_rate_hz) / f64::from(mode.least_divide) / 1e6)
            })
            .collect();
        return Err(DeviceError::new(format!(
            "This design captures {why} at {} only, each mode at one rate; choose one of those.",
            rates.join(" or ")
        )));
    };
    let width = Width::for_lanes(u32::from(mode.lanes)).unwrap_or(Width::W32);

    // 32 lanes read every input as it is. Otherwise the lanes are the inputs asked for in order,
    // then the lowest inputs that were not asked for, which the capture ignores; a design that
    // offers no choice has the first inputs in the lanes.
    let wanted = usize::from(mode.lanes);
    let (map, lanes) = if mode.lanes == 32 || !report.any_inputs {
        (None, inputs.iter().map(|&input| (input, input)).collect())
    } else {
        let mut order: Vec<u8> = inputs.iter().filter_map(|&input| u8::try_from(input).ok()).collect();
        let spare = (0..report.inputs.min(32)).filter(|input| !order.contains(input)).collect::<Vec<_>>();
        order.extend(spare.into_iter().take(wanted - order.len()));
        let map = LaneMap::new(&order).map_err(|error| DeviceError::new(error.to_string()))?;
        let lanes = (0..).zip(&inputs).map(|(lane, &input)| (input, lane)).collect();
        (Some(map).filter(|map| !map.is_first()), lanes)
    };
    Ok(Plan { width, divide, map, lanes })
}

#[cfg(test)]
mod tests;
