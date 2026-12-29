//! The update from a firmware file against the bootloader's own command code on its simulated
//! flashes.

use std::time::Duration;

use logica_dla_bootloader::boot::{Start, Wait, decide};
use logica_dla_bootloader::commands::Commands;
use logica_dla_bootloader::layout::{APPLICATION, SETTINGS};
use logica_dla_bootloader::sim::{Op, Sim};

use super::*;
use crate::boot::Kind;
use crate::boot_wire::{BOOT_SELECT, CHECK, COMMIT, ERASE, MODEL_WORD_AT, PROGRAM, REPLY_BYTES};
use crate::package_wire::Package as Ours;

mod bench;
mod order;
mod ours;

/// An analyser in our bootloader, on the computer.
struct Analyser {
    sim: Sim,
    commands: Commands,
    reply: Option<Vec<u8>>,
    /// How many commands that change flash still go through, and what happens to the next.
    fault: Option<(usize, Fault)>,
    /// The word with the model bytes is not answered for.
    model_unreadable: bool,
}

/// What goes wrong with a command while the analyser keeps its power.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Fault {
    /// The flash does not do it, and the bootloader says so.
    Refused,
    /// The bootloader does it, and the computer hears no more of it.
    NoReply,
}

impl Analyser {
    fn new() -> Self {
        let mut sim = Sim::new();
        sim.put(SETTINGS.start + 4, &[0]);
        // the factory block of a DLA-32 Plus
        sim.put(MODEL_WORD_AT, &[0xFF, 0xFA, 0xFF, 0xFF]);
        Self::with(sim)
    }

    fn with(sim: Sim) -> Self {
        Self {
            sim,
            commands: Commands::new(Wait::NoRecord),
            reply: None,
            fault: None,
            model_unreadable: false,
        }
    }

    /// Whether the fault strikes at this command.
    fn strikes(&mut self, command: &[u8]) -> Option<Fault> {
        if ![ERASE, PROGRAM, COMMIT, BOOT_SELECT].contains(&command[1]) {
            return None;
        }
        let (left, fault) = self.fault?;
        self.fault = left.checked_sub(1).map(|left| (left, fault));
        (left == 0).then_some(fault)
    }
}

impl Link for Analyser {
    fn gone(&mut self) -> bool {
        false
    }

    fn send(&mut self, command: &[u8]) -> Result<(), DeviceError> {
        let mut reply = [0; REPLY_BYTES];
        let fault = self.strikes(command);
        self.sim.fail_writes = fault == Some(Fault::Refused);
        let answered = self.commands.handle(&mut self.sim, command, &mut reply);
        self.sim.fail_writes = false;
        let unread =
            self.model_unreadable && command[1] == CHECK && command[4..8] == MODEL_WORD_AT.to_le_bytes();
        self.reply = (answered && !unread && fault != Some(Fault::NoReply)).then(|| reply.to_vec());
        Ok(())
    }

    fn receive(&mut self, _: Duration) -> Result<Option<Vec<u8>>, DeviceError> {
        Ok(self.reply.take())
    }
}

fn data(bytes: usize, salt: u8) -> Vec<u8> {
    (0..bytes).map(|i| u8::try_from(i * 7 % 251).unwrap() ^ salt).collect()
}

fn header_record(name: &str, offset: usize, length: usize) -> Vec<u8> {
    let mut record = vec![0; RECORD_BYTES];
    record[..name.len()].copy_from_slice(name.as_bytes());
    for (k, value) in [offset, length, offset + length - 1].into_iter().enumerate() {
        record[NAME_BYTES + 4 * k..NAME_BYTES + 4 * k + 4]
            .copy_from_slice(&u32::try_from(value).unwrap().to_le_bytes());
    }
    record
}

/// A firmware file as FNIRSI's is laid out: the header, the application at `0x1000`, the FPGA
/// image at the next 4 KiB, zeros behind it.
fn package(application: &[u8], fpga: &[u8]) -> Vec<u8> {
    let fpga_at = (HEADER_BYTES + application.len()).next_multiple_of(0x1000);
    let mut file = vec![0; fpga_at + fpga.len() + 100];
    file[..RECORD_BYTES].copy_from_slice(&header_record(
        "APP_DLA32_V1.1_260520.bin",
        HEADER_BYTES,
        application.len(),
    ));
    file[RECORD_BYTES..2 * RECORD_BYTES].copy_from_slice(&header_record(
        "FPGA_DLA32_V1.0.4_260519.bin",
        fpga_at,
        fpga.len(),
    ));
    file[HEADER_BYTES..HEADER_BYTES + application.len()].copy_from_slice(application);
    file[fpga_at..fpga_at + fpga.len()].copy_from_slice(fpga);
    file
}

