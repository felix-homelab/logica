//! Robustness of the streaming decoders (`docs/development/testing.md`): random and corrupted
//! input never panics, output stays bounded, and the decode is the same however the input is
//! split into batches; valid traffic from the crate's own generators decodes back to what was
//! sent; malformed custom-protocol JSON is refused with a reason.
//!
//! Everything is deterministic: a case is a seed, drawn by a small PRNG written here. A failing
//! case prints its seed and the command that replays it.
//!
//! Environment:
//! - `LOGICA_FUZZ_ITERS`   cases per target and kind (default 12, small enough for CI)
//! - `LOGICA_FUZZ_SEED`    first seed (default 1); a case's seed is this plus its number
//! - `LOGICA_FUZZ_SECONDS` run every test for this long instead (a soak; ignores the iteration count)
//!
//! A multi-hour soak (release build, with the checks of a debug build kept on):
//! `CARGO_PROFILE_RELEASE_OVERFLOW_CHECKS=true CARGO_PROFILE_RELEASE_DEBUG_ASSERTIONS=true \
//!  LOGICA_FUZZ_SECONDS=14400 cargo test --release -p logica-protocols --test robustness -- --test-threads=4`

#![allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, clippy::cast_precision_loss)]

use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use logica_core::store::edges::{Edge, EdgeBatch};
use logica_core::{Level, Sample};
use logica_protocols::Registry;
use logica_protocols::protocol::Protocol;
use logica_protocols::stack::{Below, StackSetup, StackedDecoder};
use logica_protocols::stream::{BoundChannel, Collected, DecoderSetup, Output, StreamDecoder};
use logica_protocols::synth::*;
use logica_protocols::types::*;

// ------------------------------------------------------------------ PRNG and the run loop

/// SplitMix64: small, fast, good enough, and the same on every platform.
struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        let mut r = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0xD1B5_4A32_D192_ED03);
        r.next();
        r
    }
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    /// Uniform in `0..n` (`n > 0`).
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
    /// Uniform in `lo..=hi`.
    fn range(&mut self, lo: u64, hi: u64) -> u64 {
        lo + self.below(hi - lo + 1)
    }
    fn chance(&mut self, percent: u64) -> bool {
        self.below(100) < percent
    }
    fn unit(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }
    /// Log-uniform in `lo..=hi`: short and long gaps alike.
    fn log(&mut self, lo: f64, hi: f64) -> f64 {
        (lo.ln() + self.unit() * (hi.ln() - lo.ln())).exp()
    }
    fn pick<'a, T>(&mut self, list: &'a [T]) -> &'a T {
        &list[self.below(list.len() as u64) as usize]
    }
    fn bytes(&mut self, lo: usize, hi: usize) -> Vec<u8> {
        let n = self.range(lo as u64, hi as u64);
        (0..n).map(|_| self.next() as u8).collect()
    }
}

/// Writes past the test harness's output capture, so that a failure is visible at once, also
/// when the run is cut short.
fn say(text: &str) {
    use std::io::Write;
    let _ = writeln!(std::io::stderr(), "{text}");
}

fn env_u64(key: &str, default: u64) -> u64 {
    std::env::var(key).ok().and_then(|v| v.parse().ok()).unwrap_or(default)
}

use std::sync::atomic::{AtomicU64, Ordering};

/// What the cases of this test binary made the decoders produce (so that a run that decodes
/// nothing cannot pass for a robust one).
static FRAMES: AtomicU64 = AtomicU64::new(0);
static PROBLEMS: AtomicU64 = AtomicU64::new(0);
static PACKETS: AtomicU64 = AtomicU64::new(0);

/// Runs `case` for every seed of this run. A panic is reported with its seed and how to replay it.
fn soak(test: &str, case: impl Fn(&mut Rng)) {
    let first = env_u64("LOGICA_FUZZ_SEED", 1);
    let seconds = env_u64("LOGICA_FUZZ_SECONDS", 0);
    let iters = env_u64("LOGICA_FUZZ_ITERS", 12);
    let started = Instant::now();
    let mut n = 0;
    // a case that never ends is a failure too; say which and stop
    let limit = env_u64("LOGICA_FUZZ_CASE_SECONDS", 180);
    let current = Arc::new(AtomicU64::new(u64::MAX));
    let began = Arc::new(AtomicU64::new(0));
    let finished = Arc::new(std::sync::atomic::AtomicBool::new(false));
    {
        let (current, began, finished, test) =
            (current.clone(), began.clone(), finished.clone(), test.to_string());
        std::thread::spawn(move || {
            while !finished.load(Ordering::Relaxed) {
                std::thread::sleep(Duration::from_secs(1));
                let seed = current.load(Ordering::Relaxed);
                let since = began.load(Ordering::Relaxed);
                if seed != u64::MAX && started.elapsed().as_secs().saturating_sub(since) > limit {
                    say(&format!(
                        "\nFAILED {test} with seed {seed}: one case ran for more than {limit} s (a hang or a runaway loop). \
                         Replay: LOGICA_FUZZ_SEED={seed} LOGICA_FUZZ_ITERS=1 cargo test -p logica-protocols --test robustness -- --exact {test}\n"
                    ));
                    std::process::exit(101);
                }
            }
        });
    }
    loop {
        if seconds > 0 {
            if started.elapsed() >= Duration::from_secs(seconds) {
                break;
            }
        } else if n >= iters {
            break;
        }
        let seed = first + n;
        current.store(seed, Ordering::Relaxed);
        began.store(started.elapsed().as_secs(), Ordering::Relaxed);
        if let Err(e) = catch_unwind(AssertUnwindSafe(|| case(&mut Rng::new(seed)))) {
            let why = e
                .downcast_ref::<String>()
                .map(String::as_str)
                .or_else(|| e.downcast_ref::<&str>().copied())
                .unwrap_or("(no message)");
            // the case is over: the watchdog must not call the next, slower tests a hang
            current.store(u64::MAX, Ordering::Relaxed);
            say(&format!(
                "\nFAILED {test} with seed {seed}: {why}\nReplay: LOGICA_FUZZ_SEED={seed} LOGICA_FUZZ_ITERS=1 \
                 cargo test -p logica-protocols --test robustness -- --exact {test}\n"
            ));
            resume_unwind(e);
        }
        n += 1;
    }
    current.store(u64::MAX, Ordering::Relaxed);
    finished.store(true, Ordering::Relaxed);
    say(&format!(
        "{test}: {n} cases in {:.1} s (so far in this process: {} frames, {} packets, {} problems)",
        started.elapsed().as_secs_f64(),
        FRAMES.load(Ordering::Relaxed),
        PACKETS.load(Ordering::Relaxed),
        PROBLEMS.load(Ordering::Relaxed)
    ));
}

// ------------------------------------------------------------------ targets

/// A decoder under test: a protocol on channels, or a stacked one on the decoder below it.
#[derive(Clone, Copy)]
struct Target {
    id: &'static str,
    /// For a stacked decoder, the protocol below it (and `roles` are that protocol's).
    below: Option<&'static str>,
    roles: &'static [&'static str],
    /// A virtual analog source (`analog::source`), which emits points, not frames.
    source: bool,
}

const ALL: &[Target] = &[
    Target { id: "uart", below: None, roles: &["data"], source: false },
    Target { id: "i2c", below: None, roles: &["scl", "sda"], source: false },
    Target { id: "spi", below: None, roles: &["clk", "cs", "mosi", "miso"], source: false },
    Target { id: "pwm", below: None, roles: &["signal"], source: false },
    Target { id: "onewire", below: None, roles: &["data"], source: false },
    Target { id: "dht", below: None, roles: &["data"], source: false },
    Target { id: "ws2812", below: None, roles: &["data"], source: false },
    Target { id: "ir-nec", below: None, roles: &["data"], source: false },
    Target { id: "can", below: None, roles: &["rx"], source: false },
    Target { id: "i2s", below: None, roles: &["sck", "ws", "sd"], source: false },
    Target { id: "swd", below: None, roles: &["swclk", "swdio"], source: false },
    Target { id: "jtag", below: None, roles: &["tck", "tms", "tdi", "tdo"], source: false },
    Target { id: "dmx512", below: None, roles: &["data"], source: false },
    Target { id: "spi-flash", below: Some("spi"), roles: &["clk", "cs", "mosi", "miso"], source: false },
    Target { id: "i2c-eeprom", below: Some("i2c"), roles: &["scl", "sda"], source: false },
];

fn target(id: &str) -> Target {
    *ALL.iter().find(|t| t.id == id).unwrap()
}

fn registry() -> &'static Registry {
    static R: OnceLock<Registry> = OnceLock::new();
    R.get_or_init(logica_protocols::registry)
}

thread_local! {
    /// Bytes of text in the config of the custom protocol under test: the decoder repeats a
    /// person's own labels and messages back, so a text may be that much longer than usual.
    static CONFIG_TEXT: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// The custom protocol under test on this thread (target [`CUSTOM`]).
    static CUSTOM_PROTOCOL: std::cell::RefCell<Option<Arc<dyn Protocol>>> = const { std::cell::RefCell::new(None) };
}

/// The id of the target that stands for whatever custom protocol a test has set up.
const CUSTOM: &str = "custom-under-test";

fn protocol(id: &str) -> Arc<dyn Protocol> {
    if id == CUSTOM {
        return CUSTOM_PROTOCOL.with(|c| c.borrow().clone()).expect("a custom protocol is set up");
    }
    registry().get(id).unwrap_or_else(|| panic!("no protocol {id}")).clone()
}

/// Settings of a decoder: the target's own, and those of the decoder below it.
#[derive(Clone, Debug, Default)]
struct Config {
    own: Settings,
    below: Settings,
}

impl Config {
    fn own(own: Settings) -> Self {
        Config { own, below: Settings::new() }
    }
}

/// Random settings that the protocol's own description allows (every spec's range and options),
/// with numbers log-uniform so that extremes (a bit shorter than a sample) turn up.
fn random_settings(rng: &mut Rng, specs: &[SettingSpec]) -> Settings {
    let mut s = Settings::new();
    for spec in specs {
        if rng.chance(15) {
            continue; // leave it at its default
        }
        let v = match &spec.kind {
            SettingKind::Number { default, min, max, presets, .. } => {
                let lo = min.unwrap_or(*default - 1000.0);
                let hi = max.unwrap_or(*default + 1000.0);
                if !presets.is_empty() && rng.chance(50) {
                    SettingValue::Number(*rng.pick(presets))
                } else if lo > 0.0 {
                    SettingValue::Number(rng.log(lo, hi).round().clamp(lo, hi))
                } else {
                    SettingValue::Number(lo + (rng.unit() * (hi - lo)).round())
                }
            }
            SettingKind::Choice { options, .. } => SettingValue::Text(rng.pick(options).0.clone()),
            SettingKind::Boolean { .. } => SettingValue::Bool(rng.chance(50)),
        };
        s.insert(spec.key.clone(), v);
    }
    s
}

