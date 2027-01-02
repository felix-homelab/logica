//! The acceptance test of issue #241 (Z1): the test board (`bench/weact-h743` in the
//! repository's root) drives a pattern on the analyser's inputs, and this captures through
//! Logica's driver and checks every wired input, for as long as asked. No output of the analyser
//! is switched on. The wiring and the commands: `devices/fnirsi-dla/bench/acceptance.md`.
//!
//! ```text
//! cargo run --release -p logica-fnirsi-dla --example dla_accept -- <kind> <steps/s> <seed>
//!     [--rate 50000000] [--channels 32] [--wired ffffffff] [--seconds 60] [--tolerance-ns 500]
//!     [--trigger]
//! ```
//!
//! `kind`, `steps/s` and `seed` are those of the board's `PAT` command. Start this first and
//! send `PAT` when it says so. `--trigger` (kind `rare`) waits for a rising edge on the first
//! wired input of a pattern that already runs. An edge further than `--tolerance-ns` from its place is an error;
//! for kind `loop` that is one sample and 14 ns unless given, and never half a step. It exits with 0 when everything was right, 1 on
//! an error and 2 when the only fault is a drop the analyser reported.

mod check;
mod pattern;
#[cfg(test)]
mod tests;

use std::process::ExitCode;

use logica_core::capture::{ChannelInfo, Note};
use logica_core::store::Level;
use logica_device::{
    Block, BlockSink, CaptureConfig, CaptureMode, DeviceError, StopSignal, Trigger, TriggerCondition,
    TriggerKind, TriggerLevel, VirtualDriver,
};
use logica_fnirsi_dla::FnirsiDlaEngineDriver;
use logica_fnirsi_dla::capture::flow::{Bench, level_option};
use logica_fnirsi_dla::find;
use logica_fnirsi_dla::fpga_wire::LinkLevels;

use check::{Checker, Config, Reported};
use pattern::{Kind, Pattern};

/// The driver's blocks, into the checker.
struct Sink {
    checker: Checker,
    channels: Vec<u32>,
    reported: Reported,
}

impl BlockSink for Sink {
    fn begin(&mut self, channels: &[ChannelInfo], initial: &[Level], _rate: f64) -> Result<(), DeviceError> {
        self.channels = channels.iter().map(|channel| channel.index).collect();
        for (&input, &level) in self.channels.iter().zip(initial) {
            if level == Level::High {
                self.checker.starts_high(input as usize);
            }
        }
        println!("Capturing. Send PAT to the test board now.");
        Ok(())
    }

    fn block(&mut self, block: Block<'_>) -> Result<(), DeviceError> {
        match block {
            Block::Transitions { slot, edges } => {
                for &at in edges {
                    self.checker.edge(self.channels[slot] as usize, at);
                }
            }
            // a busy stretch comes as each sample's level: sample k in bit k % 64 of word k / 64
            Block::Bits { slot, start, words, count } => {
                let input = self.channels[slot] as usize;
                let mut high = self.checker.level_after(input);
                for (at, &word) in (0..count).step_by(64).zip(words) {
                    let in_word = (count - at).min(64);
                    let mut changes = (word ^ (word << 1 | u64::from(high))) & (u64::MAX >> (64 - in_word));
                    high = word >> (in_word - 1) & 1 == 1;
                    while changes != 0 {
                        self.checker.edge(input, start + at + u64::from(changes.trailing_zeros()));
                        changes &= changes - 1;
                    }
                }
            }
            Block::Advance { end } => {
                self.checker.advance(end);
                for line in self.checker.take_lines() {
                    println!("{line}");
                }
            }
            Block::Packed { .. } => return Err(DeviceError::new("The driver sends no packed blocks.")),
        }
        Ok(())
    }

    fn note(&mut self, note: Note) {
        println!("Note: {}", note.message);
        self.reported.read(&note.message);
    }
}

struct Options {
    config: Config,
    channels: u32,
    seconds: u64,
    levels: LinkLevels,
}

