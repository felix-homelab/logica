//! The update from a package of ours (`devices/fnirsi-dla/docs/package.md`): what the plan says,
//! what is refused before anything is written, and a flash that sleeps. A power cut at every step
//! is in `order.rs`. The images are made up.

use logica_dla_bootloader::record::{KIND_OURS, scan};
use logica_fnirsi_dla_protocol::design::INTERFACE_CHANGES;

use super::*;
use crate::boot_wire::{FPGA_WHOLE, WATCHDOG, crc32};
use crate::package_wire::is_package;

const RUNS_WATCHED: Start = Start::Application { watchdog: true };

/// An application of ours: it says so, and its version, where the firmware does.
fn application(version: [u8; 3], salt: u8) -> Vec<u8> {
    let mut image = data(0x1234, salt);
    image[4..8].copy_from_slice(&FIRMWARE_MARK);
    image[8..11].copy_from_slice(&version);
    image[11] = 0;
    image
}

fn version(version: [u8; 3], salt: u8, fpga: &[u8]) -> Vec<u8> {
    Ours { version, ..ours(&application(version, salt), fpga) }.encode().unwrap()
}

/// `analyser` after an update with `file`, waiting again and with nothing logged.
fn after(analyser: Analyser, file: &[u8]) -> Analyser {
    let mut firmware = open(analyser);
    firmware.run(file, &mut |_| {}).unwrap();
    let mut analyser = close(firmware);
    analyser.commands = Commands::new(Wait::BootSelection);
    analyser.sim.log.clear();
    analyser.sim.fpga_log.clear();
    analyser.sim.resets = 0;
    analyser
}

fn untouched(analyser: &Analyser) {
    assert_eq!((changed(&analyser.sim.log), changed(&analyser.sim.fpga_log)), (0, 0), "nothing written");
}

fn says(plan: &FirmwarePlan, what: &str) -> bool {
    plan.notes.iter().any(|note| note.contains(what))
}

/// The plan and the update both refuse `file` with the same words, and write nothing.
fn refused(analyser: Analyser, file: &[u8], why: &str) -> Analyser {
    let mut firmware = open(analyser);
    let planned = firmware.plan(file).unwrap_err();
    assert!(planned.0.contains(why), "{} does not say: {why}", planned.0);
    assert_eq!(firmware.run(file, &mut |_| panic!("no step")).unwrap_err(), planned);
    let analyser = close(firmware);
    untouched(&analyser);
    assert_eq!(analyser.sim.resets, 0);
    analyser
}

#[test]
fn from_fnirsis_to_ours_to_ours_and_back() {
    let (first, second, vendor) = (data(0x3210, 2), data(0x3000, 3), data(0x2800, 4));
    let fnirsis = package(&data(0x2000, 5), &vendor);
    let steps = [
        (
            version([0, 1, 0], 1, &first),
            "goes from FNIRSI's firmware to Logica's firmware 0.1.0.",
            RUNS_WATCHED,
        ),
        (
            version([0, 2, 0], 6, &second),
            "goes from Logica's firmware 0.1.0 to Logica's firmware 0.2.0.",
            RUNS_WATCHED,
        ),
        (fnirsis.clone(), "goes from Logica's firmware 0.2.0 to FNIRSI's firmware.", RUNS),
    ];
    let mut analyser = after(Analyser::new(), &fnirsis);
    for (file, change, starts) in steps {
        let mut firmware = open(analyser);
        let plan = firmware.plan(&file).unwrap();
        assert!(says(&plan, change), "{:?} does not say: {change}", plan.notes);
        assert!(says(&plan, "the analyser restarts with this firmware"), "{:?}", plan.notes);
        assert!(plan.parts.iter().all(|part| !part.installed));
        analyser = after(close(firmware), &file);
        assert_eq!(decide(&mut analyser.sim), starts, "after: {change}");
    }
}

