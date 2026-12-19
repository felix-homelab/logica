//! The command parser against input it must survive: every command id with every length and
//! some fills, the largest and one-too-large values of each field, commands in states they do
//! not belong to, and counters at their wrap-around. A panic in the firmware is a hang on the
//! device, and the tests run with overflow checks on, so an arithmetic slip fails here.

use super::*;

/// Fills a payload of `length` bytes after the two header bytes.
fn command(code: u8, length: usize, fill: impl Fn(usize) -> u8) -> Vec<u8> {
    let mut bytes = vec![MARK, code];
    bytes.extend((0..length).map(fill));
    bytes
}

/// The states a command can arrive in: freshly started, the FPGA without supply, the HSPI
/// block on (plain, then toggled) on USB 2 and on USB 3, and a stream waiting to be taken.
fn states() -> Vec<(&'static str, Commands, Chip)> {
    let mut all = Vec::new();
    for (name, link, supply, hspi, stream) in [
        ("fresh on USB 2", LINK_USB2, true, None, false),
        ("fresh on USB 3", LINK_USB3, true, None, false),
        ("no supply", LINK_USB2, false, None, false),
        ("link on", LINK_USB2, true, Some([0x0B, 0x21]), false),
        ("toggled link on USB 3", LINK_USB3, true, Some([0x4B, 0x21]), false),
        ("stream waiting", LINK_USB3, true, Some([0x4B, 0x21]), true),
    ] {
        let (mut commands, mut chip) = started(link);
        if let Some([cfg, aux]) = hspi {
            done(&mut commands, &mut chip, &[MARK, HSPI, HSPI_START, cfg, aux]);
        }
        if stream {
            done(&mut commands, &mut chip, &[MARK, STREAM_TEST, 4, STREAM_RELAY, 1, 0, 0, 0]);
        }
        if !supply {
            done(&mut commands, &mut chip, &[MARK, FPGA_SUPPLY, SUPPLY_OFF]);
        }
        all.push((name, commands, chip));
    }
    all
}

#[test]
fn every_command_id_with_every_length_and_fill_is_survived_and_answers_as_a_reply_or_not_at_all() {
    type Fill = fn(usize) -> u8;
    let fills: [(&str, Fill); 5] = [
        ("zeros", |_| 0),
        ("ones", |_| 0xFF),
        ("counting", |at| u8::try_from(at % 256).unwrap()),
        ("high bit", |_| 0x80),
        ("small", |at| u8::try_from(at % 3).unwrap()),
    ];
    for code in 0..=255u8 {
        // the commands that end the program or leave the chip are not sent into a state
        for length in (0..=70).chain([255, 1023, 1024, 4095]) {
            for (fill_name, fill) in fills {
                for (state, mut commands, mut chip) in states() {
                    let bytes = command(code, length, fill);
                    let mut reply = UNTOUCHED;
                    let sent = commands.handle(&mut chip, &bytes, &mut reply);
                    let what = format!("{code:#04x}, {length} bytes of {fill_name}, {state}");
                    if sent {
                        assert_eq!(reply[..2], [MARK, code], "{what}");
                        assert!(reply[2] <= 1, "{what}: status {}", reply[2]);
                    } else {
                        assert_eq!(reply, UNTOUCHED, "{what}: no reply, so none is written");
                    }
                }
            }
        }
    }
}

#[test]
fn a_message_that_is_not_ours_or_has_no_command_is_ignored_at_any_length() {
    for length in [0, 1, 2, 3, 64, 1024, 4096] {
        for first in [0u8, MARK ^ 0xFF, 0xFF] {
            let (mut commands, mut chip) = firmware();
            let mut bytes = vec![first; length];
            if length > 1 {
                bytes[1] = VERSION;
            }
            assert_eq!(send(&mut commands, &mut chip, &bytes), None, "{length} bytes starting {first:#04x}");
        }
    }
    let (mut commands, mut chip) = firmware();
    assert_eq!(send(&mut commands, &mut chip, &[MARK]), None);
    assert_eq!((chip.resets, chip.supply.len()), (0, 0), "nothing was done");
}

