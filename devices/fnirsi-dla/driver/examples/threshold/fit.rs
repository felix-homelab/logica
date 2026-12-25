//! Volts from duty and sign: a straight line for each sign through what `usb3 threshold` found,
//! how far each point is from it, and whether that is good enough to build on. The limits are
//! those of #241, section 3.

use std::fmt::Write as _;

use logica_fnirsi_dla_protocol::design::features::{THRESHOLD_STEPS, ThresholdCaps, ThresholdLine};

use super::record::{Record, ends, volts};
use super::{LAST, What};

/// The most a point may be from the line: from 0 to 3.3 V, and elsewhere.
const MOST_OFF_LOGIC_MV: f64 = 50.0;
const MOST_OFF_MV: f64 = 100.0;
/// The most the flips of one input may lie apart in one direction, in duties.
const MOST_APART: u16 = 2;
/// A line needs this many voltages, each this far from the next, over this much in all.
const LEAST_VOLTAGES: usize = 3;
const APART_MV: i32 = 200;
const LEAST_SPAN_MV: i32 = 1_000;
/// A line is taken to hold this far past the voltages it was measured between.
const REACH_MV: i32 = 100;
/// An input that never flips where the line says it flips this far from the ends is a fault.
const INSIDE: f64 = 32.0;
/// The search waits this long after a jump: an input that takes longer was read too early.
pub const MOST_SETTLE_US: u64 = 200_000;
/// The voltage a capture takes when none is chosen, in hundredths of a volt.
const DEFAULT_HUNDREDTHS: i32 = 160;
const MOST_HUNDREDTHS: i32 = 500;

pub struct Fitted {
    /// The points and lines, for a person.
    pub text: String,
    /// Why the numbers must not be used; empty when they may.
    pub faults: Vec<String>,
    /// What the design's report would say; only without a fault.
    pub caps: Option<ThresholdCaps>,
}

/// A flip: the duty between the last reading at the old level and the first at the new one.
struct Point {
    duty: f64,
    millivolts: i32,
}

#[derive(Clone, Copy)]
struct Line {
    /// The voltage at duty 0 and per duty, in mV.
    at_zero: f64,
    step: f64,
}

impl Line {
    fn at(self, duty: f64) -> f64 {
        self.at_zero + self.step * duty
    }

    /// The line with the least squared error; `None` when the points give none.
    fn through(points: &[Point]) -> Option<Self> {
        #[allow(clippy::cast_precision_loss)]
        let count = points.len() as f64;
        let duty = points.iter().map(|point| point.duty).sum::<f64>() / count;
        let level = points.iter().map(|point| f64::from(point.millivolts)).sum::<f64>() / count;
        let spread: f64 = points.iter().map(|point| (point.duty - duty).powi(2)).sum();
        let both: f64 =
            points.iter().map(|point| (point.duty - duty) * (f64::from(point.millivolts) - level)).sum();
        let step = both / spread;
        (step.is_finite() && step != 0.0).then_some(Self { at_zero: level - step * duty, step })
    }

    #[allow(clippy::cast_possible_truncation)]
    fn in_report(self) -> ThresholdLine {
        ThresholdLine {
            at_zero_uv: (self.at_zero * 1000.0).round() as i32,
            per_step_uv: (self.step * 1000.0).round() as i32,
        }
    }
}

/// How many voltages lie at least [`APART_MV`] from the one before.
fn different(points: &[Point]) -> usize {
    let mut levels: Vec<i32> = points.iter().map(|point| point.millivolts).collect();
    levels.sort_unstable();
    let mut last = None;
    levels
        .into_iter()
        .filter(|level| {
            let new = last.is_none_or(|last: i32| level - last >= APART_MV);
            if new {
                last = Some(*level);
            }
            new
        })
        .count()
}

pub fn fit(records: &[Record]) -> Fitted {
    let mut text = String::new();
    let mut faults = Vec::new();
    if records.iter().any(|record| record.design != records[0].design) {
        faults
            .push("the files are from different designs, and each design needs its own numbers".to_string());
    }
    // each sign's line with the voltages it was measured between
    let lines = [false, true].map(|sign| one_sign(records, sign, &mut text, &mut faults));
    let slowest = records.iter().flat_map(|record| &record.settled).map(|one| one.within_us).max();
    match slowest {
        None => faults.push("no file says how long an input takes to follow".to_string()),
        Some(us) if us > MOST_SETTLE_US => faults.push(format!(
            "an input took up to {} ms to follow a jump, longer than the search waits ({} ms): the readings may be too early",
            us / 1000,
            MOST_SETTLE_US / 1000
        )),
        Some(us) => {
            let _ = writeln!(text, "The slowest input followed within {us} µs; the report would say twice that.");
        }
    }
    let caps = match (lines, slowest) {
        ([Some(plain), Some(signed)], Some(slowest)) => {
            offered([plain, signed], slowest, &mut text, &mut faults)
        }
        _ => None,
    };
    Fitted { text, caps: caps.filter(|_| faults.is_empty()), faults }
}

