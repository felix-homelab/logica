//! Made-up captures: the test board's pattern as an analyser with its own clock would see it, with
//! drift, jitter and port skew, and faults put in one at a time.

use logica_core::Sample;
use logica_core::capture::ChannelInfo;
use logica_core::store::Level;
use logica_device::{Block, BlockSink};
use logica_fnirsi_dla::capture::Feeder;

use super::check::{Checker, Config, Reported, Verdict, port_of};
use super::pattern::{Kind, Pattern};
use super::{Sink, options};

mod drops;
mod rate;

/// Seconds by which the board's ports D, E and B switch after their step.
const SKEW: [f64; 3] = [0.0, 150e-9, 300e-9];
const ALL: u32 = u32::MAX;

#[derive(Clone, Copy)]
struct World {
    pattern: Pattern,
    rate_hz: f64,
    wired: u32,
    /// The clocks apart, and by how much that changes back and forth.
    drift: f64,
    wander: f64,
    /// The share of `SKEW` there is, and the samples an edge comes early or late before rounding.
    skew: f64,
    jitter: f64,
    /// Seconds by which one step in 16 comes late.
    late: f64,
    /// The sample of step 0.
    start: f64,
}

impl World {
    fn new(kind: Kind, wired: u32) -> Self {
        Self {
            pattern: Pattern { kind, step_hz: 10_000, seed: 7 },
            rate_hz: 10e6,
            wired,
            drift: 300e-6,
            wander: 5e-7,
            skew: 1.0,
            jitter: 0.75,
            late: 0.0,
            start: 12_345.0,
        }
    }

    /// A loop at `samples` samples a step, 20 ns each, the ports 8 ns apart.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    fn fast_loop(samples: f64, wired: u32) -> Self {
        let mut world = Self::new(Kind::Loop, wired);
        (world.rate_hz, world.pattern.step_hz) = (50e6, (50e6 / samples) as u64);
        (world.drift, world.skew, world.jitter) = (-10e-6, 8.0 / 300.0, 0.4);
        world
    }

    #[allow(clippy::cast_precision_loss)]
    fn time(&self, k: u64) -> f64 {
        let p = self.rate_hz / self.pattern.step_hz as f64;
        // the drift swings slowly, as with warmth: once an hour
        let swing = 3600.0 * self.pattern.step_hz as f64;
        let turn = std::f64::consts::TAU / swing;
        self.start
            + k as f64 * p * (1.0 + self.drift)
            + p * self.wander * (1.0 - (k as f64 * turn).cos()) / turn
    }

    /// Each input's edges of the steps `from..to`.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    fn edges(&self, from: u64, to: u64) -> Vec<Vec<u64>> {
        let mut edges = vec![Vec::new(); 32];
        let mut before = from.checked_sub(1).map_or(0, |k| self.pattern.word(k));
        for k in from..to {
            let word = self.pattern.word(k);
            for (n, edges) in edges.iter_mut().enumerate() {
                let late = if k % 16 == 5 { self.late * self.rate_hz } else { 0.0 };
                if (word ^ before) & self.wired & (1 << n) != 0 {
                    let jitter = f64::from((k as u32).wrapping_mul(2_654_435_761) >> 30) / 1.5 - 1.0;
                    edges.push(
                        (self.time(k)
                            + SKEW[port_of(n)] * self.skew * self.rate_hz
                            + jitter * self.jitter
                            + late)
                            .round() as u64,
                    );
                }
            }
            before = word;
        }
        edges
    }

    fn checker(&self) -> Checker {
        Checker::new(&Config {
            pattern: self.pattern,
            rate_hz: self.rate_hz,
            wired: self.wired,
            tolerance_ns: None,
            join: false,
        })
    }

    fn sample(&self, k: u64) -> u64 {
        self.edges(k, k + 1); // no edge need be there
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let sample = self.time(k) as u64;
        sample
    }
}

/// The edges before `end`, handed over in pieces of `piece` samples.
fn feed(checker: &mut Checker, edges: &[Vec<u64>], from: u64, end: u64, piece: u64) {
    let mut next = vec![0; edges.len()];
    let mut at = from;
    while at < end {
        at = (at + piece).min(end);
        for (n, edges) in edges.iter().enumerate() {
            while next[n] < edges.len() && edges[next[n]] < at {
                checker.edge(n, edges[next[n]]);
                next[n] += 1;
            }
        }
        checker.advance(at);
    }
}

