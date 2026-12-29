//! Why an analyser with our firmware cannot capture right now, in words for the person, from
//! what its description says (`ours_wire::CAN_SAY_STATE`).

use super::ours_wire::{Description, DesignState, Usb2Why};

/// The sentence, when the firmware says what is wrong. `None` when nothing it reports stands in
/// the way, and for firmware that does not report: the caller then goes by the link and the
/// capability bits.
pub fn why_not(description: &Description) -> Option<String> {
    let usb2 = description.link != 3;
    // a design that is wrong stays wrong on any link; one that is starting is soon fine
    let design = match description.design {
        Some(DesignState::Silent) => Some(
            "Its FPGA design does not answer, also after the firmware switched it off and on once, so it cannot capture. Unplug the analyser and plug it in again. If that does not help, the design in its flash is missing or damaged and has to be written again.",
        ),
        Some(DesignState::OtherInterface) => Some(
            "Its FPGA design does not fit this firmware, so it cannot capture. The two have to be updated together.",
        ),
        Some(DesignState::NotAReport) => Some(
            "Its FPGA design answers with something that is not a report, so Logica cannot tell what it can capture. Unplug the analyser and plug it in again. If that does not help, the design has to be written again.",
        ),
        Some(DesignState::OtherModel) => Some(
            "Its FPGA design is made for the other model of the DLA, so the firmware switched it off: its channels would show the wrong inputs. Update the firmware, which writes the right design too.",
        ),
        // no firmware helps here, so nothing is offered: the model is what the analyser says it is
        Some(DesignState::UnknownModel) => Some(
            "Its firmware does not know this model, so it leaves the FPGA switched off and cannot capture. Logica's own firmware is made for the DLA-32 Plus and the DLA-16 Plus. If it is one of these, unplug the analyser and plug it in again: the firmware may not have been able to read the model.",
        ),
        _ => None,
    };
    let link = match description.usb2_why.filter(|_| usb2) {
        Some(Usb2Why::NoHost) => Some(
            "It is on USB 2, and Logica's own firmware captures on USB 3 only: no computer answered it on USB 3. Use a USB 3 port and cable, then plug the analyser in again.",
        ),
        Some(Usb2Why::DidNotHold) => Some(
            "It is on USB 2, and Logica's own firmware captures on USB 3 only: the USB 3 link did not hold. Try another USB 3 port or cable, then plug the analyser in again.",
        ),
        Some(Usb2Why::Asked) => Some(
            "It is on USB 2, and Logica's own firmware captures on USB 3 only: it was told to stay on USB 2 (dla_fw usb3 leave). Plug the analyser in again, or run dla_fw usb3 stay.",
        ),
        None => None,
    };
    let starting = (description.design == Some(DesignState::Starting) && !usb2).then_some(
        "Its FPGA design is still starting, which takes a few seconds after plugging in. It is ready in a moment.",
    );
    design.or(link).or(starting).map(str::to_string)
}

/// Whether the firmware says that the design in the FPGA is missing or not one for it, so that
/// writing both again is what helps.
pub fn design_is_wrong(description: &Description) -> bool {
    matches!(
        description.design,
        Some(
            DesignState::Silent
                | DesignState::OtherInterface
                | DesignState::NotAReport
                | DesignState::OtherModel
        )
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ours_wire as wire;

    /// The reply to `0xD0` of a firmware that says these, or does not say at all.
    fn described(link: u8, says: bool, design: u8, why: u8) -> Description {
        let mut reply = [0; 64];
        reply[..3].copy_from_slice(&[0x0A, wire::DESCRIBE, 1]);
        reply[4] = wire::PROTOCOL_VERSION;
        reply[9] = link;
        reply[12] = if says { wire::CAN_SAY_STATE } else { 0 };
        (reply[13], reply[14]) = (design, why);
        wire::parse_describe(&reply).unwrap()
    }

    #[test]
    fn each_state_has_its_sentence() {
        let says = |link, design, why| why_not(&described(link, true, design, why)).unwrap_or_default();
        assert!(says(3, 1, 0).contains("still starting"));
        assert_eq!(says(3, 2, 0), "", "answered: nothing stands in the way");
        assert_eq!(says(3, 0, 0), "", "no supply: not the firmware's verdict");
        assert_eq!(says(3, 9, 0), "", "a state from a later firmware");
        for (design, words) in [
            (3, "does not answer"),
            (4, "does not fit"),
            (5, "not a report"),
            (6, "does not know this model"),
            (7, "the other model"),
        ] {
            assert!(says(3, design, 0).contains(words), "{design}");
            assert!(says(2, design, 1).contains(words), "also on USB 2: {design}");
        }
        for (why, words) in [(1, "no computer answered"), (2, "did not hold"), (3, "usb3 leave")] {
            for design in [1, 2] {
                assert!(says(2, design, why).contains(words), "{why} {design}");
            }
            assert_eq!(says(3, 2, why), "", "a reason means nothing on USB 3");
        }
    }

    #[test]
    fn writing_the_firmware_again_is_offered_for_a_wrong_design_and_not_for_an_unknown_model() {
        for (design, offered) in [(2, false), (3, true), (4, true), (5, true), (6, false), (7, true)] {
            assert_eq!(design_is_wrong(&described(3, true, design, 0)), offered, "{design}");
        }
    }

    #[test]
    fn a_firmware_that_does_not_say_is_not_guessed_about() {
        let old = described(2, false, 3, 1);
        assert_eq!((old.design, old.usb2_why), (None, None), "the bytes mean nothing without the bit");
        assert_eq!(why_not(&old), None);
    }
}
