//! A pretend device that waits for firmware, for tests of the firmware update: the engine's
//! commands and the window's dialog run against it without hardware. It holds nothing but a
//! flag; an "update" takes a moment, reports its progress, and afterwards the device is gone
//! from the list, as a real one is while it restarts.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use logica_device::{
    Device, DeviceError, DeviceInfo, FirmwareConfirm, FirmwarePart, FirmwarePlan, FirmwareProgress,
    FirmwareUpdate, VirtualDriver,
};

/// What a file must start with to count as firmware for the pretend device.
pub const FIRMWARE_MARK: &[u8] = b"LOGICA-TEST-FIRMWARE";
/// A file with this after the mark fails halfway, as when the cable is pulled.
pub const FAILS: &[u8] = b" FAILS";
/// A file with this after the mark is for a model it has never run on: the person has to confirm it.
pub const NEVER_RAN: &[u8] = b" NEVER-RAN";
pub const WAITING_ID: &str = "synthetic/waiting";

/// Offers one device that waits for firmware until it has been updated.
#[derive(Default)]
pub struct WaitingDriver {
    updated: Arc<AtomicBool>,
    /// How long one of the hundred steps of an update takes.
    step: Duration,
}

impl WaitingDriver {
    /// `step`: how long each hundredth of an update takes (zero in tests of the engine; the
    /// window's tests want to see the bar move).
    pub fn new(step: Duration) -> Self {
        Self { updated: Arc::default(), step }
    }
}

impl VirtualDriver for WaitingDriver {
    fn id(&self) -> &str {
        "synthetic-waiting"
    }
    fn name(&self) -> &str {
        "Pretend device waiting for firmware"
    }
    fn hotplug(&self) -> bool {
        true
    }
    fn enumerate(&self) -> Vec<DeviceInfo> {
        if self.updated.load(Ordering::Relaxed) {
            return Vec::new();
        }
        vec![DeviceInfo {
            id: WAITING_ID.into(),
            driver: "synthetic-waiting".into(),
            model: "Pretend analyser".into(),
            serial: None,
            firmware: None,
            port: None,
            link_speed: None,
            channels: 0,
            updatable: false,
            problem: None,
            waiting: Some(
                "It waits in its bootloader and cannot capture: no application has been committed yet. Update its firmware to use it."
                    .into(),
            ),
            needs_firmware: true,
        }]
    }
    fn open(&self, _: &str) -> Result<Box<dyn Device>, DeviceError> {
        Err(DeviceError::new("The pretend analyser waits for firmware and cannot capture."))
    }
    fn firmware(&self, _: &str) -> Result<Box<dyn FirmwareUpdate>, DeviceError> {
        Ok(Box::new(Waiting { updated: self.updated.clone(), step: self.step }))
    }
}

struct Waiting {
    updated: Arc<AtomicBool>,
    step: Duration,
}

fn body(file: &[u8]) -> Result<&[u8], DeviceError> {
    file.strip_prefix(FIRMWARE_MARK).ok_or_else(|| {
        DeviceError::new(
            "This is not a firmware file for the pretend analyser: it does not start with its mark. Choose its firmware file.",
        )
    })
}

fn never_ran(file: &[u8]) -> Result<Option<FirmwareConfirm>, DeviceError> {
    Ok(body(file)?.starts_with(NEVER_RAN).then(|| FirmwareConfirm {
        warning: "This firmware has never run on a Pretend analyser.".into(),
        tick: "I understand that this has never run on this model.".into(),
    }))
}

impl FirmwareUpdate for Waiting {
    fn confirm(&self, file: &[u8]) -> Result<Option<FirmwareConfirm>, DeviceError> {
        never_ran(file)
    }

    fn plan(&mut self, file: &[u8]) -> Result<FirmwarePlan, DeviceError> {
        body(file)?;
        Ok(FirmwarePlan {
            state: "The analyser waits in its bootloader: no application has been committed yet.".into(),
            parts: vec![
                FirmwarePart {
                    name: "MCU application".into(),
                    label: Some("APP_TEST.bin".into()),
                    bytes: file.len() as u64,
                    installed: false,
                },
                FirmwarePart {
                    name: "FPGA image".into(),
                    label: Some("FPGA_TEST.bin".into()),
                    bytes: 1000,
                    installed: true,
                },
            ],
            notes: vec![
                "If the update stops, the analyser waits in its bootloader and the update can be run again."
                    .into(),
            ],
            confirm: never_ran(file)?,
        })
    }

    fn run(
        &mut self,
        file: &[u8],
        progress: &mut dyn FnMut(FirmwareProgress),
    ) -> Result<String, DeviceError> {
        let fails = body(file)?.starts_with(FAILS);
        let total = 1000;
        for k in 1..=100u64 {
            if fails && k == 50 {
                return Err(DeviceError::new(
                    "The bootloader did not answer program (0xC2) in time. It may have restarted, or be busy.",
                ));
            }
            std::thread::sleep(self.step);
            progress(FirmwareProgress { step: "Writing the MCU application".into(), done: k * 10, total });
        }
        progress(FirmwareProgress { step: "Checking the MCU application".into(), done: total, total });
        progress(FirmwareProgress { step: "Starting the firmware".into(), done: total, total });
        self.updated.store(true, Ordering::Relaxed);
        Ok("wrote the MCU application (APP_TEST.bin), started the firmware".into())
    }
}

