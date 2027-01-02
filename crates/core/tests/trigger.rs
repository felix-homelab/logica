//! The software trigger's search (#508) against the rule in its simplest form, one sample at a
//! time: on every kind of condition, on word and chunk borders, and with the samples coming in
//! pieces of any length. Also the word reader it stands on.

#![allow(clippy::cast_possible_truncation)]

mod common;

use std::sync::Arc;

use common::*;
use logica_core::io::MemFile;
use logica_core::store::{CaptureStore, StoreError};
use logica_core::trigger::{Condition, Kind, Progress, Rule, RuleError, Search, Step};
use logica_core::{Level, Sample};

const KINDS: [Kind; 5] = [Kind::Low, Kind::High, Kind::Rising, Kind::Falling, Kind::Change];

fn step(conditions: &[(usize, Kind)], count: u8) -> Step {
    Step::Inputs {
        conditions: conditions.iter().map(|&(slot, kind)| Condition { slot, kind }).collect(),
        count,
    }
}

fn rule(steps: Vec<Step>) -> Rule {
    Rule::new(steps).unwrap()
}

fn new_store(models: &[Model]) -> CaptureStore {
    let levels: Vec<Level> = models.iter().map(|m| m.initial).collect();
    CaptureStore::new(&levels, Arc::new(MemFile::new()), 16, 64 << 20)
}

/// A store with `models` up to `end`.
fn store_of(models: &[Model], end: Sample) -> CaptureStore {
    let mut store = new_store(models);
    for (slot, m) in models.iter().enumerate() {
        store.push_bits(slot, 0, &m.bits(0, end), end).unwrap();
    }
    store
}

fn line(initial: Level, edges: &[Sample]) -> Model {
    Model { initial, edges: edges.to_vec() }
}

fn find(steps: Vec<Step>, from: Sample, store: &CaptureStore) -> Option<Sample> {
    Search::new(rule(steps), from).look(store).unwrap()
}

/// The rule, sample by sample: where it fires in `[from, end)`, and how far it came.
fn plain(steps: &[Step], from: Sample, end: Sample, models: &[Model]) -> (Option<Sample>, Progress) {
    let mut at = Progress { completed: 0, counted: 0 };
    let mut held = false;
    let mut levels: Vec<Level> = models.iter().map(|m| m.level_at(from.saturating_sub(1))).collect();
    let mut next: Vec<usize> = models.iter().map(|m| m.edges.partition_point(|&e| e < from)).collect();
    for s in from..end {
        let before = levels.clone();
        for (slot, m) in models.iter().enumerate() {
            if m.edges.get(next[slot]) == Some(&s) {
                levels[slot] = !levels[slot];
                next[slot] += 1;
            }
        }
        let Step::Inputs { conditions, count } = &steps[at.completed] else { unreachable!() };
        let matches = conditions.iter().all(|c| {
            let (was, is) = (before[c.slot].is_high(), levels[c.slot].is_high());
            match c.kind {
                Kind::Low => !is,
                Kind::High => is,
                Kind::Rising => !was && is,
                Kind::Falling => was && !is,
                Kind::Change => was != is,
            }
        });
        let counts = matches && (conditions.iter().any(|c| c.kind.is_edge()) || !held);
        held = matches;
        at.counted += u32::from(counts);
        if at.counted == u32::from(*count) {
            at = Progress { completed: at.completed + 1, counted: 0 };
            held = false;
            if at.completed == steps.len() {
                return (Some(s), at);
            }
        }
    }
    (None, at)
}

/// 1 to 3 steps, or up to 16; mostly few conditions and low counts, so that a good part of them
/// fires.
fn random_steps(rng: &mut Rng, slots: usize) -> Vec<Step> {
    let steps = if rng.below(8) == 0 { 1 + rng.below(16) } else { 1 + rng.below(3) };
    (0..steps)
        .map(|_| {
            let some = 1 + rng.below(3);
            let mut conditions = Vec::new();
            for slot in 0..slots {
                if rng.below(slots as u64) < some {
                    conditions.push((slot, KINDS[rng.below(5) as usize]));
                }
            }
            let count = match rng.below(8) {
                0 => 1 + rng.below(255),
                1 | 2 => 1 + rng.below(9),
                _ => 1,
            };
            step(&conditions, count as u8)
        })
        .collect()
}

