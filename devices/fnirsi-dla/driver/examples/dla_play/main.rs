//! Real signals over real wires (issue #241): the test board (`bench/weact-h743` in the repository's
//! root) plays the generated examples of `logica-protocols`, this captures them through Logica's
//! driver, and what is detected and decoded must be what the generated original gives. No output of
//! the analyser is switched on.
//!
//! ```text
//! cargo run --release -p logica-fnirsi-dla --example dla_play -- <serial port> [<signal> ...]
//! ```
//!
//! The serial port is the board's, such as `/dev/cu.usbmodem1101` (macOS and Linux). Without a name
//! every signal is played; `list` in place of the port names them. They need IN0 to IN3. One line a
//! signal: right, or the first difference. It exits with 0 when all were right.

mod board;
mod play;
mod signals;
#[cfg(test)]
mod tests;

use std::process::ExitCode;

use logica_core::capture::{ChannelInfo, Note};
use logica_core::store::Level;
use logica_device::{Block, BlockSink, CaptureConfig, CaptureMode, DeviceError, StopSignal, VirtualDriver};
use logica_fnirsi_dla::FnirsiDlaEngineDriver;
use logica_fnirsi_dla::find;
use logica_protocols::synth::{GenCapture, Lane};

use board::{Board, Serial};
use play::{Steps, difference, line_up};
use signals::{SIGNALS, Signal};

/// The analyser's inputs captured with each signal, though none needs more than four.
const CHANNELS: u32 = 8;
/// The board waits 100 ms at the first step; this is captured on top of the signal.
const AROUND_SECONDS: f64 = 0.4;

/// The driver's blocks as each input's edges; the board starts when the capture runs.
struct Recorder<'a> {
    board: &'a mut Board<Serial>,
    start: String,
    lanes: Vec<Lane>,
    rate: f64,
    dropped: Vec<String>,
}

impl BlockSink for Recorder<'_> {
    fn begin(&mut self, _: &[ChannelInfo], initial: &[Level], rate: f64) -> Result<(), DeviceError> {
        self.rate = rate;
        self.lanes = initial.iter().map(|&level| Lane::new(rate, level)).collect();
        // the reply comes 100 ms later and is read after the capture
        self.board.send(&self.start).map_err(DeviceError::new)
    }

    fn block(&mut self, block: Block<'_>) -> Result<(), DeviceError> {
        match block {
            Block::Transitions { slot, edges } => {
                let lane = &mut self.lanes[slot];
                lane.edges.extend_from_slice(edges);
                if edges.len() % 2 == 1 {
                    lane.level = if lane.level == Level::High { Level::Low } else { Level::High };
                }
            }
            // each sample's level: sample k in bit k % 64 of word k / 64
            Block::Bits { slot, start, words, count } => {
                let lane = &mut self.lanes[slot];
                for k in 0..count {
                    let high = words[(k / 64) as usize] >> (k % 64) & 1 == 1;
                    if high != (lane.level == Level::High) {
                        lane.edges.push(start + k);
                        lane.level = if high { Level::High } else { Level::Low };
                    }
                }
            }
            Block::Advance { .. } => {}
            Block::Packed { .. } => return Err(DeviceError::new("The driver sends no packed blocks.")),
        }
        Ok(())
    }

    fn note(&mut self, note: Note) {
        // the driver's two ways to say that samples are missing
        if ["The analyser dropped ", "Part of the stream did not come through"]
            .iter()
            .any(|start| note.message.starts_with(start))
        {
            self.dropped.push(note.message);
        }
    }
}

fn main() -> ExitCode {
    let words: Vec<String> = std::env::args().skip(1).collect();
    let Some((port, names)) = words.split_first() else {
        println!("usage: dla_play <the board's serial port> [<signal> ...], or dla_play list");
        return ExitCode::FAILURE;
    };
    if port == "list" {
        for signal in SIGNALS {
            println!("{}: {} steps a second", signal.name, signal.step_hz);
        }
        return ExitCode::SUCCESS;
    }
    if let Some(name) = names.iter().find(|name| !SIGNALS.iter().any(|signal| signal.name == **name)) {
        println!("There is no signal {name}; dla_play list names them.");
        return ExitCode::FAILURE;
    }
    match run(port, names) {
        Ok(0) => {
            println!("PASSED");
            ExitCode::SUCCESS
        }
        Ok(wrong) => {
            println!("FAILED: {wrong} not right");
            ExitCode::FAILURE
        }
        Err(error) => {
            println!("{error}");
            ExitCode::FAILURE
        }
    }
}

fn run(port: &str, names: &[String]) -> Result<u32, String> {
    find::only().map_err(|error| error.0)?;
    let mut board = Board::open(port)?;
    let mut wrong = 0;
    for signal in SIGNALS.iter().filter(|s| names.is_empty() || names.iter().any(|name| name == s.name)) {
        // a signal that fails does not keep the others from being played
        match play(&mut board, signal) {
            Ok(said) => println!("{}: right, {said}", signal.name),
            Err(why) => {
                wrong += 1;
                println!("{}: WRONG, {why}", signal.name);
            }
        }
    }
    board.ask("OUT 0")?;
    Ok(wrong)
}

#[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn play(board: &mut Board<Serial>, signal: &Signal) -> Result<String, String> {
    let original = signal.capture()?;
    let steps = Steps::of(&original, signal.step_hz)?;
    board.ask(&format!("OUT {:x}", steps.inputs))?;
    board.load(&steps.words)?;

    let driver = FnirsiDlaEngineDriver;
    let listed = driver.enumerate();
    let info = listed.first().ok_or("No FNIRSI DLA is connected.")?;
    let mut device = driver.open(&info.id).map_err(|error| error.0)?;
    let seconds = steps.words.len() as f64 / f64::from(signal.step_hz) + AROUND_SECONDS;
    device
        .configure(&CaptureConfig {
            channels: (0..CHANNELS).collect(),
            sample_rate_hz: signal.rate_hz(),
            samples: (seconds * signal.rate_hz()) as u64,
            mode: CaptureMode::Stream,
            threshold_volts: None,
            trigger: None,
        })
        .map_err(|error| error.0)?;
    let mut recorder = Recorder {
        board,
        start: format!("PLAY {}", signal.step_hz),
        lanes: Vec::new(),
        rate: signal.rate_hz(),
        dropped: Vec::new(),
    };
    let outcome = device.run(&mut recorder, &StopSignal::new()).map_err(|error| error.0);
    device.close();
    let Recorder { board, lanes, rate, dropped, .. } = recorder;
    outcome?;
    board.answer()?;
    let status = board.ask("PLAY STATUS")?;
    if !status.starts_with("OK PLAY done") || status.contains("too high") {
        return Err(format!("the board did not play it whole: {status}"));
    }
    if let Some(note) = dropped.first() {
        return Err(format!("the analyser lost samples: {note}"));
    }
    let captured = GenCapture { title: original.title.clone(), rate, sample_count: 0, channels: Vec::new() };
    let captured = line_up(
        &original,
        &steps,
        &GenCapture {
            channels: (0..).zip(lanes).map(|(index, lane)| (index, format!("IN{index}"), lane)).collect(),
            ..captured
        },
    )?;
    difference(&original, &captured, steps.step_hz)
}