#[test]
fn a_package_is_named_and_recorded_as_ours() {
    let fpga = data(0x3210, 2);
    let mut firmware = open(Analyser::new());
    let file = version([0, 1, 0], 1, &fpga);
    let plan = firmware.plan(&file).unwrap();
    let labels: Vec<_> = plan.parts.iter().map(|part| part.label.as_deref()).collect();
    assert_eq!(labels, [Some("Logica 0.1.0"), Some("Logica 0.1.0, made up")]);
    assert!(says(&plan, "The update installs Logica's firmware 0.1.0."), "{:?}", plan.notes);
    assert!(says(&plan, "U38) reads as empty"), "{:?}", plan.notes);
    assert!(!says(&plan, "The file does not say which model"), "{:?}", plan.notes);
    assert_eq!(
        firmware.run(&file, &mut |_| {}).unwrap(),
        "wrote the FPGA image (Logica 0.1.0, made up), wrote the MCU application (Logica 0.1.0), started the firmware"
    );
    let mut sim = close(firmware).sim;
    let record = scan(&mut sim).unwrap().in_force.unwrap();
    assert_eq!((record.kind, record.flags), (KIND_OURS, FPGA_WHOLE | WATCHDOG));
}

#[test]
fn a_package_with_a_lower_version_is_said_and_installed() {
    let fpga = data(0x3000, 2);
    // as the bench images say it (ADR 0022)
    let analyser = after(Analyser::new(), &version([0, 2, 0], 1, &fpga));
    let file = version([0, 1, 0], 7, &fpga);
    let mut firmware = open(analyser);
    let plan = firmware.plan(&file).unwrap();
    assert!(
        says(
            &plan,
            "goes back from Logica's firmware 0.2.0 to Logica's firmware 0.1.0, a lower version number. That is allowed"
        ),
        "{:?}",
        plan.notes
    );
    // U38 holds the design already, and is only read
    assert_eq!((plan.parts[0].installed, plan.parts[1].installed), (false, true));
    let summary = firmware.run(&file, &mut |_| {}).unwrap();
    assert_eq!(summary, "wrote the MCU application (Logica 0.1.0), started the firmware");
    let mut analyser = close(firmware);
    assert_eq!(changed(&analyser.sim.fpga_log), 0);
    assert_eq!(decide(&mut analyser.sim), RUNS_WATCHED);
}

#[test]
fn a_package_the_analyser_holds_is_only_started() {
    let file = version([0, 1, 0], 1, &data(0x3000, 2));
    let mut firmware = open(after(Analyser::new(), &file));
    let plan = firmware.plan(&file).unwrap();
    assert!(plan.parts.iter().all(|part| part.installed));
    assert_eq!(plan.notes.len(), 1, "{:?}", plan.notes);
    assert!(says(&plan, "Nothing is written"), "{:?}", plan.notes);
    assert_eq!(firmware.run(&file, &mut |_| {}).unwrap(), "started the firmware");
    let analyser = close(firmware);
    untouched(&analyser);
    assert_eq!(analyser.sim.resets, 1);
}

#[test]
fn both_images_under_another_record_get_only_the_record() {
    let (app, fpga) = (application([0, 1, 0], 1), data(0x3000, 2));
    // installed from the bench, without the watchdog
    let mut boot = Bootloader::identify(Analyser::new()).unwrap();
    let kind = Kind::Ours { watchdog: false };
    let pair =
        Pair { application: Image::application(&app).unwrap(), fpga: Image::fpga(&fpga).unwrap(), kind };
    let held = boot.compare(&pair).unwrap();
    boot.update(&pair, &held, &mut |_| {}).unwrap();
    let mut firmware = DlaFirmware::new(boot);
    let file = ours(&app, &fpga).encode().unwrap();
    let plan = firmware.plan(&file).unwrap();
    assert!(says(&plan, "record is not the one this firmware gets"), "{:?}", plan.notes);
    assert!(says(&plan, "The version stays Logica's firmware 0.1.0."), "{:?}", plan.notes);
    let summary = firmware.run(&file, &mut |_| {}).unwrap();
    assert_eq!(summary, "recorded the firmware as installed, started the firmware");
    assert_eq!(decide(&mut close(firmware).sim), RUNS_WATCHED);
}

/// The package with another interface number, which the writer would refuse to write.
fn with_interface(file: &[u8], interface: u32) -> Vec<u8> {
    let mut file = file.to_vec();
    assert_eq!(file[46..58], [4, 0, 0, 0, 4, 0, 0, 0, 1, 0, 0, 0], "the interface's field");
    file[54..58].copy_from_slice(&interface.to_le_bytes());
    let end = file.len() - 4;
    let crc = crc32(&file[..end]);
    file[end..].copy_from_slice(&crc.to_le_bytes());
    file
}