/// Lines that change every other sample up to hardly ever, and some edges on one sample together.
fn random_models(rng: &mut Rng, slots: usize, from: Sample, to: Sample) -> Vec<Model> {
    let shared = from + rng.below(to - from);
    (0..slots)
        .map(|_| {
            let mut edges = Vec::new();
            let mean = [1, 3, 20, 200, 5000][rng.below(5) as usize];
            random_edges(rng, from, to, mean, &mut edges);
            edges.push(shared);
            edges.retain(|&e| e > 0);
            edges.sort_unstable();
            edges.dedup();
            Model { initial: Level::from(rng.below(2) == 1), edges }
        })
        .collect()
}

#[test]
fn the_first_sample_has_levels_but_no_edge() {
    for initial in [Level::Low, Level::High] {
        let store = store_of(&[line(initial, &[3])], 10);
        let (is, is_not) = if initial.is_high() { (Kind::High, Kind::Low) } else { (Kind::Low, Kind::High) };
        assert_eq!(find(vec![step(&[(0, is)], 1)], 0, &store), Some(0));
        assert_eq!(find(vec![step(&[(0, is_not)], 1)], 0, &store), Some(3));
        assert_eq!(find(vec![step(&[(0, Kind::Change)], 1)], 0, &store), Some(3));
        // from the edge on, it still compares with the sample before; from the next one on, not
        assert_eq!(find(vec![step(&[(0, Kind::Change)], 1)], 3, &store), Some(3));
        assert_eq!(find(vec![step(&[(0, Kind::Change)], 1)], 4, &store), None);
    }
}

#[test]
fn every_kind_is_found_on_the_last_sample_and_on_word_and_chunk_borders() {
    // few edges keep the chunk a list of offsets, an edge every 16 samples makes it raw bits
    for dense in [false, true] {
        for at in [1, 62, 63, 64, 65, 127, 128, 1000, C - 1, C, C + 1, C + 63, C + 64] {
            for (kind, initial) in [
                (Kind::Rising, Level::Low),
                (Kind::High, Level::Low),
                (Kind::Change, Level::Low),
                (Kind::Falling, Level::High),
                (Kind::Low, Level::High),
            ] {
                let mut edges: Vec<Sample> = Vec::new();
                if dense && at > 2000 {
                    edges.extend((1..(at - 100) / 16 / 2 * 2 + 1).map(|k| k * 16));
                }
                let from = edges.last().map_or(0, |e| e + 1);
                edges.push(at);
                let store = store_of(&[line(initial, &edges), line(Level::Low, &[])], at + 1);
                let steps = vec![step(&[(0, kind), (1, Kind::Low)], 1)];
                assert_eq!(find(steps.clone(), from, &store), Some(at), "{kind:?} at {at}, dense {dense}");
                // and not before it is there
                let store = store_of(&[line(initial, &edges), line(Level::Low, &[])], at);
                let mut search = Search::new(rule(steps), from);
                assert_eq!(search.look(&store).unwrap(), None, "{kind:?} before {at}");
                assert_eq!(search.not_before(), at);
            }
        }
    }
}

#[test]
fn edges_count_every_match_and_levels_each_time_they_become_true() {
    let store = store_of(&[line(Level::High, &[10, 20, 30, 40, 200, 300]), line(Level::High, &[200])], 400);
    assert_eq!(find(vec![step(&[(0, Kind::Change)], 5)], 0, &store), Some(200));
    assert_eq!(find(vec![step(&[(0, Kind::Rising)], 3)], 0, &store), Some(300));
    // true at once, then again at 20 and at 40
    assert_eq!(find(vec![step(&[(0, Kind::High)], 1)], 0, &store), Some(0));
    assert_eq!(find(vec![step(&[(0, Kind::High)], 3)], 0, &store), Some(40));
    // both edges on one sample
    assert_eq!(find(vec![step(&[(0, Kind::Falling), (1, Kind::Falling)], 1)], 0, &store), Some(200));
    assert_eq!(find(vec![step(&[(0, Kind::Rising), (1, Kind::Falling)], 1)], 0, &store), None);
    // no condition is true once
    assert_eq!(find(vec![step(&[], 1)], 7, &store), Some(7));
    assert_eq!(find(vec![step(&[], 2)], 0, &store), None);
}

