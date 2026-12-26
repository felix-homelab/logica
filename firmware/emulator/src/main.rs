//! Runs a firmware image and holds its stream against what the analyser needs.
//!
//! `logica-dla-emulator <image.bin>` starts the image on a model of the chip ([`chip`]), brings
//! it up on USB 3, has it send a stream or a relay and fails when a burst's end is not answered
//! at once, or a relay is slower than its frames come. It is here because the relay once lost a
//! tenth of its rate with every unit test green (#356): what was slow was the loop as a whole.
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

/// The firmware is stuck when it has not got through a run in this many cycles.
const PATIENCE: u64 = 4_000_000_000;

/// What a run has to show.
enum Holds {
    ShortPath,
    /// A rate in MB/s.
    Rate(f64),
    /// Nothing but that it ends, with the right packets and every command answered.
    Ends,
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

/// Why a run is not good enough.
fn fault(seen: &Seen, holds: &Holds) -> Option<String> {
    if seen.wrong != 0 {
        return Some(format!("{} bursts were armed wrongly", seen.wrong));
    }
    if seen.answered + 1 < seen.asked {
        return Some(format!("{} commands got {} replies", seen.asked, seen.answered));
    }
    match *holds {
        Holds::ShortPath if seen.within(SHORT_QUARTERS) < LEAST_SHARE => {
            Some(format!("fewer than {:.0} % of the bursts took the short path", LEAST_SHARE * 100.0))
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
                println!(
                    "{name}: {:.0} MB/s, {:.1} % on the short path, {longest:.1} µs without a look at most",
                    seen.rate_mb(),
                    seen.within(SHORT_QUARTERS) * 100.0,
                );
                fault(&seen, &holds)
            }
            Err(why) => Some(why),
        };
        if let Some(why) = fault {
            println!("  FAILED: {why}");
            good = false;
        }
    }
    if good { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}