/// Judges `steps` steps of `world` after `fault` had its way with the edges.
fn judge(
    world: &World,
    steps: u64,
    reported: Reported,
    fault: impl FnOnce(&mut Vec<Vec<u64>>),
) -> (Checker, Verdict) {
    let mut edges = world.edges(0, steps);
    fault(&mut edges);
    let mut checker = world.checker();
    // a fault may move the edges up to 4000 steps: the view ends before that shows
    feed(&mut checker, &edges, 0, world.sample(steps - 4000), 100_000);
    let verdict = checker.finish(reported);
    (checker, verdict)
}

fn text(verdict: &Verdict) -> String {
    verdict.lines.join("\n")
}

/// Takes the samples `from..to` out of the view: the edges in it go, and the level after it
/// comes at `to`.
fn hold(edges: &mut [Vec<u64>], from: u64, to: u64) {
    for edges in edges {
        let inside = edges.iter().filter(|&&at| at >= from && at < to).count();
        edges.retain(|&at| at < from || at >= to);
        if inside % 2 == 1 {
            edges.insert(edges.partition_point(|&at| at < to), to);
        }
    }
}

/// Cuts `length` samples out of the capture at `from`: what follows comes that much earlier.
fn cut(edges: &mut [Vec<u64>], from: u64, length: u64) {
    hold(edges, from, from + length);
    for edges in edges {
        for at in edges.iter_mut().filter(|at| **at >= from + length) {
            *at -= length;
        }
    }
}

/// Sends the `length` samples before `at` twice.
fn repeat(edges: &mut [Vec<u64>], at: u64, length: u64) {
    for edges in edges {
        let again: Vec<u64> = edges
            .iter()
            .filter(|&&edge| edge >= at - length && edge < at)
            .map(|&edge| edge + length)
            .collect();
        let mut all: Vec<u64> = edges.iter().copied().filter(|&edge| edge < at).collect();
        // back to the level at the stretch's start
        if again.len() % 2 == 1 {
            all.push(at);
        }
        all.extend(again);
        all.extend(edges.iter().filter(|&&edge| edge >= at).map(|&edge| edge + length));
        all.sort_unstable();
        *edges = all;
    }
}

#[test]
fn every_kind_passes_with_drift_jitter_and_skew() {
    for kind in [Kind::Busy, Kind::Slow, Kind::Burst, Kind::One(5), Kind::Rare] {
        for wired in [ALL, 1] {
            if wired == 1 && kind == Kind::One(5) {
                continue;
            }
            let world = World::new(kind, wired);
            let (checker, verdict) = judge(&world, 80_000, Reported::default(), |_| {});
            assert!(!verdict.failed, "{kind:?} {wired:x}:\n{}", text(&verdict));
            assert!(checker.steps > 75_000);
        }
    }
}

/// Judges `steps` steps of a loop, too few for a verdict: the words but for that one line.
fn judge_loop(world: &World, steps: u64, fault: impl FnOnce(&mut Vec<Vec<u64>>)) -> (Checker, String) {
    let (checker, verdict) = judge(world, steps, Reported::default(), fault);
    (checker, text(&verdict))
}

fn faults(checker: &Checker) -> (u64, u64, u64) {
    let wrong = checker.inputs.iter().map(|input| input.wrong + input.misplaced).sum();
    (wrong, checker.missing.places + checker.doubled.places + checker.unplaced, checker.held.places)
}

#[test]
fn a_loop_passes_down_to_four_samples_a_step() {
    for samples in [4.0, 5.0, 12.5, 500.0] {
        for wired in [ALL, 0xffff, 1] {
            let world = World::fast_loop(samples, wired);
            let (checker, text) = judge_loop(&world, 200_000, |_| {});
            assert_eq!(faults(&checker), (0, 0, 0), "{samples} {wired:x}:\n{text}");
            assert!(checker.steps > 190_000);
        }
    }
}