#[test]
fn the_next_step_looks_from_the_sample_after() {
    let store = store_of(&[line(Level::Low, &[10, 11, 63, 64]), line(Level::Low, &[10])], 100);
    let (rising, falling) = (step(&[(0, Kind::Rising)], 1), step(&[(0, Kind::Falling)], 1));
    // the edge of the sample after counts, the one of the same sample does not
    assert_eq!(find(vec![rising.clone(), falling.clone()], 0, &store), Some(11));
    assert_eq!(find(vec![rising.clone(), step(&[(1, Kind::Rising)], 1)], 0, &store), None);
    // a level that is already true counts at once; across a word's border too
    assert_eq!(find(vec![rising.clone(), step(&[(1, Kind::High)], 1)], 0, &store), Some(11));
    assert_eq!(find(vec![rising.clone(), rising, falling], 0, &store), Some(64));
}

#[test]
fn it_fires_once_and_says_how_far_it_came() {
    let models = [line(Level::Low, &[10, 20, 30, 40])];
    let steps = rule(vec![step(&[(0, Kind::Rising)], 1), step(&[(0, Kind::Change)], 3)]);
    let mut store = new_store(&models);
    let mut search = Search::new(steps.clone(), 0);
    assert_eq!(search.look(&store).unwrap(), None, "nothing there yet");
    for (end, fired, completed, counted, not_before) in [
        (5, None, 0, 0, 5),
        (11, None, 1, 0, 11),
        (35, None, 1, 2, 35),
        (50, Some(40), 2, 0, 40),
        (60, None, 2, 0, 40),
    ] {
        let from = store.sample_count();
        store.push_bits(0, from, &models[0].bits(from, end - from), end - from).unwrap();
        assert_eq!(search.look(&store).unwrap(), fired, "at {end}");
        assert_eq!(search.look(&store).unwrap(), None, "again at {end}");
        assert_eq!(search.progress(), Progress { completed, counted }, "at {end}");
        assert_eq!(search.not_before(), not_before, "at {end}");
    }
    // the next one is another search, from the sample after
    let again = rule(vec![step(&[(0, Kind::Change)], 1)]);
    let mut found = Vec::new();
    let mut from = 0;
    while let Some(at) = Search::new(again.clone(), from).look(&store).unwrap() {
        found.push(at);
        from = at + 1;
    }
    assert_eq!(found, [10, 20, 30, 40]);
}

#[test]
fn rules_that_cannot_work_are_refused_with_the_reason() {
    let one = step(&[(0, Kind::High)], 1);
    assert_eq!(Rule::new(vec![]), Err(RuleError::NoSteps));
    assert_eq!(Rule::new(vec![one.clone(); 17]), Err(RuleError::TooManySteps { steps: 17 }));
    assert!(Rule::new(vec![one.clone(); 16]).is_ok());
    assert_eq!(Rule::new(vec![one.clone(), step(&[], 0)]), Err(RuleError::NoCount { step: 2 }));
    let two = step(&[(3, Kind::High), (1, Kind::Low), (3, Kind::Rising)], 1);
    let error = Rule::new(vec![one, two]).unwrap_err();
    assert_eq!(error, RuleError::TwoConditions { step: 2, slot: 3 });
    assert_eq!(
        error.to_string(),
        "A trigger step asks one thing of each channel; step 2 asks two of channel 3."
    );
    // the same twice is once
    let twice = rule(vec![step(&[(3, Kind::High), (3, Kind::High)], 1)]);
    assert_eq!(twice.steps(), [step(&[(3, Kind::High)], 1)]);
}

