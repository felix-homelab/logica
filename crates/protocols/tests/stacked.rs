//! Stacked decoders (ADR 0015): a decoder on the output of another one, against the sample
//! captures' answer keys and generated signals, in every batching (`docs/architecture.md`).

#![allow(clippy::cast_possible_truncation)]

mod common;

use common::*;
use logica_core::Level;
use logica_protocols::synth::*;
use logica_protocols::types::*;

// ------------------------------------------------------------------ SPI flash

/// Chip-select frames of a flash on CLK 0, CS 1, MOSI 2, MISO 3 (mode 0, 1 MHz), 1 ms apart.
fn flash_capture(frames: &[(&[u8], &[u8])], roles_with: &[&str]) -> (Loaded, Roles) {
    let rate = 8e6;
    let mut clk = Lane::low(rate);
    let mut cs = Lane::high(rate);
    let mut mosi = Lane::low(rate);
    let mut miso = Lane::low(rate);
    let mut t = 1e-3;
    for (out, inp) in frames {
        t = spi_frame(&mut clk, Some(&mut cs), Some(&mut mosi), Some(&mut miso), t, 1e6, 0, out, inp, true)
            + 1e-3;
    }
    let l = generated(&make_capture(
        "flash",
        rate,
        t,
        vec![(0, "CLK", clk), (1, "CS", cs), (2, "MOSI", mosi), (3, "MISO", miso)],
    ));
    let all = [("clk", 0), ("cs", 1), ("mosi", 2), ("miso", 3)];
    let r =
        all.iter().filter(|(k, _)| roles_with.contains(k)).map(|&(k, c)| (k, Some(c))).collect::<Vec<_>>();
    (l, roles(&r))
}

const ALL: &[&str] = &["clk", "cs", "mosi", "miso"];

fn flash(l: &Loaded, r: &Roles, s: &[(&str, SettingValue)]) -> DecodeResult {
    decode_stacked(l, "spi", r, &Settings::new(), "spi-flash", &settings(s)).unwrap()
}

fn problems(r: &DecodeResult) -> Vec<(&str, ProblemCode)> {
    r.frames.iter().flat_map(|f| f.problems.iter().map(|p| (f.label.as_str(), p.code))).collect()
}

#[test]
fn the_spi_sample_reads_as_flash_commands() {
    // the answer key: JEDEC ID, write enable, read status (WEL set), read 16 bytes at 0x001000
    let l = sample("4_SPI_wrong_mode.demo").unwrap();
    let d = only(&l, "spi", None);
    let r = decode_stacked(&l, "spi", &d.roles, &d.settings, "spi-flash", &Settings::new()).unwrap();
    no_problems(&r);
    assert_eq!(
        titles(&r),
        [
            "Read JEDEC ID: EF 40 18 (Winbond, 128 Mbit)",
            "Write enable",
            "Read status register 1: 0x02 (ready, write enabled)",
            "Read data: 16 bytes from 0x001000",
        ]
    );
    assert_eq!(r.packets.iter().map(|p| at(&l, p, 4)).collect::<Vec<_>>(), [0.15, 0.4, 0.4002, 0.7]);
    let read = &r.packets[3];
    assert_eq!(
        logica_protocols::format::as_text(&read.stream("Data read").unwrap().bytes),
        "MODE 1 UNLOCKED!"
    );
    // the data is under MISO, the command and address under MOSI
    let (mosi, miso) = (role(&d, "mosi").unwrap(), role(&d, "miso").unwrap());
    let of: Vec<&Frame> = r.frames.iter().filter(|f| f.packet == 3).collect();
    assert_eq!((of[0].kind, of[0].label.as_str(), of[0].lane), (FrameKind::Command, "Read data", mosi));
    assert_eq!(
        (of[1].kind, of[1].label.as_str(), of[1].value),
        (FrameKind::Address, "0x001000", Some(4096.0))
    );
    assert_eq!(of.len(), 2 + 16);
    assert!(of[2..].iter().all(|f| f.kind == FrameKind::Data && f.lane == miso));
    assert_eq!(of[2].detail.as_deref(), Some("0x001000: 4D = 77 = 'M'"));
    assert_eq!(of[17].detail.as_deref(), Some("0x00100F: 21 = 33 = '!'"));
    // the address covers its three bytes: it starts where the command ends
    assert!(of[1].start >= of[0].end && of[1].end <= of[2].start);
    assert_eq!(r.notes, ["4 commands: 16 bytes read."]);
    // with the SPI decoder in the wrong mode the commands are not flash commands
    let wrong =
        decode_stacked(&l, "spi", &d.roles, &with(&d, "mode", "0".into()), "spi-flash", &Settings::new())
            .unwrap();
    assert!(count(&wrong, ProblemCode::Protocol) > 0);
    assert_eq!(
        titles(&wrong)[..3],
        ["Unknown command 0x4F", "Read data (cut short)", "Page program (cut short)"]
    );
    assert_eq!(
        wrong.notes[1],
        "Most commands are unknown or cut short. The SPI mode or bit order may be wrong, or the chip is not a NOR flash."
    );
}

