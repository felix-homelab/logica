//! Runs a firmware image and holds its stream against what the analyser needs.
//!
//! `logica-dla-emulator <image.bin>` starts the image on a model of the chip ([`chip`]), brings
//! it up on USB 3, has it send a stream or a relay and fails when a burst's end is not answered
//! at once, or a relay is slower than its frames come. It is here because the relay once lost a
//! tenth of its rate with every unit test green (#356): what was slow was the loop as a whole.
//! It also starts the image on a model it does not know, where it must answer and drive no pin.
//! It says nothing of the real link; the acceptance run on the analyser does.

mod chip;
mod cpu;

use std::process::ExitCode;

use chip::{CYCLES_PER_US, Chip, IMAGE, Seen, Setup};
use cpu::Cpu;

/// Frames at 400 MB/s, as fast as the link from the FPGA gives them, and at 256 MB/s.
const FAST_FRAMES: u64 = 307;
const SLOW_FRAMES: u64 = 480;

/// The least share of whole bursts whose end is to be answered on the short path, which takes
/// less than this many quarters of a microsecond; the long path takes a microsecond more.
const LEAST_SHARE: f64 = 0.95;
const SHORT_QUARTERS: usize = 11;

/// The factory block's two bytes for the model.
const DLA32: [u8; 2] = [0x00, 0xFA];
const DLA16: [u8; 2] = [0x00, 0xFC];

/// The firmware is stuck when it has not got through a run in this many cycles.
const PATIENCE: u64 = 4_000_000_000;

/// What a run has to show.
enum Holds {
    ShortPath,
    /// A rate in MB/s.
    Rate(f64),
    /// Nothing but that it ends, with the right packets and every command answered.
    Ends,
    /// It answers, and has driven no pin of the board.
    Dark,
}

fn runs() -> Vec<(&'static str, Setup, Holds)> {
    // the analyser's times: 13.3 µs from a "ready" to its event, 11.1 for the test stream
    let relay = Setup {
        relay: true,
        event_cycles: 1600,
        frame_cycles: FAST_FRAMES,
        stops: 40,
        flag_after: Some(1200),
        ask_every: None,
        bursts: 4000,
        model: DLA32,
    };
    let stream = Setup { relay: false, event_cycles: 1330, ..relay };
    vec![
        ("relay", relay, Holds::ShortPath),
        ("relay, no link flags", Setup { flag_after: None, ..relay }, Holds::ShortPath),
        ("relay, early link flags", Setup { flag_after: Some(300), ..relay }, Holds::ShortPath),
        // its frames limit it: the short path is for bursts whose frames have come
        ("relay, frames at 256 MB/s", Setup { frame_cycles: SLOW_FRAMES, ..relay }, Holds::Rate(250.0)),
        ("relay beside commands", Setup { ask_every: Some(7), ..relay }, Holds::Ends),
        ("test stream", stream, Holds::ShortPath),
        ("test stream beside commands", Setup { ask_every: Some(7), ..stream }, Holds::Ends),
        ("relay on a DLA-16 Plus", Setup { model: DLA16, ..relay }, Holds::ShortPath),
        ("an unknown model", Setup { model: [0x12, 0x34], bursts: 0, ..relay }, Holds::Dark),
        ("a factory block never written", Setup { model: [0xFF, 0xFF], bursts: 0, ..relay }, Holds::Dark),
    ]
}

fn run(image: &[u8], setup: Setup) -> Result<Seen, String> {
    let mut chip = Chip::new(image, setup)?;
    let mut cpu = Cpu::new(IMAGE);
    while !chip.is_done() {
        cpu.step(&mut chip)?;
        if chip.cycles > PATIENCE {
            return Err(format!("stuck after {} bursts, at {:#x}", chip.seen.bursts, cpu.pc));
        }
    }
    Ok(chip.seen)
}

/// An exception in the middle of a relay: the firmware has to keep its cause and address, and stop.
fn crash(image: &[u8], setup: Setup) -> Result<Option<String>, String> {
    const ILLEGAL_INSTRUCTION: u32 = 2;
    // the step's kind, as `failure.rs` has it, and the cause
    const NOTED: u32 = 14 | ILLEGAL_INSTRUCTION << 8;
    let mut chip = Chip::new(image, setup)?;
    let mut cpu = Cpu::new(IMAGE);
    while !chip.is_done() {
        cpu.step(&mut chip)?;
    }
    let at = cpu.pc;
    cpu.trap(ILLEGAL_INSTRUCTION);
    for _ in 0..1_000 {
        cpu.step(&mut chip)?;
    }
    let stands = cpu.pc;
    for _ in 0..10 {
        cpu.step(&mut chip)?;
    }
    Ok(if !chip.notes([at, NOTED]) {
        Some("the exception left no note of its cause and address".to_string())
    } else if cpu.pc.abs_diff(stands) > 8 {
        Some("the firmware went on after an exception".to_string())
    } else {
        None
    })
}

/// Why a run is not good enough.
fn fault(seen: &Seen, holds: &Holds) -> Option<String> {
    if seen.wrong != 0 {
        return Some(format!("{} bursts were armed wrongly", seen.wrong));
    }
    if seen.unready != 0 {
        return Some(format!("the host was told {} times of an answer that was not armed", seen.unready));
    }
    if seen.answered + 1 < seen.asked {
        return Some(format!("{} commands got {} replies", seen.asked, seen.answered));
    }
    match *holds {
        Holds::ShortPath if seen.within(SHORT_QUARTERS) < LEAST_SHARE => {
            Some(format!("fewer than {:.0} % of the bursts took the short path", LEAST_SHARE * 100.0))
        }
        Holds::Dark if seen.drove => Some("it drove a pin of a board it does not know".to_string()),
        // the check above means something only if a known model shows the opposite
        Holds::ShortPath | Holds::Rate(_) | Holds::Ends if !seen.drove => {
            Some("it drove no pin, so it did not switch the FPGA on".to_string())
        }
        Holds::Rate(least) if seen.rate_mb() < least => Some(format!("slower than {least:.0} MB/s")),
        _ => None,
    }
}

fn main() -> ExitCode {
    let Some(path) = std::env::args().nth(1) else {
        eprintln!("usage: logica-dla-emulator <image.bin>");
        return ExitCode::FAILURE;
    };
    let image = match std::fs::read(&path) {
        Ok(image) => image,
        Err(error) => {
            eprintln!("{path}: {error}");
            return ExitCode::FAILURE;
        }
    };
    let mut good = true;
    for (name, setup, holds) in runs() {
        let fault = match run(&image, setup) {
            Ok(seen) => {
                #[allow(clippy::cast_precision_loss)]
                let longest = seen.longest as f64 / CYCLES_PER_US as f64;
                if matches!(holds, Holds::Dark) {
                    println!("{name}: {} commands answered", seen.replies);
                } else {
                    println!(
                        "{name}: {:.0} MB/s, {:.1} % on the short path, {longest:.1} µs without a look at most",
                        seen.rate_mb(),
                        seen.within(SHORT_QUARTERS) * 100.0,
                    );
                }
                fault(&seen, &holds)
            }
            Err(why) => Some(why),
        };
        if let Some(why) = fault {
            println!("  FAILED: {why}");
            good = false;
        }
    }
    println!("an exception in the middle of a relay");
    let relay = runs()[0].1;
    if let Some(why) = crash(&image, Setup { bursts: 10, ..relay }).unwrap_or_else(Some) {
        println!("  FAILED: {why}");
        good = false;
    }
    if good { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}