/// A firmware that has started (the FPGA has its supply) on this link.
fn started(link: u8) -> (Commands, Chip) {
    let (mut commands, mut chip) = firmware();
    commands.set_link(link);
    commands.start(&mut chip);
    (commands, chip)
}

/// Sends a command that must be taken.
fn done(commands: &mut Commands, chip: &mut Chip, bytes: &[u8]) {
    assert_eq!(send(commands, chip, bytes).expect("a reply")[2], 1, "{bytes:02x?} was refused");
}

/// The status and reason bytes of a reply: `(done, reason)`.
fn outcome(reply: Option<Reply>) -> (u8, u8) {
    let reply = reply.expect("a reply");
    (reply[2], reply[3])
}

#[test]
fn a_command_with_extra_bytes_behaves_as_without_them() {
    // The host's packet may carry more than the command: the parsers read what they need.
    let commands: [&[u8]; 6] = [
        &[MARK, VERSION],
        &[MARK, DESCRIBE],
        &[MARK, READ_PORTS],
        &[MARK, SET_LINE, 0, 3, 0],
        &[MARK, FPGA_SUPPLY, SUPPLY_ON],
        &[MARK, HSPI, HSPI_READ],
    ];
    for exact in commands {
        let (mut first, mut chip_a) = firmware();
        let (mut second, mut chip_b) = firmware();
        let mut long = exact.to_vec();
        long.resize(1024, 0xA5);
        let a = send(&mut first, &mut chip_a, exact);
        let b = send(&mut second, &mut chip_b, &long);
        assert_eq!(a, b, "{exact:02x?}");
    }
}

#[test]
fn a_supply_command_without_its_byte_is_refused_and_changes_nothing() {
    let (mut commands, mut chip) = started(LINK_USB2);
    let before = chip.supply.len();
    assert_eq!(outcome(send(&mut commands, &mut chip, &[MARK, FPGA_SUPPLY])).0, 0);
    assert_eq!(outcome(send(&mut commands, &mut chip, &[MARK, FPGA_SUPPLY, 3])).0, 0);
    assert_eq!(outcome(send(&mut commands, &mut chip, &[MARK, FPGA_SUPPLY, 0xFF])).0, 0);
    assert_eq!(chip.supply.len(), before);
}

#[test]
fn the_usb_3_try_takes_one_to_fifty_tenths_and_refuses_the_rest() {
    for tenths in [0u8, 51, 100, 255] {
        let (mut commands, mut chip) = firmware();
        assert_eq!(outcome(send(&mut commands, &mut chip, &[MARK, TRY_USB3, tenths])), (0, 1), "{tenths}");
        assert_eq!(commands.take_usb3_trial(), None);
    }
    for tenths in [1u8, USB3_TRIAL_MOST] {
        let (mut commands, mut chip) = firmware();
        assert_eq!(outcome(send(&mut commands, &mut chip, &[MARK, TRY_USB3, tenths])).0, 1);
        assert_eq!(commands.take_usb3_trial(), Some((u32::from(tenths) * 100, 0)));
    }
    // a mode that does not exist, and no tenths at all
    let (mut commands, mut chip) = firmware();
    assert_eq!(outcome(send(&mut commands, &mut chip, &[MARK, TRY_USB3, 5, 0xFF])), (0, 1));
    assert_eq!(outcome(send(&mut commands, &mut chip, &[MARK, TRY_USB3])), (0, 1));
    assert_eq!(commands.take_usb3_trial(), None);
}

