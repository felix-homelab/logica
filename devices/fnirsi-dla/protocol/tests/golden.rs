// SPDX-License-Identifier: Apache-2.0

//! `golden/held.hex`: the words of a design that keeps samples from before its trigger (ADR 0028), as
//! they go over the link. They are fixed: the gateware is built to them, and the readers of older
//! versions were run on this very file (`docs/packed-stream.md`, "Older and newer readers").

use logica_fnirsi_dla_protocol::design::{Report, RingCaps, Status, TriggerState, fast_needed};
use logica_fnirsi_dla_protocol::fpga::rate_word;
use logica_fnirsi_dla_protocol::packed::{About, Block, Decoder, Hold, PackedError, Width, crc32};
use logica_fnirsi_dla_protocol::settings::{Keep, StartSettings, start, start_settings};

/// The words after `name` in the file.
fn golden(name: &str) -> Vec<u32> {
    let line =
        include_str!("golden/held.hex").lines().find_map(|line| line.strip_prefix(name)?.strip_prefix(':'));
    let words = line.unwrap_or_else(|| panic!("no line {name}"));
    words.split_whitespace().map(|word| u32::from_str_radix(word, 16).unwrap()).collect()
}

#[test]
fn the_report_with_its_status_is_the_one_in_the_file() {
    let mut report = fast_needed(false, true);
    report.features.ring = Some(RingCaps { most_units: 1_536 });
    let status = Status {
        start: 0xA55A,
        trigger_table: 0xA55A,
        outputs: 0,
        outputs_on: 0,
        trigger: TriggerState::Waiting,
        level: 1,
        refused: 0,
    };
    let words = [&report.encode().unwrap()[..], &status.encode()].concat();
    assert_eq!(words, golden("report"));
    assert!(words.len() <= 64, "one frame");
    assert_eq!(Report::decode(&words), Ok(report.clone()));
    assert_eq!(Report::status(&words), Ok(status));
    // the field takes nothing else with it: without it the report is the one of before
    report.features.ring = None;
    assert_eq!(report, fast_needed(false, true));
}

#[test]
fn the_start_is_the_one_in_the_file() {
    let settings = StartSettings { lanes: 0xFF, wait_for_table: true, nonce: 0xA55A };
    let twelve = start(rate_word(4, Width::W8), 226, None, None, 0, settings);
    let keep = Keep::at_least(31_250_000, RingCaps { most_units: 1_536 });
    let words = golden("start");
    assert_eq!(keep.start(twelve)[..], words);
    assert_eq!((start_settings(&words), Keep::from_start(&words)), (settings, Some(keep)));
}

#[test]
fn the_block_about_the_capture_is_the_one_in_the_file() {
    let words = golden("about");
    let mut block: Block = [0; 256];
    block[..words.len()].copy_from_slice(&words);
    block[254] = 6;
    block[255] = 0x2C27_4047;
    assert_eq!(crc32(&block[..255]), block[255]);
    let about = About::read(&block).unwrap();
    assert_eq!(about.block(), block);
    assert_eq!((about.hold, about.first_block), (Hold::Fired { at: 0x1_89AB_C123 }, 0x8000_0001));
    assert_eq!(
        Decoder::new(Width::W8).take(&block, &mut |_| {}),
        Err(PackedError::Unknown { flags: 0x40 }),
        "a reader that did not ask"
    );
}
