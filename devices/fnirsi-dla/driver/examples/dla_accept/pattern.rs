//! The pattern the test board drives (`bench/weact-h743/weact_h743/pattern.h` in the repository's
//! root is the same in C++): the levels of the 32 inputs at step `k`, from a start value. Bit n is INn.

/// How long the pattern stays busy on every input before its kind begins, in seconds: the
/// stretch in which the checker learns how fast the two clocks run against each other.
pub const PREAMBLE_SECONDS: u64 = 1;
/// The steps a value of the slow kind is held.
const SLOW_STEPS: u64 = 64;
/// A burst's frame and the busy steps at its start.
const BURST_FRAME: u64 = 65_536;
const BURST_BUSY: u64 = 1024;
/// The rare kind's events: every this many seconds, each input's pulse this many steps long.
const RARE_SECONDS: u64 = 5;
pub const PULSE_STEPS: u64 = 4;
/// The steps of the loop kind, which the board repeats for as long as it runs.
pub const LOOP_STEPS: u64 = 1024;
/// The board's timer: a loop's rate divides it.
const TIMER_HZ: u64 = 240_000_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Busy,
    Slow,
    Burst,
    One(u32),
    Rare,
    Loop,
}

impl Kind {
    pub fn parse(word: &str) -> Option<Self> {
        Some(match word {
            "busy" => Self::Busy,
            "slow" => Self::Slow,
            "burst" => Self::Burst,
            "rare" => Self::Rare,
            "loop" => Self::Loop,
            _ => Self::One(word.strip_prefix("one")?.parse().ok().filter(|&n| n < 32)?),
        })
    }

    /// Whether the board can make this kind at `step_hz`. The board computes the steps of the other
    /// kinds as they go; those of the loop are sent again and again without it.
    pub fn runs_at(self, step_hz: u64) -> bool {
        if self == Self::Loop {
            (10_000..=30_000_000).contains(&step_hz) && TIMER_HZ.is_multiple_of(step_hz)
        } else {
            (10..=500_000).contains(&step_hz)
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Pattern {
    pub kind: Kind,
    pub step_hz: u64,
    pub seed: u32,
}

/// `MurmurHash3`'s finaliser (public domain).
fn mix(mut x: u32) -> u32 {
    x ^= x >> 16;
    x = x.wrapping_mul(0x85eb_ca6b);
    x ^= x >> 13;
    x = x.wrapping_mul(0xc2b2_ae35);
    x ^ (x >> 16)
}

impl Pattern {
    #[allow(clippy::cast_possible_truncation)]
    fn random(&self, k: u64) -> u32 {
        mix(mix(k as u32 ^ self.seed).wrapping_add((k >> 32) as u32))
    }

    /// The levels at step `k`. Every input is low before step 0 and high at it.
    pub fn word(&self, k: u64) -> u32 {
        // the loop is the same from its first step on, so step 0 comes again with every round
        let k = if self.kind == Kind::Loop { k % LOOP_STEPS } else { k };
        if k == 0 {
            return u32::MAX;
        }
        let preamble = PREAMBLE_SECONDS * self.step_hz;
        if k < preamble {
            return self.random(k);
        }
        match self.kind {
            Kind::Busy | Kind::Loop => self.random(k),
            Kind::Slow => self.random(k - k % SLOW_STEPS),
            Kind::Burst => {
                let at = k % BURST_FRAME;
                self.random(k - at + at.min(BURST_BUSY - 1))
            }
            Kind::One(n) => self.random(k) & (1 << n),
            Kind::Rare => {
                let every = self.rare_every();
                let at = (k - preamble) % every;
                match at.checked_sub(every / 2) {
                    Some(into) if into < 32 * PULSE_STEPS => 1 << (into / PULSE_STEPS),
                    _ => 0,
                }
            }
        }
    }

    /// The steps from one rare event to the next.
    pub fn rare_every(&self) -> u64 {
        RARE_SECONDS * self.step_hz
    }

    /// The step the first rare event raises `input` at.
    pub fn first_event(&self, input: u32) -> u64 {
        PREAMBLE_SECONDS * self.step_hz + self.rare_every() / 2 + u64::from(input) * PULSE_STEPS
    }
}