#[test]
fn a_survey_cut_short_keeps_the_survey_that_was_asked_before() {
    let (mut commands, mut chip) = firmware();
    // the survey mode with its numbers cut off: the trial is taken, the numbers are not read
    let reply = send(&mut commands, &mut chip, &[MARK, TRY_USB3, 3, MODE_SURVEY, 9, 1]);
    assert_eq!(outcome(reply).0, 1);
    assert_eq!(commands.usb3_survey().starts, 0, "half a survey is not one");
}

#[test]
fn a_stream_test_takes_one_to_sixteen_packets_and_a_burst_count_that_fits() {
    for packets in [0u8, STREAM_BURST + 1, 255] {
        let (mut commands, mut chip) = firmware();
        commands.set_link(LINK_USB3);
        let reply = send(&mut commands, &mut chip, &[MARK, STREAM_TEST, packets, STREAM_PATTERN, 1, 0, 0, 0]);
        assert_eq!(outcome(reply), (0, 1), "{packets} packets");
        assert!(commands.take_stream().is_none());
    }
    for kind in [2u8, 0xFF] {
        let (mut commands, mut chip) = firmware();
        commands.set_link(LINK_USB3);
        let reply = send(&mut commands, &mut chip, &[MARK, STREAM_TEST, 1, kind, 1, 0, 0, 0]);
        assert_eq!(outcome(reply), (0, 1), "kind {kind}");
    }
    // no burst count, a cut one, and zero bursts
    for bytes in [
        &[MARK, STREAM_TEST, 1, 0][..],
        &[MARK, STREAM_TEST, 1, 0, 1, 0, 0],
        &[MARK, STREAM_TEST, 1, 0, 0, 0, 0, 0],
    ] {
        let (mut commands, mut chip) = firmware();
        commands.set_link(LINK_USB3);
        assert_eq!(outcome(send(&mut commands, &mut chip, bytes)), (0, 1), "{bytes:02x?}");
    }
}

#[test]
fn a_stream_whose_packet_count_does_not_fit_the_counters_is_refused() {
    // A counted stream counts its packets in 32 bits: a count of bursts whose packets do not
    // fit would end the relay early. A relay without a count is asked for with 0 bursts.
    for (packets, bursts) in [(16u8, u32::MAX), (16, u32::MAX / 16 + 1), (4, u32::MAX / 4 + 1), (2, u32::MAX)]
    {
        for kind in [STREAM_PATTERN, STREAM_RELAY] {
            let (mut commands, mut chip) = started(LINK_USB3);
            done(&mut commands, &mut chip, &[MARK, HSPI, HSPI_START, 0x4B, 0x21]);
            let [a, b, c, d] = bursts.to_le_bytes();
            let reply = send(&mut commands, &mut chip, &[MARK, STREAM_TEST, packets, kind, a, b, c, d]);
            assert_eq!(outcome(reply), (0, 1), "{bursts} bursts of {packets}");
            assert!(commands.take_stream().is_none(), "no stream was started");
        }
    }
    // the most the host's own count asks for: whole bursts that fit
    let (mut commands, mut chip) = firmware();
    commands.set_link(LINK_USB3);
    let bursts = u32::MAX / 4;
    let [a, b, c, d] = bursts.to_le_bytes();
    assert_eq!(
        outcome(send(&mut commands, &mut chip, &[MARK, STREAM_TEST, 4, STREAM_PATTERN, a, b, c, d])).0,
        1
    );
    assert_eq!(commands.take_stream().map(|stream| stream.bursts), Some(bursts));
}

#[test]
fn a_second_stream_test_before_the_first_is_taken_replaces_it() {
    let (mut commands, mut chip) = firmware();
    commands.set_link(LINK_USB3);
    send(&mut commands, &mut chip, &[MARK, STREAM_TEST, 4, STREAM_PATTERN, 9, 0, 0, 0]).unwrap();
    send(&mut commands, &mut chip, &[MARK, STREAM_TEST, 2, STREAM_PATTERN, 5, 0, 0, 0]).unwrap();
    let stream = commands.take_stream().unwrap();
    assert_eq!((stream.packets, stream.bursts), (2, 5));
    assert!(commands.take_stream().is_none());
}

