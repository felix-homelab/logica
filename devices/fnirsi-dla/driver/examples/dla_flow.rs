//! How a capture's stages do, without the cost of a check or of the engine (#255): captures
//! what is on the inputs through Logica's driver into a sink that only counts, then prints a
//! line a stage (`capture/flow.rs`). No output of the analyser is switched on.
//!
//! ```text
//! cargo run --release -p logica-fnirsi-dla --example dla_flow -- [--rate 500000000]
//!     [--channels 4] [--seconds 60] [--queue-mb 8] [--reads 256] [--bursts n] [--urgent none|link|all]
//! ```
//!
//! The last three change the driver's intake for this run (`common/switches.rs`).
//!
//! It exits with 0 when every sample came and none was dropped, 2 when the analyser reported a
//! drop, and 1 on a failure.

#[path = "common/switches.rs"]
mod switches;

use std::process::ExitCode;

use logica_core::Sample;
use logica_core::capture::{ChannelInfo, Note, NoteLevel};
use logica_core::store::Level;
use logica_device::{Block, BlockSink, CaptureConfig, CaptureMode, DeviceError, StopSignal, VirtualDriver};
use logica_fnirsi_dla::FnirsiDlaEngineDriver;
use logica_fnirsi_dla::capture::flow::{Bench, Tuning};
use logica_fnirsi_dla::find;

/// Counts what comes and keeps none of it.
#[derive(Default)]
struct Counting {
    blocks: u64,
    edges: u64,
    /// Samples that came as levels, of busy stretches.
    levels: u64,
    end: Sample,
    warned: bool,
}

impl BlockSink for Counting {
    fn begin(&mut self, _: &[ChannelInfo], _: &[Level], _: f64) -> Result<(), DeviceError> {
        println!("Capturing.");
        Ok(())
    }

    fn block(&mut self, block: Block<'_>) -> Result<(), DeviceError> {
        self.blocks += 1;
        match block {
            Block::Transitions { edges, .. } => self.edges += edges.len() as u64,
            Block::Bits { count, .. } => self.levels += count,
            Block::Advance { end } => self.end = end,
            Block::Packed { .. } => return Err(DeviceError::new("The driver sends no packed blocks.")),
        }
        Ok(())
    }

    fn note(&mut self, note: Note) {
        self.warned |= note.level != NoteLevel::Info;
        println!("Note: {}", note.message);
    }
}

#[derive(Debug, PartialEq)]
struct Options {
    rate_hz: f64,
    channels: u32,
    seconds: u64,
    tuning: Tuning,
}

fn options(words: &[String]) -> Option<Options> {
    let mut options = Options { rate_hz: 500e6, channels: 4, seconds: 60, tuning: Tuning::default() };
    let mut words = words.iter();
    while let Some(word) = words.next() {
        let value = words.next()?;
        match word.as_str() {
            "--rate" => options.rate_hz = value.parse().ok().filter(|&hz: &f64| hz >= 1.0)?,
            "--channels" => options.channels = value.parse().ok().filter(|n| (1..=32).contains(n))?,
            "--seconds" => options.seconds = value.parse().ok().filter(|&seconds| seconds > 0)?,
            _ if switches::take(&mut options.tuning, word, value)? => {}
            _ => return None,
        }
    }
    Some(options)
}

fn main() -> ExitCode {
    let words: Vec<String> = std::env::args().skip(1).collect();
    let Some(options) = options(&words) else {
        println!("usage: dla_flow [--rate hz] [--channels 1-32] [--seconds n] {}", switches::USAGE);
        return ExitCode::FAILURE;
    };
    match switches::as_the_engine_does(|| run(&options)) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::from(2),
        Err(error) => {
            println!("{error}");
            ExitCode::FAILURE
        }
    }
}

