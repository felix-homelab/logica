//! A hardware check of the DLA driver (not part of the automated tests; CI has no analyser).
//!
//! Wire PWM0-PWM3 to IN0-IN3, then run
//!
//! ```text
//! cargo run --release -p logica-fnirsi-dla --example dla_check
//! ```
//!
//! It drives the four outputs at different frequencies and duties, captures them through the
//! driver in Buffer and Stream at several rates and channel sets, and checks each channel's
//! frequency, duty and the trigger position. It uses the device's channel count and trigger
//! levels, so it runs on both the 32-channel DLA-32 Plus and the 16-channel DLA-16 Plus. It
//! prints one line per check and exits non-zero when one fails.

use std::process::ExitCode;
use std::time::Instant;

use logica_core::Sample;
use logica_core::capture::{ChannelInfo, Note};
use logica_core::store::Level;
use logica_device::{
    Block, BlockSink, CaptureConfig, CaptureMode, Device, DeviceError, Output, StopSignal, Trigger,
    TriggerCondition, TriggerKind, TriggerLevel, UsbDriver,
};
use logica_fnirsi_dla::FnirsiDla;
use logica_fnirsi_dla::find;

/// The outputs as driven: frequency in Hz and duty in percent for PWM0-PWM3.
const OUTPUTS: [(f64, f64); 4] = [(1_000.0, 50.0), (2_000.0, 25.0), (3_000.0, 50.0), (4_000.0, 75.0)];

/// Per-slot edge statistics.
#[derive(Default)]
struct Measure {
    channels: Vec<u32>,
    samples: Vec<u64>,
    high: Vec<u64>,
    rises: Vec<Vec<Sample>>,
    level: Vec<bool>,
    trigger: Option<Sample>,
}

impl BlockSink for Measure {
    fn begin(&mut self, channels: &[ChannelInfo], _initial: &[Level], _rate: f64) -> Result<(), DeviceError> {
        let n = channels.len();
        self.channels = channels.iter().map(|c| c.index).collect();
        self.samples = vec![0; n];
        self.high = vec![0; n];
        self.rises = vec![Vec::new(); n];
        self.level = vec![false; n];
        Ok(())
    }

    fn block(&mut self, block: Block<'_>) -> Result<(), DeviceError> {
        let Block::Bits { slot, start, words, count } = block else {
            return Err(DeviceError::new("expected bit words"));
        };
        if start == 0 {
            self.level[slot] = words.first().is_some_and(|w| w & 1 == 1);
        }
        for (k, &word) in words.iter().enumerate() {
            let base = k as u64 * 64;
            let n = (count - base).min(64);
            let word = if n == 64 { word } else { word & ((1 << n) - 1) };
            self.high[slot] += u64::from(word.count_ones());
            // a rising edge where a bit is 1 and the one before it was 0
            let before = (word << 1) | u64::from(self.level[slot]);
            let mut rises = word & !before;
            if n < 64 {
                rises &= (1 << n) - 1;
            }
            while rises != 0 {
                let bit = rises.trailing_zeros();
                if self.rises[slot].len() < 100_000 {
                    self.rises[slot].push(start + base + u64::from(bit));
                }
                rises &= rises - 1;
            }
            self.level[slot] = word >> (n - 1) & 1 == 1;
        }
        self.samples[slot] = start + count;
        Ok(())
    }

    fn note(&mut self, _note: Note) {}

    fn trigger(&mut self, at: Sample) {
        self.trigger = Some(at);
    }
}

struct Check {
    name: String,
    config: CaptureConfig,
}

fn config(mode: CaptureMode, channels: Vec<u32>, rate: f64, samples: u64) -> CaptureConfig {
    CaptureConfig {
        channels,
        sample_rate_hz: rate,
        samples,
        mode,
        threshold_volts: Some(1.65),
        trigger: None,
    }
}

