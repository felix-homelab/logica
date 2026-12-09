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

#[test]
fn a_flash_is_recognised_in_what_the_spi_decoder_read_and_says_why() {
    let l = sample("4_SPI_wrong_mode.demo").unwrap();
    let d = only(&l, "spi", None);
    let f = recognise(&l, "spi", &d.roles, &d.settings, "spi-flash");
    assert_eq!(
        (f.found, f.because.as_str()),
        (
            true,
            "All 4 transfers start with a flash command (25-series) and have the bytes that command needs."
        )
    );
    assert!(f.settings.is_empty());
    // in the wrong SPI mode the bytes are other bytes
    let wrong = with(&d, "mode", if t(&d, "mode") == "0" { "1" } else { "0" }.into());
    let f = recognise(&l, "spi", &d.roles, &wrong, "spi-flash");
    assert!(!f.found, "{}", f.because);
    assert!(
        f.because.starts_with("Only ") && f.because.ends_with("the SPI mode or bit order is wrong."),
        "{}",
        f.because
    );

    // one unknown command in five is a command this decoder does not have
    let ok: (&[u8], &[u8]) = (&[0x06], &[0]);
    let odd: (&[u8], &[u8]) = (&[0xE7, 1, 2], &[0, 0, 0]);
    let (l, r) = flash_capture(&[ok, ok, ok, ok, odd], ALL);
    let f = recognise(&l, "spi", &r, &Settings::new(), "spi-flash");
    assert_eq!(
        (f.found, f.because.as_str()),
        (
            true,
            "4 of 5 transfers start with a flash command (25-series) and have the bytes that command needs."
        )
    );
    // two in five is another chip
    let (l, r) = flash_capture(&[ok, ok, ok, odd, odd], ALL);
    assert!(!recognise(&l, "spi", &r, &Settings::new(), "spi-flash").found);
    // one transfer does not tell, and neither does none
    let (l, r) = flash_capture(&[ok], ALL);
    let f = recognise(&l, "spi", &r, &Settings::new(), "spi-flash");
    assert_eq!(
        (f.found, f.because.as_str()),
        (false, "There is only one transfer, which is too little to tell a flash from another SPI chip.")
    );
    let (l, r) = flash_capture(&[], ALL);
    let f = recognise(&l, "spi", &r, &Settings::new(), "spi-flash");
    assert_eq!(
        (f.found, f.because.as_str()),
        (false, "The SPI decoder has no byte on MOSI, so there is no command to look at.")
    );
    // an SPI decoder that cannot carry flash commands says what it needs
    let (l, r) = flash_capture(&[ok, ok], &["clk", "cs", "miso"]);
    let f = recognise(&l, "spi", &r, &Settings::new(), "spi-flash");
    assert_eq!(
        (f.found, f.because.as_str()),
        (false, "Flash commands are sent on MOSI. Give the SPI decoder a channel for MOSI.")
    );
}

// ------------------------------------------------------------------ I2C EEPROM

fn w(address: u8, data: &[u8]) -> I2cTransfer {
    I2cTransfer { address, read: false, data: data.to_vec(), nack: false }
}

fn r(address: u8, data: &[u8]) -> I2cTransfer {
    I2cTransfer { address, read: true, data: data.to_vec(), nack: false }
}

fn nobody(address: u8) -> I2cTransfer {
    I2cTransfer { address, read: false, data: Vec::new(), nack: true }
}

/// Transactions on SCL 0 and SDA 1 at 100 kHz, each starting `gap_ms` after the one before ended.
fn eeprom_capture(transactions: &[(f64, Vec<I2cTransfer>)]) -> Loaded {
    let rate = 2e6;
    let mut scl = Lane::high(rate);
    let mut sda = Lane::high(rate);
    let mut t = 1e-3;
    for (gap_ms, x) in transactions {
        t = i2c_transaction(&mut scl, &mut sda, t + gap_ms * 1e-3, 100e3, x);
    }
    generated(&make_capture("eeprom", rate, t + 1e-3, vec![(0, "SCL", scl), (1, "SDA", sda)]))
}

fn eeprom(l: &Loaded, s: &[(&str, SettingValue)]) -> DecodeResult {
    let wires = roles(&[("scl", Some(0)), ("sda", Some(1))]);
    decode_stacked(l, "i2c", &wires, &Settings::new(), "i2c-eeprom", &settings(s)).unwrap()
}

