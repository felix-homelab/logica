//! What describe says of the design and of USB 2, and the one reload of a silent design.

use logica_fnirsi_dla_protocol::design::TAG_INTERFACE;
use logica_fnirsi_dla_protocol::packed::crc32;

use super::watch::{design_of, host_switches_an_output_on, report, with_design};
use super::*;
use crate::design::INTERFACE;
use crate::fpga::{FIRST_OFF_MS, OFF_MS};
use crate::link::{Go, Link, Seen, USB2_MS};

const STARTING: u8 = 1;
const ANSWERED: u8 = 2;
const SILENT: u8 = 3;
const OTHER_INTERFACE: u8 = 4;
const NOT_A_REPORT: u8 = 5;

/// Lets time pass in steps, as the chip's loop does.
fn pass(commands: &mut Commands, chip: &mut Chip, milliseconds: u32) {
    for _ in 0..milliseconds / 10 {
        commands.tick(chip, 10);
    }
}

fn state(commands: &mut Commands, chip: &mut Chip) -> u8 {
    let reply = send(commands, chip, &[MARK, DESCRIBE]).unwrap();
    assert_ne!(reply[12] & CAN_SAY_STATE, 0);
    reply[13]
}

/// Started, and a computer has set it up.
fn plugged_in(words: Vec<u32>) -> (Commands, Chip) {
    let (mut commands, chip) = with_design(words);
    commands.set_link(LINK_USB3);
    commands.host_set_up();
    (commands, chip)
}

fn reloads(chip: &Chip) -> usize {
    // the first "on" is the start's
    chip.supply.iter().filter(|&&step| step == Supply::Off).count()
}

/// Nothing comes back from the FPGA any more; gives the design that did.
fn silence(chip: &mut Chip) -> crate::hspi::tests::Design {
    chip.link.silent_at = Some(chip.link.count);
    chip.link.design.take().unwrap()
}

fn until_the_reload(commands: &mut Commands, chip: &mut Chip) {
    for _ in 0..1_000 {
        if reloads(chip) > 0 {
            return;
        }
        commands.tick(chip, 10);
    }
    panic!("no reload");
}

/// A report that also names this interface.
fn of_interface(number: u32) -> Vec<u32> {
    let mut words = report(|_| {});
    words.pop();
    words.extend([u32::from(TAG_INTERFACE) << 16 | 1, number]);
    words[1] += 2;
    words.push(crc32(&words));
    words
}

#[test]
fn the_numbers_are_the_hosts() {
    assert_eq!(INTERFACE, logica_fnirsi_dla_protocol::design::INTERFACE);
    assert_eq!(CAN_SAY_STATE, logica_fnirsi_dla_protocol::ours::CAN_SAY_STATE);
}

#[test]
fn a_design_that_answers_is_said_to() {
    for words in [report(|_| {}), of_interface(INTERFACE)] {
        let (mut commands, mut chip) = plugged_in(words);
        assert_eq!(state(&mut commands, &mut chip), STARTING);
        pass(&mut commands, &mut chip, 100);
        assert_eq!(state(&mut commands, &mut chip), ANSWERED);
        pass(&mut commands, &mut chip, 30_000);
        assert_eq!((state(&mut commands, &mut chip), reloads(&chip)), (ANSWERED, 0));
    }
}

#[test]
fn another_interface_and_what_is_no_report_are_said_without_a_reload() {
    for (words, want) in [(of_interface(INTERFACE + 1), OTHER_INTERFACE), (vec![0; 8], NOT_A_REPORT)] {
        let (mut commands, mut chip) = plugged_in(words);
        pass(&mut commands, &mut chip, 30_000);
        assert_eq!((state(&mut commands, &mut chip), reloads(&chip)), (want, 0));
    }
}

