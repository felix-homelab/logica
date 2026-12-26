//! `dla_fw usb3 threshold` and `dla_fw threshold fit`: which voltage a setting of the input
//! threshold is (#241, slices B2 and D3). A known voltage is on an input; the search finds the
//! duty at which that input flips, at both signs, from both sides, several times. This file is
//! the search, which knows no device: `bench.rs` reads the analyser, `record.rs` writes and reads
//! what was found, `fit.rs` turns it into volts.

use logica_fnirsi_dla_protocol::design::features::THRESHOLD_STEPS;

pub mod bench;
pub mod fit;
pub mod record;
#[cfg(test)]
mod tests;

/// The highest duty.
pub const LAST: u16 = THRESHOLD_STEPS - 1;
/// The first look goes through the duties in steps of this many.
const COARSE: u16 = 64;
/// How far to each side of a flip its ramps go at first, and at most.
const HALF: u16 = 8;
const MOST_HALF: u16 = 128;
/// From this on, a window that the first or last duty cuts off is not made wider.
const AT_END: u16 = 32;
/// An input reads clearly low or high when at most this share of its samples say otherwise.
const CLEAR: f64 = 0.01;
/// How far past a flip the threshold is set to see how long an input takes to follow.
const PAST: u16 = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Setting {
    pub sign: bool,
    pub duty: u16,
}

/// What an input did after the threshold jumped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Followed {
    /// From the jump to the input's last change, at most, in µs.
    pub within_us: u64,
    pub high: bool,
}

/// What the search needs of an analyser.
pub trait Probe {
    /// The share of samples each input reads high in, once the threshold has settled.
    fn read(&mut self, at: Setting) -> Result<[f64; 32], String>;
    /// Lets the threshold settle at `from`, sets `to`, and watches `input` from then on.
    fn follow(&mut self, from: Setting, to: Setting, input: u8) -> Result<Followed, String>;
}

/// One passage over an input's flip.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ramp {
    /// The duty rose; else it fell.
    pub up: bool,
    /// The first duty, in that direction, at which the input reads the new level at least half
    /// the time.
    pub duty: u16,
    /// Over how many duties it reads neither level clearly.
    pub noise: u16,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum What {
    /// `high_above`: it reads high at the larger duties, so a larger duty lowers the threshold.
    Flips {
        high_above: bool,
        ramps: Vec<Ramp>,
    },
    /// It reads the same at every duty of this sign.
    Never {
        high: bool,
    },
    /// It flips so near the first or last duty that its noise goes past it.
    AtEnd,
    Unclear(String),
}

/// What an input with a known voltage did at one sign.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub input: u8,
    pub millivolts: i32,
    pub sign: bool,
    pub what: What,
}

/// How long an input took to follow a jump of the threshold.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Settled {
    pub input: u8,
    pub from: Setting,
    pub to: Setting,
    pub within_us: u64,
}

/// Finds the flips of `inputs` (each with its voltage) at both signs, `runs` times each way.
pub fn search(probe: &mut dyn Probe, inputs: &[(u8, i32)], runs: u32) -> Result<Vec<Found>, String> {
    let mut found = Vec::new();
    for sign in [false, true] {
        found.extend(at_sign(probe, inputs, sign, runs)?);
    }
    found.sort_by_key(|one| (one.input, one.sign));
    Ok(found)
}

