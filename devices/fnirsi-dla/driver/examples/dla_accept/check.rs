//! Compares what an analyser captured with what the test board drives, as it comes. No I/O: edges
//! and the point up to which every channel is known go in, lines of text come out.
//!
//! The pattern's step `k` is expected at sample `t0 + (k - k0) * p`. `p`, the samples of the
//! analyser in one step of the board, and the anchor follow the edges seen, so the two clocks
//! may drift apart for as long as the run lasts. An edge is *in place* within the tolerance. An
//! input whose level is wrong at the middle of a step, or that has an edge too many, counts a
//! *wrong* step; a right edge further off counts as *out of place*. A stretch without any edge
//! where some were due is *held*: what a drop looks like, to be set against what the analyser
//! reports. The levels at both ends of a held stretch are judged too: up to it every edge is right or
//! missing, and at its end every input goes to the right level in one sample. Anything else is an error of its
//! own. When the edges stop fitting, the next ones are searched for in the pattern around
//! the current step: found elsewhere, samples are *missing* from the capture or *doubled*.
//!
//! The loop kind repeats itself, so a place in it is known only within one round: a slip of whole
//! rounds cannot be seen.
//!
//! Memory is bounded: the edges of the steps not yet judged, and counters.

use std::collections::VecDeque;

use super::pattern::{Kind, LOOP_STEPS, Pattern};

/// The search for a lost place looks this many steps back and on.
const SEARCH: u64 = 1 << 16;
/// The edges a search places.
const EVENTS: usize = 48;
/// Steps are judged this many behind what is known, so that a search has edges to look at.
const LAG: u64 = 8192;
/// Edges due and missing from all inputs before a silence counts as held.
const HELD_AT_LEAST: u64 = 4;
/// Steps with edges that do not fit before the place is searched for.
const LOST_AFTER: u32 = 4;
/// Events listed; all are counted.
const LISTED: u32 = 40;
/// Steps after step 0, and after a place is found again, in which the clocks' rates are not
/// yet known well: an edge may be a quarter of a step off.
const SETTLING: u64 = 4096;
/// The two clocks' rates are trusted to this once they are measured.
const RATE_DOUBT: f64 = 2e-6;
/// Fewer samples in a step, and an edge a sample off can no longer be told from its neighbour.
const SAMPLES_A_STEP: f64 = 4.0;
/// How late the board sends single steps of a loop, with a little to spare (measured: 13 ns).
const LOOP_LATE_NS: f64 = 14.0;
/// The tolerance ends at this share of a step: from a half on an edge is taken for the next step's.
const SHARE_OF_A_STEP: f64 = 0.49;
/// The tolerance of the other kinds, in nanoseconds, to which three samples are added.
const TOLERANCE_NS: f64 = 500.0;
/// Until they are measured, the two clocks are taken to run this close to each other. A rate measured
/// over a stretch in which that makes less than four samples would be worse than none.
const CLOCKS_APART: f64 = 1e-4;
/// A shift of the edges' mean from one window to the next that the clocks do not make: this share of a
/// sample, and not less than this time, which the board's and the inputs' own changes stay far below.
const JUMP_SAMPLES: f64 = 0.6;
const JUMP_NS: f64 = 8.0;
/// Edges behind a place from which the clocks' rate is good enough to tell such a shift from drift. The
/// first place is that of a few edges: 10 ns off, and the rate over a tenth of a second is off by 0.1 ppm,
/// which looks like a shift of 8 ns every tenth of a second.
const PLACE_EDGES: f64 = 64.0;
/// How far apart the bench's clocks are, about: the edges' rounding goes round once in 1 / this samples.
const CLOCKS_BEAT: f64 = 1e-5;
/// The steps of a loop judged at once while everything is right.
const STRETCH: u64 = 256;

pub struct Config {
    pub pattern: Pattern,
    /// The capture's sample rate as configured.
    pub rate_hz: f64,
    /// The inputs the test board is wired to and drives, bit n for INn.
    pub wired: u32,
    /// How far from its place an edge may be: port skew, wiring and one sample. Without a
    /// number what the kind needs.
    pub tolerance_ns: Option<f64>,
    /// Join a running rare pattern, for a capture that starts at a trigger.
    pub join: bool,
}

impl Config {
    /// Why a capture at these rates cannot be judged.
    #[allow(clippy::cast_precision_loss)]
    pub fn refusal(&self) -> Option<String> {
        let samples = self.rate_hz / self.pattern.step_hz as f64;
        if samples < SAMPLES_A_STEP {
            return Some(format!(
                "{samples:.1} samples a step are too few to judge: it takes {SAMPLES_A_STEP}. Capture faster or send fewer steps a second."
            ));
        }
        // an edge is seen up to half a sample from where it was, and the board sends some late
        let off = 0.5e9 / self.rate_hz + LOOP_LATE_NS;
        let half = 0.5e9 / self.pattern.step_hz as f64;
        (self.pattern.kind == Kind::Loop && off >= half).then(|| {
            format!(
                "An edge can be seen {off:.1} ns from its place, and half a step is {half:.1} ns: it could not be told from the next step's. Capture faster or send fewer steps a second."
            )
        })
    }

    /// How far from its place an edge may be, in samples.
    fn tolerance(&self) -> f64 {
        let samples = |ns: f64| ns * 1e-9 * self.rate_hz;
        if self.pattern.kind != Kind::Loop {
            return samples(self.tolerance_ns.unwrap_or(TOLERANCE_NS)) + 3.0;
        }
        let asked = self.tolerance_ns.map_or(samples(LOOP_LATE_NS) + 1.0, samples);
        asked.min(self.rate_hz / self.pattern.step_hz as f64 * SHARE_OF_A_STEP)
    }
}

/// What the analyser itself says it dropped or lost.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Reported {
    pub places: u64,
    pub samples: u64,
}

