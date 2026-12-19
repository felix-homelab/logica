//! Captures through the engine's driver interface from an analyser that runs Logica's firmware
//! with the inputs design (`gateware/inputs`) in its FPGA, on USB 3: lists it, opens it,
//! configures a Stream and runs it into a sink that counts each channel's edges.
//!
//! ```text
//! cargo run --release -p logica-fnirsi-dla --example dla_capture -- [rate] [samples] [channels] [trigger]
//! ```
//!
//! rate in samples per second (1,000,000), samples per channel (10,000,000), the highest
//! channel (3: channels 0 to 3) and, as a trigger, `rise<n>` or `fall<n>` on channel n with
//! 10 % of the samples before it. The design's test outputs stay off unless
//! `LOGICA_TEST_OUTPUTS=1` is set: then PWM0 to PWM3 put out 1 MHz, 500, 250 and 125 kHz, which
//! wired to IN0 to IN3 gives each channel a known frequency. They are a hardware output: only
//! with the outputs wired to the inputs and nothing else on them.
//!
//! With `LOGICA_WORDS=<n>`, it prints the first n changes of the 32 channels taken as one word,
//! with the sample each came at: for designs that send words rather than levels, such as the
//! memory's bench design (`gateware/memory`), which reports its sweep that way.
//!
//! With `LOGICA_STOP_AFTER=<seconds>`, the capture is stopped that long after it started, as the
//! person's stop does, and it says how long the stop took to end it. It says first whether the
//! firmware relays until stopped or with a count.

use std::process::ExitCode;
use std::time::{Duration, Instant};

use logica_core::Sample;
use logica_core::capture::{ChannelInfo, Note};
use logica_core::store::Level;
use logica_device::Device;
use logica_device::usb::NusbTransport;
use logica_device::{
    Block, BlockSink, CaptureConfig, CaptureMode, DeviceError, StopSignal, Trigger, TriggerCondition,
    TriggerKind, TriggerLevel, VirtualDriver,
};
use logica_fnirsi_dla::FnirsiDlaEngineDriver;
use logica_fnirsi_dla::boot::UsbLink;
use logica_fnirsi_dla::capture::OurAnalyser;
use logica_fnirsi_dla::fpga_wire::InputsSetting;
use logica_fnirsi_dla::ours::Firmware;

const KEPT: Sample = 1 << 20;

#[derive(Default)]
struct Counter {
    /// Edges are kept up to this sample: [`KEPT`], or all of them for the words.
    keep: Sample,
    edges: Vec<u64>,
    first_edge: Vec<Option<Sample>>,
    /// Each channel's edges in the first [`KEPT`] samples, to say what it did at the trigger.
    early: Vec<Vec<Sample>>,
    initial: Vec<Level>,
    end: Sample,
    trigger: Option<Sample>,
    notes: Vec<String>,
}

impl BlockSink for Counter {
    fn begin(&mut self, channels: &[ChannelInfo], initial: &[Level], _rate: f64) -> Result<(), DeviceError> {
        self.edges = vec![0; channels.len()];
        self.first_edge = vec![None; channels.len()];
        self.early = vec![Vec::new(); channels.len()];
        self.initial = initial.to_vec();
        Ok(())
    }

    fn block(&mut self, block: Block<'_>) -> Result<(), DeviceError> {
        match block {
            Block::Transitions { slot, edges } => {
                self.edges[slot] += edges.len() as u64;
                self.first_edge[slot].get_or_insert(edges[0]);
                let keep = self.keep;
                self.early[slot].extend(edges.iter().take_while(|&&edge| edge < keep));
            }
            Block::Advance { end } => self.end = end,
            _ => return Err(DeviceError::new("expected edges and advances")),
        }
        Ok(())
    }

    fn note(&mut self, note: Note) {
        self.notes.push(note.message);
    }

    fn trigger(&mut self, at: Sample) {
        self.trigger = Some(at);
    }
}

fn main() -> ExitCode {
    let words: Vec<String> = std::env::args().skip(1).collect();
    let number =
        |at: usize, default: u64| words.get(at).and_then(|word| word.parse().ok()).unwrap_or(default);
    let rate = number(0, 1_000_000);
    let samples = number(1, 10_000_000);
    let highest = u32::try_from(number(2, 3)).unwrap_or(3);
    let trigger = words.get(3).and_then(|word| {
        let (kind, line) = if let Some(line) = word.strip_prefix("rise") {
            (TriggerKind::Rising, line)
        } else {
            (TriggerKind::Falling, word.strip_prefix("fall")?)
        };
        Some(Trigger {
            levels: vec![TriggerLevel {
                conditions: vec![TriggerCondition { channel: line.parse().ok()?, kind }],
                count: 1,
                continuous: false,
            }],
            position_percent: Some(10.0),
        })
    });
    match run(rate, samples, highest, trigger) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            println!("{error}");
            ExitCode::FAILURE
        }
    }
}