#[test]
fn a_channel_or_samples_the_store_does_not_have_are_an_error() {
    let models = [line(Level::Low, &[5, 2 * C + 9])];
    let mut store = store_of(&models, 3 * C);
    let mut search = Search::new(rule(vec![step(&[(1, Kind::High)], 1)]), 0);
    assert!(matches!(search.look(&store), Err(StoreError::NoSuchChannel { slot: 1, channels: 1 })));
    // dropped before it was looked at: a trigger may have been there
    store.drop_before(C);
    let steps = vec![step(&[(0, Kind::Rising)], 1)];
    let mut search = Search::new(rule(steps.clone()), 0);
    assert!(matches!(search.look(&store), Err(StoreError::Dropped { sample: 0, first: C })));
    assert_eq!(search.not_before(), 0);
    assert_eq!(find(vec![step(&[(0, Kind::Falling)], 1)], C, &store), Some(2 * C + 9));
}

/// Samples lost on the way are a stretch in which every channel keeps its level: nothing fires in
/// it, and a change during it is an edge on the first sample after.
#[test]
fn a_gap_holds_the_levels_and_what_changed_in_it_is_an_edge_after_it() {
    for (gap, after) in [(100, 300), (64, 128), (100, 3 * C), (C - 1, C), (100, 300 * C + 7)] {
        let mut store = new_store(&[line(Level::Low, &[]), line(Level::High, &[])]);
        let mut search = Search::new(rule(vec![step(&[(0, Kind::Rising), (1, Kind::High)], 1)]), 0);
        store.advance_to(gap).unwrap();
        assert_eq!(search.look(&store).unwrap(), None);
        store.advance_to(after).unwrap();
        assert_eq!(search.look(&store).unwrap(), None);
        assert_eq!(search.not_before(), after);
        store.push_bits(0, after, &[1], 2).unwrap();
        assert_eq!(search.look(&store).unwrap(), None, "the other channel is not there yet");
        store.advance_to(after + 2).unwrap();
        assert_eq!(search.look(&store).unwrap(), Some(after), "gap {gap}..{after}");
    }
}

/// Random rules on random signals that come in pieces of any length, as bits or as edges, with
/// the channels at different lengths in between.
#[test]
fn random_triggers_in_pieces_fire_where_the_rule_says() {
    let mut fired = 0;
    for seed in 0..3000 {
        let mut rng = Rng(seed);
        let slots = 1 + rng.below(6) as usize;
        let end = 1 + rng.below(3000);
        let models = random_models(&mut rng, slots, 0, end);
        let steps = random_steps(&mut rng, slots);
        let from = if rng.below(3) == 0 { rng.below(end) } else { 0 };
        let longest = [1, 70, 900, 5000][rng.below(4) as usize];
        let mut store = new_store(&models);
        let mut search = Search::new(rule(steps.clone()), from);
        let (mut got, mut at) = (None, 0);
        while at < end {
            let to = (at + 1 + rng.below(longest)).min(end);
            for (slot, m) in models.iter().enumerate() {
                if rng.below(2) == 0 {
                    store.push_bits(slot, at, &m.bits(at, to - at), to - at).unwrap();
                } else {
                    store.push_edges(slot, &m.edges_in(at, to)).unwrap();
                    store.extend(slot, to).unwrap();
                }
                let before = store.sample_count();
                got = got.or(search.look(&store).unwrap());
                assert!(got.is_none_or(|s| s < before), "seed {seed}: fired on a sample that is not there");
            }
            at = to;
            // now and then: the plain model starts over each time
            if got.is_none() && rng.below(20) == 0 {
                assert_eq!(search.progress(), plain(&steps, from, at, &models).1, "seed {seed}: at {at}");
                assert_eq!(search.not_before(), at.max(from), "seed {seed}");
            }
        }
        let (want, progress) = plain(&steps, from, end, &models);
        assert_eq!((got, search.progress()), (want, progress), "seed {seed}: {steps:?} from {from} of {end}");
        fired += u32::from(got.is_some());
    }
    assert!((1000..2900).contains(&fired), "{fired} of 3000 fired");
}

