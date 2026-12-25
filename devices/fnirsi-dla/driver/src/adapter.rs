//! The engine-facing adapter: the DLA as a `VirtualDriver` so the existing catalogue lists
//! it. The USB work stays in the driver and the transport; this only enumerates and opens.
//!
//! An analyser that waits in our own bootloader (`firmware/bootloader/`) has the same USB ID as
//! one that runs its firmware. It is listed too, as a device that cannot capture and says why,
//! and [`VirtualDriver::firmware`] opens it for an update. An analyser that runs our own
//! firmware (`firmware/application/`) captures with a capture design of ours in its FPGA, on
//! USB 3 (`capture.rs`); on USB 2 it is listed as one that cannot, and says why.

use std::sync::Arc;
use std::time::Duration;

use logica_device::{
    Device, DeviceError, DeviceInfo, FirmwarePlan, FirmwareProgress, FirmwareUpdate, Transport, UsbDriver,
    VirtualDriver,
};

use super::boot::{Bootloader, Link, UsbLink};
use super::capture::flow::{Bench, Urgent};
use super::capture::{OurAnalyser, can_capture};
use super::driver::{FnirsiDla, identity, is_real_serial, read_serial};
use super::firmware::{DlaFirmware, RunsOurs, plan_unseen};
use super::ours::Firmware;
use super::{boot_wire, find, mcu, ours_wire, package_wire, why};
use logica_device::usb::{NusbTransport, UsbDevice};

const COMMAND_OUT: u8 = 0x02;
const MCU_IN: u8 = 0x82;
const ANSWER_WITHIN: Duration = Duration::from_secs(1);

/// The FNIRSI DLA-16/32 Plus as the engine sees it.
pub struct FnirsiDlaEngineDriver;

/// What answered the version request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Runs {
    /// Our bootloader: byte 9 of the reply is 2.
    OurBootloader,
    /// Our firmware: byte 9 is 3.
    OurFirmware,
    /// FNIRSI's firmware, another bootloader, or nothing that answers.
    Other,
}

/// Reads the reply to the version request.
fn who(reply: &[u8]) -> Runs {
    if boot_wire::parse_version(reply).is_ok_and(|version| version.is_ours()) {
        Runs::OurBootloader
    } else if ours_wire::is_ours(reply) {
        Runs::OurFirmware
    } else {
        Runs::Other
    }
}

/// What runs on the analyser on `transport`: its answer to the version request the driver sends
/// anyway says so in byte 9. FNIRSI's firmware answers the same request, so a running analyser
/// is asked nothing it is not asked already.
fn what_runs(transport: &mut dyn Transport) -> Runs {
    let asked = transport
        .submit_bulk_out(COMMAND_OUT, mcu::request(mcu::VERSION, 0).to_vec())
        .and_then(|_| transport.reap(ANSWER_WITHIN));
    if !matches!(asked, Ok(Some(_))) {
        transport.cancel_all();
        return Runs::Other;
    }
    let answer = transport.submit_bulk_in(MCU_IN, mcu::REPLY_LEN).and_then(|_| transport.reap(ANSWER_WITHIN));
    match answer {
        Ok(Some(done)) => who(&done.data),
        _ => {
            transport.cancel_all();
            Runs::Other
        }
    }
}

/// The sentence for an analyser that cannot capture with our firmware when the firmware does not
/// say why itself: it is on USB 2, or it is a build that cannot relay a capture.
fn our_firmware_note(version: [u8; 3], link: u8) -> String {
    let [major, minor, patch] = version;
    if link == 3 {
        format!(
            "It runs Logica's own firmware {major}.{minor}.{patch}, an early build that cannot capture. Update its firmware to use it."
        )
    } else {
        format!(
            "It is on USB 2, and Logica's own firmware {major}.{minor}.{patch} captures on USB 3 only. Use a USB 3 port and cable, then plug the analyser in again. An early build moves to USB 3 only when told to from the bench (dla_fw usb3 stay)."
        )
    }
}