/// The rates the board was run at, with steps as late as it sends them.
#[test]
fn a_loop_with_late_steps_passes_where_it_is_not_refused() {
    for (rate_hz, step_hz) in
        [(125e6, 24_000_000), (250e6, 30_000_000), (500e6, 30_000_000), (1e9, 30_000_000)]
    {
        let mut world = World::fast_loop(5.0, 0xff);
        (world.rate_hz, world.pattern.step_hz) = (rate_hz, step_hz);
        (world.skew, world.jitter, world.late) = (0.0, 0.0, 13e-9);
        let (checker, text) = judge_loop(&world, 200_000, |_| {});
        assert_eq!(faults(&checker), (0, 0, 0), "{rate_hz} {step_hz}:\n{text}");
        // and one later than half a step is an error
        world.late = 24e-9;
        let (checker, _) = judge_loop(&world, 200_000, |_| {});
        assert!(faults(&checker).0 > 0, "{rate_hz} {step_hz}");
    }
}

#[test]
fn a_second_of_a_fast_loop_passes() {
    let world = World::fast_loop(5.0, 0x0401_0001);
    let mut checker = world.checker();
    let mut from = 0;
    for first in (0..12_000_000).step_by(100_000) {
        let edges = world.edges(first, first + 100_000);
        let to = world.sample(first + 99_999) + 3;
        feed(&mut checker, &edges, from, to, 1_000_000);
        from = to;
    }
    let verdict = checker.finish(Reported::default());
    assert!(!verdict.failed, "{}", text(&verdict));
    assert!(text(&verdict).contains("the clocks -10."), "{}", text(&verdict));
}

#[test]
fn faults_in_a_loop_are_found_but_for_whole_rounds() {
    let world = World::fast_loop(5.0, ALL);
    let at = world.sample(100_000);
    // 300 steps out, 300 twice, a stretch held, and a step the board left out on port D
    let (checker, text) = judge_loop(&world, 200_000, |edges| cut(edges, at, 1500));
    assert_eq!((checker.missing.places, checker.doubled.places), (1, 0), "{text}");
    assert!((1498..=1502).contains(&checker.missing.samples), "{text}");
    let (checker, text) = judge_loop(&world, 200_000, |edges| repeat(edges, at, 1500));
    assert_eq!((checker.missing.places, checker.doubled.places), (0, 1), "{text}");
    let (checker, text) = judge_loop(&world, 200_000, |edges| hold(edges, at, at + 4096));
    assert_eq!(checker.held.places, 1, "{text}");
    let (checker, text) = judge_loop(&world, 200_000, |edges| cut(&mut edges[..16], at, 5));
    assert!(faults(&checker).0 > 1000, "{text}");
    // what cannot be seen: a whole round of 1,024 steps left out
    let (checker, text) = judge_loop(&world, 200_000, |edges| cut(edges, at, 5120));
    assert_eq!(checker.missing.places + checker.doubled.places, 0, "{text}");
}

#[test]
fn too_few_samples_a_step_are_refused() {
    let refusal = |rate_hz, step_hz| {
        let pattern = Pattern { kind: Kind::Loop, step_hz, seed: 1 };
        Config { pattern, rate_hz, wired: 1, tolerance_ns: None, join: false }.refusal()
    };
    assert_eq!(refusal(50e6, 12_000_000), None);
    assert!(refusal(50e6, 15_000_000).unwrap().starts_with("3.3 samples a step are too few"));
    assert_eq!(refusal(125e6, 24_000_000), None);
    assert_eq!(refusal(250e6, 30_000_000), None);
    assert!(
        refusal(125e6, 30_000_000).unwrap().contains("18.0 ns from its place, and half a step is 16.7 ns")
    );
}

