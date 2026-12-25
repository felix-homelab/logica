//! Asking the design for its report (`0xDC` with 10) and the relay's arming time (byte 8 of
//! `0xDB`): what the firmware sends the FPGA, what it answers, and what it refuses.

use super::*;

#[test]
fn a_relay_takes_its_arming_time_from_byte_8_when_it_is_sent() {
    let (mut commands, mut chip) = firmware();
    commands.set_link(LINK_USB3);
    send(&mut commands, &mut chip, &[MARK, FPGA_SUPPLY, 1]).unwrap();
    send(&mut commands, &mut chip, &[MARK, HSPI, HSPI_START, 0x4B, 0x21]).unwrap();
    for (extra, arm_tenths) in [(None, 0), (Some(0), 0), (Some(17), 17), (Some(u8::MAX), u8::MAX)] {
        let mut command = vec![MARK, STREAM_TEST, 4, STREAM_RELAY, 0, 0, 0, 0];
        command.extend(extra);
        assert_eq!(send(&mut commands, &mut chip, &command).unwrap()[..4], [MARK, STREAM_TEST, 1, 0]);
        let stream = commands.take_stream().unwrap();
        assert_eq!(stream, StreamTest { packets: 4, bursts: 0, relay: true, arm_tenths, order: 0 });
    }
}

/// The design's answer to a describe frame: the first words of a report.
const REPORT_HEAD: [u32; 3] = [0x4452_0100, 9, 0x0001_0002];

/// A firmware with the block on (both buffers in turn) and a design that answers the next
/// credit with [`REPORT_HEAD`] and then the send design's words.
fn asked() -> (Commands, Chip) {
    let (mut commands, mut chip) = firmware();
    send(&mut commands, &mut chip, &[MARK, FPGA_SUPPLY, 1]).unwrap();
    send(&mut commands, &mut chip, &[MARK, HSPI, HSPI_START, 0x4B, 0x21]).unwrap();
    chip.link.words = 0;
    for buffer in &mut chip.link.buffers {
        for (at, word) in REPORT_HEAD.iter().enumerate() {
            buffer[4 * at..4 * at + 4].copy_from_slice(&word.to_le_bytes());
        }
    }
    (commands, chip)
}

#[test]
fn the_design_is_sent_a_describe_frame_and_its_answer_comes_back() {
    let (mut commands, mut chip) = asked();
    let reply = send(&mut commands, &mut chip, &[MARK, HSPI, HSPI_ASK, 20]).unwrap();
    assert_eq!(reply[..8], [MARK, HSPI, 1, 0, ASKED_ANSWERED, 0, hspi::FLAG_RECEIVED, 0]);
    assert_eq!(reply[8..20], [0x00, 0x01, 0x52, 0x44, 9, 0, 0, 0, 0x02, 0, 0x01, 0]);
    assert_eq!(reply[8..], chip.link.buffers[0][..56], "56 bytes of the buffer it went to");
    assert_eq!(chip.link.sent, [(hspi::DESCRIBE_FRAME, vec![0])], "one describe frame, one word 0");
    assert_eq!(chip.link.credits, 1, "and one credit for the answer");

    // the next answer goes to the other buffer, and the reply says so
    chip.link.buffers[1][..4].copy_from_slice(&0x4452_0200u32.to_le_bytes());
    let reply = send(&mut commands, &mut chip, &[MARK, HSPI, HSPI_ASK, 20]).unwrap();
    assert_eq!(reply[4..6], [ASKED_ANSWERED, 1]);
    assert_eq!(reply[8..12], [0x00, 0x02, 0x52, 0x44]);
}

