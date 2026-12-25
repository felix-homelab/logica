//! What a search found, as the table a person reads and as the file `threshold fit` reads.

use std::fmt::Write as _;

use super::{Found, Ramp, Setting, Settled, What};

const HEAD: &str = "logica threshold calibration 1";
const COLUMNS: &str = "\
# flip: input, millivolts, sign, way the duty went, duty of the flip, duties of noise, side it reads high on
# never: input, millivolts, sign, what it reads at every duty
# at-end: input, millivolts, sign; its flip is too near the first or last duty
# unclear: input, millivolts, sign, why
# settle: input, from sign, from duty, to sign, to duty, microseconds at most";

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Record {
    /// The design's name and version, from its report.
    pub design: String,
    pub found: Vec<Found>,
    pub settled: Vec<Settled>,
}

fn level(high: bool) -> &'static str {
    if high { "high" } else { "low" }
}

pub fn volts(millivolts: i32) -> String {
    format!("{:.3}", f64::from(millivolts) / 1000.0)
}

impl Record {
    pub fn to_file(&self) -> String {
        let mut text = format!("{HEAD}\n{COLUMNS}\ndesign {}\n", self.design);
        for one in &self.found {
            let who = format!("{} {} {}", one.input, one.millivolts, u8::from(one.sign));
            let _ = match &one.what {
                What::Flips { high_above, ramps } => ramps.iter().try_for_each(|ramp| {
                    writeln!(
                        text,
                        "flip {who} {} {} {} {}",
                        if ramp.up { "up" } else { "down" },
                        ramp.duty,
                        ramp.noise,
                        if *high_above { "above" } else { "below" }
                    )
                }),
                What::Never { high } => writeln!(text, "never {who} {}", level(*high)),
                What::AtEnd => writeln!(text, "at-end {who}"),
                What::Unclear(why) => writeln!(text, "unclear {who} {why}"),
            };
        }
        for one in &self.settled {
            let _ = writeln!(
                text,
                "settle {} {} {} {} {} {}",
                one.input,
                u8::from(one.from.sign),
                one.from.duty,
                u8::from(one.to.sign),
                one.to.duty,
                one.within_us
            );
        }
        text
    }

    /// Reads a file back; a line that is not as written is an error with its number.
    pub fn from_file(text: &str) -> Result<Self, String> {
        let mut lines = (1..).zip(text.lines());
        if lines.next().map(|(_, line)| line.trim()) != Some(HEAD) {
            return Err(format!("it does not begin with \"{HEAD}\""));
        }
        let mut record = Self::default();
        for (number, line) in lines {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            record.line(line).ok_or(format!("line {number} cannot be read: {line}"))?;
        }
        if record.design.is_empty() {
            return Err("it does not say which design it is from".into());
        }
        Ok(record)
    }

    fn line(&mut self, line: &str) -> Option<()> {
        let (kind, rest) = line.split_once(' ')?;
        let words: Vec<&str> = rest.split(' ').collect();
        let sign = |word: &str| match word {
            "0" => Some(false),
            "1" => Some(true),
            _ => None,
        };
        let duty = |word: &str| word.parse().ok().filter(|duty| *duty <= super::LAST);
        let input = |word: &str| word.parse().ok().filter(|input| *input < 32);
        if kind == "design" {
            self.design = rest.to_string();
            return Some(());
        }
        if kind == "settle" {
            let &[at, from_sign, from, to_sign, to, us] = &words[..] else { return None };
            self.settled.push(Settled {
                input: input(at)?,
                from: Setting { sign: sign(from_sign)?, duty: duty(from)? },
                to: Setting { sign: sign(to_sign)?, duty: duty(to)? },
                within_us: us.parse().ok()?,
            });
            return Some(());
        }
        let &[at, millivolts, at_sign, ref rest @ ..] = &words[..] else { return None };
        let (input, millivolts, sign) = (input(at)?, millivolts.parse().ok()?, sign(at_sign)?);
        let what = match (kind, rest) {
            ("never", ["high"]) => What::Never { high: true },
            ("never", ["low"]) => What::Never { high: false },
            ("at-end", []) => What::AtEnd,
            ("unclear", why) => What::Unclear(why.join(" ")),
            ("flip", &[way, at, noise, side]) => {
                let up = match way {
                    "up" => true,
                    "down" => false,
                    _ => return None,
                };
                let high_above = match side {
                    "above" => true,
                    "below" => false,
                    _ => return None,
                };
                let ramp = Ramp { up, duty: duty(at)?, noise: noise.parse().ok()? };
                // the ramps of one input at one sign stand together
                if let Some(Found {
                    input: i,
                    millivolts: mv,
                    sign: s,
                    what: What::Flips { high_above: h, ramps },
                }) = self.found.last_mut()
                    && (*i, *mv, *s, *h) == (input, millivolts, sign, high_above)
                {
                    ramps.push(ramp);
                    return Some(());
                }
                What::Flips { high_above, ramps: vec![ramp] }
            }
            _ => return None,
        };
        self.found.push(Found { input, millivolts, sign, what });
        Some(())
    }

    /// The table a person reads.
    pub fn table(&self) -> String {
        let mut text = String::from(
            "input  volts   sign  flips at duty              repeats  noise  reads high\n                     rising       falling     within\n",
        );
        for one in &self.found {
            let who = format!("IN{:<4} {:>6}  {:<4}", one.input, volts(one.millivolts), u8::from(one.sign));
            let _ = match &one.what {
                What::Never { high } => writeln!(text, "{who}  never: reads {} at every duty", level(*high)),
                What::AtEnd => writeln!(text, "{who}  flips too near the first or last duty to be measured"),
                What::Unclear(why) => writeln!(text, "{who}  unclear: {why}"),
                What::Flips { high_above, ramps } => {
                    let way = |up| ends(ramps.iter().filter(|ramp| ramp.up == up).map(|ramp| ramp.duty));
                    let (rising, falling) = (way(true), way(false));
                    let within =
                        [rising, falling].into_iter().flatten().map(|(a, b)| b - a).max().unwrap_or(0);
                    let say = |ends: Option<(u16, u16)>| match ends {
                        Some((a, b)) if a == b => a.to_string(),
                        Some((a, b)) => format!("{a} to {b}"),
                        None => "-".to_string(),
                    };
                    writeln!(
                        text,
                        "{who}  {:<12} {:<12} {within:<8} {:<6} {}",
                        say(rising),
                        say(falling),
                        ramps.iter().map(|ramp| ramp.noise).max().unwrap_or(0),
                        if *high_above { "above the flip" } else { "below the flip" }
                    )
                }
            };
        }
        for one in &self.settled {
            #[allow(clippy::cast_precision_loss)]
            let ms = one.within_us as f64 / 1000.0;
            let _ = writeln!(
                text,
                "IN{} follows from sign {} duty {} to sign {} duty {} within {ms:.2} ms",
                one.input,
                u8::from(one.from.sign),
                one.from.duty,
                u8::from(one.to.sign),
                one.to.duty
            );
        }
        text
    }
}

/// The smallest and the largest, if there is any.
pub fn ends<T: Ord + Copy>(values: impl Iterator<Item = T> + Clone) -> Option<(T, T)> {
    Some((values.clone().min()?, values.max()?))
}