/// How long the checker takes for a second of a loop on all inputs: it has to keep up with the stream.
#[test]
#[ignore = "a measurement, run by hand in a release build"]
fn how_fast_the_checker_is() {
    for (samples, wired) in [(5.0, ALL), (10.0, ALL), (5.0, 0xffff)] {
        let world = World::fast_loop(samples, wired);
        let steps = 2_000_000;
        let edges = world.edges(0, steps);
        let mut checker = world.checker();
        let begun = std::time::Instant::now();
        feed(&mut checker, &edges, 0, world.sample(steps - 1), 500_000);
        let took = begun.elapsed().as_secs_f64();
        println!("{samples} {wired:x}: {:.1} million steps a second", steps as f64 / took / 1e6);
    }
    // the levels held for 1,500 of every 2,000 steps
    let world = World::fast_loop(5.0, ALL);
    let steps = 2_000_000;
    let mut edges = world.edges(0, steps);
    for edges in &mut edges {
        let mut level = (false, false);
        let mut seen = Vec::new();
        let mut hold = 0;
        for &edge in edges.iter() {
            if edge / 10_000 != hold {
                hold = edge / 10_000;
                if level.0 != level.1 {
                    seen.push(hold * 10_000);
                    level.1 = level.0;
                }
            }
            level.0 ^= true;
            if edge % 10_000 < 2_500 {
                seen.push(edge);
                level.1 = level.0;
            }
        }
        *edges = seen;
    }
    let mut checker = world.checker();
    let begun = std::time::Instant::now();
    feed(&mut checker, &edges, 0, world.sample(steps - 1), 500_000);
    let took = begun.elapsed().as_secs_f64();
    println!("with {} drops: {:.1} million steps a second", checker.held.places, steps as f64 / took / 1e6);
}

#[test]
fn two_hours_of_a_drifting_clock_pass_in_constant_memory() {
    for (kind, wired) in [(Kind::Busy, ALL), (Kind::Busy, 1), (Kind::Rare, 1), (Kind::Burst, 1)] {
        let mut world = World::new(kind, wired);
        (world.pattern.step_hz, world.rate_hz) = (100, 1e6);
        let mut checker = world.checker();
        let (steps, mut from) = (720_000, 0);
        let mut lines = Vec::new();
        for first in (0..steps).step_by(20_000) {
            // jitter and skew stay within a step, so each batch of steps ends before the next
            let edges = world.edges(first, first + 20_000);
            let to = world.sample(first + 19_999) + 100;
            feed(&mut checker, &edges, from, to, 3_000_000);
            from = to;
            lines.extend(checker.take_lines());
        }
        let verdict = checker.finish(Reported::default());
        assert!(!verdict.failed, "{kind:?} {wired:x}: {}", text(&verdict));
        assert_eq!(lines.len(), 119, "one line a minute, less what is still to be judged");
        assert!(lines[0].contains("1 min"), "{}", lines[0]);
    }
}

/// The run's own numbers: 50 MS/s and 100,000 steps a second, where a pause of the burst kind
/// lasts 0.65 s and one of the rare kind 5 s.
#[test]
fn long_pauses_at_the_runs_rates_pass() {
    for kind in [Kind::Burst, Kind::Rare] {
        let mut world = World::new(kind, 1);
        (world.pattern.step_hz, world.rate_hz, world.drift) = (100_000, 50e6, -80e-6);
        let (checker, verdict) = judge(&world, 2_000_000, Reported::default(), |_| {});
        assert!(!verdict.failed, "{kind:?}: {}", text(&verdict));
        assert!(checker.steps > 1_900_000);
    }
}

#[test]
fn a_wrong_value_is_found_on_its_input() {
    let world = World::new(Kind::Busy, ALL);
    let at = world.sample(20_000) + 300;
    let (checker, verdict) = judge(&world, 40_000, Reported::default(), |edges| {
        // a pulse of 0.4 ms, over the middle of a few steps
        let place = edges[9].partition_point(|&edge| edge < at);
        edges[9].splice(place..place, [at, at + 4000]);
        edges[9].sort_unstable();
    });
    assert!(verdict.failed);
    let wrong: Vec<usize> = (0..32).filter(|&n| checker.inputs[n].wrong > 0).collect();
    assert_eq!(wrong, [9], "{}", text(&verdict));
    assert!((2..=8).contains(&checker.inputs[9].wrong), "{}", text(&verdict));
    assert_eq!((checker.held.places, checker.missing.places, checker.doubled.places), (0, 0, 0));
}