pub const PRETEND_DLA_ID: &str = "synthetic/dla";
/// After the mark, a file for the pretend DLA says which firmware of Logica's it holds, such as
/// `LOGICA-TEST-FIRMWARE ours 0.1.0`; without that it counts as FNIRSI's.
const OURS: &[u8] = b" ours ";

/// Offers one pretend DLA as the list shows a real one
/// (`devices/fnirsi-dla/driver/src/adapter.rs`), for the window's tests of what it says about an
/// analyser's firmware and of the firmware it offers. An update changes what it runs.
pub struct PretendDla {
    /// `runs <firmware>` (it could capture), `usb2 <firmware>`, `no-design <firmware>`, or
    /// `waits` (in its bootloader).
    state: Arc<Mutex<String>>,
    model: &'static str,
}

impl PretendDla {
    /// `state` as above; with `dla16 ` before it the pretend one is a DLA-16 Plus.
    pub fn new(state: &str) -> Self {
        let state = state.trim();
        let (model, state) = match state.strip_prefix("dla16 ") {
            Some(state) => ("FNIRSI DLA-16 Plus", state),
            None => ("FNIRSI DLA-32 Plus", state),
        };
        Self { state: Arc::new(Mutex::new(state.to_string())), model }
    }

    fn info(&self) -> DeviceInfo {
        let state = self.state.lock().unwrap_or_else(PoisonError::into_inner).clone();
        let (is, firmware) = state.split_once(' ').unwrap_or((state.as_str(), ""));
        let waiting = match is {
            "runs" => None,
            "usb2" => Some(
                "It is on USB 2, and Logica's own firmware captures on USB 3 only: no computer answered it on USB 3. Use a USB 3 port and cable, then plug the analyser in again.",
            ),
            "no-design" => Some(
                "Its FPGA design does not fit this firmware, so it cannot capture. The two have to be updated together.",
            ),
            _ => Some(
                "It waits in its bootloader and cannot capture: no application has been committed yet. Update its firmware to use it.",
            ),
        };
        DeviceInfo {
            // like a real one, it can have another id while it is in its bootloader
            id: if is == "waits" { "synthetic/dla-waiting" } else { PRETEND_DLA_ID }.into(),
            driver: "fnirsi-dla".into(),
            model: self.model.into(),
            serial: None,
            firmware: (!firmware.is_empty()).then(|| firmware.to_string()),
            port: Some("1-2.3".into()),
            link_speed: None,
            channels: if waiting.is_none() { 8 } else { 0 },
            updatable: !firmware.is_empty(),
            problem: None,
            needs_firmware: waiting.is_some() && is != "usb2",
            waiting: waiting.map(Into::into),
        }
    }
}

impl VirtualDriver for PretendDla {
    fn id(&self) -> &str {
        "synthetic-dla"
    }
    fn name(&self) -> &str {
        "Pretend DLA-32 Plus"
    }
    fn hotplug(&self) -> bool {
        true
    }
    fn enumerate(&self) -> Vec<DeviceInfo> {
        vec![self.info()]
    }
    fn open(&self, _: &str) -> Result<Box<dyn Device>, DeviceError> {
        super::SyntheticDriver.open("synthetic/mix")
    }
    fn firmware(&self, _: &str) -> Result<Box<dyn FirmwareUpdate>, DeviceError> {
        Ok(Box::new(DlaUpdate(self.state.clone())))
    }
}

struct DlaUpdate(Arc<Mutex<String>>);

/// The firmware a file for the pretend DLA holds, as the list then shows it.
fn holds(file: &[u8]) -> Result<String, DeviceError> {
    let ours = body(file)?.strip_prefix(OURS);
    Ok(ours.map_or("1.1".into(), |version| format!("Logica {}", String::from_utf8_lossy(version).trim())))
}

impl FirmwareUpdate for DlaUpdate {
    fn plan(&mut self, file: &[u8]) -> Result<FirmwarePlan, DeviceError> {
        let firmware = holds(file)?;
        let part = |name: &str, bytes| FirmwarePart {
            name: name.into(),
            label: Some(firmware.clone()),
            bytes,
            installed: false,
        };
        Ok(FirmwarePlan {
            state: "The analyser runs its firmware. To update it, Logica restarts it into its bootloader first, compares the file with what it holds, and writes only what differs.".into(),
            parts: vec![part("MCU application", 40_000), part("FPGA image", 763_724)],
            notes: vec![format!(
                "The update installs {}.",
                firmware.replacen("Logica ", "Logica's firmware ", 1)
            )],
            confirm: None,
        })
    }

    fn run(
        &mut self,
        file: &[u8],
        progress: &mut dyn FnMut(FirmwareProgress),
    ) -> Result<String, DeviceError> {
        let firmware = holds(file)?;
        if body(file)?.starts_with(FAILS) {
            *self.0.lock().unwrap_or_else(PoisonError::into_inner) = "waits".into();
            return Err(DeviceError::new("The bootloader did not answer program (0xC2) in time."));
        }
        progress(FirmwareProgress { step: "Starting the firmware".into(), done: 1, total: 1 });
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = format!("runs {firmware}");
        Ok(format!("wrote the MCU application ({firmware}), started the firmware"))
    }
}