/// A package of ours, version 0.1.0 for the DLA-32 Plus.
fn ours<'a>(application: &'a [u8], fpga: &'a [u8]) -> Ours<'a> {
    Ours {
        model: 0xFA,
        version: [0, 1, 0],
        bootloader_protocol: 1,
        interface: 1,
        application,
        fpga,
        design: Some("made up"),
        commit: None,
        test: false,
        marked_never_ran: false,
    }
}

fn open(analyser: Analyser) -> DlaFirmware<Analyser> {
    DlaFirmware::new(Bootloader::identify(analyser).unwrap())
}

fn close(firmware: DlaFirmware<Analyser>) -> Analyser {
    firmware.into_bootloader().into_link()
}

fn changed(log: &[Op]) -> usize {
    log.iter().filter(|op| !matches!(op, Op::Read(..))).count()
}

const RUNS: Start = Start::Application { watchdog: false };

#[test]
fn a_firmware_file_is_read_and_anything_else_refused() {
    let (application, fpga) = (data(0x1234, 1), data(0x2345, 2));
    let file = package(&application, &fpga);
    let read = Package::parse(&file).unwrap();
    assert_eq!(read.application.label, "APP_DLA32_V1.1_260520.bin");
    assert_eq!(read.application.bytes, application);
    assert_eq!(read.fpga.label, "FPGA_DLA32_V1.0.4_260519.bin");
    assert_eq!(read.fpga.bytes, fpga);

    let refused = |file: &[u8], why: &str| {
        let error = Package::parse(file).unwrap_err();
        assert!(error.starts_with("This is not a firmware file for the DLA-16/32 Plus: "), "{error}");
        assert!(error.contains(why), "{error} does not say: {why}");
    };
    refused(&file[..0x800], "too short");
    refused(&vec![0; 0x4000], "does not name the MCU application");
    refused(&vec![0xFF; 0x4000], "does not name the MCU application");
    let mut other = file.clone();
    other[..4].copy_from_slice(b"BOOT");
    refused(&other, "names \"BOOT");
    let mut swapped = file.clone();
    swapped[RECORD_BYTES..RECORD_BYTES + 4].copy_from_slice(b"APP_");
    refused(&swapped, "where the FPGA image is expected");
    // the FPGA image would end behind the file
    refused(&file[..file.len() - 200], "does not lie in the file");
    let mut wrong_end = file.clone();
    wrong_end[NAME_BYTES + 8] ^= 1;
    refused(&wrong_end, "does not lie in the file");
    let mut inside_header = file.clone();
    inside_header[NAME_BYTES..NAME_BYTES + 4].copy_from_slice(&0x800u32.to_le_bytes());
    refused(&inside_header, "does not lie in the file");
    let mut third = file.clone();
    third[2 * RECORD_BYTES] = b'X';
    refused(&third, "more than the two images");
}

