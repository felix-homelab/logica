//! The light, and "all outputs off" when the host goes: what is sent to the design, when, and
//! what is never sent.

use logica_fnirsi_dla_protocol::design::{Report, fast_release};
use logica_fnirsi_dla_protocol::{ours, settings};

use super::*;
use crate::design::{self, Light};
use crate::hspi::tests::Design;
use crate::stall::GIVE_UP_MS;

const OUTPUT_ON: u32 = settings::OUTPUTS_FRAME;

pub(super) fn report(change: impl FnOnce(&mut Report)) -> Vec<u32> {
    let mut report = fast_release(false, true);
    change(&mut report);
    report.encode().unwrap()
}

/// A firmware that has started, with a design that reports `words`.
pub(super) fn with_design(words: Vec<u32>) -> (Commands, Chip) {
    let (mut commands, mut chip) = firmware();
    commands.start(&mut chip);
    chip.link.words = 0;
    chip.link.design = Some(Design { report: words, ..Design::default() });
    (commands, chip)
}

/// Lets time pass in steps, as the chip's loop does.
fn pass(commands: &mut Commands, chip: &mut Chip, milliseconds: u32) {
    for _ in 0..milliseconds / 10 {
        commands.tick(chip, 10);
    }
}

pub(super) fn frames(chip: &Chip, user: u32) -> Vec<Vec<u32>> {
    chip.link.sent.iter().filter(|(sent, _)| *sent == user).map(|(_, words)| words.clone()).collect()
}

pub(super) fn design_of(chip: &mut Chip) -> &mut Design {
    chip.link.design.as_mut().unwrap()
}

/// The host switches output 0 on, the way the driver will: a frame through the firmware.
pub(super) fn host_switches_an_output_on(commands: &mut Commands, chip: &mut Chip) {
    send(commands, chip, &[MARK, HSPI, HSPI_START, 0x4B, 0x21]).unwrap();
    let mut outputs = settings::Outputs::default();
    outputs.outputs[0] = settings::OutputSetting { on: true, period: 10, high: 5 };
    let words = outputs.words().unwrap();
    for (at, chunk) in words.chunks(crate::hspi::MOST_PUT_WORDS).enumerate() {
        let [low, high] = u16::try_from(at * crate::hspi::MOST_PUT_WORDS).unwrap().to_le_bytes();
        let mut put = vec![MARK, HSPI, HSPI_PUT, u8::try_from(chunk.len()).unwrap(), low, high, 0, 0];
        put.extend(chunk.iter().flat_map(|word| word.to_le_bytes()));
        send(commands, chip, &put).unwrap();
    }
    let [a, b, c, d] = OUTPUT_ON.to_le_bytes();
    let count = u8::try_from(words.len()).unwrap();
    send(commands, chip, &[MARK, HSPI, HSPI_SEND_PUT, 0, a, b, c, d, count, 0]).unwrap();
    send(commands, chip, &[MARK, HSPI, HSPI_STOP]).unwrap();
    assert_eq!(design_of(chip).outputs_on, 1);
}

#[test]
fn the_frames_are_the_hosts_definition_of_them() {
    assert_eq!(design::OUTPUTS_OFF, settings::Outputs::default().words().unwrap());
    for (ours_is, theirs) in [
        (Light::Ready, settings::Light::Ready),
        (Light::Usb2, settings::Light::Usb2),
        (Light::Fault, settings::Light::Fault),
    ] {
        assert_eq!(design::light_frame(ours_is), theirs.words(0));
    }
    assert_eq!((design::OUTPUTS_FRAME, design::LIGHT_FRAME), (settings::OUTPUTS_FRAME, settings::LIGHT));
    assert_eq!((HOST_SILENT_MS, CAN_GUARD_OUTPUTS), (ours::HOST_SILENT_MS, ours::CAN_GUARD_OUTPUTS));
}

