//! Devices, capturing and leases (`docs/development/drivers.md`, ADR 0008). Hardware commands need the device's lease:
//! the first actor to use a device holds it; others get a clear error; the person can always take
//! it over with `lease.take`.

use std::collections::BTreeMap;
use std::sync::Arc;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use logica_core::capture::{Source, SourceKind};
use logica_core::lacap::StoreTarget;
use logica_device::{Capabilities, CaptureConfig, DeviceInfo, Output, StopSignal, device_source};

use crate::contract::{Actor, CommandError, ErrorCode, Event};
use crate::engine::{Ctx, Done, Engine, Filling, OpenDevice, Running, err};
use crate::group::Member;
use crate::state::CaptureSummary;

use super::trigger::{self, TriggerKinds};
use super::{Nothing, inv, out};

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct DeviceEntry {
    pub info: DeviceInfo,
    pub capabilities: Capabilities,
    /// Who can look for a trigger, the device or Logica, and what each can do.
    #[serde(default)]
    pub trigger_kinds: TriggerKinds,
    pub connected: bool,
    /// Who holds the lease, if anyone.
    pub holder: Option<Actor>,
    /// Whether a capture is running on it.
    pub capturing: bool,
    /// Its outputs as last set while connected (all off on connect); empty when not connected.
    pub outputs: Vec<Output>,
    /// Why the engine disconnected it by itself (it was unplugged, or its driver stopped
    /// unexpectedly), until it is connected again. Its outputs are then not known to be off.
    pub disconnected_why: Option<String>,
    /// The connected analyser's inputs that it holds HIGH whatever is on their wires (or whose
    /// signal is above the highest threshold, about 9 V); empty when none. Absent when the device
    /// is not connected or cannot tell.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub held_inputs: Option<Vec<u32>>,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
pub struct DeviceListOut {
    pub devices: Vec<DeviceEntry>,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DeviceRef {
    /// A device id from device.list, such as "vla/127.0.0.1:7171".
    pub device: String,
}

/// Fills the catalogue on first use. With `rescan`, drivers whose devices come and go (the
/// virtual analyser) are asked again; devices that are open stay listed. Not while a capture runs:
/// a driver may take a while to answer (the DLA's opens an analyser that is not open here and asks
/// it what it is), nothing takes in what the capture's device brings meanwhile, and samples are
/// lost (issue #396).
fn catalogue(e: &mut Engine, rescan: bool) {
    let first = e.catalogue.is_empty();
    if !first && (!rescan || e.is_capturing()) {
        return;
    }
    let open: Vec<String> = e.devices.keys().cloned().collect();
    for id in &open {
        drop_gone(e, id);
    }
    for (k, d) in e.drivers.iter().enumerate() {
        if !first && !d.hotplug() {
            continue;
        }
        if !first {
            e.catalogue.retain(|(dk, info, _)| *dk != k || e.devices.contains_key(&info.id));
        }
        for info in d.enumerate() {
            if e.catalogue.iter().any(|c| c.1.id == info.id) {
                continue;
            }
            // a device that waits for firmware cannot be opened to capture; it offers nothing
            let capabilities = if info.waiting.is_some() || info.problem.is_some() {
                Some(Capabilities::none())
            } else {
                d.open(&info.id).ok().map(|dev| dev.capabilities().clone())
            };
            if let Some(capabilities) = capabilities {
                e.catalogue.push((k, info, capabilities));
            }
        }
    }
}

fn entries_of(e: &Engine) -> Vec<DeviceEntry> {
    e.catalogue
        .iter()
        .map(|(_, info, caps)| DeviceEntry {
            info: info.clone(),
            capabilities: caps.clone(),
            trigger_kinds: TriggerKinds::of(caps),
            connected: e.devices.contains_key(&info.id),
            holder: e.leases.get(&info.id).cloned(),
            capturing: e.running.iter().any(|r| r.devices.contains(&info.id)),
            outputs: e.devices.get(&info.id).map(|d| d.outputs.clone()).unwrap_or_default(),
            disconnected_why: e.lost.get(&info.id).cloned(),
            held_inputs: e.devices.get(&info.id).and_then(|d| d.held.clone()),
        })
        .collect()
}

/// The devices known, without asking hotplug drivers again (for `session.get`).
pub(crate) fn known_entries(e: &mut Engine) -> Vec<DeviceEntry> {
    catalogue(e, false);
    e.devices.values_mut().for_each(read_outputs);
    entries_of(e)
}

/// Every device, asking hotplug drivers again (`device.list`).
pub(crate) fn entries(e: &mut Engine) -> Vec<DeviceEntry> {
    catalogue(e, true);
    e.devices.values_mut().for_each(read_outputs);
    entries_of(e)
}

pub(crate) fn entry(e: &mut Engine, id: &str) -> Result<DeviceEntry, CommandError> {
    catalogue(e, false);
    if let Some(d) = entries_of(e).into_iter().find(|d| d.info.id == id) {
        return Ok(d);
    }
    // perhaps a virtual analyser started since the last list
    entry_anew(e, id)
}

/// [`entry`] for a command that `refuses` a device for what its description says. A kept
/// description may be from when the device was still starting, or in use by another program, so the
/// drivers are asked once more before it counts (issue #445). Not while a capture runs, as for
/// every list ([`catalogue`]): then the kept one counts.
pub(crate) fn entry_to_use(
    e: &mut Engine,
    id: &str,
    refuses: impl Fn(&DeviceInfo) -> bool,
) -> Result<DeviceEntry, CommandError> {
    let kept = entry(e, id)?;
    if refuses(&kept.info) && !e.is_capturing() { entry_anew(e, id) } else { Ok(kept) }
}

/// What to add to a refusal for what a kept description says, when nobody could be asked again.
pub(crate) fn asked_later(e: &Engine) -> &'static str {
    if e.is_capturing() { " Logica asks it again when the running capture has ended." } else { "" }
}

/// The device, with the hotplug drivers asked again.
fn entry_anew(e: &mut Engine, id: &str) -> Result<DeviceEntry, CommandError> {
    entries(e).into_iter().find(|d| d.info.id == id).ok_or_else(|| {
        let looked = if e.is_capturing() {
            "Logica looks for new devices again when the running capture has ended."
        } else {
            "device.list shows the devices there are."
        };
        err(ErrorCode::NotFound, format!("There is no device \"{id}\". {looked}"))
    })
}

pub(crate) fn who(a: &Actor) -> String {
    match a {
        Actor::User => "the person".into(),
        Actor::Agent(n) => format!("agent {n}"),
        Actor::Cli => "the command line".into(),
    }
}

/// Gives `actor` the lease if it is free; refuses if someone else holds it.
pub(crate) fn use_lease(e: &mut Engine, device: &str, actor: &Actor) -> Result<(), CommandError> {
    match e.leases.get(device).cloned() {
        Some(h) if h == *actor => Ok(()),
        Some(h) => {
            let model = entry(e, device).map(|d| d.info.model).unwrap_or_else(|_| device.into());
            let what = if matches!(h, Actor::User) {
                format!("{model} is in use by the person; wait or ask them to hand it over.")
            } else if *actor == Actor::User {
                format!("{model} is in use by {}; take it over with lease.take.", who(&h))
            } else {
                format!("{model} is in use by {}; ask the person to take it over.", who(&h))
            };
            Err(err(ErrorCode::Busy, what))
        }
        None => {
            e.leases.insert(device.into(), actor.clone());
            e.emit(Event::LeaseChanged { device: device.into(), holder: Some(actor.clone()) });
            Ok(())
        }
    }
}

pub(crate) fn list(e: &mut Engine, _: &Ctx, _: Nothing) -> Result<Done, CommandError> {
    Ok(Done::query(out(&DeviceListOut { devices: entries(e) })))
}

fn not_quitting(e: &Engine) -> Result<(), CommandError> {
    if e.ending.began() {
        return Err(err(ErrorCode::Busy, "Logica is closing, so nothing new is started."));
    }
    Ok(())
}

pub(crate) fn connect(e: &mut Engine, ctx: &Ctx, i: DeviceRef) -> Result<Done, CommandError> {
    not_quitting(e)?;
    let found = entry_to_use(e, &i.device, |info| info.problem.is_some() || info.waiting.is_some())?;
    if let Some(why) = found.info.problem.as_ref().or(found.info.waiting.as_ref()) {
        let (model, later) = (&found.info.model, asked_later(e));
        return Err(err(ErrorCode::InvalidInput, format!("{model} cannot be connected. {why}{later}")));
    }
    drop_gone(e, &i.device);
    use_lease(e, &i.device, &ctx.actor)?;
    if !e.devices.contains_key(&i.device) {
        open(e, &i.device)?;
    }
    let d = entry(e, &i.device)?;
    let model = d.info.model.clone();
    Ok(Done::never(out(&d), format!("connected {model}")))
}

/// Why a device that was unplugged is disconnected, until it is connected again.
pub(crate) const UNPLUGGED: &str = "The analyser was unplugged. Plug it in again and connect it.";

/// Lets go of an open device that is not there any more, so that connecting opens it anew, and
/// tells the clients. A device that a capture holds is left alone. Says whether it was gone.
pub(crate) fn drop_gone(e: &mut Engine, id: &str) -> bool {
    let Some(dev) = e.devices.get_mut(id).and_then(|d| d.device.as_mut()) else { return false };
    if !dev.gone() {
        return false;
    }
    dev.close();
    e.devices.remove(id);
    e.lost.insert(id.into(), UNPLUGGED.into());
    e.emit(Event::DeviceDisconnected { device: id.into() });
    if e.leases.remove(id).is_some() {
        e.emit(Event::LeaseChanged { device: id.into(), holder: None });
    }
    true
}

fn open(e: &mut Engine, id: &str) -> Result<(), CommandError> {
    let k = e.catalogue.iter().find(|c| c.1.id == id).map(|c| c.0).unwrap_or(0);
    let mut dev = e.drivers[k].open(id).map_err(|x| err(ErrorCode::Failed, x.0))?;
    // once for this connection, about 0.12 s with the analysers that can tell; a failure is no
    // claim either way, and shows itself with the next command
    let held = dev.held_inputs().ok().flatten();
    // drivers switch their outputs off when they open a device (ADR 0008)
    let outputs = (0..dev.capabilities().outputs)
        .map(|index| Output { index, enabled: false, frequency_hz: 1_000.0, duty_percent: 50.0 })
        .collect();
    let output_queue = dev.output_queue();
    e.lost.remove(id);
    e.devices.insert(
        id.into(),
        OpenDevice { device: Some(dev), config: None, outputs, output_queue, held, wanted: None },
    );
    crate::cmd::held::say(e, id);
    Ok(())
}

pub(crate) fn need_free(e: &Engine, device: &str) -> Result<(), CommandError> {
    if e.running.iter().any(|r| r.devices.iter().any(|d| d == device)) {
        return Err(err(
            ErrorCode::Busy,
            "A capture is running on this device; stop it first with capture.stop.",
        ));
    }
    Ok(())
}

pub(crate) fn disconnect(e: &mut Engine, ctx: &Ctx, i: DeviceRef) -> Result<Done, CommandError> {
    entry(e, &i.device)?;
    use_lease(e, &i.device, &ctx.actor)?;
    need_free(e, &i.device)?;
    let mut still_on = Vec::new();
    if !drop_gone(e, &i.device)
        && let Some(mut d) = e.devices.remove(&i.device)
        && let Some(dev) = d.device.as_mut()
    {
        dev.close();
        // an output the device could not confirm off
        still_on = (0..dev.capabilities().outputs)
            .filter(|&index| dev.output_state(index).is_some_and(|output| output.enabled))
            .map(|index| index.to_string())
            .collect();
    }
    e.leases.remove(&i.device);
    e.emit(Event::LeaseChanged { device: i.device.clone(), holder: None });
    if !still_on.is_empty() {
        return Err(err(
            ErrorCode::Failed,
            format!(
                "{} was disconnected, but it could not confirm that output {} is off. Check what is wired to it, or unplug the analyser.",
                i.device,
                still_on.join(", ")
            ),
        ));
    }
    Ok(Done::never(out(&Nothing {}), format!("disconnected {}", i.device)))
}

/// Takes over what the device says of its outputs ([`Device::output_state`]).
pub(crate) fn read_outputs(d: &mut OpenDevice) {
    let Some(device) = &mut d.device else {
        return;
    };
    device.refresh_outputs();
    for output in &mut d.outputs {
        if let Some(state) = device.output_state(output.index) {
            *output = state;
        }
    }
}

pub(crate) fn connected_device<'a>(
    e: &'a mut Engine,
    device: &str,
) -> Result<&'a mut OpenDevice, CommandError> {
    let lost = e.lost.get(device);
    e.devices.get_mut(device).ok_or_else(|| {
        let why = lost.map_or_else(|| format!("Connect {device} first with device.connect."), Clone::clone);
        err(ErrorCode::InvalidInput, why)
    })
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DeviceConfigureIn {
    pub device: String,
    pub config: CaptureConfig,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct OutputSetIn {
    pub device: String,
    pub output: Output,
}

/// Sets a hardware output. Safety class `output`: only the app reaches this after the person
/// confirms; MCP refuses `output.set` (ADR 0008). While a capture runs, the setting is handed to
/// it when the device can take one then.
pub(crate) fn set_output(e: &mut Engine, ctx: &Ctx, i: OutputSetIn) -> Result<Done, CommandError> {
    if matches!(ctx.actor, Actor::Agent(_)) {
        return Err(err(
            ErrorCode::NotAllowed,
            "An agent cannot switch a hardware output; only the person in the app can.",
        ));
    }
    entry(e, &i.device)?;
    use_lease(e, &i.device, &ctx.actor)?;
    let d = connected_device(e, &i.device)?;
    let applied = match (d.device.as_mut(), &d.output_queue) {
        (Some(dev), _) => dev.set_output(i.output),
        (None, Some(queue)) => queue.push(i.output),
        (None, None) => {
            return Err(err(
                ErrorCode::Busy,
                "The output was not changed: this device takes no change while it captures. Set it again once the capture has ended, or stop the capture first.",
            ));
        }
    };
    if applied.is_ok()
        && let Some(state) = d.outputs.iter_mut().find(|o| o.index == i.output.index)
    {
        *state = i.output;
    }
    // what the device says stands, also after an error: it may have switched outputs off
    read_outputs(d);
    if applied.is_err() && drop_gone(e, &i.device) {
        return Err(err(ErrorCode::Failed, UNPLUGGED));
    }
    applied.map_err(|x| err(ErrorCode::InvalidInput, x.0))?;
    Ok(Done::never(out(&Nothing {}), format!("set output {} on {}", i.output.index, i.device)))
}

pub(crate) fn configure(e: &mut Engine, ctx: &Ctx, i: DeviceConfigureIn) -> Result<Done, CommandError> {
    entry(e, &i.device)?;
    use_lease(e, &i.device, &ctx.actor)?;
    need_free(e, &i.device)?;
    // plugged in again since it was connected: the person need not connect it once more
    if drop_gone(e, &i.device) {
        open(e, &i.device)?;
        use_lease(e, &i.device, &ctx.actor)?;
    }
    let d = connected_device(e, &i.device)?;
    let dev = d.device.as_mut().ok_or_else(|| err(ErrorCode::Busy, "The device is busy."))?;
    let plan = trigger::plan(dev.capabilities(), &i.config)?;
    if let Err(why) = dev.configure(&plan.config) {
        return Err(trigger::refused(&mut **dev, &i.config, why.0));
    }
    (d.config, d.wanted) = (Some(plan.config), plan.wanted);
    let rate = logica_protocols::format::rate(i.config.sample_rate_hz);
    Ok(Done::never(
        out(&Nothing {}),
        format!("configured {} for {} samples at {rate}", i.device, i.config.samples),
    ))
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CaptureStartIn {
    pub device: String,
    /// More devices captured at the same time into the same capture, after `device`'s channels
    /// (numbered on, and named by device). Each is configured first, all at the same sample rate.
    /// Devices do not share a clock: they are lined up at their starts, or by `align`.
    pub with: Option<Vec<String>>,
    /// Lines the devices up by a signal they all see (a shared clock or any shared line): for
    /// `device` and every device in `with`, the channel that carries it, by device id. The offset
    /// is found from its rising edges (between equally good offsets, as with a steady clock, the
    /// smallest) and each clock's drift is followed while capturing.
    pub align: Option<BTreeMap<String, u32>>,
    /// The tab title; "Capture N" when absent.
    pub title: Option<String>,
    /// Wait until the capture ends (default). Without waiting, the capture runs on and
    /// `capture.done` follows.
    pub wait: Option<bool>,
    /// Keep only the newest part while capturing (a ring capture, ADR 0018): the oldest samples
    /// are dropped in whole chunks of 2^24 samples, so a capture until stopped runs on without
    /// filling memory or disk. Sample numbers stay those since the capture's start.
    pub keep: Option<CaptureKeep>,
}

/// How much of a ring capture is kept: the newest seconds, the newest megabytes of sample data
/// (1 MB = 10^6 bytes, as it is stored), or whichever is less when both are given.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CaptureKeep {
    pub seconds: Option<f64>,
    pub megabytes: Option<u64>,
    /// Start each decoder at its first whole packet in the kept part instead of at the cut, which
    /// can fall in the middle of one (default off). The samples before it are kept, and each
    /// decoder's `start` says where it begins and why.
    pub whole_packets: Option<bool>,
}

impl CaptureKeep {
    fn check(&self) -> Result<(), CommandError> {
        let bad = |m: &str| Err(err(ErrorCode::InvalidInput, m));
        match (self.seconds, self.megabytes) {
            (None, None) => bad("keep needs seconds or megabytes: how much of the newest part to keep."),
            (Some(s), _) if !(s.is_finite() && s > 0.0) => bad("keep.seconds must be a positive number."),
            (_, Some(0)) => bad("keep.megabytes must be at least 1."),
            _ => Ok(()),
        }
    }

    /// The first sample to keep of a capture at `rate` that has `count` samples, by its seconds.
    pub(crate) fn first_by_seconds(&self, rate: f64, count: u64) -> u64 {
        // a float to an integer saturates; whole chunks are dropped anyway
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let keep = self.seconds.map_or(u64::MAX, |s| (s * rate).ceil() as u64);
        count.saturating_sub(keep)
    }

    /// A note for the capture saying what it keeps.
    pub(crate) fn describe(&self) -> String {
        let parts: Vec<String> = [
            self.seconds.map(|s| format!("{s} seconds")),
            self.megabytes.map(|m| format!("{m} MB of sample data")),
        ]
        .into_iter()
        .flatten()
        .collect();
        format!(
            "This capture keeps only its newest {}: older samples are dropped while it runs, in whole \
             chunks. Sample numbers count from the capture's start.",
            parts.join(" or ")
        )
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct CaptureStartOut {
    /// The id the capture gets.
    pub id: String,
    pub running: bool,
    /// The finished capture, when waited for.
    pub capture: Option<CaptureSummary>,
}

/// The name a device's channels carry in a capture of several devices: its model without the
/// driver's prefix, numbered when two are alike.
pub(crate) fn labels(models: &[String]) -> Vec<String> {
    let short: Vec<String> =
        models.iter().map(|m| m.strip_prefix("Virtual analyser: ").unwrap_or(m).to_string()).collect();
    short
        .iter()
        .enumerate()
        .map(|(k, l)| {
            let before = short[..k].iter().filter(|x| *x == l).count();
            let alike = short.iter().filter(|x| *x == l).count();
            if alike > 1 { format!("{l} {}", before + 1) } else { l.clone() }
        })
        .collect()
}

/// Checks that `ids` can capture together into one capture, as [`start`] asks.
fn check_together(
    e: &mut Engine,
    ctx: &Ctx,
    ids: &[String],
    align: Option<&BTreeMap<String, u32>>,
) -> Result<(), CommandError> {
    for (k, id) in ids.iter().enumerate() {
        if ids[..k].contains(id) {
            return Err(err(
                ErrorCode::InvalidInput,
                format!("{id} is listed twice; each device captures once."),
            ));
        }
        entry(e, id)?;
        use_lease(e, id, &ctx.actor)?;
        need_free(e, id)?;
        let d = connected_device(e, id)?;
        if d.config.is_none() {
            return Err(err(ErrorCode::InvalidInput, format!("Configure {id} first with device.configure.")));
        }
        if d.device.is_none() {
            return Err(err(ErrorCode::Busy, format!("{id} is busy.")));
        }
    }
    let first = &ids[0];
    let rate_of = |id| e.devices.get(id).and_then(|d| d.config.as_ref()).map_or(0.0, |c| c.sample_rate_hz);
    let rate = rate_of(first);
    for id in &ids[1..] {
        let r = rate_of(id);
        if (r - rate).abs() > rate * 1e-9 {
            return Err(err(
                ErrorCode::InvalidInput,
                format!(
                    "{id} is configured for {}, {first} for {}; one capture has one rate. Configure them alike.",
                    logica_protocols::format::rate(r),
                    logica_protocols::format::rate(rate)
                ),
            ));
        }
    }
    if let Some(align) = align {
        if ids.len() < 2 {
            return Err(err(
                ErrorCode::InvalidInput,
                "align lines several devices up; name the others in with.",
            ));
        }
        if let Some(k) = align.keys().find(|k| !ids.contains(k)) {
            return Err(err(
                ErrorCode::InvalidInput,
                format!("align names {k}, which this capture does not use."),
            ));
        }
        for id in ids {
            let Some(ch) = align.get(id) else {
                return Err(err(
                    ErrorCode::InvalidInput,
                    format!(
                        "align has no channel for {id}; give the shared signal's channel for every device."
                    ),
                ));
            };
            if !e.devices.get(id).is_some_and(|d| d.channels().contains(ch)) {
                return Err(err(
                    ErrorCode::InvalidInput,
                    format!(
                        "{id} does not capture channel {ch}; enable it with device.configure to line up by it."
                    ),
                ));
            }
        }
    }
    Ok(())
}

/// Whether the capture that was asked for can be started. Gives the devices it takes, `i.device` first.
fn check(e: &mut Engine, ctx: &Ctx, i: &CaptureStartIn) -> Result<Vec<String>, CommandError> {
    not_quitting(e)?;
    let mut ids = vec![i.device.clone()];
    ids.extend(i.with.clone().unwrap_or_default());
    check_together(e, ctx, &ids, i.align.as_ref())?;
    if let Some(k) = &i.keep {
        k.check()?;
    }
    trigger::check_start(e, &ids, i.keep.is_some())?;
    Ok(ids)
}

/// Starts the capture that [`check`] found in order: the devices on a thread, and its intake.
fn launch(e: &mut Engine, i: &CaptureStartIn, ids: Vec<String>) -> Result<Running, CommandError> {
    // a trigger that Logica looks for is on the channels of the first device, and its capture has no
    // length to show a fraction of until it fired
    let wanted = e.devices.get(&i.device).and_then(|d| d.wanted.clone());
    let ring = i.keep.is_some() || wanted.is_some();
    // no device ends that capture, whatever length it was configured for; and a device may have
    // another configuration than the one that counts, from such a capture or a refusal
    for id in &ids {
        if let Some(d) = e.devices.get_mut(id)
            && let (Some(dev), Some(config)) = (&mut d.device, &d.config)
        {
            let longest = trigger::until_stopped(dev.capabilities(), config);
            let config = if wanted.is_some() { &longest } else { config };
            dev.configure(config).map_err(|x| err(ErrorCode::InvalidInput, x.0))?;
        }
    }
    let samples = ids.iter().filter_map(|id| Some(e.devices.get(id)?.config.as_ref()?.samples)).min();
    let samples = samples.filter(|_| wanted.is_none()).unwrap_or(0);
    let mut devs = Vec::new();
    for id in &ids {
        if let Some(dev) = e.devices.get_mut(id).and_then(|d| d.device.take()) {
            devs.push((id.clone(), dev));
        }
    }
    let id = e.new_id("c");
    // a blank title is no title, as capture.rename says
    let title = i
        .title
        .clone()
        .filter(|t| !t.trim().is_empty())
        .unwrap_or_else(|| format!("Capture {}", id.trim_start_matches('c')));
    let target = match &e.cfg.data_dir {
        Some(dir) => {
            let work = dir.join(format!("{id}.lacap"));
            // the working folder may not exist yet (a first start)
            let _ = std::fs::create_dir_all(dir);
            // a ring capture's working file is kept in segments, so what it drops leaves the disk
            let backing: std::io::Result<Arc<dyn logica_core::io::RandomAccess>> = if ring {
                let segment = logica_formats::segmented::SEGMENT;
                logica_formats::segmented::SegmentedFile::create(&work, segment).map(|f| Arc::new(f) as _)
            } else {
                logica_formats::fs::StdFile::create(&work).map(|f| Arc::new(f) as _)
            };
            match backing {
                Ok(backing) => StoreTarget { backing, cache_budget: e.cfg.cache_budget },
                Err(x) => {
                    for (d, dev) in devs {
                        if let Some(o) = e.devices.get_mut(&d) {
                            o.device = Some(dev);
                        }
                    }
                    return Err(err(
                        ErrorCode::Failed,
                        format!("{} could not be created: {x}.", work.display()),
                    ));
                }
            }
        }
        None => StoreTarget {
            backing: Arc::new(logica_core::io::MemFile::new()),
            cache_budget: e.cfg.cache_budget,
        },
    };
    let stop = StopSignal::new();
    e.ending.watch(&stop);
    let stop2 = stop.clone();
    let sources: Vec<Source> = devs.iter().map(|(_, d)| device_source(d.info())).collect();
    let source = match sources.as_slice() {
        [one] => one.clone(),
        many => Source {
            kind: SourceKind::Device,
            detail: format!(
                "several devices together, {}: {}",
                if i.align.is_some() { "lined up by a shared signal" } else { "lined up at their starts" },
                many.iter().map(|s| s.detail.as_str()).collect::<Vec<_>>().join("; ")
            ),
        },
    };
    let (mut sink, feed) = crate::live::relay();
    // the thread sets its devices aside when done, so that quitting reaches their outputs even
    // while a command holds the engine and has yet to collect them
    let ending = e.ending.clone();
    let handle = if devs.len() == 1 {
        let (d, mut dev) = devs.remove(0);
        std::thread::spawn(move || {
            let r = dev.run(&mut sink, &stop2).map_err(|x| x.0);
            ending.set_aside(&d, dev);
            // dropping the sink tells the engine the device is done
            drop(sink);
            (vec![d], r)
        })
    } else {
        let models: Vec<String> = devs.iter().map(|(_, d)| d.info().model.clone()).collect();
        let members: Vec<Member> = devs
            .into_iter()
            .zip(labels(&models))
            .map(|((d, dev), label)| Member {
                align: i.align.as_ref().and_then(|a| a.get(&d).copied()),
                id: d,
                label,
                device: dev,
            })
            .collect();
        std::thread::spawn(move || {
            let (devices, r) = crate::group::run(members, &mut sink, &stop2);
            let ids = devices
                .into_iter()
                .map(|(d, dev)| {
                    ending.set_aside(&d, dev);
                    d
                })
                .collect();
            drop(sink);
            (ids, r)
        })
    };
    let guard = crate::intake::Guard {
        config: e.cfg.guard.clone(),
        folder: e.cfg.data_dir.clone(),
        meter: e.meter.clone(),
        capture: id.clone(),
    };
    let intake = if e.cfg.intake_thread {
        crate::intake::Handle::on_a_thread(feed, target, stop.clone(), guard, wanted.clone())
    } else {
        crate::intake::Handle::polled(feed, target, stop.clone(), guard, wanted.clone())
    };
    let running = Running {
        devices: ids,
        stop,
        handle,
        intake,
        ended: false,
        capture: Filling {
            id: id.clone(),
            title,
            source,
            samples,
            begun: false,
            opened: None,
            stored: false,
            slice: crate::engine::DECODE_SLICE,
            failed: None,
            reported: 0,
            warned: Vec::new(),
            limit: None,
            keep: i.keep.clone(),
            wanted,
        },
        _underway: e.underway.count(),
    };
    if ring {
        e.rings.insert(id.clone());
    }
    if e.cfg.data_dir.is_some() {
        e.working.insert(id);
    }
    Ok(running)
}

pub(crate) fn start(e: &mut Engine, ctx: &Ctx, i: CaptureStartIn) -> Result<Done, CommandError> {
    let ids = check(e, ctx, &i)?;
    let from = ids.join(" and ");
    let running = launch(e, &i, ids)?;
    let (id, title) = (running.capture.id.clone(), running.capture.title.clone());
    let wait = i.wait.unwrap_or(true);
    let mut capture = None;
    if wait {
        if let Some(why) = e.finish_running(running, crate::engine::END_WAIT) {
            return Err(err(
                ErrorCode::Failed,
                format!("The capture did not start on {from}: {}", why.trim()),
            ));
        }
        capture = e.captures.get(&id).map(|c| CaptureSummary::of(&id, c));
    } else {
        e.running.push(running);
    }
    let o = CaptureStartOut { id: id.clone(), running: !wait, capture };
    Ok(Done::never(out(&o), format!("captured {title} from {from}")))
}

pub(crate) fn stop(e: &mut Engine, ctx: &Ctx, i: DeviceRef) -> Result<Done, CommandError> {
    entry(e, &i.device)?;
    use_lease(e, &i.device, &ctx.actor)?;
    let k = e
        .running
        .iter()
        .position(|r| r.devices.contains(&i.device))
        .ok_or_else(|| err(ErrorCode::InvalidInput, format!("No capture is running on {}.", i.device)))?;
    let r = e.running.remove(k);
    r.stop.stop();
    e.finish_running(r, crate::engine::END_WAIT);
    Ok(Done::never(out(&Nothing {}), format!("stopped the capture on {}", i.device)))
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
pub struct LeaseOut {
    pub holder: Option<Actor>,
}

pub(crate) fn take(e: &mut Engine, ctx: &Ctx, i: DeviceRef) -> Result<Done, CommandError> {
    entry(e, &i.device)?;
    let prev = e.leases.get(&i.device).cloned();
    match &prev {
        Some(h) if *h == ctx.actor => return Ok(Done::query(out(&LeaseOut { holder: prev }))),
        Some(h) if ctx.actor != Actor::User => {
            return Err(err(
                ErrorCode::Busy,
                format!("{} holds this device; only the person can take it over.", who(h)),
            ));
        }
        _ => {}
    }
    e.leases.insert(i.device.clone(), ctx.actor.clone());
    e.emit(Event::LeaseChanged { device: i.device.clone(), holder: Some(ctx.actor.clone()) });
    let o = out(&LeaseOut { holder: Some(ctx.actor.clone()) });
    let summary = format!("took the lease of {}", i.device);
    Ok(match prev {
        None => Done::edit(o, inv("lease.release", &i), summary),
        Some(h) => {
            let mut d = Done::never(o, format!("{summary} from {}", who(&h)));
            d.never_because =
                Some(format!("{} can take it back with lease.take when you hand it over.", who(&h)));
            d
        }
    })
}

pub(crate) fn release(e: &mut Engine, ctx: &Ctx, i: DeviceRef) -> Result<Done, CommandError> {
    entry(e, &i.device)?;
    match e.leases.get(&i.device) {
        None => return Ok(Done::query(out(&LeaseOut { holder: None }))),
        Some(h) if *h != ctx.actor && ctx.actor != Actor::User => {
            return Err(err(ErrorCode::Busy, format!("{} holds this lease, not you.", who(h))));
        }
        _ => {}
    }
    need_free(e, &i.device)?;
    e.leases.remove(&i.device);
    e.emit(Event::LeaseChanged { device: i.device.clone(), holder: None });
    Ok(Done::edit(
        out(&LeaseOut { holder: None }),
        inv("lease.take", &i),
        format!("released the lease of {}", i.device),
    ))
}
