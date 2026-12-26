//! Loops as the bench has them, edge by edge: each line and direction at its own place in a step, one step in
//! a hundred late, and the clocks 10 ppm apart, from many starts. What the checker makes of the clocks' rate,
//! and whether samples gone or doubled are still told from it (issue #361).

use super::super::check::{Checker, Reported, port_of};
use super::super::pattern::{Kind, LOOP_STEPS};
use super::{ALL, World, faults, text};

fn hash(x: u64) -> u64 {
    let mut x = x.wrapping_mul(0x9e37_79b9_7f4a_7c15);
    x ^= x >> 29;
    x = x.wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x ^ x >> 32
}

/// A share of 1, from some bits.
fn share(bits: u64) -> f64 {
    f64::from(u32::try_from(bits % 1000).unwrap()) / 1000.0
}

fn bench(rate_hz: f64, step_hz: u64, wired: u32, start: u64) -> World {
    let mut world = World::new(Kind::Loop, wired);
    (world.rate_hz, world.pattern.step_hz, world.pattern.seed) = (rate_hz, step_hz, 1000);
    (world.drift, world.wander, world.start) = (-10.1e-6, 0.0, 2_800_000.0 + 3.0 * share(hash(start)));
    world.pattern.seed += u32::try_from(start).unwrap();
    world
}

/// Judges `steps` steps. `slips` are steps from which on that many samples more were captured, and `also` is
/// how much later than it should, in seconds, an input's edge comes.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, clippy::cast_possible_wrap)]
fn run(
    world: &World,
    steps: u64,
    slips: &[(u64, i64)],
    also: impl Fn(u64, usize) -> f64,
) -> (Checker, String) {
    let mut checker = world.checker();
    let words: Vec<u32> = (0..LOOP_STEPS).map(|k| world.pattern.word(k)).collect();
    let (mut before, mut slips, mut more) = (0, slips.iter().peekable(), 0);
    for k in 0..steps {
        while let Some((_, samples)) = slips.next_if(|&&(at, _)| k >= at) {
            more += samples;
        }
        let word = words[usize::try_from(k % LOOP_STEPS).unwrap()];
        let dice = hash(k ^ u64::from(world.pattern.seed) << 32);
        let late = if dice.is_multiple_of(100) { 13e-9 * share(dice >> 20) } else { 0.0 };
        let mut changed = (word ^ before) & world.wired;
        while changed != 0 {
            let n = changed.trailing_zeros() as usize;
            changed &= changed - 1;
            let port = [0.0, 4e-9, 8e-9][port_of(n)];
            let falls = if word >> n & 1 == 0 { 8.5e-9 } else { 0.0 };
            // a step has one lateness
            let late = if also(k, n) == 0.0 { late } else { also(k, n) };
            let own = port + falls + 1.5e-9 * share(hash(k * 32 + n as u64)) + late;
            checker.edge(n, ((world.time(k) + own * world.rate_hz).ceil() as i64 + more) as u64);
        }
        before = word;
        if k % 20_000 == 19_999 {
            checker.advance((world.time(k) as i64 + more - 4) as u64);
        }
    }
    let text = text(&checker.finish(Reported::default()));
    (checker, text)
}

/// 10 MS/s at 2 million steps a second is where the rate locked: every edge is rounded alike for 10 ms.
#[test]
fn a_loop_passes_from_any_start_with_the_clocks_rate_right() {
    for (rate_hz, step_hz, wired, starts) in [
        (10e6, 2_000_000, ALL, 60),
        (10e6, 2_000_000, 1, 60),
        (50e6, 10_000_000, ALL, 10),
        (50e6, 12_000_000, ALL, 10),
        (125e6, 20_000_000, 0xffff, 10),
        (500e6, 8_000_000, 0xf, 30),
    ] {
        for start in 0..starts {
            let world = bench(rate_hz, step_hz, wired, start);
            let (checker, text) = run(&world, 300_000, &[], |_, _| 0.0);
            assert_eq!(faults(&checker), (0, 0, 0), "{rate_hz} {step_hz} {wired:x} {start}:\n{text}");
        }
        let (_, text) = run(&bench(rate_hz, step_hz, wired, 1), 1_000_000, &[], |_, _| 0.0);
        let ppm = text.split("the clocks ").nth(1).unwrap().split(' ').next().unwrap();
        assert!((ppm.parse::<f64>().unwrap() + 10.1).abs() < 0.35, "{rate_hz} {step_hz}: {ppm}");
    }
}

