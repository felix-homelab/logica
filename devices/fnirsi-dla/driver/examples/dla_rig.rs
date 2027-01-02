//! Hardware rig for the FNIRSI DLA-32 Plus: outputs, sample rates, triggers and a soak.
//!
//! Wire the analyser's PWM0-PWM3 to its inputs IN0-IN3, then:
//!
//! ```text
//! cargo run --release -p logica-fnirsi-dla --example dla_rig -- all
//! cargo run --release -p logica-fnirsi-dla --example dla_rig -- soak 240
//! ```
//!
//! Every check prints one line; the exit code is non-zero when any check failed. The rig is a
//! bench tool, not part of the tests: it needs an analyser with the loopback wired.
#![allow(clippy::cast_precision_loss, clippy::cast_possible_truncation, clippy::cast_sign_loss)]

use std::process::ExitCode;
use std::time::{Duration, Instant};

use logica_core::Sample;
use logica_core::capture::{ChannelInfo, Note};
use logica_core::store::Level;
use logica_device::{
    Block, BlockSink, CaptureConfig, CaptureMode, Device, DeviceError, Output, StopSignal, Trigger,
    TriggerCondition, TriggerKind, TriggerLevel, UsbDriver,
};
use logica_fnirsi_dla::FnirsiDla;
use logica_fnirsi_dla::find;

/// The four outputs as the analyser's own test signal: PWM0 1 kHz 50 %, PWM1 2 kHz 25 %,
/// PWM2 3 kHz 50 %, PWM3 4 kHz 75 %.
const SIGNAL: [(f64, f64); 4] = [(1_000.0, 50.0), (2_000.0, 25.0), (3_000.0, 50.0), (4_000.0, 75.0)];

// ---------------------------------------------------------------------------------------------
// Measurement

/// Per-slot edge statistics, and the raw bit words when a test needs single samples.
#[derive(Default)]
struct Measure {
    channels: Vec<u32>,
    samples: Vec<u64>,
    high: Vec<u64>,
    rises: Vec<Vec<Sample>>,
    level: Vec<bool>,
    words: Vec<Vec<u64>>,
    store: bool,
    trigger: Option<Sample>,
}

impl Measure {
    fn new(store: bool) -> Measure {
        Measure { store, ..Measure::default() }
    }

    fn sample_at(&self, slot: usize, index: Sample) -> Option<bool> {
        let word = *self.words.get(slot)?.get((index / 64) as usize)?;
        Some(word >> (index % 64) & 1 == 1)
    }

    fn period(&self, slot: usize) -> Option<f64> {
        let rises = self.rises.get(slot)?;
        if rises.len() < 3 {
            return None;
        }
        let mut spacings: Vec<f64> = rises.windows(2).map(|w| (w[1] - w[0]) as f64).collect();
        spacings.sort_by(|a, b| a.partial_cmp(b).expect("no NaN"));
        Some(spacings[spacings.len() / 2])
    }

    /// Rising edges whose spacing is off the median by more than `tolerance` (a gap or a glitch).
    fn irregular(&self, slot: usize, tolerance: f64) -> usize {
        let Some(period) = self.period(slot) else { return 0 };
        self.rises[slot].windows(2).filter(|w| ((w[1] - w[0]) as f64 - period).abs() > tolerance).count()
    }

    fn duty(&self, slot: usize) -> Option<f64> {
        let samples = *self.samples.get(slot)?;
        (samples > 0).then(|| self.high[slot] as f64 / samples as f64 * 100.0)
    }

    fn slot_of(&self, channel: u32) -> Option<usize> {
        self.channels.iter().position(|&c| c == channel)
    }
}