#[test]
fn program_and_erase_need_write_enable() {
    let (l, r) = flash_capture(
        &[
            // before anything is known a program is taken as allowed
            (&[0x02, 0x00, 0x20, 0x00, 0xAA, 0xBB], &[]),
            // the latch is spent: this erase is ignored by the flash
            (&[0x20, 0x00, 0x30, 0x00], &[]),
            (&[0x06], &[]),
            (&[0xD8, 0x01, 0x00, 0x00], &[]),
            // a status read says the latch is set although no 06 was seen
            (&[0x05, 0x00], &[0x00, 0x02]),
            (&[0xC7], &[]),
            (&[0x04], &[]),
            (&[0x60], &[]),
            // the volatile status write has its own enable
            (&[0x50], &[]),
            (&[0x01, 0x00], &[]),
            (&[0x01, 0x7C], &[]),
        ],
        ALL,
    );
    let d = flash(&l, &r, &[]);
    assert_eq!(
        titles(&d),
        [
            "Page program: 2 bytes to 0x002000",
            "Sector erase (4 KB) at 0x003000",
            "Write enable",
            "Block erase (64 KB) at 0x010000",
            "Read status register 1: 0x02 (ready, write enabled)",
            "Chip erase",
            "Write disable",
            "Chip erase",
            "Write enable for volatile status",
            "Write status register 1: 00",
            "Write status register 1: 7C",
        ]
    );
    assert_eq!(
        problems(&d),
        [
            ("Sector erase (4 KB)", ProblemCode::Protocol),
            ("Chip erase", ProblemCode::Protocol),
            ("Write status register 1", ProblemCode::Protocol)
        ]
    );
    let why = &d.frames.iter().find(|f| !f.problems.is_empty()).unwrap().problems[0].message;
    assert!(why.starts_with("No write enable (06) came before this, so the flash ignores it."), "{why}");
    assert_eq!(d.packets[0].stream("Data written").unwrap().bytes, [0xAA, 0xBB]);
    assert_eq!(d.notes, ["11 commands: 2 bytes programmed, 4 erases."]);
}

#[test]
fn addresses_have_four_bytes_after_b7_or_by_setting() {
    let frames: &[(&[u8], &[u8])] = &[
        (&[0x03, 0x01, 0x02, 0x03, 0, 0], &[0, 0, 0, 0, 0x11, 0x22]),
        (&[0xB7], &[]),
        (&[0x03, 0x01, 0x02, 0x03, 0x04, 0, 0], &[0, 0, 0, 0, 0, 0x33, 0x44]),
        (&[0xE9], &[]),
        (&[0x0B, 0x00, 0x00, 0x10, 0, 0], &[0, 0, 0, 0, 0, 0x55]),
        // the commands with an address of four bytes whatever the mode
        (&[0x13, 0x00, 0x00, 0x00, 0x08, 0], &[0, 0, 0, 0, 0, 0x66]),
    ];
    let (l, r) = flash_capture(frames, ALL);
    let d = flash(&l, &r, &[]);
    assert_eq!(
        titles(&d),
        [
            "Read data: 2 bytes from 0x010203",
            "Enter 4-byte address mode",
            "Read data: 2 bytes from 0x01020304",
            "Exit 4-byte address mode",
            "Fast read: 1 byte from 0x000010",
            "Read data (4-byte address): 1 byte from 0x00000008",
        ]
    );
    no_problems(&d);
    // the dummy byte of a fast read is named, and is not data
    let fast: Vec<&str> = d.frames.iter().filter(|f| f.packet == 4).map(|f| f.label.as_str()).collect();
    assert_eq!(fast, ["Fast read", "0x000010", "dummy", "55"]);
    // a capture that starts in 4-byte mode
    let d = flash(&l, &r, &[("addressBytes", "4".into())]);
    assert_eq!(titles(&d)[0], "Read data: 1 byte from 0x01020300");
}