fn options(words: &[String]) -> Option<Options> {
    let [kind, step_hz, seed, rest @ ..] = words else { return None };
    let kind = Kind::parse(kind)?;
    let pattern = Pattern {
        kind,
        step_hz: step_hz.parse().ok().filter(|&hz| kind.runs_at(hz))?,
        seed: seed.parse().ok()?,
    };
    let (mut rate_hz, mut channels, mut wired, mut seconds) = (50e6, 32u32, None, 60);
    let (mut tolerance_ns, mut join, mut levels) = (None, false, LinkLevels::default());
    let mut rest = rest.iter();
    while let Some(word) = rest.next() {
        if word == "--trigger" {
            join = true;
            continue;
        }
        let value = rest.next()?;
        match word.as_str() {
            "--rate" => rate_hz = value.parse().ok()?,
            "--channels" => channels = value.parse().ok().filter(|n| (1..=32).contains(n))?,
            "--wired" => wired = Some(u32::from_str_radix(value, 16).ok()?),
            "--seconds" => seconds = value.parse().ok()?,
            "--tolerance-ns" => tolerance_ns = Some(value.parse().ok()?),
            option => level_option(&mut levels, option, value)?,
        }
    }
    let captured = u32::MAX >> (32 - channels);
    let wired = wired.unwrap_or(captured) & captured;
    let join = join && pattern.kind == Kind::Rare;
    (wired != 0 && levels.bits().is_ok()).then_some(Options {
        config: Config { pattern, rate_hz, wired, tolerance_ns, join },
        channels,
        seconds,
        levels,
    })
}

fn main() -> ExitCode {
    let words: Vec<String> = std::env::args().skip(1).collect();
    let Some(options) = options(&words) else {
        println!(
            "usage: dla_accept <busy|slow|burst|one<n>|rare> <steps/s 10-500000> <seed>, or loop <steps/s 10000-30000000, a divisor of 240000000> <seed>, [--rate hz] [--channels n] [--wired hex] [--seconds n] [--tolerance-ns n] [--trigger] [--plain-from n] [--pressed-mib n] [--eased-mib n] (the last three as dla_flow's)"
        );
        return ExitCode::FAILURE;
    };
    // On a thread of its own, as the engine captures: on macOS a program's first thread has a
    // higher quality of service than any it starts, so a capture on it would not be like the app's.
    let ran = std::thread::scope(|scope| scope.spawn(|| run(&options)).join());
    match ran.unwrap_or_else(|panic| std::panic::resume_unwind(panic)) {
        Ok(code) => ExitCode::from(code),
        Err(error) => {
            println!("{error}");
            ExitCode::FAILURE
        }
    }
}

#[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn run(options: &Options) -> Result<u8, String> {
    if let Some(why) = options.config.refusal() {
        return Err(why);
    }
    find::only().map_err(|error| error.0)?;
    let driver = FnirsiDlaEngineDriver;
    let listed = driver.enumerate();
    let Some(info) = listed.first() else { return Err("No FNIRSI DLA is connected.".into()) };
    println!("{} with {}", info.model, info.firmware.as_deref().unwrap_or("unknown firmware"));
    // the driver keeps the test outputs off
    let bench = Bench::watching(options.levels);
    let mut device = driver.open_for_bench(&info.id, &bench).map_err(|error| error.0)?;
    let trigger = options.config.join.then(|| Trigger {
        levels: vec![TriggerLevel {
            conditions: vec![TriggerCondition {
                channel: options.config.wired.trailing_zeros(),
                kind: TriggerKind::Rising,
            }],
            count: 1,
            continuous: false,
        }],
        position_percent: None,
        ..Trigger::default()
    });
    let config = CaptureConfig {
        channels: (0..options.channels).collect(),
        sample_rate_hz: options.config.rate_hz,
        samples: (options.seconds as f64 * options.config.rate_hz) as u64,
        mode: CaptureMode::Stream,
        threshold_volts: None,
        trigger,
    };
    device.configure(&config).map_err(|error| error.0)?;
    let mut sink =
        Sink { checker: Checker::new(&options.config), channels: Vec::new(), reported: Reported::default() };
    let outcome = device.run(&mut sink, &StopSignal::new()).map_err(|error| error.0);
    device.close();
    // what was checked is said also when the capture failed
    let verdict = sink.checker.finish(sink.reported);
    for line in &verdict.lines {
        println!("{line}");
    }
    // which stage set the pace: the feeding one holds this program's check
    if let Some(flow) = bench.flow() {
        println!("{flow}");
    }
    let outcome = outcome?;
    if outcome.samples < config.samples {
        println!("FAILED: the capture ended at {} of {} samples.", outcome.samples, config.samples);
        return Ok(1);
    }
    Ok(if verdict.failed {
        1
    } else if verdict.dropped {
        2
    } else {
        0
    })
}