#[test]
fn the_report_is_read_as_the_host_reads_it_and_a_damaged_one_not_at_all() {
    let read = |words: &[u32]| {
        let mut frame = [0; design::MOST_WORDS];
        frame[..words.len()].copy_from_slice(words);
        design::read(&frame)
    };
    let good = report(|_| {});
    let found = read(&good).unwrap();
    assert!(found.takes_settings && !found.fault);
    assert_eq!(found.outputs_on, None, "no status behind it");
    let damaged = |at: usize| {
        let mut words = good.clone();
        words[at] ^= 1;
        read(&words)
    };
    for at in 0..good.len() {
        assert_eq!(damaged(at), None, "word {at}");
    }
    assert_eq!(read(&[0xFFFF_FFFF; 64]), None);
    assert_eq!(read(&[0; 64]), None);
    assert!(read(&report(|r| r.features.settings = None)).is_some_and(|d| !d.takes_settings));
    assert!(
        read(&report(|r| r.features.settings.as_mut().unwrap().version = 2))
            .is_some_and(|d| !d.takes_settings)
    );
    assert!(read(&report(|r| r.memory.as_mut().unwrap().calibrated = false)).is_some_and(|d| d.fault));
}

#[test]
fn the_light_says_which_state_the_analyser_is_in() {
    let uncalibrated = report(|r| r.memory.as_mut().unwrap().calibrated = false);
    for (words, usb3, want) in [
        (report(|_| {}), true, settings::Light::Ready),
        (report(|_| {}), false, settings::Light::Usb2),
        (uncalibrated.clone(), true, settings::Light::Fault),
        (uncalibrated, false, settings::Light::Usb2),
    ] {
        let (mut commands, mut chip) = with_design(words);
        commands.set_link(if usb3 { LINK_USB3 } else { LINK_USB2 });
        commands.host_set_up();
        commands.tick(&mut chip, 0);
        assert_eq!(design_of(&mut chip).lights.last(), Some(&(want as u32)), "{want:?}");
        assert!(chip.link.on.is_none(), "the block is left as it was");
    }
}

#[test]
fn with_no_computer_nothing_is_sent() {
    let (mut commands, mut chip) = with_design(report(|_| {}));
    pass(&mut commands, &mut chip, 30_000);
    assert!(chip.link.sent.is_empty() && chip.link.starts == 0);
}

#[test]
fn a_fault_is_shown_until_the_memory_has_calibrated() {
    let (mut commands, mut chip) = with_design(report(|r| r.memory.as_mut().unwrap().calibrated = false));
    commands.set_link(LINK_USB3);
    commands.host_set_up();
    commands.tick(&mut chip, 0);
    design_of(&mut chip).report = report(|_| {});
    pass(&mut commands, &mut chip, LIGHT_AGAIN_MS + 100);
    assert_eq!(design_of(&mut chip).lights, [3, 1], "red, then ready");
    let sent = chip.link.sent.len();
    pass(&mut commands, &mut chip, 20_000);
    assert_eq!(chip.link.sent.len(), sent, "and then it is left alone");
}

#[test]
fn the_light_waits_while_the_host_has_the_block() {
    let (mut commands, mut chip) = with_design(report(|_| {}));
    send(&mut commands, &mut chip, &[MARK, HSPI, HSPI_START, 0x4B, 0x21]).unwrap();
    commands.host_set_up();
    // "off" is due as well and does not wait; a light on its own does
    pass(&mut commands, &mut chip, 500);
    let sent = chip.link.sent.len();
    send(&mut commands, &mut chip, &[MARK, FPGA_SUPPLY, SUPPLY_ON]).unwrap();
    pass(&mut commands, &mut chip, 3_000);
    assert_eq!(chip.link.sent.len(), sent, "nothing into a capture");
    send(&mut commands, &mut chip, &[MARK, HSPI, HSPI_STOP]).unwrap();
    pass(&mut commands, &mut chip, 100);
    assert!(chip.link.sent.len() > sent);
}