#[test]
fn a_load_is_taken_with_its_length_at_the_edges_and_only_on_usb_2() {
    for bytes in [0u32, 1, load::MOST_BYTES, load::MOST_BYTES + 1, u32::MAX] {
        let (mut commands, mut chip) = firmware();
        let [a, b, c, d] = bytes.to_le_bytes();
        let reply = send(&mut commands, &mut chip, &[MARK, LOAD, 0, 0, a, b, c, d]);
        if (1..=load::MOST_BYTES).contains(&bytes) {
            assert_eq!(reply, None, "{bytes}: no reply until the image is in");
            assert_eq!(commands.take_load().map(|load| load.bytes), Some(bytes));
        } else {
            assert_eq!(outcome(reply), (0, 1), "{bytes}");
            assert!(commands.take_load().is_none());
        }
    }
    // a length cut short, or missing
    for cut in 2..8 {
        let (mut commands, mut chip) = firmware();
        let reply = send(&mut commands, &mut chip, &[MARK, LOAD, 0, 0, 1, 0, 0, 0][..cut]);
        assert_eq!(outcome(reply), (0, 1), "{cut} bytes");
    }
}

#[test]
fn a_load_while_a_stream_runs_or_waits_is_refused_and_leaves_the_stream_alone() {
    // a stream runs on USB 3 only, and a load is for USB 2 only: asking for one in the
    // other's state is refused with the reason, and neither is touched
    let (mut commands, mut chip) = started(LINK_USB3);
    done(&mut commands, &mut chip, &[MARK, HSPI, HSPI_START, 0x4B, 0x21]);
    done(&mut commands, &mut chip, &[MARK, STREAM_TEST, 4, STREAM_RELAY, 8, 0, 0, 0]);
    let reply = send(&mut commands, &mut chip, &[MARK, LOAD, 0, 0, 16, 0, 0, 0]);
    assert_eq!(outcome(reply), (0, REFUSED_WRONG_LINK));
    assert!(commands.take_load().is_none());
    assert!(commands.take_stream().is_some(), "the stream is still there");
    assert_eq!(chip.link.stops, 0, "and the HSPI block it relays from was not stopped");
}

#[test]
fn a_second_load_before_the_first_is_taken_replaces_it_and_stops_the_link_once() {
    let (mut commands, mut chip) = started(LINK_USB2);
    done(&mut commands, &mut chip, &[MARK, HSPI, HSPI_START, 0x0B, 0x21]);
    assert_eq!(send(&mut commands, &mut chip, &[MARK, LOAD, 0, 0, 16, 0, 0, 0]), None);
    assert_eq!(send(&mut commands, &mut chip, &[MARK, LOAD, 1, 0, 32, 0, 0, 0]), None);
    let load = commands.take_load().unwrap();
    assert_eq!((load.bytes, load.flags), (32, 1));
    assert_eq!(chip.link.stops, 1);
}

#[test]
fn the_flash_and_the_listening_commands_stop_what_they_must_and_refuse_the_rest() {
    let (mut commands, mut chip) = started(LINK_USB2);
    let touched = chip.flash.len();
    for bytes in [&[MARK, FLASH][..], &[MARK, FLASH, 3], &[MARK, FLASH, 0xFF]] {
        assert_eq!(outcome(send(&mut commands, &mut chip, bytes)), (0, 1), "{bytes:02x?}");
    }
    assert_eq!(outcome(send(&mut commands, &mut chip, &[MARK, FLASH, FLASH_ID])), (0, REFUSED_SUPPLY_ON));
    assert_eq!(chip.flash.len(), touched, "a flash is not talked to while the FPGA has its supply");
}

