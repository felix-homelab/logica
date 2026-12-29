//! Freeing the inputs once after the start (issue #449).

use logica_fnirsi_dla_protocol::design::fast_needed;

use super::health::{plugged_in, reloads, silence, state};
use super::watch::{design_of, frames, host_switches_an_output_on, report};
use super::*;
use crate::fpga::OFF_MS;
use crate::hspi::START_FRAME;

const STARTING: u8 = 1;
const ANSWERED: u8 = 2;
/// What describe says of the release design: the host then asks it itself.
const OF_INTERFACE_2: u8 = 4;
const SILENT: u8 = 3;
const HSPI_ON: [u8; 5] = [MARK, HSPI, HSPI_START, 0x4B, 0x21];

fn pass(commands: &mut Commands, chip: &mut Chip, milliseconds: u32) {
    for _ in 0..milliseconds / 10 {
        commands.tick(chip, 10);
    }
}

/// As the chip starts: the inputs are to be freed, and a computer has set it up.
fn started() -> (Commands, Chip) {
    started_with(release_design())
}

/// The report of the design that is in the release, of interface 2 (`gateware/release.json`).
fn release_design() -> Vec<u32> {
    fast_needed(false, true).encode().unwrap()
}

fn started_with(report: Vec<u32>) -> (Commands, Chip) {
    let (mut commands, chip) = plugged_in(report);
    commands.free_the_inputs();
    (commands, chip)
}

fn starts(chip: &Chip) -> Vec<Vec<u32>> {
    frames(chip, START_FRAME)
}

#[test]
fn the_highest_threshold_is_set_and_then_the_supply_goes_off_and_on_once() {
    let (mut commands, mut chip) = started();
    pass(&mut commands, &mut chip, FIRST_ASK_MS - 100);
    assert!(chip.link.sent.is_empty(), "the FPGA still loads");
    pass(&mut commands, &mut chip, 100);
    assert_eq!(starts(&chip), [HIGHEST_THRESHOLD.to_vec()]);
    assert!(chip.link.on.is_none(), "the block is left off");
    pass(&mut commands, &mut chip, HIGH_MS - 10);
    assert_eq!((reloads(&chip), state(&mut commands, &mut chip)), (0, STARTING), "the threshold holds");
    pass(&mut commands, &mut chip, 10);
    assert_eq!((reloads(&chip), state(&mut commands, &mut chip)), (1, STARTING), "the supply is off");
    assert!(design_of(&mut chip).lights.is_empty(), "nothing else was sent to the first start");
    pass(&mut commands, &mut chip, OFF_MS);
    assert_eq!(chip.supply.last(), Some(&Supply::On));
    pass(&mut commands, &mut chip, 60_000);
    assert_eq!((reloads(&chip), state(&mut commands, &mut chip)), (1, OF_INTERFACE_2), "and never again");
    assert_eq!(starts(&chip).len(), 1);
    assert_eq!(design_of(&mut chip).lights, [1], "the second start gets its light");
}

#[test]
fn the_release_design_and_one_of_interface_1_are_both_freed() {
    assert_eq!(crate::design::NEWEST_INTERFACE, logica_fnirsi_dla_protocol::design::INTERFACE_CHANGES);
    assert_eq!(fast_needed(false, true).features.interface, Some(crate::design::NEWEST_INTERFACE));
    for (words, afterwards) in [(release_design(), OF_INTERFACE_2), (report(|_| {}), ANSWERED)] {
        let (mut commands, mut chip) = started_with(words);
        pass(&mut commands, &mut chip, 60_000);
        assert_eq!((starts(&chip).len(), reloads(&chip)), (1, 1));
        assert_eq!(state(&mut commands, &mut chip), afterwards);
    }
}

#[test]
fn without_a_computer_it_waits() {
    let (mut commands, mut chip) = super::watch::with_design(release_design());
    commands.free_the_inputs();
    pass(&mut commands, &mut chip, 20_000);
    assert!(chip.link.sent.is_empty());
    commands.host_set_up();
    pass(&mut commands, &mut chip, HIGH_MS + OFF_MS + 100);
    assert_eq!((starts(&chip).len(), reloads(&chip)), (1, 1), "however late the computer comes");
}

