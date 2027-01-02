//! Inputs an analyser holds HIGH whatever is on their wires (issue #449): asking the device,
//! keeping what it said, and reloading its FPGA.
//!
//! The device is asked once when it is connected. A held input reads HIGH, so after a capture it
//! is asked again only when an enabled input stayed HIGH from start to end and is held by what is
//! known (or nothing is known): an input that was free at connecting stays free while the analyser
//! keeps its supply, so a steady HIGH there is the signal, and an edge or a LOW on a held input
//! says without a look that it is free.

use logica_core::capture::{Note, NoteLevel};
use logica_core::store::{CaptureStore, Level};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::devices::{
    DeviceRef, UNPLUGGED, connected_device, drop_gone, entry, labels, need_free, read_outputs, use_lease,
};
use super::{CommandError, Done, ErrorCode, err, out};
use crate::contract::Event;
use crate::engine::{Ctx, Engine};

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct HeldInputs {
    /// The channels held HIGH; a signal above about 9 V looks the same. Empty: none.
    pub held: Vec<u32>,
}

/// Tells the clients what is known of `device`'s inputs, if anything is.
pub(crate) fn say(e: &mut Engine, device: &str) {
    if let Some(held) = e.devices.get(device).and_then(|d| d.held.clone()) {
        e.emit(Event::DeviceInputs { device: device.into(), held });
    }
}

/// Takes over what the device says now, and says so when it changed.
fn keep(e: &mut Engine, device: &str, held: Option<Vec<u32>>) {
    if let Some(d) = e.devices.get_mut(device)
        && d.held != held
    {
        d.held = held;
        say(e, device);
    }
}

fn cannot_tell() -> CommandError {
    err(
        ErrorCode::InvalidInput,
        "This device cannot tell whether it holds inputs HIGH; only an analyser with Logica's DLA firmware can.",
    )
}

fn cannot_reload() -> CommandError {
    err(
        ErrorCode::InvalidInput,
        "Logica cannot reload this device's FPGA; only an analyser with Logica's DLA firmware can be reloaded. Unplug it and plug it in again instead.",
    )
}

/// Checks that the actor may use the device now, and that no capture has it.
fn ready(e: &mut Engine, ctx: &Ctx, device: &str) -> Result<(), CommandError> {
    entry(e, device)?;
    use_lease(e, device, &ctx.actor)?;
    need_free(e, device)?;
    connected_device(e, device).map(drop)
}

fn look(e: &mut Engine, device: &str) -> Result<Done, CommandError> {
    let d = connected_device(e, device)?;
    let looked = d.device.as_mut().map_or(Ok(None), |dev| dev.held_inputs());
    read_outputs(d);
    match looked {
        Ok(Some(held)) => {
            keep(e, device, Some(held.clone()));
            let summary = match held.len() {
                0 => format!("no input of {device} is held HIGH"),
                n => format!("{n} inputs of {device} are held HIGH"),
            };
            Ok(Done::never(out(&HeldInputs { held }), summary))
        }
        Ok(None) => Err(cannot_tell()),
        Err(why) => {
            if drop_gone(e, device) {
                return Err(err(ErrorCode::Failed, UNPLUGGED));
            }
            Err(err(
                ErrorCode::Failed,
                format!("The look for held inputs failed, so what was found before still stands. {why}"),
            ))
        }
    }
}

pub(crate) fn check(e: &mut Engine, ctx: &Ctx, i: DeviceRef) -> Result<Done, CommandError> {
    ready(e, ctx, &i.device)?;
    look(e, &i.device)
}

/// Reloads the FPGA, then looks again.
pub(crate) fn reload(e: &mut Engine, ctx: &Ctx, i: DeviceRef) -> Result<Done, CommandError> {
    ready(e, ctx, &i.device)?;
    let d = connected_device(e, &i.device)?;
    if !d.device.as_ref().is_some_and(|dev| dev.can_reload()) {
        return Err(cannot_reload());
    }
    let reloaded = d.device.as_mut().map_or(Ok(()), |dev| dev.reload_fpga());
    read_outputs(d);
    if let Err(why) = reloaded {
        if drop_gone(e, &i.device) {
            return Err(err(ErrorCode::Failed, UNPLUGGED));
        }
        return Err(err(
            ErrorCode::Failed,
            format!("The FPGA's reload failed; the inputs found held before are still listed. {why}"),
        ));
    }
    look(e, &i.device)
}

