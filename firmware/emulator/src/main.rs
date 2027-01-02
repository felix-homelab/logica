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

use chip::{CYCLES_PER_US, Chip, IMAGE, MovesFirst, Reset, Seen, Setup, Silent};
use cpu::Cpu;

/// Frames at 400 MB/s, as fast as the link from the FPGA gives them, and at 256 MB/s.
const FAST_FRAMES: u64 = 307;
/// With them 80 MB/s, 32 channels at 20 MS/s.
const GAPS: u64 = 1536 - FAST_FRAMES;
const SLOW_FRAMES: u64 = 480;

/// The least share of whole bursts whose end is to be answered on the short path, which takes
/// less than this many quarters of a microsecond; the long path takes a microsecond more.
const LEAST_SHARE: f64 = 0.95;
const SHORT_QUARTERS: usize = 11;

/// How long the host has its reads back when it sets an output: 300 µs before the command, and
/// what its reply takes.
const READS_BACK: u64 = 400 * CYCLES_PER_US;

/// When the outputs are to go off after the computer's last word, in milliseconds: the 5 s of
/// `HOST_SILENT_MS`, and what the loop takes.
const OFF_AFTER_MS: std::ops::RangeInclusive<u64> = 4_990..=5_050;
const STOP_AFTER_MS: std::ops::RangeInclusive<u64> = 1_990..=2_200;

/// The factory block's two bytes for the model.
const DLA32: [u8; 2] = [0x00, 0xFA];
const DLA16: [u8; 2] = [0x00, 0xFC];

/// What the bench switches on to compare (`failure.rs`).
const QUICK_RELAY: u8 = 0x20;

/// The firmware is stuck when it has not got through a run in this many cycles.
const PATIENCE: u64 = 4_000_000_000;

/// What a run has to show.
enum Holds {
    ShortPath,
    /// A rate in MB/s.
    Rate(f64),
    /// Nothing but that it ends, with the right packets and every command answered.
    Ends,
    /// The same, and the design took every outputs frame right.
    Sets,
    /// The relay ends, the frame is answered and the design is told to stop.
    GivesUp,
    /// The outputs go off in time after the computer has fallen silent.
    GoesOff,
    /// They stay on, and the relay goes on.
    StaysOn,
    /// The relay is given up in time, and the design is told to stop.
    Stops,
    /// The design is told to stop as soon as the computer has set the device up again.
    Reset,
    /// A relay with nothing to send goes on, however long the computer says nothing.
    GoesOn,
    /// The relay ends with a halted endpoint after the whole bursts from before the damaged frame,
    /// and describe says why.
    Damaged,
    /// It answers, and has driven no pin of the board.
    Dark,
}