fn details(r: &DecodeResult, packet: u64) -> Vec<&str> {
    r.frames.iter().filter(|f| f.packet == packet).map(|f| f.detail.as_deref().unwrap_or("")).collect()
}

#[test]
fn the_i2c_sample_reads_as_an_eeprom_write_and_read() {
    // the answer key: OPEN SESAME written to 0x0010 at 0.25 s and read back at 0.5 s; the
    // transfers to 0x27 and 0x48 are other chips
    let l = sample("3_I2C_bus.demo").unwrap();
    let d = only(&l, "i2c", None);
    let r = decode_stacked(&l, "i2c", &d.roles, &d.settings, "i2c-eeprom", &Settings::new()).unwrap();
    no_problems(&r);
    assert_eq!(titles(&r), ["Write 11 bytes to 0x0010", "Read 11 bytes from 0x0010"]);
    assert_eq!(r.packets.iter().map(|p| at(&l, p, 2)).collect::<Vec<_>>(), [0.25, 0.5]);
    let text = |p: &Packet, label: &str| logica_protocols::format::as_text(&p.stream(label).unwrap().bytes);
    assert_eq!(text(&r.packets[0], "Written to 0x50"), "OPEN SESAME");
    assert_eq!(text(&r.packets[1], "Read from 0x50"), "OPEN SESAME");
    // the address covers its two bytes, and every data byte knows where in the memory it is
    let of: Vec<&Frame> = r.frames.iter().filter(|f| f.packet == 1).collect();
    assert_eq!((of[0].kind, of[0].label.as_str(), of[0].value), (FrameKind::Address, "0x0010", Some(16.0)));
    assert_eq!(of.len(), 1 + 11);
    assert_eq!(of[1].detail.as_deref(), Some("0x0010: 4F = 79 = 'O'"));
    assert_eq!(of[11].detail.as_deref(), Some("0x001A: 45 = 69 = 'E'"));
    assert!(of.iter().all(|f| f.lane == role(&d, "sda").unwrap()));
    assert_eq!(r.notes, ["1 write (11 bytes) and 1 read (11 bytes) at 0x50."]);
    // as a chip with one address byte the second address byte is taken for data
    let small = settings(&[("memory", "24c02".into())]);
    let r = decode_stacked(&l, "i2c", &d.roles, &d.settings, "i2c-eeprom", &small).unwrap();
    assert_eq!(titles(&r), ["Write 12 bytes to 0x00", "Write 1 byte to 0x00, Read 11 bytes from 0x01"]);
}

#[test]
fn the_address_pointer_carries_over_from_one_transaction_to_the_next() {
    let l = eeprom_capture(&[
        // a read before any address was written
        (1.0, vec![r(0x50, &[0xEE])]),
        // set the address, then read in a transaction of its own, and go on reading
        (1.0, vec![w(0x50, &[0x01, 0xFE])]),
        (1.0, vec![r(0x50, &[1, 2, 3])]),
        (1.0, vec![r(0x50, &[4])]),
        // a second EEPROM keeps its own pointer; another chip is left out
        (1.0, vec![w(0x51, &[0x00, 0x00]), r(0x51, &[9])]),
        (1.0, vec![w(0x48, &[0x00]), r(0x48, &[0x19, 0x80])]),
        (1.0, vec![r(0x50, &[5])]),
        (1.0, vec![r(0x51, &[8])]),
    ]);
    let d = eeprom(&l, &[]);
    assert_eq!(
        titles(&d),
        [
            "Read 1 byte (address not known)",
            "Set address 0x01FE",
            "Read 3 bytes from 0x01FE",
            "Read 1 byte from 0x0201",
            "Read 1 byte from 0x0000",
            "Read 1 byte from 0x0202",
            "Read 1 byte from 0x0001",
        ]
    );
    no_problems(&d);
    assert_eq!(details(&d, 0), ["EE = 238 = '·', at an address set before the capture began"]);
    assert_eq!(details(&d, 2), ["0x01FE: 01 = 1 = '·'", "0x01FF: 02 = 2 = '·'", "0x0200: 03 = 3 = '·'"]);
    assert_eq!(
        d.notes,
        [
            "0 writes (0 bytes) and 6 reads (8 bytes) at 0x50 and 0x51.",
            "1 read came before any address was written in this capture, so where in the memory it is from is not known."
        ]
    );
    // only the chosen one
    let d = eeprom(&l, &[("address", 81.0.into())]);
    assert_eq!(titles(&d), ["Read 1 byte from 0x0000", "Read 1 byte from 0x0001"]);
}

