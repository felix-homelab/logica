//! An analyser whose model is not known: nothing on its board is driven, and it says why. And one
//! whose design is made for the other model: the design loses its supply.

use logica_fnirsi_dla_protocol::design::fast_needed;

use super::watch::{frames, report};
use super::*;
use crate::hspi::START_FRAME;
use crate::hspi::tests::Design;
use crate::identity::{MODEL_DLA16, model};
use crate::link::{Link as UsbLink, Seen};

const NO_SUPPLY: u8 = 0;
const STARTING: u8 = 1;

/// As the firmware starts on a chip whose factory block holds these two bytes.
fn started(factory: [u8; 2]) -> (Commands, Chip) {
    let mut chip = Chip { link: Link::sending(256), ..Chip::default() };
    let mut commands = Commands::new(model(factory), LINK_USB2);
    commands.start(&mut chip);
    (commands, chip)
}

/// Nothing was done to the supply, the lines, the flash or the block. Waiting drives nothing.
fn is_dark(chip: &Chip) -> bool {
    let waits = chip.supply.iter().all(|step| matches!(step, Supply::Wait(_)));
    waits && chip.lines.is_empty() && chip.flash.is_empty() && chip.link.starts == 0
}

#[test]
fn only_the_two_models_get_the_supply() {
    for byte in 0..=0xFF {
        // neither 0x00 nor 0xFF counts as written, then the first byte would name the model
        let (mut commands, mut chip) = started([byte, byte]);
        let known = [MODEL_DLA32, MODEL_DLA16].contains(&byte);
        assert_eq!(chip.supply.contains(&Supply::On), known, "{byte:#04x}");
        assert_eq!(is_dark(&chip), !known, "{byte:#04x}");
        let reply = send(&mut commands, &mut chip, &[MARK, DESCRIBE]).unwrap();
        let state = if known { STARTING } else { UNKNOWN_MODEL };
        assert_eq!((reply[8], reply[11], reply[13]), (byte, u8::from(known), state), "{byte:#04x}");
    }
}

#[test]
fn a_factory_block_that_cannot_be_read_or_was_never_written_is_no_model() {
    // what `factory_model_bytes` gives when the flash cannot be read, and an empty one
    for factory in [[0xFF, 0xFF], [0x00, 0x00], [0x00, 0xFF]] {
        let (mut commands, mut chip) = started(factory);
        assert!(is_dark(&chip), "{factory:?}");
        assert_eq!(send(&mut commands, &mut chip, &[MARK, DESCRIBE]).unwrap()[13], UNKNOWN_MODEL);
    }
}

#[test]
fn what_would_drive_the_board_is_refused_with_the_reason() {
    let (mut commands, mut chip) = started([0x00, 0x34]);
    let refused: [&[u8]; 11] = [
        &[MARK, FPGA_SUPPLY, SUPPLY_ON],
        &[MARK, FPGA_SUPPLY, SUPPLY_OFF_AND_ON],
        &[MARK, FPGA_SUPPLY],
        &[MARK, SET_LINE, 0, 9, 3],
        &[MARK, SET_LINE, 1, 0, 1],
        &[MARK, FLASH, FLASH_ID],
        &[MARK, FLASH, FLASH_SLEEP],
        &[MARK, FLASH, FLASH_WAKE],
        &[MARK, LISTEN],
        &[MARK, LOAD, 0, 0, 0, 0x10, 0, 0],
        &[MARK, LOAD],
    ];
    for command in refused {
        let reply = send(&mut commands, &mut chip, command).unwrap();
        assert_eq!(reply[..4], [MARK, command[1], 0, REFUSED_MODEL], "{command:02x?}");
        assert!(commands.take_load().is_none(), "{command:02x?}");
        assert!(is_dark(&chip), "{command:02x?}");
    }
    // the link to the FPGA is refused as it is without a supply
    let reply = send(&mut commands, &mut chip, &[MARK, HSPI, HSPI_START, 0x4B, 0x21]).unwrap();
    assert_eq!((reply[2], reply[3]), (0, REFUSED_SUPPLY_OFF));
    assert!(is_dark(&chip));
}

#[test]
fn switching_the_supply_off_is_taken_as_it_is_off() {
    let (mut commands, mut chip) = started([0x00, 0x34]);
    let reply = send(&mut commands, &mut chip, &[MARK, FPGA_SUPPLY, SUPPLY_OFF]).unwrap();
    assert_eq!((reply[2], reply[3]), (1, NO_SUPPLY));
    assert!(is_dark(&chip));
}