#[test]
fn an_edge_out_of_place_is_found() {
    for wired in [ALL, 1] {
        let world = World::new(Kind::Busy, wired);
        let (checker, verdict) = judge(&world, 40_000, Reported::default(), |edges| {
            // 2 us late, where 0.6 us is allowed
            let place = edges[0].len() / 2;
            edges[0][place] += 20;
        });
        assert!(verdict.failed, "{wired:x}: {}", text(&verdict));
        assert_eq!((checker.inputs[0].misplaced, checker.inputs[0].wrong), (1, 0), "{}", text(&verdict));
    }
}

#[test]
fn a_drop_counts_as_reported_only_when_the_analyser_says_so() {
    for (kind, wired) in [(Kind::Busy, ALL), (Kind::Busy, 1), (Kind::Slow, ALL)] {
        let world = World::new(kind, wired);
        let (from, to) = (world.sample(30_000) + 500, world.sample(33_000) + 200);
        let reported = Reported { places: 1, samples: to - from };
        for (reported, fails) in [(reported, false), (Reported::default(), true)] {
            let (checker, verdict) = judge(&world, 60_000, reported, |edges| hold(edges, from, to));
            assert_eq!(verdict.failed, fails, "{kind:?} {wired:x}: {}", text(&verdict));
            assert_eq!(checker.held.places, 1, "{}", text(&verdict));
            assert!(checker.held.samples.abs_diff(to - from) < 140_000, "{}", text(&verdict));
            assert_eq!((checker.missing.places, checker.doubled.places), (0, 0), "{}", text(&verdict));
        }
    }
}

#[test]
fn a_missing_and_a_doubled_stretch_are_found_with_their_length() {
    for (kind, wired) in [(Kind::Busy, ALL), (Kind::Busy, 1), (Kind::Slow, ALL), (Kind::Slow, 1)] {
        let world = World::new(kind, wired);
        for length in [70, 4_000, 3_000_000] {
            let at = world.sample(30_000) + 111;
            let (checker, verdict) =
                judge(&world, 90_000, Reported::default(), |edges| cut(edges, at, length));
            assert!(verdict.failed);
            assert_eq!(checker.missing.places, 1, "{kind:?} {wired:x} {length}: {}", text(&verdict));
            assert!(checker.missing.samples.abs_diff(length) < 40, "{}", text(&verdict));
            let got = (checker.doubled.places, checker.unplaced, checker.held.places);
            assert_eq!(got, (0, 0, 0), "{kind:?} {wired:x} {length}: {}", text(&verdict));

            let (checker, verdict) =
                judge(&world, 90_000, Reported::default(), |edges| repeat(edges, at, length));
            assert!(verdict.failed);
            assert_eq!(checker.doubled.places, 1, "{kind:?} {wired:x} {length}: {}", text(&verdict));
            assert!(checker.doubled.samples.abs_diff(length) < 40, "{}", text(&verdict));
            assert_eq!(checker.missing.places, 0, "{}", text(&verdict));
        }
    }
}

#[test]
fn swapped_inputs_are_named() {
    let world = World::new(Kind::Busy, ALL);
    let (_, verdict) = judge(&world, 30_000, Reported::default(), |edges| edges.swap(3, 4));
    let text = text(&verdict);
    assert!(verdict.failed);
    assert!(text.contains("IN3: carries the signal of IN4: the wires are swapped"), "{text}");
    assert!(text.contains("IN4: carries the signal of IN3"), "{text}");
    assert!(text.contains("IN5: ok"), "{text}");
}

#[test]
fn an_input_that_is_not_connected_is_named() {
    for (wired, gone) in [(ALL, 7), (3, 1), (1, 0)] {
        let world = World::new(Kind::Busy, wired);
        let (_, verdict) = judge(&world, 30_000, Reported::default(), |edges| edges[gone].clear());
        let text = text(&verdict);
        assert!(verdict.failed);
        assert!(text.contains(&format!("IN{gone}: no edge at all: not connected")), "{text}");
        if wired != 1 {
            assert!(text.contains("IN0: ok"), "{wired:x}: {text}");
        }
        assert!(text.contains("Held: 0 places"), "{wired:x}: {text}");
    }
}

