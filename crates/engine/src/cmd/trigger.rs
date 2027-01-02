//! Who looks for a capture's trigger, the device or Logica (ADR 0026): what each can do, what a
//! configuration asks for, and why it cannot be had. Neither takes over from the other by itself.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use logica_core::Sample;
use logica_core::store::MAX_SAMPLES;
use logica_core::trigger::{Condition, Kind, MAX_STEPS, Rule, RuleError, Step};
use logica_device::{
    Capabilities, CaptureConfig, CaptureMode, Device, Trigger, TriggerBy, TriggerKind, TriggerLevel,
};
use logica_protocols::format::time;

use crate::contract::{CommandError, ErrorCode};
use crate::engine::{Engine, err};
use crate::search::Wanted;

/// Who can look for a trigger on this device, and what each can do. Without either the device
/// captures without a trigger only.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct TriggerKinds {
    /// The device itself: what a trigger has unless `by` says otherwise. Absent when it has no
    /// trigger of its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hardware: Option<HardwareTrigger>,
    /// Logica, in what the device streams. Absent when it does not stream.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub software: Option<SoftwareTrigger>,
}

/// What the device's own trigger can do.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct HardwareTrigger {
    /// The most levels, which fire in order.
    pub levels: u32,
    /// The highest `count` of a level.
    pub most_count: u8,
    /// What a level can wait for. More may be added: leave out the ones you do not know.
    pub steps: Vec<TriggerStep>,
    /// Whether it also sees inputs that the capture does not record. False when that is not known.
    pub any_input: bool,
    /// How many samples a stream keeps from before the trigger, so the most that `beforeSeconds` can
    /// ask for.
    pub min_before_samples: Sample,
}

/// What Logica can do when it looks for the trigger: on the inputs that the capture records.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct SoftwareTrigger {
    /// The most levels, which fire in order.
    pub levels: u32,
    /// The highest `count` of a level.
    pub most_count: u8,
    /// What a level can wait for. More may be added: leave out the ones you do not know.
    pub steps: Vec<TriggerStep>,
}

/// What a trigger level waits for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum TriggerStep {
    /// Levels and edges of inputs, all at once (`conditions`).
    Inputs,
}

impl TriggerKinds {
    pub(crate) fn of(caps: &Capabilities) -> Self {
        let steps = vec![TriggerStep::Inputs];
        TriggerKinds {
            hardware: (caps.trigger_levels > 0).then(|| HardwareTrigger {
                levels: caps.trigger_levels,
                most_count: caps.own_trigger.most_count,
                steps: steps.clone(),
                any_input: caps.own_trigger.any_input,
                min_before_samples: caps.own_trigger.before,
            }),
            software: caps.modes.contains(&CaptureMode::Stream).then(|| SoftwareTrigger {
                levels: u32::try_from(MAX_STEPS).unwrap_or(u32::MAX),
                most_count: u8::MAX,
                steps,
            }),
        }
    }
}

/// What the device is told, and the trigger that Logica looks for then.
pub(crate) struct Plan {
    pub config: CaptureConfig,
    pub wanted: Option<Wanted>,
}

/// The offer to let Logica look, for a refusal of what the device was to do.
const OFFER: &str = "Logica can look for this trigger instead (by: \"software\").";

fn refuse<T>(why: impl Into<String>) -> Result<T, CommandError> {
    Err(err(ErrorCode::InvalidInput, why))
}

/// Works out who looks for the trigger of `asked`, or why it cannot be had.
pub(crate) fn plan(caps: &Capabilities, asked: &CaptureConfig) -> Result<Plan, CommandError> {
    let Some(t) = &asked.trigger else { return Ok(Plan { config: asked.clone(), wanted: None }) };
    let before = t.before_seconds.unwrap_or(0.0);
    if !(before.is_finite() && before >= 0.0) {
        return refuse("trigger.beforeSeconds must be 0 or more: the time to keep before the trigger.");
    }
    let by = match t.by {
        Some(by) => by,
        None if caps.trigger_levels > 0 => TriggerBy::Hardware,
        None => TriggerBy::Software,
    };
    match by {
        TriggerBy::Hardware => {
            let samples = by_the_device(caps, asked, before)?;
            Ok(Plan { config: CaptureConfig { samples, ..asked.clone() }, wanted: None })
        }
        TriggerBy::Software => by_logica(caps, asked, t, before),
    }
}