fn random_config(rng: &mut Rng, t: Target) -> Config {
    if t.source {
        let src = logica_protocols::analog::source(t.id).expect("a source of that id");
        return Config::own(random_settings(rng, src.settings()));
    }
    match t.below {
        None => Config::own(random_settings(rng, protocol(t.id).settings())),
        Some(b) => Config {
            own: random_settings(rng, protocol(t.id).settings()),
            below: random_settings(rng, protocol(b).settings()),
        },
    }
}

// ------------------------------------------------------------------ signals

/// The edges of every bound channel: strictly increasing per lane, all before `end`.
#[derive(Clone, Debug)]
struct Signal {
    rate: f64,
    /// The first sample of the decode; no edge is before it.
    start: Sample,
    initial: Vec<Level>,
    lanes: Vec<Vec<Sample>>,
    end: Sample,
}

impl Signal {
    fn from_lanes(rate: f64, lanes: Vec<Lane>, tail: f64) -> Signal {
        let last = lanes.iter().filter_map(|l| l.edges.last()).max().map_or(0, |&e| e + 1);
        Signal {
            rate,
            start: 0,
            initial: lanes.iter().map(|l| l.initial).collect(),
            end: last + (tail * rate).round() as u64,
            lanes: lanes.into_iter().map(|l| l.edges).collect(),
        }
    }

    fn edge_count(&self) -> usize {
        self.lanes.iter().map(Vec::len).sum()
    }

    /// Sorts every lane and removes edges that cancel (two toggles at one sample), keeps all
    /// before `end`; what a lane would be if it had been drawn this way.
    fn normalise(&mut self) {
        for lane in &mut self.lanes {
            lane.sort_unstable();
            let mut out: Vec<Sample> = Vec::with_capacity(lane.len());
            for &e in lane.iter() {
                if out.last() == Some(&e) {
                    out.pop();
                } else {
                    out.push(e);
                }
            }
            *lane = out;
        }
        let last = self.lanes.iter().filter_map(|l| l.last()).max().map_or(0, |&e| e + 1);
        self.end = self.end.max(last);
    }

    /// Moves the signal later in the capture, up to `max_base` samples (at most about 2^62: sample
    /// numbers are 64-bit, and a decoder adds two of them): a capture that has been running a long
    /// time (the decode may start long before its first edge).
    fn relocate(&mut self, rng: &mut Rng, max_base: u64) {
        let room = u64::MAX - self.end - 1;
        let base = *rng.pick(&[
            0,
            1,
            (1 << 32) - 50,
            1 << 32,
            5_000_000_000,
            1 << 40,
            1 << 53,
            (1 << 53) + 1,
            1 << 61,
            (1 << 62) - 3_000_000_000,
        ]);
        let base = base.min(max_base).min(room);
        for l in &mut self.lanes {
            for e in l.iter_mut() {
                *e += base;
            }
        }
        self.end += base;
        let back = base.saturating_sub(rng.below(1000));
        self.start = *rng.pick(&[0, base, back]);
    }

    /// A random sample inside the signal.
    fn within(&self, rng: &mut Rng) -> Sample {
        self.start + rng.below((self.end - self.start).max(1))
    }

    /// Every edge in time order, then slot (the order the engine merges them in).
    fn merged(&self) -> Vec<Edge> {
        let mut all: Vec<Edge> = Vec::with_capacity(self.edge_count());
        for (slot, lane) in self.lanes.iter().enumerate() {
            let mut level = self.initial[slot];
            for &sample in lane {
                level = !level;
                all.push(Edge { sample, slot: slot as u8, level });
            }
        }
        all.sort_by_key(|e| (e.sample, e.slot));
        all
    }
}

/// Edges of `n` unrelated lines: sparse, glitchy and clock-like lines, long and short, and
/// sometimes nothing at all.
fn noise(rng: &mut Rng, lanes: usize, rate: f64) -> Signal {
    let mut sig = Signal {
        rate,
        start: 0,
        initial: (0..lanes).map(|_| Level::from(rng.chance(50))).collect(),
        lanes: Vec::new(),
        end: 0,
    };
    let scale = *rng.pick(&[3.0, 30.0, 300.0, 3000.0, 30000.0]);
    for _ in 0..lanes {
        let count = if rng.chance(8) { 0 } else { rng.range(1, 400) };
        let mode = rng.below(4);
        let first_lane: Option<Vec<Sample>> = sig.lanes.first().cloned().filter(|_| rng.chance(25));
        let period = rng.log(2.0, scale * 4.0);
        let mut t = rng.below(period as u64 + 1);
        let mut lane = Vec::new();
        for _ in 0..count {
            lane.push(t);
            let gap = match mode {
                0 => rng.log(1.0, scale * 20.0) as u64,
                1 => rng.range(1, 4),
                2 => (period / 2.0 + rng.unit() * 2.0 - 1.0).max(1.0) as u64,
                _ => {
                    if rng.chance(80) {
                        (period * (0.5 + rng.unit())).max(1.0) as u64
                    } else {
                        rng.range(1, 3)
                    }
                }
            };
            t += gap.max(1);
        }
        // every now and then a line that changes together with the first one
        sig.lanes.push(first_lane.unwrap_or(lane));
    }
    sig.end = sig.lanes.iter().filter_map(|l| l.last()).max().map_or(0, |&e| e + 1) + rng.below(5000);
    if rng.chance(5) {
        sig.end = rng.below(10);
        for l in &mut sig.lanes {
            l.retain(|&e| e < sig.end);
        }
    }
    sig.normalise();
    sig
}

/// What a bad wire, a bad probe or a half-finished capture does to a signal.
fn corrupt(rng: &mut Rng, sig: &mut Signal) {
    let n = sig.lanes.len();
    for _ in 0..rng.range(1, 3) {
        let lane = rng.below(n as u64) as usize;
        let len = sig.lanes[lane].len();
        match rng.below(7) {
            // drop edges (flips what follows)
            0 if len > 0 => {
                for _ in 0..rng.range(1, 3) {
                    let at = rng.below(sig.lanes[lane].len().max(1) as u64) as usize;
                    if at < sig.lanes[lane].len() {
                        sig.lanes[lane].remove(at);
                    }
                }
            }
            // a glitch pair
            1 => {
                let at = sig.within(rng);
                sig.lanes[lane].push(at);
                sig.lanes[lane].push(at + rng.range(1, 3));
            }
            // one stray edge
            2 => {
                let at = sig.within(rng);
                sig.lanes[lane].push(at);
            }
            // jitter
            3 => {
                let j = rng.range(1, 6) as i64;
                let p = rng.range(5, 60);
                for e in &mut sig.lanes[lane] {
                    if rng.chance(p) {
                        let d = rng.range(0, 2 * j as u64) as i64 - j;
                        *e = e.saturating_add_signed(d);
                    }
                }
            }
            // jitter every lane
            4 => {
                let j = rng.range(1, 3) as i64;
                for l in &mut sig.lanes {
                    for e in l.iter_mut() {
                        let d = rng.range(0, 2 * j as u64) as i64 - j;
                        *e = e.saturating_add_signed(d);
                    }
                }
            }
            // truncate mid-frame, every lane
            5 => {
                let cut = sig.within(rng);
                for l in &mut sig.lanes {
                    l.retain(|&e| e < cut);
                }
                sig.end = if rng.chance(50) { cut } else { cut + rng.below(2000) };
            }
            // start in the other level
            _ => {
                sig.initial[lane] = !sig.initial[lane];
            }
        }
    }
    sig.normalise();
}

// ------------------------------------------------------------------ decoding in pieces

struct Wired {
    base: Box<dyn StreamDecoder>,
    upper: Box<dyn StackedDecoder>,
}

impl Wired {
    fn hand_on(&mut self) {
        let o = self.base.drain();
        self.upper.push(&o.frames, &o.packets);
    }
}

impl StreamDecoder for Wired {
    fn push(&mut self, batch: &EdgeBatch) {
        self.base.push(batch);
        self.hand_on();
    }
    fn finish(&mut self, end: Sample) {
        self.base.finish(end);
        self.hand_on();
        self.upper.finish(end);
    }
    fn drain(&mut self) -> Output {
        self.upper.drain()
    }
    fn snapshot(&self) -> serde_json::Value {
        serde_json::json!({ "base": self.base.snapshot(), "upper": self.upper.snapshot() })
    }
}

/// A decoder of `t` for `sig`, or restored from `snapshot`.
fn make(
    t: Target,
    cfg: &Config,
    sig: &Signal,
    snapshot: Option<serde_json::Value>,
) -> Result<Box<dyn StreamDecoder>, String> {
    let channels: Vec<BoundChannel> = t
        .roles
        .iter()
        .enumerate()
        .map(|(i, r)| BoundChannel { role: (*r).into(), channel: i as u32, name: format!("CH{i}") })
        .collect();
    let setup = |p: &dyn Protocol, given: &Settings| DecoderSetup {
        sample_rate_hz: sig.rate,
        start: sig.start,
        start_levels: sig.initial.clone(),
        channels: channels.clone(),
        settings: SettingSpec::with_defaults(p.settings(), given),
    };
    if t.source {
        let src = logica_protocols::analog::source(t.id).expect("a source of that id");
        let setup = DecoderSetup {
            sample_rate_hz: sig.rate,
            start: sig.start,
            start_levels: sig.initial.clone(),
            channels: channels.clone(),
            settings: SettingSpec::with_defaults(src.settings(), &cfg.own),
        };
        return src.create(&setup, snapshot);
    }
    match t.below {
        None => {
            let p = protocol(t.id);
            p.decoder(&setup(p.as_ref(), &cfg.own), snapshot)
        }
        Some(b) => {
            let (below, upper) = (protocol(b), protocol(t.id));
            let base = setup(below.as_ref(), &cfg.below);
            let stack = StackSetup {
                sample_rate_hz: sig.rate,
                below: Below {
                    protocol: b.into(),
                    settings: base.settings.clone(),
                    roles: t.roles.iter().map(|r| (*r).to_string()).collect(),
                },
                settings: SettingSpec::with_defaults(upper.settings(), &cfg.own),
            };
            let (bs, us) = match snapshot {
                Some(mut v) => (Some(v["base"].take()), Some(v["upper"].take())),
                None => (None, None),
            };
            Ok(Box::new(Wired { base: below.decoder(&base, bs)?, upper: upper.stacked(&stack, us)? }))
        }
    }
}

/// Where the batches of one decode end (strictly increasing, at most `sig.end`).
#[derive(Clone, Debug)]
struct Plan {
    name: &'static str,
    cuts: Vec<Sample>,
    snapshots: bool,
}

/// Single-sample batches are worth their cost on short signals only.
const DENSE_LIMIT: Sample = 30_000;