/// Every way a host can go away, with an output on.
#[test]
fn every_way_a_host_goes_away_switches_the_outputs_off() {
    type Goes = fn(&mut Commands, &mut Chip);
    let ways: [(&str, Goes); 5] = [
        // the loop calls this when it is told to leave or the link is lost
        ("the stay on USB 3 ends", |commands, chip| {
            commands.host_left();
            commands.tick(chip, 0);
        }),
        ("the host falls silent", |commands, chip| pass(commands, chip, HOST_SILENT_MS)),
        ("the computer sets the device up anew", |commands, chip| {
            commands.host_set_up();
            commands.tick(chip, 0);
        }),
        ("a restart", |commands, chip| {
            assert!(send(commands, chip, &[MARK, RESTART]).is_none());
        }),
        ("a way into the bootloader", |commands, chip| {
            assert!(send(commands, chip, &[MARK, ENTER_BOOTLOADER]).is_none());
        }),
    ];
    for (what, go) in ways {
        let (mut commands, mut chip) = with_design(report(|_| {}));
        host_switches_an_output_on(&mut commands, &mut chip);
        go(&mut commands, &mut chip);
        assert_eq!(design_of(&mut chip).outputs_on, 0, "{what}");
        assert_eq!(frames(&chip, OUTPUT_ON).last().unwrap(), &design::OUTPUTS_OFF, "{what}");
        assert!(!commands.outputs_off_due(), "{what}: the status said so");
    }
}

#[test]
fn a_relay_left_behind_takes_its_programs_outputs_with_it() {
    let (mut commands, mut chip) = with_design(report(|_| {}));
    host_switches_an_output_on(&mut commands, &mut chip);
    send(&mut commands, &mut chip, &[MARK, HSPI, HSPI_START, 0x4B, 0x21]).unwrap();
    commands.relay_left(&mut chip);
    commands.tick(&mut chip, 0);
    assert_eq!(design_of(&mut chip).outputs_on, 0);
    assert_eq!(frames(&chip, hspi::STOP_FRAME), [vec![0]]);
}

#[test]
fn a_host_that_speaks_or_takes_the_stream_keeps_its_outputs() {
    let (mut commands, mut chip) = with_design(report(|_| {}));
    host_switches_an_output_on(&mut commands, &mut chip);
    for _ in 0..5 {
        pass(&mut commands, &mut chip, HOST_SILENT_MS - 100);
        send(&mut commands, &mut chip, &[MARK, DESCRIBE]).unwrap();
        pass(&mut commands, &mut chip, HOST_SILENT_MS - 100);
        commands.host_heard();
    }
    assert_eq!(design_of(&mut chip).outputs_on, 1);
    pass(&mut commands, &mut chip, HOST_SILENT_MS);
    assert_eq!(design_of(&mut chip).outputs_on, 0);
}

#[test]
fn an_off_that_went_out_as_a_blocks_number_is_not_counted_as_sent() {
    let (mut commands, mut chip) = with_design(report(|_| {}));
    host_switches_an_output_on(&mut commands, &mut chip);
    chip.link.words = 4;
    // every copy of the first try meets a block
    chip.link.meanwhile = vec![crate::hspi::tests::Step::UserFields; 8];
    commands.host_left();
    commands.tick(&mut chip, 0);
    assert_eq!(design_of(&mut chip).outputs_on, 1);
    assert!(commands.outputs_off_due(), "the status says an output is on");
    pass(&mut commands, &mut chip, 2 * OFF_AGAIN_MS);
    assert_eq!(design_of(&mut chip).outputs_on, 0);
    assert!(!commands.outputs_off_due());
}