#[test]
fn a_silent_design_ends_as_before_and_in_no_loop() {
    let (mut commands, mut chip) = started();
    silence(&mut chip);
    pass(&mut commands, &mut chip, 60_000);
    assert_eq!((state(&mut commands, &mut chip), reloads(&chip)), (SILENT, 1), "its one reload");
    assert!(starts(&chip).is_empty());
}

#[test]
fn a_design_that_answers_only_after_its_reload_is_freed_then() {
    let (mut commands, mut chip) = started();
    let design = silence(&mut chip);
    for _ in 0..1_000 {
        if reloads(&chip) > 0 {
            break;
        }
        commands.tick(&mut chip, 10);
    }
    chip.link.design = Some(design);
    chip.link.silent_at = None;
    pass(&mut commands, &mut chip, 60_000);
    assert_eq!((reloads(&chip), state(&mut commands, &mut chip)), (2, OF_INTERFACE_2));
    assert_eq!(starts(&chip).len(), 1);
}

#[test]
fn a_design_of_another_interface_is_sent_no_start() {
    let (mut commands, mut chip) =
        plugged_in(super::health::of_interface(crate::design::NEWEST_INTERFACE + 1));
    commands.free_the_inputs();
    pass(&mut commands, &mut chip, 60_000);
    assert!(starts(&chip).is_empty());
    assert_eq!(reloads(&chip), 0);
}

#[test]
fn a_command_for_the_link_waits_until_the_inputs_are_free() {
    let (mut commands, mut chip) = started();
    pass(&mut commands, &mut chip, FIRST_ASK_MS + HIGH_MS / 2);
    send(&mut commands, &mut chip, &HSPI_ON).unwrap();
    assert!(chip.link.on.is_some());
    assert_eq!(
        chip.supply[chip.supply.len() - 4..],
        [Supply::Wait(HIGH_MS / 2), Supply::Off, Supply::Wait(OFF_MS), Supply::On]
    );
    pass(&mut commands, &mut chip, 30_000);
    assert_eq!(reloads(&chip), 1, "nothing is switched under the host");
}

/// The supply's steps from the last time it went off.
fn last_restart(chip: &Chip) -> &[Supply] {
    let off = chip.supply.iter().rposition(|&step| step == Supply::Off).unwrap();
    &chip.supply[off - 1..]
}

#[test]
fn a_host_that_has_the_link_first_keeps_it_and_the_inputs_are_freed_afterwards() {
    let (mut commands, mut chip) = started();
    pass(&mut commands, &mut chip, 100);
    send(&mut commands, &mut chip, &HSPI_ON).unwrap();
    pass(&mut commands, &mut chip, 60_000);
    assert_eq!((reloads(&chip), starts(&chip).len()), (0, 0), "a capture may run");
    send(&mut commands, &mut chip, &[MARK, HSPI, HSPI_STOP]).unwrap();
    assert_eq!(state(&mut commands, &mut chip), STARTING);
    pass(&mut commands, &mut chip, LINK_LEFT_MS - 10);
    assert!(starts(&chip).is_empty(), "the host may go on");
    send(&mut commands, &mut chip, &HSPI_ON).unwrap();
    pass(&mut commands, &mut chip, 10);
    send(&mut commands, &mut chip, &[MARK, HSPI, HSPI_STOP]).unwrap();
    pass(&mut commands, &mut chip, LINK_LEFT_MS - 10);
    assert!(starts(&chip).is_empty(), "each time anew");
    pass(&mut commands, &mut chip, 60_000);
    assert_eq!((reloads(&chip), starts(&chip).len()), (1, 1));
    assert_eq!(state(&mut commands, &mut chip), OF_INTERFACE_2);
}

