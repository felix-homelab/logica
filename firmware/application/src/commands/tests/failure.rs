//! The command for the record of a failure (`0xDD`).

use logica_fnirsi_dla_protocol::failure as wire;

use super::*;
use crate::failure::{Reason, State};

fn ask(commands: &mut Commands, chip: &mut Chip, command: &[u8]) -> Result<wire::Piece, u8> {
    let reply = send(commands, chip, command).unwrap();
    wire::parse_piece(&reply).map_err(|_| reply[3])
}

#[test]
fn the_numbers_are_the_hosts() {
    assert_eq!(FAILURE, wire::FAILURE);
    assert_eq!(CAN_RECORD_FAILURE, logica_fnirsi_dla_protocol::ours::CAN_RECORD_FAILURE);
    assert_eq!(wire::read(0x1F8), [MARK, FAILURE, FAILURE_READ, 0, 0xF8, 1]);
    assert_eq!(wire::forget(), [MARK, FAILURE, FAILURE_FORGET]);
    assert_eq!(wire::behave(5), [MARK, FAILURE, FAILURE_BEHAVE, 5]);
}

#[test]
fn describe_says_that_there_is_a_record_to_ask_for() {
    let (mut commands, mut chip) = firmware();
    let reply = send(&mut commands, &mut chip, &[MARK, DESCRIBE]).unwrap();
    assert_ne!(reply[12] & CAN_RECORD_FAILURE, 0);
}

#[test]
fn the_record_is_read_in_pieces_and_forgotten() {
    let (mut commands, mut chip) = firmware();
    let none = ask(&mut commands, &mut chip, &wire::read(0)).unwrap();
    assert!(!none.is_held && none.bytes == [0; wire::PIECE_BYTES]);

    chip.failures.trouble(Reason::LinkLost, 7, &State::default(), 0);
    let mut bytes = Vec::new();
    while bytes.len() < wire::RECORD_BYTES {
        let offset = u16::try_from(bytes.len()).unwrap();
        let piece = ask(&mut commands, &mut chip, &wire::read(offset)).unwrap();
        assert!(piece.is_held && piece.offset == offset);
        bytes.extend(piece.bytes);
    }
    assert_eq!(wire::parse(&bytes).unwrap().unwrap().detail, 7);
    // behind its end there is nothing
    assert!(bytes[wire::RECORD_BYTES..].iter().all(|&byte| byte == 0));

    assert!(!ask(&mut commands, &mut chip, &wire::forget()).unwrap().is_held);
    assert!(!chip.failures.is_held());
}

#[test]
fn the_behaviours_are_off_until_the_host_switches_them() {
    let (mut commands, mut chip) = firmware();
    assert_eq!(ask(&mut commands, &mut chip, &wire::read(0)).unwrap().behaviours, 0);
    assert_eq!(ask(&mut commands, &mut chip, &wire::behave(0x0A)).unwrap().behaviours, 0x0A);
    assert_eq!(ask(&mut commands, &mut chip, &wire::behave(0xC0)), Err(1), "one burst is announced");
    assert_eq!(ask(&mut commands, &mut chip, &wire::read(0)).unwrap().behaviours, 0x0A);
    assert_eq!(ask(&mut commands, &mut chip, &wire::behave(0)).unwrap().behaviours, 0);
}

#[test]
fn a_command_that_is_cut_short_or_asks_past_the_end_is_refused() {
    let (mut commands, mut chip) = firmware();
    chip.failures.trouble(Reason::LinkLost, 7, &State::default(), 0);
    for command in [
        vec![MARK, FAILURE],
        vec![MARK, FAILURE, FAILURE_BEHAVE],
        vec![MARK, FAILURE, 3],
        wire::read(512).to_vec(),
        wire::read(u16::MAX).to_vec(),
    ] {
        assert_eq!(ask(&mut commands, &mut chip, &command), Err(1), "{command:02x?}");
    }
    assert!(chip.failures.is_held());
    // without an offset it is read from its start
    assert_eq!(ask(&mut commands, &mut chip, &[MARK, FAILURE, FAILURE_READ]).unwrap().offset, 0);
}

/// The commands wait for the relay's end like the others; endpoint 0 gives the record meanwhile.
#[test]
fn while_a_relay_runs_it_is_refused() {
    for command in [&wire::read(0)[..], &wire::forget(), &wire::behave(1)] {
        assert_eq!(during_relay(command), DuringRelay::Refused);
    }
}