#[test]
fn a_package_that_does_not_fit_is_refused_before_anything_is_written() {
    let (app, fpga) = (application([0, 1, 0], 1), data(0x3000, 2));
    let good = ours(&app, &fpga);
    let whole = good.encode().unwrap();
    let mut damaged = whole.clone();
    damaged[0x800] ^= 1;
    let mut longer = whole.clone();
    longer.push(0);
    let cases = [
        (
            Ours { model: 0xFC, marked_never_ran: true, ..good.clone() }.encode().unwrap(),
            "is for a FNIRSI DLA-16 Plus",
        ),
        (Ours { test: true, ..good.clone() }.encode().unwrap(), "marked as a test"),
        (Ours { bootloader_protocol: 2, ..good }.encode().unwrap(), "Update the bootloader first"),
        (with_interface(&whole, INTERFACE_CHANGES + 1), "Update Logica"),
        (damaged, "is damaged"),
        (whole[..whole.len() - 1].to_vec(), "is cut short"),
        (longer, "more bytes follow"),
    ];
    let mut analyser = after(Analyser::new(), &package(&data(0x2000, 5), &data(0x2800, 4)));
    for (file, why) in &cases {
        analyser = refused(analyser, file, why);
        assert_eq!(decide(&mut analyser.sim), RUNS, "FNIRSI's firmware still starts");
    }
    // and an analyser that does not say which model it is
    analyser.sim.put(MODEL_WORD_AT, &[0xFF; 4]);
    refused(analyser, &whole, "model byte");
}

#[test]
fn what_a_running_analyser_says_is_used_before_it_is_restarted() {
    let (app, fpga) = (application([0, 1, 0], 1), data(0x3000, 2));
    let good = ours(&app, &fpga);
    let file = good.encode().unwrap();
    let runs = |version, model| Some(RunsOurs { version, model });

    let plan = plan_unseen(&file, runs([0, 2, 0], 0xFA)).unwrap();
    assert!(
        says(&plan, "goes back from Logica's firmware 0.2.0 to Logica's firmware 0.1.0"),
        "{:?}",
        plan.notes
    );
    assert!(says(&plan, "The package is for the FNIRSI DLA-32 Plus."), "{:?}", plan.notes);
    let plan = plan_unseen(&file, None).unwrap();
    assert!(says(&plan, "The update installs Logica's firmware 0.1.0."), "{:?}", plan.notes);

    for (file, runs, why) in [
        (&file, runs([0, 1, 0], 0xFC), "this is a FNIRSI DLA-16 Plus"),
        (&file, runs([0, 1, 0], 0x32), "unknown model"),
        (&Ours { test: true, ..good }.encode().unwrap(), None, "marked as a test"),
        (&with_interface(&file, INTERFACE_CHANGES + 1), None, "Update Logica"),
    ] {
        let error = plan_unseen(file, runs).unwrap_err();
        assert!(error.0.contains(why), "{} does not say: {why}", error.0);
    }
}

/// A package without the mark at its end (tag 8), as a tool from before there was one wrote it.
fn unmarked(file: &[u8]) -> Vec<u8> {
    let end = file.len() - 4;
    assert_eq!(file[end - 8..end], [8, 0, 0, 0, 0, 0, 0, 0], "the mark's field");
    let mut file = file[..end - 8].to_vec();
    let length = u32::try_from(file.len() + 4).unwrap();
    file[12..16].copy_from_slice(&length.to_le_bytes());
    let crc = crc32(&file);
    file.extend(crc.to_le_bytes());
    file
}

