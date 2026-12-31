//! What a command does while a relay runs: it ends it, passes, or is refused.

use logica_fnirsi_dla_protocol::{ours, settings};

use super::watch::{design_of, report, with_design};
use super::*;

fn frame(user: u32) -> Vec<u8> {
    let mut command = vec![MARK, HSPI, HSPI_SEND, 1];
    command.extend_from_slice(&user.to_le_bytes());
    command.extend_from_slice(&[0; 4]);
    command
}

#[test]
fn what_shows_a_new_program_ends_the_relay() {
    let leave = [MARK, TRY_USB3, 1, MODE_LEAVE];
    let commands: [&[u8]; 7] = [
        &[MARK, VERSION, 0, 0],
        &[MARK, DESCRIBE],
        &[MARK, STREAM_TEST, 16, STREAM_RELAY, 0, 0, 0, 0],
        &[MARK, LOAD, 0, 0, 1, 0, 0, 0],
        &[MARK, RESTART],
        &[MARK, ENTER_BOOTLOADER],
        &leave,
    ];
    for command in commands {
        assert_eq!(during_relay(command), DuringRelay::EndsIt, "{command:?}");
    }
}

#[test]
fn the_designs_stop_passes_as_before() {
    // the free bits are 26: what is above them is not looked at
    for user in [hspi::STOP_FRAME, 0xFC00_0000 | hspi::STOP_FRAME] {
        assert_eq!(during_relay(&frame(user)), DuringRelay::Passes);
    }
    assert_eq!(during_relay(&[0x55, VERSION]), DuringRelay::Passes, "no command of this firmware");
}

/// The driver's outputs frame, in one command.
fn outputs(nonce: u16, on: bool) -> Vec<u8> {
    let mut frame = settings::Outputs { nonce, ..settings::Outputs::default() };
    if on {
        frame.outputs[1] = settings::OutputSetting { on: true, period: 10, high: 5 };
    }
    let words = frame.words().unwrap();
    let mut command = vec![MARK, HSPI, HSPI_SEND, u8::try_from(words.len()).unwrap()];
    command.extend(settings::OUTPUTS_FRAME.to_le_bytes());
    command.extend(words.iter().flat_map(|word| word.to_le_bytes()));
    command
}

#[test]
fn an_outputs_frame_passes_and_the_firmware_says_that_it_does() {
    let (mut commands, mut chip) = with_design(report(|_| {}));
    let described = send(&mut commands, &mut chip, &[MARK, DESCRIBE]).unwrap();
    assert_ne!(described[12] & ours::CAN_SET_OUTPUTS_RELAYING, 0);
    assert_eq!(CAN_SET_OUTPUTS_RELAYING, ours::CAN_SET_OUTPUTS_RELAYING);

    send(&mut commands, &mut chip, &[MARK, HSPI, HSPI_START, 0x4B, 0x21]).unwrap();
    let command = outputs(7, true);
    assert_eq!(during_relay(&command), DuringRelay::Passes);
    let reply = send(&mut commands, &mut chip, &command).unwrap();
    assert_eq!(reply[2..5], [1, 0, 1]);
    assert!(!lost_the_relay(&reply));
    assert_eq!((design_of(&mut chip).outputs_on, design_of(&mut chip).outputs_nonce), (0b0010, 7));
    // one that is no whole command is answered as ever, and nothing went wrong with the block
    let reply = send(&mut commands, &mut chip, &command[..command.len() - 1]).unwrap();
    assert_eq!(reply[2..4], [0, 1]);
    assert!(!lost_the_relay(&reply));
}

#[test]
fn an_output_switched_on_during_a_relay_goes_off_when_the_host_falls_silent() {
    let (mut commands, mut chip) = with_design(report(|_| {}));
    send(&mut commands, &mut chip, &[MARK, HSPI, HSPI_START, 0x4B, 0x21]).unwrap();
    send(&mut commands, &mut chip, &outputs(7, true)).unwrap();
    commands.tick(&mut chip, HOST_SILENT_MS - 10);
    assert!(!commands.outputs_off_due());
    // the loop looks at this before the tick that sends "off", and ends the relay first
    commands.tick(&mut chip, 10);
    commands.tick(&mut chip, 10);
    assert_eq!(design_of(&mut chip).outputs_on, 0);
}

#[test]
fn a_frame_that_does_not_go_is_told_from_the_replies_that_leave_the_relay_alone() {
    let (mut commands, mut chip) = with_design(report(|_| {}));
    send(&mut commands, &mut chip, &[MARK, HSPI, HSPI_START, 0x4B, 0x21]).unwrap();
    chip.link.deaf = true;
    for command in [outputs(7, true), outputs(8, false), frame(hspi::STOP_FRAME)] {
        let reply = send(&mut commands, &mut chip, &command).unwrap();
        assert!(lost_the_relay(&reply), "{command:?}");
    }
    let registers = send(&mut commands, &mut chip, &[MARK, HSPI, HSPI_READ]).unwrap();
    assert!(!lost_the_relay(&registers));
    let mut refused = [0; REPLY_BYTES];
    refuse_relaying(&frame(4), &mut refused);
    assert!(!lost_the_relay(&refused));
}

#[test]
fn everything_else_is_refused_with_a_reply_that_says_why() {
    let commands: [Vec<u8>; 7] = [
        frame(4),
        frame(6),
        frame(hspi::DESCRIBE_FRAME),
        vec![MARK, HSPI, HSPI_STOP],
        vec![MARK, HSPI, HSPI_ASK, 20],
        vec![MARK, FPGA_SUPPLY, 0],
        vec![MARK, TRY_USB3, 1, 0],
    ];
    for command in commands {
        assert_eq!(during_relay(&command), DuringRelay::Refused, "{command:?}");
        let mut reply = [0xFF; REPLY_BYTES];
        assert!(refuse_relaying(&command, &mut reply));
        assert_eq!(reply[..4], [MARK, command[1], 0, REFUSED_RELAYING]);
        assert!(reply[4..].iter().all(|&byte| byte == 0));
    }
}