fn plans(rng: &mut Rng, sig: &Signal) -> Vec<Plan> {
    let end = sig.end;
    let merged = sig.merged();
    let mut list = Vec::new();
    // every batch ends just after an edge, and just before one
    list.push(Plan {
        name: "per edge (end after)",
        cuts: dedup(merged.iter().map(|e| e.sample + 1)),
        snapshots: false,
    });
    list.push(Plan {
        name: "per edge (end at)",
        cuts: dedup(merged.iter().map(|e| e.sample)),
        snapshots: false,
    });
    // random cuts, few and many
    for (name, k) in [("random, few", rng.range(1, 6)), ("random, many", rng.range(10, 300))] {
        let cuts = dedup((0..k).map(|_| near(rng, sig, &merged)));
        list.push(Plan { name, cuts, snapshots: false });
    }
    // batches of 1..=3 samples (the live capture's smallest steps)
    let first = merged.first().map_or(sig.start, |e| e.sample).saturating_sub(4).max(sig.start);
    let mut t = first;
    let mut cuts = Vec::new();
    while t < end && t - first < DENSE_LIMIT {
        t += rng.range(1, 3);
        cuts.push(t.min(end));
    }
    list.push(Plan { name: "dense", cuts: dedup(cuts.into_iter()), snapshots: false });
    // a snapshot and restore between batches
    let cuts = dedup((0..rng.range(1, 80)).map(|_| near(rng, sig, &merged)));
    list.push(Plan { name: "random with snapshots", cuts, snapshots: true });
    let cuts = dedup(merged.iter().map(|e| e.sample + 1));
    list.push(Plan { name: "per edge with snapshots", cuts, snapshots: true });
    list
}

/// A place to end a batch: anywhere in the signal, or close to an edge.
fn near(rng: &mut Rng, sig: &Signal, merged: &[Edge]) -> Sample {
    if merged.is_empty() || rng.chance(40) {
        return sig.start + rng.below((sig.end - sig.start).saturating_add(1).max(1));
    }
    let e = merged[rng.below(merged.len() as u64) as usize].sample;
    e.saturating_add_signed(rng.range(0, 6) as i64 - 3).clamp(sig.start, sig.end)
}

fn dedup(it: impl Iterator<Item = Sample>) -> Vec<Sample> {
    let mut v: Vec<Sample> = it.collect();
    v.sort_unstable();
    v.dedup();
    v
}

/// What a decode produced, and how large its state got.
struct Decoded {
    result: DecodeResult,
    /// Largest snapshot seen after any batch, in bytes (only measured when `measure`).
    max_snapshot: usize,
    /// The snapshot of a decoder that has seen nothing: its settings and, for a custom protocol,
    /// its definition.
    baseline: usize,
}

/// Decodes `sig` with batches ending at `plan.cuts`, then the rest in a last batch, then `finish`.
fn decode(t: Target, cfg: &Config, sig: &Signal, plan: &Plan, measure: bool) -> Result<Decoded, String> {
    let mut dec = make(t, cfg, sig, None)?;
    let mut col = Collected::default();
    let merged = sig.merged();
    let mut next = 0;
    let mut max_snapshot = 0;
    let baseline = if measure { dec.snapshot().to_string().len() } else { 0 };
    let mut cuts = plan.cuts.clone();
    cuts.retain(|&c| c <= sig.end && c >= sig.start);
    if cuts.last() != Some(&sig.end) {
        cuts.push(sig.end);
    }
    for &cut in &cuts {
        let from = next;
        while next < merged.len() && merged[next].sample < cut {
            next += 1;
        }
        let batch = EdgeBatch { edges: merged[from..next].to_vec(), end: cut };
        dec.push(&batch);
        col.take(dec.drain());
        if plan.snapshots || measure {
            let snap = dec.snapshot();
            if measure {
                max_snapshot = max_snapshot.max(snap.to_string().len());
            }
            if plan.snapshots {
                dec = make(t, cfg, sig, Some(snap))?;
            }
        }
    }
    dec.finish(sig.end);
    col.take(dec.drain());
    Ok(Decoded { result: col.result, max_snapshot, baseline })
}

/// The first place two decodes differ, for the failure message.
fn difference(a: &DecodeResult, b: &DecodeResult) -> String {
    if let Some(i) = (0..a.frames.len().min(b.frames.len())).find(|&i| a.frames[i] != b.frames[i]) {
        return format!("frame {i}: {:?} against {:?}", a.frames[i], b.frames[i]);
    }
    if a.frames.len() != b.frames.len() {
        let (long, which) = if a.frames.len() > b.frames.len() { (a, "first") } else { (b, "second") };
        let at = a.frames.len().min(b.frames.len());
        return format!(
            "{} frames against {}; the {which} has more, starting {:?}",
            a.frames.len(),
            b.frames.len(),
            long.frames[at]
        );
    }
    if let Some(i) = (0..a.packets.len().min(b.packets.len())).find(|&i| a.packets[i] != b.packets[i]) {
        return format!("packet {i}: {:?} against {:?}", a.packets[i], b.packets[i]);
    }
    if a.packets.len() != b.packets.len() {
        return format!("{} packets against {}", a.packets.len(), b.packets.len());
    }
    format!("notes {:?} against {:?}; points {} against {}", a.notes, b.notes, a.points.len(), b.points.len())
}

/// Same input, any split: the decode must not change; and whatever it is, it must stay small.
fn check_batching(t: Target, cfg: &Config, sig: &Signal, rng: &mut Rng, what: &str) {
    let whole = Plan { name: "whole", cuts: vec![sig.end], snapshots: false };
    let reference = match decode(t, cfg, sig, &whole, true) {
        Ok(d) => d,
        Err(_) => return, // refusing the setup with a message is fine; it must do so every time
    };
    check_bounds(t, sig, &reference, what);
    FRAMES.fetch_add(reference.result.frames.len() as u64, Ordering::Relaxed);
    PACKETS.fetch_add(reference.result.packets.len() as u64, Ordering::Relaxed);
    PROBLEMS.fetch_add(reference.result.problem_counts.values().sum::<u64>(), Ordering::Relaxed);
    // a decoder whose definition is large (a hostile custom protocol) is snapshotted a few times only
    let heavy = reference.baseline > 100_000;
    // a decoder holds the sample rate in its state, and a state with no number in it (NaN, infinity)
    // cannot be written as JSON: a rate that no capture file can have is not asked to survive that
    let storable = sig.rate.is_finite() && sig.rate > 0.0;
    for mut plan in plans(rng, sig).into_iter().filter(|p| storable || !p.snapshots) {
        if heavy && plan.snapshots {
            plan.cuts.truncate(3);
        }
        let got = decode(t, cfg, sig, &plan, !heavy).expect("the same setup is accepted again");
        if got.result != reference.result {
            panic!(
                "{} ({what}) decodes differently with batches \"{}\" ({} batches{}): {}\nsettings {cfg:?}\nedges {:?}, start levels {:?}, end {}",
                t.id,
                plan.name,
                plan.cuts.len(),
                if plan.snapshots { ", with snapshots" } else { "" },
                difference(&reference.result, &got.result),
                sig.lanes.iter().map(|l| l.len()).collect::<Vec<_>>(),
                sig.initial,
                sig.end
            );
        }
        if !heavy {
            check_bounds(t, sig, &got, what);
        }
    }
}

/// Output follows input: nothing may be made out of nothing, and state does not outgrow the edges.
fn check_bounds(t: Target, sig: &Signal, d: &Decoded, what: &str) {
    let edges = sig.edge_count() as u64;
    let r = &d.result;
    let frame_cap = 200 + 40 * edges + 2 * sig.end.min(1000);
    assert!(
        (r.frames.len() as u64) <= frame_cap,
        "{} ({what}): {} frames from {edges} edges",
        t.id,
        r.frames.len()
    );
    assert!((r.packets.len() as u64) <= frame_cap, "{} ({what}): {} packets", t.id, r.packets.len());
    assert!((r.notes.len() as u64) <= frame_cap, "{} ({what}): {} notes", t.id, r.notes.len());
    if t.source {
        // a point for an edge, or for a clock tick, a period or a settled word: never more than the edges
        assert!(
            (r.points.len() as u64) <= frame_cap,
            "{} ({what}): {} points from {edges} edges",
            t.id,
            r.points.len()
        );
        let sane = sig.rate.is_finite() && sig.rate > 0.0;
        for p in &r.points {
            assert!(
                !sane || p.x.is_none_or(f64::is_finite),
                "{} ({what}): a point that is not finite: {p:?}",
                t.id
            );
        }
    } else {
        assert!(r.points.is_empty(), "{} ({what}): a protocol decoder made analog points", t.id);
    }
    // beyond 2^52 samples a sample number no longer fits a float exactly, and the timing the
    // decoders work out in floats can be off by a few samples
    let exact = sig.end < 1 << 52;
    let limit = 4096 + CONFIG_TEXT.with(|c| c.get());
    let text = |s: &str| assert!(s.len() < limit, "{} ({what}): a text of {} bytes", t.id, s.len());
    for f in &r.frames {
        text(&f.label);
        f.detail.iter().for_each(|d| text(d));
        assert!(!exact || f.start <= f.end, "{} ({what}): a frame ends before it starts: {f:?}", t.id);
        for p in &f.problems {
            text(&p.message);
            assert!(!p.message.is_empty(), "{} ({what}): a problem without a reason: {f:?}", t.id);
        }
        assert!(
            f.value.is_none_or(f64::is_finite),
            "{} ({what}): a frame value that is not finite: {f:?}",
            t.id
        );
    }
    for p in &r.packets {
        text(&p.title);
        assert!(!exact || p.start <= p.end, "{} ({what}): a packet ends before it starts: {p:?}", t.id);
    }
    // the state: at most what the edges themselves take, plus the packet being built
    let cap = d.baseline + 100_000 + 600 * (edges as usize) + 50 * r.frames.len();
    assert!(
        d.max_snapshot <= cap,
        "{} ({what}): a snapshot of {} bytes for {edges} edges",
        t.id,
        d.max_snapshot
    );
}

// ------------------------------------------------------------------ random and corrupted input

fn fuzz_noise(id: &str, name: &str) {
    fuzz_noise_of(target(id), name);
}

fn fuzz_noise_of(t: Target, name: &str) {
    soak(name, |rng| {
        // mostly real sample rates; now and then one a damaged file could carry
        let rate = if rng.chance(8) {
            *rng.pick(&[0.0, 1e-9, 0.5, 1.0, 1e12, 1e18, f64::INFINITY, f64::NAN])
        } else {
            *rng.pick(&[1e3, 1e5, 1e6, 8e6, 100e6, 1e9])
        };
        let mut sig = noise(rng, t.roles.len(), rate);
        let far = if rng.chance(30) { 1 << 62 } else { 0 };
        sig.relocate(rng, far);
        let cfg = random_config(rng, t);
        check_batching(t, &cfg, &sig, rng, "random edges");
    });
}