#[test]
fn an_empty_analyser_gets_both_images_and_starts() {
    let (application, fpga) = (data(0x2345, 1), data(0x3210, 2));
    let file = package(&application, &fpga);
    let mut firmware = open(Analyser::new());

    let plan = firmware.plan(&file).unwrap();
    assert_eq!(
        plan.state,
        "The analyser waits in its bootloader: no application has been committed yet, so there is nothing it may start."
    );
    assert_eq!(plan.parts.len(), 2);
    assert_eq!(
        (plan.parts[0].name.as_str(), plan.parts[0].bytes, plan.parts[0].installed),
        ("MCU application", 0x2345, false)
    );
    assert_eq!(
        (plan.parts[1].name.as_str(), plan.parts[1].bytes, plan.parts[1].installed),
        ("FPGA image", 0x3210, false)
    );
    assert_eq!(plan.parts[1].label.as_deref(), Some("FPGA_DLA32_V1.0.4_260519.bin"));
    assert!(plan.notes.iter().any(|note| note.contains("must be the one for it")), "{:?}", plan.notes);
    assert!(plan.notes.iter().any(|note| note.contains("can be run again")), "{:?}", plan.notes);

    let mut steps = Vec::new();
    let summary = firmware.run(&file, &mut |progress| steps.push(progress)).unwrap();
    assert_eq!(
        summary,
        "wrote the FPGA image (FPGA_DLA32_V1.0.4_260519.bin), wrote the MCU application (APP_DLA32_V1.1_260520.bin), started the firmware"
    );
    // nothing is recorded first, because no record is in force that could start anything;
    // progress never goes back, counts both images and ends at the end
    let total = 0x2348 + 0x3210;
    assert!(steps.iter().all(|step| step.total == total));
    assert!(steps.windows(2).all(|pair| pair[0].done <= pair[1].done), "{steps:?}");
    assert_eq!(
        steps.last().map(|step| (step.step.as_str(), step.done)),
        Some(("Starting the firmware", total))
    );
    let mut texts: Vec<&str> = steps.iter().map(|step| step.step.as_str()).collect();
    texts.dedup();
    assert_eq!(
        texts,
        [
            "Writing the FPGA image",
            "Checking the FPGA image",
            "Writing the MCU application",
            "Checking the MCU application",
            "Recording the firmware as installed",
            "Starting the firmware",
        ]
    );

    let mut analyser = close(firmware);
    assert_eq!(analyser.sim.resets, 1, "the chip was restarted");
    assert_eq!(analyser.sim.bytes(APPLICATION.start, application.len()), application);
    assert_eq!(analyser.sim.fpga_bytes(0, fpga.len()), fpga);
    assert_eq!(decide(&mut analyser.sim), RUNS);
}

#[test]
fn what_the_analyser_holds_already_is_not_written_again() {
    let (application, fpga) = (data(0x1800, 1), data(0x2800, 2));
    let file = package(&application, &fpga);
    // as after the first installation of the bootloader: the FPGA image is there, the application is not
    let mut analyser = Analyser::new();
    analyser.sim.put_fpga(0, &fpga);
    let mut firmware = open(analyser);
    let plan = firmware.plan(&file).unwrap();
    assert_eq!((plan.parts[0].installed, plan.parts[1].installed), (false, true));
    assert!(
        !plan.notes.iter().any(|note| note.contains("must be the one for it")),
        "the FPGA image is not written"
    );

    let mut most = 0;
    let summary = firmware.run(&file, &mut |progress| most = progress.total).unwrap();
    assert_eq!(summary, "wrote the MCU application (APP_DLA32_V1.1_260520.bin), started the firmware");
    assert_eq!(most, 0x1800, "only the application counts");
    let mut analyser = close(firmware);
    assert_eq!(changed(&analyser.sim.fpga_log), 0, "U38 was only read");
    assert_eq!(decide(&mut analyser.sim), RUNS);

    // run again with the same file: nothing is written, it only starts
    analyser.sim.log.clear();
    analyser.commands = Commands::new(Wait::BootSelection);
    let mut firmware = open(analyser);
    let plan = firmware.plan(&file).unwrap();
    assert_eq!((plan.parts[0].installed, plan.parts[1].installed), (true, true));
    assert!(plan.notes.iter().any(|note| note.contains("Nothing is written")), "{:?}", plan.notes);
    assert_eq!(firmware.run(&file, &mut |_| {}).unwrap(), "started the firmware");
    let analyser = close(firmware);
    assert_eq!(changed(&analyser.sim.log) + changed(&analyser.sim.fpga_log), 0);
    assert_eq!(analyser.sim.resets, 2);
}

#[test]
fn an_application_nobody_committed_is_only_recorded() {
    let (application, fpga) = (data(0x1000, 1), data(0x1000, 2));
    let file = package(&application, &fpga);
    let mut analyser = Analyser::new();
    analyser.sim.put(APPLICATION.start, &application);
    analyser.sim.put_fpga(0, &fpga);
    assert_eq!(decide(&mut analyser.sim), Start::Wait(Wait::NoRecord));
    let mut firmware = open(analyser);
    let plan = firmware.plan(&file).unwrap();
    assert_eq!((plan.parts[0].installed, plan.parts[1].installed), (true, true));
    assert!(plan.notes.iter().any(|note| note.contains("no record that says so")), "{:?}", plan.notes);
    assert_eq!(
        firmware.run(&file, &mut |_| {}).unwrap(),
        "recorded the firmware as installed, started the firmware"
    );
    let mut analyser = close(firmware);
    assert!(analyser.sim.erased().is_empty(), "nothing was erased");
    assert_eq!(analyser.sim.writes().len(), 1, "one record");
    assert_eq!(decide(&mut analyser.sim), RUNS);
}

