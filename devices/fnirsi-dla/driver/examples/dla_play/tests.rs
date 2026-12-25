//! The whole way without hardware: the steps, the board's side of an upload, and signals as the
//! analyser would see them, right and with faults put in.

#![allow(clippy::cast_precision_loss, clippy::cast_possible_truncation, clippy::cast_sign_loss)]

use std::io::{Read, Write};

use logica_core::store::Level;
use logica_protocols::synth::{GenCapture, Lane, make_capture};

use super::board::Board;
use super::play::{Steps, difference, line_up, same_but_for_durations};
use super::signals::{SIGNALS, Signal};

/// The most the board takes with one of its ports driven (`play.h`).
const MOST_STEPS: usize = 65_468;

/// The steps as an analyser with its own clock and start sees them on eight inputs, with single steps
/// late as the board sends them.
fn seen(steps: &Steps, rate: f64) -> GenCapture {
    let per_step = rate / f64::from(steps.step_hz) * (1.0 - 10e-6);
    let mut lanes: Vec<Lane> = (0..8)
        .map(|n| Lane::new(rate, if steps.words[0] >> n & 1 == 1 { Level::High } else { Level::Low }))
        .collect();
    for k in 1..steps.words.len() {
        let late = if k % 7 == 3 { 13e-9 * rate } else { 0.0 };
        for (n, lane) in lanes.iter_mut().enumerate() {
            if (steps.words[k] ^ steps.words[k - 1]) >> n & 1 == 1 {
                lane.edges.push((0.137 * rate + k as f64 * per_step + late).ceil() as u64);
            }
        }
    }
    GenCapture {
        title: "seen".into(),
        rate,
        sample_count: 0,
        channels: (0..).zip(lanes).map(|(n, lane)| (n, format!("IN{n}"), lane)).collect(),
    }
}

fn signal(name: &str) -> &'static Signal {
    SIGNALS.iter().find(|signal| signal.name == name).unwrap()
}

/// Plays a signal in thought, after `fault` had its way with the steps.
fn played(signal: &Signal, fault: impl FnOnce(&mut Steps)) -> Result<String, String> {
    let original = signal.capture()?;
    let mut steps = Steps::of(&original, signal.step_hz)?;
    fault(&mut steps);
    let captured = line_up(&original, &steps, &seen(&steps, signal.rate_hz()))?;
    difference(&original, &captured, signal.step_hz)
}