#[test]
fn firmware_for_the_dla_16_plus_says_what_ran_there_and_asks_for_nothing() {
    let (app, fpga) = (application([0, 1, 0], 1), data(0x3000, 2));
    let usual = Ours { design: None, ..ours(&app, &fpga) };
    let marked = Ours { model: 0xFC, marked_never_ran: true, ..usual.clone() }.encode().unwrap();
    let said = |notes: &[String]| {
        notes.iter().any(|note| {
            note == "On a DLA-16 Plus, a trial build of Logica's firmware ran on one analyser, with another bootloader than Logica's. The package of a release has not run on that model."
        })
    };
    let mut analyser = Analyser::new();
    analyser.sim.put(MODEL_WORD_AT, &[0xFF, 0xFC, 0xFF, 0xFF]);
    let mut firmware = open(analyser);
    // with the mark, as 0.1.0 has it, and without one
    for file in [&marked, &unmarked(&marked)] {
        for plan in [firmware.plan(file).unwrap(), plan_unseen(file, None).unwrap()] {
            assert_eq!(plan.confirm, None);
            assert!(said(&plan.notes), "{:?}", plan.notes);
        }
        assert_eq!(firmware.confirm(file).unwrap(), None);
    }
    // the DLA-32 Plus's package is refused there, whatever the person confirms
    refused(close(firmware), &usual.encode().unwrap(), "this is a FNIRSI DLA-16 Plus");

    // nothing about the other model for any other file
    let fnirsis = package(&data(0x2000, 5), &data(0x2800, 4));
    for file in [usual.encode().unwrap(), fnirsis, bootloader_file(0xFCC, 3)] {
        let plan = plan_unseen(&file, None).unwrap();
        assert_eq!(plan.confirm, None);
        assert!(!said(&plan.notes), "nothing about the other model: {:?}", plan.notes);
    }
    assert!(plan_unseen(b"something else", None).is_err());
}

/// Bytes with the length and the CRC-32 of the bootloader 0.1.0: the last four are chosen for it.
fn bootloader_0_1_0() -> Vec<u8> {
    let mut bytes = data(4068, 7);
    let mut state = !0x7095_48A2_u32;
    for _ in 0..32 {
        state = if state >> 31 == 1 { ((state ^ 0xEDB8_8320) << 1) | 1 } else { state << 1 };
    }
    let last = state ^ !crc32(&bytes);
    bytes.extend(last.to_le_bytes());
    assert_eq!((bytes.len(), crc32(&bytes)), (4072, 0x7095_48A2));
    bytes
}

#[test]
fn a_bootloader_that_cannot_write_the_fpga_flash_gets_no_other_fpga_image() {
    let (first, second) = (version([0, 1, 0], 1, &data(0x3000, 2)), version([0, 2, 0], 3, &data(0x3000, 4)));
    let fnirsis = package(&data(0x2000, 5), &data(0x2800, 4));
    for file in [&second, &fnirsis] {
        let mut analyser = after(Analyser::new(), &first);
        analyser.sim.put(0, &bootloader_0_1_0());
        let mut analyser = refused(analyser, file, "Install version 0.1.1 or later of Logica's bootloader");
        assert_eq!(decide(&mut analyser.sim), RUNS_WATCHED);

        // sent here for the update, it goes back to its firmware
        analyser.sim.put(SETTINGS.start + 4, &[1]);
        let mut firmware = open(analyser);
        let error = firmware.run_sent(file, &mut |_| {}).unwrap_err();
        assert!(error.0.contains("version 0.1.0") && error.0.contains("restarted into"), "{}", error.0);
        let analyser = close(firmware);
        assert_eq!((changed(&analyser.sim.fpga_log), analyser.sim.resets), (0, 1));
    }
}

#[test]
fn a_bootloader_that_cannot_write_the_fpga_flash_still_updates_the_application() {
    let first = version([0, 1, 0], 1, &data(0x3000, 2));
    let mut analyser = after(Analyser::new(), &first);
    analyser.sim.put(0, &bootloader_0_1_0());
    let mut analyser = after(analyser, &version([0, 2, 0], 3, &data(0x3000, 2)));
    assert_eq!(changed(&analyser.sim.fpga_log), 0);
    assert_eq!(decide(&mut analyser.sim), RUNS_WATCHED);
}