#[test]
fn an_output_the_host_switched_on_is_not_cut_off() {
    let (mut commands, mut chip) = started();
    host_switches_an_output_on(&mut commands, &mut chip);
    for _ in 0..20 {
        pass(&mut commands, &mut chip, 1_000);
        send(&mut commands, &mut chip, &[MARK, DESCRIBE]).unwrap();
    }
    assert_eq!((reloads(&chip), design_of(&mut chip).outputs_on), (0, 1));
}

#[test]
fn a_host_that_takes_the_fpga_in_hand_first_finds_no_restart_of_the_firmwares() {
    for command in [&[MARK, FPGA_SUPPLY, SUPPLY_ON][..], &[MARK, FPGA_SUPPLY, SUPPLY_OFF_AND_ON]] {
        let (mut commands, mut chip) = started();
        silence(&mut chip);
        pass(&mut commands, &mut chip, 100);
        send(&mut commands, &mut chip, command).unwrap();
        let before = chip.supply.len();
        pass(&mut commands, &mut chip, 30_000);
        assert_eq!(chip.supply.len(), before, "{command:?}: what it loads next stays");
    }
}

#[test]
fn a_supply_on_during_the_high_threshold_gets_the_whole_restart() {
    let (mut commands, mut chip) = started();
    pass(&mut commands, &mut chip, FIRST_ASK_MS + HIGH_MS / 2);
    send(&mut commands, &mut chip, &[MARK, FPGA_SUPPLY, SUPPLY_ON]).unwrap();
    assert_eq!(
        last_restart(&chip),
        [Supply::Wait(HIGH_MS / 2), Supply::Off, Supply::Wait(OFF_MS), Supply::On],
        "the design does not run on with the highest threshold"
    );
}

#[test]
fn a_supply_off_by_the_host_comes_at_the_highest_threshold() {
    for how in
        [&[MARK, FPGA_SUPPLY, SUPPLY_OFF][..], &[MARK, FPGA_SUPPLY, SUPPLY_OFF_AND_ON], &[MARK, LISTEN]]
    {
        let (mut commands, mut chip) = started();
        pass(&mut commands, &mut chip, 60_000);
        // also with the host's own link still on
        send(&mut commands, &mut chip, &HSPI_ON).unwrap();
        send(&mut commands, &mut chip, how).unwrap();
        assert_eq!((starts(&chip).len(), reloads(&chip)), (2, 2), "{how:?}");
        assert_eq!(last_restart(&chip)[..2], [Supply::Wait(HIGH_MS), Supply::Off], "{how:?}");
        assert!(chip.link.on.is_none());
        pass(&mut commands, &mut chip, 30_000);
        assert_eq!((starts(&chip).len(), reloads(&chip)), (2, 2), "{how:?}: no restart besides");
    }
}

#[test]
fn a_supply_off_while_the_inputs_are_being_freed_is_the_one_restart() {
    // during the high threshold, and while the firmware has the supply off
    for into in [HIGH_MS / 2, HIGH_MS + OFF_MS / 2] {
        let (mut commands, mut chip) = started();
        pass(&mut commands, &mut chip, FIRST_ASK_MS + into);
        send(&mut commands, &mut chip, &[MARK, FPGA_SUPPLY, SUPPLY_OFF_AND_ON]).unwrap();
        assert_eq!((starts(&chip).len(), reloads(&chip)), (1, 1), "{into}");
        assert_eq!(chip.supply[chip.supply.len() - 2..], [Supply::Wait(OFF_MS), Supply::On]);
    }
}

#[test]
fn a_silent_or_strange_design_is_switched_off_without_a_start() {
    let off = [MARK, FPGA_SUPPLY, SUPPLY_OFF];
    let (mut commands, mut chip) =
        plugged_in(super::health::of_interface(crate::design::NEWEST_INTERFACE + 1));
    commands.free_the_inputs();
    send(&mut commands, &mut chip, &off).unwrap();
    assert_eq!((starts(&chip).len(), reloads(&chip)), (0, 1));

    let (mut commands, mut chip) = started();
    silence(&mut chip);
    send(&mut commands, &mut chip, &off).unwrap();
    assert_eq!((starts(&chip).len(), reloads(&chip)), (0, 1));
}