#[test]
fn a_boot_selection_that_says_stay_is_cleared_before_the_start() {
    let (application, fpga) = (data(0x1000, 1), data(0x1000, 2));
    let file = package(&application, &fpga);
    let mut analyser = Analyser::new();
    analyser.sim.put(SETTINGS.start + 4, &[1]);
    let mut firmware = open(analyser);
    firmware.run(&file, &mut |_| {}).unwrap();
    let mut analyser = close(firmware);
    assert_eq!(analyser.sim.bytes(SETTINGS.start + 4, 1), [0]);
    assert_eq!(decide(&mut analyser.sim), RUNS);
}

#[test]
fn a_file_that_is_not_firmware_changes_nothing() {
    let mut firmware = open(Analyser::new());
    for file in [&b"not firmware"[..], &vec![0x5A; 0x3000]] {
        assert!(firmware.plan(file).unwrap_err().0.starts_with("This is not a firmware file"));
        assert!(firmware.run(file, &mut |_| {}).unwrap_err().0.starts_with("This is not a firmware file"));
    }
    let mut analyser = close(firmware);
    assert_eq!(changed(&analyser.sim.log) + changed(&analyser.sim.fpga_log), 0);
    assert_eq!(analyser.sim.resets, 0);
    assert_eq!(decide(&mut analyser.sim), Start::Wait(Wait::NoRecord));
}

#[test]
fn an_update_that_fails_leaves_the_analyser_waiting_and_can_be_repeated() {
    let (application, fpga) = (data(0x2000, 1), data(0x3000, 2));
    let file = package(&application, &fpga);
    let mut analyser = Analyser::new();
    // the flash fails after a few writes, as when the cable is pulled
    analyser.sim.power = Some(20);
    let mut firmware = open(analyser);
    let error = firmware.run(&file, &mut |_| {}).unwrap_err();
    assert!(!error.0.is_empty());
    let mut analyser = close(firmware);
    assert_eq!(analyser.sim.resets, 0, "it was not started");
    analyser.sim.restore_power();
    assert!(matches!(decide(&mut analyser.sim), Start::Wait(_)));

    let mut firmware = open(analyser);
    firmware.run(&file, &mut |_| {}).unwrap();
    let mut analyser = close(firmware);
    assert_eq!(decide(&mut analyser.sim), RUNS);
}

/// A bootloader image of ours: the mark, the configuration word "not set", then code.
fn bootloader_file(bytes: usize, salt: u8) -> Vec<u8> {
    let mut image = data(bytes, salt);
    image[4..8].copy_from_slice(&BOOTLOADER_MARK);
    image[0x14..0x18].copy_from_slice(&0xF7F9_BF11u32.to_le_bytes());
    image
}

#[test]
fn a_bootloader_file_replaces_the_bootloader_and_leaves_the_firmware() {
    let (application, fpga) = (data(0x2000, 1), data(0x1000, 2));
    let old = bootloader_file(0xFCC, 3);
    let new = bootloader_file(0xFE8, 4);
    let mut analyser = Analyser::new();
    analyser.sim.put(0, &old);
    let mut firmware = open(analyser);
    firmware.run(&package(&application, &fpga), &mut |_| {}).unwrap();

    assert!(bootloader_image(&new) && !bootloader_image(&package(&application, &fpga)));
    let plan = firmware.plan(&new).unwrap();
    assert_eq!(plan.parts.len(), 1);
    assert_eq!(
        (plan.parts[0].name.as_str(), plan.parts[0].bytes, plan.parts[0].installed),
        ("Bootloader", 0xFE8, false)
    );
    assert!(plan.notes.iter().any(|note| note.contains("case open")), "{:?}", plan.notes);

    let mut steps = Vec::new();
    let summary = firmware.run(&new, &mut |progress| steps.push(progress)).unwrap();
    assert_eq!(summary, "replaced the bootloader, restarted the analyser");
    assert!(steps.windows(2).all(|pair| pair[0].done <= pair[1].done), "{steps:?}");
    let texts: Vec<&str> = steps.iter().map(|step| step.step.as_str()).collect();
    assert!(texts.contains(&"Replacing the bootloader. Keep the analyser plugged in"), "{texts:?}");
    assert_eq!(
        steps.last().map(|step| (step.step.as_str(), step.done, step.total)),
        Some(("Restarting the analyser", 0xFE8, 0xFE8))
    );

    let mut analyser = close(firmware);
    assert_eq!(analyser.sim.bytes(0, new.len()), new);
    assert_eq!(analyser.sim.bytes(APPLICATION.start, application.len()), application);
    assert_eq!(analyser.sim.resets, 2);
    assert_eq!(decide(&mut analyser.sim), RUNS, "the firmware still starts");

    // the same file again: nothing is written
    analyser.sim.log.clear();
    let mut firmware = open(analyser);
    assert!(firmware.plan(&new).unwrap().parts[0].installed);
    assert_eq!(firmware.run(&new, &mut |_| {}).unwrap(), "restarted the analyser");
    assert_eq!(changed(&close(firmware).sim.log), 0);
}