impl Reported {
    /// Adds what a note of Logica's driver says was dropped or did not come through.
    pub fn read(&mut self, note: &str) {
        let number = |text: &str| text.split_whitespace().next().and_then(|word| word.parse::<u64>().ok());
        let dropped = note.strip_prefix("The analyser dropped ");
        let lost = note.strip_prefix("Part of the stream did not come through: ");
        let Some(rest) = dropped.or(lost) else { return };
        let Some((samples, places)) = rest.split_once(" samples in ") else { return };
        let places = if places.starts_with("one place") { Some(1) } else { number(places) };
        if let (Some(samples), Some(places)) = (number(samples), places) {
            self.samples += samples;
            self.places += places;
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Input {
    pub wrong: u64,
    pub misplaced: u64,
    pub edges: u64,
    due: u64,
    /// The sample of the first wrong or misplaced step.
    pub first_bad: Option<u64>,
}

/// The errors of one step, an input a bit.
#[derive(Clone, Copy, Default)]
struct Bad {
    wrong: u32,
    misplaced: u32,
}

impl Bad {
    fn of(self, inputs: u32) -> Self {
        Self { wrong: self.wrong & inputs, misplaced: self.misplaced & inputs }
    }

    fn inputs(self) -> u32 {
        self.wrong | self.misplaced
    }
}

/// Errors added up.
#[derive(Clone, Default)]
struct Errors {
    /// The inputs that have some.
    inputs: u32,
    wrong: [u64; 32],
    misplaced: [u64; 32],
    /// How far the misplaced edges were from their places, added up, in samples.
    off: [f64; 32],
    first: [u64; 32],
    /// The first and the last misplaced edge, and how far off the misplaced ones were at least and at most.
    between: Option<(u64, u64)>,
    range: Option<(f64, f64)>,
}

/// The wider of two ranges.
fn both<T: Copy + PartialOrd>(one: Option<(T, T)>, other: Option<(T, T)>) -> Option<(T, T)> {
    let (Some(a), Some(b)) = (one, other) else { return one.or(other) };
    Some((if b.0 < a.0 { b.0 } else { a.0 }, if b.1 > a.1 { b.1 } else { a.1 }))
}

impl Errors {
    /// A step's errors at sample `at`, with the first edge of each input in it.
    #[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    fn note(&mut self, bad: Bad, at: f64, firsts: &[u64; 32]) {
        let place = at.max(0.0) as u64;
        for n in bits(bad.inputs()) {
            if self.inputs >> n & 1 == 0 {
                self.first[n] = place;
            }
            self.wrong[n] += u64::from(bad.wrong >> n & 1);
            if bad.misplaced >> n & 1 == 1 {
                let off = firsts[n] as f64 - at;
                self.misplaced[n] += 1;
                self.off[n] += off;
                self.between = both(self.between, Some((place, place)));
                self.range = both(self.range, Some((off, off)));
            }
        }
        self.inputs |= bad.inputs();
    }

    fn add(&mut self, other: &Self) {
        for n in bits(other.inputs) {
            self.first[n] =
                if self.inputs >> n & 1 == 0 { other.first[n] } else { self.first[n].min(other.first[n]) };
            self.wrong[n] += other.wrong[n];
            self.misplaced[n] += other.misplaced[n];
            self.off[n] += other.off[n];
        }
        self.inputs |= other.inputs;
        self.between = both(self.between, other.between);
        self.range = both(self.range, other.range);
    }
}

/// What is not yet told apart: it stands when the edges after it fit, and goes when the place turns
/// out to have been lost.
#[derive(Clone, Default)]
struct Pending {
    errors: Errors,
    held_places: u64,
    held_samples: u64,
    held_at: Option<u64>,
    short_places: u64,
    short: Errors,
}

impl Pending {
    fn is_empty(&self) -> bool {
        self.errors.inputs == 0 && self.held_places + self.short_places == 0
    }

    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    fn hold(&mut self, silence: &Silence) {
        self.held_places += 1;
        self.held_samples += (silence.to - silence.from) as u64;
        self.held_at.get_or_insert(silence.from.max(0.0) as u64);
    }
}

/// Levels that may be held: from a step at which edges are missing until the next edge on any input.
struct Silence {
    /// From the first silent step with edges due to the last: less than the stretch by a step at most.
    from: f64,
    to: f64,
    /// The edges due in steps without any.
    due: u64,
    errors: Errors,
}

/// The edges of the wired inputs in one step.
struct Seen {
    counts: [u32; 32],
    firsts: [u64; 32],
    lasts: [u64; 32],
}

/// The test board's ports, in the order they switch, and which one an input is on
/// (`weact_h743.ino`).
const PORTS: [&str; 3] = ["D", "E", "B"];

pub fn port_of(input: usize) -> usize {
    match input {
        0..=15 => 0,
        16..=25 => 1,
        _ => 2,
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct Offset {
    sum: f64,
    count: u64,
    most: f64,
}

/// Where a line's falling and rising edges usually are from their step: their offsets added up, and how many.
type Usual = [(f64, f64); 2];

pub struct Checker {
    pattern: Pattern,
    rate_hz: f64,
    wired: u32,
    tolerance: f64,
    join: bool,
    nominal: f64,
    queues: Vec<VecDeque<u64>>,
    /// The levels after the edges judged so far.
    level: u32,
    end: u64,
    started: bool,
    /// The edges have fitted for a while: from here a change of place is the capture's fault.
    confirmed: bool,
    k: u64,
    /// The anchor and the samples a step takes.
    k0: f64,
    t0: f64,
    p: f64,
    /// `p` before the last window: a shift that falls into that window has bent the rate measured with it.
    p_before: f64,
    /// The steps the rate was last measured over.
    rate_over: f64,
    /// Whether that was from a place of enough edges ([`PLACE_EDGES`]).
    rate_sure: bool,
    anchors: VecDeque<(f64, f64, f64)>,
    window: u64,
    window_from: u64,
    sum_k: f64,
    sum_off: f64,
    summed: u64,
    /// How far the last window's edges were from their places on average.
    off_before: f64,
    /// The sample of the last step with an edge in place.
    placed_at: f64,
    settled_from: u64,
    /// The place is a mean over some rounds of the edges' rounding from this step on, and has been taken so.
    sure_from: u64,
    sure: bool,
    pub inputs: [Input; 32],
    pending: Pending,
    /// The errors that stand.
    errors: Errors,
    /// Errors that a drop of a few samples explains, and in how many places: too few edges are
    /// missing to say so without the analyser's own count.
    pub short_places: u64,
    short: Errors,
    silence: Option<Silence>,
    bad: u32,
    good: u32,
    search_from: u64,
    pub steps: u64,
    pub held: Reported,
    /// Places and samples missing from the capture, and doubled in it.
    pub missing: Reported,
    pub doubled: Reported,
    /// The search did not find the pattern at all.
    pub unplaced: u64,
    offsets: [Offset; PORTS.len()],
    usual: [Usual; 32],
    /// What was learned of it: 0 until then.
    own: [(f64, f64); 32],
    suspects: u32,
    mirrors: Box<[[u64; 32]; 32]>,
    compared: [u64; 32],
    events: u32,
    lines: Vec<String>,
    next_minute: u64,
    /// For the loop kind: the steps of a round at which each input changes, and the levels of its steps.
    round: Vec<Vec<u64>>,
    words: Vec<u32>,
}

fn bits(mut mask: u32) -> impl Iterator<Item = usize> {
    std::iter::from_fn(move || {
        (mask != 0).then(|| {
            let n = mask.trailing_zeros() as usize;
            mask &= mask - 1;
            n
        })
    })
}

/// The steps of a loop's round at which each input changes, once the loop has come round.
fn round(pattern: Pattern) -> Vec<Vec<u64>> {
    let change = |k: u64| pattern.word(k) ^ pattern.word(k + LOOP_STEPS - 1);
    (0..32).map(|n| (0..LOOP_STEPS).filter(|&k| change(k) >> n & 1 == 1).collect()).collect()
}

// sample and step counts as f64: exact far beyond any run's length
#[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation, clippy::cast_sign_loss)]
impl Checker {
    pub fn new(config: &Config) -> Self {
        let nominal = config.rate_hz / config.pattern.step_hz as f64;
        Self {
            pattern: config.pattern,
            rate_hz: config.rate_hz,
            wired: config.wired,
            tolerance: config.tolerance(),
            join: config.join && config.pattern.kind == Kind::Rare,
            nominal,
            queues: vec![VecDeque::new(); 32],
            level: 0,
            end: 0,
            started: false,
            confirmed: false,
            k: 0,
            k0: 0.0,
            t0: 0.0,
            p: nominal,
            p_before: nominal,
            rate_over: 0.0,
            rate_sure: false,
            anchors: VecDeque::new(),
            window: 8,
            window_from: 0,
            sum_k: 0.0,
            sum_off: 0.0,
            summed: 0,
            off_before: 0.0,
            placed_at: 0.0,
            settled_from: 0,
            sure_from: 0,
            sure: false,
            inputs: [Input::default(); 32],
            pending: Pending::default(),
            errors: Errors::default(),
            short_places: 0,
            short: Errors::default(),
            silence: None,
            bad: 0,
            good: 0,
            search_from: 0,
            steps: 0,
            held: Reported::default(),
            missing: Reported::default(),
            doubled: Reported::default(),
            unplaced: 0,
            offsets: [Offset::default(); PORTS.len()],
            usual: [Usual::default(); 32],
            own: [(0.0, 0.0); 32],
            suspects: 0,
            mirrors: Box::new([[0; 32]; 32]),
            compared: [0; 32],
            events: 0,
            lines: Vec::new(),
            next_minute: 1,
            round: if config.pattern.kind == Kind::Loop { round(config.pattern) } else { Vec::new() },
            words: if config.pattern.kind == Kind::Loop {
                (0..LOOP_STEPS).map(|k| config.pattern.word(k)).collect()
            } else {
                Vec::new()
            },
        }
    }

    /// The level of an input before the first edge: the board holds it low until step 0.
    pub fn starts_high(&mut self, input: usize) {
        self.level |= 1 << input;
    }

    pub fn edge(&mut self, input: usize, at: u64) {
        if self.wired >> input & 1 == 1 {
            self.queues[input].push_back(at);
        } else {
            self.level ^= 1 << input;
        }
    }

    /// The level of an input after all its edges so far.
    pub fn level_after(&self, input: usize) -> bool {
        (self.level >> input & 1 == 1) ^ (self.queues[input].len() % 2 == 1)
    }

    /// Every channel is known up to `end`.
    pub fn advance(&mut self, end: u64) {
        self.end = end;
        self.judge(LAG.min(30 * self.pattern.step_hz));
    }

    /// The lines made since the last call: one a minute of signal, and the events.
    pub fn take_lines(&mut self) -> Vec<String> {
        std::mem::take(&mut self.lines)
    }

    fn time(&self, k: u64) -> f64 {
        self.t0 + (k as f64 - self.k0) * self.p
    }

    fn word(&self, k: u64) -> u32 {
        if self.words.is_empty() { self.pattern.word(k) } else { self.words[(k % LOOP_STEPS) as usize] }
    }

    /// The inputs whose level changes at step `k`.
    fn changes(&self, k: u64) -> u32 {
        self.word(k) ^ k.checked_sub(1).map_or(0, |before| self.word(before))
    }

    fn seconds(&self, at: f64) -> f64 {
        at / self.rate_hz
    }

    fn event(&mut self, at: f64, what: &str) {
        self.events += 1;
        match self.events.cmp(&LISTED) {
            std::cmp::Ordering::Less => {
                let line = format!("at {:.6} s: {what}", self.seconds(at));
                self.lines.push(line);
            }
            std::cmp::Ordering::Equal => {
                self.lines.push("Further events are counted, not listed.".into());
            }
            std::cmp::Ordering::Greater => {}
        }
    }

    /// Learns where each line's edges are from their step, once that is known over some rounds of the edges'
    /// rounding: as the middle of its rising and falling edges, and how far those are from it.
    fn learn(&mut self) {
        if self.round.is_empty() || self.k < self.sure_from {
            return;
        }
        self.sure = true;
        for (own, usual) in self.own.iter_mut().zip(&self.usual) {
            let [falls, rises] = usual.map(|(sum, count)| if count < 64.0 { 0.0 } else { sum / count });
            *own = (f64::midpoint(rises, falls), (rises - falls) / 2.0);
        }
    }

    /// Finds step 0: the first edge after the quiet the board begins with. To join a rare
    /// pattern, the first input's pulse and the next one.
    fn begin(&mut self) -> bool {
        let at = if self.join {
            let Some(reference) = bits(self.wired).next() else { return false };
            let level = self.level >> reference & 1;
            let queue = &self.queues[reference];
            // the rises: every second edge, from the first or the second
            let mut rises = queue.iter().skip(level as usize).step_by(2);
            let Some(&first) = rises.next() else { return false };
            let every = self.pattern.rare_every() as f64;
            let Some(&next) = rises.find(|&&at| (at - first) as f64 > every * self.nominal / 2.0) else {
                return false;
            };
            self.p = (next - first) as f64 / every;
            self.rate_over = every;
            self.k = self.pattern.first_event(reference as u32);
            first
        } else {
            let Some(first) = bits(self.wired).filter_map(|n| self.queues[n].front().copied()).min() else {
                return false;
            };
            if self.pattern.kind == Kind::Loop {
                let to = first + (64.0 * self.p) as u64;
                if self.end < to {
                    return false;
                }
                let mut edges: Vec<u64> = bits(self.wired)
                    .flat_map(|n| self.queues[n].iter().copied().take_while(|&at| at < to))
                    .collect();
                edges.sort_unstable();
                self.k = 0;
                self.anchor(0, self.step_of_first(&edges));
                return true;
            }
            self.k = 0;
            first
        };
        self.anchor(self.k, at as f64);
        true
    }

    /// Where the step of the first of `edges` is. With few samples a step a single edge does not say it
    /// well enough: all of a loop's edges lie whole steps apart, and their mean does.
    fn step_of_first(&self, edges: &[u64]) -> f64 {
        let first = edges[0];
        if self.pattern.kind != Kind::Loop {
            return first as f64;
        }
        let (sin, cos) = edges.iter().fold((0.0, 0.0), |(sin, cos), &at| {
            let turn = (at - first) as f64 / self.p * std::f64::consts::TAU;
            (sin + turn.sin(), cos + turn.cos())
        });
        first as f64 + f64::atan2(sin, cos) / std::f64::consts::TAU * self.p
    }

    fn anchor(&mut self, k: u64, at: f64) {
        (self.k0, self.t0) = (k as f64, at);
        self.anchors.clear();
        self.anchors.push_back((self.k0, self.t0, 1.0));
        (self.window, self.window_from) = (8, k);
        (self.sum_k, self.sum_off, self.summed) = (0.0, 0.0, 0);
        self.off_before = 0.0;
        self.placed_at = at;
        self.settled_from = k + SETTLING;
        self.sure = false;
        self.sure_from = k + (2.0 / CLOCKS_BEAT / self.nominal) as u64;
    }

    /// Looks for a shift smaller than the tolerance: every edge is still in place, but not their mean. A
    /// window it falls into shows a part of it, and the next one the rest. Both the place and the window,
    /// of `steps` steps with `enough_edges`, must be means over the rounding's rounds. Names the shift and
    /// starts over from where the edges are now.
    fn jumped(&mut self, steps: u64, enough_edges: bool) -> bool {
        let off = self.sum_off / self.summed as f64;
        let known = self.confirmed
            && self.rate_over >= self.pattern.step_hz as f64 / 10.0
            && self.rate_sure
            && enough_edges
            && self.window_from >= self.sure_from
            && steps as f64 * self.nominal * CLOCKS_BEAT >= 2.0;
        if self.round.is_empty() || !known {
            return false;
        }
        let shift = off + std::mem::replace(&mut self.off_before, off);
        if shift.abs() <= (JUMP_NS * 1e-9 * self.rate_hz).max(JUMP_SAMPLES) {
            return false;
        }
        let at = self.time(self.k) + off;
        self.shifted(at, shift);
        self.p = self.p_before;
        self.anchor(self.k, at);
        true
    }

    /// Moves the anchor to the middle of the window's edges, and measures the rate against an
    /// anchor several windows back.
    fn fit(&mut self) {
        if self.summed == 0 || self.k < self.window_from + self.window {
            return;
        }
        let k = self.sum_k / self.summed as f64;
        if self.jumped(self.window, self.summed * 4 >= self.window) {
            return;
        }
        let enough = self.pattern.step_hz as f64 / 10.0;
        let t = self.time(0) + k * self.p + self.sum_off / self.summed as f64;
        self.p_before = self.p;
        if let Some(&(old_k, old_t, old_edges)) = self.anchors.front()
            // a short stretch does not undo what a long one said, nor a place of a few edges one of many
            && (old_edges >= PLACE_EDGES || !self.rate_sure)
            && k - old_k > (self.pattern.step_hz as f64 / 10.0).min(self.rate_over).max(4.0)
            && (k - old_k) * self.nominal * CLOCKS_APART > 4.0
        {
            self.rate_over = k - old_k;
            self.p = (t - old_t) / (k - old_k);
            self.rate_sure = old_edges >= PLACE_EDGES;
        }
        (self.k0, self.t0) = (k, t);
        self.anchors.push_back((k, t, self.summed as f64));
        // a loop's rate is measured first over all there was, in windows too short for the clocks to show
        let unmeasured = self.pattern.kind == Kind::Loop && self.rate_over == 0.0;
        while self.anchors.len() > 8
            && !unmeasured
            && (self.round.is_empty() || k - self.anchors[1].0 > enough)
        {
            self.anchors.pop_front();
        }
        // with few samples a step all edges are rounded alike for as long as the clocks take to shift by a
        // sample: only over more than that is their mean the place
        if !self.round.is_empty() && !unmeasured {
            let (sum, count) = self.anchors.iter().fold((0.0, 0.0), |(sum, count), &(at_k, at_t, edges)| {
                (sum + (at_t - t - (at_k - k) * self.p) * edges, count + edges)
            });
            self.t0 += sum / count;
        }
        // a fifth of a second at most: the clocks' rates change with warmth
        // and long enough that eight windows are the tenth of a second above
        let most = if unmeasured {
            (0.2 / CLOCKS_APART / self.nominal).max(8.0) as u64
        } else {
            (self.pattern.step_hz / 5).clamp(8, (self.pattern.step_hz / 50).max(4096))
        };
        // a rate measured over few steps is off by up to a sample in them: the place may not be taken from
        // it for longer than that makes a quarter of a sample, or right edges seem to drift away
        let known = if self.pattern.kind == Kind::Loop && !unmeasured {
            (self.rate_over / 6.0).max(8.0) as u64
        } else {
            most
        };
        self.learn();
        self.window = (self.window * 2).min(most).min(known);
        self.window_from = self.k;
        (self.sum_k, self.sum_off, self.summed) = (0.0, 0.0, 0);
    }

    /// Judges all steps that lie `lag` behind what is known. With a lag there is more to come, and it
    /// waits rather than judge single steps what it would judge together with that: the fit moves at
    /// the steps it is reached at, so the result would depend on the pieces the capture came in.
    fn judge(&mut self, lag: u64) {
        if !self.started {
            self.started = self.begin();
        }
        while self.started {
            let last = self.time(self.k) + self.p * (0.5 + lag as f64);
            if last >= self.end as f64 {
                break;
            }
            if !self.stretch(lag) {
                // the next piece may bring the rest of the stretch, or of the silence
                let short = self.skip_held(lag) || (self.may_stretch() && !self.stretch_known(lag));
                if short && lag > 0 {
                    self.minute();
                    break;
                }
                self.step();
            }
            self.minute();
        }
    }

    /// Judges `STRETCH` steps of a loop at once, edge by edge instead of step by step, which a stream of
    /// many million steps a second needs. Only when every edge is in its place and none is too many: false
    /// without having changed anything otherwise, and `step` looks closer.
    fn stretch(&mut self, lag: u64) -> bool {
        let (from, to) = (self.k, self.k + STRETCH);
        let ends = self.time(to) - self.p / 2.0;
        if !self.may_stretch() || !self.stretch_known(lag) {
            return false;
        }
        let round_at = self.time(from - from % LOOP_STEPS);
        let (first, last) = (from % LOOP_STEPS, from % LOOP_STEPS + STRETCH);
        let mut found = [(0usize, 0.0f64, 0.0f64, 0.0f64); 32];
        let mut sum_k = 0;
        for n in bits(self.wired) {
            let due = &self.round[n];
            let due = &due[due.partition_point(|&k| k < first)..due.partition_point(|&k| k < last)];
            let mut edges = self.queues[n].iter();
            let (middle, apart) = self.own[n];
            // 1 at a rising edge and -1 at a falling one: they take turns
            let mut way = if self.level >> n & 1 == 0 { 1.0 } else { -1.0 };
            let (mut sum, mut turns, mut most) = (0.0, 0.0, 0.0f64);
            for &k in due {
                let Some(&edge) = edges.next() else { return false };
                let off = edge as f64 - (round_at + k as f64 * self.p);
                sum += off;
                turns += way * off;
                most = most.max((off - middle - way * apart).abs());
                way = -way;
                sum_k += k;
            }
            if most > self.tolerance || edges.next().is_some_and(|&edge| (edge as f64) < ends) {
                return false;
            }
            found[n] = (due.len(), sum, turns, most);
        }
        // the levels before were right, or the last steps would not have been
        if (self.level ^ self.word(from - 1)) & self.wired != 0 {
            return false;
        }
        let mut count = 0;
        for n in bits(self.wired) {
            let (edges, sum, turns, most) = found[n];
            let first = usize::from(self.level >> n & 1 == 0);
            for (rises, sum) in [(sum - turns) / 2.0, f64::midpoint(sum, turns)].into_iter().enumerate() {
                self.usual[n][rises].0 += sum;
                self.usual[n][rises].1 += ((edges + usize::from(rises == first)) / 2) as f64;
            }
            self.queues[n].drain(..edges);
            self.level ^= (edges as u32 & 1) << n;
            self.inputs[n].edges += edges as u64;
            self.inputs[n].due += edges as u64;
            let port = &mut self.offsets[port_of(n)];
            port.sum += sum;
            port.count += edges as u64;
            port.most = port.most.max(most);
            self.sum_off += sum;
            count += edges as u64;
        }
        self.sum_k += (sum_k + count * (from - first)) as f64;
        self.summed += count;
        if count > 0 {
            self.placed_at = self.time(to - 1);
        }
        self.steps += STRETCH;
        self.k = to;
        self.good = self.good.saturating_add(STRETCH as u32);
        self.commit();
        self.fit();
        true
    }

    /// Whether the next steps are of the kind judged at once.
    fn may_stretch(&self) -> bool {
        !self.round.is_empty()
            && self.confirmed
            && self.bad == 0
            && self.good >= 2
            && self.silence.is_none()
            && self.k.is_multiple_of(STRETCH)
            && self.k >= self.settled_from.max(1)
    }

    /// Whether all of the next stretch lies `lag` behind what is known.
    fn stretch_known(&self, lag: u64) -> bool {
        let ends = self.time(self.k + STRETCH) - self.p / 2.0;
        ends + self.p * (lag as f64 + 1.0) < self.end as f64
    }

    /// Goes to the step of the next edge while the levels are held for certain: the steps between say no more.
    /// With drops one after the other most steps are of this kind, and judging them slower than they come
    /// would itself hold the stream up.
    /// True when the silence goes on past what is known, `lag` behind: the next edge is not seen yet.
    fn skip_held(&mut self, lag: u64) -> bool {
        if self.round.is_empty() || self.silence.as_ref().is_none_or(|silence| silence.due < HELD_AT_LEAST) {
            return false;
        }
        let known = self.end as f64 - self.p * lag as f64;
        let next = bits(self.wired).filter_map(|n| self.queues[n].front()).min();
        let open = next.is_none_or(|&edge| edge as f64 >= known);
        let next = next.map_or(known, |&edge| known.min(edge as f64));
        // the last step that ends before it, less one for rounding
        let to = ((next - self.t0) / self.p + self.k0 - 0.5).floor() as u64;
        let to = to.saturating_sub(1);
        if to <= self.k {
            return open;
        }
        // the silence lasts to the last edge missing
        let due = (self.k..to).rev().take(LOOP_STEPS as usize).find(|&k| self.changes(k) & self.wired != 0);
        if let Some(due) = due {
            let ends = self.time(due) + self.p / 2.0;
            if let Some(silence) = &mut self.silence {
                silence.to = ends;
            }
        }
        self.steps += to - self.k;
        self.k = to;
        open
    }

    /// Judges step `k` on every wired input.
    fn step(&mut self) {
        let k = self.k;
        let at = self.time(k);
        let word = self.word(k);
        let changes = self.changes(k);
        let half = self.p / 2.0;
        let settling = if k < self.settled_from { self.p / 4.0 } else { 0.0 };
        let mut tolerance = self.tolerance.max(settling) + RATE_DOUBT * (at - self.placed_at).abs();
        // until the mean says where the place is between two samples, it may be off by half a one
        if !self.round.is_empty() && !self.sure {
            tolerance = (tolerance + 0.5).min(self.p * SHARE_OF_A_STEP).max(tolerance);
        }
        // at the end of a silence the edges say nothing of the clocks
        let resumes = self.silence.is_some();
        let before = self.level;
        let mut edges = Seen { counts: [0; 32], firsts: [0; 32], lasts: [0; 32] };
        let (mut bad, mut missing, mut live) = (Bad::default(), 0u32, 0u32);
        let (mut seen, mut due, mut unfit, mut with) = (0u32, 0u64, 0u32, 0u32);
        let summed = self.summed;
        for n in bits(self.wired) {
            let (mut count, mut first, mut last) = (0u32, 0u64, 0u64);
            while let Some(&edge) = self.queues[n].front()
                && (edge as f64) < at + half
            {
                self.queues[n].pop_front();
                if count == 0 {
                    first = edge;
                }
                last = edge;
                count += 1;
            }
            (edges.counts[n], edges.firsts[n], edges.lasts[n]) = (count, first, last);
            self.level ^= (count & 1) << n;
            let change = changes >> n & 1;
            let input = &mut self.inputs[n];
            input.edges += u64::from(count);
            input.due += u64::from(change);
            // an input that never had an edge is not connected: it says nothing about the rest
            let dead = input.edges == 0 && input.due > 32;
            let off = first as f64 - at;
            let wrong = (self.level ^ word) >> n & 1 == 1 || count != change;
            let rises = (word >> n & 1) as usize;
            let (middle, apart) = self.own[n];
            let own = if rises == 1 { middle + apart } else { middle - apart };
            let misplaced = !wrong && change == 1 && (off - own).abs() > tolerance;
            bad.wrong |= u32::from(wrong) << n;
            bad.misplaced |= u32::from(misplaced) << n;
            if !wrong && !misplaced && change == 1 && !resumes {
                self.sum_k += k as f64;
                self.sum_off += off;
                self.summed += 1;
                let port = &mut self.offsets[port_of(n)];
                port.sum += off;
                port.count += 1;
                port.most = port.most.max((off - own).abs());
                if k + SETTLING / 2 >= self.settled_from {
                    self.usual[n][rises].0 += off;
                    self.usual[n][rises].1 += 1.0;
                }
            }
            if !dead {
                live |= 1 << n;
                missing |= u32::from(count == 0 && change == 1) << n;
                seen += count;
                due += u64::from(change);
                if count > 0 || change == 1 {
                    with += 1;
                    unfit += u32::from(count != change || misplaced);
                }
            }
        }
        if self.summed > summed {
            self.placed_at = at;
        }
        if seen == 0 {
            self.silent(at, bad, due, &edges);
        } else {
            let fits = unfit == 0 || unfit * 2 < with;
            if resumes {
                let unlike = self.unlike_held(k, at, tolerance, before, live, &edges);
                bad = self.resumed(at, bad, unlike, &edges);
            } else if self.late_at_once(at, bad, live, &edges) {
                self.pending.short_places += 1;
                self.pending.short.note(bad, at, &edges.firsts);
                bad = Bad::default();
            }
            self.classify(at, bad, missing, fits, &edges);
        }
        for n in bits(self.suspects) {
            self.compared[n] += 1;
            let other = word ^ if self.level >> n & 1 == 1 { u32::MAX } else { 0 };
            for j in bits(other) {
                self.mirrors[n][j] += 1;
            }
        }
        self.steps += 1;
        self.k += 1;
        self.fit();
        if self.bad >= LOST_AFTER && self.k >= self.search_from {
            self.search();
        }
    }

    /// A step without an edge on any input that ever had one.
    fn silent(&mut self, at: f64, bad: Bad, due: u64, edges: &Seen) {
        let (from, to) = (at - self.p / 2.0, at + self.p / 2.0);
        if self.silence.is_none() && due == 0 {
            self.errors_at(at, bad, edges);
            return;
        }
        let silence =
            self.silence.get_or_insert_with(|| Silence { from, to, due: 0, errors: Errors::default() });
        if due > 0 {
            if silence.due == 0 {
                silence.from = from;
            }
            silence.to = to;
            silence.due += due;
        }
        silence.errors.note(bad, at, &edges.firsts);
    }

    /// The first edges after a silence, in the step at `at`: what of the errors in it stands. `unlike` are
    /// the inputs that did not do what held levels do.
    fn resumed(&mut self, at: f64, bad: Bad, unlike: u32, edges: &Seen) -> Bad {
        let Some(silence) = self.silence.take() else { return bad };
        if silence.due >= HELD_AT_LEAST {
            self.pending.hold(&silence);
        } else if unlike == 0 {
            self.pending.short_places += 1;
            self.pending.short.add(&silence.errors);
            self.pending.short.note(bad, at, &edges.firsts);
        } else {
            self.suspects |= silence.errors.inputs;
            self.pending.errors.add(&silence.errors);
            return bad;
        }
        bad.of(unlike)
    }

    /// The inputs whose edges in step `k` cannot come from levels that were held until some sample: there
    /// every input goes from the level `held` to the right one, at once, and from there on its edges are in
    /// their places. The sample is not known: the one that explains the most inputs is taken.
    fn unlike_held(&self, k: u64, at: f64, tolerance: f64, held: u32, live: u32, edges: &Seen) -> u32 {
        let after = self.word(k);
        let before = after ^ self.changes(k);
        let in_place = |edge: u64| (edge as f64 - at).abs() <= tolerance;
        let unlike = |end: Option<u64>| {
            bits(live)
                .filter(|&n| {
                    let differs = |word: u32| (held ^ word) >> n & 1;
                    let change = (before ^ after) >> n & 1;
                    let (count, first, last) = (edges.counts[n], edges.firsts[n], edges.lasts[n]);
                    let jumps = |jump: u32| jump == 0 || Some(first) == end;
                    // the levels came back before this input's edge, or with it or after it
                    let earlier = end.is_none_or(|end| end as f64 <= at + tolerance)
                        && count == differs(before) + change
                        && jumps(differs(before))
                        && (change == 0 || (in_place(last) && end.is_none_or(|end| last >= end)));
                    let later = end.is_some_and(|end| end as f64 >= at - tolerance)
                        && count == differs(after)
                        && jumps(count);
                    !earlier && !later
                })
                .fold(0u32, |mask, n| mask | 1 << n)
        };
        let mut best = unlike(None);
        let mut tried = [0u64; 32];
        for n in bits(live) {
            let end = edges.firsts[n];
            if best == 0 {
                break;
            }
            if edges.counts[n] > 0 && !tried[..n].contains(&end) {
                let got = unlike(Some(end));
                if got.count_ones() < best.count_ones() {
                    best = got;
                }
            }
            tried[n] = end;
        }
        best
    }

    /// Whether levels held for a few samples explain a step's errors: every edge out of place is late, and
    /// all of them came in one sample, the last with an edge.
    fn late_at_once(&self, at: f64, bad: Bad, live: u32, edges: &Seen) -> bool {
        let Some(one) = bits(bad.misplaced).next() else { return false };
        let end = edges.firsts[one];
        bad.wrong & live == 0
            && end as f64 > at
            && bits(bad.misplaced).all(|n| edges.firsts[n] == end)
            && bits(live).all(|n| edges.lasts[n] <= end)
    }

    /// Errors that no held levels explain.
    fn errors_at(&mut self, at: f64, bad: Bad, edges: &Seen) {
        if bad.inputs() != 0 {
            self.suspects |= bad.inputs();
            self.pending.errors.note(bad, at, &edges.firsts);
        }
    }

    /// A step with edges, and the errors in it that are not explained yet.
    fn classify(&mut self, at: f64, bad: Bad, missing: u32, fits: bool, edges: &Seen) {
        if fits {
            self.good = self.good.saturating_add(1);
            self.confirmed |= self.good >= 32;
            // before the pattern is found, nothing is told of yet
            if self.good >= 2 {
                if self.confirmed {
                    self.commit();
                }
                self.bad = 0;
            }
        } else {
            self.good = 0;
            self.bad += 1;
        }
        // the levels may be held from between this step's edges on: what follows tells
        let cut = bad.of(missing);
        if cut.wrong != 0 {
            let to = at + self.p / 2.0;
            let mut errors = Errors::default();
            errors.note(cut, at, &edges.firsts);
            self.silence = Some(Silence { from: to, to, due: 0, errors });
        }
        self.errors_at(at, bad.of(!cut.wrong), edges);
    }

    fn commit(&mut self) {
        if self.pending.is_empty() {
            return;
        }
        let pending = std::mem::take(&mut self.pending);
        if pending.held_places > 0 {
            self.held.places += pending.held_places;
            self.held.samples += pending.held_samples;
            let what =
                format!("no edge for {} samples where some were due (held levels)", pending.held_samples);
            self.event(pending.held_at.unwrap_or(0) as f64, &what);
        }
        self.short_places += pending.short_places;
        self.short.add(&pending.short);
        self.stands(&pending.errors);
    }

    /// Counts errors as the inputs' own.
    fn stands(&mut self, errors: &Errors) {
        for n in bits(errors.inputs) {
            if self.errors.inputs >> n & 1 == 0 {
                let what = if errors.wrong[n] > 0 { "a wrong value" } else { "an edge out of place" };
                self.event(errors.first[n] as f64, &format!("IN{n}: {what}"));
            }
        }
        self.errors.add(errors);
        for n in bits(errors.inputs) {
            let input = &mut self.inputs[n];
            (input.wrong, input.misplaced) = (self.errors.wrong[n], self.errors.misplaced[n]);
            input.first_bad = Some(self.errors.first[n]);
        }
    }

    /// The step the next edges belong to: the nearest to the current one at which they fit.
    fn search(&mut self) {
        let mut events: Vec<(u64, usize)> = bits(self.wired)
            .flat_map(|n| self.queues[n].iter().take(EVENTS).map(move |&at| (at, n)))
            .collect();
        if events.len() < EVENTS {
            return;
        }
        events.sort_unstable();
        events.truncate(EVENTS);
        let first: Vec<u64> = events.iter().map(|&(at, _)| at).collect();
        let from = self.step_of_first(&first);
        let here = (self.k0 + (from - self.t0) / self.p).round().max(0.0) as u64;
        let around = if self.pattern.kind == Kind::Loop { LOOP_STEPS / 2 } else { SEARCH };
        let found = (0..=2 * around)
            .filter_map(|i| if i % 2 == 0 { here.checked_add(i / 2) } else { here.checked_sub(i / 2 + 1) })
            // and the pattern's beginning, for a stray edge taken for step 0 long before it
            .chain((!self.confirmed).then_some(0..SEARCH).into_iter().flatten())
            .find(|&step| self.fits_at(step, from, &events));
        self.bad = 0;
        self.search_from = self.k + LAG;
        let Some(step) = found else {
            self.unplaced += 1;
            self.event(from, "the next edges are nowhere in the pattern near this step");
            if self.confirmed {
                self.commit();
            }
            return;
        };
        // the middle one: one edge out of place among them is not a shift
        let mut offs: Vec<f64> = events
            .iter()
            .map(|&(at, _)| {
                let after = at as f64 - from;
                from + after - self.time(step) - (after / self.p).round() * self.p
            })
            .collect();
        offs.sort_by(f64::total_cmp);
        let off = offs[offs.len() / 2];
        if self.confirmed && off.abs() <= self.tolerance {
            return;
        }
        // what came between is the shift's doing, not the inputs'
        self.pending = Pending::default();
        self.silence = None;
        self.search_from = step + 16;
        let at = self.time(step) + off;
        if !self.confirmed {
            self.event(
                from,
                &format!("the pattern was found at step {step}, not where it was taken to start"),
            );
            // a rate measured from the wrong start would count as well measured, for the time since
            if !self.join {
                (self.p, self.rate_over) = (self.nominal, 0.0);
            }
        } else {
            self.shifted(from, off);
        }
        self.k = step;
        self.anchor(step, at);
    }

    /// The pattern goes on `off` samples from where it was due.
    fn shifted(&mut self, at: f64, off: f64) {
        let samples = off.abs().round().max(1.0) as u64;
        let (kind, what) = if off < 0.0 {
            (&mut self.missing, "missing from the capture")
        } else {
            (&mut self.doubled, "doubled in the capture")
        };
        kind.places += 1;
        kind.samples += samples;
        self.event(at, &format!("about {samples} samples are {what}"));
    }

    /// Whether the edges fit the pattern when the first of them is at `step`; one in ten may not.
    fn fits_at(&self, step: u64, from: f64, events: &[(u64, usize)]) -> bool {
        // before the edges have fitted once, the clocks' rates are only nominal
        let doubt = if self.confirmed { self.tolerance + 1.0 } else { self.p / 4.0 };
        let mut misses = 0;
        let mut last = step;
        for &(at, n) in events {
            let after = at as f64 - from;
            let steps = (after / self.p).round();
            last = step + steps as u64;
            let off = (after - steps * self.p).abs();
            if off > doubt + RATE_DOUBT * after || self.changes(last) >> n & 1 == 0 {
                misses += 1;
                if misses > EVENTS / 10 {
                    return false;
                }
            }
        }
        // and not many more edges were due there than came
        let live = bits(self.wired).filter(|&n| self.inputs[n].edges > 0 || !self.queues[n].is_empty());
        let live = live.fold(0u32, |mask, n| mask | 1 << n);
        let mut due = 0;
        for k in step..last {
            due += (self.changes(k) & live).count_ones() as usize;
            if due > EVENTS * 6 / 5 {
                return false;
            }
        }
        true
    }

    fn drift_ppm(&self) -> f64 {
        (self.p / self.nominal - 1.0) * 1e6
    }

    fn totals(&self) -> (u64, u64) {
        self.inputs.iter().fold((0, 0), |(w, m), input| (w + input.wrong, m + input.misplaced))
    }

    fn minute(&mut self) {
        let seconds = self.seconds(self.time(self.k));
        if seconds < self.next_minute as f64 * 60.0 {
            return;
        }
        let (wrong, misplaced) = self.totals();
        let line = format!(
            "{:>5} min: {} steps, clocks {:+.1} ppm apart, wrong {wrong}, out of place {misplaced}, held {}, missing {}, doubled {}",
            self.next_minute,
            self.steps,
            self.drift_ppm(),
            self.held.places,
            self.missing.places,
            self.doubled.places,
        );
        self.lines.push(line);
        self.next_minute += 1;
    }

    /// Judges what is left and sums up. `reported` is what the analyser said it dropped.
    pub fn finish(&mut self, reported: Reported) -> Verdict {
        self.judge(0);
        // the window the signal ends in is not full: what it shows of a shift would otherwise go unsaid
        if self.summed > 0 {
            let enough = self.summed as f64 >= PLACE_EDGES;
            self.jumped(self.k - self.window_from, enough);
        }
        if let Some(silence) = self.silence.take() {
            if silence.due >= HELD_AT_LEAST {
                self.pending.hold(&silence);
            } else {
                self.pending.errors.add(&silence.errors);
            }
        }
        self.commit();
        // as many drops as were reported and not seen as such may have been the short ones
        let spare = reported.places.saturating_sub(self.held.places);
        let excused = self.short_places <= spare;
        if !excused {
            let short = std::mem::take(&mut self.short);
            self.stands(&short);
        }
        let mut failed = false;
        let mut line = |text: String, lines: &mut Vec<String>, wrong: bool| {
            failed |= wrong;
            lines.push(text);
        };
        let mut lines = std::mem::take(&mut self.lines);
        let ran = self.steps >= self.pattern.step_hz;
        line(
            format!(
                "{} steps judged ({:.1} s of signal), the clocks {:+.1} ppm apart{}",
                self.steps,
                self.steps as f64 / self.pattern.step_hz as f64,
                self.drift_ppm(),
                if ran { "" } else { ": less than the 1 s a run needs" }
            ),
            &mut lines,
            !ran,
        );
        for n in bits(self.wired) {
            let input = self.inputs[n];
            let (text, bad) = self.about(n, input);
            line(format!("IN{n}: {text}"), &mut lines, bad);
        }
        let ns = 1e9 / self.rate_hz;
        let ports: Vec<String> = self
            .offsets
            .iter()
            .zip(PORTS)
            .filter(|(port, _)| port.count > 0)
            .map(|(port, name)| {
                format!("{name} {:+.0} ns (at most {:.0})", port.sum / port.count as f64 * ns, port.most * ns)
            })
            .collect();
        line(format!("Edges from their place, by the board's port: {}", ports.join(", ")), &mut lines, false);
        if let Some(text) = self.about_misplaced() {
            line(text, &mut lines, false);
        }
        if self.short_places > 0 {
            let edges: u64 = self.short.wrong.iter().chain(&self.short.misplaced).sum();
            let text = if excused {
                format!(
                    "Short drops: {} places with {edges} errors look like drops of a few samples, and the analyser reports {spare} drops more than were held: they are not counted",
                    self.short_places
                )
            } else {
                format!(
                    "Short drops: {} places look like drops of a few samples, but the analyser reports only {spare} more than were held: their errors are counted",
                    self.short_places
                )
            };
            line(text, &mut lines, false);
        }
        // what is held is less than what was dropped, but for rounding at its ends
        let slack = self.held.places * (2.0 * self.p) as u64;
        let unreported = self.held.places > reported.places || self.held.samples > reported.samples + slack;
        line(
            format!(
                "Held: {} places, {} samples. The analyser reports {} places, {} samples{}",
                self.held.places,
                self.held.samples,
                reported.places,
                reported.samples,
                if unreported { ": not all that was held is reported" } else { "" }
            ),
            &mut lines,
            unreported,
        );
        line(
            format!(
                "Missing: {} places, {} samples. Doubled: {} places, {} samples. Not found: {}",
                self.missing.places,
                self.missing.samples,
                self.doubled.places,
                self.doubled.samples,
                self.unplaced
            ),
            &mut lines,
            self.missing.places + self.doubled.places + self.unplaced > 0,
        );
        let dropped = reported.places > 0;
        lines.push(
            if failed {
                "FAILED"
            } else if dropped {
                "No error, but the analyser dropped samples and said so."
            } else {
                "PASSED"
            }
            .into(),
        );
        Verdict { lines, failed, dropped }
    }

    /// How the edges out of place lie, so that a shift that stays is told from single late edges.
    fn about_misplaced(&self) -> Option<String> {
        let ((from, to), (least, most)) = (self.errors.between?, self.errors.range?);
        let count: u64 = self.errors.misplaced.iter().sum();
        let off: f64 = self.errors.off.iter().sum();
        let edges: u64 = self.inputs.iter().map(|input| input.edges).sum();
        let ns = 1e9 / self.rate_hz;
        // as if the edges came evenly over the run
        let ran = (self.steps as f64 * self.p).max(1.0);
        let there = (edges as f64 * ((to - from) as f64 / ran).min(1.0)).max(count as f64);
        Some(format!(
            "Out of place: {count} edges by {:+.1} ns on average ({:+.1} to {:+.1}), from {:.6} s to {:.6} s: about {:.1} % of the edges in that time",
            off / count as f64 * ns,
            least * ns,
            most * ns,
            self.seconds(from as f64),
            self.seconds(to as f64),
            count as f64 / there * 100.0,
        ))
    }

    /// What is said of one input, and whether it is an error.
    fn about(&self, n: usize, input: Input) -> (String, bool) {
        if input.edges == 0 && (input.due > 0 || !self.started) {
            return ("no edge at all: not connected, or not driven".into(), true);
        }
        if input.wrong == 0 && input.misplaced == 0 {
            return (format!("ok, {} edges", input.edges), false);
        }
        let compared = self.compared[n];
        // a swapped input is wrong much of the time; a few errors are not a swap
        let swapped = compared >= 64 && input.wrong * 8 >= compared;
        let like = (0..32).find(|&j| j != n && swapped && self.mirrors[n][j] * 50 <= compared);
        let first = input.first_bad.map_or(0.0, |at| self.seconds(at as f64));
        let by = if input.misplaced > 0 {
            format!(
                " by {:+.1} ns on average",
                self.errors.off[n] / input.misplaced as f64 * 1e9 / self.rate_hz
            )
        } else {
            String::new()
        };
        let counts = format!(
            "{} steps wrong, {} edges out of place{by}, the first at {first:.6} s",
            input.wrong, input.misplaced
        );
        match like {
            Some(j) => (format!("carries the signal of IN{j}: the wires are swapped ({counts})"), true),
            None => (counts, true),
        }
    }
}

pub struct Verdict {
    pub lines: Vec<String>,
    pub failed: bool,
    pub dropped: bool,
}
