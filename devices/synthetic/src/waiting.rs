//! A pretend device that waits for firmware, for tests of the firmware update: the engine's
//! commands and the window's dialog run against it without hardware. It holds nothing but a
//! flag; an "update" takes a moment, reports its progress, and afterwards the device is gone
//! from the list, as a real one is while it restarts.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use logica_device::{
    Device, DeviceError, DeviceInfo, FirmwarePart, FirmwarePlan, FirmwareProgress, FirmwareUpdate,
    VirtualDriver,
};

/// What a file must start with to count as firmware for the pretend device.
pub const FIRMWARE_MARK: &[u8] = b"LOGICA-TEST-FIRMWARE";
/// A file with this after the mark fails halfway, as when the cable is pulled.
pub const FAILS: &[u8] = b" FAILS";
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

impl FirmwareUpdate for Waiting {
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

pub const OWN_FIRMWARE_ID: &str = "synthetic/own-firmware";

/// Offers one pretend DLA that runs Logica's own firmware but has no capture design, as the
/// list shows a real one in that state (`devices/fnirsi-dla/driver/src/adapter.rs`), for the
/// window's tests of the badge that says so. It cannot capture.
pub struct OwnFirmwareDriver;

impl VirtualDriver for OwnFirmwareDriver {
    fn id(&self) -> &str {
        "synthetic-own-firmware"
    }
    fn name(&self) -> &str {
        "Pretend analyser with Logica's firmware"
    }
    fn hotplug(&self) -> bool {
        true
    }
    fn enumerate(&self) -> Vec<DeviceInfo> {
        vec![DeviceInfo {
            id: OWN_FIRMWARE_ID.into(),
            driver: "fnirsi-dla".into(),
            model: "FNIRSI DLA-32 Plus".into(),
            serial: None,
            firmware: Some("Logica 0.1.0".into()),
            port: Some("1-2.3".into()),
            link_speed: None,
            channels: 0,
            updatable: false,
            problem: None,
            waiting: Some(
                "It runs Logica's own firmware 0.1.0, so its firmware needs no update. It cannot capture yet: that firmware captures on USB 3 with a capture design of Logica's in the FPGA, and this analyser has no design loaded or is on USB 2. Load a design and move it to USB 3 from the bench (dla_fw load, dla_fw usb3 stay)."
                    .into(),
            ),
        }]
    }
    fn open(&self, _: &str) -> Result<Box<dyn Device>, DeviceError> {
        Err(DeviceError::new("The pretend analyser has no capture design and cannot capture."))
    }
}