#[test]
fn a_busy_eeprom_is_not_a_problem_and_an_absent_one_is() {
    let l = eeprom_capture(&[
        // nobody answers, and nothing was written before: a problem
        (1.0, vec![nobody(0x50)]),
        (1.0, vec![w(0x50, &[0x00, 0x20, 0xAA, 0xBB])]),
        // the master asks while the EEPROM stores the write
        (1.0, vec![nobody(0x50)]),
        (1.0, vec![nobody(0x50)]),
        (1.0, vec![w(0x50, &[])]),
        // from here on it answers at once
        (1.0, vec![w(0x50, &[0x00, 0x20]), r(0x50, &[0xAA, 0xBB])]),
    ]);
    let d = eeprom(&l, &[]);
    assert_eq!(
        titles(&d),
        [
            "No answer at 0x50",
            "Write 2 bytes to 0x0020",
            "Busy",
            "Busy",
            "Answered, no data",
            "Read 2 bytes from 0x0020"
        ]
    );
    assert_eq!(problems(&d), [("no answer", ProblemCode::Protocol)]);
    assert!(d.frames[0].problems[0].message.starts_with("No EEPROM answered at 0x50."));
    let busy: Vec<&Frame> = d.frames.iter().filter(|f| f.label == "busy").collect();
    assert_eq!(busy.len(), 2);
    assert!(busy[0].detail.as_deref().unwrap().contains("1 ms after the write"), "{:?}", busy[0].detail);
    let ready = d.frames.iter().find(|f| f.label == "ready").unwrap();
    assert!(
        ready.detail.as_deref().unwrap().ends_with("after the write; it did not answer 2 times before."),
        "{:?}",
        ready.detail
    );
    assert_eq!(d.notes[0], "1 write (2 bytes) and 1 read (2 bytes) at 0x50.");
    assert!(d.notes[1].starts_with("After a write the EEPROM was busy for up to 3."), "{:?}", d.notes);
    assert!(d.notes[1].ends_with("ms and did not answer 2 times."), "{:?}", d.notes);
}

#[test]
fn a_write_past_the_end_of_a_page_is_marked_when_the_page_size_is_given() {
    // six bytes from 0x001D with pages of 32 bytes: three fit, three wrap to 0x0000
    let l =
        eeprom_capture(&[(1.0, vec![w(0x50, &[0x00, 0x1D, 1, 2, 3, 4, 5, 6])]), (6.0, vec![r(0x50, &[7])])]);
    let d = eeprom(&l, &[("pageSize", 32.0.into())]);
    assert_eq!(titles(&d), ["Write 6 bytes to 0x001D", "Read 1 byte from 0x0003"]);
    assert_eq!(problems(&d), [("04", ProblemCode::Protocol)]);
    let why = &d.frames.iter().find(|f| !f.problems.is_empty()).unwrap().problems[0].message;
    assert_eq!(
        why,
        "This byte is past the end of the 32-byte page that starts at 0x0000. The EEPROM wraps to the start of the page and writes it to 0x0000, over what was there."
    );
    assert_eq!(
        details(&d, 0)[3..],
        ["0x001F: 03 = 3 = '·'", "0x0000: 04 = 4 = '·'", "0x0001: 05 = 5 = '·'", "0x0002: 06 = 6 = '·'"]
    );
    // without a page size nothing is known to wrap
    let d = eeprom(&l, &[]);
    no_problems(&d);
    assert_eq!(titles(&d)[1], "Read 1 byte from 0x0023");
}