#[test]
fn a_pattern_that_stops_or_ran_too_short_fails() {
    let world = World::new(Kind::Busy, ALL);
    let mut checker = world.checker();
    feed(&mut checker, &world.edges(0, 20_000), 0, world.sample(40_000), 100_000);
    let verdict = checker.finish(Reported::default());
    assert!(verdict.failed && text(&verdict).contains("Held: 1 places"), "{}", text(&verdict));

    let (_, verdict) = judge(&world, 9_000, Reported::default(), |_| {});
    assert!(verdict.failed && text(&verdict).contains("less than the 1 s"), "{}", text(&verdict));
}

#[test]
fn a_capture_that_began_late_joins_the_pattern() {
    let world = World::new(Kind::Busy, ALL);
    // the first 3000 steps were before the capture
    let edges = world.edges(3_000, 40_000);
    let mut checker = world.checker();
    // the levels at the capture's start, as the driver gives them
    for n in (0..32).filter(|n| world.pattern.word(2_999) >> n & 1 == 1) {
        checker.starts_high(n);
    }
    feed(&mut checker, &edges, 0, world.sample(39_999), 100_000);
    let lines = checker.take_lines().join("\n");
    let verdict = checker.finish(Reported::default());
    assert!(!verdict.failed, "{lines}\n{}", text(&verdict));
    assert!(lines.contains("the pattern was found at step 300"), "{lines}");
}

#[test]
fn a_stray_edge_long_before_the_pattern_does_not_become_its_start() {
    let mut world = World::new(Kind::Busy, 1);
    world.start = 2_000_000_000.0;
    let mut edges = world.edges(0, 40_000);
    edges[0].splice(0..0, [1_000, 1_050]);
    let mut checker = world.checker();
    feed(&mut checker, &edges, 0, world.sample(39_999), 10_000_000);
    let verdict = checker.finish(Reported::default());
    assert!(!verdict.failed, "{}", text(&verdict));
}

/// The lines of the board change long before it starts, as when an earlier pattern's levels go: the
/// quiet after that says nothing of the clocks.
#[test]
fn a_stray_edge_long_before_a_loop_does_not_spoil_the_clocks() {
    for (phase, stray) in [(5.0, vec![1_000]), (20.0, vec![1_000, 1_003]), (55.5, vec![1_000])] {
        let mut world = World::fast_loop(62.5, 0xf);
        (world.rate_hz, world.pattern.step_hz, world.pattern.seed) = (500e6, 8_000_000, 77);
        (world.drift, world.start) = (-9.6e-6, 25_000_000.0 + phase);
        let steps = 1_000_000;
        let mut edges = world.edges(0, steps);
        edges[0].splice(0..0, stray.iter().copied());
        let mut checker = world.checker();
        if stray.len() % 2 == 1 {
            checker.starts_high(0);
        }
        feed(&mut checker, &edges, 0, world.sample(steps - 1), 1_000_000);
        let text = text(&checker.finish(Reported::default()));
        assert_eq!(faults(&checker), (0, 0, 0), "{phase} {stray:?}:\n{text}");
        assert!(text.contains("the clocks -9.6 ppm"), "{text}");
    }
}

#[test]
fn edges_out_of_place_say_by_how_much_and_when() {
    let mut world = World::fast_loop(62.5, 0xf);
    (world.rate_hz, world.pattern.step_hz, world.jitter) = (500e6, 8_000_000, 0.0);
    let at = world.sample(100_000);
    // from there on one of the four inputs is 12 samples late
    let (_, text) = judge_loop(&world, 200_000, |edges| {
        edges[2].iter_mut().filter(|edge| **edge > at).for_each(|edge| *edge += 12);
    });
    let line = text.lines().find(|line| line.starts_with("Out of place: ")).unwrap();
    let number = |after: &str| -> f64 {
        line.split(after).nth(1).unwrap().split_whitespace().next().unwrap().parse().unwrap()
    };
    assert!((23.0..25.0).contains(&number(" by ")), "{line}");
    assert!((number(" from ") - at as f64 / 500e6).abs() < 1e-5, "{line}");
    assert!((20.0..30.0).contains(&number("about ")), "{line}");
    assert!(text.contains("IN2: 0 steps wrong") && text.contains("IN1: ok"), "{text}");
}