fn checks(channels: u32, trigger_levels: u32) -> Vec<Check> {
    use CaptureMode::{Buffer, Stream};
    let mut all = vec![
        ("Buffer, 4 channels at 10 MS/s", config(Buffer, vec![0, 1, 2, 3], 10e6, 1_000_000)),
        ("Buffer, 1 channel at 1 MS/s", config(Buffer, vec![2], 1e6, 100_000)),
        ("Buffer, channels 3 and 0 at 50 MS/s", config(Buffer, vec![3, 0], 50e6, 5_000_000)),
        ("Buffer, 9 channels at 500 MS/s", config(Buffer, (0..9).collect(), 500e6, 20_000_000)),
        ("Buffer, 8 channels at 1 GS/s", config(Buffer, (0..8).collect(), 1e9, 50_000_000)),
        ("Stream, 2 channels at 2 MS/s", config(Stream, vec![1, 3], 2e6, 1_000_000)),
        ("Stream, 16 channels at 125 MS/s for 1 s", config(Stream, (0..16).collect(), 125e6, 125_000_000)),
        ("Stream, 4 channels at 500 MS/s for 1 s", config(Stream, vec![0, 1, 2, 3], 500e6, 500_000_000)),
        ("Stream, 1 channel, 100 samples", config(Stream, vec![0], 10e6, 100)),
    ];
    if channels >= 32 {
        all.push((
            "Buffer, 32 channels at 250 MS/s, the whole memory",
            config(Buffer, (0..32).collect(), 250e6, 1 << 27),
        ));
        all.push((
            "Stream, 32 channels at 50 MS/s for 2 s",
            config(Stream, (0..32).collect(), 50e6, 100_000_000),
        ));
    } else {
        all.push((
            "Buffer, 16 channels at 500 MS/s, the whole memory",
            config(Buffer, (0..16).collect(), 500e6, 1 << 28),
        ));
    }
    if trigger_levels >= 2 {
        let mut triggered = config(Buffer, vec![0, 1, 2, 3], 10e6, 1_000_000);
        triggered.trigger = Some(Trigger {
            levels: vec![
                TriggerLevel {
                    conditions: vec![TriggerCondition { channel: 1, kind: TriggerKind::Rising }],
                    count: 1,
                    continuous: false,
                },
                TriggerLevel {
                    conditions: vec![TriggerCondition { channel: 0, kind: TriggerKind::Falling }],
                    count: 1,
                    continuous: false,
                },
            ],
            position_percent: Some(30.0),
            ..Trigger::default()
        });
        all.push(("Buffer, trigger on CH1 rising then CH0 falling, at 30 %", triggered));
    } else {
        let mut triggered = config(Buffer, vec![0, 1, 2, 3], 10e6, 1_000_000);
        triggered.trigger = Some(Trigger {
            levels: vec![TriggerLevel {
                conditions: vec![TriggerCondition { channel: 0, kind: TriggerKind::Falling }],
                count: 1,
                continuous: false,
            }],
            position_percent: Some(30.0),
            ..Trigger::default()
        });
        all.push(("Buffer, trigger on CH0 falling at 30 %", triggered));
    }
    let mut stream_triggered = config(Stream, vec![0, 1], 10e6, 2_000_000);
    stream_triggered.trigger = Some(Trigger {
        levels: vec![TriggerLevel {
            conditions: vec![TriggerCondition { channel: 3, kind: TriggerKind::Rising }],
            count: 1,
            continuous: false,
        }],
        position_percent: None,
        ..Trigger::default()
    });
    all.push(("Stream, trigger on CH3 rising (not captured)", stream_triggered));
    all.into_iter().map(|(name, config)| Check { name: name.to_string(), config }).collect()
}

/// Checks every captured channel against the output wired to it; returns the problems.
fn judge(check: &Check, m: &Measure) -> Vec<String> {
    let c = &check.config;
    let rate = c.sample_rate_hz;
    let mut problems = Vec::new();
    for (slot, &channel) in m.channels.iter().enumerate() {
        if m.samples[slot] != c.samples {
            problems.push(format!("CH{channel}: {} of {} samples", m.samples[slot], c.samples));
            continue;
        }
        let duty = m.high[slot] as f64 / c.samples as f64 * 100.0;
        let Some(&(hz, want_duty)) = OUTPUTS.get(channel as usize) else {
            if m.high[slot] != 0 {
                problems.push(format!("CH{channel} is not wired but read high {duty:.1} % of the time"));
            }
            continue;
        };
        let rises = &m.rises[slot];
        let period = rate / hz;
        if (c.samples as f64) < 3.0 * period {
            continue;
        }
        if rises.len() < 2 {
            problems.push(format!("CH{channel}: no edges"));
            continue;
        }
        // at high rates the jumper wires ring for a sample or two: keep rises most of a period apart
        let mut kept: Vec<Sample> = Vec::new();
        for &r in rises {
            if kept.last().is_none_or(|&k| (r - k) as f64 > period * 0.75) {
                kept.push(r);
            }
        }
        let rises = &kept;
        // compare whole periods only: the first and last rising edge
        let measured = (rises[rises.len() - 1] - rises[0]) as f64 / (rises.len() - 1) as f64;
        let gaps =
            rises.windows(2).filter(|w| ((w[1] - w[0]) as f64 - period).abs() > period * 0.01 + 2.0).count();
        if (measured - period).abs() > period * 0.001 + 1.0 || gaps > 0 {
            problems.push(format!(
                "CH{channel}: period {measured:.1} samples, want {period:.1}; {gaps} irregular"
            ));
        }
        if c.mode == CaptureMode::Buffer && (duty - want_duty).abs() > 3.0 {
            problems.push(format!("CH{channel}: duty {duty:.1} %, want {want_duty} %"));
        }
    }
    if let Some(t) = &c.trigger {
        let Some(at) = m.trigger else {
            problems.push("no trigger position was reported".into());
            return problems;
        };
        if c.mode == CaptureMode::Buffer {
            let permille = (t.position_percent.unwrap_or(1.0) * 10.0).round();
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let want = c.samples * permille as u64 / 1000;
            if at.abs_diff(want) > 1 {
                problems.push(format!("trigger at {at}, want {want}"));
            }
            // CH0 falls at the trigger (within the device's few samples of latency)
            let slot = m.channels.iter().position(|&ch| ch == 0).expect("CH0 is captured");
            let rises = &m.rises[slot];
            let fall = rate / OUTPUTS[0].0 * OUTPUTS[0].1 / 100.0;
            let near = rises.iter().any(|&r| {
                let falling = r as f64 + fall;
                (falling - at as f64).abs() < 50.0
            });
            if !near {
                problems.push(format!("CH0 does not fall near the trigger at {at}"));
            }
        }
    }
    problems
}

