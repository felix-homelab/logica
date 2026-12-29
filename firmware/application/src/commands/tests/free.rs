//! Freeing the inputs once after the start (issue #449).

use super::health::{plugged_in, reloads, silence, state};
use super::watch::{design_of, frames, report};
use super::*;
use crate::fpga::OFF_MS;
use crate::hspi::START_FRAME;

const STARTING: u8 = 1;
const ANSWERED: u8 = 2;
const SILENT: u8 = 3;
const HSPI_ON: [u8; 5] = [MARK, HSPI, HSPI_START, 0x4B, 0x21];

fn pass(commands: &mut Commands, chip: &mut Chip, milliseconds: u32) {
    for _ in 0..milliseconds / 10 {
        commands.tick(chip, 10);
    }
}

/// As the chip starts: the inputs are to be freed, and a computer has set it up.
fn started() -> (Commands, Chip) {
    let (mut commands, chip) = plugged_in(report(|_| {}));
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
    assert_eq!((reloads(&chip), state(&mut commands, &mut chip)), (1, ANSWERED), "and never again");
    assert_eq!(starts(&chip).len(), 1);
    assert_eq!(design_of(&mut chip).lights, [1], "the second start gets its light");
}

#[test]
fn without_a_computer_it_waits() {
    let (mut commands, mut chip) = super::watch::with_design(report(|_| {}));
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
    assert_eq!((reloads(&chip), state(&mut commands, &mut chip)), (2, ANSWERED));
    assert_eq!(starts(&chip).len(), 1);
}

#[test]
fn a_design_of_another_interface_is_sent_no_start() {
    let (mut commands, mut chip) = plugged_in(super::health::of_interface(crate::design::INTERFACE + 1));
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

#[test]
fn a_host_that_takes_the_fpga_first_keeps_it() {
    for command in [&HSPI_ON[..], &[MARK, FPGA_SUPPLY, SUPPLY_ON]] {
        for before in [100, FIRST_ASK_MS + HIGH_MS / 2] {
            let link = command[1] == HSPI;
            if link && before > FIRST_ASK_MS {
                continue; // the test above
            }
            let (mut commands, mut chip) = started();
            pass(&mut commands, &mut chip, before);
            let sent = starts(&chip).len();
            send(&mut commands, &mut chip, command).unwrap();
            pass(&mut commands, &mut chip, 30_000);
            assert_eq!((reloads(&chip), starts(&chip).len()), (0, sent), "{command:?} after {before} ms");
        }
    }
}