/// The analyser as the list shows it while it runs our firmware.
fn our_firmware_info(mut transport: NusbTransport) -> Option<DeviceInfo> {
    let (port, link_speed) = (transport.port_path(), transport.link_speed());
    let serial = read_serial(&mut transport);
    let firmware = Firmware::identify(UsbLink::new(transport)).ok()?;
    Some(our_firmware_listing(firmware.description(), serial, port, link_speed))
}

/// What the list says of an analyser with our firmware: one that captures on USB 3 with the
/// capture design, or one that cannot and says why.
fn our_firmware_listing(
    description: &ours_wire::Description,
    serial: Option<String>,
    port: Option<String>,
    link_speed: Option<String>,
) -> DeviceInfo {
    let version = description.version;
    let channels = description.model_name().map_or(32, |(_, channels)| u32::from(channels));
    let why = why::why_not(description);
    let captures = why.is_none()
        && can_capture(description.link, description.capabilities, description.more_capabilities);
    let serial = serial.filter(|serial| is_real_serial(serial));
    DeviceInfo {
        id: identity(serial.as_deref(), port.as_deref()),
        driver: "fnirsi-dla".to_string(),
        model: description.model_name().map_or("FNIRSI DLA-16/32 Plus", |(name, _)| name).to_string(),
        serial,
        firmware: Some(format!("Logica {}.{}.{}", version[0], version[1], version[2])),
        port,
        link_speed,
        channels: if captures { channels } else { 0 },
        // through our bootloader, which started it (ADR 0019)
        updatable: true,
        problem: None,
        // a slow port is not helped by firmware, nor is a design that is still starting
        needs_firmware: why::design_is_wrong(description)
            || (!captures && why.is_none() && description.link == 3),
        waiting: why.or_else(|| (!captures).then(|| our_firmware_note(version, description.link))),
    }
}

/// The analyser as the list shows it while it waits in our bootloader.
fn waiting_info(transport: NusbTransport) -> Option<DeviceInfo> {
    let (port, link_speed) = (transport.port_path(), transport.link_speed());
    let mut bootloader = Bootloader::identify(UsbLink::new(transport)).ok()?;
    let description = bootloader.describe().ok()?;
    // a model that cannot be read is listed as one that is not known
    let model = bootloader.model_byte().ok();
    Some(waiting_listing(&description, model, port, link_speed))
}

/// What the list says of an analyser in our bootloader, with the model byte that was read.
fn waiting_listing(
    description: &boot_wire::Description,
    model: Option<u8>,
    port: Option<String>,
    link_speed: Option<String>,
) -> DeviceInfo {
    let name = model.and_then(ours_wire::model_name).map(|(name, _)| name);
    let advice = if name.is_some() {
        "Update its firmware to use it."
    } else {
        "Logica does not know which model it is, so it writes no firmware to it."
    };
    DeviceInfo {
        id: identity(None, port.as_deref()),
        driver: "fnirsi-dla".to_string(),
        model: name.unwrap_or("FNIRSI DLA-16/32 Plus").to_string(),
        serial: None,
        firmware: None,
        port,
        link_speed,
        channels: 0,
        updatable: false,
        problem: None,
        waiting: Some(format!(
            "It waits in its bootloader and cannot capture: {}. {advice}",
            description.waiting.reason()
        )),
        needs_firmware: true,
    }
}