type Measured = (Line, (i32, i32));

/// The line of one sign, with its points printed and its faults noted.
fn one_sign(records: &[Record], sign: bool, text: &mut String, faults: &mut Vec<String>) -> Option<Measured> {
    let number = u8::from(sign);
    let found = || records.iter().flat_map(|record| &record.found).filter(move |one| one.sign == sign);
    let mut points = Vec::new();
    let mut sides = Vec::new();
    for one in found() {
        let who = format!("IN{} at {} V, sign {number}", one.input, volts(one.millivolts));
        match &one.what {
            What::Never { .. } | What::AtEnd => {}
            What::Unclear(why) => faults.push(format!("{who}: {why}")),
            What::Flips { high_above, ramps } => {
                sides.push(*high_above);
                for up in [true, false] {
                    let way = ramps.iter().filter(|ramp| ramp.up == up).map(|ramp| ramp.duty);
                    let direction = if up { "rising" } else { "falling" };
                    match ends(way) {
                        Some((low, high)) if high - low > MOST_APART => faults.push(format!(
                            "{who}: with a {direction} duty its flips lie {} duties apart, more than {MOST_APART}",
                            high - low
                        )),
                        Some(_) => {}
                        None => faults.push(format!("{who}: it was not looked at with a {direction} duty")),
                    }
                }
                points.extend(ramps.iter().map(|ramp| Point {
                    // the level changed between this duty and the one read before it
                    duty: f64::from(ramp.duty) + if ramp.up { -0.5 } else { 0.5 },
                    millivolts: one.millivolts,
                }));
            }
        }
    }
    let span = ends(points.iter().map(|point| point.millivolts));
    let (low, high) = span.unwrap_or((0, 0));
    if different(&points) < LEAST_VOLTAGES || high - low < LEAST_SPAN_MV {
        faults.push(format!(
            "sign {number} flipped at {} voltages over {} V: a line needs {LEAST_VOLTAGES}, each {} V apart, over at least {} V",
            different(&points),
            volts(high - low),
            volts(APART_MV),
            volts(LEAST_SPAN_MV)
        ));
        return None;
    }
    let Some(line) = Line::through(&points) else {
        faults.push(format!("sign {number}: its points give no line"));
        return None;
    };
    // an input reads high above its flip when the threshold falls as the duty grows
    if sides.iter().any(|&high_above| high_above != (line.step < 0.0)) {
        faults.push(format!(
            "sign {number}: the line's direction and the side the inputs read high on do not agree; are the voltages written down right?"
        ));
    }
    let _ = writeln!(
        text,
        "Sign {number}: {:.4} V at duty 0, {:+.3} mV a duty, {:.4} V at duty {LAST}. A larger duty {} the threshold. Measured from {} to {} V.",
        line.at_zero / 1000.0,
        line.step,
        line.at(f64::from(LAST)) / 1000.0,
        if line.step < 0.0 { "lowers" } else { "raises" },
        volts(low),
        volts(high)
    );
    for one in found() {
        let level = f64::from(one.millivolts);
        let who = format!("  IN{:<3} {:>6} V", one.input, volts(one.millivolts));
        match &one.what {
            What::Flips { ramps, .. } => {
                let off = ramps
                    .iter()
                    .map(|ramp| line.at(f64::from(ramp.duty) + if ramp.up { -0.5 } else { 0.5 }) - level)
                    .fold(0.0, |most: f64, off| if off.abs() > most.abs() { off } else { most });
                let _ = writeln!(text, "{who}: the line is off by {off:+.1} mV at most");
                let limit =
                    if (0..=3300).contains(&one.millivolts) { MOST_OFF_LOGIC_MV } else { MOST_OFF_MV };
                if off.abs() > limit {
                    faults.push(format!(
                        "IN{} at {} V, sign {number}: the line is off by {off:+.0} mV, more than {limit} mV",
                        one.input,
                        volts(one.millivolts)
                    ));
                }
            }
            What::Never { high } => {
                let _ = writeln!(text, "{who}: never flips, reads {}", if *high { "high" } else { "low" });
                let duty = (level - line.at_zero) / line.step;
                if (INSIDE..=f64::from(LAST) - INSIDE).contains(&duty) {
                    faults.push(format!(
                        "IN{} at {} V, sign {number}: it never flipped, but the line says it flips at duty {duty:.0}",
                        one.input,
                        volts(one.millivolts)
                    ));
                }
            }
            What::AtEnd => {
                let _ = writeln!(text, "{who}: flips too near the first or last duty, not used");
            }
            What::Unclear(_) => {}
        }
    }
    Some((line, (low, high)))
}