#[test]
fn no_time_and_no_host_wakes_it() {
    let (mut commands, mut chip) = started([0xFF, 0xFF]);
    let (mut link, _) = UsbLink::start(false);
    commands.set_link(LINK_USB3);
    commands.host_set_up();
    for _ in 0..6_000 {
        let _ = link.turn(10, Seen::default());
        commands.follow(&mut chip, &mut link, 10);
    }
    commands.host_left();
    commands.between_links(&mut chip);
    assert!(is_dark(&chip));
    assert_eq!(send(&mut commands, &mut chip, &[MARK, DESCRIBE]).unwrap()[13], UNKNOWN_MODEL);
}

#[test]
fn the_way_into_the_bootloader_stays_open_and_drives_nothing() {
    for command in [&[MARK, ENTER_BOOTLOADER][..], &[MARK, RESTART]] {
        let (mut commands, mut chip) = started([0xFF, 0xFF]);
        send(&mut commands, &mut chip, &[MARK, BOOT_SELECT, 1]).unwrap();
        assert!(send(&mut commands, &mut chip, command).is_none());
        assert_eq!((chip.resets, chip.reset_keep), (1, STAY_MARK));
        assert!(is_dark(&chip));
    }
}

#[test]
fn a_known_model_is_refused_nothing_for_its_model() {
    for known in [MODEL_DLA32, MODEL_DLA16] {
        let (mut commands, mut chip) = started([0x00, known]);
        let reply = send(&mut commands, &mut chip, &[MARK, FPGA_SUPPLY, SUPPLY_OFF_AND_ON]).unwrap();
        assert_eq!((reply[2], reply[3]), (1, 1), "{known:#04x}");
    }
}

const ANSWERED: u8 = 2;
const SILENT: u8 = 3;
/// What describe says of the release design for this model: the host then asks it itself.
const OF_INTERFACE_2: u8 = 4;
const OTHER_MODEL: u8 = 7;

/// An analyser of this model on USB 3 with a computer there, and a design that says it is made for
/// `made_for`, or does not say.
fn with_a_design_for(model: u8, made_for: Option<u8>) -> (Commands, Chip) {
    let (mut commands, mut chip) = started([0x00, model]);
    chip.link.words = 0;
    let report = report(|report| report.features.model = made_for);
    chip.link.design = Some(Design { report, ..Design::default() });
    commands.set_link(LINK_USB3);
    commands.host_set_up();
    (commands, chip)
}

fn pass(commands: &mut Commands, chip: &mut Chip, milliseconds: u32) {
    for _ in 0..milliseconds / 10 {
        commands.tick(chip, 10);
    }
}

fn describe(commands: &mut Commands, chip: &mut Chip) -> (u8, u8) {
    let reply = send(commands, chip, &[MARK, DESCRIBE]).unwrap();
    (reply[11], reply[13])
}

#[test]
fn the_hosts_tag_is_the_firmwares() {
    let words = report(|report| report.features.model = Some(MODEL_DLA16));
    let mut frame = [0; crate::design::MOST_WORDS];
    frame[..words.len()].copy_from_slice(&words);
    assert_eq!(crate::design::read(&frame).unwrap().model, u32::from(MODEL_DLA16));
}

#[test]
fn a_design_for_this_model_runs_and_one_without_a_model_is_a_dla_32_plus_one() {
    for (model, made_for) in
        [(MODEL_DLA32, Some(MODEL_DLA32)), (MODEL_DLA32, None), (MODEL_DLA16, Some(MODEL_DLA16))]
    {
        let (mut commands, mut chip) = with_a_design_for(model, made_for);
        pass(&mut commands, &mut chip, 10_000);
        assert_eq!(describe(&mut commands, &mut chip), (1, ANSWERED), "{model:#x} {made_for:x?}");
        assert!(!chip.supply.contains(&Supply::Off));
    }
}