#[test]
fn a_rare_pattern_is_joined_at_a_trigger() {
    for wired in [ALL, 1] {
        let world = World::new(Kind::Rare, wired);
        // the capture begins 32 samples before IN0 rises at the third event
        let event = world.pattern.first_event(0) + 2 * world.pattern.rare_every();
        let begin = world.sample(event) - 32;
        let mut edges = world.edges(event, event + 4 * world.pattern.rare_every());
        for edge in edges.iter_mut().flatten() {
            *edge -= begin;
        }
        let end = world.sample(event + 4 * world.pattern.rare_every() - 1) - begin;
        let mut checker = Checker::new(&Config {
            pattern: world.pattern,
            rate_hz: world.rate_hz,
            wired,
            tolerance_ns: None,
            join: true,
        });
        feed(&mut checker, &edges, 0, end, 1_000_000);
        let verdict = checker.finish(Reported::default());
        assert!(!verdict.failed, "{wired:x}: {}", text(&verdict));
    }
}

#[test]
fn the_drivers_own_notes_are_read() {
    let info =
        ChannelInfo { index: 0, name: String::new(), colour: None, enabled: true, threshold_volts: None };
    let mut reported = Reported::default();
    for drops in [1, 3] {
        let mut feeder = Feeder::new(vec![0], vec![info.clone()], 1e6, Sample::MAX);
        for place in 0..drops {
            feeder.dropped(1000 * place, 250);
        }
        reported.read(&feeder.drop_note().unwrap());
    }
    assert_eq!(reported, Reported { places: 4, samples: 1000 });
    reported.read("Part of the stream did not come through: 30 samples in 2 places, the first 1.000 ms");
    reported.read("The capture ended at the 10 samples asked for (1.0 s).");
    assert_eq!(reported, Reported { places: 6, samples: 1030 });
}

#[test]
fn a_busy_stretch_of_bits_gives_the_same_edges() {
    let world = World::new(Kind::Busy, 1);
    let mut sink = Sink { checker: world.checker(), channels: Vec::new(), reported: Reported::default() };
    let info =
        ChannelInfo { index: 0, name: String::new(), colour: None, enabled: true, threshold_volts: None };
    sink.begin(&[info], &[Level::Low], world.rate_hz).unwrap();
    let (edges, end) = (world.edges(0, 12_000), world.sample(12_000));
    let mut high = 0;
    for start in (0..end).step_by(6_400) {
        let count = (end - start).min(6_400);
        let mut words = vec![0u64; 100];
        for at in 0..count {
            let flips = edges[0].partition_point(|&edge| edge <= start + at);
            words[usize::try_from(at / 64).unwrap()] |= (flips as u64 & 1) << (at % 64);
            high = flips % 2;
        }
        sink.block(Block::Bits { slot: 0, start, words: &words, count }).unwrap();
        sink.block(Block::Advance { end: start + count }).unwrap();
        assert_eq!(sink.checker.level_after(0), high == 1);
    }
    let verdict = sink.checker.finish(sink.reported);
    assert!(!verdict.failed, "{}", text(&verdict));
}

#[test]
fn the_words_on_the_command_line() {
    let words = |text: &str| text.split(' ').map(String::from).collect::<Vec<_>>();
    let got = options(&words("one3 100000 9 --channels 8 --seconds 5 --wired f0f")).unwrap();
    assert_eq!((got.config.pattern.kind, got.config.wired, got.seconds), (Kind::One(3), 0x0f, 5));
    let got = options(&words("loop 12000000 1")).unwrap();
    assert_eq!((got.config.pattern.kind, got.config.pattern.step_hz), (Kind::Loop, 12_000_000));
    for wrong in ["loop 11000000 1", "loop 40000000 1", "loop 5000 1", "busy 600000 1"] {
        assert!(options(&words(wrong)).is_none(), "{wrong}");
    }
    for wrong in ["busy 5 1", "busy 1000", "often 1000 1", "busy 1000 1 --wired 0", "one32 1000 1"] {
        assert!(options(&words(wrong)).is_none(), "{wrong}");
    }
}