/// Whether the link kept pace with the signal. The analyser's memory hides a link that is too
/// slow until it is full, so a short capture without a drop does not say so (#255).
fn behind(read: f64, signal: f64) -> String {
    format!(
        "Pace: {signal:.2} s of signal were read in {read:.2} s, {:.1} % longer than they took.",
        if signal > 0.0 { 100.0 * (read / signal - 1.0) } else { 0.0 }
    )
}

/// Whether nothing was dropped.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, clippy::cast_precision_loss)]
fn run(options: &Options) -> Result<bool, String> {
    find::only().map_err(|error| error.0)?;
    let driver = FnirsiDlaEngineDriver;
    let listed = driver.enumerate();
    let Some(info) = listed.first() else { return Err("No FNIRSI DLA is connected.".into()) };
    println!("{} with {}", info.model, info.firmware.as_deref().unwrap_or("unknown firmware"));
    switches::say(&options.tuning);
    let bench = Bench::new(options.tuning);
    let mut device = driver.open_for_bench(&info.id, &bench).map_err(|error| error.0)?;
    let config = CaptureConfig {
        channels: (0..options.channels).collect(),
        sample_rate_hz: options.rate_hz,
        samples: (options.seconds as f64 * options.rate_hz) as u64,
        mode: CaptureMode::Stream,
        threshold_volts: None,
        trigger: None,
    };
    device.configure(&config).map_err(|error| error.0)?;
    let mut sink = Counting::default();
    let outcome = device.run(&mut sink, &StopSignal::new()).map_err(|error| error.0);
    device.close();
    println!(
        "{} samples; {} blocks to the sink with {} edges and {} samples as levels.",
        sink.end, sink.blocks, sink.edges, sink.levels
    );
    // said also when the capture failed
    match bench.flow() {
        Some(flow) => {
            println!("{flow}");
            println!("{}", behind(flow.link.seconds(), sink.end as f64 / options.rate_hz));
        }
        None => println!("This firmware's captures have no stages to measure."),
    }
    let outcome = outcome?;
    if outcome.samples < config.samples {
        return Err(format!("The capture ended at {} of {} samples.", outcome.samples, config.samples));
    }
    Ok(!sink.warned)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(line: &str) -> Option<Options> {
        options(&line.split_whitespace().map(String::from).collect::<Vec<_>>())
    }

    #[test]
    fn the_options_are_read_and_a_wrong_one_is_refused() {
        assert_eq!(
            read(""),
            Some(Options { rate_hz: 500e6, channels: 4, seconds: 60, tuning: Tuning::default() })
        );
        assert_eq!(
            read("--channels 16 --rate 250000000 --reads 1024 --seconds 5"),
            Some(Options {
                rate_hz: 250e6,
                channels: 16,
                seconds: 5,
                tuning: Tuning { reads_waiting: 1024, ..Tuning::default() },
            })
        );
        for wrong in ["--channels 0", "--channels 33", "--seconds 0", "--rate x", "--rate", "60", "--reads 0"]
        {
            assert_eq!(read(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn a_link_that_is_too_slow_shows_before_anything_is_dropped() {
        assert!(behind(12.78, 12.0).ends_with("6.5 % longer than they took."));
        assert!(behind(12.0, 12.0).contains(" 0.0 % longer"));
        assert!(behind(0.0, 0.0).contains(" 0.0 % longer"), "a capture without a sample");
    }

    #[test]
    fn the_sink_counts_and_a_warning_is_a_drop() {
        let mut sink = Counting::default();
        sink.block(Block::Transitions { slot: 0, edges: &[3, 5] }).unwrap();
        sink.block(Block::Bits { slot: 0, start: 6, words: &[1], count: 10 }).unwrap();
        sink.block(Block::Advance { end: 16 }).unwrap();
        assert_eq!((sink.blocks, sink.edges, sink.levels, sink.end), (3, 2, 10, 16));
        sink.note(Note { level: NoteLevel::Info, message: "Said.".into() });
        assert!(!sink.warned);
        sink.note(Note { level: NoteLevel::Warning, message: "Dropped.".into() });
        assert!(sink.warned);
    }
}
