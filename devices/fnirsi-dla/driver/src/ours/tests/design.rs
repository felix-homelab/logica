//! Asking the design for its report through the firmware, and the relay's arming time: against
//! the firmware's own command code, as the firmware of this change and as the one installed
//! today, which has neither.

use super::*;

/// A report as the fast design would send it, longer than one reply holds.
pub(crate) fn fast_report() -> Report {
    use crate::design::{Memory, Mode};
    Report {
        name: "fast pattern through the memory".to_string(),
        version: [0, 1, 0],
        base_rate_hz: 1_000_000_000,
        most_divide: crate::fpga_wire::MOST_DIVIDE,
        modes: vec![
            Mode { lanes: 4, needs_memory: true, least_divide: 1, only_top: false, folds: false },
            Mode { lanes: 8, needs_memory: true, least_divide: 2, only_top: false, folds: false },
            Mode { lanes: 16, needs_memory: true, least_divide: 4, only_top: false, folds: false },
            Mode { lanes: 32, needs_memory: false, least_divide: 8, only_top: false, folds: false },
        ],
        packs: Vec::new(),
        inputs: 32,
        any_inputs: true,
        window_words: Some(4_096),
        memory: Some(Memory { present: true, calibrated: true, mebibytes: 512 }),
        rates_offered: None,
        features: Default::default(),
    }
}

#[test]
fn the_design_is_asked_for_its_report_with_the_block_on_only_meanwhile() {
    let mut fake = Fake::new(MODEL_DLA32);
    let words = fast_report().encode().unwrap();
    assert!(4 * words.len() > usize::from(wire::HSPI_PIECE_BYTES), "the report takes more than one reply");
    fake.chip.report = Some(words);
    let mut firmware = Firmware::identify(&mut fake).unwrap();
    assert!(firmware.asks_design() && firmware.relays_on_short_path());
    assert_eq!(firmware.design_report().unwrap(), Some(Ok(fast_report())));
    assert_eq!(fake.chip.sent, vec![(crate::fpga_wire::DESCRIBE, vec![0]); 2], "until two answers agree");
    assert_eq!(fake.chip.link, None, "the block is off again");
}

#[test]
fn a_design_from_before_the_report_or_one_that_takes_nothing_gives_no_report() {
    // it takes the frame and sends nothing
    let mut fake = Fake::new(MODEL_DLA32);
    let mut firmware = Firmware::identify(&mut fake).unwrap();
    assert_eq!(firmware.design_report().unwrap(), None);
    assert_eq!(fake.chip.sent.len(), 4, "asked a limited number of times");
    assert_eq!(fake.chip.link, None);
}

#[test]
fn an_answer_that_is_not_a_readable_report_says_why() {
    // the stream design's block in answer: not a report
    let mut fake = Fake::new(MODEL_DLA32);
    fake.chip.report = Some(vec![0x4C50_0100, 7, 8, 9]);
    let mut firmware = Firmware::identify(&mut fake).unwrap();
    assert!(matches!(firmware.design_report(), Ok(Some(Err(ReportError::NotAReport { .. })))));

    // a report damaged on the way
    let mut words = fast_report().encode().unwrap();
    words[4] ^= 1;
    let mut fake = Fake::new(MODEL_DLA32);
    fake.chip.report = Some(words);
    let mut firmware = Firmware::identify(&mut fake).unwrap();
    assert!(matches!(firmware.design_report(), Ok(Some(Err(ReportError::Damaged { .. })))));

    // a report that says it is longer than a frame holds is read no further than that
    let mut fake = Fake::new(MODEL_DLA32);
    fake.chip.report = Some(vec![0x4452_0100, u32::MAX]);
    let mut firmware = Firmware::identify(&mut fake).unwrap();
    assert!(matches!(firmware.design_report(), Ok(Some(Err(ReportError::Malformed(_))))));
}

#[test]
fn the_installed_firmware_is_not_asked_and_takes_no_arming_time() {
    let mut fake = Fake::new(MODEL_DLA32);
    fake.chip.report = Some(fast_report().encode().unwrap());
    fake.installed = true;
    fake.commands.set_link(logica_dla_firmware::commands::LINK_USB3);
    {
        let mut firmware = Firmware::identify(&mut fake).unwrap();
        assert!(firmware.relays_until_stopped(), "it relays until stopped");
        assert!(!firmware.asks_design() && !firmware.relays_on_short_path());
        assert_eq!(firmware.design_report().unwrap(), None);
        assert_eq!(firmware.ask_design(20).unwrap(), None);
        assert!(!firmware.set_relay_arming(17), "no arming time for a relay without the short path");
    }
    assert!(fake.chip.sent.is_empty() && fake.chip.link.is_none(), "nothing went to the FPGA");
    // asked anyway, it refuses the command as one it does not know
    let mut reply = Vec::new();
    (&mut fake).send(&wire::hspi_ask(20)).unwrap();
    reply.extend((&mut fake).receive(Duration::ZERO).unwrap().unwrap());
    assert_eq!(wire::parse_hspi_ask(&reply), Err(wire::Error::Refused(wire::Refused::Malformed)));
}

#[test]
fn a_relay_carries_the_arming_time_to_firmware_with_the_short_path() {
    let relay = |fake: &mut Fake, tenths: u8| {
        fake.commands.set_link(logica_dla_firmware::commands::LINK_USB3);
        let mut firmware = Firmware::identify(&mut *fake).unwrap();
        firmware.hspi_start(wire::HSPI_CFG_TOGGLE, wire::HSPI_AUX_PLAIN).unwrap();
        let set = firmware.set_relay_arming(tenths);
        // the fake plays no stream: the relay ends at once
        let _ = firmware.relay_until(4, None, 1_000, Duration::ZERO, &mut |_| false);
        set
    };
    let mut fake = Fake::new(MODEL_DLA32);
    assert!(relay(&mut fake, 17));
    assert_eq!(fake.streams.last().map(|stream| stream.arm_tenths), Some(17));
    let mut fake = Fake::new(MODEL_DLA32);
    assert!(relay(&mut fake, 0));
    assert_eq!(fake.streams.last().map(|stream| stream.arm_tenths), Some(0), "0: nothing is asked");
    let mut fake = Fake::new(MODEL_DLA32);
    fake.installed = true;
    assert!(!relay(&mut fake, 17));
    assert_eq!(fake.streams.last().map(|stream| stream.arm_tenths), Some(0));
}
