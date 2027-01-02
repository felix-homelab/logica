#![allow(clippy::cast_possible_truncation, clippy::cast_precision_loss, clippy::cast_sign_loss)]
//! What it costs the thread that stores a stream to go on in a new capture (#508), at the highest
//! stream rates (`docs/development/benchmarks.md`, "One capture after another"). No hardware. Run
//! with `cargo bench -p logica-core --bench handover`.
//!
//! Each row stores the same stream as a ring that keeps the part before, three times in one store and
//! three times with a new capture ten times a second, in turn; the speed is the fastest of three. A
//! reader holds a view that is renewed every 20 ms, as the engine's is, and another thread cuts and
//! closes the older captures. `LOGICA_BENCH_SECONDS` (default 1) is the length of the stream.

use std::sync::Arc;
use std::sync::mpsc::sync_channel;
use std::time::{Duration, Instant};

use logica_core::io::MemFile;
use logica_core::lacap::StoreTarget;
use logica_core::store::{CHUNK_SAMPLES, CaptureStore};
use logica_core::{Level, Sample};

/// Samples of each channel in one delivery.
const PIECE: u64 = 1 << 18;
/// Deliveries the signal repeats after: more than a chunk, and no divisor of one.
const PIECES: u64 = 67;

struct Case {
    name: &'static str,
    channels: usize,
    rate: f64,
    /// Samples a level is held for at least; 0 for a few changes in each chunk.
    hold: u64,
    before: f64,
}

/// The pieces of one channel: a new random level every `hold` samples.
fn signal(channel: usize, hold: u64) -> Vec<Vec<u64>> {
    let mut state = channel as u64 + 1;
    let mut level = 0;
    let mut bit = |at: u64| {
        if hold == 0 {
            return u64::from(at % (CHUNK_SAMPLES / 64) < 90);
        }
        if at.is_multiple_of(hold) {
            state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            level = state >> 63;
        }
        level
    };
    let mut word = |w: u64| (0..64).fold(0, |bits, k| bits | (bit(w * 64 + k) << k));
    (0..PIECES).map(|p| (0..PIECE / 64).map(|w| word(p * PIECE / 64 + w)).collect()).collect()
}

fn target() -> StoreTarget {
    StoreTarget { backing: Arc::new(MemFile::new()), cache_budget: 512 << 20 }
}

#[derive(Default)]
struct Times {
    /// Of each run.
    total: Vec<Duration>,
    /// Going on in a new store, and the first delivery into it.
    handover: Vec<Duration>,
    first: Vec<Duration>,
    /// The first delivery after the reader took a new view, which copies the open chunks too.
    after_view: Vec<Duration>,
}

fn run(case: &Case, signals: &[Vec<Vec<u64>>], seconds: f64, every: Option<u64>, times: &mut Times) {
    let (old, closing) = sync_channel::<(CaptureStore, Sample)>(64);
    let closer = std::thread::spawn(move || {
        for (mut store, end) in closing {
            store.finish_cut(end).expect("cut");
        }
    });
    let before = (case.before * case.rate) as u64;
    let view_every = ((case.rate * 0.02) as u64 / PIECE).max(1);
    let mut total = Duration::ZERO;
    let mut store = target().create(&vec![Level::Low; case.channels]).expect("store");
    let mut view = store.reader();
    let pieces = ((case.before + seconds) * case.rate) as u64 / PIECE;
    let filled = before / PIECE;
    for n in 0..pieces {
        let at = n * PIECE;
        let began = Instant::now();
        // not at a chunk start: at a place that moves through the chunk
        let hand_over = n > filled && every.is_some_and(|e| (n - filled).is_multiple_of(e));
        if hand_over {
            let next = target().continue_from(&store, at.saturating_sub(before)).expect("continued");
            let older = std::mem::replace(&mut store, next);
            times.handover.push(began.elapsed());
            old.send((older, at - PIECE / 2)).expect("closer");
        }
        let pushing = Instant::now();
        for (slot, signal) in signals.iter().enumerate() {
            store.push_bits(slot, at, &signal[(n % PIECES) as usize], PIECE).expect("stored");
        }
        store.drop_before((at + PIECE).saturating_sub(before));
        if n >= filled {
            total += began.elapsed();
            if hand_over {
                times.first.push(pushing.elapsed());
            } else if (n - 1).is_multiple_of(view_every) {
                times.after_view.push(pushing.elapsed());
            }
        }
        if n.is_multiple_of(view_every) {
            view = store.reader();
        }
    }
    drop((view, old));
    closer.join().expect("closer");
    times.total.push(total);
}

fn at(times: &mut [Duration], share: f64) -> f64 {
    times.sort_unstable();
    times.get(((times.len() - 1) as f64 * share) as usize).map_or(0.0, |t| t.as_secs_f64() * 1e3)
}

fn main() {
    let seconds = std::env::var("LOGICA_BENCH_SECONDS").ok().and_then(|s| s.parse().ok()).unwrap_or(1.0);
    let case = |name, channels, rate, hold, before| Case { name, channels, rate, hold, before };
    let cases = [
        case("4 ch 1 GS/s, 50 MHz bus", 4, 1e9, 20, 0.2),
        case("4 ch 1 GS/s, noise", 4, 1e9, 2, 0.2),
        case("8 ch 500 MS/s, 50 MHz bus", 8, 500e6, 10, 0.2),
        case("8 ch 500 MS/s, noise", 8, 500e6, 2, 0.2),
        case("16 ch 250 MS/s, 50 MHz bus", 16, 250e6, 5, 0.2),
        case("16 ch 250 MS/s, noise", 16, 250e6, 2, 0.2),
        case("32 ch 125 MS/s, 50 MHz bus", 32, 125e6, 3, 0.2),
        case("32 ch 125 MS/s, noise", 32, 125e6, 1, 0.2),
        case("4 ch 1 GS/s, nearly quiet, 60 s before", 4, 1e9, 0, 60.0),
    ];
    println!(
        "times in ms, median / 95 % / worst; speed in multiples of the rate, one store > ten captures a second"
    );
    for c in &cases {
        let signals: Vec<_> = (0..c.channels).map(|channel| signal(channel, c.hold)).collect();
        let every = ((c.rate * 0.1) as u64 / PIECE).max(1);
        let (mut one, mut many) = (Times::default(), Times::default());
        for _ in 0..3 {
            run(c, &signals, seconds, None, &mut one);
            run(c, &signals, seconds, Some(every), &mut many);
        }
        let show = |t: &mut [Duration]| format!("{:.2} / {:.2} / {:.2}", at(t, 0.5), at(t, 0.95), at(t, 1.0));
        println!(
            "{:<40} handover {:<20} next delivery {:<20} one after a view {:<20} speed {:.2} > {:.2}",
            c.name,
            show(&mut many.handover),
            show(&mut many.first),
            show(&mut one.after_view),
            seconds * 1e3 / at(&mut one.total, 0.0),
            seconds * 1e3 / at(&mut many.total, 0.0),
        );
    }
}
