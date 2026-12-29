//! An analyser whose model is not known: nothing on its board is driven, and it says why.

use super::*;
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
