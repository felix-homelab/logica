//! What a command does while a relay runs: it ends it, passes, or is refused.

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

#[test]
fn everything_else_is_refused_with_a_reply_that_says_why() {
    let commands: [Vec<u8>; 7] = [
        frame(4),
        frame(5),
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
