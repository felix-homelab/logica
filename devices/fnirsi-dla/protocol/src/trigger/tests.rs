// SPDX-License-Identifier: Apache-2.0

use super::*;
use crate::settings::Condition::{Change, Falling, High, Low, Off, Rising};
use crate::settings::Level as Asked;

fn level(conditions: &[(usize, Condition)], count: u8) -> Asked {
    let mut inputs = [Off; 32];
    for &(input, condition) in conditions {
        inputs[input] = condition;
    }
    Asked { inputs, count }
}

fn table(levels: Vec<Asked>) -> TriggerTable {
    TriggerTable { levels, nonce: 1 }
}

fn fires(levels: Vec<Asked>, from: u64, samples: &[u32]) -> Option<u64> {
    Trigger::find(&table(levels), from, samples.iter().copied()).unwrap()
}

#[test]
fn each_code_asks_what_it_says() {
    // input 0: 0 0 1 1 0
    let samples = [0, 0, 1, 1, 0];
    let one = |condition| fires(vec![level(&[(0, condition)], 1)], 0, &samples);
    assert_eq!(one(Low), Some(0));
    assert_eq!(one(High), Some(2));
    assert_eq!(one(Off), Some(0));
    assert_eq!(one(Rising), Some(2));
    assert_eq!(one(Falling), Some(4));
    assert_eq!(one(Change), Some(2));
}

#[test]
fn every_condition_of_a_level_holds_at_one_sample() {
    // inputs 0 and 1 rise one after the other, then together; input 31, which no capture of 4
    // channels keeps, goes high last
    let samples = [0, 1, 3, 0, 3, 3 | 1 << 31];
    let both = |a, b| fires(vec![level(&[(0, a), (1, b)], 1)], 0, &samples);
    assert_eq!(both(Rising, Rising), Some(4));
    assert_eq!(both(High, Rising), Some(2));
    assert_eq!(both(Falling, Falling), Some(3));
    assert_eq!(fires(vec![level(&[(31, High), (0, High)], 1)], 0, &samples), Some(5));
}

#[test]
fn there_is_no_edge_at_the_captures_first_sample() {
    assert_eq!(fires(vec![level(&[(0, Rising)], 1)], 0, &[1, 1, 0, 1]), Some(3));
    assert_eq!(fires(vec![level(&[(0, Falling)], 1)], 0, &[0, 0]), None);
}

#[test]
fn the_levels_are_waited_for_in_order_each_from_the_sample_after() {
    let rise = |input| level(&[(input, Rising)], 1);
    // input 1 rises before input 0: that edge does not count; its next one does
    let samples = [0, 2, 3, 1, 3];
    assert_eq!(fires(vec![rise(0), rise(1)], 0, &samples), Some(4));
    // one sample does not complete two levels, and the sample after it can
    assert_eq!(fires(vec![level(&[(0, High)], 1), level(&[(0, High)], 1)], 0, &[1, 1, 1]), Some(1));
    assert_eq!(fires(vec![rise(0), rise(1)], 0, &[0, 1, 3]), Some(2));
}

#[test]
fn sixteen_levels_complete_on_sixteen_samples_in_a_row() {
    let samples: Vec<u32> = (0..20).map(|n| n & 1).collect();
    let levels = vec![level(&[(0, Change)], 1); 16];
    assert_eq!(fires(levels, 0, &samples), Some(16));
}

#[test]
fn a_level_with_an_edge_counts_every_match() {
    let samples = [0, 1, 0, 1, 0, 1, 0];
    assert_eq!(fires(vec![level(&[(0, Rising)], 3)], 0, &samples), Some(5));
    assert_eq!(fires(vec![level(&[(0, Change)], 3)], 0, &samples), Some(3));
    // an edge and a level: each sample that matches both
    assert_eq!(fires(vec![level(&[(0, Rising), (1, Low)], 2)], 0, &samples), Some(3));
}

#[test]
fn a_level_of_levels_counts_each_time_it_becomes_true() {
    let samples = [1, 1, 1, 0, 1, 1, 0, 0, 1];
    let high = |count| fires(vec![level(&[(0, High)], count)], 0, &samples);
    assert_eq!((high(1), high(2), high(3), high(4)), (Some(0), Some(4), Some(8), None));
    // true already at the first sample it looks at, which is not the capture's first
    assert_eq!(fires(vec![level(&[(0, High)], 2)], 1, &samples), Some(4));
    // and for a second level: true at the sample after the first one completed
    let levels = vec![level(&[(0, High)], 1), level(&[(0, High)], 2)];
    assert_eq!(fires(levels, 0, &samples), Some(4));
    // no condition at all is true once and stays true
    assert_eq!(fires(vec![level(&[], 1)], 3, &samples), Some(3));
    assert_eq!(fires(vec![level(&[], 2)], 0, &samples), None);
}