#[test]
fn a_design_that_does_not_answer_or_does_not_take_the_frame_is_said_so() {
    // a design from before the report: it takes the frame and sends nothing
    let (mut commands, mut chip) = asked();
    chip.link.silent_at = Some(0);
    let reply = send(&mut commands, &mut chip, &[MARK, HSPI, HSPI_ASK, 100]).unwrap();
    assert_eq!(reply[..5], [MARK, HSPI, 1, 0, ASKED_SILENT]);
    assert!(reply[5..].iter().all(|&byte| byte == 0), "nothing else is said");

    // a design that takes no frame: the block is switched off and on again
    let (mut commands, mut chip) = asked();
    chip.link.deaf = true;
    let starts = chip.link.starts;
    let reply = send(&mut commands, &mut chip, &[MARK, HSPI, HSPI_ASK, 1]).unwrap();
    assert_eq!(reply[..5], [MARK, HSPI, 1, 0, ASKED_NOT_TAKEN]);
    assert_eq!(chip.link.credits, 0, "no credit for a design that took nothing");
    assert_eq!(chip.link.starts, starts + 1);
    assert!(chip.link.on.is_some(), "the block is on again");
}

#[test]
fn asking_the_design_needs_the_block_on_and_a_time_to_wait() {
    let (mut commands, mut chip) = asked();
    for within in [0, hspi::MOST_WAIT_MS + 1] {
        let reply = send(&mut commands, &mut chip, &[MARK, HSPI, HSPI_ASK, within]).unwrap();
        assert_eq!(reply[..4], [MARK, HSPI, 0, 1], "{within} ms");
    }
    assert_eq!(send(&mut commands, &mut chip, &[MARK, HSPI, HSPI_ASK]).unwrap()[..4], [MARK, HSPI, 0, 1]);
    send(&mut commands, &mut chip, &[MARK, HSPI, HSPI_STOP]).unwrap();
    let reply = send(&mut commands, &mut chip, &[MARK, HSPI, HSPI_ASK, 20]).unwrap();
    assert_eq!(reply[..4], [MARK, HSPI, 0, REFUSED_HSPI_OFF]);
    assert!(chip.link.sent.is_empty(), "nothing was sent to the FPGA");
}

/// The first word of the frame a reply to [`HSPI_ASK`] brought: the send design's frames of
/// this fake count up, so it says which frame was read.
fn frame_read(reply: &Reply) -> u32 {
    u32::from_le_bytes([reply[8], reply[9], reply[10], reply[11]])
}

#[test]
fn a_design_owed_a_credit_answers_before_it_is_given_one_and_that_answer_is_read() {
    // the capture before may have ended on either buffer
    for toggle in [false, true] {
        let (mut commands, mut chip) = asked();
        chip.link.words = 4;
        chip.link.toggle = toggle;
        // the relay's credits ahead: two left over
        chip.link.owed = 2;
        for _ in 0..3 {
            let next = chip.link.count;
            let reply = send(&mut commands, &mut chip, &[MARK, HSPI, HSPI_ASK, 20]).unwrap();
            assert_eq!(reply[4], ASKED_ANSWERED, "toggle {toggle}");
            // a frame that came while the describe went out has it sent again, so the answer
            // is the last of the new ones
            let last = u16::try_from(chip.link.count - 1).unwrap();
            assert!(chip.link.count > next, "toggle {toggle}");
            assert_eq!(frame_read(&reply), hspi::word(last, 0), "toggle {toggle}");
            // then a trigger table, which the design answers nothing to
            let table = [MARK, HSPI, HSPI_SEND, 1, 0x10, 0, 0, 0, 1, 0, 0, 0];
            assert_eq!(send(&mut commands, &mut chip, &table).unwrap()[3], 0);
        }
    }
}

#[test]
fn a_block_that_came_before_the_describe_frame_is_not_its_answer() {
    let (mut commands, mut chip) = asked();
    chip.link.words = 4;
    // a frame held over from the capture, sent as soon as the block was on
    chip.link.waiting = chip.link.deliver().arrived;
    let next = chip.link.count;
    let reply = send(&mut commands, &mut chip, &[MARK, HSPI, HSPI_ASK, 20]).unwrap();
    assert_eq!(frame_read(&reply), hspi::word(u16::try_from(next).unwrap(), 0));
}