fn main() -> ExitCode {
    let run = || -> Result<bool, DeviceError> {
        let transport = find::open_only()?.ok_or_else(|| DeviceError::new("No FNIRSI DLA is connected."))?;
        let mut device: Box<dyn Device> = FnirsiDla.open(Box::new(transport))?;
        let info = device.info().clone();
        let trigger_levels = device.capabilities().trigger_levels;
        println!(
            "{} {} firmware {:?}, {:?}; {} channels, {} trigger levels",
            info.id, info.model, info.firmware, info.link_speed, info.channels, trigger_levels
        );
        for (index, &(frequency_hz, duty_percent)) in (0u32..).zip(OUTPUTS.iter()) {
            device.set_output(Output { index, enabled: true, frequency_hz, duty_percent })?;
        }
        let mut ok = true;
        let only = std::env::var("DLA_CHECK").ok();
        for check in checks(info.channels, trigger_levels)
            .into_iter()
            .filter(|c| only.as_ref().is_none_or(|o| c.name.contains(o.as_str())))
        {
            device.configure(&check.config)?;
            let mut m = Measure::default();
            let started = Instant::now();
            let outcome = device.run(&mut m, &StopSignal::new());
            let seconds = started.elapsed().as_secs_f64();
            let problems = match outcome {
                Ok(_) => judge(&check, &m),
                Err(error) => vec![error.0],
            };
            ok &= problems.is_empty();
            let verdict = if problems.is_empty() { "ok" } else { "FAILED" };
            println!("{verdict:6} {} ({seconds:.2} s) {}", check.name, problems.join("; "));
        }
        // switched off, every input reads low
        for index in 0..4 {
            device.set_output(Output { index, enabled: false, frequency_hz: 1.0, duty_percent: 0.0 })?;
        }
        let quiet = config(CaptureMode::Buffer, vec![0, 1, 2, 3], 10e6, 100_000);
        device.configure(&quiet)?;
        let mut m = Measure::default();
        device.run(&mut m, &StopSignal::new())?;
        let off = m.high.iter().all(|&h| h == 0);
        ok &= off;
        println!("{:6} Outputs off read low", if off { "ok" } else { "FAILED" });
        device.close();
        Ok(ok)
    };
    match run() {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(error) => {
            eprintln!("{}", error.0);
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_check_list_follows_the_model() {
        let dl32 = checks(32, 16);
        let dl16 = checks(16, 1);
        assert!(dl32.iter().any(|c| c.name.contains("32 channels at 250 MS/s")));
        assert!(dl32.iter().any(|c| c.name.contains("CH1 rising then CH0 falling")));
        assert!(!dl16.iter().any(|c| c.name.contains("32 channels")));
        assert!(dl16.iter().any(|c| c.name.contains("16 channels at 500 MS/s")));
        assert!(dl16.iter().any(|c| c.name.contains("CH0 falling at 30 %")));
        for check in &dl16 {
            assert!(check.config.channels.iter().all(|&channel| channel < 16));
            if let Some(trigger) = &check.config.trigger {
                assert!(trigger.levels.len() <= 1);
            }
        }
    }
}
