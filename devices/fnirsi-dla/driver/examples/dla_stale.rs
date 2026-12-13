//! Reproduce #44: does a fresh-open Buffer capture return the capture before?
//!
//! ```text
//! cargo run --release -p logica-fnirsi-dla --example dla_stale -- [runs] [gap-ms] [mode] [first] [previous] [keep]
//! ```
//!
//! Every run captures 100,000 samples of all 32 channels at 1 MS/s in Buffer mode with the
//! threshold at 1.65 V. By default it opens the analyser anew and closes it again, as the bench
//! example did; `keep` opens once and captures on that one open, as the app does.
//!
//! mode outputs (the default; PWM0-PWM3 wired to IN0-IN3): before every capture the four
//! outputs carry a 4-bit code, a different one each run, so a capture that shows the code of
//! the run before is a capture that did not come from the inputs.
//!
//! mode threshold (nothing connected): the threshold alternates between 0.2 V and 4.8 V, and
//! the floating inputs read high and low respectively. The first 8192 samples are ignored
//! there, because a new threshold settles over about 7,000 samples.
//!
//! It found #44 on a DLA-32 Plus on macOS 27.3 (Apple M5, USB 3): with one process per capture,
//! about one capture in 40 read the capture before. After the fix, 153 captures in separate
//! processes and 20 with one open were fresh. Run it on the Windows bench to repeat the
//! 272-capture run there.
#![allow(clippy::cast_precision_loss)]

use std::process::ExitCode;
use std::time::{Duration, Instant};

use logica_core::capture::{ChannelInfo, Note};
use logica_core::store::Level;
use logica_device::usb::NusbTransport;
use logica_device::{
    Block, BlockSink, CaptureConfig, CaptureMode, DeviceError, Output, StopSignal, UsbDriver,
};
use logica_fnirsi_dla::FnirsiDla;

const SAMPLES: u64 = 100_000;
const RATE_HZ: f64 = 1e6;
const THRESHOLD: f64 = 1.65;
/// Samples to ignore at the start in threshold mode: a new threshold settles over about
/// 7,000 samples here, more than the 1,024 the protocol note records.
const IGNORE: usize = 8192;
/// The 4-bit codes driven on PWM0-PWM3, chosen so that no two neighbours are equal.
const CODES: [u8; 16] = [0x0, 0xf, 0x5, 0xa, 0x3, 0xc, 0x1, 0xe, 0x2, 0xd, 0x4, 0xb, 0x7, 0x8, 0x6, 0x9];

#[derive(Clone, Copy, Debug, PartialEq)]
enum Mode {
    Outputs,
    Threshold,
}

/// The per-sample 32-bit words of one capture, rebuilt from the driver's blocks.
#[derive(Default)]
struct Capture {
    words: Vec<u32>,
}

impl BlockSink for Capture {
    fn begin(
        &mut self,
        _channels: &[ChannelInfo],
        _initial: &[Level],
        _rate: f64,
    ) -> Result<(), DeviceError> {
        Ok(())
    }

    fn block(&mut self, block: Block<'_>) -> Result<(), DeviceError> {
        let Block::Bits { slot, start, words, count } = block else {
            return Err(DeviceError::new("expected bit words"));
        };
        let end = usize::try_from(start + count).expect("capture fits usize");
        if self.words.len() < end {
            self.words.resize(end, 0);
        }
        let mask = 1u32 << slot;
        for (k, &word) in words.iter().enumerate() {
            let base = usize::try_from(start).expect("capture fits usize") + k * 64;
            for bit in 0..64 {
                if (bit as u64) >= count || base + bit >= end {
                    break;
                }
                if word >> bit & 1 == 1 {
                    self.words[base + bit] |= mask;
                }
            }
        }
        Ok(())
    }

    fn note(&mut self, _note: Note) {}

    fn trigger(&mut self, _at: u64) {}
}

/// One channel's level over the judged part of a capture: Some(true) high, Some(false) low,
/// or None when it is neither throughout.
fn level(words: &[u32], channel: u32, skip: usize) -> Option<bool> {
    let mask = 1u32 << channel;
    let mut seen: Option<bool> = None;
    for &word in words.iter().skip(skip) {
        let high = word & mask != 0;
        match seen {
            None => seen = Some(high),
            Some(level) if level != high => return None,
            Some(_) => {}
        }
    }
    seen
}

fn code_of(words: &[u32], skip: usize) -> (u8, bool) {
    let mut code = 0u8;
    let mut steady = true;
    for channel in 0..4 {
        match level(words, channel, skip) {
            Some(true) => code |= 1 << channel,
            Some(false) => {}
            None => steady = false,
        }
    }
    (code, steady)
}

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    let runs: usize = args.next().and_then(|s| s.parse().ok()).unwrap_or(24);
    let gap_ms: u64 = args.next().and_then(|s| s.parse().ok()).unwrap_or(0);
    let mode = match args.next().as_deref() {
        Some("threshold") => Mode::Threshold,
        _ => Mode::Outputs,
    };
    let first = args.next().and_then(|s| s.parse().ok()).unwrap_or(0);
    let previous = args.next().and_then(|s| s.parse::<u8>().ok());
    let keep = args.next().as_deref() == Some("keep");
    match investigate(runs, gap_ms, mode, first, previous, keep) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{}", error.0);
            ExitCode::FAILURE
        }
    }
}