#[test]
fn a_design_for_the_other_model_loses_its_supply_and_is_not_started_again() {
    for (model, made_for) in
        [(MODEL_DLA16, Some(MODEL_DLA32)), (MODEL_DLA16, None), (MODEL_DLA32, Some(MODEL_DLA16))]
    {
        let (mut commands, mut chip) = with_a_design_for(model, made_for);
        pass(&mut commands, &mut chip, 60_000);
        assert_eq!(describe(&mut commands, &mut chip), (0, OTHER_MODEL), "{model:#x} {made_for:x?}");
        let switched: Vec<Supply> =
            chip.supply.iter().filter(|step| !matches!(step, Supply::Wait(_))).copied().collect();
        assert_eq!(switched, [Supply::On, Supply::Off]);
        assert!(chip.link.on.is_none(), "the block drives nothing into it");
        // no link to it, so no capture
        let start = [MARK, HSPI, HSPI_START, hspi::CFG_RX_TOGGLE | 0x0B, 0x21];
        let reply = send(&mut commands, &mut chip, &start).unwrap();
        assert_eq!((reply[2], reply[3]), (0, REFUSED_SUPPLY_OFF));
        // told to switch it on again, it finds the same
        send(&mut commands, &mut chip, &[MARK, FPGA_SUPPLY, SUPPLY_ON]).unwrap();
        assert_eq!(describe(&mut commands, &mut chip), (1, STARTING));
        pass(&mut commands, &mut chip, 10_000);
        assert_eq!(describe(&mut commands, &mut chip), (0, OTHER_MODEL));
    }
}

/// The design in the release, of interface 2, made for `made_for`. The firmware frees the inputs,
/// as the chip's start has it do.
fn plugged_in_with_the_release_design(model: u8, made_for: Option<u8>) -> (Commands, Chip) {
    let (mut commands, mut chip) = with_a_design_for(model, made_for);
    let mut release = fast_needed(false, true);
    release.features.model = made_for;
    chip.link.design = Some(Design { report: release.encode().unwrap(), ..Design::default() });
    commands.free_the_inputs();
    (commands, chip)
}

/// What was sent to the design besides the question for its report.
fn sent(chip: &Chip) -> Vec<&(u32, Vec<u32>)> {
    chip.link.sent.iter().filter(|(user, _)| *user != crate::hspi::DESCRIBE_FRAME).collect()
}

fn times_off(chip: &Chip) -> usize {
    chip.supply.iter().filter(|&&step| step == Supply::Off).count()
}

const MISMATCHES: [(u8, Option<u8>); 3] =
    [(MODEL_DLA16, Some(MODEL_DLA32)), (MODEL_DLA16, None), (MODEL_DLA32, Some(MODEL_DLA16))];

#[test]
fn a_design_for_the_other_model_is_sent_nothing_and_goes_off_at_its_first_answer() {
    for (model, made_for) in MISMATCHES {
        let (mut commands, mut chip) = plugged_in_with_the_release_design(model, made_for);
        // it is asked first by what frees the inputs (`free.rs`)
        pass(&mut commands, &mut chip, FIRST_ASK_MS + 10);
        assert_eq!(describe(&mut commands, &mut chip), (0, OTHER_MODEL), "{model:#x} {made_for:x?}");
        pass(&mut commands, &mut chip, 60_000);
        assert_eq!(describe(&mut commands, &mut chip), (0, OTHER_MODEL));
        assert_eq!(times_off(&chip), 1, "no restart");
        assert!(sent(&chip).is_empty(), "no start, no light, no outputs: {:x?}", sent(&chip));
    }
}

#[test]
fn a_design_for_the_other_model_is_sent_no_start_when_a_command_switches_it_off() {
    for (model, made_for) in MISMATCHES {
        let (mut commands, mut chip) = plugged_in_with_the_release_design(model, made_for);
        send(&mut commands, &mut chip, &[MARK, FPGA_SUPPLY, SUPPLY_OFF]).unwrap();
        assert_eq!(times_off(&chip), 1);
        assert!(sent(&chip).is_empty(), "{model:#x} {made_for:x?}");
    }
}

#[test]
fn a_host_that_reads_the_other_models_report_first_leaves_no_restart_behind() {
    let (mut commands, mut chip) = plugged_in_with_the_release_design(MODEL_DLA16, Some(MODEL_DLA32));
    send(&mut commands, &mut chip, &[MARK, HSPI, HSPI_START, 0x4B, 0x21]).unwrap();
    send(&mut commands, &mut chip, &[MARK, HSPI, HSPI_ASK, 30]).unwrap();
    pass(&mut commands, &mut chip, 10_000);
    assert_eq!(times_off(&chip), 0, "the host has the block");
    send(&mut commands, &mut chip, &[MARK, HSPI, HSPI_STOP]).unwrap();
    pass(&mut commands, &mut chip, 10);
    assert_eq!(describe(&mut commands, &mut chip), (0, OTHER_MODEL), "at once, not when it is asked");
    pass(&mut commands, &mut chip, 60_000);
    assert_eq!(times_off(&chip), 1);
    assert!(frames(&chip, START_FRAME).is_empty());
}