/// The same values as the board's `pattern.h` gives.
#[test]
fn the_pattern_gives_its_reference_values() {
    let at = |kind, k| Pattern { kind, step_hz: 1000, seed: 42 }.word(k);
    let got: Vec<u32> = [
        (Kind::Busy, 0),
        (Kind::Busy, 1),
        (Kind::Busy, 1 << 33),
        (Kind::Slow, 1090),
        (Kind::Burst, 70_000),
        (Kind::One(3), 1001),
        (Kind::Rare, 1000 + 2500 + 17),
        (Kind::Loop, 5120),
        (Kind::Loop, 1025),
    ]
    .map(|(kind, k)| at(kind, k))
    .to_vec();
    assert_eq!(
        got,
        [0xffff_ffff, 0xf5f0_1b2c, 0xb65b_18c3, 0x36dc_341c, 0xf603_149a, 0, 0x10, 0xffff_ffff, 0xf5f0_1b2c]
    );
}

/// Compiles the sketch's `pattern.h` and compares it with ours, kind by kind. Needs a C++ compiler
/// and says so where there is none.
#[test]
fn the_pattern_is_the_one_the_board_computes() {
    const HEADER: &str =
        concat!(env!("CARGO_MANIFEST_DIR"), "/../../../bench/weact-h743/weact_h743/pattern.h");
    const RATE: u64 = 1000;
    let kinds = [Kind::Busy, Kind::Slow, Kind::Burst, Kind::One(17), Kind::Rare, Kind::Loop];
    // the first second, two bursts and two rare events, and steps past 32 bits
    let stretches = [(0, 140_000), ((1 << 32) - 500, 1000), (u64::from(u32::MAX) * 40, 1000)];
    let folder = std::env::temp_dir().join(format!("logica-pattern-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let source = folder.join("main.cpp");
    let program = folder.join(format!("pattern{}", std::env::consts::EXE_SUFFIX));
    // FNV-1a over the words of each kind, so that little text goes back
    let text = format!(
        "#include \"{}\"\n#include <cstdio>\nint main() {{\n\
         const pattern::Kind kinds[] = {{pattern::Kind::Busy, pattern::Kind::Slow, \
         pattern::Kind::Burst, pattern::Kind::One, pattern::Kind::Rare, \
         pattern::Kind::Loop}};\n\
         const uint64_t stretches[][2] = {{{}}};\n\
         for (auto kind : kinds) {{\n  uint64_t sum = 0xcbf29ce484222325ULL;\n\
         for (auto& s : stretches) for (uint64_t k = s[0]; k < s[0] + s[1]; k++)\n\
         sum = (sum ^ pattern::word({{kind, {RATE}, 42, 17}}, k)) * 0x100000001b3ULL;\n\
         std::printf(\"%016llx\\n\", (unsigned long long)sum);\n}}\n}}\n",
        HEADER.replace('\\', "/"),
        stretches.map(|(from, count)| format!("{{{from}ULL, {count}ULL}}")).join(", "),
    );
    std::fs::write(&source, text).unwrap();
    let compiled =
        std::process::Command::new("c++").arg("-std=c++17").arg(&source).arg("-o").arg(&program).output();
    let Ok(compiled) = compiled else {
        eprintln!("No C++ compiler (c++) here: pattern.h was not compared.");
        return;
    };
    assert!(compiled.status.success(), "{}", String::from_utf8_lossy(&compiled.stderr));
    let ran = std::process::Command::new(&program).output().unwrap();
    let theirs = String::from_utf8(ran.stdout).unwrap();
    std::fs::remove_dir_all(&folder).unwrap();
    let ours = kinds.map(|kind| {
        let pattern = Pattern { kind, step_hz: RATE, seed: 42 };
        let sum = stretches
            .iter()
            .flat_map(|&(from, count)| from..from + count)
            .fold(0xcbf2_9ce4_8422_2325_u64, |sum, k| {
                (sum ^ u64::from(pattern.word(k))).wrapping_mul(0x0100_0000_01b3)
            });
        format!("{sum:016x}")
    });
    assert_eq!(theirs.split_whitespace().collect::<Vec<_>>(), ours);
}