#[test]
fn a_frame_that_did_not_go_through_is_sent_again() {
    // lost on the way: the status still says the output is on
    let (mut commands, mut chip) = with_design(report(|_| {}));
    host_switches_an_output_on(&mut commands, &mut chip);
    design_of(&mut chip).lost = 3;
    commands.host_left();
    commands.tick(&mut chip, 0);
    assert!(commands.outputs_off_due());
    pass(&mut commands, &mut chip, 4 * OFF_AGAIN_MS);
    assert_eq!(design_of(&mut chip).outputs_on, 0);
    assert!(!commands.outputs_off_due());

    // a block that gets nothing out, for much longer than the tries: it does not give up
    let (mut commands, mut chip) = with_design(report(|_| {}));
    // the design has answered before, as it has by the time a program sets an output
    commands.host_set_up();
    commands.tick(&mut chip, 0);
    host_switches_an_output_on(&mut commands, &mut chip);
    chip.link.deaf = true;
    commands.host_left();
    pass(&mut commands, &mut chip, 10 * u32::from(TRIES) * OFF_AGAIN_MS);
    assert!(commands.outputs_off_due());
    chip.link.deaf = false;
    pass(&mut commands, &mut chip, 2 * OFF_AGAIN_MS);
    assert_eq!(design_of(&mut chip).outputs_on, 0);
}

#[test]
fn a_design_without_tag_12_is_sent_nothing_but_the_question() {
    for words in [report(|r| r.features.settings = None), vec![0; 8]] {
        let (mut commands, mut chip) = with_design(words);
        commands.host_set_up();
        commands.host_left();
        pass(&mut commands, &mut chip, 30_000);
        assert!(chip.link.sent.iter().all(|(user, _)| *user == crate::hspi::DESCRIBE_FRAME));
        assert!(!commands.outputs_off_due(), "and it is not asked for ever");
        let sent = chip.link.sent.len();
        pass(&mut commands, &mut chip, 30_000);
        assert_eq!(chip.link.sent.len(), sent);
    }
}

#[test]
fn without_supply_nothing_is_driven_into_the_fpga() {
    let (mut commands, mut chip) = with_design(report(|_| {}));
    host_switches_an_output_on(&mut commands, &mut chip);
    send(&mut commands, &mut chip, &[MARK, FPGA_SUPPLY, SUPPLY_OFF]).unwrap();
    let starts = chip.link.starts;
    commands.host_left();
    pass(&mut commands, &mut chip, 30_000);
    assert_eq!(chip.link.starts, starts);
    assert!(!commands.outputs_off_due());
}

#[test]
fn a_block_left_on_by_a_host_that_crashed_is_started_afresh_and_left_on() {
    let (mut commands, mut chip) = with_design(report(|_| {}));
    host_switches_an_output_on(&mut commands, &mut chip);
    send(&mut commands, &mut chip, &[MARK, HSPI, HSPI_START, 0x4B, 0x21]).unwrap();
    let (starts, stops) = (chip.link.starts, chip.link.stops);
    // one turn in between, in which the chip's loop ends a relay
    pass(&mut commands, &mut chip, HOST_SILENT_MS + 10);
    assert_eq!(design_of(&mut chip).outputs_on, 0);
    assert_eq!((chip.link.starts, chip.link.stops), (starts + 1, stops + 1));
    assert!(chip.link.on.is_some());
}

/// The driver's off, as at every opening: one command with the whole frame in it.
fn host_switches_all_off(commands: &mut Commands, chip: &mut Chip, nonce: u16) {
    send(commands, chip, &[MARK, HSPI, HSPI_START, 0x4B, 0x21]).unwrap();
    let words = settings::Outputs { nonce, ..Default::default() }.words().unwrap();
    let [a, b, c, d] = OUTPUT_ON.to_le_bytes();
    let mut frame = vec![MARK, HSPI, HSPI_SEND, u8::try_from(words.len()).unwrap(), a, b, c, d];
    frame.extend(words.iter().flat_map(|word| word.to_le_bytes()));
    send(commands, chip, &frame).unwrap();
}

fn host_reads_the_design(commands: &mut Commands, chip: &mut Chip) {
    let reply = send(commands, chip, &[MARK, HSPI, HSPI_ASK, 20]).unwrap();
    assert_eq!(reply[4], ASKED_ANSWERED);
}

/// Whether a capture that waits for its trigger, and whose program is frozen, loses its relay
/// within a minute. The block is on, as it is then.
fn a_frozen_program_loses_its_relay(commands: &mut Commands, chip: &mut Chip) -> bool {
    (0..6_000).any(|_| {
        commands.tick(chip, 10);
        commands.outputs_off_due()
    })
}