fn investigate(
    runs: usize,
    gap_ms: u64,
    mode: Mode,
    first: usize,
    previous_code: Option<u8>,
    keep: bool,
) -> Result<(), DeviceError> {
    let skip = if mode == Mode::Threshold { IGNORE } else { 0 };
    let how = if keep { "one open for every run" } else { "opened anew each run" };
    println!("{runs} runs, {gap_ms} ms between them, {how}, mode {mode:?}");
    let mut previous: Option<u8> = None;
    let mut kept: Option<Box<dyn logica_device::Device>> = None;
    let mut fresh = 0usize;
    let mut stale = 0usize;
    let mut other = 0usize;
    for run in 0..runs {
        let code = CODES[(first + run) % CODES.len()];
        let threshold =
            if mode == Mode::Threshold { if run % 2 == 0 { 0.2 } else { 4.8 } } else { THRESHOLD };
        if previous.is_some() {
            std::thread::sleep(Duration::from_millis(gap_ms));
        }
        let mut device: Box<dyn logica_device::Device> = match kept.take() {
            Some(device) => device,
            None => {
                let transport = NusbTransport::open(0x1a86, 0x5537)?
                    .ok_or_else(|| DeviceError::new("No FNIRSI DLA is connected."))?;
                FnirsiDla.open(Box::new(transport))?
            }
        };
        if mode == Mode::Outputs {
            for index in 0..4u32 {
                let high = code >> index & 1 == 1;
                device.set_output(Output {
                    index,
                    enabled: true,
                    frequency_hz: 1_000.0,
                    duty_percent: if high { 100.0 } else { 0.0 },
                })?;
            }
        }
        device.configure(&CaptureConfig {
            channels: (0..32).collect(),
            sample_rate_hz: RATE_HZ,
            samples: SAMPLES,
            mode: CaptureMode::Buffer,
            threshold_volts: Some(threshold),
            trigger: None,
        })?;
        let mut capture = Capture::default();
        let started = Instant::now();
        let outcome = device.run(&mut capture, &StopSignal::new());
        let elapsed = started.elapsed();
        if keep {
            kept = Some(device);
        } else {
            device.close();
        }
        outcome?;
        let (seen_code, steady) = code_of(&capture.words, skip);
        let (verdict, expected) = if mode == Mode::Outputs {
            if steady && seen_code == code {
                ("fresh", code)
            } else if steady && Some(seen_code) == previous {
                ("stale", previous.unwrap_or(0))
            } else if !steady {
                ("mixed", code)
            } else {
                ("other", code)
            }
        } else {
            // PWM0-PWM3 may be wired to IN0-IN3 and held low; judge the other channels.
            let high = capture.words.iter().skip(skip).filter(|&&w| w | 0xf == u32::MAX).count();
            let low = capture.words.iter().skip(skip).filter(|&&w| w & !0xf == 0).count();
            let full = usize::try_from(SAMPLES).expect("samples fit usize") - skip;
            if high == full || low == full {
                ("fresh", if threshold < 1.0 { 0xf } else { 0 })
            } else {
                ("mixed", code)
            }
        };
        match verdict {
            "fresh" => fresh += 1,
            "stale" => stale += 1,
            _ => other += 1,
        }
        let same = previous.map_or("", |p| if p == seen_code { " same-as-previous" } else { "" });
        println!(
            "run {run:2} code {code:04b} seen {seen_code:04b} steady {steady:5} {verdict:5} (expected {expected:04b}) {:.2} s{same}",
            elapsed.as_secs_f64()
        );
        if verdict != "fresh" {
            println!(
                "        first words {:08x} {:08x} {:08x} {:08x}",
                capture.words[0], capture.words[1], capture.words[2], capture.words[3]
            );
            for channel in 0..4 {
                let mask = 1u32 << channel;
                let first_level = capture.words[0] & mask != 0;
                let change = capture.words.iter().position(|&w| (w & mask != 0) != first_level);
                println!(
                    "        CH{channel}: first level {}, changes at {:?}, last level {}",
                    u8::from(first_level),
                    change,
                    u8::from(capture.words.last().is_some_and(|w| w & mask != 0))
                );
            }
            if let Some(previous) = previous_code {
                let near = capture.words.iter().take(2048).filter(|&&w| (w & 0xf) as u8 == previous).count();
                println!("        first 2048 samples showing the previous code: {near}");
            }
        }
        if let Some(dir) = std::env::var_os("LOGICA_DLA_DUMP_DIR") {
            let path = std::path::Path::new(&dir).join(format!("capture-{}-{run}.bin", std::process::id()));
            let mut bytes = Vec::with_capacity(capture.words.len() * 4);
            for word in &capture.words {
                bytes.extend_from_slice(&word.to_le_bytes());
            }
            std::fs::write(path, bytes).ok();
        }
        previous = Some(seen_code);
    }
    if let Some(mut device) = kept {
        device.close();
    }
    println!("fresh {fresh}, stale {stale}, other {other}");
    Ok(())
}