/// The analyser as the list shows it when it is connected but cannot be opened.
fn unopened(error: &DeviceError) -> DeviceInfo {
    let advice = if cfg!(windows) {
        "Either another program has it open (another Logica window, or FNIRSI's software): close that. Or Windows has bound another driver to it (WCH's CH375 driver matches the same USB ID): give it the WinUSB driver, for example with Zadig. Windows remembers that per USB port for an analyser without a serial number, so it can be needed again on another port."
    } else {
        "Check that this user may open the device (a udev rule on Linux) and that no other program has it open."
    };
    DeviceInfo {
        id: "usb/fnirsi-dla".to_string(),
        driver: "fnirsi-dla".to_string(),
        model: "FNIRSI DLA-16/32 Plus".to_string(),
        serial: None,
        firmware: None,
        port: None,
        link_speed: None,
        channels: 0,
        updatable: false,
        problem: Some(format!("It is connected, but Logica cannot open it: {} {advice}", error.0)),
        waiting: None,
        needs_firmware: false,
    }
}

impl FnirsiDlaEngineDriver {
    /// Opens the analyser as [`VirtualDriver::open`] does, for a program that measures its
    /// captures: with what `bench` changes about them, and it then says how their stages did.
    /// FNIRSI's firmware is opened as ever.
    pub fn open_for_bench(&self, id: &str, bench: &Bench) -> Result<Box<dyn Device>, DeviceError> {
        let mut transport =
            Self::open_transport()?.ok_or_else(|| DeviceError::new("No FNIRSI DLA is connected."))?;
        if what_runs(&mut transport) == Runs::OurFirmware {
            let (port, link_speed) = (transport.port_path(), transport.link_speed());
            let serial = read_serial(&mut transport);
            if bench.tuning.urgent != Urgent::None {
                transport = transport.with_urgent_events();
            }
            let link = UsbLink::new(transport)
                .with_reads_waiting(bench.tuning.reads_waiting)
                .counting(Arc::clone(&bench.reaps));
            let firmware = Firmware::identify(link)
                .map_err(|error| DeviceError::new(error.to_string()))?
                .with_bursts_a_read(bench.tuning.bursts_a_read);
            let info = our_firmware_listing(firmware.description(), serial, port, link_speed);
            if let Some(why) = info.waiting {
                return Err(DeviceError::new(why));
            }
            if info.id != id {
                return Err(DeviceError::new(
                    "The connected DLA is a different device; reconnect it or refresh the device list.",
                ));
            }
            return Ok(Box::new(OurAnalyser::opened(firmware, info).for_bench(bench).with_outputs()?));
        }
        let device = FnirsiDla.open(Box::new(transport))?;
        if device.info().id != id {
            return Err(DeviceError::new(
                "The connected DLA is a different device; reconnect it or refresh the device list.",
            ));
        }
        Ok(device)
    }

    fn open_transport() -> Result<Option<NusbTransport>, DeviceError> {
        find::candidates()?.first().map(UsbDevice::open).transpose()
    }

    /// Where every connected analyser is on USB.
    fn locations() -> Result<Vec<String>, DeviceError> {
        Ok(find::candidates()?.iter().map(UsbDevice::location).collect())
    }

    fn open_at(location: &str) -> Result<Option<NusbTransport>, DeviceError> {
        find::candidates()?
            .iter()
            .find(|device| device.location() == location)
            .map(UsbDevice::open)
            .transpose()
    }
}

impl VirtualDriver for FnirsiDlaEngineDriver {
    fn id(&self) -> &str {
        "fnirsi-dla"
    }

    fn name(&self) -> &str {
        "FNIRSI DLA-16/32 Plus"
    }

    fn hotplug(&self) -> bool {
        true
    }

    fn enumerate(&self) -> Vec<DeviceInfo> {
        let mut transport = match Self::open_transport() {
            Ok(Some(transport)) => transport,
            Ok(None) => return Vec::new(),
            // it is there but cannot be opened: say so instead of showing nothing
            Err(error) => return vec![unopened(&error)],
        };
        let info = match what_runs(&mut transport) {
            Runs::OurBootloader => waiting_info(transport),
            Runs::OurFirmware => our_firmware_info(transport),
            Runs::Other => FnirsiDla.probe(&mut transport).ok().flatten(),
        };
        info.into_iter().collect()
    }