#[test]
fn a_sample_gone_or_doubled_is_told_from_the_clocks_rate() {
    for (rate_hz, step_hz, wired) in [(10e6, 2_000_000, ALL), (10e6, 2_000_000, 1), (50e6, 12_000_000, ALL)] {
        let places = |checker: &Checker| (checker.missing.places, checker.doubled.places);
        for samples in [-1, 1] {
            // one alone, anywhere between two edges' roundings
            for start in 0..8 {
                let at = step_hz / 5 + hash(start) % 40_000;
                let world = bench(rate_hz, step_hz, wired, start);
                let (checker, text) = run(&world, at + step_hz / 10, &[(at, samples)], |_, _| 0.0);
                let (missing, doubled) = places(&checker);
                let (of_its_kind, other) = if samples < 0 { (missing, doubled) } else { (doubled, missing) };
                assert_eq!((of_its_kind, other), (1, 0), "{rate_hz} {wired:x} {samples} {start}:\n{text}");
            }
            // one every 30 ms once the rate is known: half of them at least by name (the others only as
            // edges out of place), and never made up for by the rate
            let world = bench(rate_hz, step_hz, wired, 3);
            let every = step_hz * 3 / 100;
            let slips: Vec<_> = (0..12).map(|i| (step_hz / 4 + i * every, samples)).collect();
            let (checker, text) = run(&world, step_hz / 4 + 12 * every, &slips, |_, _| 0.0);
            let (missing, doubled) = places(&checker);
            assert!(missing + doubled >= 6, "{rate_hz} {wired:x} {samples}:\n{text}");
            // and from the start on, where the clocks may explain some of it, it does not pass either
            let slips: Vec<_> = (0..12).map(|i| (5000 + i * every, samples)).collect();
            let (checker, text) = run(&world, 12 * every, &slips, |_, _| 0.0);
            let (wrong, shifts, _) = faults(&checker);
            assert!(wrong + shifts > 0, "{rate_hz} {wired:x} {samples}:\n{text}");
        }
    }
}

/// The board sends whole steps up to 13 ns late, and falling edges come 8.5 ns after rising ones: a late step's
/// falling edges are further from the step than the limit, but not from where falling edges are.
#[test]
fn an_edge_is_held_against_its_lines_own_place() {
    let world = bench(500e6, 8_000_000, 0xf, 2);
    // a step of the round at which two inputs fall
    let falls = |k: u64| world.pattern.word(k - 1) & !world.pattern.word(k) & 0xf;
    let step = (500..LOOP_STEPS).find(|&k| falls(k).count_ones() == 2).unwrap();
    let (checker, text) = run(&world, 200_000, &[], |k, _| if k % LOOP_STEPS == step { 13e-9 } else { 0.0 });
    assert_eq!(faults(&checker), (0, 0, 0), "{text}");
    // one edge alone, 20 ns late or early, is out of place
    let one = falls(step).trailing_zeros() as usize;
    for by in [20e-9, -20e-9] {
        let (checker, text) =
            run(&world, 200_000, &[], |k, n| if k == 100 * LOOP_STEPS + step && n == one { by } else { 0.0 });
        assert_eq!((faults(&checker), checker.inputs[one].misplaced), ((1, 0, 0), 1), "{text}");
    }
}