#[test]
fn a_silent_design_is_reloaded_once_and_then_said_to_be_silent() {
    let (mut commands, mut chip) = plugged_in(report(|_| {}));
    silence(&mut chip);
    pass(&mut commands, &mut chip, LOAD_MS - 100);
    assert_eq!((state(&mut commands, &mut chip), reloads(&chip)), (STARTING, 0), "it may still load");
    pass(&mut commands, &mut chip, 30_000);
    assert_eq!((state(&mut commands, &mut chip), reloads(&chip)), (SILENT, 1));
    let off = chip.supply.iter().position(|&step| step == Supply::Off).unwrap();
    assert!(chip.supply[off..].contains(&Supply::On), "and on again");
    assert!(chip.link.on.is_none(), "the block is left off");
    let sent = chip.link.sent.len();
    pass(&mut commands, &mut chip, 60_000);
    commands.host_set_up();
    pass(&mut commands, &mut chip, 60_000);
    assert_eq!((state(&mut commands, &mut chip), reloads(&chip)), (SILENT, 1), "it stops trying");
    assert!(chip.link.sent.len() < sent + 2 * usize::from(TRIES));
}

#[test]
fn a_design_that_answers_after_the_reload_is_fine() {
    let (mut commands, mut chip) = plugged_in(report(|_| {}));
    let design = silence(&mut chip);
    until_the_reload(&mut commands, &mut chip);
    assert_eq!(state(&mut commands, &mut chip), STARTING, "also while the supply is off");
    chip.link.design = Some(design);
    chip.link.silent_at = None;
    pass(&mut commands, &mut chip, 3_000);
    assert_eq!(state(&mut commands, &mut chip), ANSWERED);
    assert_eq!(design_of(&mut chip).lights, [1], "the new start gets its light");
}

#[test]
fn the_first_supply_waits_for_the_lines() {
    let (mut commands, mut chip) = firmware();
    commands.start_settled(&mut chip);
    commands.host_set_up();
    assert_eq!(chip.flash, [vec![0xAB]], "the flash is awake before the FPGA asks it");
    pass(&mut commands, &mut chip, FIRST_OFF_MS - 10);
    assert!(!chip.supply.contains(&Supply::On));
    assert_eq!(state(&mut commands, &mut chip), STARTING);
    pass(&mut commands, &mut chip, 10);
    assert_eq!(chip.supply.last(), Some(&Supply::On));
    pass(&mut commands, &mut chip, FIRST_OFF_MS);
    assert_eq!(chip.supply.iter().filter(|&&step| step == Supply::On).count(), 1, "once");
}

#[test]
fn a_command_before_the_first_supply_waits_out_the_rest() {
    for command in [&[MARK, HSPI, HSPI_START, 0x4B, 0x21][..], &[MARK, FPGA_SUPPLY, SUPPLY_ON]] {
        let (mut commands, mut chip) = firmware();
        commands.start_settled(&mut chip);
        pass(&mut commands, &mut chip, 1_000);
        send(&mut commands, &mut chip, command).unwrap();
        assert_eq!(chip.supply[chip.supply.len() - 2..], [Supply::Wait(FIRST_OFF_MS - 1_000), Supply::On]);
    }
}

#[test]
fn a_command_that_comes_during_the_reload_finds_the_supply_on() {
    let (mut commands, mut chip) = plugged_in(report(|_| {}));
    silence(&mut chip);
    until_the_reload(&mut commands, &mut chip);
    send(&mut commands, &mut chip, &[MARK, HSPI, HSPI_START, 0x4B, 0x21]).unwrap();
    assert!(chip.link.on.is_some(), "not refused for a supply that is off");
    assert_eq!(chip.supply[chip.supply.len() - 2..], [Supply::Wait(OFF_MS), Supply::On]);
}

#[test]
fn the_supply_is_not_touched_under_the_host() {
    // the host has the block
    let (mut commands, mut chip) = plugged_in(report(|_| {}));
    silence(&mut chip);
    send(&mut commands, &mut chip, &[MARK, HSPI, HSPI_START, 0x4B, 0x21]).unwrap();
    pass(&mut commands, &mut chip, 30_000);
    assert_eq!(reloads(&chip), 0);

    // it has taken the supply in hand: what it loads or switches stays
    let (mut commands, mut chip) = plugged_in(report(|_| {}));
    silence(&mut chip);
    send(&mut commands, &mut chip, &[MARK, FPGA_SUPPLY, SUPPLY_ON]).unwrap();
    pass(&mut commands, &mut chip, 30_000);
    assert_eq!((reloads(&chip), state(&mut commands, &mut chip)), (0, SILENT));

    send(&mut commands, &mut chip, &[MARK, FPGA_SUPPLY, SUPPLY_OFF]).unwrap();
    assert_eq!(state(&mut commands, &mut chip), 0, "no supply, nothing to say");
    send(&mut commands, &mut chip, &[MARK, FPGA_SUPPLY, SUPPLY_ON]).unwrap();
    pass(&mut commands, &mut chip, 10);
    assert_eq!(state(&mut commands, &mut chip), STARTING, "a new start is asked anew");
}