    fn open(&self, id: &str) -> Result<Box<dyn Device>, DeviceError> {
        self.open_for_bench(id, &Bench::default())
    }

    fn firmware(&self, id: &str) -> Result<Box<dyn FirmwareUpdate>, DeviceError> {
        let mut transport =
            Self::open_transport()?.ok_or_else(|| DeviceError::new("No FNIRSI DLA is connected."))?;
        // the same id as the list's: the serial number where there is a real one, else the port
        let serial = read_serial(&mut transport);
        if identity(serial.as_deref(), transport.port_path().as_deref()) != id {
            return Err(DeviceError::new(
                "The connected DLA is a different device; reconnect it or refresh the device list.",
            ));
        }
        let runs = what_runs(&mut transport);
        if runs == Runs::OurBootloader {
            return Ok(Box::new(DlaUpdate::Waiting(Box::new(our_bootloader(transport)?))));
        }
        // it runs an application, FNIRSI's or ours: it is sent into the bootloader when the
        // update starts. Both take the two commands that does it with.
        let target = transport.location().to_string();
        let ours = if runs == Runs::OurFirmware {
            Firmware::identify(UsbLink::new(transport)).ok().map(|firmware| {
                let description = firmware.description();
                RunsOurs { version: description.version, model: description.model }
            })
        } else {
            None
        };
        Ok(Box::new(DlaUpdate::Running { target, ours }))
    }

    /// The largest package of ours. FNIRSI's file and a bootloader image are smaller.
    fn most_firmware_bytes(&self) -> u64 {
        package_wire::MOST_BYTES as u64
    }
}

type UsbFirmware = DlaFirmware<UsbLink<NusbTransport>>;

/// An analyser opened for an update: in our bootloader already, or still running its
/// application, which is sent into the bootloader when the update starts.
enum DlaUpdate {
    Waiting(Box<UsbFirmware>),
    Running {
        /// Where on USB it was when it was opened (`NusbTransport::location`).
        target: String,
        /// What it says of itself, when it is our firmware.
        ours: Option<RunsOurs>,
    },
}

/// Which of the connected analysers is the one that was at `target`: the one still there, or
/// the one that appeared since. A restart can move an analyser, because the bootloader runs on
/// USB 2 and an application may run on USB 3, which many computers count as another bus.
/// `others` are the analysers that were connected besides it. `None` when it is not clear, so
/// that another analyser is never taken for it.
fn pick<'a>(target: &str, others: &[String], now: &'a [String]) -> Option<&'a String> {
    if let Some(there) = now.iter().find(|at| *at == target) {
        return Some(there);
    }
    let new: Vec<&String> = now.iter().filter(|at| !others.contains(at)).collect();
    let chain = |at: &str| at.split_once('/').map(|(_, chain)| chain.to_string());
    let same: Vec<&&String> = new.iter().filter(|at| chain(at) == chain(target)).collect();
    match (same.as_slice(), new.as_slice()) {
        ([one], _) => Some(**one),
        (_, [one]) => Some(*one),
        _ => None,
    }
}

/// How long the analyser may take to come back in its bootloader after the restart.
const BACK_WITHIN: Duration = Duration::from_secs(20);
const LOOK_EVERY: Duration = Duration::from_millis(400);

/// Stores the boot selection (`0x89`: stay in the bootloader or not) and restarts (`0x90`).
/// FNIRSI's application and both bootloaders take these two commands
/// (`devices/fnirsi-dla/docs/mcu-firmware.md`).
fn select_and_restart(transport: NusbTransport, stay: bool) -> Result<(), DeviceError> {
    let mut link = UsbLink::new(transport);
    link.send(&mcu::request(boot_wire::BOOT_SELECT, u16::from(stay)))?;
    // it answers; what it answers is not needed
    let _ = link.receive(Duration::from_secs(3))?;
    link.send(&mcu::request(boot_wire::RESTART, 0))
}