#[test]
fn what_cannot_be_read_says_why() {
    let frames: &[(&[u8], &[u8])] = &[
        // cut short in the address
        (&[0x03, 0x00, 0x10], &[]),
        // not a flash command
        (&[0x77, 0x01], &[]),
        // data on four lines
        (&[0x6B, 0x00, 0x00, 0x00, 0, 0xA5, 0x5A], &[]),
        (&[0xEB, 0x12, 0x34], &[]),
        (&[0x9F, 0, 0, 0], &[0, 0x00, 0x40, 0x30]),
    ];
    let (l, r) = flash_capture(frames, ALL);
    let d = flash(&l, &r, &[]);
    assert_eq!(
        titles(&d),
        [
            "Read data (cut short)",
            "Unknown command 0x77",
            "Fast read, quad output at 0x000000",
            "Fast read, quad I/O",
            "Read JEDEC ID: 00 40 30",
        ]
    );
    assert_eq!(problems(&d), [("Read data", ProblemCode::Incomplete), ("77 ?", ProblemCode::Protocol)]);
    let cut = &d.frames[0].problems[0].message;
    assert_eq!(
        cut,
        "Read data needs an address of 3 bytes; the frame ended after 2 of them, so the flash ignores it."
    );
    let lines: Vec<&Frame> = d.frames.iter().filter(|f| f.label == "4 lines").collect();
    assert_eq!(lines.len(), 2);
    assert!(lines[0].detail.as_deref().unwrap().contains("four lines at once"));
    assert_eq!(
        d.notes,
        [
            "5 commands.",
            "2 commands sent data on two or four lines at once. An SPI decoder reads one line each way, so that data is not decoded."
        ]
    );
    let id: Vec<&str> = d
        .frames
        .iter()
        .filter(|f| f.packet == 4 && f.kind == FrameKind::Field)
        .map(|f| f.detail.as_deref().unwrap())
        .collect();
    assert_eq!(
        id,
        ["Manufacturer 0x00: not one this decoder knows", "Memory type 0x40", "Capacity code 0x30"]
    );
}

#[test]
fn the_spi_decoder_must_fit_a_flash() {
    let frames: &[(&[u8], &[u8])] =
        &[(&[0x9F, 0, 0, 0], &[0, 0xC2, 0x20, 0x16]), (&[0x03, 0, 0, 0, 0], &[0, 0, 0, 0, 7])];
    // without MISO the commands are read and the answers are a problem that says why
    let (l, r) = flash_capture(frames, &["clk", "cs", "mosi"]);
    let d = flash(&l, &r, &[]);
    assert_eq!(titles(&d), ["Read JEDEC ID", "Read data from 0x000000"]);
    assert_eq!(count(&d, ProblemCode::Incomplete), 2);
    assert!(d.frames.iter().any(|f| f.problems.iter().any(|p| p.message.contains("no channel for MISO"))));
    // without MOSI there are no commands
    let (l, r) = flash_capture(frames, &["clk", "cs", "miso"]);
    let e = decode_stacked(&l, "spi", &r, &Settings::new(), "spi-flash", &Settings::new()).unwrap_err();
    assert_eq!(e, "Flash commands are sent on MOSI. Give the SPI decoder a channel for MOSI.");
    // words of 16 bits are not bytes
    let (l, r) = flash_capture(frames, ALL);
    let wide = settings(&[("wordSize", 16.0.into())]);
    let e = decode_stacked(&l, "spi", &r, &wide, "spi-flash", &Settings::new()).unwrap_err();
    assert_eq!(e, "Flash commands are bytes. Set the SPI decoder to 8 bits per word; it has 16.");
    // without chip select the commands are split at the pauses, and a note says so
    let (l, r) = flash_capture(frames, &["clk", "mosi", "miso"]);
    let d = flash(&l, &r, &[]);
    assert_eq!(
        titles(&d),
        ["Read JEDEC ID: C2 20 16 (Macronix, 32 Mbit)", "Read data: 1 byte from 0x000000"]
    );
    assert!(d.notes.iter().any(|n| n.starts_with("The SPI decoder has no chip select")), "{:?}", d.notes);
    // a capture without any SPI frame
    let quiet = generated(&make_capture(
        "quiet",
        1e6,
        0.01,
        vec![(0, "CLK", Lane::low(1e6)), (1, "CS", Lane::new(1e6, Level::High)), (2, "MOSI", Lane::low(1e6))],
    ));
    let d = flash(&quiet, &roles(&[("clk", Some(0)), ("cs", Some(1)), ("mosi", Some(2))]), &[]);
    assert_eq!(
        d.notes,
        ["The SPI decoder has no frame with a byte on MOSI, so there is no command to read."]
    );
    assert!(d.frames.is_empty() && d.packets.is_empty());
}
