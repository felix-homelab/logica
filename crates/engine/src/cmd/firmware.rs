//! Updating the firmware of a device that waits for it (ADR 0016).
//!
//! Only the person in the app may: the engine refuses agents and the command line, whatever the
//! client. The driver decides what a file is and what has to be written
//! (`logica_device::FirmwareUpdate`); the engine checks who asks, holds the lease, reads the file
//! and passes the progress on as `firmware.progress` events.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use logica_device::FirmwareUpdate;

use crate::contract::{Actor, CommandError, ErrorCode, Event};
use crate::engine::{Ctx, Done, Engine, err};

use super::devices::{asked_later, entry_to_use, need_free, use_lease, who};
use super::out;

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FirmwareIn {
    /// A device id from device.list.
    pub device: String,
    /// The firmware file: a path on the machine running the engine.
    pub path: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FirmwareUpdateIn {
    /// A device id from device.list.
    pub device: String,
    /// The firmware file: a path on the machine running the engine.
    pub path: String,
    /// The person ticked what firmware.inspect gave as `confirm`. A file that needs it is refused
    /// without.
    #[serde(default)]
    pub confirmed: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct FirmwareUpdateOut {
    /// What was done, as a sentence.
    pub summary: String,
}

/// A device opened for an update, with the file and the device's model for messages.
struct Opened {
    target: Box<dyn FirmwareUpdate>,
    file: Vec<u8>,
    model: String,
}

fn open(e: &mut Engine, ctx: &Ctx, device: &str, path: &str) -> Result<Opened, CommandError> {
    if ctx.actor != Actor::User {
        return Err(err(
            ErrorCode::NotAllowed,
            format!(
                "Only the person in the app can update an analyser's firmware; {} cannot.",
                who(&ctx.actor)
            ),
        ));
    }
    let found = entry_to_use(e, device, |info| info.problem.is_some())?;
    if let Some(why) = found.info.problem {
        let (model, later) = (&found.info.model, asked_later(e));
        return Err(err(ErrorCode::InvalidInput, format!("{model} cannot be updated. {why}{later}")));
    }
    let model = found.info.model;
    use_lease(e, device, &ctx.actor)?;
    need_free(e, device)?;
    if e.devices.contains_key(device) {
        return Err(err(
            ErrorCode::InvalidInput,
            format!(
                "{model} is connected for capturing; disconnect it first with device.disconnect, so that nothing else uses it while its firmware is written."
            ),
        ));
    }
    let unreadable = |x: std::io::Error| err(ErrorCode::Failed, format!("{path} could not be read: {x}."));
    let driver = e.catalogue.iter().find(|c| c.1.id == device).map_or(0, |c| c.0);
    let size = std::fs::metadata(path).map_err(unreadable)?.len();
    if size > e.drivers[driver].most_firmware_bytes() {
        return Err(err(
            ErrorCode::InvalidInput,
            format!(
                "{path} is {size} bytes, more than any firmware file for the {model}; choose the firmware file."
            ),
        ));
    }
    let file = std::fs::read(path).map_err(unreadable)?;
    let target = e.drivers[driver].firmware(device).map_err(|x| err(ErrorCode::Failed, x.0))?;
    Ok(Opened { target, file, model })
}

pub(crate) fn inspect(e: &mut Engine, ctx: &Ctx, i: FirmwareIn) -> Result<Done, CommandError> {
    let Opened { mut target, file, .. } = open(e, ctx, &i.device, &i.path)?;
    let plan = target.plan(&file).map_err(|x| err(ErrorCode::Failed, x.0))?;
    Ok(Done::query(out(&plan)))
}

pub(crate) fn update(e: &mut Engine, ctx: &Ctx, i: FirmwareUpdateIn) -> Result<Done, CommandError> {
    let Opened { mut target, file, model } = open(e, ctx, &i.device, &i.path)?;
    // asked about the bytes that are written, not about what was inspected before
    let needs = target.confirm(&file).map_err(|x| err(ErrorCode::Failed, x.0))?;
    if let Some(confirm) = needs.filter(|_| !i.confirmed) {
        return Err(err(
            ErrorCode::NotAllowed,
            format!(
                "{} Nothing was written: the person has to confirm this in the update dialog first.",
                confirm.warning
            ),
        ));
    }
    // one event per step and per hundredth of the way, not one per page written
    let mut last = (String::new(), u64::MAX);
    let result = target.run(&file, &mut |p| {
        let hundredth = p.done.saturating_mul(100).checked_div(p.total).unwrap_or(100);
        if last.1 != hundredth || last.0 != p.step {
            last = (p.step.clone(), hundredth);
            e.emit(Event::FirmwareProgress {
                device: i.device.clone(),
                step: p.step,
                done: p.done,
                total: p.total,
            });
        }
    });
    drop(target);
    let summary = result.map_err(|x| err(ErrorCode::Failed, x.0))?;
    // the device restarts with its new firmware: it is listed again, as what it is then, by the
    // next device.list, and nobody holds what is gone
    e.catalogue.retain(|c| c.1.id != i.device);
    if e.leases.remove(&i.device).is_some() {
        e.emit(Event::LeaseChanged { device: i.device.clone(), holder: None });
    }
    Ok(Done::never(
        out(&FirmwareUpdateOut { summary: summary.clone() }),
        format!("updated the firmware of {model}: {summary}"),
    ))
}