fn at_sign(probe: &mut dyn Probe, inputs: &[(u8, i32)], sign: bool, runs: u32) -> Result<Vec<Found>, String> {
    let duties: Vec<u16> = (0..=LAST).step_by(COARSE.into()).chain([LAST]).collect();
    let mut coarse = Vec::new();
    for &duty in &duties {
        coarse.push(probe.read(Setting { sign, duty })?);
    }
    let mut found = Vec::new();
    // the inputs that flip once, each with the duty about which and how far to look
    let mut ahead: Vec<Ahead> = Vec::new();
    for &(input, millivolts) in inputs {
        let mut done = |what| found.push(Found { input, millivolts, sign, what });
        let high: Vec<bool> = coarse.iter().map(|read| read[usize::from(input)] >= 0.5).collect();
        let changes: Vec<usize> = (1..high.len()).filter(|&at| high[at] != high[at - 1]).collect();
        match changes[..] {
            [] => done(What::Never { high: high[0] }),
            [at] => {
                let (mut low, mut above) = (duties[at - 1], duties[at]);
                while above - low > 1 {
                    let middle = u16::midpoint(low, above);
                    let read = probe.read(Setting { sign, duty: middle })?[usize::from(input)];
                    if (read >= 0.5) == high[at] { above = middle } else { low = middle }
                }
                ahead.push(Ahead { input, millivolts, high_above: high[at], about: above, half: HALF });
            }
            _ => done(What::Unclear(format!(
                "it changed {} times over the duties, so no one setting is its flip; is its voltage steady?",
                changes.len()
            ))),
        }
    }
    while !ahead.is_empty() {
        let mut again = Vec::new();
        for group in together(ahead) {
            for one in ramps(probe, sign, &group, runs)? {
                match one {
                    Ok(done) => found.push(done),
                    Err(wider) => again.push(wider),
                }
            }
        }
        ahead = again;
    }
    Ok(found)
}

/// An input whose flip is known roughly.
#[derive(Debug, Clone, Copy)]
struct Ahead {
    input: u8,
    millivolts: i32,
    high_above: bool,
    about: u16,
    half: u16,
}

impl Ahead {
    fn window(&self) -> (u16, u16) {
        (self.about.saturating_sub(self.half), (self.about + self.half).min(LAST))
    }
}

/// Inputs whose windows overlap go over their flips in the same ramps.
fn together(mut inputs: Vec<Ahead>) -> Vec<Vec<Ahead>> {
    inputs.sort_by_key(Ahead::window);
    let mut groups: Vec<Vec<Ahead>> = Vec::new();
    for input in inputs {
        match groups.last_mut() {
            Some(group) if group.iter().any(|one| one.window().1 >= input.window().0) => group.push(input),
            _ => groups.push(vec![input]),
        }
    }
    groups
}

/// Takes a group over its flips `runs` times up and down. An input that is not clearly on one
/// side at both ends comes back to be looked at more widely, until that is too wide.
fn ramps(
    probe: &mut dyn Probe,
    sign: bool,
    group: &[Ahead],
    runs: u32,
) -> Result<Vec<Result<Found, Ahead>>, String> {
    let low = group.iter().map(|one| one.window().0).min().unwrap_or(0);
    let top = group.iter().map(|one| one.window().1).max().unwrap_or(LAST);
    let mut seen: Vec<Option<Vec<Ramp>>> = vec![Some(Vec::new()); group.len()];
    for _ in 0..runs {
        for up in [true, false] {
            let duties: Vec<u16> = if up { (low..=top).collect() } else { (low..=top).rev().collect() };
            let mut reads = Vec::new();
            for &duty in &duties {
                reads.push(probe.read(Setting { sign, duty })?);
            }
            for (one, ramps) in group.iter().zip(&mut seen) {
                // the share of samples at the level it goes to in this direction
                let new: Vec<f64> = reads
                    .iter()
                    .map(|read| read[usize::from(one.input)])
                    .map(|high| if one.high_above == up { high } else { 1.0 - high })
                    .collect();
                match (ramp(&duties, &new, up), &mut *ramps) {
                    (Some(ramp), Some(ramps)) => ramps.push(ramp),
                    _ => *ramps = None,
                }
            }
        }
        // one that has to be looked at more widely need not wait for the other runs
        if seen.iter().all(Option::is_none) {
            break;
        }
    }
    let results = group.iter().zip(seen).map(|(one, ramps)| {
        let done = |what| Found { input: one.input, millivolts: one.millivolts, sign, what };
        match ramps {
            Some(ramps) => Ok(done(What::Flips { high_above: one.high_above, ramps })),
            None if one.half >= AT_END && (one.about < one.half || one.about + one.half > LAST) => {
                Ok(done(What::AtEnd))
            }
            None if one.half >= MOST_HALF => Ok(done(What::Unclear(format!(
                "within {} duties on both sides of {} it does not read clearly low, then clearly high: too much noise, or its voltage moves",
                one.half, one.about
            )))),
            None => Err(Ahead { half: one.half * 2, ..*one }),
        }
    });
    Ok(results.collect())
}

