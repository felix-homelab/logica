//! The firmware's own exchanges with the design against a link that comes up: an exchange holds
//! the loop up for milliseconds, and a USB 3 link that trains does not bear 0.2 ms.

use logica_fnirsi_dla_protocol::settings;

use super::watch::{design_of, frames, host_switches_an_output_on, report, with_design};
use super::*;
use crate::link::{ENUMERATE_MS, GAP_MS, Go, HOST_MS, Link, SETTLED_MS, Seen};

const TRAINS: Seen = Seen { present: true, tried: true, enumerated: false, spoken: false, lost: false };
const USES: Seen = Seen { enumerated: true, tried: false, ..TRAINS };

/// The chip's loop (`main.rs`): the link's turn, then what is due to the design. Gives how much
/// was exchanged with the design meanwhile, and the next link when the stay ended.
fn turns(
    (commands, chip): (&mut Commands, &mut Chip),
    link: &mut Link,
    milliseconds: u32,
    seen: Seen,
) -> (usize, Option<Go>) {
    let exchanged = |chip: &Chip| chip.link.sent.len() + chip.link.starts as usize;
    let before = exchanged(chip);
    let mut next = None;
    for _ in 0..milliseconds {
        next = link.turn(1, seen);
        if next.is_some() {
            break;
        }
        commands.follow(chip, link, 1);
    }
    (exchanged(chip) - before, next)
}

#[test]
fn nothing_is_sent_to_the_design_while_the_link_trains() {
    // everything is due and stays due: the design does not answer
    let (mut commands, mut chip) = with_design(report(|_| {}));
    chip.link.design = None;
    commands.host_set_up();
    commands.set_link(LINK_USB3);
    let (mut link, _) = Link::start(false);
    let (exchanged, next) = turns((&mut commands, &mut chip), &mut link, ENUMERATE_MS - 1, TRAINS);
    assert_eq!((exchanged, next), (0, None), "the whole time a computer has to set it up");
    assert!(!commands.outputs_off_due());
    let (exchanged, _) = turns((&mut commands, &mut chip), &mut link, SETTLED_MS, USES);
    assert_eq!(exchanged, 0, "nor while it still asks for things");
    let (exchanged, _) = turns((&mut commands, &mut chip), &mut link, 1_000, USES);
    assert!(exchanged > 0, "then it is");
    // the computer resets it and sets it up again
    let (exchanged, _) = turns((&mut commands, &mut chip), &mut link, 1_000, TRAINS);
    assert_eq!(exchanged, 0);
}

#[test]
fn an_output_goes_off_between_two_links_and_not_into_the_training() {
    let (mut commands, mut chip) = with_design(report(|_| {}));
    let (mut link, _) = Link::start(false);
    commands.set_link(LINK_USB3);
    turns((&mut commands, &mut chip), &mut link, 2_000, USES);
    host_switches_an_output_on(&mut commands, &mut chip);
    // the first two frames are lost on the way
    design_of(&mut chip).lost = 2;
    let (_, next) = turns((&mut commands, &mut chip), &mut link, 1, Seen { lost: true, ..USES });
    assert_eq!(next, Some(Go::Usb3), "the link is tried again");
    for _ in 0..2 {
        // the end of the stay, as the chip's loop does it
        commands.host_left();
        commands.between_links(&mut chip);
        assert_eq!(design_of(&mut chip).outputs_on, 1);
        let nobody = Seen { present: false, tried: false, ..TRAINS };
        let (exchanged, next) = turns((&mut commands, &mut chip), &mut link, HOST_MS, nobody);
        assert_eq!((exchanged, next), (0, Some(Go::Usb3)));
    }
    commands.host_left();
    commands.between_links(&mut chip);
    assert_eq!(design_of(&mut chip).outputs_on, 0, "within a second of the loss");
    const { assert!(2 * (HOST_MS + GAP_MS) < 1_000) }
}

#[test]
fn a_computer_that_has_set_it_up_brings_the_light_and_outputs_off_once() {
    for (usb3, light) in [(true, settings::Light::Ready), (false, settings::Light::Usb2)] {
        let (mut commands, mut chip) = with_design(report(|_| {}));
        // left on by a run of the firmware that this one knows nothing of
        design_of(&mut chip).outputs_on = 1;
        let (mut link, _) = Link::start(!usb3);
        commands.set_link(if usb3 { LINK_USB3 } else { LINK_USB2 });
        turns((&mut commands, &mut chip), &mut link, 60_000, USES);
        assert_eq!(design_of(&mut chip).outputs_on, 0);
        assert_eq!(design_of(&mut chip).lights, [light as u32]);
        assert_eq!(frames(&chip, settings::OUTPUTS_FRAME).len(), 1);
    }
}

#[test]
fn a_capture_started_at_once_is_not_ended_by_a_precaution() {
    // a design that answers nothing keeps "off" due
    let (mut commands, mut chip) = with_design(report(|_| {}));
    chip.link.design = None;
    let (mut link, _) = Link::start(false);
    commands.set_link(LINK_USB3);
    turns((&mut commands, &mut chip), &mut link, 200, USES);
    send(&mut commands, &mut chip, &[MARK, HSPI, HSPI_START, 0x4B, 0x21]).unwrap();
    let (exchanged, _) = turns((&mut commands, &mut chip), &mut link, 10_000, Seen { spoken: true, ..USES });
    assert_eq!(exchanged, 0, "nothing into the capture");
    assert!(!commands.outputs_off_due(), "and its relay is not ended");
}

#[test]
fn an_output_the_host_sets_is_not_switched_off_by_a_late_precaution() {
    for usb3 in [true, false] {
        // the FPGA still loads its design when the computer has set the device up
        let (mut commands, mut chip) = with_design(report(|_| {}));
        let design = chip.link.design.take();
        let (mut link, _) = Link::start(!usb3);
        commands.set_link(if usb3 { LINK_USB3 } else { LINK_USB2 });
        turns((&mut commands, &mut chip), &mut link, SETTLED_MS + 50, USES);
        chip.link.design = design;
        host_switches_an_output_on(&mut commands, &mut chip);
        turns((&mut commands, &mut chip), &mut link, HOST_SILENT_MS / 2, USES);
        assert_eq!(design_of(&mut chip).outputs_on, 1, "USB 3: {usb3}");
        turns((&mut commands, &mut chip), &mut link, HOST_SILENT_MS, USES);
        assert_eq!(design_of(&mut chip).outputs_on, 0, "the guard is as before");
    }
}

#[test]
fn with_nobody_there_the_design_is_left_alone_on_both_links() {
    let (mut commands, mut chip) = with_design(report(|_| {}));
    let (mut link, first) = Link::start(false);
    let mut go = first;
    let nobody = Seen::default();
    for _ in 0..100 {
        commands.set_link(if go == Go::Usb3 { LINK_USB3 } else { LINK_USB2 });
        let (exchanged, next) = turns((&mut commands, &mut chip), &mut link, 10_000, nobody);
        assert_eq!(exchanged, 0);
        go = next.expect("it alternates");
        commands.host_left();
        commands.between_links(&mut chip);
    }
    assert!(chip.link.sent.is_empty() && chip.link.starts == 0);
}