#[test]
fn the_line_command_with_every_port_pin_and_mode_byte_is_answered_without_a_panic() {
    for port in 0..=255u8 {
        for pin in [0u8, 1, 8, 15, 31, 32, 33, 63, 64, 128, 255] {
            for mode in [0u8, 1, 2, 3, 4, 255] {
                let (mut commands, mut chip) = firmware();
                commands.start(&mut chip);
                let before = chip.lines.len();
                let reply = send(&mut commands, &mut chip, &[MARK, SET_LINE, port, pin, mode]).unwrap();
                assert!(reply[2] <= 1);
                assert_eq!(chip.lines.len(), before + usize::from(reply[2]), "{port} {pin} {mode}");
            }
        }
    }
}

#[test]
fn every_hspi_field_at_its_edge_is_taken_or_refused_as_malformed_and_never_panics() {
    let linked = || {
        let (mut commands, mut chip) = started(LINK_USB3);
        done(&mut commands, &mut chip, &[MARK, HSPI, HSPI_START, 0x4B, 0x21]);
        (commands, chip)
    };
    let malformed = (0, 1);

    // sending: 1 to 14 words in the command, and where they go in the send buffer
    for count in [0u8, 1, 14, 15, 16, 255] {
        for at in [0u16, 1, 242, 243, 255, 256, 65_535] {
            let (mut commands, mut chip) = linked();
            let [low, high] = at.to_le_bytes();
            let mut bytes = vec![MARK, HSPI, HSPI_PUT, count, low, high, 0, 0];
            bytes.extend(std::iter::repeat_n(0x5A, 4 * usize::from(count)));
            let reply = send(&mut commands, &mut chip, &bytes);
            let fits = (1..=14).contains(&count) && usize::from(at) + usize::from(count) <= 256;
            assert_eq!(outcome(reply).0, u8::from(fits), "{count} words at {at}");
            // the same with the words cut short
            let reply = send(&mut commands, &mut chip, &bytes[..bytes.len().saturating_sub(1).max(8)]);
            if count > 0 {
                assert_eq!(outcome(reply), malformed, "cut short: {count} words at {at}");
            }
        }
    }
    // a send of a frame already in the buffer: 1 to 256 words
    for words in [0u16, 1, 256, 257, 1024, 65_535] {
        let (mut commands, mut chip) = linked();
        let [low, high] = words.to_le_bytes();
        let reply = send(&mut commands, &mut chip, &[MARK, HSPI, HSPI_SEND_PUT, 0, 1, 0, 0, 0, low, high]);
        assert_eq!(outcome(reply).0, u8::from((1..=256).contains(&words)), "{words} words");
    }
    // receive buffers: 56 bytes from an offset, up to the end of the buffer
    let last = hspi::BUFFER_BYTES - HSPI_BUFFER_BYTES;
    for (buffer, offset) in [(0u8, 0u16), (1, last), (0, last + 1), (2, 0), (255, 0), (0, 65_535)] {
        let (mut commands, mut chip) = linked();
        let [low, high] = offset.to_le_bytes();
        let reply = send(&mut commands, &mut chip, &[MARK, HSPI, HSPI_BUFFER, buffer, low, high]);
        assert_eq!(
            outcome(reply).0,
            u8::from(buffer <= 1 && offset <= last),
            "buffer {buffer} from {offset}"
        );
    }
    // frames and bursts: counts, words, waits
    for (frames, words, within) in
        [(0u8, 0u16, 10u8), (255, 1024, 100), (1, 1025, 10), (1, 0, 0), (1, 0, 101), (1, 65_535, 255)]
    {
        let (mut commands, mut chip) = linked();
        let [low, high] = words.to_le_bytes();
        let reply = send(&mut commands, &mut chip, &[MARK, HSPI, HSPI_FRAMES, frames, low, high, within]);
        let fine = frames != 0 && words <= hspi::MOST_WORDS && (1..=hspi::MOST_WAIT_MS).contains(&within);
        // a frame that was asked for and not sent ends the command with a count, not a refusal
        assert_eq!(outcome(reply).0, u8::from(fine), "{frames} frames of {words} words within {within}");
    }
    for (credits, within) in [(0u8, 10u8), (255, 100), (1, 0), (1, 101), (255, 255)] {
        let (mut commands, mut chip) = linked();
        let reply = send(&mut commands, &mut chip, &[MARK, HSPI, HSPI_BURST, credits, within]);
        let fine = credits != 0 && (1..=hspi::MOST_WAIT_MS).contains(&within);
        assert_eq!(outcome(reply).0, u8::from(fine), "{credits} credits within {within}");
    }
    // registers: only the ones that are named
    for offset in 0..=255u8 {
        let (mut commands, mut chip) = linked();
        let reply = send(&mut commands, &mut chip, &[MARK, HSPI, HSPI_WRITE, offset, 0xFF, 0xFF, 0xFF, 0xFF])
            .unwrap();
        assert!(reply[2] <= 1);
    }
    // an unknown sub-command, and none
    for sub in [10u8, 11, 100, 255] {
        let (mut commands, mut chip) = linked();
        assert_eq!(outcome(send(&mut commands, &mut chip, &[MARK, HSPI, sub])), malformed, "{sub}");
    }
    let (mut commands, mut chip) = linked();
    assert_eq!(outcome(send(&mut commands, &mut chip, &[MARK, HSPI])), malformed);
}