/// Where a ramp flips, from the share of samples at the new level at each of its duties; `None`
/// when it does not begin clearly at the old level and end clearly at the new one.
fn ramp(duties: &[u16], new: &[f64], up: bool) -> Option<Ramp> {
    let (first, last) = (new.first()?, new.last()?);
    if *first > CLEAR || *last < 1.0 - CLEAR {
        return None;
    }
    let flip = new.iter().position(|&share| share >= 0.5)?;
    let left = new.iter().position(|&share| share > CLEAR)?;
    let arrived = new.iter().rposition(|&share| share < 1.0 - CLEAR).map_or(0, |at| at + 1);
    let noise = u16::try_from(arrived.saturating_sub(left)).unwrap_or(u16::MAX);
    Some(Ramp { up, duty: duties[flip], noise })
}

/// How long the first input that flips at a sign takes to follow: the threshold jumps from both
/// ends of both signs to [`PAST`] duties past the flip.
pub fn settling(probe: &mut dyn Probe, found: &[Found]) -> Result<Vec<Settled>, String> {
    let mut settled = Vec::new();
    for sign in [false, true] {
        let flips = found.iter().filter(|one| one.sign == sign).find_map(|one| match &one.what {
            What::Flips { high_above, ramps } => Some((one.input, *high_above, ramps)),
            _ => None,
        });
        let Some((input, high_above, ramps)) = flips else { continue };
        let reach = |ramp: &Ramp| ramp.noise + PAST;
        let above = ramps.iter().map(|ramp| ramp.duty + reach(ramp)).max().unwrap_or(LAST).min(LAST);
        let below = ramps.iter().map(|ramp| ramp.duty.saturating_sub(reach(ramp))).min().unwrap_or(0);
        for (duty, end, high) in [(above, 0, high_above), (below, LAST, !high_above)] {
            let to = Setting { sign, duty };
            for from in [
                Setting { sign, duty: end },
                Setting { sign: !sign, duty: 0 },
                Setting { sign: !sign, duty: LAST },
            ] {
                let followed = probe.follow(from, to, input)?;
                if followed.high != high {
                    return Err(format!(
                        "IN{input} did not follow the threshold from sign {} duty {} to sign {} duty {duty}: it still reads {} at the end.",
                        u8::from(from.sign),
                        from.duty,
                        u8::from(sign),
                        if followed.high { "high" } else { "low" }
                    ));
                }
                settled.push(Settled { input, from, to, within_us: followed.within_us });
            }
        }
    }
    Ok(settled)
}

/// The inputs named on the command line: `16=1.650`, in volts.
pub fn named(words: &[&str]) -> Result<Vec<(u8, i32)>, String> {
    let mut inputs: Vec<(u8, i32)> = Vec::new();
    for word in words {
        let wrong =
            || format!("{word} is not an input with its voltage: write 16=1.650 for IN16 at 1.650 V.");
        let (input, volts) = word.split_once('=').ok_or_else(wrong)?;
        let input: u8 = input.parse().ok().filter(|input| *input < 32).ok_or_else(wrong)?;
        // the bench procedure stays far below the inputs' rating (bench/README.md: 40 V)
        let volts: f64 =
            volts.parse().ok().filter(|volts: &f64| volts.abs() <= 6.0).ok_or_else(|| {
                format!("{word}: give the voltage your meter shows in volts, from -6 to 6.")
            })?;
        if inputs.iter().any(|(other, _)| *other == input) {
            return Err(format!("IN{input} is named twice."));
        }
        #[allow(clippy::cast_possible_truncation)]
        inputs.push((input, (volts * 1000.0).round() as i32));
    }
    if inputs.is_empty() {
        return Err("Name at least one input with its voltage, such as 16=1.650.".into());
    }
    Ok(inputs)
}