impl BlockSink for Measure {
    fn begin(&mut self, channels: &[ChannelInfo], _initial: &[Level], _rate: f64) -> Result<(), DeviceError> {
        let n = channels.len();
        self.channels = channels.iter().map(|c| c.index).collect();
        self.samples = vec![0; n];
        self.high = vec![0; n];
        self.rises = vec![Vec::new(); n];
        self.words = vec![Vec::new(); n];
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
        if self.store && self.words[slot].len() < 65_536 {
            self.words[slot].extend_from_slice(words);
        }
        for (k, &word) in words.iter().enumerate() {
            let base = k as u64 * 64;
            let n = (count - base).min(64);
            let word = if n == 64 { word } else { word & ((1 << n) - 1) };
            self.high[slot] += u64::from(word.count_ones());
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

// ---------------------------------------------------------------------------------------------
// The rig

struct Rig {
    device: Box<dyn Device>,
    checks: u32,
    failed: u32,
}

impl Rig {
    fn open() -> Result<Rig, DeviceError> {
        let transport = find::open_only()?.ok_or_else(|| DeviceError::new("No FNIRSI DLA is connected."))?;
        let device: Box<dyn Device> = FnirsiDla.open(Box::new(transport))?;
        let info = device.info();
        println!(
            "{} {} firmware {:?}, {:?}; {} channels, {} trigger levels",
            info.id,
            info.model,
            info.firmware,
            info.link_speed,
            info.channels,
            device.capabilities().trigger_levels
        );
        Ok(Rig { device, checks: 0, failed: 0 })
    }

    fn check(&mut self, name: &str, good: bool, detail: impl Into<String>) {
        self.checks += 1;
        if !good {
            self.failed += 1;
        }
        println!("{:5} {:<64} {}", if good { "ok" } else { "FAIL" }, name, detail.into());
    }

    fn capture(&mut self, config: &CaptureConfig) -> Result<Measure, DeviceError> {
        self.capture_with(config, false)
    }

    fn capture_with(&mut self, config: &CaptureConfig, store: bool) -> Result<Measure, DeviceError> {
        self.device.configure(config)?;
        let mut measure = Measure::new(store);
        self.device.run(&mut measure, &StopSignal::new())?;
        Ok(measure)
    }

    fn signal_on(&mut self) -> Result<(), DeviceError> {
        for (index, &(frequency_hz, duty_percent)) in SIGNAL.iter().enumerate() {
            self.device.set_output(Output {
                index: index as u32,
                enabled: true,
                frequency_hz,
                duty_percent,
            })?;
        }
        Ok(())
    }

    fn outputs_off(&mut self) {
        for index in 0..self.device.capabilities().outputs {
            let _ = self.device.set_output(Output {
                index,
                enabled: false,
                frequency_hz: 1.0,
                duty_percent: 0.0,
            });
        }
    }

    /// The fastest rate the device offers for `channels` in `mode` (the driver's own rule).
    fn max_rate(&self, mode: CaptureMode, channels: usize) -> f64 {
        let n = channels as u32;
        self.device
            .capabilities()
            .limits
            .iter()
            .find(|l| n <= l.max_channels && (l.modes.is_empty() || l.modes.contains(&mode)))
            .map_or(0.0, |l| l.max_rate_hz)
    }

    // -- outputs ----------------------------------------------------------------------------

    fn outputs(&mut self) -> Result<(), DeviceError> {
        let rates = self.device.capabilities().rates_hz.clone();
        // frequencies of the device's own PWM, measured against the sampler
        let frequencies = [
            1.0,
            2.0,
            10.0,
            100.0,
            1_000.0,
            10_000.0,
            100_000.0,
            1_000_000.0,
            2_000_000.0,
            5_000_000.0,
            10_000_000.0,
            20_000_000.0,
        ];
        for &frequency in &frequencies {
            self.device.set_output(Output {
                index: 0,
                enabled: true,
                frequency_hz: frequency,
                duty_percent: 50.0,
            })?;
            let rate = rates.iter().copied().find(|&r| r >= frequency * 20.0).unwrap_or(1e9);
            let samples = ((rate / frequency * 3.0).ceil() as u64).max(20_000);
            let config = buffer(vec![0], rate, samples);
            match self.capture(&config) {
                Ok(m) => {
                    let want = rate / frequency;
                    let got = m.period(0);
                    let good = got.is_some_and(|p| (p - want).abs() <= want * 0.005 + 1.0)
                        && m.irregular(0, want * 0.01 + 2.0) == 0;
                    let duty = m.duty(0).unwrap_or(-1.0);
                    let duty_tolerance = 100.0 / want / 2.0 + 1.5;
                    self.check(
                        &format!("output {frequency} Hz"),
                        good && (duty - 50.0).abs() <= duty_tolerance,
                        format!(
                            "period {:?} samples, want {want:.1}, duty {duty:.1} %",
                            got.map(|p| (p * 100.0).round() / 100.0)
                        ),
                    );
                }
                Err(error) => self.check(&format!("output {frequency} Hz"), false, error.0),
            }
        }

        // duty sweep on output 1 at 1 kHz
        self.device.set_output(Output {
            index: 1,
            enabled: true,
            frequency_hz: 1_000.0,
            duty_percent: 50.0,
        })?;
        for duty in [1.0, 10.0, 25.0, 50.0, 75.0, 90.0, 99.0] {
            self.device.set_output(Output {
                index: 1,
                enabled: true,
                frequency_hz: 1_000.0,
                duty_percent: duty,
            })?;
            let config = buffer(vec![1], 1e6, 20_000);
            match self.capture(&config) {
                Ok(m) => {
                    let got = m.duty(0).unwrap_or(-1.0);
                    self.check(
                        &format!("output duty {duty} %"),
                        (got - duty).abs() < 1.5,
                        format!("measured {got:.2} %"),
                    );
                }
                Err(error) => self.check(&format!("output duty {duty} %"), false, error.0),
            }
        }

        // 3.333333 MHz comes out as a 300 ns period (measured before at 300 ns)
        self.device.set_output(Output {
            index: 0,
            enabled: true,
            frequency_hz: 3_333_333.0,
            duty_percent: 50.0,
        })?;
        let config = buffer(vec![0], 1e9, 100_000);
        match self.capture(&config) {
            Ok(m) => {
                let got = m.period(0).unwrap_or(-1.0);
                self.check(
                    "3.333333 MHz is 300 ns",
                    (got - 300.0).abs() <= 1.0,
                    format!("{got:.1} samples at 1 GS/s"),
                );
            }
            Err(error) => self.check("3.333333 MHz is 300 ns", false, error.0),
        }

        // the four outputs are phase-aligned
        for index in 0..4 {
            self.device.set_output(Output {
                index,
                enabled: true,
                frequency_hz: 1_000_000.0,
                duty_percent: 50.0,
            })?;
        }
        let config = buffer(vec![0, 1, 2, 3], 50e6, 100_000);
        match self.capture(&config) {
            Ok(m) => {
                let firsts: Vec<Option<Sample>> = (0..4).map(|slot| m.rises[slot].first().copied()).collect();
                let spread = match firsts.iter().flatten().copied().collect::<Vec<_>>().as_slice() {
                    [] => f64::INFINITY,
                    [first, rest @ ..] => {
                        rest.iter().fold(0.0_f64, |worst, &r| worst.max((r as f64 - *first as f64).abs()))
                    }
                };
                self.check("outputs 0-3 phase-aligned", spread <= 2.0, format!("spread {spread:.0} samples"));
            }
            Err(error) => self.check("outputs 0-3 phase-aligned", false, error.0),
        }

        self.outputs_off();
        let config = buffer(vec![0, 1, 2, 3], 10e6, 100_000);
        match self.capture(&config) {
            Ok(m) => {
                let quiet = (0..4).all(|slot| m.high[slot] == 0);
                self.check("outputs off read low", quiet, format!("high counts {:?}", m.high));
            }
            Err(error) => self.check("outputs off read low", false, error.0),
        }
        Ok(())
    }

    // -- rates ------------------------------------------------------------------------------

    fn rates(&mut self) -> Result<(), DeviceError> {
        self.signal_on()?;
        let all = self.device.capabilities().rates_hz.clone();
        let sets: [(usize, Vec<u32>); 5] = [
            (1, vec![0]),
            (4, vec![0, 1, 2, 3]),
            (8, (0..8).collect()),
            (16, (0..16).collect()),
            (32, (0..32).collect()),
        ];
        for (n, channels) in sets {
            let max = self.max_rate(CaptureMode::Buffer, n);
            let rates: Vec<f64> = if n <= 4 {
                all.iter().copied().filter(|&r| r <= max).collect()
            } else {
                vec![1e6, max / 2.0, max].into_iter().filter(|&r| r <= max && all.contains(&r)).collect()
            };
            for rate in rates {
                // three periods of the 1 kHz signal, at least 20 k samples
                let samples = ((rate / 1_000.0 * 3.0).ceil() as u64)
                    .max(20_000)
                    .min(buffer_limit(CaptureMode::Buffer, n));
                let config = buffer(channels.clone(), rate, samples);
                let name = format!("{n} channels at {} MS/s", rate / 1e6);
                match self.capture(&config) {
                    Ok(m) => {
                        let want = rate / 1_000.0;
                        let got = m.period(0);
                        let duty = m.duty(0).unwrap_or(-1.0);
                        let irregular = m.irregular(0, want * 0.01 + 2.0);
                        let good = got.is_some_and(|p| (p - want).abs() <= want * 0.002 + 1.0)
                            && irregular == 0
                            && (duty - 50.0).abs() < 3.0;
                        self.check(
                            &name,
                            good,
                            format!(
                                "period {:?}/{want:.1}, duty {duty:.1} %, {irregular} irregular",
                                got.map(|p| (p * 100.0).round() / 100.0)
                            ),
                        );
                    }
                    Err(error) => self.check(&name, false, error.0),
                }
            }
        }
        self.outputs_off();
        Ok(())
    }

    // -- triggers ---------------------------------------------------------------------------

    fn triggers(&mut self) -> Result<(), DeviceError> {
        // a rare event: 1 Hz on output 1, so the only rising edge in the window is the trigger
        self.device.set_output(Output { index: 1, enabled: true, frequency_hz: 1.0, duty_percent: 50.0 })?;
        for (percent, samples) in [(1.0, 100_000u64), (50.0, 100_000), (99.0, 100_000)] {
            let mut config = buffer(vec![0, 1], 1e6, samples);
            config.trigger = Some(Trigger {
                levels: vec![TriggerLevel {
                    conditions: vec![TriggerCondition { channel: 1, kind: TriggerKind::Rising }],
                    count: 1,
                    continuous: false,
                }],
                position_percent: Some(percent),
                ..Trigger::default()
            });
            let name = format!("trigger position {percent} % on a 1 Hz edge");
            match self.capture(&config) {
                Ok(m) => {
                    let want = (samples as f64 * percent / 100.0).round() as Sample;
                    let at = m.trigger.unwrap_or(u64::MAX);
                    let edges = m.rises[1].len();
                    let first: Vec<Sample> = m.rises[1].iter().take(6).copied().collect();
                    let good = at.abs_diff(want) <= 20 && edges == 1;
                    self.check(
                        &name,
                        good,
                        format!("trigger at {at}, want {want}, {edges} rising edges at {first:?}"),
                    );
                }
                Err(error) => self.check(&name, false, error.0),
            }
        }

        // two conditions in one level: CH0 high and CH1 high
        self.signal_on()?;
        {
            let mut config = buffer(vec![0, 1], 10e6, 100_000);
            config.trigger = Some(Trigger {
                levels: vec![TriggerLevel {
                    conditions: vec![
                        TriggerCondition { channel: 0, kind: TriggerKind::High },
                        TriggerCondition { channel: 1, kind: TriggerKind::High },
                    ],
                    count: 1,
                    continuous: false,
                }],
                position_percent: Some(50.0),
                ..Trigger::default()
            });
            match self.capture_with(&config, true) {
                Ok(m) => {
                    let at = m.trigger.unwrap_or(u64::MAX);
                    let both = m.sample_at(0, at) == Some(true) && m.sample_at(1, at) == Some(true);
                    self.check(
                        "trigger CH0 high AND CH1 high",
                        both,
                        format!("at {at}: CH0 {:?} CH1 {:?}", m.sample_at(0, at), m.sample_at(1, at)),
                    );
                }
                Err(error) => self.check("trigger CH0 high AND CH1 high", false, error.0),
            }
        }

        // a chain of levels: CH0 rising, then CH1 rising, then CH2 falling
        {
            let mut config = buffer(vec![0, 1, 2], 10e6, 100_000);
            config.trigger = Some(Trigger {
                levels: vec![
                    TriggerLevel {
                        conditions: vec![TriggerCondition { channel: 0, kind: TriggerKind::Rising }],
                        count: 1,
                        continuous: false,
                    },
                    TriggerLevel {
                        conditions: vec![TriggerCondition { channel: 1, kind: TriggerKind::Rising }],
                        count: 1,
                        continuous: false,
                    },
                    TriggerLevel {
                        conditions: vec![TriggerCondition { channel: 2, kind: TriggerKind::Falling }],
                        count: 1,
                        continuous: false,
                    },
                ],
                position_percent: Some(50.0),
                ..Trigger::default()
            });
            match self.capture_with(&config, true) {
                Ok(m) => {
                    let at = m.trigger.unwrap_or(u64::MAX);
                    let mut nearest = None;
                    for i in at.saturating_sub(600)..at + 600 {
                        if m.sample_at(2, i.saturating_sub(1)) == Some(true)
                            && m.sample_at(2, i) == Some(false)
                        {
                            nearest = Some(i as i64 - at as i64);
                            break;
                        }
                    }
                    self.check(
                        "trigger chain CH0 rise, CH1 rise, CH2 fall",
                        nearest.is_some_and(|d| d.abs() <= 50),
                        format!("at {at}: nearest CH2 falling edge {nearest:?} samples"),
                    );
                }
                Err(error) => self.check("trigger chain CH0 rise, CH1 rise, CH2 fall", false, error.0),
            }
        }

        // a Stream starts at the trigger: the first sample is the rising edge
        {
            let mut config = buffer(vec![0], 10e6, 100_000);
            config.mode = CaptureMode::Stream;
            config.trigger = Some(Trigger {
                levels: vec![TriggerLevel {
                    conditions: vec![TriggerCondition { channel: 0, kind: TriggerKind::Rising }],
                    count: 1,
                    continuous: false,
                }],
                position_percent: None,
                ..Trigger::default()
            });
            match self.capture_with(&config, true) {
                Ok(m) => {
                    let window: Vec<bool> = (0..24).filter_map(|i| m.sample_at(0, i)).collect();
                    let high = window.iter().position(|&b| b).unwrap_or(99);
                    self.check(
                        "stream starts at the trigger",
                        high <= 24,
                        format!(
                            "first samples {window:?}, first rise {:?}, {} edges",
                            m.rises[0].first(),
                            m.rises[0].len()
                        ),
                    );
                }
                Err(error) => self.check("stream starts at the trigger", false, error.0),
            }
        }

        // the trigger source need not be captured
        {
            let mut config = buffer(vec![0], 10e6, 100_000);
            config.trigger = Some(Trigger {
                levels: vec![TriggerLevel {
                    conditions: vec![TriggerCondition { channel: 3, kind: TriggerKind::Rising }],
                    count: 1,
                    continuous: false,
                }],
                position_percent: Some(50.0),
                ..Trigger::default()
            });
            match self.capture(&config) {
                Ok(m) => self.check(
                    "trigger on an uncaptured channel",
                    m.trigger.is_some(),
                    format!("trigger at {:?}", m.trigger),
                ),
                Err(error) => self.check("trigger on an uncaptured channel", false, error.0),
            }
        }

        // the continuous flag on level 0: does the trigger stay on that level?
        {
            self.signal_on()?;
            let mut config = buffer(vec![0, 1], 10e6, 100_000);
            config.trigger = Some(Trigger {
                levels: vec![
                    TriggerLevel {
                        conditions: vec![TriggerCondition { channel: 0, kind: TriggerKind::Rising }],
                        count: 1,
                        continuous: true,
                    },
                    TriggerLevel {
                        conditions: vec![TriggerCondition { channel: 1, kind: TriggerKind::Rising }],
                        count: 1,
                        continuous: false,
                    },
                ],
                position_percent: Some(50.0),
                ..Trigger::default()
            });
            match self.capture_with(&config, true) {
                Ok(m) => {
                    let at = m.trigger.unwrap_or(u64::MAX);
                    let near_rise = |slot: usize| {
                        (at.saturating_sub(80)..at + 80).any(|i| {
                            m.sample_at(slot, i.saturating_sub(1)) == Some(false)
                                && m.sample_at(slot, i) == Some(true)
                        })
                    };
                    let ch0 = near_rise(0);
                    let ch1 = near_rise(1);
                    // Measured: the flag does not hold the trigger on level 0; the chain still
                    // fires on level 1. Pinned here so a firmware change would be noticed.
                    self.check(
                        "continuous flag does not hold the trigger on level 0",
                        ch1 && !ch0,
                        format!("at {at}: CH0 edge near {ch0}, CH1 edge near {ch1} (level 1 fired)"),
                    );
                }
                Err(error) => self.check("trigger continuous flag on level 0", false, error.0),
            }
        }

        self.outputs_off();
        Ok(())
    }

    // -- limits -----------------------------------------------------------------------------

    fn limits(&mut self) {
        let cases: [(&str, CaptureConfig); 6] = [
            ("32 channels at 500 MS/s is refused", buffer((0..32).collect(), 500e6, 1_000)),
            ("1 channel at 3 MS/s is refused", buffer(vec![0], 3e6, 1_000)),
            ("channel 32 is refused", buffer(vec![32], 1e6, 1_000)),
            ("no channels is refused", buffer(vec![], 1e6, 1_000)),
            ("zero samples is refused", buffer(vec![0], 1e6, 0)),
            (
                "more samples than the buffer holds is refused",
                buffer(vec![0, 1, 2, 3], 1e6, buffer_limit(CaptureMode::Buffer, 4) + 1),
            ),
        ];
        for (name, config) in cases {
            let result = self.device.configure(&config);
            self.check(name, result.is_err(), result.err().map(|e| e.0).unwrap_or_default());
        }
    }

    // -- channel sets -----------------------------------------------------------------------

    fn masks(&mut self) -> Result<(), DeviceError> {
        self.signal_on()?;
        let sets: Vec<Vec<u32>> = vec![
            vec![0],
            vec![3, 0],
            vec![31, 0],
            vec![0, 31],
            vec![0, 1, 2, 3],
            vec![4, 3, 2, 1, 0],
            vec![2, 0, 1, 3],
            vec![5],
        ];
        for set in sets {
            let name = format!("channels {set:?}");
            let config = buffer(set.clone(), 10e6, 200_000);
            match self.capture(&config) {
                Ok(m) => {
                    let mut good = true;
                    let mut detail = String::new();
                    for &channel in &[0u32, 1, 2, 3] {
                        if !set.contains(&channel) {
                            continue;
                        }
                        let slot = m.slot_of(channel).expect("an enabled channel has a slot");
                        let want = 10e6 / SIGNAL[channel as usize].0;
                        let period = m.period(slot).unwrap_or(-1.0);
                        let duty = m.duty(slot).unwrap_or(-1.0);
                        if (period - want).abs() > want * 0.01 + 2.0
                            || (duty - SIGNAL[channel as usize].1).abs() > 3.0
                        {
                            good = false;
                        }
                        detail.push_str(&format!(" CH{channel} period {period:.0} duty {duty:.1};"));
                    }
                    if detail.is_empty() {
                        detail = " no wired channel".into();
                    }
                    self.check(&name, good, detail);
                }
                Err(error) => self.check(&name, false, error.0),
            }
        }
        self.outputs_off();
        Ok(())
    }

    // -- stream -----------------------------------------------------------------------------

    fn stream(&mut self) -> Result<(), DeviceError> {
        self.signal_on()?;
        let cases: Vec<(Vec<u32>, f64, u64)> = vec![
            (vec![0], 1e9, 500_000_000),
            (vec![0, 1], 1e9, 300_000_000),
            (vec![0, 1, 2, 3], 500e6, 200_000_000),
            ((0..8).collect(), 250e6, 100_000_000),
            ((0..16).collect(), 125e6, 50_000_000),
            ((0..32).collect(), 50e6, 100_000_000),
        ];
        for (channels, rate, samples) in cases {
            let mut config = buffer(channels.clone(), rate, samples);
            config.mode = CaptureMode::Stream;
            let name = format!("stream {:<2} ch at {} MS/s, {samples} samples", channels.len(), rate / 1e6);
            let started = Instant::now();
            match self.capture(&config) {
                Ok(m) => {
                    let want = rate / 1_000.0;
                    let period = m.period(0).unwrap_or(-1.0);
                    let irregular = m.irregular(0, 1.0);
                    let good = (period - want).abs() <= 1.0 && irregular == 0;
                    self.check(
                        &name,
                        good,
                        format!(
                            "period {period:.0}/{want:.0}, {irregular} irregular, {:.1} s",
                            started.elapsed().as_secs_f64()
                        ),
                    );
                }
                Err(error) => self.check(&name, false, error.0),
            }
        }
        self.outputs_off();
        Ok(())
    }

    // -- stream gaps ------------------------------------------------------------------------

    /// Hunts for dropped or repeated samples in the fastest offered Stream: CH0 runs at 1 kHz,
    /// exactly 50,000 samples per period at 50 MS/s, so any spacing other than that is a gap.
    fn gap(&mut self, rounds: u32) -> Result<(), DeviceError> {
        self.signal_on()?;
        let mut bad_total = 0u64;
        for round in 0..rounds {
            let mut config = buffer((0..32).collect(), 50e6, 10_000_000);
            config.mode = CaptureMode::Stream;
            match self.capture(&config) {
                Ok(m) => {
                    let slot = m.slot_of(0).expect("CH0 is captured");
                    let rises = &m.rises[slot];
                    let mut bad = 0u64;
                    let mut worst = (0u64, 0i64);
                    for window in rises.windows(2) {
                        let spacing = window[1] - window[0];
                        let delta = spacing as i64 - 50_000;
                        if delta.abs() > 2 {
                            bad += 1;
                            if delta.abs() > worst.1.abs() {
                                worst = (spacing, delta);
                            }
                        }
                    }
                    bad_total += bad;
                    if bad > 0 {
                        println!(
                            "round {round}: {bad} bad spacings, worst {worst:?} ({} edges)",
                            rises.len()
                        );
                    }
                }
                Err(error) => println!("round {round}: error {}", error.0),
            }
        }
        println!("{rounds} streams, {bad_total} bad spacings");
        self.check("stream gaps", bad_total == 0, format!("{bad_total} bad spacings in {rounds} streams"));
        self.outputs_off();
        Ok(())
    }

    // -- threshold ---------------------------------------------------------------------------

    /// Sweeps the threshold in 0.01 V steps around the level the Arduino's DAC drives into
    /// IN16 (the operator sets it) and reports where the input flips.
    fn threshold(&mut self, volts: f64) -> Result<(), DeviceError> {
        let mut row = String::new();
        let mut highs = Vec::new();
        for step in -15i32..=15 {
            let setting = volts + f64::from(step) * 0.01;
            // Long enough that the 1024-sample threshold pipeline (see the bench notes) is
            // negligible: a short capture would still show the previous setting.
            let m = self.capture(&buffer_with_threshold(vec![16], 1e6, 1_000_000, setting))?;
            let high = m.duty(0).unwrap_or(0.0) > 50.0;
            row.push(if high { '1' } else { '.' });
            highs.push((high, setting));
        }
        // High below the input and low above it: one crossing, and no highs after it.
        let crossing = highs.iter().position(|&(high, _)| !high);
        let monotonic = match crossing {
            Some(index) => {
                highs[..index].iter().all(|&(high, _)| high) && highs[index..].iter().all(|&(high, _)| !high)
            }
            None => false,
        };
        let measured = match crossing {
            Some(0) => Some(highs[0].1 - 0.005),
            Some(index) => Some((highs[index - 1].1 + highs[index].1) / 2.0),
            None => None,
        };
        let measured_text = measured.map(|v| format!("{v:.3} V")).unwrap_or_else(|| "none".to_string());
        self.check(
            &format!("threshold at a {volts:.2} V input"),
            monotonic,
            format!("input flips at {measured_text}; {:.2}..{:.2} V: {row}", volts - 0.15, volts + 0.15),
        );
        Ok(())
    }

    // -- soak -------------------------------------------------------------------------------

    fn soak(&mut self, minutes: f64) -> Result<(), DeviceError> {
        self.signal_on()?;
        let end = Instant::now() + Duration::from_secs_f64(minutes * 60.0);
        let mut iteration = 0u64;
        let mut failures = 0u64;
        while Instant::now() < end {
            iteration += 1;
            let scenario = iteration % 5;
            let started = Instant::now();
            let outcome: Result<(), String> = match scenario {
                0 => {
                    let config = buffer(vec![0, 1, 2, 3], 10e6, 200_000);
                    self.capture(&config).map_err(|e| e.0).and_then(|m| verify(&m, 10e6, &[0, 1, 2, 3]))
                }
                1 => {
                    let config = buffer(vec![0], 1e9, 4_000_000);
                    self.capture(&config).map_err(|e| e.0).and_then(|m| verify(&m, 1e9, &[0]))
                }
                2 => {
                    let mut config = buffer((0..32).collect(), 50e6, 10_000_000);
                    config.mode = CaptureMode::Stream;
                    self.capture(&config).map_err(|e| e.0).and_then(|m| verify(&m, 50e6, &[0, 1, 2, 3]))
                }
                3 => {
                    let config = buffer(vec![0, 1, 2, 3], 250e6, 1_000_000);
                    self.capture(&config).map_err(|e| e.0).and_then(|m| verify(&m, 250e6, &[0, 1, 2, 3]))
                }
                _ => {
                    let config = buffer(vec![3], 1e6, 1_000_000);
                    self.capture(&config).map_err(|e| e.0).and_then(|m| verify(&m, 1e6, &[3]))
                }
            };
            let seconds = started.elapsed().as_secs_f64();
            if let Err(error) = outcome {
                failures += 1;
                println!("FAIL soak iteration {iteration} (scenario {scenario}, {seconds:.2} s): {error}");
            } else if iteration.is_multiple_of(10) {
                println!(
                    "ok   soak iteration {iteration}: {failures} failed, {seconds:.2} s for the last, {:.1} min left",
                    (end - Instant::now()).as_secs_f64() / 60.0
                );
            }
        }
        self.outputs_off();
        println!("soak done: {iteration} iterations, {failures} failed");
        self.check("soak", failures == 0, format!("{failures} of {iteration} failed"));
        Ok(())
    }
}

/// The 1 kHz signal from the analyser's own output: period, duty and no irregular edges.
fn verify(m: &Measure, rate: f64, channels: &[u32]) -> Result<(), String> {
    for &channel in channels {
        let Some(slot) = m.slot_of(channel) else { continue };
        let want = rate / SIGNAL[channel as usize].0;
        let Some(period) = m.period(slot) else {
            return Err(format!(
                "CH{channel}: {} rising edges in {} samples",
                m.rises[slot].len(),
                m.samples[slot]
            ));
        };
        if (period - want).abs() > want * 0.01 + 2.0 {
            return Err(format!("CH{channel}: period {period:.1}, want {want:.1}"));
        }
        let irregular = m.irregular(slot, want * 0.02 + 2.0);
        if irregular > 0 {
            // The size of each bad spacing: a dropped or repeated chunk shows up as a jump.
            let mut deltas: Vec<i64> = Vec::new();
            for window in m.rises[slot].windows(2) {
                let delta = (window[1] - window[0]) as i64 - period.round() as i64;
                if (delta as f64).abs() > want * 0.02 + 2.0 {
                    deltas.push(delta);
                }
            }
            deltas.truncate(6);
            return Err(format!(
                "CH{channel}: {irregular} irregular periods of {period:.1}, deltas {deltas:?}"
            ));
        }
        let duty = m.duty(slot).unwrap_or(-1.0);
        let want_duty = SIGNAL[channel as usize].1;
        if (duty - want_duty).abs() > 3.0 {
            return Err(format!("CH{channel}: duty {duty:.1} %, want {want_duty}"));
        }
    }
    Ok(())
}

fn buffer_with_threshold(channels: Vec<u32>, rate: f64, samples: u64, threshold_volts: f64) -> CaptureConfig {
    CaptureConfig {
        channels,
        sample_rate_hz: rate,
        samples,
        mode: CaptureMode::Buffer,
        threshold_volts: Some(threshold_volts),
        trigger: None,
    }
}
fn buffer(channels: Vec<u32>, rate: f64, samples: u64) -> CaptureConfig {
    CaptureConfig {
        channels,
        sample_rate_hz: rate,
        samples,
        mode: CaptureMode::Buffer,
        threshold_volts: Some(1.65),
        trigger: None,
    }
}

fn buffer_limit(mode: CaptureMode, channels: usize) -> u64 {
    let width =
        if mode == CaptureMode::Buffer && channels == 1 { 1 } else { channels.next_power_of_two().max(8) };
    (1u64 << 32) / width as u64
}

/// Opens and closes the device many times: identification must keep working, without a leak or a
/// stuck transfer.
fn usb_cycles() -> ExitCode {
    let cycles = 100u32;
    let mut failed = 0;
    for i in 0..cycles {
        let result = (|| -> Result<bool, DeviceError> {
            let transport =
                find::open_only()?.ok_or_else(|| DeviceError::new("No FNIRSI DLA is connected."))?;
            let mut device: Box<dyn Device> = FnirsiDla.open(Box::new(transport))?;
            let ok = device.info().channels == 32;
            device.close();
            Ok(ok)
        })();
        if !matches!(result, Ok(true)) {
            failed += 1;
            println!("FAIL open/close cycle {i}: {result:?}");
        } else if (i + 1) % 20 == 0 {
            println!("ok   {} open/close cycles", i + 1);
        }
    }
    println!("{cycles} open/close cycles, {failed} failed");
    if failed == 0 { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}

/// Opens the analyser with the real driver.
fn open_device() -> Result<Box<dyn Device>, DeviceError> {
    let transport = find::open_only()?.ok_or_else(|| DeviceError::new("No FNIRSI DLA is connected."))?;
    FnirsiDla.open(Box::new(transport))
}

/// One capture of IN16: true when it reads high.
fn capture_in16(device: &mut Box<dyn Device>, threshold: f64) -> Result<bool, DeviceError> {
    device.configure(&buffer_with_threshold(vec![16], 1e6, 1_000, threshold))?;
    let mut measure = Measure::new(false);
    device.run(&mut measure, &StopSignal::new())?;
    Ok(measure.duty(0).unwrap_or(0.0) > 50.0)
}

/// The two timing bugs found on 2026-12-06, as a rerunnable check. Set the Arduino's DAC to
/// 2500 mV first: IN16 then carries about 2.4 V.
fn timing_checks() -> ExitCode {
    let mut failed = 0u32;
    let mut check = |name: &str, good: bool, detail: String| {
        println!("{:5} {:<56} {}", if good { "ok" } else { "FAIL" }, name, detail);
        if !good {
            failed += 1;
        }
    };

    // 1. The first setup after opening must take effect instead of the previous one.
    match (|| -> Result<(bool, bool), DeviceError> {
        let mut device = open_device()?;
        let stale = capture_in16(&mut device, 2.60)?;
        device.close();
        drop(device); // release the interface before reopening
        let mut device = open_device()?;
        let first = capture_in16(&mut device, 1.40)?;
        device.close();
        Ok((stale, first))
    })() {
        Ok((stale, first)) => check(
            "first capture after opening uses the new threshold",
            !stale && first,
            format!(
                "2.60 V reads {} (want low), 1.40 V after reopening reads {} (want high)",
                if stale { "high" } else { "low" },
                if first { "high" } else { "low" }
            ),
        ),
        Err(error) => check("first capture after opening uses the new threshold", false, error.0),
    }

    // 2. A capture right after a Stream must not read the stream's tail. Both captures use the
    //    same threshold, so a settling threshold cannot look like a tail; the 1 kHz clock shows
    //    it as an irregular edge spacing.
    match (|| -> Result<(f64, f64, usize), DeviceError> {
        let mut device = open_device()?;
        device.set_output(Output { index: 0, enabled: true, frequency_hz: 1_000.0, duty_percent: 50.0 })?;
        let mut stream = buffer((0..32).collect(), 50e6, 10_000_000);
        stream.mode = CaptureMode::Stream;
        device.configure(&stream)?;
        let mut measure = Measure::new(false);
        device.run(&mut measure, &StopSignal::new())?;
        device.configure(&buffer(vec![0], 1e6, 100_000))?;
        let mut after = Measure::new(false);
        device.run(&mut after, &StopSignal::new())?;
        let _ = device.set_output(Output { index: 0, enabled: false, frequency_hz: 1.0, duty_percent: 0.0 });
        device.close();
        Ok((after.period(0).unwrap_or(-1.0), after.duty(0).unwrap_or(-1.0), after.irregular(0, 1.0)))
    })() {
        Ok((period, duty, irregular)) => check(
            "a capture right after a Stream is clean",
            (period - 1000.0).abs() <= 2.0 && (duty - 50.0).abs() <= 3.0 && irregular == 0,
            format!("CH0 period {period:.0} (want 1000), duty {duty:.1} % (want 50), {irregular} irregular"),
        ),
        Err(error) => check("a capture right after a Stream is clean", false, error.0),
    }

    // 3. A threshold change takes effect a moment after the capture starts (diagnostic).
    match (|| -> Result<(bool, Option<Sample>), DeviceError> {
        let mut device = open_device()?;
        let high = capture_in16(&mut device, 1.65)?;
        device.configure(&buffer_with_threshold(vec![16], 1e6, 100_000, 3.00))?;
        let mut measure = Measure::new(true);
        device.run(&mut measure, &StopSignal::new())?;
        let first_low = (0..100_000u64).find(|&i| measure.sample_at(0, i) == Some(false));
        device.close();
        Ok((high, first_low))
    })() {
        Ok((high, first_low)) => check(
            "a threshold change takes effect quickly",
            !high || first_low.is_some_and(|index| index <= 5_000),
            format!(
                "read {} at 1.65 V, first low sample at {first_low:?} on 3.00 V",
                if high { "high" } else { "low" }
            ),
        ),
        Err(error) => check("a threshold change takes effect quickly", false, error.0),
    }

    println!("{} checks, {failed} failed", 3);
    if failed == 0 { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}
fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let what = args.first().map(String::as_str).unwrap_or("all");
    if what == "usb" {
        return usb_cycles();
    }
    if what == "timing" {
        return timing_checks();
    }
    let minutes: f64 = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(60.0);
    let volts: f64 = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(1.65);
    let mut rig = match Rig::open() {
        Ok(rig) => rig,
        Err(error) => {
            eprintln!("{}", error.0);
            return ExitCode::FAILURE;
        }
    };
    let result = match what {
        "probe" => Ok(()),
        "outputs" => rig.outputs(),
        "rates" => rig.rates(),
        "trigger" | "triggers" => rig.triggers(),
        "masks" => rig.masks(),
        "threshold" => rig.threshold(volts),
        "stream" => rig.stream(),
        "gap" => rig.gap(args.get(1).and_then(|s| s.parse().ok()).unwrap_or(50)),
        "limits" => {
            rig.limits();
            Ok(())
        }
        "soak" => rig.soak(minutes),
        "all" => {
            rig.limits();
            rig.outputs()
                .and_then(|()| rig.rates())
                .and_then(|()| rig.masks())
                .and_then(|()| rig.stream())
                .and_then(|()| rig.triggers())
        }
        other => {
            eprintln!(
                "unknown command {other}: probe, outputs, rates, masks, stream, gap, trigger, threshold, timing, limits, usb, soak, all"
            );
            return ExitCode::FAILURE;
        }
    };
    if let Err(error) = result {
        eprintln!("{}", error.0);
    }
    println!("{} checks, {} failed", rig.checks, rig.failed);
    rig.device.close();
    if rig.failed == 0 { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}
