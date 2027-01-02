//! What a capture design offers, from its own report, and how a capture is set up for it: the
//! width, the lane map and the start word's divider. The report's layout is in
//! `logica_fnirsi_dla_protocol::design`; nothing here is remembered between sessions.
//!
//! A design that did not report itself (every design before this one) gets the fixed
//! capabilities of [`crate::capture::capabilities`] and today's setup: the first 8, 16 or 32
//! inputs and a divider of clocks of 100 MHz.

use logica_device::{Capabilities, CaptureMode, DeviceError, OwnTrigger, RateLimit, TriggerKind};
pub use logica_fnirsi_dla_protocol::design::features::TriggerCaps;
pub use logica_fnirsi_dla_protocol::design::{Memory, Mode, Packs, Report, ReportError};
use logica_fnirsi_dla_protocol::fpga::{self as fpga_wire, LaneMap};
use logica_fnirsi_dla_protocol::packed::Width;
use logica_fnirsi_dla_protocol::settings::{Condition, Level, TriggerTable};

use crate::capture::{KEPT_BEFORE_TRIGGER, MAX_SAMPLES, capabilities, width_for};
use crate::threshold::Threshold;

/// The rates a person is offered, as far as a design's base rate and divider allow them.
const RATES_HZ: [f64; 25] = [
    1e9, 500e6, 250e6, 200e6, 125e6, 100e6, 62.5e6, 50e6, 40e6, 25e6, 20e6, 10e6, 5e6, 4e6, 2e6, 1e6, 500e3,
    200e3, 100e3, 50e3, 20e3, 10e3, 5e3, 2e3, 1e3,
];

/// The clocks of a sample of a folded mode: the base rate itself (1 GS/s for the fast design).
/// A mode that folds 2 and 1 channels takes this one rate (its flags in the report, `folds`).
const FOLD_DIVIDE: u32 = 1;

/// Whether the design waits for a trigger: it reports a window to hold the samples before one
/// (tag 6). Without a window a start's trigger words are not read, so a capture would begin at
/// once.
fn has_trigger(report: &Report) -> bool {
    report.window_words.is_some_and(|words| words > 0)
}

/// The trigger table the design takes (tag 9). `None` also for a design that does not say what
/// settings it took (tag 12): without that the driver cannot tell that the table arrived.
fn table_trigger(report: &Report) -> Option<TriggerCaps> {
    report.features.settings.and(report.features.trigger)
}

/// The fewest base clocks a sample of `mode` takes: its plain top, or the faster top of its rates
/// that pack ([`Report::offered_packs`]), which are gap-free only while the signal packs.
fn least_divide(report: &Report, mode: &Mode) -> u32 {
    let plain = u32::from(mode.least_divide);
    if mode.only_top {
        return plain;
    }
    report
        .offered_packs()
        .iter()
        .find(|packs| packs.lanes == mode.lanes)
        .map_or(plain, |packs| plain.min(u32::from(packs.least_divide)))
}

/// Whether `mode` samples `divide` base clocks apart, plain or packed.
fn takes(report: &Report, mode: &Mode, divide: u32, most_divide: u32) -> bool {
    mode.takes(divide, most_divide)
        || (!mode.only_top && divide >= least_divide(report, mode) && divide <= most_divide)
}