#[test]
fn a_bootloader_file_that_would_change_the_chips_settings_is_refused() {
    let old = bootloader_file(0xFCC, 3);
    let mut configured = bootloader_file(0xFE8, 4);
    configured[0x17] = 0x77;
    let mut analyser = Analyser::new();
    analyser.sim.put(0, &old);
    analyser.sim.log.clear();
    let mut firmware = open(analyser);
    let error = firmware.run(&configured, &mut |_| {}).unwrap_err();
    assert!(error.0.contains("configuration word") && error.0.contains("Nothing was written"), "{}", error.0);
    let analyser = close(firmware);
    assert_eq!(changed(&analyser.sim.log), 0);
    assert_eq!(analyser.sim.bytes(0, old.len()), old);
}

#[test]
fn an_analyser_of_no_known_model_gets_no_firmware() {
    let file = package(&data(0x1800, 1), &data(0x2800, 2));
    // erased, and a byte that is neither model
    for word in [[0xFF; 4], [0xFF, 0x32, 0xFF, 0xFF]] {
        let mut analyser = Analyser::new();
        analyser.sim.put(MODEL_WORD_AT, &word);
        // as an update leaves one it sent into the bootloader
        analyser.sim.put(SETTINGS.start + 4, &[1]);
        let mut firmware = open(analyser);
        let planned = firmware.plan(&file).unwrap_err();
        assert!(
            planned.0.contains("model byte") && planned.0.contains("writes no firmware"),
            "{}",
            planned.0
        );
        assert_eq!(firmware.run(&file, &mut |_| {}).unwrap_err(), planned);
        let analyser = close(firmware);
        assert_eq!((changed(&analyser.sim.log), changed(&analyser.sim.fpga_log)), (0, 0), "nothing written");
        assert_eq!(analyser.sim.resets, 0);
        let mut firmware = open(analyser);
        // one that was sent here for the update is not left waiting
        let refused = firmware.run_sent(&file, &mut |_| {}).unwrap_err();
        assert!(refused.0.starts_with(&planned.0), "{}", refused.0);
        assert!(refused.0.ends_with("it was restarted into its firmware again."), "{}", refused.0);
        let analyser = close(firmware);
        assert_eq!((analyser.sim.bytes(SETTINGS.start + 4, 1), analyser.sim.resets), (&[0][..], 1));
    }
}

#[test]
fn a_bootloader_file_is_for_either_model() {
    let mut analyser = Analyser::new();
    analyser.sim.put(MODEL_WORD_AT, &[0xFF; 4]);
    assert!(open(analyser).plan(&bootloader_file(0x800, 1)).is_ok());
}

#[test]
fn a_model_that_cannot_be_read_is_not_guessed() {
    let mut analyser = Analyser::new();
    analyser.model_unreadable = true;
    let error = open(analyser).model().unwrap_err();
    assert!(error.0.contains("could not read which model"), "{}", error.0);
}

#[test]
fn a_running_analysers_plan_is_read_from_the_file_alone() {
    let plan = plan_unseen(&package(&data(0x2000, 1), &data(0x1000, 2)), None).unwrap();
    assert!(plan.state.starts_with("The analyser runs its firmware."), "{}", plan.state);
    assert_eq!(
        plan.parts.iter().map(|part| part.name.as_str()).collect::<Vec<_>>(),
        ["MCU application", "FPGA image"]
    );
    assert!(plan.parts.iter().all(|part| !part.installed));
    let plan = plan_unseen(&bootloader_file(0xFE8, 4), None).unwrap();
    assert_eq!(plan.parts[0].name, "Bootloader");
    assert!(plan_unseen(b"something else", None).unwrap_err().0.starts_with("This is not a firmware file"));
}