macro_rules! per_target {
    ($($test:ident => $id:literal),* $(,)?) => {
        mod noise {
            use super::*;
            $( #[test] fn $test() { fuzz_noise($id, concat!("noise::", stringify!($test))); } )*
        }
        mod corrupted {
            use super::*;
            $( #[test] fn $test() { fuzz_corrupted($id, concat!("corrupted::", stringify!($test))); } )*
        }
        mod round_trip {
            use super::*;
            $( #[test] fn $test() { fuzz_round_trip($id, concat!("round_trip::", stringify!($test))); } )*
        }
    };
}

per_target! {
    uart => "uart", i2c => "i2c", spi => "spi", pwm => "pwm", onewire => "onewire", dht => "dht",
    ws2812 => "ws2812", ir_nec => "ir-nec", can => "can", i2s => "i2s", swd => "swd", jtag => "jtag",
    dmx512 => "dmx512", spi_flash => "spi-flash", i2c_eeprom => "i2c-eeprom",
}

fn fuzz_corrupted(id: &str, name: &str) {
    let t = target(id);
    soak(name, |rng| {
        let mut v = valid(rng, id);
        corrupt(rng, &mut v.signal);
        let far = if rng.chance(30) { 1 << 62 } else { 0 };
        v.signal.relocate(rng, far);
        // the settings that fit the traffic, sometimes wrong ones
        let cfg = if rng.chance(25) { random_config(rng, t) } else { v.config.clone() };
        check_batching(t, &cfg, &v.signal, rng, "corrupted traffic");
    });
}

fn fuzz_round_trip(id: &str, name: &str) {
    let t = target(id);
    soak(name, |rng| {
        let mut v = valid(rng, id);
        // a capture that has run for a while (up to 2^40 samples): same traffic, same decode
        v.signal.relocate(rng, 1 << 40);
        let sig = &v.signal;
        check_batching(t, &v.config, sig, rng, "valid traffic");
        let whole = Plan { name: "whole", cuts: vec![sig.end], snapshots: false };
        let got = decode(t, &v.config, sig, &whole, false).expect("valid traffic is accepted").result;
        if let Err(why) = (v.expect)(&got) {
            let frames: Vec<String> = got.frames.iter().take(40).map(|f| f.label.clone()).collect();
            panic!(
                "{id}: {why}\nsettings {:?} / {:?}\nfirst labels {frames:?}\npackets {:?}\nproblems {:?}",
                v.config.own,
                v.config.below,
                got.packets.iter().take(6).collect::<Vec<_>>(),
                got.problem_counts
            );
        }
    });
}

// ------------------------------------------------------------------ valid traffic

type Expect = Box<dyn Fn(&DecodeResult) -> Result<(), String>>;

/// Generated traffic, the settings that decode it, and what the decode must say.
struct Valid {
    signal: Signal,
    config: Config,
    expect: Expect,
}

fn s(pairs: &[(&str, SettingValue)]) -> Settings {
    settings(pairs)
}

fn valid(rng: &mut Rng, id: &str) -> Valid {
    match id {
        "uart" => valid_uart(rng, false),
        "dmx512" => valid_uart(rng, true),
        _ => valid_other(rng, id),
    }
}

/// The bytes of every packet's first stream, joined.
fn bytes_of(r: &DecodeResult) -> Vec<u8> {
    r.packets.iter().flat_map(|p| p.streams.iter().flat_map(|s| s.bytes.iter().copied())).collect()
}

/// Every stream of every packet: its label and bytes.
fn streams(r: &DecodeResult) -> Vec<(String, Vec<u8>)> {
    r.packets.iter().flat_map(|p| p.streams.iter().map(|s| (s.label.clone(), s.bytes.clone()))).collect()
}

fn same<T: PartialEq + std::fmt::Debug>(what: &str, got: T, want: T) -> Result<(), String> {
    if got == want { Ok(()) } else { Err(format!("{what}: decoded {got:?}, sent {want:?}")) }
}

fn clean(r: &DecodeResult) -> Result<(), String> {
    if r.problem_counts.is_empty() {
        Ok(())
    } else {
        Err(format!("problems on clean traffic: {:?}", r.problem_counts))
    }
}

fn valid_uart(rng: &mut Rng, dmx: bool) -> Valid {
    let baud = if dmx {
        250_000.0
    } else {
        *rng.pick(&[300.0, 1200.0, 9600.0, 19200.0, 115_200.0, 460_800.0, 1_000_000.0, 3_000_000.0])
    };
    let over = rng.range(6, 40) as f64 + rng.unit();
    let rate = (baud * over).round();
    let data_bits = if dmx { 8 } else { rng.range(5, 8) as u32 };
    let parity = if dmx { "none" } else { *rng.pick(&["none", "even", "odd"]) };
    let stop = if dmx { 2 } else { rng.range(1, 2) as u32 };
    let msb = !dmx && rng.chance(40);
    let invert = !dmx && rng.chance(30);
    let gap = rng.range(0, 3) as f64;
    let mask = ((1u16 << data_bits) - 1) as u8;
    let payload: Vec<u8> = rng.bytes(1, 24).iter().map(|b| b & mask).collect();
    // an MSB-first line sends the bits of the byte backwards
    let wire: Vec<u8> =
        payload.iter().map(|&b| if msb { (b.reverse_bits() >> (8 - data_bits)) & mask } else { b }).collect();
    let mut lane = Lane::new(rate, if invert { Level::Low } else { Level::High });
    let mut t = rng.range(2, 20) as f64 / baud;
    let opts = UartOptions { baud, data_bits, parity, stop_bits: stop, invert, gap_bits: gap };
    if dmx {
        lane.set(t, 0u8);
        lane.set(t + 100e-6, 1u8);
        t += 112e-6;
    }
    let t = uart_send(&mut lane, t, &wire, opts);
    let signal = Signal::from_lanes(rate, vec![lane], 12.0 / baud);
    let own = if dmx {
        s(&[])
    } else {
        s(&[
            ("baud", baud.into()),
            ("dataBits", data_bits.to_string().into()),
            ("parity", parity.into()),
            ("stopBits", stop.to_string().into()),
            ("bitOrder", (if msb { "msb" } else { "lsb" }).into()),
            ("invert", invert.into()),
        ])
    };
    let _ = t;
    Valid {
        signal,
        config: Config::own(own),
        expect: Box::new(move |r| {
            if dmx {
                // the break is a frame with a problem; nothing else may have one
                if let Some(f) =
                    r.frames.iter().find(|f| f.kind != FrameKind::Break && !f.problems.is_empty())
                {
                    return Err(format!("a problem on clean traffic: {f:?}"));
                }
            } else {
                clean(r)?;
            }
            same("bytes", bytes_of(r), payload.clone())
        }),
    }
}

fn valid_other(rng: &mut Rng, id: &str) -> Valid {
    match id {
        "i2c" => valid_i2c(rng),
        "spi" => valid_spi(rng),
        "pwm" => valid_pwm(rng),
        "onewire" | "dht" | "ws2812" | "ir-nec" => valid_pulse(rng, id),
        "can" => valid_can(rng),
        "i2s" => valid_i2s(rng),
        "swd" => valid_swd(rng),
        "jtag" => valid_jtag(rng),
        "spi-flash" => valid_flash(rng),
        "i2c-eeprom" => valid_eeprom(rng),
        _ => panic!("no generator for {id}"),
    }
}

fn valid_i2c(rng: &mut Rng) -> Valid {
    let hz = *rng.pick(&[10e3, 100e3, 400e3, 1e6]);
    let rate = (hz * rng.range(16, 60) as f64).round();
    let (mut scl, mut sda) = (Lane::high(rate), Lane::high(rate));
    let mut t = 10.0 / hz;
    let mut sent = Vec::new();
    for _ in 0..rng.range(1, 4) {
        let transfers: Vec<I2cTransfer> = (0..rng.range(1, 3))
            .map(|_| I2cTransfer {
                address: rng.range(0x08, 0x77) as u8,
                read: rng.chance(50),
                data: rng.bytes(1, 6),
                nack: false,
            })
            .collect();
        t = i2c_transaction(&mut scl, &mut sda, t, hz, &transfers) + rng.range(6, 30) as f64 / hz;
        // one packet a transaction; transfers to the same address and direction share a stream
        let mut packet: Vec<(String, Vec<u8>)> = Vec::new();
        for x in transfers {
            let label = format!("{} 0x{:02X}", if x.read { "Read from" } else { "Write to" }, x.address);
            match packet.iter_mut().find(|(l, _)| *l == label) {
                Some((_, bytes)) => bytes.extend(x.data),
                None => packet.push((label, x.data)),
            }
        }
        sent.push(packet);
    }
    let signal = Signal::from_lanes(rate, vec![scl, sda], 6.0 / hz);
    Valid {
        signal,
        config: Config::own(s(&[])),
        expect: Box::new(move |r| {
            clean(r)?;
            let got: Vec<Vec<(String, Vec<u8>)>> = r
                .packets
                .iter()
                .map(|p| p.streams.iter().map(|s| (s.label.clone(), s.bytes.clone())).collect())
                .collect();
            same("transactions", got, sent.clone())
        }),
    }
}

fn valid_spi(rng: &mut Rng) -> Valid {
    let hz = *rng.pick(&[100e3, 1e6, 4e6, 10e6]);
    let rate = (hz * rng.range(8, 40) as f64).round();
    let mode = rng.range(0, 3) as u8;
    let msb = rng.chance(60);
    let active_high = rng.chance(25);
    let (mut clk, mut cs, mut mosi, mut miso) = (
        Lane::new(rate, if mode >= 2 { Level::High } else { Level::Low }),
        Lane::high(rate),
        Lane::low(rate),
        Lane::low(rate),
    );
    let mut t = 4.0 / hz;
    let mut sent = Vec::new();
    for _ in 0..rng.range(1, 4) {
        let n = rng.range(1, 8) as usize;
        let (out, inp) = (rng.bytes(n, n), rng.bytes(n, n));
        t = spi_frame(
            &mut clk,
            Some(&mut cs),
            Some(&mut mosi),
            Some(&mut miso),
            t,
            hz,
            mode,
            &out,
            &inp,
            msb,
        ) + rng.range(4, 20) as f64 / hz;
        sent.push(("MOSI".to_string(), out));
        sent.push(("MISO".to_string(), inp));
    }
    if active_high {
        cs.initial = !cs.initial;
    }
    let signal = Signal::from_lanes(rate, vec![clk, cs, mosi, miso], 4.0 / hz);
    let own = s(&[
        ("mode", mode.to_string().into()),
        ("bitOrder", (if msb { "msb" } else { "lsb" }).into()),
        ("csPolarity", (if active_high { "high" } else { "low" }).into()),
    ]);
    Valid {
        signal,
        config: Config::own(own),
        expect: Box::new(move |r| {
            clean(r)?;
            same("frames", streams(r), sent.clone())
        }),
    }
}

fn valid_pwm(rng: &mut Rng) -> Valid {
    let hz = rng.log(10.0, 100e3).round();
    let rate = (hz * rng.range(40, 400) as f64).round();
    let mut lane = Lane::low(rate);
    let duty = rng.range(5, 95) as f64 / 100.0;
    let periods = rng.range(4, 30) as f64;
    pwm_signal(&mut lane, 3.0 / rate, periods / hz, hz, duty);
    let signal = Signal::from_lanes(rate, vec![lane], 1.0 / hz);
    let tol = 3.0 * hz / rate + 0.005;
    Valid {
        signal,
        config: Config::own(s(&[])),
        expect: Box::new(move |r| {
            let duties: Vec<f64> =
                r.frames.iter().filter(|f| f.kind == FrameKind::Cycle).filter_map(|f| f.value).collect();
            if (duties.len() as f64) < periods - 3.0 {
                return Err(format!("{} cycles measured, {periods} sent", duties.len()));
            }
            match duties.iter().find(|d| (**d - duty).abs() > tol) {
                Some(d) => Err(format!("duty {d} measured, {duty} sent (tolerance {tol})")),
                None => Ok(()),
            }
        }),
    }
}

fn pulse_config(id: &str) -> logica_protocols::pulsecode::PulseCodeConfig {
    match logica_protocols::custom::built_in_config(id) {
        Some(logica_protocols::custom::CustomConfig::PulseCode(c)) => c,
        _ => panic!("no pulse-code config {id}"),
    }
}

fn valid_pulse(rng: &mut Rng, id: &str) -> Valid {
    let cfg = pulse_config(id);
    let rate = match id {
        "ws2812" => 20e6,
        "onewire" => 2e6,
        _ => 1e6,
    };
    let msb = rng.chance(50);
    let mut lane = Lane::new(rate, cfg.idle.level());
    let mut t = rng.range(5, 50) as f64 * 1e-6;
    let mut sent = Vec::new();
    for _ in 0..rng.range(1, 3) {
        let bytes = match id {
            "ir-nec" => {
                let (a, c) = (rng.next() as u8, rng.next() as u8);
                vec![a, a ^ 0xff, c, c ^ 0xff]
            }
            "dht" => {
                let mut b = rng.bytes(4, 4);
                b.push(b.iter().fold(0u8, |x, &y| x.wrapping_add(y)));
                b
            }
            "ws2812" => rng.bytes(3, 12),
            _ => rng.bytes(1, 10),
        };
        t = pulse_code_send(&mut lane, t, &cfg, 0, &bits_of(&bytes, msb)) + rng.range(100, 400) as f64 * 1e-6;
        sent.push(bytes);
    }
    let signal = Signal::from_lanes(rate, vec![lane], 1e-3);
    let own = s(&[
        ("bitOrder", (if msb { "msb" } else { "lsb" }).into()),
        ("tolerance", (rng.range(0, 3) as f64 * 10.0).into()),
    ]);
    Valid {
        signal,
        config: Config::own(own),
        expect: Box::new(move |r| {
            clean(r)?;
            let got: Vec<Vec<u8>> =
                r.packets.iter().map(|p| p.streams.iter().flat_map(|s| s.bytes.clone()).collect()).collect();
            same("frames", got, sent.clone())
        }),
    }
}

fn valid_can(rng: &mut Rng) -> Valid {
    let bitrate = *rng.pick(&[20e3, 125e3, 250e3, 500e3, 1e6]);
    let rate = (bitrate * rng.range(10, 30) as f64).round();
    let mut lane = Lane::high(rate);
    let mut t = 20.0 / bitrate;
    let mut sent = Vec::new();
    for _ in 0..rng.range(1, 3) {
        let ext = rng.chance(40);
        let id = if ext { rng.below(1 << 29) as u32 } else { rng.below(0x800) as u32 };
        let data = rng.bytes(0, 8);
        t = can_frame(&mut lane, t, bitrate, id, &data, ext) + 12.0 / bitrate;
        sent.push((if ext { format!("ID 0x{id:08X}") } else { format!("ID 0x{id:03X}") }, data));
    }
    let signal = Signal::from_lanes(rate, vec![lane], 12.0 / bitrate);
    let own = s(&[("bitrate", bitrate.into()), ("samplePoint", (rng.range(60, 85) as f64).into())]);
    Valid {
        signal,
        config: Config::own(own),
        expect: Box::new(move |r| {
            clean(r)?;
            let got: Vec<(String, Vec<u8>)> = r
                .packets
                .iter()
                .map(|p| (p.title.clone(), p.streams.iter().flat_map(|s| s.bytes.clone()).collect()))
                .collect();
            same("frames", got, sent.clone())
        }),
    }
}

fn valid_i2s(rng: &mut Rng) -> Valid {
    let bclk = *rng.pick(&[1.536e6, 3.072e6, 2.8224e6]);
    let rate = (bclk * rng.range(6, 20) as f64).round();
    let slot = *rng.pick(&[16u32, 24, 32]);
    let word = rng.range(8, u64::from(slot)) as u32;
    let half = 1i64 << (word - 1);
    let samples: Vec<(i64, i64)> = (0..rng.range(2, 12))
        .map(|_| (rng.below(2 * half as u64) as i64 - half, rng.below(2 * half as u64) as i64 - half))
        .collect();
    let (mut sck, mut ws, mut sd) = (Lane::low(rate), Lane::low(rate), Lane::low(rate));
    i2s_stream(&mut sck, &mut ws, &mut sd, 2.0 / bclk, bclk, slot, &samples, word);
    let signal = Signal::from_lanes(rate, vec![sck, ws, sd], 4.0 / bclk);
    let own = s(&[("wordBits", word.into())]);
    // the first word has no word-select change before it, and is skipped
    let want: Vec<f64> = samples.iter().flat_map(|&(l, r)| [l as f64, r as f64]).skip(1).collect();
    Valid {
        signal,
        config: Config::own(own),
        expect: Box::new(move |r| {
            clean(r)?;
            let got: Vec<f64> =
                r.frames.iter().filter(|f| f.kind == FrameKind::Sample).filter_map(|f| f.value).collect();
            if got.len() + 2 < want.len() || got.len() > want.len() {
                return Err(format!("{} samples decoded, {} sent after the first", got.len(), want.len()));
            }
            same("samples", got.clone(), want[..got.len()].to_vec())
        }),
    }
}

fn valid_swd(rng: &mut Rng) -> Valid {
    let hz = *rng.pick(&[100e3, 1e6, 4e6]);
    let rate = (hz * rng.range(8, 30) as f64).round();
    let (mut clk, mut io) = (Lane::low(rate), Lane::low(rate));
    let mut t = swd_line_reset(&mut clk, &mut io, 4.0 / hz, hz, 56);
    let mut ops = Vec::new();
    for _ in 0..rng.range(1, 6) {
        let op = SwdOp {
            ap: rng.chance(40),
            read: rng.chance(50),
            reg: (rng.below(4) * 4) as u8,
            data: rng.next() as u32,
            ack: *rng.pick(&[1, 1, 1, 2, 4]),
        };
        t = swd_transfer(&mut clk, &mut io, t, hz, op) + rng.range(0, 8) as f64 / hz;
        ops.push(op);
        if rng.chance(15) {
            t = swd_line_reset(&mut clk, &mut io, t, hz, 50 + rng.range(0, 10) as u32);
        }
    }
    let signal = Signal::from_lanes(rate, vec![clk, io], 4.0 / hz);
    Valid {
        signal,
        config: Config::own(s(&[])),
        expect: Box::new(move |r| {
            clean(r)?;
            let acks: Vec<&str> = r
                .frames
                .iter()
                .filter(|f| matches!(f.kind, FrameKind::Ack | FrameKind::Nack))
                .map(|f| f.label.as_str())
                .collect();
            let want: Vec<&str> = ops
                .iter()
                .map(|o| match o.ack {
                    1 => "OK",
                    2 => "WAIT",
                    _ => "FAULT",
                })
                .collect();
            same("acknowledges", acks, want)?;
            let data: Vec<f64> =
                r.frames.iter().filter(|f| f.kind == FrameKind::Data).filter_map(|f| f.value).collect();
            let want: Vec<f64> = ops.iter().filter(|o| o.ack == 1).map(|o| f64::from(o.data)).collect();
            same("data words", data, want)
        }),
    }
}

fn valid_jtag(rng: &mut Rng) -> Valid {
    let hz = *rng.pick(&[100e3, 1e6, 4e6]);
    let rate = (hz * rng.range(8, 30) as f64).round();
    let (mut tck, mut tms, mut tdi, mut tdo) =
        (Lane::low(rate), Lane::high(rate), Lane::low(rate), Lane::high(rate));
    let step = |tms| JtagStep { tms, tdi: None, tdo: None };
    let mut t = jtag_clock(
        &mut tck,
        &mut tms,
        &mut tdi,
        None,
        4.0 / hz,
        hz,
        &[step(1), step(1), step(1), step(1), step(1), step(0)],
    );
    let mut sent = Vec::new();
    for _ in 0..rng.range(1, 4) {
        let ir = rng.chance(40);
        let n = rng.range(2, 40) as usize;
        let bits_in: Vec<u8> = (0..n).map(|_| rng.below(2) as u8).collect();
        let bits_out: Vec<u8> = (0..n).map(|_| rng.below(2) as u8).collect();
        t = jtag_clock(
            &mut tck,
            &mut tms,
            &mut tdi,
            Some(&mut tdo),
            t,
            hz,
            &jtag_shift(ir, &bits_in, &bits_out),
        ) + rng.range(0, 6) as f64 / hz;
        let pack = |bits: &[u8]| -> Vec<u8> {
            bits.chunks(8).map(|c| c.iter().enumerate().fold(0u8, |a, (i, &b)| a | (b << i))).collect()
        };
        sent.push((
            format!("Shift {} ({n} bits)", if ir { "IR" } else { "DR" }),
            pack(&bits_in),
            pack(&bits_out),
        ));
    }
    let signal = Signal::from_lanes(rate, vec![tck, tms, tdi, tdo], 4.0 / hz);
    Valid {
        signal,
        config: Config::own(s(&[])),
        expect: Box::new(move |r| {
            clean(r)?;
            let got: Vec<(String, Vec<u8>, Vec<u8>)> = r
                .packets
                .iter()
                .map(|p| {
                    let get = |l: &str| p.stream(l).map(|s| s.bytes.clone()).unwrap_or_default();
                    (p.title.clone(), get("TDI"), get("TDO"))
                })
                .collect();
            same("shifts", got, sent.clone())
        }),
    }
}

/// SPI frames of a flash on CLK, CS, MOSI, MISO (mode 0, MSB first).
fn spi_traffic(rng: &mut Rng, frames: &[(Vec<u8>, Vec<u8>)]) -> Signal {
    let hz = *rng.pick(&[1e6, 4e6]);
    let rate = hz * 8.0;
    let (mut clk, mut cs, mut mosi, mut miso) =
        (Lane::low(rate), Lane::high(rate), Lane::low(rate), Lane::low(rate));
    let mut t = 4.0 / hz;
    for (out, inp) in frames {
        t = spi_frame(&mut clk, Some(&mut cs), Some(&mut mosi), Some(&mut miso), t, hz, 0, out, inp, true)
            + 8.0 / hz;
    }
    Signal::from_lanes(rate, vec![clk, cs, mosi, miso], 4.0 / hz)
}

fn valid_flash(rng: &mut Rng) -> Valid {
    let mut frames = Vec::new();
    let mut titles = Vec::new();
    let plural = |n: usize| if n == 1 { "byte" } else { "bytes" };
    for _ in 0..rng.range(1, 5) {
        let n = rng.range(1, 6) as usize;
        let addr = rng.below(1 << 24) as u32;
        let a = [(addr >> 16) as u8, (addr >> 8) as u8, addr as u8];
        let (frame, title) = match rng.below(6) {
            0 => (
                (vec![0x9f, 0, 0, 0], vec![0, 0xef, 0x40, 0x18]),
                "Read JEDEC ID: EF 40 18 (Winbond, 128 Mbit)".to_string(),
            ),
            1 => ((vec![0x06], vec![0]), "Write enable".to_string()),
            2 => (
                (vec![0x05, 0], vec![0, 0x02]),
                "Read status register 1: 0x02 (ready, write enabled)".to_string(),
            ),
            3 => (
                ([vec![0x03], a.to_vec(), vec![0; n]].concat(), vec![0; 4 + n]),
                format!("Read data: {n} {} from 0x{addr:06X}", plural(n)),
            ),
            4 => {
                let d = rng.bytes(1, 8);
                let title = format!("Page program: {} {} to 0x{addr:06X}", d.len(), plural(d.len()));
                (([vec![0x02], a.to_vec(), d.clone()].concat(), vec![0; 4 + d.len()]), title)
            }
            _ => (
                ([vec![0x20], a.to_vec()].concat(), vec![0; 4]),
                format!("Sector erase (4 KB) at 0x{addr:06X}"),
            ),
        };
        frames.push(frame);
        titles.push(title);
    }
    let signal = spi_traffic(rng, &frames);
    Valid {
        signal,
        config: Config::own(s(&[])),
        expect: Box::new(move |r| {
            let got: Vec<String> = r.packets.iter().map(|p| p.title.clone()).collect();
            same("commands", got, titles.clone())
        }),
    }
}

fn valid_eeprom(rng: &mut Rng) -> Valid {
    let hz = *rng.pick(&[100e3, 400e3]);
    let rate = hz * 20.0;
    let (mut scl, mut sda) = (Lane::high(rate), Lane::high(rate));
    let mut t = 10.0 / hz;
    let address = rng.range(0x50, 0x57) as u8;
    // the address the next read continues at, once a write has set it
    let mut pointer: Option<u32> = None;
    let mut titles = Vec::new();
    let plural = |n: usize| if n == 1 { "byte" } else { "bytes" };
    for _ in 0..rng.range(1, 5) {
        let w = |data: Vec<u8>| I2cTransfer { address, read: false, data, nack: false };
        let r = |data: Vec<u8>| I2cTransfer { address, read: true, data, nack: false };
        let at = rng.bytes(2, 2);
        let a = u32::from(at[0]) << 8 | u32::from(at[1]);
        let transfers = match rng.below(3) {
            0 => {
                let d = rng.bytes(1, 8);
                titles.push(format!("Write {} {} to 0x{a:04X}", d.len(), plural(d.len())));
                pointer = Some((a + d.len() as u32) & 0xffff);
                vec![w([at, d].concat())]
            }
            1 => {
                let n = rng.range(1, 6) as usize;
                titles.push(format!("Read {n} {} from 0x{a:04X}", plural(n)));
                pointer = Some((a + n as u32) & 0xffff);
                vec![w(at), r(rng.bytes(n, n))]
            }
            _ => {
                let n = rng.range(1, 6) as usize;
                titles.push(match pointer {
                    Some(p) => format!("Read {n} {} from 0x{p:04X}", plural(n)),
                    None => format!("Read {n} {} (address not known)", plural(n)),
                });
                pointer = pointer.map(|p| (p + n as u32) & 0xffff);
                vec![r(rng.bytes(n, n))]
            }
        };
        t = i2c_transaction(&mut scl, &mut sda, t, hz, &transfers) + 8.0 / hz;
    }
    let signal = Signal::from_lanes(rate, vec![scl, sda], 6.0 / hz);
    let config = Config { own: s(&[("memory", "24c32".into())]), below: Settings::new() };
    Valid {
        signal,
        config,
        expect: Box::new(move |r| {
            let got: Vec<String> = r.packets.iter().map(|p| p.title.clone()).collect();
            same("transactions", got, titles.clone())
        }),
    }
}

// ------------------------------------------------------------------ custom protocols (JSON)

use logica_protocols::custom::{self, CustomConfig};
use logica_protocols::protocol::Origin;
use serde_json::{Value, json};

/// Validates and compiles a config the way the engine does; `Err` carries what the person is told.
fn load(v: &Value) -> Result<Arc<dyn Protocol>, Vec<String>> {
    static IDS: OnceLock<Vec<String>> = OnceLock::new();
    let ids = IDS.get_or_init(|| registry().all().iter().map(|p| p.id().to_string()).collect());
    let ids: Vec<&str> = ids.iter().map(String::as_str).collect();
    let cfg = custom::validate(v, &ids)?;
    let lookup = |id: &str| registry().get(id).cloned();
    custom::compile(cfg, &lookup, Origin::Custom).map_err(|e| vec![e])
}

/// A refusal must say what is wrong: every message is a sentence of its own, and a problem with
/// a part of the config names the part.
fn assert_reasoned(what: &str, errors: &[String]) {
    assert!(!errors.is_empty(), "{what}: refused without a reason");
    for e in errors {
        assert!(e.trim().len() > 8, "{what}: a reason that says nothing: {e:?}");
        assert!(e.len() < 4000, "{what}: a reason of {} bytes", e.len());
        assert!(e.ends_with('.') || e.ends_with(')'), "{what}: a reason that is not a sentence: {e:?}");
        assert!(!e.contains("panicked"), "{what}: {e}");
    }
}

fn built_in_json(id: &str) -> Value {
    serde_json::from_str(custom::BUILT_IN_JSON.iter().find(|(k, _)| *k == id).unwrap().1).unwrap()
}

fn template() -> Value {
    serde_json::from_str(custom::TEMPLATE_JSON).unwrap()
}

/// Decodes noise with a custom protocol in every batching: whatever the config says, it neither
/// panics nor depends on the batches. `None` when the protocol has no decoder.
fn exercise(rng: &mut Rng, p: &Arc<dyn Protocol>, what: &str) -> Option<()> {
    if !p.has_decoder() {
        return None;
    }
    let roles: &'static [&'static str] =
        match p.roles().iter().map(|r| r.key.as_str()).collect::<Vec<_>>().as_slice() {
            ["data"] => &["data"],
            ["scl", "sda"] => &["scl", "sda"],
            ["clk", "cs", "mosi", "miso"] => &["clk", "cs", "mosi", "miso"],
            ["signal"] => &["signal"],
            ["rx"] => &["rx"],
            ["sck", "ws", "sd"] => &["sck", "ws", "sd"],
            ["swclk", "swdio"] => &["swclk", "swdio"],
            ["tck", "tms", "tdi", "tdo"] => &["tck", "tms", "tdi", "tdo"],
            _ => return None,
        };
    CUSTOM_PROTOCOL.with(|c| *c.borrow_mut() = Some(p.clone()));
    let t = Target { id: CUSTOM, below: None, roles, source: false };
    let rate = *rng.pick(&[1e5, 1e6, 8e6, 100e6]);
    let sig = noise(rng, roles.len(), rate);
    let cfg = random_config(rng, t);
    check_batching(t, &cfg, &sig, rng, what);
    Some(())
}

/// [`exercise`], and the frames the config describes.
fn exercise_all(rng: &mut Rng, p: &Arc<dyn Protocol>, v: &Value, what: &str) {
    fn text_in(v: &Value) -> usize {
        match v {
            Value::String(s) => s.len(),
            Value::Array(a) => a.iter().map(text_in).sum(),
            Value::Object(o) => o.iter().map(|(k, v)| k.len() + text_in(v)).sum(),
            _ => 0,
        }
    }
    CONFIG_TEXT.with(|c| c.set(text_in(v)));
    if exercise(rng, p, what).is_some()
        && let Ok(CustomConfig::PulseCode(cfg)) = custom::validate(v, &[])
    {
        traffic_of_config(rng, &cfg, p);
    }
}

#[test]
fn hostile_json_is_refused_with_a_reason() {
    let mut cases: Vec<(String, Value)> = Vec::new();
    let mut add = |name: &str, v: Value| cases.push((name.to_string(), v));
    let tpl = template();
    let with = |path: &[&str], v: Value| -> Value {
        let mut doc = template();
        let mut at = &mut doc;
        for k in &path[..path.len() - 1] {
            at = if let Ok(i) = k.parse::<usize>() { &mut at[i] } else { &mut at[*k] };
        }
        let last = path[path.len() - 1];
        if let Ok(i) = last.parse::<usize>() {
            at[i] = v
        } else {
            at[last] = v
        }
        doc
    };
    // not even a config
    for (name, v) in [
        ("null", Value::Null),
        ("number", json!(1)),
        ("text", json!("x")),
        ("list", json!([])),
        ("empty object", json!({})),
        ("unknown family", json!({ "family": "analog" })),
        ("family of the wrong type", json!({ "family": 7 })),
        ("family a list", json!({ "family": ["pulse-code"] })),
    ] {
        add(name, v);
    }
    // zero, negative, absurd and contradictory numbers
    let seg = |lo: Value, hi: Value| json!({ "level": "low", "minUs": lo, "maxUs": hi });
    add("negative minUs", with(&["frames", "0", "preamble", "0", "minUs"], json!(-1)));
    add("minUs above maxUs", with(&["frames", "0", "preamble"], json!([seg(json!(10), json!(5))])));
    add("minUs as text", with(&["frames", "0", "preamble"], json!([seg(json!("9"), json!(10))])));
    add("maxUs null", with(&["frames", "0", "preamble"], json!([seg(json!(1), Value::Null)])));
    add("a segment that is a number", with(&["frames", "0", "preamble"], json!([5])));
    add(
        "zero-width bit ranges",
        with(
            &["frames", "0", "bit"],
            json!({ "first": "low", "encoding": "first", "zero": [0, 0], "one": [0, 0], "other": [0, 0] }),
        ),
    );
    add("bit ranges of one number", with(&["frames", "0", "bit", "zero"], json!([20])));
    add("bit ranges of three numbers", with(&["frames", "0", "bit", "zero"], json!([1, 2, 3])));
    add("reversed bit range", with(&["frames", "0", "bit", "one"], json!([80, 60])));
    add("negative bit range", with(&["frames", "0", "bit", "one"], json!([-80, 60])));
    add("bits.min above bits.max", with(&["frames", "0", "bits"], json!({ "min": 20, "max": 4 })));
    add("bits.max zero", with(&["frames", "0", "bits"], json!({ "min": 0, "max": 0 })));
    add("bits.max negative", with(&["frames", "0", "bits"], json!({ "min": 0, "max": -3 })));
    add("bits.max a huge number", with(&["frames", "0", "bits"], json!({ "min": 0, "max": 1e300 })));
    add("bits.min a huge number", with(&["frames", "0", "bits"], json!({ "min": 1e300, "max": 1e300 })));
    add("a bit definition without bits", with(&["frames", "0", "bits"], Value::Null));
    add("an empty frame", with(&["frames"], json!([{ "name": "x", "preamble": [] }])));
    add("no frames", with(&["frames"], json!([])));
    add("frames an object", with(&["frames"], json!({})));
    add("word size zero", with(&["wordBits"], json!(0)));
    add("word size huge", with(&["wordBits"], json!(4294967296u64)));
    add("word size 70", with(&["wordBits"], json!(70)));
    add("word size 64", with(&["wordBits"], json!(64)));
    add("a field of 70 bits", with(&["fields"], json!([{ "name": "a", "bits": 70 }])));
    add("a field of 64 bits", with(&["fields"], json!([{ "name": "a", "bits": 64 }])));
    add(
        "a field of 65 bits signed",
        with(&["fields"], json!([{ "name": "a", "bits": 65, "signed": "twos" }])),
    );
    add("word size fractional", with(&["wordBits"], json!(0.5)));
    add("idle time negative", with(&["minIdleUs"], json!(-5)));
    add("idle time huge", with(&["minIdleUs"], json!(1e308)));
    add("fields of zero bits", with(&["fields"], json!([{ "name": "a", "bits": 0 }])));
    add("a field of a million bits", with(&["fields"], json!([{ "name": "a", "bits": 1_000_000 }])));
    add("a field of 2^40 bits", with(&["fields"], json!([{ "name": "a", "bits": 1u64 << 40 }])));
    add("a field with scale text", with(&["fields"], json!([{ "name": "a", "bits": 8, "scale": "x" }])));
    add(
        "a field with a strange sign",
        with(&["fields"], json!([{ "name": "a", "bits": 8, "signed": "ones" }])),
    );
    add(
        "checks that point nowhere",
        with(&["checks"], json!([{ "kind": "sum8", "bytes": [99999999], "equals": 4294967296u64 }])),
    );
    add(
        "checks with negative positions",
        with(&["checks"], json!([{ "kind": "sum8", "bytes": [-1], "equals": -2 }])),
    );
    add("an inverse check on itself", with(&["checks"], json!([{ "kind": "inverse", "a": 0, "b": 0 }])));
    add("a check of an unknown kind", with(&["checks"], json!([{ "kind": "crc32" }])));
    add(
        "byte labels with bad keys",
        with(&["byteLabels"], json!({ "zz": "x", "": "y", "1234567890123456789012": "z" })),
    );
    add("label positions huge", with(&["labelPositions"], json!([18446744073709551615u64])));
    add("label positions negative", with(&["labelPositions"], json!([-1])));
    // text
    add("id with spaces", with(&["id"], json!("my sensor")));
    add("id in capitals", with(&["id"], json!("MySensor")));
    add("id of a built-in protocol", with(&["id"], json!("uart")));
    add("id a million characters long", with(&["id"], json!("a".repeat(1_000_000))));
    add("id with control characters", with(&["id"], json!("a\u{0}b\n")));
    add("id of whitespace", with(&["id"], json!("   ")));
    add("name empty", with(&["name"], json!("")));
    add("info missing", with(&["info"], Value::Null));
    add("info of text", with(&["info"], json!("hello")));
    add("info.what a number", with(&["info", "what"], json!(5)));
    add("symptoms not a list", with(&["info", "symptoms"], json!(7)));
    add("symptoms of numbers", with(&["info", "symptoms"], json!([1, 2])));
    add("symptoms with missing parts", with(&["info", "symptoms"], json!([{ "symptom": "a" }])));
    // sizes
    add(
        "a hundred thousand frames",
        with(
            &["frames"],
            json!(
                (0..100_000)
                    .map(|i| json!({ "name": format!("f{i}"), "preamble": [seg(json!(1), json!(2))] }))
                    .collect::<Vec<_>>()
            ),
        ),
    );
    add(
        "a hundred thousand segments",
        with(
            &["frames", "0", "preamble"],
            json!((0..100_000).map(|_| seg(json!(1), json!(2))).collect::<Vec<_>>()),
        ),
    );
    add(
        "a hundred thousand fields",
        with(
            &["fields"],
            json!((0..100_000).map(|i| json!({ "name": format!("f{i}"), "bits": 8 })).collect::<Vec<_>>()),
        ),
    );
    // presets
    let preset = |base: Value, settings: Value| json!({ "family": "preset", "id": "mine", "name": "Mine", "base": base, "settings": settings, "info": tpl["info"].clone() });
    add("preset of an unknown base", preset(json!("nothing"), json!({})));
    add("preset without settings", preset(json!("uart"), Value::Null));
    add("preset with settings as a list", preset(json!("uart"), json!([1])));
    add("preset with an empty base", preset(json!(""), json!({})));
    add("preset with base a number", preset(json!(7), json!({})));
    add("preset on itself", preset(json!("mine"), json!({})));
    add("preset on a stacked protocol", preset(json!("spi-flash"), json!({})));
    add("preset on an alias", preset(json!("uart-inverted"), json!({})));
    add("preset with match of numbers", {
        let mut p = preset(json!("uart"), json!({ "baud": 9600 }));
        p["match"] = json!([1, 2]);
        p
    });
    // the engine takes JSON text from files and from agents: its limits
    let deep_text = format!("{}{}", "[".repeat(100_000), "]".repeat(100_000));
    let nested = custom::parse(&deep_text, &[]).expect_err("100,000 levels of nesting are refused");
    assert_reasoned("deeply nested text", &nested);
    assert!(nested[0].contains("not valid JSON"), "{nested:?}");
    let deep_object = format!("{}1{}", "{\"a\":".repeat(100_000), "}".repeat(100_000));
    assert_reasoned("deeply nested objects", &custom::parse(&deep_object, &[]).unwrap_err());
    // nesting that parses (the parser allows 128 levels) inside every field that takes a value
    let mut deep = json!(1);
    for _ in 0..120 {
        deep = json!([deep]);
    }
    for key in [
        "id",
        "name",
        "idle",
        "bitOrder",
        "frames",
        "fields",
        "checks",
        "info",
        "wordBits",
        "minIdleUs",
        "byteLabels",
    ] {
        add(&format!("120 levels in {key}"), with(&[key], deep.clone()));
    }
    // a huge text is fine for the parser and must be refused or kept without trouble
    for (name, v) in &cases {
        let started = Instant::now();
        let result = catch_unwind(AssertUnwindSafe(|| load(v)));
        let result = result.unwrap_or_else(|_| panic!("{name}: the config panicked the loader"));
        if let Err(errors) = result {
            assert_reasoned(name, &errors);
        }
        if started.elapsed() > Duration::from_secs(2) {
            eprintln!("slow load: {name}: {:.1} s", started.elapsed().as_secs_f64());
        }
    }
    // each case that was refused is refused with the text of at least one real problem; and what
    // is accepted must work as a decoder
    let mut accepted = 0;
    for (name, v) in &cases {
        let started = Instant::now();
        if std::env::var("LOGICA_FUZZ_VERBOSE").is_ok() {
            eprintln!("case: {name}");
        }
        if let Ok(p) = load(v) {
            accepted += 1;
            if std::env::var("LOGICA_FUZZ_VERBOSE").is_ok() {
                eprintln!("accepted: {name}");
            }
            let mut rng = Rng::new(accepted);
            exercise_all(&mut rng, &p, v, name);
        }
        if started.elapsed() > Duration::from_secs(2) {
            eprintln!("slow: {name}: {:.1} s", started.elapsed().as_secs_f64());
        }
    }
    eprintln!("hostile_json: {} cases, {accepted} accepted", cases.len());
}

#[test]
fn deep_and_huge_json_values_do_not_break_the_loader() {
    // values built in memory can nest deeper than text can: the loader looks at fixed places only
    let mut deep = json!(1);
    for _ in 0..2000 {
        deep = json!([deep]);
    }
    let mut doc = template();
    doc["info"]["what"] = deep.clone();
    assert_reasoned("deep value in info.what", &load(&doc).err().expect("refused"));
    let mut doc = template();
    doc["unknownKey"] = deep;
    // an unknown key is ignored, however it is shaped (the config is read by name)
    let _ = load(&doc);
    let mut doc = template();
    doc["info"]["what"] = json!("x".repeat(10_000_000));
    let p = load(&doc).expect("a long text is just text");
    assert_eq!(p.info().what.len(), 10_000_000);
}

#[test]
fn text_that_is_not_json_is_refused_with_the_place() {
    for text in [
        "",
        " ",
        "{",
        "}",
        "{\"a\":}",
        "{\"a\":1,}",
        "[1,",
        "nul",
        "\u{feff}{}",
        "{\"a\":1} x",
        "{'a':1}",
        "\0",
        "{\"id\":\"\\ud800\"}",
    ] {
        let e = custom::parse(text, &[]).expect_err(text);
        assert_reasoned(&format!("{text:?}"), &e);
    }
}

#[test]
fn the_shipped_configs_stay_valid_and_decode_noise_every_way() {
    for id in ["onewire", "dht", "ws2812", "ir-nec", "dmx512"] {
        let mut v = built_in_json(id);
        v["id"] = json!(format!("my-{id}"));
        let p = load(&v).unwrap_or_else(|e| panic!("{id}: {e:?}"));
        soak(&format!("shipped_{id}"), |rng| {
            exercise(rng, &p, "a shipped config under another id");
        });
    }
}

// ------------------------------------------------------------------ mutated configs

/// A JSON value of a kind a config does not expect, or an extreme one.
fn odd_value(rng: &mut Rng) -> Value {
    match rng.below(24) {
        0 => Value::Null,
        1 => json!(true),
        2 => json!(false),
        3 => json!(0),
        4 => json!(-1),
        5 => json!(1),
        6 => json!(0.5),
        7 => json!(1e308),
        8 => json!(-1e308),
        9 => json!(4294967296u64),
        10 => json!(18446744073709551615u64),
        11 => json!(9007199254740993i64),
        12 => json!(1e-300),
        13 => json!(""),
        14 => json!("x"),
        15 => json!(*rng.pick(&[
            "high",
            "low",
            "msb",
            "lsb",
            "first",
            "second",
            "pulse-code",
            "preset",
            "uart",
            "twos",
            "sign-magnitude",
            "sum8",
            "inverse"
        ])),
        16 => json!([]),
        17 => json!({}),
        18 => json!([0, 0]),
        19 => json!([5, 1]),
        20 => json!([[]]),
        21 => json!(
            (0..rng.range(1, 300))
                .map(|_| json!({ "level": "low", "minUs": rng.range(0, 50), "maxUs": rng.range(50, 100) }))
                .collect::<Vec<_>>()
        ),
        22 => json!("é☃".repeat(rng.range(1, 2000) as usize)),
        _ => json!(rng.range(0, 200)),
    }
}

/// Changes one place of `v`: replaces, removes, duplicates or swaps a part.
fn mutate(rng: &mut Rng, v: &mut Value) {
    let go_on = rng.chance(75);
    match v {
        Value::Object(o) if !o.is_empty() => {
            let keys: Vec<String> = o.keys().cloned().collect();
            let key = rng.pick(&keys).clone();
            if go_on && matches!(o[&key], Value::Object(_) | Value::Array(_)) {
                return mutate(rng, o.get_mut(&key).unwrap());
            }
            match rng.below(5) {
                0 => {
                    o.remove(&key);
                }
                1 => {
                    let new = odd_value(rng);
                    o.insert(key, new);
                }
                2 => {
                    let copy = o[&key].clone();
                    o.insert(format!("{key}2"), copy);
                }
                3 => {
                    // another key's value
                    let other = rng.pick(&keys).clone();
                    let copy = o[&other].clone();
                    o.insert(key, copy);
                }
                _ => {
                    let new = odd_value(rng);
                    o.insert(format!("extra{}", rng.below(5)), new);
                }
            }
        }
        Value::Array(a) if !a.is_empty() => {
            let i = rng.below(a.len() as u64) as usize;
            if go_on && matches!(a[i], Value::Object(_) | Value::Array(_)) {
                return mutate(rng, &mut a[i]);
            }
            match rng.below(4) {
                0 => {
                    a.remove(i);
                }
                1 => a[i] = odd_value(rng),
                2 => {
                    let copy = a[i].clone();
                    for _ in 0..rng.range(1, 50) {
                        a.push(copy.clone());
                    }
                }
                _ => {
                    let j = rng.below(a.len() as u64) as usize;
                    a.swap(i, j);
                }
            }
        }
        other => *other = odd_value(rng),
    }
}

/// Configs that are close to valid: every built-in one and the template with a few changes.
#[test]
fn mutated_configs_are_refused_with_a_reason_or_work() {
    let docs: Vec<Value> = ["onewire", "dht", "ws2812", "ir-nec", "dmx512"]
        .iter()
        .map(|id| built_in_json(id))
        .chain([template()])
        .collect();
    let accepted = std::sync::atomic::AtomicU64::new(0);
    let refused = std::sync::atomic::AtomicU64::new(0);
    soak("mutated_configs", |rng| {
        let mut v = rng.pick(&docs).clone();
        v["id"] = json!("mutant");
        for _ in 0..rng.range(1, 4) {
            mutate(rng, &mut v);
        }
        match load(&v) {
            Err(errors) => {
                refused.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                assert_reasoned("a mutated config", &errors);
            }
            Ok(p) => {
                accepted.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                // accepted configs are usable: they decode noise and the traffic they describe
                exercise_all(rng, &p, &v, "a mutated config");
            }
        }
    });
    eprintln!(
        "mutated_configs: {} accepted, {} refused",
        accepted.load(std::sync::atomic::Ordering::Relaxed),
        refused.load(std::sync::atomic::Ordering::Relaxed)
    );
}

/// A config that repeats a check says each problem once, not once per copy (seed 358211314 of
/// `mutated_configs` made a text of 4227 bytes this way).
#[test]
fn a_repeated_check_reports_its_problem_once() {
    let mut doc = built_in_json("ir-nec");
    let checks = doc["checks"].as_array().expect("ir-nec has checks").clone();
    doc["checks"] = json!((0..100).flat_map(|_| checks.clone()).collect::<Vec<_>>());
    doc["id"] = json!("repeated");
    let p = load(&doc).expect("a repeated check is valid");
    let Ok(CustomConfig::PulseCode(cfg)) = custom::validate(&doc, &[]) else { panic!("a pulse-code config") };
    // random bits break the inverse checks; every frame's text must stay short
    for seed in 0..8 {
        traffic_of_config(&mut Rng::new(seed), &cfg, &p);
    }
}

/// Frames the config describes, with random bits, corrupted, decoded in every batching.
fn traffic_of_config(
    rng: &mut Rng,
    cfg: &logica_protocols::pulsecode::PulseCodeConfig,
    p: &Arc<dyn Protocol>,
) {
    let rate = 1e6;
    let mut lane = Lane::new(rate, cfg.idle.level());
    let mut t = 20e-6;
    let frames = cfg.frames.len();
    for _ in 0..rng.range(1, 3) {
        let frame = rng.below(frames as u64) as usize;
        // as many bits as the frame wants, or any number (up to a few words of 64 bits)
        let wanted = cfg.frames[frame].bits.map(|b| b.min.clamp(0.0, 400.0) as u64);
        let n = match wanted {
            Some(n) if rng.chance(70) => n,
            _ => rng.range(0, 300),
        };
        let bits: Vec<u8> = (0..n).map(|_| rng.below(2) as u8).collect();
        // the generator walks the config's own timings; a config with absurd ones is skipped
        let sent = catch_unwind(AssertUnwindSafe(|| {
            let mut l = lane.clone();
            let end = pulse_code_send(&mut l, t, cfg, frame, &bits);
            (l, end)
        }));
        let Ok((l, end)) = sent else { return };
        if !end.is_finite() || end > 10.0 {
            return;
        }
        lane = l;
        t = end + 200e-6;
    }
    let mut sig = Signal::from_lanes(rate, vec![lane], 1e-3);
    if rng.chance(60) {
        corrupt(rng, &mut sig);
    }
    CUSTOM_PROTOCOL.with(|c| *c.borrow_mut() = Some(p.clone()));
    let tgt = Target { id: CUSTOM, below: None, roles: &["data"], source: false };
    let cfg = random_config(rng, tgt);
    check_batching(tgt, &cfg, &sig, rng, "traffic of a mutated config");
}

#[test]
fn words_and_fields_wider_than_64_bits_are_refused_or_decode() {
    for (name, patch) in [
        ("a 70-bit word", json!({ "wordBits": 70 })),
        ("a 64-bit word", json!({ "wordBits": 64 })),
        ("a 65-bit word", json!({ "wordBits": 65 })),
        ("a 70-bit field", json!({ "fields": [{ "name": "a", "bits": 70 }, { "name": "b", "bits": 70 }] })),
        ("a 65-bit signed field", json!({ "fields": [{ "name": "a", "bits": 65, "signed": "twos" }] })),
        ("a field of 4 billion bits", json!({ "fields": [{ "name": "a", "bits": 4_000_000_000u64 }] })),
        ("a field of 2^31 bits", json!({ "fields": [{ "name": "a", "bits": 2_147_483_648u64 }] })),
    ] {
        let mut doc = template();
        doc["frames"][0]["bits"] = json!({ "min": 140, "max": 140 });
        for (k, v) in patch.as_object().unwrap() {
            doc[k] = v.clone();
        }
        let Ok(p) = load(&doc) else { continue };
        let cfg = match custom::validate(&doc, &[]) {
            Ok(CustomConfig::PulseCode(c)) => c,
            _ => unreachable!(),
        };
        let mut rng = Rng::new(1);
        for _ in 0..5 {
            catch_unwind(AssertUnwindSafe(|| traffic_of_config(&mut rng, &cfg, &p))).unwrap_or_else(|e| {
                eprintln!("{name}: the decoder panicked");
                resume_unwind(e)
            });
        }
    }
}

// ------------------------------------------------------------------ regressions

/// Runs `f` on its own thread; a decoder that never comes back ends the whole test run at once
/// (it would otherwise fill the memory while the test waits).
fn within<T: Send + 'static>(seconds: u64, what: &str, f: impl FnOnce() -> T + Send + 'static) -> T {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(f());
    });
    match rx.recv_timeout(Duration::from_secs(seconds)) {
        Ok(v) => v,
        Err(_) => {
            say(&format!("FAILED: {what} did not finish in {seconds} s"));
            std::process::exit(1);
        }
    }
}