#[test]
fn small_chips_keep_address_bits_in_the_device_address() {
    // a 24C08: 0x50 to 0x53 are one chip, the low two bits are the top of the memory address
    let l = eeprom_capture(&[
        (1.0, vec![w(0x52, &[0x10, 0xAB])]),
        (6.0, vec![w(0x53, &[0xFF]), r(0x53, &[1, 2])]),
        // a write cut short in a chip with two address bytes
        (1.0, vec![w(0x54, &[0x00])]),
    ]);
    let d = eeprom(&l, &[("memory", "24c08".into())]);
    assert_eq!(titles(&d), ["Write 1 byte to 0x210", "Read 2 bytes from 0x3FF", "Set address 0x000"]);
    // the read runs over the end of the memory and goes on at its start
    assert_eq!(details(&d, 1)[1..], ["0x3FF: 01 = 1 = '·'", "0x000: 02 = 2 = '·'"]);
    assert_eq!(d.notes, ["1 write (1 byte) and 1 read (2 bytes) at 0x50 and 0x54."]);
    let d = eeprom(&l, &[("address", 84.0.into())]);
    assert_eq!(titles(&d), ["Address cut short"]);
    assert_eq!(problems(&d), [("address cut short", ProblemCode::Incomplete)]);
    assert!(d.frames[0].problems[0].message.starts_with("The write ended after 1 of 2 address bytes"));
    // nothing for an EEPROM
    let d = eeprom(&l, &[("address", 32.0.into())]);
    assert_eq!(
        d.notes,
        ["The I2C decoder has no transfer to 0x20. Check the address this decoder is set to."]
    );
    let other = eeprom_capture(&[(1.0, vec![w(0x48, &[0x00]), r(0x48, &[0x19, 0x80])])]);
    let d = eeprom(&other, &[]);
    assert!(d.frames.is_empty() && d.packets.is_empty());
    assert_eq!(
        d.notes,
        [
            "The I2C decoder has no transfer to an EEPROM address (0x50 to 0x57). If the EEPROM is somewhere else, set its address."
        ]
    );
}

#[test]
fn an_eeprom_is_recognised_by_its_address_and_the_length_of_its_memory_address() {
    let wires = roles(&[("scl", Some(0)), ("sda", Some(1))]);
    let look = |l: &Loaded| recognise(l, "i2c", &wires, &Settings::new(), "i2c-eeprom");
    // the sample: a write, then an address of two bytes and a read
    let l = sample("3_I2C_bus.demo").unwrap();
    let d = only(&l, "i2c", None);
    let f = recognise(&l, "i2c", &d.roles, &d.settings, "i2c-eeprom");
    assert_eq!(
        (f.found, f.because.as_str()),
        (
            true,
            "0x50 answered 2 writes and 1 read; 0x50 to 0x57 is where 24-series EEPROMs answer. The address before each read is two bytes, as for a 24C32 and larger."
        )
    );
    assert_eq!(f.settings, settings(&[("memory", "24c32".into())]));

    // one address byte before the read: a small chip, and the settings to add it with say so
    let l = eeprom_capture(&[(0.0, vec![w(0x51, &[0x10]), r(0x51, &[1, 2, 3])])]);
    let f = look(&l);
    assert!(f.found && f.because.contains("The address before each read is one byte"), "{}", f.because);
    assert_eq!(f.settings, settings(&[("memory", "24c02".into())]));
    // those settings read it right
    assert_eq!(
        titles(&decode_stacked(&l, "i2c", &wires, &Settings::new(), "i2c-eeprom", &f.settings).unwrap()),
        ["Read 3 bytes from 0x10"]
    );

    // only a write: an EEPROM by its address, the size a guess
    let l = eeprom_capture(&[(0.0, vec![w(0x50, &[0, 0x10, 7])])]);
    let f = look(&l);
    assert!(f.found && f.because.ends_with("so the memory size is a guess: check it."), "{}", f.because);
    assert!(f.settings.is_empty());

    // other chips, and an address where nothing answers
    let l = eeprom_capture(&[(0.0, vec![w(0x48, &[0])]), (1.0, vec![r(0x27, &[0xFF])])]);
    let f = look(&l);
    assert_eq!(
        (f.found, f.because.as_str()),
        (false, "No transfer is to an address from 0x50 to 0x57, where 24-series EEPROMs answer.")
    );
    let l = eeprom_capture(&[(0.0, vec![nobody(0x50)]), (1.0, vec![nobody(0x53)])]);
    let f = look(&l);
    assert_eq!(
        (f.found, f.because.as_str()),
        (false, "Nothing answered at 0x50 and 0x53, so there is no EEPROM transfer to read.")
    );
}