#[test]
fn it_looks_from_the_sample_it_is_told_and_compares_with_the_one_before() {
    // the first block of 250 words is 250 K samples: an edge onto the first sample after it fires
    for from in [250, 500, 2000] {
        let mut samples = vec![0; from + 10];
        samples[5] = 1;
        samples[from..].fill(1);
        assert_eq!(fires(vec![level(&[(0, Rising)], 1)], from as u64, &samples), Some(from as u64));
        // one that lies wholly before is not seen
        samples[from - 1..].fill(1);
        assert_eq!(fires(vec![level(&[(0, Rising)], 1)], from as u64, &samples), None);
    }
}

#[test]
fn it_fires_once_and_says_how_far_it_got() {
    let mut trigger = Trigger::new(&table(vec![level(&[(0, High)], 1), level(&[(0, Low)], 1)]), 0).unwrap();
    let fired: Vec<bool> = [1, 1].iter().map(|&s| trigger.push(s)).collect();
    assert_eq!((fired, trigger.completed(), trigger.fired()), (vec![false, false], 1, None));
    let fired: Vec<bool> = [0, 1, 0].iter().map(|&s| trigger.push(s)).collect();
    assert_eq!((fired, trigger.completed(), trigger.fired()), (vec![true, false, false], 2, Some(2)));
}

#[test]
fn a_table_the_frame_cannot_hold_is_refused() {
    assert!(matches!(Trigger::new(&table(vec![]), 0), Err(SettingsError::Levels(0))));
    assert!(matches!(Trigger::new(&table(vec![level(&[], 1); 17]), 0), Err(SettingsError::Levels(17))));
    assert!(matches!(Trigger::new(&table(vec![level(&[], 0)]), 0), Err(SettingsError::Count)));
}

/// The rule again, written for reading and not for speed: level by level, input by input.
fn naive(table: &TriggerTable, from: usize, samples: &[u32]) -> Option<u64> {
    let bit = |at: usize, input: usize| samples[at] >> input & 1;
    let matches = |level: &Asked, at: usize| {
        (0..32).all(|input| {
            let now = bit(at, input);
            let was = at.checked_sub(1).map(|before| bit(before, input));
            match level.inputs[input] {
                Low => now == 0,
                High => now == 1,
                Off => true,
                Rising => was == Some(0) && now == 1,
                Falling => was == Some(1) && now == 0,
                Change => was.is_some_and(|was| was != now),
            }
        })
    };
    let mut start = from;
    let mut fired = None;
    for level in &table.levels {
        let edge = level.inputs.iter().any(|c| matches!(c, Rising | Falling | Change));
        let done = (start..samples.len())
            .filter(|&at| matches(level, at) && (edge || at == start || !matches(level, at - 1)))
            .nth(usize::from(level.count) - 1)?;
        fired = Some(done as u64);
        start = done + 1;
    }
    fired
}

#[test]
fn a_random_table_fires_where_the_naive_rule_does() {
    let mut state = 0x2026_1223_u32;
    let mut next = move |below: u32| {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (state >> 8) % below
    };
    let (mut fired, mut not) = (0, 0);
    for _ in 0..3000 {
        let most = if next(8) == 0 { 16 } else { 3 };
        let levels = (0..=next(most))
            .map(|_| {
                let conditions: Vec<(usize, Condition)> = (0..next(3))
                    .map(|_| {
                        let input = [0, 1, 2, 31][next(4) as usize];
                        (input, [Low, High, Off, Rising, Falling, Change][next(6) as usize])
                    })
                    .collect();
                level(&conditions, 1 + u8::try_from(next(3)).expect("under 3"))
            })
            .collect();
        let table = table(levels);
        let mut sample = 0;
        let samples: Vec<u32> = (0..400)
            .map(|_| {
                if next(3) == 0 {
                    sample ^= 1 << [0, 1, 2, 31][next(4) as usize];
                }
                sample
            })
            .collect();
        let from = next(50) as usize;
        let found = Trigger::find(&table, from as u64, samples.iter().copied()).unwrap();
        assert_eq!(found, naive(&table, from, &samples), "{table:?} from {from}");
        if found.is_some() { fired += 1 } else { not += 1 }
    }
    assert!(fired > 500 && not > 500, "{fired} fired, {not} did not");
}