#[test]
fn a_report_the_host_asked_for_counts() {
    let (mut commands, mut chip) = with_design(report(|_| {}));
    send(&mut commands, &mut chip, &[MARK, HSPI, HSPI_START, 0x4B, 0x21]).unwrap();
    send(&mut commands, &mut chip, &[MARK, HSPI, HSPI_ASK, 20]).unwrap();
    assert_eq!(state(&mut commands, &mut chip), ANSWERED);
    send(&mut commands, &mut chip, &[MARK, HSPI, HSPI_STOP]).unwrap();
    let sent = chip.link.sent.len();
    commands.tick(&mut chip, 4_000);
    assert_eq!(chip.link.sent.len(), sent, "so the firmware does not ask for itself");
}

#[test]
fn a_design_that_has_answered_is_not_taken_for_silent_later() {
    let (mut commands, mut chip) = plugged_in(report(|_| {}));
    pass(&mut commands, &mut chip, 100);
    silence(&mut chip);
    commands.host_set_up();
    pass(&mut commands, &mut chip, 30_000);
    assert_eq!((state(&mut commands, &mut chip), reloads(&chip)), (ANSWERED, 0));
}

#[test]
fn describe_says_why_it_is_on_usb_2() {
    let why = |commands: &mut Commands, chip: &mut Chip| send(commands, chip, &[MARK, DESCRIBE]).unwrap()[14];
    let (mut commands, mut chip) = firmware();
    let (mut link, _) = Link::start(true);
    commands.follow(&mut chip, &mut link, 1);
    assert_eq!(why(&mut commands, &mut chip), 3, "told to");

    // nobody there on USB 3
    let (mut link, _) = Link::start(false);
    assert_eq!(link.turn(1_000, Seen::default()), Some(Go::Usb2));
    commands.follow(&mut chip, &mut link, 1);
    assert_eq!(why(&mut commands, &mut chip), 1);

    // somebody there, and no enumeration
    let (mut link, _) = Link::start(false);
    let seen = Seen { present: true, ..Seen::default() };
    assert_eq!(link.turn(USB2_MS, seen), Some(Go::Usb2));
    commands.follow(&mut chip, &mut link, 1);
    assert_eq!(why(&mut commands, &mut chip), 2);
    commands.set_link(LINK_USB3);
    assert_eq!(why(&mut commands, &mut chip), 0, "nothing to say on USB 3");
}

/// The guard of the outputs against a relay that runs: it ends one only after the program has
/// said nothing and taken nothing for the whole time.
#[test]
fn a_relay_that_is_read_or_spoken_to_is_never_ended_by_the_guard() {
    let (mut commands, mut chip) = plugged_in(report(|_| {}));
    pass(&mut commands, &mut chip, 100);
    host_switches_an_output_on(&mut commands, &mut chip);
    // the relay has the block
    send(&mut commands, &mut chip, &[MARK, HSPI, HSPI_START, 0x4B, 0x21]).unwrap();
    for _ in 0..100 {
        // a burst taken, or the quiet command refused: the loop calls this for both
        commands.host_heard();
        pass(&mut commands, &mut chip, HOST_SILENT_MS - 10);
        assert!(!commands.outputs_off_due());
    }
    assert_eq!(design_of(&mut chip).outputs_on, 1);
    commands.tick(&mut chip, 10);
    assert!(commands.outputs_off_due(), "a program that stopped: the loop ends the relay");
    assert_eq!(design_of(&mut chip).outputs_on, 1, "and nothing was sent under the relay yet");
    commands.tick(&mut chip, 0);
    assert_eq!(design_of(&mut chip).outputs_on, 0);
}