/// What the report would say, with the range in which every voltage is set by a sign that was
/// measured there, to within [`REACH_MV`].
fn offered(
    signs: [Measured; 2],
    slowest: u64,
    text: &mut String,
    faults: &mut Vec<String>,
) -> Option<ThresholdCaps> {
    let caps = ThresholdCaps {
        steps: u32::from(THRESHOLD_STEPS),
        settle_us: u32::try_from(2 * slowest).unwrap_or(u32::MAX).max(1),
        lowest_uv: -MOST_HUNDREDTHS * 10_000,
        highest_uv: MOST_HUNDREDTHS * 10_000,
        signs: signs.map(|(line, _)| line.in_report()),
    };
    let measured = |hundredths: i32| {
        caps.setting(hundredths * 10_000).is_some_and(|setting| {
            let (low, high) = signs[usize::from(setting.sign)].1;
            (low - REACH_MV..=high + REACH_MV).contains(&(hundredths * 10))
        })
    };
    if !measured(DEFAULT_HUNDREDTHS) {
        faults.push(
            "1.6 V, which a capture takes when none is chosen, is set by a sign that was not measured there"
                .to_string(),
        );
        return None;
    }
    let highest = (DEFAULT_HUNDREDTHS..=MOST_HUNDREDTHS).take_while(|&at| measured(at)).last()?;
    let lowest = (-MOST_HUNDREDTHS..=DEFAULT_HUNDREDTHS).rev().take_while(|&at| measured(at)).last()?;
    let say = |hundredths: i32| f64::from(hundredths) / 100.0;
    let _ = writeln!(
        text,
        "Covered without a gap from {:.2} to {:.2} V, so that is what the report may offer.",
        say(lowest),
        say(highest)
    );
    for (end, more) in [(highest, highest + 1), (lowest, lowest - 1)] {
        if end.abs() < MOST_HUNDREDTHS
            && let Some(setting) = caps.setting(more * 10_000)
        {
            let (low, high) = signs[usize::from(setting.sign)].1;
            let _ = writeln!(
                text,
                "Past {:.2} V sign {} would set it, measured from {} to {} V only: a voltage near {:.2} V would carry the range on.",
                say(end),
                u8::from(setting.sign),
                volts(low),
                volts(high),
                say(end)
            );
        }
    }
    Some(ThresholdCaps { lowest_uv: lowest * 10_000, highest_uv: highest * 10_000, ..caps })
}

/// The values as `design::fast_release` takes them.
pub fn as_source(caps: &ThresholdCaps) -> String {
    let line = |line: ThresholdLine| {
        format!("ThresholdLine {{ at_zero_uv: {}, per_step_uv: {} }}", line.at_zero_uv, line.per_step_uv)
    };
    format!(
        "ThresholdCaps {{\n    steps: {},\n    settle_us: {},\n    lowest_uv: {},\n    highest_uv: {},\n    signs: [\n        {},\n        {},\n    ],\n}}",
        caps.steps,
        caps.settle_us,
        caps.lowest_uv,
        caps.highest_uv,
        line(caps.signs[0]),
        line(caps.signs[1])
    )
}

/// `threshold fit <file>...`: needs no analyser.
pub fn run(paths: &[&str]) -> Result<(), String> {
    let mut records = Vec::new();
    for path in paths {
        let text =
            std::fs::read_to_string(path).map_err(|error| format!("{path} cannot be read: {error}."))?;
        records.push(Record::from_file(&text).map_err(|why| format!("{path}: {why}."))?);
    }
    let fitted = fit(&records);
    print!("{}", fitted.text);
    match fitted.caps {
        Some(caps) => {
            println!("Good enough. For design::fast_release, features.threshold:\n{}", as_source(&caps));
            Ok(())
        }
        None => Err(format!("Not good enough to use:\n- {}", fitted.faults.join("\n- "))),
    }
}