#[test]
fn a_program_that_switched_nothing_on_may_be_frozen_while_its_capture_waits() {
    let (mut commands, mut chip) = with_design(report(|_| {}));
    commands.set_link(LINK_USB3);
    commands.host_set_up();
    commands.tick(&mut chip, 0);
    host_switches_all_off(&mut commands, &mut chip, 7);
    let starts = chip.link.starts;
    assert!(!a_frozen_program_loses_its_relay(&mut commands, &mut chip));
    assert_eq!(chip.link.starts, starts, "nothing goes into the capture");
}

#[test]
fn an_output_switched_off_again_ends_no_relay_once_the_design_has_said_so() {
    // as long as nobody has read that, it counts as on
    for read in [true, false] {
        let (mut commands, mut chip) = with_design(report(|_| {}));
        commands.set_link(LINK_USB3);
        host_switches_an_output_on(&mut commands, &mut chip);
        host_switches_all_off(&mut commands, &mut chip, 7);
        if read {
            host_reads_the_design(&mut commands, &mut chip);
        }
        assert_eq!(a_frozen_program_loses_its_relay(&mut commands, &mut chip), !read);
    }
}

#[test]
fn an_off_the_design_did_not_take_still_ends_the_relay_of_a_silent_host() {
    // the design holds the frame from before: its nonce is another one, and the output is on
    let (mut commands, mut chip) = with_design(report(|_| {}));
    commands.set_link(LINK_USB3);
    host_switches_an_output_on(&mut commands, &mut chip);
    design_of(&mut chip).lost = 1;
    host_switches_all_off(&mut commands, &mut chip, 7);
    host_reads_the_design(&mut commands, &mut chip);
    assert!(a_frozen_program_loses_its_relay(&mut commands, &mut chip));

    // an answer from before the output was on: off, but of an earlier frame
    let (mut commands, mut chip) = with_design(report(|_| {}));
    commands.set_link(LINK_USB3);
    host_switches_an_output_on(&mut commands, &mut chip);
    design_of(&mut chip).lost = 1;
    host_switches_all_off(&mut commands, &mut chip, 7);
    (design_of(&mut chip).outputs_on, design_of(&mut chip).outputs_nonce) = (0, 6);
    host_reads_the_design(&mut commands, &mut chip);
    assert!(a_frozen_program_loses_its_relay(&mut commands, &mut chip));

    // and an off that is followed by an on
    let (mut commands, mut chip) = with_design(report(|_| {}));
    commands.set_link(LINK_USB3);
    host_switches_all_off(&mut commands, &mut chip, 7);
    host_switches_an_output_on(&mut commands, &mut chip);
    send(&mut commands, &mut chip, &[MARK, HSPI, HSPI_START, 0x4B, 0x21]).unwrap();
    host_reads_the_design(&mut commands, &mut chip);
    assert!(a_frozen_program_loses_its_relay(&mut commands, &mut chip));
}

#[test]
fn a_halted_relay_stops_the_design_and_leaves_the_outputs_to_the_watch() {
    let (mut commands, mut chip) = with_design(report(|_| {}));
    host_switches_an_output_on(&mut commands, &mut chip);
    send(&mut commands, &mut chip, &[MARK, HSPI, HSPI_START, 0x4B, 0x21]).unwrap();
    // the computer has taken nothing since its last command, and the stream is given up
    pass(&mut commands, &mut chip, GIVE_UP_MS);
    commands.relay_halted(&mut chip);
    assert_eq!(frames(&chip, hspi::STOP_FRAME), [vec![0]]);
    // a program that only stalled may be there: its outputs stay for the rest of the 5 s
    pass(&mut commands, &mut chip, HOST_SILENT_MS - GIVE_UP_MS - 10);
    assert!(!commands.outputs_off_due());
    assert_eq!(design_of(&mut chip).outputs_on, 1);
    pass(&mut commands, &mut chip, 10);
    assert!(commands.outputs_off_due());
}