/// The capabilities a report gives for an analyser with `channels` inputs: the rates the report
/// offers ([`Report::offers_rate`]: a release's report lists them) that are a
/// whole number of the design's base clocks and that a width takes (only its top rate, for a
/// width that says so), and for each width it offers (with the memory as it is) the top rate for
/// that many channels, the top of its rates that pack where it has them (gap-free only while
/// the signal packs: [`Plan::packs`]); and the levels of the trigger table it takes, or else one
/// trigger level with a window and none without; and the threshold, when the design says which
/// voltage its settings give ([`Threshold::of_design`]). `None` when the report offers no width, in which case the fixed capabilities stand.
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
            report.offers_rate(hz)
        })
        .filter(|&rate| {
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let hz = rate as u32;
            fpga_wire::divide_at(report.base_rate_hz, hz).is_some_and(|divide| {
                modes
                    .iter()
                    .any(|mode| takes(report, mode, divide, divider) || (mode.folds && divide == FOLD_DIVIDE))
            })
        })
        .collect();
    if rates_hz.is_empty() {
        return None;
    }
    // A limit holds for "at most this many channels", and the engine takes the first that fits:
    // the narrowest width first.
    let mut limits: Vec<RateLimit> = Vec::new();
    for mode in &modes {
        // 2 channels or 1 on a mode that folds them: the base rate, in 4-lane blocks
        if mode.folds && inputs >= 1 {
            limits.push(RateLimit {
                max_channels: 2.min(inputs),
                max_rate_hz: f64::from(report.base_rate_hz) / f64::from(FOLD_DIVIDE),
                modes: Vec::new(),
                max_samples: None,
            });
        }
        let max_channels = u32::from(mode.lanes).min(inputs);
        if limits.last().is_some_and(|limit| limit.max_channels >= max_channels) {
            continue;
        }
        limits.push(RateLimit {
            max_channels,
            max_rate_hz: f64::from(report.base_rate_hz) / f64::from(least_divide(report, mode)),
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
        threshold: Threshold::of_design(report).map(|threshold| threshold.range()),
        trigger_levels: table_trigger(report)
            .map_or_else(|| u32::from(has_trigger(report)), |caps| u32::from(caps.levels)),
        // a start without the table says how much is kept before its trigger by the position
        own_trigger: table_trigger(report).map_or_else(OwnTrigger::default, |caps| OwnTrigger {
            most_count: caps.most_count,
            any_input: caps.inputs_not_captured,
            before: KEPT_BEFORE_TRIGGER,
        }),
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
    /// Sample times in each sample of a block: 1, or 2 or 4 when 2 or 1 channels are folded
    /// into 4 lanes (`fpga::fast_fold`). The rate and the sample counts are of sample times.
    pub times: u32,
    /// Whether the design can wait for a trigger ([`has_trigger`]; one that did not report is
    /// taken to).
    waits: bool,
    /// The trigger table the design takes, when it takes one: then the trigger is a table
    /// ([`Plan::table`]) and not the start's words ([`Plan::trigger`]).
    pub table: Option<TriggerCaps>,
    /// The start's word 10, when the design takes it (tag 12): a bit for each lane that carries a
    /// channel asked for (for each channel when folded). The design sends the others as 0, so that
    /// a busy input on a spare lane does not end the runs of a packed block. Its trigger table
    /// still sees every input.
    pub in_use: Option<u32>,
    /// The lane of each channel asked for, in the order asked for. When folded, the lane is the
    /// channel's among the channels, in each sample time.
    lanes: Vec<(u32, u32)>,
    /// The rate is above the width's plain top, among its rates that pack ([`Report::packs`]):
    /// the capture is gap-free only while the signal packs; a busier one drops whole blocks,
    /// which the design says.
    pub packs: bool,
}

impl Plan {
    /// The design's trigger for the engine's, on this plan's lanes. A folded capture has none:
    /// the design compares whole 4-lane samples, and a channel's level is in several lanes, one
    /// for each of its sample times, so no mask says "this channel".
    pub fn trigger(
        &self,
        trigger: &logica_device::Trigger,
        samples: logica_core::Sample,
    ) -> Result<fpga_wire::Trigger, DeviceError> {
        if !self.waits {
            return Err(DeviceError::new(
                "This device has no hardware trigger; capture without one and search the capture instead.",
            ));
        }
        if self.times > 1 {
            return Err(DeviceError::new(
                "This capture is folded to sample 1 or 2 channels at 1 GS/s, and a folded capture cannot wait for a trigger. Remove the trigger, or capture 3 or 4 channels at 500 MS/s or less.",
            ));
        }
        crate::capture::design_trigger_on(trigger, samples, |channel| self.lane_of(channel))
    }

    /// The design's trigger table for the engine's trigger, with `nonce`. The table names
    /// inputs, not lanes: the design sees all of them, also in a folded capture, where it says
    /// it does.
    pub fn table(&self, trigger: &logica_device::Trigger, nonce: u16) -> Result<TriggerTable, DeviceError> {
        let Some(caps) = self.table else {
            return Err(DeviceError::new("This design takes no trigger table."));
        };
        if self.times > 1 && !caps.folded {
            return Err(DeviceError::new(
                "This design cannot wait for a trigger while it samples 1 or 2 channels folded. Remove the trigger, or capture 3 channels or more.",
            ));
        }
        if trigger.levels.len() > usize::from(caps.levels) {
            return Err(DeviceError::new(format!(
                "This design's trigger has at most {} levels; this one has {}.",
                caps.levels,
                trigger.levels.len()
            )));
        }
        let mut levels = Vec::with_capacity(trigger.levels.len());
        for level in &trigger.levels {
            if level.continuous {
                return Err(DeviceError::new(
                    "This design moves to the next level once a level has matched; turn off continuous.",
                ));
            }
            if level.count == 0 || level.count > caps.most_count {
                return Err(DeviceError::new(format!(
                    "A trigger level of this design counts 1 to {} matches.",
                    caps.most_count
                )));
            }
            if level.conditions.is_empty() {
                return Err(DeviceError::new("Give every trigger level at least one condition."));
            }
            let mut inputs = [Condition::Off; 32];
            for condition in &level.conditions {
                let channel = condition.channel;
                let asked = match condition.kind {
                    TriggerKind::Low => Condition::Low,
                    TriggerKind::High => Condition::High,
                    TriggerKind::Rising => Condition::Rising,
                    TriggerKind::Falling => Condition::Falling,
                    TriggerKind::Change => Condition::Change,
                };
                if !caps.inputs_not_captured && self.lane_of(channel).is_none() {
                    return Err(DeviceError::new(format!(
                        "The trigger waits on input {channel}, which this capture does not read; enable that channel."
                    )));
                }
                let Some(input) = inputs.get_mut(channel as usize) else {
                    return Err(DeviceError::new(format!("There is no input {channel} to trigger on.")));
                };
                if *input != Condition::Off && *input != asked {
                    return Err(DeviceError::new(format!(
                        "A trigger level asks one thing of each input; this one asks two of input {channel}."
                    )));
                }
                *input = asked;
            }
            levels.push(Level { inputs, count: level.count });
        }
        Ok(TriggerTable { levels, nonce })
    }

    /// The lane that carries `channel` (its bit in a sample and in the trigger's words), if the
    /// capture reads it.
    pub fn lane_of(&self, channel: u32) -> Option<u32> {
        self.lanes.iter().find(|&&(input, _)| input == channel).map(|&(_, lane)| lane)
    }
}

/// [`Plan::in_use`] of `lanes`, for a design that reports it takes it.
fn in_use(report: &Report, lanes: &[(u32, u32)]) -> Option<u32> {
    report.features.settings.filter(|settings| settings.lanes_in_use)?;
    Some(lanes.iter().filter_map(|&(_, lane)| 1u32.checked_shl(lane)).fold(0, |all, bit| all | bit))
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
        return Ok(Plan {
            width: width_for(channels),
            divide,
            map: None,
            times: 1,
            waits: true,
            table: None,
            in_use: None,
            lanes,
            packs: false,
        });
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
    // 2 channels or 1 at the base rate go folded into 4-lane blocks, when no mode takes them
    // that fast as it is
    let folds = count <= 2
        && fpga_wire::divide_at(report.base_rate_hz, rate) == Some(FOLD_DIVIDE)
        && (report.any_inputs || highest < count)
        && modes.iter().any(|mode| mode.folds)
        && !fits.iter().any(|mode| mode.takes(FOLD_DIVIDE, report.most_divide));
    if folds {
        return Ok(folded_plan(report, &inputs));
    }
    let top = f64::from(report.base_rate_hz) / f64::from(least_divide(report, &mode));
    if rate_hz > top * (1.0 + 1e-9) {
        return Err(DeviceError::new(format!(
            "Capturing {why} takes the {}-channel mode of this design, which samples at most {} MS/s{}; lower the rate{}.",
            mode.lanes,
            top / 1e6,
            if least_divide(report, &mode) < u32::from(mode.least_divide) {
                " (above its plain top only while the signal packs)"
            } else {
                ""
            },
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
    let Some(&&mode) = fits.iter().find(|mode| takes(report, mode, divide, report.most_divide)) else {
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
    let (map, lanes): (_, Vec<(u32, u32)>) = if mode.lanes == 32 || !report.any_inputs {
        (None, inputs.iter().map(|&input| (input, input)).collect())
    } else {
        let mut order: Vec<u8> = inputs.iter().filter_map(|&input| u8::try_from(input).ok()).collect();
        let spare = (0..report.inputs.min(32)).filter(|input| !order.contains(input)).collect::<Vec<_>>();
        order.extend(spare.into_iter().take(wanted - order.len()));
        let map = LaneMap::new(&order).map_err(|error| DeviceError::new(error.to_string()))?;
        let lanes = (0..).zip(&inputs).map(|(lane, &input)| (input, lane)).collect();
        (Some(map).filter(|map| !map.is_first()), lanes)
    };
    let packs = !mode.takes(divide, report.most_divide);
    let (waits, table) = (has_trigger(report), table_trigger(report));
    let in_use = in_use(report, &lanes);
    Ok(Plan { width, divide, map, times: 1, waits, table, in_use, lanes, packs })
}

/// The setup of 1 or 2 `inputs` (sorted) folded into 4-lane blocks at the base rate: the lanes
/// of the map are the inputs, then the lowest others, and each channel's lane is its place among
/// the channels.
fn folded_plan(report: &Report, inputs: &[u32]) -> Plan {
    let (width, times) =
        fpga_wire::fast_fold(u32::try_from(inputs.len()).unwrap_or(0)).unwrap_or((Width::W4, 1));
    let order: Vec<u8> = inputs.iter().filter_map(|&input| u8::try_from(input).ok()).collect();
    let map =
        if report.any_inputs { LaneMap::folded(&order).ok().filter(|map| !map.is_first()) } else { None };
    let lanes: Vec<(u32, u32)> = (0..).zip(inputs).map(|(lane, &input)| (input, lane)).collect();
    let (waits, table) = (has_trigger(report), table_trigger(report));
    let in_use = in_use(report, &lanes);
    Plan { width, divide: FOLD_DIVIDE, map, times, waits, table, in_use, lanes, packs: false }
}

#[cfg(test)]
mod tests;