#[test]
fn the_release_design_for_this_model_still_gets_its_restart() {
    for (model, made_for) in
        [(MODEL_DLA32, Some(MODEL_DLA32)), (MODEL_DLA32, None), (MODEL_DLA16, Some(MODEL_DLA16))]
    {
        let (mut commands, mut chip) = plugged_in_with_the_release_design(model, made_for);
        pass(&mut commands, &mut chip, 60_000);
        assert_eq!(frames(&chip, START_FRAME), [HIGHEST_THRESHOLD.to_vec()], "{model:#x} {made_for:x?}");
        assert_eq!(times_off(&chip), 1);
        assert_eq!(describe(&mut commands, &mut chip), (1, OF_INTERFACE_2));
    }
}

#[test]
fn an_unknown_model_is_not_woken_to_free_the_inputs() {
    let (mut commands, mut chip) = started([0xFF, 0xFF]);
    commands.set_link(LINK_USB3);
    commands.host_set_up();
    commands.free_the_inputs();
    pass(&mut commands, &mut chip, 60_000);
    send(&mut commands, &mut chip, &[MARK, FPGA_SUPPLY, SUPPLY_OFF]).unwrap();
    assert!(is_dark(&chip));
    assert_eq!(describe(&mut commands, &mut chip), (0, UNKNOWN_MODEL));
}

#[test]
fn a_host_that_reads_the_report_first_gets_it_whole_and_no_relay() {
    let (mut commands, mut chip) = with_a_design_for(MODEL_DLA16, Some(MODEL_DLA32));
    let start = [MARK, HSPI, HSPI_START, 0x4B, 0x21];
    assert_eq!(send(&mut commands, &mut chip, &start).unwrap()[2], 1);
    for _ in 0..2 {
        // it asks until two reports agree
        let reply = send(&mut commands, &mut chip, &[MARK, HSPI, HSPI_ASK, 30]).unwrap();
        assert_eq!((reply[2], reply[4]), (1, ASKED_ANSWERED));
        pass(&mut commands, &mut chip, 50);
    }
    let relay = send(&mut commands, &mut chip, &[MARK, STREAM_TEST, 4, STREAM_RELAY, 0, 0, 0, 0]).unwrap();
    assert_eq!((relay[2], relay[3]), (0, REFUSED_DESIGN));
    assert!(commands.take_stream().is_none());
    // when the host lets go of the block the supply goes
    assert_eq!(describe(&mut commands, &mut chip), (1, OTHER_MODEL));
    send(&mut commands, &mut chip, &[MARK, HSPI, HSPI_STOP]).unwrap();
    pass(&mut commands, &mut chip, 10);
    assert_eq!(describe(&mut commands, &mut chip), (0, OTHER_MODEL));
}

#[test]
fn a_design_that_was_loaded_after_it_is_judged_anew() {
    let (mut commands, mut chip) = with_a_design_for(MODEL_DLA16, Some(MODEL_DLA32));
    pass(&mut commands, &mut chip, 1_000);
    assert_eq!(describe(&mut commands, &mut chip), (0, OTHER_MODEL));
    // the chip loads one for this model over USB
    let right = report(|report| report.features.model = Some(MODEL_DLA16));
    chip.link.design = Some(Design { report: right, ..Design::default() });
    commands.load_done(&Outcome::default(), &mut [0; REPLY_BYTES]);
    chip.supply.push(Supply::On);
    pass(&mut commands, &mut chip, 1_000);
    assert_eq!(describe(&mut commands, &mut chip), (1, ANSWERED));
}

#[test]
fn a_silent_design_is_not_taken_for_the_other_models() {
    let (mut commands, mut chip) = with_a_design_for(MODEL_DLA16, None);
    chip.link.silent_at = Some(chip.link.count);
    chip.link.design = None;
    pass(&mut commands, &mut chip, 60_000);
    assert_eq!(describe(&mut commands, &mut chip), (1, SILENT));
}