#[allow(clippy::cast_precision_loss)]
fn run(rate: u64, samples: u64, highest: u32, trigger: Option<Trigger>) -> Result<(), String> {
    let driver = FnirsiDlaEngineDriver;
    let listed = driver.enumerate();
    let Some(info) = listed.first() else {
        return Err("No FNIRSI DLA is connected.".into());
    };
    println!(
        "{} with {} ({}), {} channels{}",
        info.model,
        info.firmware.as_deref().unwrap_or("unknown firmware"),
        info.link_speed.as_deref().unwrap_or("link unknown"),
        info.channels,
        info.waiting.as_deref().map(|why| format!(": {why}")).unwrap_or_default()
    );
    // asked before the device is opened, and let go: what the list does not say: how the firmware relays (both firmwares say 0.2.0)
    if let Ok(Some(transport)) = NusbTransport::open(0x1a86, 0x5537)
        && let Ok(firmware) = Firmware::identify(UsbLink::new(transport))
    {
        println!(
            "The firmware's relay {}.",
            if firmware.relays_until_stopped() { "runs until it is stopped" } else { "has a count" }
        );
    }
    let mut device: Box<dyn Device> = if std::env::var("LOGICA_TEST_OUTPUTS").is_ok_and(|value| value == "1")
    {
        // the bench only: the analyser opened directly, with the design's test outputs on
        let transport =
            NusbTransport::open(0x1a86, 0x5537).map_err(|error| error.0)?.ok_or("The DLA went away.")?;
        let firmware = Firmware::identify(UsbLink::new(transport)).map_err(|error| error.to_string())?;
        println!("The test outputs are on: PWM0 to PWM3 put out 1 MHz, 500, 250 and 125 kHz.");
        Box::new(
            OurAnalyser::new(firmware, info.clone())
                .with_setting(InputsSetting { test_outputs: true, ..InputsSetting::LOGIC_3V3 }),
        )
    } else {
        driver.open(&info.id).map_err(|error| error.0)?
    };
    let config = CaptureConfig {
        channels: (0..=highest).collect(),
        sample_rate_hz: rate as f64,
        samples,
        mode: CaptureMode::Stream,
        threshold_volts: None,
        trigger,
    };
    device.configure(&config).map_err(|error| error.0)?;
    let words: Option<usize> = std::env::var("LOGICA_WORDS").ok().and_then(|value| value.parse().ok());
    let mut sink = Counter { keep: if words.is_some() { Sample::MAX } else { KEPT }, ..Counter::default() };
    let started = Instant::now();
    let stop = StopSignal::new();
    let stop_after: Option<f64> =
        std::env::var("LOGICA_STOP_AFTER").ok().and_then(|value| value.parse().ok());
    let stopped_at = std::sync::Arc::new(std::sync::Mutex::new(None::<Instant>));
    if let Some(after) = stop_after {
        let (stop, stopped_at) = (stop.clone(), stopped_at.clone());
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs_f64(after));
            *stopped_at.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(Instant::now());
            stop.stop();
        });
    }
    let outcome = device.run(&mut sink, &stop).map_err(|error| error.0)?;
    let ended = Instant::now();
    let seconds = started.elapsed().as_secs_f64();
    device.close();
    if let Some(asked) = *stopped_at.lock().unwrap_or_else(std::sync::PoisonError::into_inner) {
        println!(
            "Stopped {:.0} ms after the stop was asked for.",
            ended.saturating_duration_since(asked).as_secs_f64() * 1000.0
        );
    }
    println!(
        "{} samples ({:.2} s of signal) in {seconds:.2} s{}.",
        outcome.samples,
        outcome.samples as f64 / rate as f64,
        if outcome.stopped { ", stopped early" } else { "" }
    );
    for (slot, edges) in sink.edges.iter().enumerate() {
        let hz = *edges as f64 / 2.0 / (sink.end as f64 / rate as f64);
        println!(
            "CH{slot}: starts {:?}, {edges} edges ({:.0} Hz), the first at {:?}",
            sink.initial[slot], hz, sink.first_edge[slot]
        );
    }
    if let Some(at) = sink.trigger {
        println!("The trigger at sample {at}.");
        if at < KEPT {
            for (slot, edges) in sink.early.iter().enumerate() {
                let level = |sample: Sample| {
                    let flips = edges.iter().filter(|&&edge| edge <= sample).count();
                    u8::from(sink.initial[slot] == Level::High) ^ u8::from(flips % 2 == 1)
                };
                let near: Vec<i128> = edges
                    .iter()
                    .map(|&edge| i128::from(edge) - i128::from(at))
                    .filter(|offset| offset.abs() <= 8)
                    .collect();
                println!(
                    "CH{slot} at the trigger: {} before, {} at it; edges near it at {near:?}",
                    level(at.saturating_sub(1)),
                    level(at)
                );
            }
        }
    }
    if let Some(most) = words {
        print_words(&sink, most);
    }
    for note in &sink.notes {
        println!("Note: {note}");
    }
    Ok(())
}

/// The channels taken as one word, bit n from channel n: each change up to `most`, with its
/// sample.
fn print_words(sink: &Counter, most: usize) {
    let mut edges: Vec<(Sample, usize)> = sink
        .early
        .iter()
        .enumerate()
        .flat_map(|(slot, edges)| edges.iter().map(move |&edge| (edge, slot)))
        .collect();
    edges.sort_unstable();
    let mut word: u32 = sink
        .initial
        .iter()
        .enumerate()
        .filter(|(_, level)| **level == Level::High)
        .fold(0, |word, (slot, _)| word | (1 << slot));
    println!("Words: {word:08x} at the start");
    let mut shown = 0;
    let mut at = 0;
    while at < edges.len() && shown < most {
        let sample = edges[at].0;
        while at < edges.len() && edges[at].0 == sample {
            word ^= 1 << edges[at].1;
            at += 1;
        }
        println!("{sample:>12} {word:08x}");
        shown += 1;
    }
}