fn runs() -> Vec<(&'static str, Setup, Holds)> {
    // the analyser's times: 13.3 µs from a "ready" to its event, 11.1 for the test stream
    let relay = Setup {
        relay: true,
        packets: 4,
        behaviour: 0,
        event_cycles: 1600,
        frame_cycles: FAST_FRAMES,
        gap_cycles: 0,
        stops: 40,
        flag_after: Some(1200),
        ask_every: None,
        outputs_in: None,
        deaf: false,
        both_ask: None,
        silent: None,
        reset: None,
        damaged: None,
        again: None,
        turns: false,
        moves_first: None,
        bursts: 4000,
        model: DLA32,
    };
    let slow = Setup { frame_cycles: SLOW_FRAMES, ..relay };
    let quick = Setup { behaviour: QUICK_RELAY, ..relay };
    let stream = Setup { relay: false, event_cycles: 1330, ..relay };
    vec![
        ("relay", relay, Holds::ShortPath),
        ("relay, no link flags", Setup { flag_after: None, ..relay }, Holds::ShortPath),
        ("relay, early link flags", Setup { flag_after: Some(300), ..relay }, Holds::ShortPath),
        // its frames limit it: the short path is for bursts whose frames have come
        ("relay, frames at 256 MB/s", slow, Holds::Rate(250.0)),
        ("relay beside commands", Setup { ask_every: Some(7), ..relay }, Holds::Ends),
        // as the driver sets them, and with blocks that come in while the frame goes out
        (
            "relay, outputs set with the reads taken back",
            Setup { ask_every: Some(40), outputs_in: Some(READS_BACK), ..relay },
            Holds::Sets,
        ),
        (
            "relay beside outputs, frames at 256 MB/s",
            Setup { ask_every: Some(7), outputs_in: Some(0), frame_cycles: SLOW_FRAMES, ..relay },
            Holds::Sets,
        ),
        (
            "relay beside outputs, frames at 80 MB/s with gaps",
            Setup { ask_every: Some(3), outputs_in: Some(0), gap_cycles: GAPS, ..relay },
            Holds::Sets,
        ),
        (
            "relay beside outputs, a block asked for in the same moment",
            Setup { ask_every: Some(3), outputs_in: Some(0), gap_cycles: GAPS, both_ask: Some(10), ..relay },
            Holds::Sets,
        ),
        (
            "relay, a design that takes no frame",
            Setup { ask_every: Some(7), outputs_in: Some(0), deaf: true, ..relay },
            Holds::GivesUp,
        ),
        (
            "relay, the program frozen or killed with an output on",
            Setup { ask_every: Some(7), outputs_in: Some(0), silent: Some(Silent::Streaming), ..relay },
            Holds::GoesOff,
        ),
        (
            "the same while the capture waits for its trigger",
            Setup { ask_every: Some(7), outputs_in: Some(0), silent: Some(Silent::Waiting), ..relay },
            Holds::GoesOff,
        ),
        (
            "relay, a computer that takes each burst 1.9 s late with an output on",
            Setup { ask_every: Some(7), outputs_in: Some(0), silent: Some(Silent::Slow), ..relay },
            Holds::StaysOn,
        ),
        (
            "relay, the program killed with no output on",
            Setup { ask_every: Some(7), silent: Some(Silent::Streaming), ..relay },
            Holds::Stops,
        ),
        (
            "relay, silent before a trigger with no output on",
            Setup { ask_every: Some(7), silent: Some(Silent::Waiting), ..relay },
            Holds::GoesOn,
        ),
        ("relay, a hot reset of the link", Setup { reset: Some(Reset::Hot), ..relay }, Holds::Reset),
        ("relay, the device set up again", Setup { reset: Some(Reset::SetUp), ..relay }, Holds::Reset),
        ("test stream", stream, Holds::ShortPath),
        ("test stream beside commands", Setup { ask_every: Some(7), ..stream }, Holds::Ends),
        // one that comes damaged as the first, the last and in the middle of a burst
        ("relay, its first frame damaged", Setup { damaged: Some(0), ..relay }, Holds::Damaged),
        ("relay, frame 4,003 damaged", Setup { damaged: Some(4003), ..relay }, Holds::Damaged),
        ("relay, frame 4,005 damaged", Setup { damaged: Some(4005), turns: true, ..slow }, Holds::Damaged),
        // one that is reported as damaged and then comes ends nothing
        ("relay, every 50th frame reported and sent again", Setup { again: Some(50), ..slow }, Holds::Ends),
        (
            "relay, one sent again to the wrong buffer, and then none",
            Setup { again: Some(4007), turns: true, ..relay },
            Holds::Damaged,
        ),
        // a value of the receive sequence register that is there for a moment only ends nothing: through
        // most of each frame, and for longer than two reads of it
        (
            "relay, the buffer moves 2.3 µs before the number",
            Setup { moves_first: Some(MovesFirst::Buffer(280)), ..relay },
            Holds::Ends,
        ),
        (
            "relay, the buffer moves 1.3 µs before the number",
            Setup { moves_first: Some(MovesFirst::Buffer(150)), ..slow },
            Holds::Rate(250.0),
        ),
        (
            "relay, the number moves 1.3 µs before the buffer",
            Setup { moves_first: Some(MovesFirst::Number(150)), ..slow },
            Holds::Rate(250.0),
        ),
        // the bench's settings of #532, and bursts of five
        ("quick relay", quick, Holds::ShortPath),
        ("relay, bursts of 5", Setup { packets: 5, event_cycles: 1870, ..relay }, Holds::ShortPath),
        ("quick relay, bursts of 5", Setup { packets: 5, event_cycles: 1870, ..quick }, Holds::ShortPath),
        ("quick relay, frames at 256 MB/s", Setup { behaviour: QUICK_RELAY, ..slow }, Holds::Rate(250.0)),
        ("quick relay beside commands", Setup { ask_every: Some(7), ..quick }, Holds::Ends),
        (
            "quick relay, outputs set with the reads taken back",
            Setup { ask_every: Some(40), outputs_in: Some(READS_BACK), ..quick },
            Holds::Sets,
        ),
        (
            "quick relay, the program frozen or killed with an output on",
            Setup { ask_every: Some(7), outputs_in: Some(0), silent: Some(Silent::Streaming), ..quick },
            Holds::GoesOff,
        ),
        (
            "quick relay, a computer that takes each burst 1.9 s late with an output on",
            Setup { ask_every: Some(7), outputs_in: Some(0), silent: Some(Silent::Slow), ..quick },
            Holds::StaysOn,
        ),
        // a design that is told to stop (#504) with the same setting
        (
            "quick relay, the program killed with no output on",
            Setup { ask_every: Some(7), silent: Some(Silent::Streaming), ..quick },
            Holds::Stops,
        ),
        (
            "quick relay, silent before a trigger with no output on",
            Setup { ask_every: Some(7), silent: Some(Silent::Waiting), ..quick },
            Holds::GoesOn,
        ),
        ("quick relay, a hot reset of the link", Setup { reset: Some(Reset::Hot), ..quick }, Holds::Reset),
        ("quick relay, frame 4,003 damaged", Setup { damaged: Some(4003), ..quick }, Holds::Damaged),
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
fn fault(seen: &Seen, setup: &Setup, holds: &Holds) -> Option<String> {
    if seen.wrong != 0 {
        return Some(format!("{} bursts were armed wrongly", seen.wrong));
    }
    if seen.unready != 0 {
        return Some(format!("the host was told {} times of an answer that was not armed", seen.unready));
    }
    if seen.answered + 1 < seen.asked {
        return Some(format!("{} commands got {} replies", seen.asked, seen.answered));
    }
    let lost = setup.damaged.or(setup.again.filter(|_| setup.turns).map(|every| every - 1));
    let whole = lost.map(|frame| frame - frame % u64::from(setup.packets));
    if seen.halted_after != whole {
        return Some(format!("the endpoint was halted after {:?} packets, not {whole:?}", seen.halted_after));
    }
    match *holds {
        Holds::ShortPath if seen.within(SHORT_QUARTERS) < LEAST_SHARE => {
            Some(format!("fewer than {:.0} % of the bursts took the short path", LEAST_SHARE * 100.0))
        }
        Holds::Damaged if seen.why != 1 => {
            Some("describe does not say that a frame came damaged".to_string())
        }
        Holds::Dark if seen.drove => Some("it drove a pin of a board it does not know".to_string()),
        // the check above means something only if a known model shows the opposite
        Holds::ShortPath
        | Holds::Rate(_)
        | Holds::Ends
        | Holds::Sets
        | Holds::GivesUp
        | Holds::GoesOff
        | Holds::StaysOn
        | Holds::Stops
        | Holds::GoesOn
        | Holds::Reset
            if !seen.drove =>
        {
            Some("it drove no pin, so it did not switch the FPGA on".to_string())
        }
        Holds::Sets if seen.set + 1 < seen.asked || seen.set == 0 => {
            Some(format!("the design took {} of {} outputs frames", seen.set, seen.asked))
        }
        // the firmware waits for a quiet link; a few can still meet a block that begins right then
        Holds::Sets if seen.misread * 50 > seen.set => {
            Some("more than one outputs frame in fifty met a block".to_string())
        }
        Holds::Sets if setup.both_ask.is_some() && seen.gave_way < 100 => {
            Some("hardly a block gave way, so the run shows nothing".to_string())
        }
        Holds::StaysOn if seen.off_after.is_some() || seen.late == 0 => {
            Some("a computer that is only slow lost its outputs or its relay".to_string())
        }
        Holds::GoesOff
            if seen.off_after.is_none_or(|at| !OFF_AFTER_MS.contains(&(at / CYCLES_PER_US / 1000))) =>
        {
            Some("the outputs did not go off 5 s after the computer's last word".to_string())
        }
        Holds::Stops
            if seen.stopped_after.is_none_or(|at| !STOP_AFTER_MS.contains(&(at / CYCLES_PER_US / 1000))) =>
        {
            Some("the design was not told to stop 2 s after the computer took the last".to_string())
        }
        // long before the 2 s after which a stream that is not taken is given up
        Holds::Reset if seen.stopped_after.is_none_or(|at| at / CYCLES_PER_US / 1000 > 100) => {
            Some("the design was not told to stop when the link dropped the relay".to_string())
        }
        Holds::GoesOn if seen.stops != 0 => Some("it ended a capture that only waits".to_string()),
        Holds::GivesUp if seen.answered != 1 => Some("the frame that did not go got no reply".to_string()),
        Holds::GivesUp if seen.stops == 0 => Some("the design was not told to stop".to_string()),
        Holds::Rate(least) if seen.rate_mb(setup.packets) < least => {
            Some(format!("slower than {least:.0} MB/s"))
        }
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
                } else if let Some(taken) = seen.halted_after {
                    println!("{name}: ended after {taken} packets");
                } else {
                    println!(
                        "{name}: {:.0} MB/s, {:.1} % on the short path, {:.2} µs from an end to the next ready, {longest:.1} µs without a look at most",
                        seen.rate_mb(setup.packets),
                        seen.within(SHORT_QUARTERS) * 100.0,
                        seen.answer_us(),
                    );
                }
                if matches!(holds, Holds::Sets) {
                    println!(
                        "  {} outputs frames right, {} sent again for a block, {} blocks gave way",
                        seen.set, seen.misread, seen.gave_way
                    );
                }
                if let Some(at) = seen.off_after {
                    println!("  outputs off {} ms after the computer's last word", at / CYCLES_PER_US / 1000);
                }
                fault(&seen, &setup, &holds)
            }
            Err(why) => {
                println!("{name}:");
                Some(why)
            }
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