fn our_bootloader(transport: NusbTransport) -> Result<UsbFirmware, DeviceError> {
    let bootloader =
        Bootloader::identify(UsbLink::new(transport)).map_err(|error| DeviceError::new(error.to_string()))?;
    Ok(DlaFirmware::new(bootloader))
}

/// Sends the running analyser into its bootloader and opens it there.
fn enter(target: &str, progress: &mut dyn FnMut(FirmwareProgress)) -> Result<UsbFirmware, DeviceError> {
    progress(FirmwareProgress {
        step: "Restarting the analyser into its bootloader".to_string(),
        done: 0,
        total: 1,
    });
    let others: Vec<String> =
        FnirsiDlaEngineDriver::locations()?.into_iter().filter(|at| at != target).collect();
    let transport = FnirsiDlaEngineDriver::open_at(target)?
        .ok_or_else(|| DeviceError::new("The analyser is no longer connected. Nothing was changed."))?;
    select_and_restart(transport, true)?;
    let started = std::time::Instant::now();
    let mut last = DeviceError::new("it did not appear on USB again.");
    while started.elapsed() < BACK_WITHIN {
        std::thread::sleep(LOOK_EVERY);
        let found = FnirsiDlaEngineDriver::locations().and_then(|now| match pick(target, &others, &now) {
            Some(at) => FnirsiDlaEngineDriver::open_at(at),
            None => Ok(None),
        });
        let mut transport = match found {
            Ok(Some(transport)) => transport,
            Ok(None) => continue,
            Err(error) => {
                last = error;
                continue;
            }
        };
        match what_runs(&mut transport) {
            Runs::OurBootloader => return our_bootloader(transport),
            // our firmware, which has not restarted yet
            Runs::OurFirmware => continue,
            Runs::Other => {}
        }
        // It answers, but not as our bootloader. Either it has not restarted yet and is still
        // the application, or it is in FNIRSI's or the open project's bootloader.
        if FnirsiDla.probe(&mut transport).ok().flatten().is_some() {
            continue;
        }
        let back = select_and_restart(transport, false);
        return Err(DeviceError::new(format!(
            "This analyser does not have Logica's bootloader, so Logica cannot update it. Nothing was written. {}",
            if back.is_ok() {
                "It was restarted into its firmware again."
            } else {
                "It could not be restarted into its firmware and waits in its own bootloader; FNIRSI's update tool brings it back."
            }
        )));
    }
    Err(DeviceError::new(format!(
        "The analyser was restarted into its bootloader, but Logica could not open it there within 20 seconds: {} Nothing was written. It waits in its bootloader now; once it is listed as waiting for firmware, \"Update firmware…\" continues from there.",
        last.0
    )))
}

impl FirmwareUpdate for DlaUpdate {
    fn plan(&mut self, file: &[u8]) -> Result<FirmwarePlan, DeviceError> {
        match self {
            Self::Waiting(firmware) => firmware.plan(file),
            Self::Running { ours, .. } => plan_unseen(file, *ours),
        }
    }