/// How many samples the device is asked for when it looks for the trigger itself.
fn by_the_device(caps: &Capabilities, asked: &CaptureConfig, before: f64) -> Result<Sample, CommandError> {
    if caps.trigger_levels == 0 {
        return refuse(if caps.modes.contains(&CaptureMode::Stream) {
            format!("This device has no trigger of its own. {OFFER}")
        } else {
            NOBODY.into()
        });
    }
    if before == 0.0 {
        return Ok(asked.samples);
    }
    if asked.mode == CaptureMode::Buffer {
        return refuse(
            "In Buffer mode the trigger's position says how much is kept before it: set positionPercent, and leave beforeSeconds out.",
        );
    }
    let kept = caps.own_trigger.before;
    if samples_in(before, asked.sample_rate_hz) > kept {
        let has = match kept {
            0 => "This device keeps nothing from before its trigger in a stream.".into(),
            n => format!("With this firmware the analyser keeps {n} samples before the trigger."),
        };
        let long = time(before);
        return refuse(format!("{has} Let Logica look for it (by: \"software\") to keep {long}."));
    }
    // what it keeps is part of what it is asked for
    let most = longest(caps).max(asked.samples);
    Ok(asked.samples.saturating_add(kept).min(most))
}

const NOBODY: &str = "This device has no trigger of its own, and it does not stream, so Logica cannot look for one either. Capture without a trigger.";

fn by_logica(
    caps: &Capabilities,
    asked: &CaptureConfig,
    t: &Trigger,
    before: f64,
) -> Result<Plan, CommandError> {
    if asked.mode != CaptureMode::Stream {
        return refuse(match (caps.trigger_levels, caps.modes.contains(&CaptureMode::Stream)) {
            (0, false) => NOBODY,
            (0, true) => {
                "This device has no trigger of its own, and in Buffer mode nothing arrives until the end, so Logica cannot look for one either. Choose Stream, or capture without a trigger."
            }
            _ => {
                "In Buffer mode nothing arrives until the end, so only the analyser can look for the trigger."
            }
        });
    }
    // ascending, as every driver then has the store's channels in the order of the configuration
    let mut config = CaptureConfig { trigger: None, ..asked.clone() };
    config.channels.sort_unstable();
    caps.check(&config).map_err(|x| err(ErrorCode::InvalidInput, x.0))?;
    let steps = t.levels.iter().enumerate().map(|(k, level)| step(caps, &config, k + 1, level));
    let rule = Rule::new(steps.collect::<Result<_, _>>()?).or_else(|why| match why {
        RuleError::TwoConditions { step, slot } => refuse(format!(
            "A trigger level asks one thing of each channel; level {step} asks two of {}.",
            name(caps, config.channels[slot])
        )),
        why => refuse(why.to_string()),
    })?;
    let before = samples_in(before, config.sample_rate_hz);
    // as many as there can be is "until stopped"
    let samples = Some(config.samples).filter(|&n| n < longest(caps));
    if before.saturating_add(samples.unwrap_or(0)) >= MAX_SAMPLES {
        return refuse(
            "The time before the trigger and the length are together more than a capture can hold (2^53 samples, 104 days at 1 GS/s). Choose less.",
        );
    }
    Ok(Plan { config: until_stopped(caps, &config), wanted: Some(Wanted { rule, before, samples }) })
}

/// Level number `k` of a trigger, on the channels that `config` captures.
fn step(
    caps: &Capabilities,
    config: &CaptureConfig,
    k: usize,
    level: &TriggerLevel,
) -> Result<Step, CommandError> {
    if level.continuous {
        return refuse(format!(
            "Logica goes on to the next level once one has matched; turn off continuous on level {k}."
        ));
    }
    if level.conditions.is_empty() {
        return refuse("Give every trigger level at least one condition.");
    }
    let condition = |c: &logica_device::TriggerCondition| {
        let kind = match c.kind {
            TriggerKind::Low => Kind::Low,
            TriggerKind::High => Kind::High,
            TriggerKind::Rising => Kind::Rising,
            TriggerKind::Falling => Kind::Falling,
            TriggerKind::Change => Kind::Change,
        };
        if let Some(slot) = config.channels.iter().position(|&ch| ch == c.channel) {
            return Ok(Condition { slot, kind });
        }
        if !caps.channels.contains(&c.channel) {
            return refuse(format!(
                "The trigger names channel {}, which this device does not have.",
                c.channel
            ));
        }
        let ch = name(caps, c.channel);
        let or = if caps.trigger_levels > 0 && caps.own_trigger.any_input {
            ", or let the analyser look for the trigger (by: \"hardware\")"
        } else {
            ""
        };
        refuse(format!("The trigger waits on {ch}, which this capture does not record. Enable {ch}{or}."))
    };
    let conditions = level.conditions.iter().map(condition).collect::<Result<_, _>>()?;
    Ok(Step::Inputs { conditions, count: level.count })
}

