//! Compares what an analyser captured with what the test board drives, as it comes. No I/O: edges
//! and the point up to which every channel is known go in, lines of text come out.
//!
//! The pattern's step `k` is expected at sample `t0 + (k - k0) * p`. `p`, the samples of the
//! analyser in one step of the board, and the anchor follow the edges seen, so the two clocks
//! may drift apart for as long as the run lasts. An edge is *in place* within the tolerance. An
//! input whose level is wrong at the middle of a step, or that has an edge too many, counts a
//! *wrong* step; a right edge further off counts as *out of place*. A stretch without any edge
//! where some were due is *held*: what a drop looks like, to be set against what the analyser
//! reports. When the edges stop fitting, the next ones are searched for in the pattern around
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

/// Errors not yet told apart: they stand when the edges after them fit, and go when the place
/// turns out to have been lost.
#[derive(Clone, Default)]
struct Pending {
    wrong: [u64; 32],
    misplaced: [u64; 32],
    first: [Option<u64>; 32],
    held_places: u64,
    held_samples: u64,
    held_at: Option<u64>,
}

struct Silence {
    /// From the first edge missing to the last: less than the stretch by a step at most.
    from: f64,
    to: f64,
    due: u64,
    errors: Pending,
}

impl Pending {
    fn add(&mut self, other: &Self) {
        for n in 0..32 {
            self.wrong[n] += other.wrong[n];
            self.misplaced[n] += other.misplaced[n];
            self.first[n] = self.first[n].or(other.first[n]);
        }
    }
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
    /// The steps the rate was last measured over.
    rate_over: f64,
    anchors: VecDeque<(f64, f64)>,
    window: u64,
    window_from: u64,
    sum_k: f64,
    sum_off: f64,
    summed: u64,
    /// The sample of the last step with an edge in place.
    placed_at: f64,
    settled_from: u64,
    pub inputs: [Input; 32],
    pending: Pending,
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
    suspects: u32,
    mirrors: Box<[[u64; 32]; 32]>,
    compared: [u64; 32],
    events: u32,
    lines: Vec<String>,
    next_minute: u64,
    /// For the loop kind: the steps of a round at which each input changes.
    round: Vec<Vec<u64>>,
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
            rate_over: 0.0,
            anchors: VecDeque::new(),
            window: 8,
            window_from: 0,
            sum_k: 0.0,
            sum_off: 0.0,
            summed: 0,
            placed_at: 0.0,
            settled_from: 0,
            inputs: [Input::default(); 32],
            pending: Pending::default(),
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
            suspects: 0,
            mirrors: Box::new([[0; 32]; 32]),
            compared: [0; 32],
            events: 0,
            lines: Vec::new(),
            next_minute: 1,
            round: if config.pattern.kind == Kind::Loop { round(config.pattern) } else { Vec::new() },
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
        self.pattern.word(k)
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
        self.anchors.push_back((self.k0, self.t0));
        (self.window, self.window_from) = (8, k);
        (self.sum_k, self.sum_off, self.summed) = (0.0, 0.0, 0);
        self.placed_at = at;
        self.settled_from = k + SETTLING;
    }

    /// Moves the anchor to the middle of the window's edges, and measures the rate against an
    /// anchor several windows back.
    fn fit(&mut self) {
        if self.summed == 0 || self.k < self.window_from + self.window {
            return;
        }
        let k = self.sum_k / self.summed as f64;
        let t = self.time(0) + k * self.p + self.sum_off / self.summed as f64;
        if let Some(&(old_k, old_t)) = self.anchors.front()
            // a short stretch does not undo what a long one said
            && k - old_k > (self.pattern.step_hz as f64 / 10.0).min(self.rate_over).max(4.0)
            && (k - old_k) * self.nominal * CLOCKS_APART > 4.0
        {
            self.rate_over = k - old_k;
            self.p = (t - old_t) / (k - old_k);
        }
        (self.k0, self.t0) = (k, t);
        self.anchors.push_back((k, t));
        // a loop's rate is measured first over all there was, in windows too short for the clocks to show
        let unmeasured = self.pattern.kind == Kind::Loop && self.rate_over == 0.0;
        if self.anchors.len() > 8 && !unmeasured {
            self.anchors.pop_front();
        }
        // a fifth of a second at most: the clocks' rates change with warmth
        // and long enough that eight windows are the tenth of a second above
        let most = if unmeasured {
            (0.2 / CLOCKS_APART / self.nominal).max(8.0) as u64
        } else {
            (self.pattern.step_hz / 5).clamp(8, (self.pattern.step_hz / 50).max(4096))
        };
        self.window = (self.window * 2).min(most);
        self.window_from = self.k;
        (self.sum_k, self.sum_off, self.summed) = (0.0, 0.0, 0);
    }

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
        if self.round.is_empty()
            || !self.confirmed
            || self.bad > 0
            || self.good < 2
            || self.silence.is_some()
            || !from.is_multiple_of(STRETCH)
            || from < self.settled_from.max(1)
            || ends + self.p * (lag as f64 + 1.0) >= self.end as f64
        {
            return false;
        }
        let round_at = self.time(from - from % LOOP_STEPS);
        let (first, last) = (from % LOOP_STEPS, from % LOOP_STEPS + STRETCH);
        let mut found = [(0usize, 0.0f64, 0.0f64); 32];
        let mut sum_k = 0;
        for n in bits(self.wired) {
            let due = &self.round[n];
            let due = &due[due.partition_point(|&k| k < first)..due.partition_point(|&k| k < last)];
            let mut edges = self.queues[n].iter();
            let (mut sum, mut most) = (0.0, 0.0f64);
            for &k in due {
                let Some(&edge) = edges.next() else { return false };
                let off = edge as f64 - (round_at + k as f64 * self.p);
                sum += off;
                most = most.max(off.abs());
                sum_k += k;
            }
            if most > self.tolerance || edges.next().is_some_and(|&edge| (edge as f64) < ends) {
                return false;
            }
            found[n] = (due.len(), sum, most);
        }
        // the levels before were right, or the last steps would not have been
        if (self.level ^ self.word(from - 1)) & self.wired != 0 {
            return false;
        }
        let mut count = 0;
        for n in bits(self.wired) {
            let (edges, sum, most) = found[n];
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

    /// Judges step `k` on every wired input.
    fn step(&mut self) {
        let k = self.k;
        let at = self.time(k);
        let word = self.word(k);
        let changes = self.changes(k);
        let half = self.p / 2.0;
        let settling = if k < self.settled_from { self.p / 4.0 } else { 0.0 };
        let tolerance = self.tolerance.max(settling) + RATE_DOUBT * (at - self.placed_at).abs();
        let mut now = Pending::default();
        let (mut seen, mut due, mut unfit, mut with) = (0u32, 0u64, 0u32, 0u32);
        let summed = self.summed;
        for n in bits(self.wired) {
            let (mut edges, mut first) = (0u32, 0u64);
            while let Some(&edge) = self.queues[n].front()
                && (edge as f64) < at + half
            {
                self.queues[n].pop_front();
                if edges == 0 {
                    first = edge;
                }
                edges += 1;
            }
            self.level ^= (edges & 1) << n;
            let change = changes >> n & 1;
            let input = &mut self.inputs[n];
            input.edges += u64::from(edges);
            input.due += u64::from(change);
            // an input that never had an edge is not connected: it says nothing about the rest
            let dead = input.edges == 0 && input.due > 32;
            let off = first as f64 - at;
            let wrong = (self.level ^ word) >> n & 1 == 1 || edges != change;
            let misplaced = !wrong && change == 1 && off.abs() > tolerance;
            if wrong {
                now.wrong[n] += 1;
            }
            if misplaced {
                now.misplaced[n] += 1;
            }
            if wrong || misplaced {
                now.first[n] = Some(at.max(0.0) as u64);
                self.suspects |= 1 << n;
            }
            if !wrong && !misplaced && change == 1 {
                self.sum_k += k as f64;
                self.sum_off += off;
                self.summed += 1;
                let port = &mut self.offsets[port_of(n)];
                port.sum += off;
                port.count += 1;
                port.most = port.most.max(off.abs());
            }
            if !dead {
                seen += edges;
                due += u64::from(change);
                if edges > 0 || change == 1 {
                    with += 1;
                    unfit += u32::from(edges != change || misplaced);
                }
            }
        }
        for n in bits(self.suspects) {
            self.compared[n] += 1;
            let other = word ^ if self.level >> n & 1 == 1 { u32::MAX } else { 0 };
            for j in bits(other) {
                self.mirrors[n][j] += 1;
            }
        }
        if self.summed > summed {
            self.placed_at = at;
        }
        self.steps += 1;
        self.k += 1;
        self.classify(at, now, seen, due, unfit, with);
        self.fit();
        if self.bad >= LOST_AFTER && self.k >= self.search_from {
            self.search();
        }
    }

    fn classify(&mut self, at: f64, now: Pending, seen: u32, due: u64, unfit: u32, with: u32) {
        if seen == 0 {
            if let Some(silence) = &mut self.silence {
                silence.due += due;
                if due > 0 {
                    silence.to = at + self.p / 2.0;
                }
                silence.errors.add(&now);
            } else if due > 0 {
                let (from, to) = (at - self.p / 2.0, at + self.p / 2.0);
                self.silence = Some(Silence { from, to, due, errors: now });
            } else {
                self.pending.add(&now);
            }
            return;
        }
        let fits = unfit == 0 || unfit * 2 < with;
        let mut resumed = false;
        if let Some(silence) = self.silence.take() {
            if silence.due >= HELD_AT_LEAST {
                self.pending.held_places += 1;
                self.pending.held_samples += (silence.to - silence.from) as u64;
                self.pending.held_at.get_or_insert(silence.from.max(0.0) as u64);
                resumed = true;
            } else {
                self.pending.add(&silence.errors);
            }
        }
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
        // the levels held over a silence change at its end wherever that falls: not an error
        if !resumed {
            self.pending.add(&now);
        }
    }

    fn commit(&mut self) {
        let pending = std::mem::take(&mut self.pending);
        if pending.held_places > 0 {
            self.held.places += pending.held_places;
            self.held.samples += pending.held_samples;
            let what =
                format!("no edge for {} samples where some were due (held levels)", pending.held_samples);
            self.event(pending.held_at.unwrap_or(0) as f64, &what);
        }
        for n in 0..32 {
            let input = &mut self.inputs[n];
            if input.first_bad.is_none()
                && let Some(at) = pending.first[n]
            {
                input.first_bad = Some(at);
                let what = if pending.wrong[n] > 0 { "a wrong value" } else { "an edge out of place" };
                self.event(at as f64, &format!("IN{n}: {what}"));
            }
            self.inputs[n].wrong += pending.wrong[n];
            self.inputs[n].misplaced += pending.misplaced[n];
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
        if off.abs() <= self.tolerance {
            return;
        }
        // what came between is the shift's doing, not the inputs'
        self.pending = Pending::default();
        self.silence = None;
        self.search_from = step + 16;
        if !self.confirmed {
            self.event(
                from,
                &format!("the pattern was found at step {step}, not where it was taken to start"),
            );
        } else {
            let samples = off.abs().round() as u64;
            let (kind, what) = if off < 0.0 {
                (&mut self.missing, "missing from the capture")
            } else {
                (&mut self.doubled, "doubled in the capture")
            };
            kind.places += 1;
            kind.samples += samples;
            self.event(from, &format!("about {samples} samples are {what}"));
        }
        self.k = step;
        self.anchor(step, self.time(step) + off);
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
        if let Some(silence) = self.silence.take() {
            if silence.due >= HELD_AT_LEAST {
                self.pending.held_places += 1;
                self.pending.held_samples += (silence.to - silence.from) as u64;
                self.pending.held_at.get_or_insert(silence.from.max(0.0) as u64);
            } else {
                self.pending.add(&silence.errors);
            }
        }
        self.commit();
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
        let counts = format!(
            "{} steps wrong, {} edges out of place, the first at {first:.6} s",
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