    fn run(
        &mut self,
        file: &[u8],
        progress: &mut dyn FnMut(FirmwareProgress),
    ) -> Result<String, DeviceError> {
        match self {
            Self::Waiting(firmware) => firmware.run(file, progress),
            Self::Running { target, ours } => {
                // the file is read before the analyser is touched
                plan_unseen(file, *ours)?;
                enter(target, progress)?.run_sent(file, progress)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn version_reply(state: u8, kind: u8) -> Vec<u8> {
        let mut reply = vec![0; 64];
        reply[..4].copy_from_slice(&[0x0A, 0x81, 1, state]);
        reply[9] = kind;
        reply
    }

    #[test]
    fn byte_nine_of_the_version_reply_says_what_runs() {
        assert_eq!(who(&version_reply(0x62, 2)), Runs::OurBootloader);
        assert_eq!(who(&version_reply(0x61, 3)), Runs::OurFirmware);
        // FNIRSI's firmware 1.1, as recorded: 0a 81 01 61 01 01 01 00 01 00
        assert_eq!(who(&version_reply(0x61, 0)), Runs::Other);
        assert_eq!(who(&[]), Runs::Other);
        assert_eq!(who(&[0x0A, 0x81, 1, 0x61, 0, 0, 0, 0, 0, 3]), Runs::Other, "too short to be ours");
    }

    #[test]
    fn every_kind_of_firmware_file_fits_the_limit_for_reading() {
        let room = boot_wire::APPLICATION_END - boot_wire::APPLICATION_START + boot_wire::FPGA_BYTES;
        // FNIRSI's: a header sector, the application up to a whole sector, the FPGA image
        assert!(u64::from(room + 2 * boot_wire::SECTOR_BYTES) < FnirsiDlaEngineDriver.most_firmware_bytes());
        assert_eq!(FnirsiDlaEngineDriver.most_firmware_bytes(), package_wire::MOST_BYTES as u64);
    }

    #[test]
    fn the_note_for_our_firmware_says_why_and_what_to_do() {
        let on_usb2 = our_firmware_note([0, 2, 0], 2);
        assert!(on_usb2.contains("0.2.0 captures on USB 3 only") && on_usb2.contains("Use a USB 3 port"));
        assert!(!on_usb2.contains("Update its firmware"), "that does not help on USB 2");
        assert!(our_firmware_note([0, 2, 0], 3).contains("Update its firmware"));
    }

    #[test]
    fn our_firmware_can_be_updated_and_needs_it_only_when_that_helps() {
        use ours_wire::{DesignState, Usb2Why};
        let listed = |link, design, usb2_why, capabilities| {
            let description = ours_wire::Description { design, usb2_why, capabilities, ..described(link) };
            let info = our_firmware_listing(&description, None, Some("1-2".into()), None);
            assert!(info.updatable, "{design:?}");
            (info.waiting.is_some(), info.needs_firmware)
        };
        let relays = ours_wire::CAN_RELAY;
        assert_eq!(listed(3, Some(DesignState::Answered), None, relays), (false, false), "it captures");
        assert_eq!(listed(3, Some(DesignState::Starting), None, relays), (true, false), "soon ready");
        for wrong in [DesignState::Silent, DesignState::OtherInterface, DesignState::NotAReport] {
            assert_eq!(listed(3, Some(wrong), None, relays), (true, true), "{wrong:?}");
            assert_eq!(listed(2, Some(wrong), Some(Usb2Why::NoHost), relays), (true, true), "{wrong:?}");
        }
        assert_eq!(listed(2, None, Some(Usb2Why::NoHost), relays), (true, false), "another port helps");
        assert_eq!(listed(2, None, None, relays), (true, false), "a firmware that does not say why");
        assert_eq!(listed(3, None, None, 0), (true, true), "a build that cannot relay");
    }

    fn described(link: u8) -> ours_wire::Description {
        ours_wire::Description {
            protocol: ours_wire::PROTOCOL_VERSION,
            version: [0, 2, 0],
            model: ours_wire::MODEL_DLA16,
            link,
            capabilities: ours_wire::CAN_RELAY,
            more_capabilities: ours_wire::CAN_SEND_TO_FPGA,
            fpga_supply_on: true,
            design: None,
            usb2_why: None,
        }
    }

    #[test]
    fn our_firmware_on_usb_3_is_listed_as_one_that_captures() {
        let on_usb3 = our_firmware_listing(&described(3), None, Some("1-2".into()), None);
        assert_eq!((on_usb3.channels, on_usb3.waiting.as_deref()), (16, None), "the model's channels");
        assert_eq!(on_usb3.firmware.as_deref(), Some("Logica 0.2.0"));
        let on_usb2 = our_firmware_listing(&described(2), None, Some("1-2".into()), None);
        assert_eq!(on_usb2.channels, 0);
        assert!(on_usb2.waiting.is_some_and(|why| why.contains("USB 3")));
        assert_eq!(on_usb2.id, on_usb3.id, "the same analyser on either link");
    }

    #[test]
    fn a_design_that_does_not_answer_is_not_listed_as_one_that_captures() {
        let mut silent = described(3);
        silent.design = Some(ours_wire::DesignState::Silent);
        let listed = our_firmware_listing(&silent, None, Some("1-2".into()), None);
        assert_eq!(listed.channels, 0);
        assert!(listed.waiting.is_some_and(|why| why.contains("does not answer")));
    }

    #[test]
    fn our_firmware_is_known_by_its_serial_number_on_any_port() {
        let listed = |serial: Option<&str>, port: &str| {
            our_firmware_listing(&described(3), serial.map(Into::into), Some(port.into()), None)
        };
        let here = listed(Some("0011906183"), "1-2");
        assert_eq!(here.serial.as_deref(), Some("0011906183"), "the window shows it whole");
        assert!(here.id.starts_with("usb/sn-") && !here.id.contains("1190"), "{}", here.id);
        assert_eq!(listed(Some("0011906183"), "3").id, here.id, "replugged elsewhere");
        assert_ne!(listed(Some("0011906184"), "1-2").id, here.id, "another analyser");
        for placeholder in [Some("1337"), Some("0123456789"), Some(""), None] {
            let info = listed(placeholder, "1-2");
            assert_eq!((info.serial, info.id.as_str()), (None, "usb/1-2"), "{placeholder:?}");
        }
    }

    #[test]
    fn after_a_restart_the_analyser_is_found_by_its_port_never_as_the_first_one() {
        let at = |list: &[&str]| list.iter().map(ToString::to_string).collect::<Vec<_>>();
        let others = at(&["1/1"]);
        let found = |now: &[&str]| pick("1/2", &others, &at(now)).cloned();
        assert_eq!(found(&["1/1", "1/2"]).as_deref(), Some("1/2"), "where it was");
        assert_eq!(found(&["1/1"]), None, "it is away: the other one is not taken");
        assert_eq!(found(&[]), None);
        assert_eq!(found(&["1/1", "2/2"]).as_deref(), Some("2/2"), "the same port on another bus");
        assert_eq!(found(&["1/1", "2/7"]).as_deref(), Some("2/7"), "the only one that is new");
        assert_eq!(found(&["1/1", "2/7", "2/8"]), None, "two new ones: it is not clear");
        assert_eq!(found(&["2/2", "1/1", "2/8"]).as_deref(), Some("2/2"));
    }

    #[test]
    fn an_analyser_in_the_bootloader_is_listed_by_its_model() {
        let description = boot_wire::Description {
            protocol: boot_wire::PROTOCOL_VERSION,
            waiting: boot_wire::Wait::NoRecord,
            record: None,
        };
        let listed = |model| waiting_listing(&description, model, Some("1-2".into()), None);
        for (byte, name) in [(0xFA, "FNIRSI DLA-32 Plus"), (0xFC, "FNIRSI DLA-16 Plus")] {
            let info = listed(Some(byte));
            assert_eq!(info.model, name);
            assert!(info.needs_firmware);
            assert!(info.waiting.unwrap().contains("Update its firmware"));
        }
        for unknown in [None, Some(0xFF), Some(0x00), Some(0x32)] {
            let info = listed(unknown);
            assert_eq!(info.model, "FNIRSI DLA-16/32 Plus", "{unknown:?}");
            assert!(info.waiting.unwrap().contains("does not know which model"), "{unknown:?}");
            assert_eq!((info.id.as_str(), info.channels), ("usb/1-2", 0));
        }
    }
}