/// The same around a chunk's end, for chunks of both kinds, with what lies before the search
/// dropped as soon as it may be.
#[test]
fn random_triggers_across_chunks_fire_where_the_rule_says() {
    let mut fired = 0;
    for seed in 0..6 {
        let mut rng = Rng(seed);
        let (near, end) = (C - 2000, C + 2000);
        let mut models = random_models(&mut rng, 5, near, end);
        // a busy beginning makes these chunks raw bits
        for m in &mut models[..2] {
            m.edges.splice(0..0, (1..=600_000).map(|k| k * 20));
        }
        let store = store_of(&models, end);
        let mut dropped = store_of(&models, end);
        assert_eq!(dropped.drop_before(C), C);
        for case in 0..300 {
            let steps = random_steps(&mut rng, models.len());
            let from = near + rng.below(2100);
            let (want, _) = plain(&steps, from, end, &models);
            assert_eq!(
                find(steps.clone(), from, &store),
                want,
                "seed {seed}, case {case}: {steps:?} from {from}"
            );
            fired += u32::from(want.is_some());
            // an edge on the first sample kept still compares with the dropped one before it
            let (want, _) = plain(&steps, C, end, &models);
            assert_eq!(find(steps.clone(), C, &dropped), want, "seed {seed}, case {case}: {steps:?} dropped");
        }
    }
    assert!((500..1750).contains(&fired), "{fired} of 1800 fired");
}

/// A quiet stretch costs the same however long it is, also with a busy channel beside it.
#[test]
fn long_quiet_stretches_are_passed_over() {
    let far = 100_000 * C + 77;
    let mut store = new_store(&[line(Level::Low, &[]), line(Level::High, &[]), line(Level::Low, &[])]);
    store.push_bits(2, 0, &[0x5555_5555_5555_5555; 4096], 4096 * 64).unwrap();
    store.advance_to(far).unwrap();
    store.push_edges(0, &[far]).unwrap();
    store.advance_to(far + 1).unwrap();
    let edge = step(&[(0, Kind::Rising), (2, Kind::Low)], 1);
    assert_eq!(find(vec![edge], 0, &store), Some(far));
    assert_eq!(find(vec![step(&[(1, Kind::High)], 2)], 0, &store), None);
}

#[test]
fn words_hold_the_levels_the_edges_and_how_long_nothing_changes() {
    for seed in 1..4 {
        let m = mixed_model(seed, 0, 3 * C + 1000, Level::from(seed % 2 == 0));
        let n = 3 * C + 1000;
        let store = store_of(std::slice::from_ref(&m), n);
        let mut reader = store.words(0).unwrap();
        let mut rng = Rng(seed);
        let mut s = 0;
        for _ in 0..20_000 {
            // on through the words, with jumps in both directions
            s = match rng.below(50) {
                0 => rng.below(n),
                1 => (s + rng.below(C)) % n,
                2 => s.saturating_sub(rng.below(1000)),
                _ => (s + 64) % n,
            };
            let w = reader.word(s).unwrap();
            let start = s & !63;
            let len = (n - start).min(64);
            let mask = u64::MAX >> (64 - len);
            assert_eq!(w.levels & mask, m.bits(start, len)[0], "levels at {start}");
            assert_eq!(w.before, m.level_at(start.saturating_sub(1)), "before {start}");
            let later = &m.edges[m.edges.partition_point(|&e| e < start)..];
            let edges: u64 = later.iter().take_while(|&&e| e < start + len).map(|e| 1 << (e - start)).sum();
            assert_eq!(w.edges() & mask, edges, "edges at {start}");
            let next = later.first().copied().unwrap_or(n);
            assert!(w.steady <= next, "steady to {} past the edge at {next}", w.steady);
            let border = ((start / C + 1) * C).min(n);
            assert!(w.steady >= next.min(border), "steady to {} only, of {next}", w.steady);
        }
        assert!(matches!(reader.word(n), Err(StoreError::OutOfRange { .. })));
    }
    assert!(matches!(new_store(&[]).words(0), Err(StoreError::NoSuchChannel { .. })));
}