/// Why `dev` refused `asked`, with the offer to let Logica look if that is all it takes. To know, the
/// device is asked.
pub(crate) fn refused(dev: &mut dyn Device, asked: &CaptureConfig, why: String) -> CommandError {
    let caps = dev.capabilities().clone();
    let could = asked.trigger.as_ref().is_some_and(|t| {
        let without = by_logica(&caps, asked, t, t.before_seconds.unwrap_or(0.0));
        t.by != Some(TriggerBy::Software) && without.is_ok_and(|p| dev.configure(&p.config).is_ok())
    });
    err(ErrorCode::InvalidInput, if could { format!("{why} {OFFER}") } else { why })
}

/// `config` for a device whose capture Logica ends.
pub(crate) fn until_stopped(caps: &Capabilities, config: &CaptureConfig) -> CaptureConfig {
    CaptureConfig { samples: longest(caps), ..config.clone() }
}

fn longest(caps: &Capabilities) -> Sample {
    caps.max_samples.unwrap_or(Sample::MAX).min(MAX_SAMPLES - 1)
}

/// The fewest samples that last `seconds`.
fn samples_in(seconds: f64, rate: f64) -> Sample {
    let n = seconds * rate;
    // a product that misses a whole number by the last bits of a float is that number
    let whole = if (n - n.round()).abs() <= n * 1e-12 { n.round() } else { n.ceil() };
    // a float to an integer saturates
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let samples = whole as Sample;
    samples
}

fn name(caps: &Capabilities, channel: u32) -> String {
    let named = caps.channels.iter().position(|&c| c == channel).and_then(|k| caps.channel_names.get(k));
    named.cloned().unwrap_or_else(|| format!("CH{channel}"))
}

/// Checks the triggers of a capture of `ids` together: Logica looks for one on the first device's
/// channels only, and then it alone says what is kept and where the capture ends.
pub(crate) fn check_start(e: &Engine, ids: &[String], keep: bool) -> Result<(), CommandError> {
    let of = |id: &String| e.devices.get(id).and_then(|d| Some((d, d.config.as_ref()?)));
    let first = &ids[0];
    let software = of(first).is_some_and(|(d, _)| d.wanted.is_some());
    if software && keep {
        return refuse(
            "With a trigger that Logica looks for, trigger.beforeSeconds and the length say what is kept. Leave keep out.",
        );
    }
    for (id, (d, config)) in ids.iter().filter_map(|id| Some((id, of(id)?))) {
        let other = id != first;
        if other && !software && d.wanted.is_some() {
            return refuse(format!(
                "Logica looks for a trigger on the channels of the first device only. Name {id} as device, or configure it without a trigger."
            ));
        }
        if other && software && (d.wanted.is_some() || config.trigger.is_some()) {
            return refuse(format!(
                "Logica looks for the trigger on {first}, and {id} has a trigger too. Configure {id} without one."
            ));
        }
        if software && config.mode != CaptureMode::Stream {
            return refuse(format!(
                "{id} is set to Buffer mode, where nothing arrives until the end, so Logica could not look for a trigger while it captures. Configure {id} to stream."
            ));
        }
        if ids.len() > 1 && config.trigger.as_ref().is_some_and(|t| t.before_seconds.is_some_and(|s| s > 0.0))
        {
            return refuse(format!(
                "In a capture of several devices no analyser keeps a set time before its own trigger. Let Logica look for the trigger of {first}, or leave beforeSeconds out for {id}."
            ));
        }
    }
    Ok(())
}