/// Whether the channel in `slot` was HIGH from the first sample kept to the last.
fn steady_high(store: &CaptureStore, slot: usize) -> bool {
    let (first, end) = (store.first_sample(), store.sample_count());
    end > first
        && matches!(store.level_at(slot, first), Ok(Level::High))
        && matches!(store.transitions_in(slot, first, end), Ok(0))
}

/// Looks again where the capture just ended gives a reason to (see the module's words).
pub(crate) fn after_capture(e: &mut Engine, capture: &str, devices: &[String]) {
    // the store's channels are the devices' configured ones, one device after the other
    // with several devices a channel's number alone does not say whose it is
    let models = devices.iter().filter_map(|id| e.devices.get(id)?.device.as_ref());
    let models: Vec<String> = models.map(|dev| dev.info().model.clone()).collect();
    let names = (models.len() > 1).then(|| labels(&models));
    let mut slot = 0;
    let mut seen = Vec::new();
    for id in devices {
        let (Some(c), Some(d)) = (e.captures.get(capture), e.devices.get(id)) else { return };
        let (steady, moved): (Vec<_>, Vec<_>) = d
            .channels()
            .iter()
            .enumerate()
            .map(|(k, &channel)| (steady_high(&c.store, slot + k), channel))
            .partition(|(high, _)| *high);
        slot += d.channels().len();
        let channels =
            |list: Vec<(bool, u32)>| list.into_iter().map(|(_, channel)| channel).collect::<Vec<_>>();
        seen.push((id.clone(), channels(steady), channels(moved)));
    }
    if e.captures.get(capture).is_none_or(|c| c.store.slots() != slot) {
        return;
    }
    for (k, (id, steady, moved)) in seen.into_iter().enumerate() {
        let Some(d) = e.devices.get_mut(&id) else { continue };
        let known = d.held.as_ref().map(|held| {
            // a LOW or an edge says that an input is free
            held.iter().copied().filter(|channel| !moved.contains(channel)).collect::<Vec<_>>()
        });
        let ask = match &known {
            Some(held) => steady.iter().any(|channel| held.contains(channel)),
            None => !steady.is_empty(),
        };
        if !ask {
            keep(e, &id, known);
        } else {
            let looked = d.device.as_mut().map(|dev| dev.held_inputs());
            read_outputs(d);
            match looked {
                Some(Ok(held)) => keep(e, &id, held),
                Some(Err(_)) if drop_gone(e, &id) => {}
                _ => keep(e, &id, known),
            }
        }
        let name = names.as_ref().and_then(|names| names.get(k));
        note(e, capture, &id, name.map(String::as_str), &steady);
    }
}

/// Says in the capture itself which of its steady HIGH channels are held, so that it stands there
/// for whoever reads it, also once it is saved.
fn note(e: &mut Engine, capture: &str, device: &str, name: Option<&str>, steady: &[u32]) {
    let Some(held) = e.devices.get(device).and_then(|d| d.held.as_ref()) else { return };
    let named: Vec<String> = steady
        .iter()
        .filter(|channel| held.contains(channel))
        .map(|channel| format!("CH{channel}"))
        .collect();
    if named.is_empty() {
        return;
    }
    let Some(c) = e.captures.get_mut(capture) else { return };
    let whose = name.map_or_else(String::new, |name| format!("{name}: "));
    c.meta.notes.push(Note {
        level: NoteLevel::Warning,
        message: format!(
            "{whose}Held HIGH: {}. The analyser reads HIGH there whatever the wire does (or the signal is above 9 V), so this is not what was on the wire. Take the wire off or set it LOW, then reload the FPGA.",
            named.join(", ")
        ),
    });
    e.changed();
}