/// Decodes `lanes` (edges, initial levels) with `id`, in one batch.
fn decode_edges(
    id: &'static str,
    rate: f64,
    own: Settings,
    initial: Vec<Level>,
    lanes: Vec<Vec<Sample>>,
) -> DecodeResult {
    let end = lanes.iter().filter_map(|l| l.last()).max().map_or(0, |&e| e + 1000);
    let sig = Signal { rate, start: 0, initial, lanes, end };
    let plan = Plan { name: "whole", cuts: vec![sig.end], snapshots: false };
    decode(target(id), &Config::own(own), &sig, &plan, false).unwrap().result
}

#[test]
fn a_pulse_too_short_for_a_start_bit_does_not_stall_uart_beyond_2_pow_53_samples() {
    // a float cannot tell the sample after 2^61 from this one: the search for the next start bit
    // went back to the same edge for ever (issue 143)
    let base: Sample = (1 << 61) + 1257; // 1257 is not on the grid of 512 samples that floats have here
    for id in ["uart", "dmx512"] {
        let r = within(10, id, move || {
            let own = s(&[("baud", 9600.0.into())]);
            decode_edges(
                id,
                1e6,
                own,
                vec![Level::High],
                vec![vec![base, base + 1, base + 5000, base + 5001]],
            )
        });
        assert!(r.frames.len() <= 8, "{id}: {} frames from four edges", r.frames.len());
    }
}