#[test]
fn every_signal_comes_back_as_it_was_and_fits_the_board() {
    let mut wrong = Vec::new();
    for signal in SIGNALS {
        assert!(
            240_000_000u32.is_multiple_of(signal.step_hz) && (10_000..=30_000_000).contains(&signal.step_hz)
        );
        let steps = Steps::of(&signal.capture().unwrap(), signal.step_hz).unwrap();
        assert!(steps.words.len() <= MOST_STEPS && steps.words.len().is_multiple_of(4), "{}", signal.name);
        assert!(steps.inputs <= 0xf, "{}: IN0 to IN3 are enough", signal.name);
        if let Err(why) = played(signal, |_| {}) {
            wrong.push(format!("{}: {why}", signal.name));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn one_wrong_bit_is_found() {
    // the fourth data bit of the first byte, 'L': 34.7 steps a bit, after 50 bits of pause
    let why = played(signal("uart"), |steps| {
        let from = (54.0 * 4e6 / 115_200.0) as usize + 1;
        steps.words[from..from + 34].iter_mut().for_each(|word| *word ^= 1);
    })
    .unwrap_err();
    assert!(why.starts_with("frame 1 of "), "{why}");
    let why = played(signal("spi"), |steps| {
        let at = steps.words.iter().rposition(|word| word & 1 == 1).unwrap();
        steps.words[at - 6..at + 3].iter_mut().for_each(|word| *word ^= 8);
    })
    .unwrap_err();
    assert!(why.contains(" instead of "), "{why}");
}

#[test]
fn a_signal_that_goes_on_late_is_found() {
    // every byte is right, but the second line comes 10 us late
    let why = played(signal("uart"), |steps| {
        let last = steps.words.iter().rposition(|word| word & 1 == 0).unwrap();
        let idle =
            (0..last).rev().find(|&k| steps.words[k - 100..k].iter().all(|word| word & 1 == 1)).unwrap();
        steps.words.splice(idle..idle, [1; 40]);
    })
    .unwrap_err();
    assert!(why.contains("ns from its place"), "{why}");
}

#[test]
fn what_cannot_be_lined_up_is_refused() {
    let original = signal("uart").capture().unwrap();
    let steps = Steps::of(&original, 4_000_000).unwrap();
    let mut still = seen(&steps, 50e6);
    still.channels[0].2.edges.clear();
    assert!(line_up(&original, &steps, &still).unwrap_err().contains("wired"));
    let mut early = seen(&steps, 50e6);
    early.channels[0].2.edges.insert(0, 3);
    assert!(line_up(&original, &steps, &early).unwrap_err().contains("before the signal"));
}

#[test]
fn levels_go_to_the_nearest_step() {
    let mut lane = Lane::low(1000.0);
    lane.set(0.004, 1u8);
    lane.set(0.0125, 0u8);
    let capture = make_capture("", 1000.0, 0.019, vec![(3, "A", lane), (0, "B", Lane::high(1000.0))]);
    let steps = Steps::of(&capture, 500).unwrap();
    assert_eq!((steps.inputs, &steps.words[..]), (9, &[1, 1, 9, 9, 9, 9, 9, 1, 1, 1, 1, 1][..]));
    // from 4 to 12.5 ms: nothing of it is left with steps of 50 ms
    assert!(Steps::of(&capture, 20).err().unwrap().contains("A has a pulse too short"));
}

/// The board's side of `PLAY LOAD`, with blocks of 16 bytes.
#[derive(Default)]
struct FakeBoard {
    left: usize,
    bytes: Vec<u8>,
    words: Vec<u32>,
    says: Vec<u8>,
    damages: bool,
}

fn crc(bytes: &[u8]) -> u32 {
    !bytes.iter().fold(u32::MAX, |crc, &byte| {
        (0..8).fold(crc ^ u32::from(byte), |crc, _| crc >> 1 ^ if crc & 1 == 1 { 0xedb8_8320 } else { 0 })
    })
}

impl Write for FakeBoard {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.bytes.extend_from_slice(bytes);
        if self.left == 0 {
            let command = String::from_utf8(std::mem::take(&mut self.bytes)).unwrap();
            self.left = command.trim().strip_prefix("PLAY LOAD ").unwrap().parse().unwrap();
            self.says.extend(b"OK PLAY READY 16\r\n");
        } else if self.bytes.len() == self.left.min(4) * 4 + 4 {
            let mut data = std::mem::take(&mut self.bytes);
            data[1] ^= u8::from(self.damages);
            let sent = data.split_off(data.len() - 4);
            if crc(&data).to_le_bytes()[..] != sent[..] {
                self.says.extend(b"ERR the block at step 0 arrived damaged (CRC)\r\n");
                return Ok(bytes.len());
            }
            self.words.extend(data.chunks(4).map(|word| u32::from_le_bytes(word.try_into().unwrap())));
            self.left -= data.len() / 4;
            self.says.extend(b"OK BLOCK\r\n");
            if self.left == 0 {
                self.says.extend(b"OK PLAY LOAD\r\n");
            }
        }
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Read for FakeBoard {
    fn read(&mut self, into: &mut [u8]) -> std::io::Result<usize> {
        // a few bytes at a time, as a port hands them over
        let count = self.says.len().min(into.len()).min(5);
        into[..count].copy_from_slice(&self.says[..count]);
        self.says.drain(..count);
        Ok(count)
    }
}

#[test]
fn an_upload_arrives_and_a_damaged_one_is_refused() {
    let words: Vec<u32> = (0..12u32).map(|k| k.wrapping_mul(0x1234_5679)).collect();
    let mut port = FakeBoard::default();
    Board::new(&mut port).load(&words).unwrap();
    assert_eq!(port.words, words);
    let mut port = FakeBoard { damages: true, ..FakeBoard::default() };
    let why = Board::new(&mut port).load(&words).unwrap_err();
    assert!(why.contains("damaged"), "{why}");
}

#[test]
fn a_measured_duration_may_differ_as_far_as_an_edge_may() {
    let same = |one, other| same_but_for_durations(one, other, 1e-6);
    assert!(same("end (end: 575 µs)", "end (end: 576 µs)"));
    assert!(!same("end (end: 575 µs)", "end (end: 578 µs)"));
    assert!(same("80 µs", "80.02 µs") && !same("80 µs", "80 ms"));
    // other numbers are what was decoded
    assert!(!same("command 45", "command 46") && !same("a 45", "a 45 b"));
}

/// Compiles the sketch's `play.h` and puts lines to it, among them those that this program sends. It is
/// what the board runs. Needs a C++ compiler and says so where there is none.
#[test]
fn the_board_understands_what_is_sent() {
    const HEADER: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../bench/weact-h743/weact_h743/play.h");
    // what follows PLAY, and what the board makes of it: what is asked, the number, LOOP
    let mut lines: Vec<(String, String)> = [
        ("STOP", "0 0 0"),
        ("STATUS", "1 0 0"),
        (" \tSTATUS ", "1 0 0"),
        ("LOAD 3200", "2 3200 0"),
        ("LOAD\t  65468 ", "2 65468 0"),
        ("30000000", "3 30000000 0"),
        ("24000000 LOOP", "3 24000000 1"),
    ]
    .map(|(line, made)| (line.into(), made.into()))
    .into();
    let not_steps =
        ["LOAD", "LOAD 0", "LOAD 6", "LOAD -4", "LOAD 4x", "LOAD 4 4", "LOAD 99999999999999999996"];
    lines.extend(not_steps.map(|line| (line.into(), "4".into())));
    let not_play = [
        "",
        " ",
        "LOADS 4",
        "STATUS 1",
        "STOPPED",
        "5000",
        "7000000",
        "40000000",
        "24000000 loop",
        "24000000 LOOP 2",
        "24e6",
    ];
    lines.extend(not_play.map(|line| (line.into(), "5".into())));
    for signal in SIGNALS {
        lines.push((signal.step_hz.to_string(), format!("3 {} 0", signal.step_hz)));
        let steps = Steps::of(&signal.capture().unwrap(), signal.step_hz).unwrap().words.len();
        lines.push((format!("LOAD {steps}"), format!("2 {steps} 0")));
    }
    let folder = std::env::temp_dir().join(format!("logica-play-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let source = folder.join("main.cpp");
    let program = folder.join(format!("play{}", std::env::consts::EXE_SUFFIX));
    // each line is parsed twice and must be the same after it: the first version cut it
    let text = format!(
        "#include \"{}\"\n#include <cstdio>\nint main() {{\n\
         const char* const lines[] = {{{}}};\n\
         std::printf(\"%u %u %u\\n\", play::most_steps(1), play::most_steps(2), play::most_steps(3));\n\
         std::printf(\"%d\\n\", (int)play::parse(nullptr, 240000000).ask);\n\
         for (auto text : lines) {{\n  char line[96];\n  strcpy(line, text);\n\
         play::parse(line, 240000000);\n  auto c = play::parse(line, 240000000);\n\
         if (c.ask >= play::Ask::WrongSteps) std::printf(\"%d\\n\", (int)c.ask);\n\
         else std::printf(\"%d %u %d\\n\", (int)c.ask, c.number, (int)c.loop);\n}}\n}}\n",
        HEADER.replace('\\', "/"),
        lines.iter().map(|(line, _)| format!("{line:?}")).collect::<Vec<_>>().join(", "),
    );
    std::fs::write(&source, text).unwrap();
    let compiled =
        std::process::Command::new("c++").arg("-std=c++17").arg(&source).arg("-o").arg(&program).output();
    let Ok(compiled) = compiled else {
        eprintln!("No C++ compiler (c++) here: play.h was not tried.");
        return;
    };
    assert!(compiled.status.success(), "{}", String::from_utf8_lossy(&compiled.stderr));
    let ran = std::process::Command::new(&program).output().unwrap();
    let said = String::from_utf8(ran.stdout).unwrap();
    std::fs::remove_dir_all(&folder).unwrap();
    let mut said = said.lines();
    assert_eq!(said.next(), Some(format!("{MOST_STEPS} 32704 21780").as_str()));
    assert_eq!(said.next(), Some("5"));
    for (line, made) in &lines {
        assert_eq!(said.next(), Some(made.as_str()), "PLAY {line}");
    }
}