#[test]
fn the_hspi_commands_that_need_the_block_say_so_while_it_is_off_and_after_the_supply_goes() {
    let (mut commands, mut chip) = started(LINK_USB2);
    let needing: [&[u8]; 6] = [
        &[MARK, HSPI, HSPI_FRAMES, 1, 0, 0, 10],
        &[MARK, HSPI, HSPI_BURST, 1, 10],
        &[MARK, HSPI, HSPI_PUT, 1, 0, 0, 0, 0, 1, 2, 3, 4],
        &[MARK, HSPI, HSPI_SEND, 1, 0, 0, 0, 0, 1, 2, 3, 4],
        &[MARK, HSPI, HSPI_SEND_PUT, 0, 0, 0, 0, 0, 1, 0],
        &[MARK, HSPI, HSPI_WRITE, 0x01, 0, 0, 0, 0],
    ];
    for bytes in needing {
        assert_eq!(outcome(send(&mut commands, &mut chip, bytes)), (0, REFUSED_HSPI_OFF), "{bytes:02x?}");
    }
    // switched on, then the supply goes: the block goes off first, and the commands refuse again
    done(&mut commands, &mut chip, &[MARK, HSPI, HSPI_START, 0x0B, 0x21]);
    done(&mut commands, &mut chip, &[MARK, FPGA_SUPPLY, SUPPLY_OFF]);
    for bytes in needing {
        assert_eq!(outcome(send(&mut commands, &mut chip, bytes)), (0, REFUSED_HSPI_OFF), "{bytes:02x?}");
    }
    let start = send(&mut commands, &mut chip, &[MARK, HSPI, HSPI_START, 0x0B, 0x21]);
    assert_eq!(outcome(start), (0, REFUSED_SUPPLY_OFF));
}

#[test]
fn starting_the_block_twice_and_stopping_it_twice_is_harmless() {
    let (mut commands, mut chip) = started(LINK_USB2);
    for _ in 0..3 {
        assert_eq!(outcome(send(&mut commands, &mut chip, &[MARK, HSPI, HSPI_START, 0x0B, 0x21])).0, 1);
    }
    for _ in 0..3 {
        assert_eq!(outcome(send(&mut commands, &mut chip, &[MARK, HSPI, HSPI_STOP])).0, 1);
    }
    assert_eq!((chip.link.starts, chip.link.stops), (3, 1), "only a block that is on is stopped");
}