#[test]
fn a_flash_that_sleeps_is_not_written_and_the_old_pair_still_starts() {
    let (first, second) = (version([0, 1, 0], 1, &data(0x3000, 2)), version([0, 2, 0], 3, &data(0x3000, 4)));
    let fnirsis = package(&data(0x2000, 5), &data(0x2800, 4));
    for file in [&second, &fnirsis, &first] {
        let mut analyser = after(Analyser::new(), &first);
        analyser.sim.fpga_asleep = true;
        let mut analyser = refused(analyser, file, "A flash that sleeps reads like that");
        assert_eq!(decide(&mut analyser.sim), RUNS_WATCHED);

        // an analyser that was sent here for the update goes back to its firmware
        analyser.sim.put(SETTINGS.start + 4, &[1]);
        let mut firmware = open(analyser);
        let error = firmware.run_sent(file, &mut |_| {}).unwrap_err();
        assert!(error.0.contains("Unplug the analyser") && error.0.contains("restarted into"), "{}", error.0);
        let mut analyser = close(firmware);
        assert_eq!((analyser.sim.bytes(SETTINGS.start + 4, 1), analyser.sim.resets), (&[0][..], 1));
        assert_eq!(changed(&analyser.sim.fpga_log), 0);

        // plugged in again it is awake, and the same update goes through
        analyser.sim.restore_power();
        let mut analyser = after(analyser, file);
        assert!(matches!(decide(&mut analyser.sim), Start::Application { .. }));
    }
}

#[test]
fn a_flash_that_sleeps_with_no_record_to_say_so_stops_the_update_at_its_first_command() {
    let file = version([0, 1, 0], 1, &data(0x3000, 2));
    let mut analyser = Analyser::new();
    analyser.sim.put_fpga(0, &data(0x3000, 9));
    analyser.sim.fpga_asleep = true;
    let mut firmware = open(analyser);
    assert!(says(&firmware.plan(&file).unwrap(), "reads as empty"));
    // something was tried, so it is not sent back; it had nothing to start anyway
    let error = firmware.run_sent(&file, &mut |_| {}).unwrap_err();
    assert!(error.0.contains("refused erase") && error.0.contains("Unplug the analyser"), "{}", error.0);
    let mut analyser = close(firmware);
    assert_eq!((changed(&analyser.sim.fpga_log), changed(&analyser.sim.log)), (1, 0), "one erase, no more");
    assert_eq!(analyser.sim.resets, 0);
    analyser.sim.restore_power();
    assert_eq!(decide(&mut after(analyser, &file).sim), RUNS_WATCHED);
}

#[test]
fn an_update_that_stops_after_its_first_write_leaves_the_analyser_waiting() {
    let mut analyser = after(Analyser::new(), &package(&data(0x2000, 5), &data(0x2800, 4)));
    analyser.sim.put(SETTINGS.start + 4, &[1]);
    analyser.fault = Some((5, Fault::Refused));
    let mut firmware = open(analyser);
    let error = firmware.run_sent(&version([0, 1, 0], 1, &data(0x3000, 2)), &mut |_| {}).unwrap_err();
    assert!(!error.0.contains("restarted"), "{}", error.0);
    let mut analyser = close(firmware);
    assert_eq!(analyser.sim.resets, 0);
    analyser.sim.put(SETTINGS.start + 4, &[0]);
    assert_eq!(decide(&mut analyser.sim), Start::Wait(Wait::FpgaNotWhole));
}

#[test]
fn a_package_of_ours_is_no_plain_image_and_no_other_file() {
    let (app, fpga) = (data(0x200, 1), data(0x300, 2));
    let file = ours(&app, &fpga).encode().unwrap();
    // small enough to be a bootloader by its size
    assert!(file.len() <= BOOTLOADER_BYTES as usize && !bootloader_image(&file));
    assert!(Package::parse(&file).unwrap_err().starts_with("This is not a firmware file"));
    // the bench tool's install, fpga and the others that take an image or FNIRSI's file
    let why = Package::recognise(&file).unwrap_err();
    assert!(why.contains("not a plain image") && why.contains("Update firmware…"), "{why}");
    assert_eq!(Package::recognise(&app), Ok(None));

    // and the other way round
    let (fnirsi, bootloader) = (package(&app, &fpga), bootloader_file(0xFCC, 3));
    assert!(!is_package(&fnirsi) && !is_package(&bootloader));
    assert!(Package::parse(&fnirsi).is_ok() && bootloader_image(&bootloader));
}