#[test]
fn can_moves_past_a_frame_beyond_2_pow_53_samples() {
    // the frame's end, worked out in floats, fell at or before its start, so it was read again (issue 143)
    let r = within(10, "can", || {
        let mut lane = Lane::high(8e6);
        can_frame(&mut lane, 0.001, 500e3, 0x123, &[1, 2, 3], false);
        let mut sig = Signal::from_lanes(8e6, vec![lane], 1e-3);
        let base: u64 = (1 << 61) + 1257;
        for e in &mut sig.lanes[0] {
            *e += base;
        }
        sig.end += base;
        sig.start = base;
        let plan = Plan { name: "whole", cuts: vec![sig.end], snapshots: false };
        decode(target("can"), &Config::own(Settings::new()), &sig, &plan, false).unwrap().result
    });
    assert!(r.frames.len() < 200, "{} frames from one CAN frame", r.frames.len());
}

// ------------------------------------------------------------------ virtual analog sources

/// The sources read channels the same way and stream the same way, so they get the same random
/// input; their output is points.
mod sources {
    use super::*;

    const PARALLEL: &[&str] = &["clock", "enable", "d0", "d1", "d2", "d3", "d4", "d5", "d6", "d7"];
    const WIDE: &[&str] = &[
        "clock", "enable", "d0", "d1", "d2", "d3", "d4", "d5", "d6", "d7", "d8", "d9", "d10", "d11", "d12",
        "d13", "d14", "d15",
    ];

    fn of(id: &'static str, roles: &'static [&'static str]) -> Target {
        Target { id, below: None, roles, source: true }
    }

    #[test]
    fn pwm() {
        fuzz_noise_of(of("pwm", &["signal"]), "sources::pwm");
    }
    #[test]
    fn spi_adc() {
        fuzz_noise_of(of("spi-adc", &["clk", "cs", "mosi", "miso"]), "sources::spi_adc");
    }
    #[test]
    fn i2c_adc() {
        fuzz_noise_of(of("i2c-adc", &["scl", "sda"]), "sources::i2c_adc");
    }
    #[test]
    fn parallel_8_lines() {
        fuzz_noise_of(of("parallel", PARALLEL), "sources::parallel_8_lines");
    }
    #[test]
    fn parallel_16_lines() {
        fuzz_noise_of(of("parallel", WIDE), "sources::parallel_16_lines");
    }
    #[test]
    fn pdm() {
        fuzz_noise_of(of("pdm", &["clock", "data"]), "sources::pdm");
    }
}
