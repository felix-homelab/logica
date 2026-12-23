// SPDX-License-Identifier: Apache-2.0

//! The reference for the trigger of our own capture design (`docs/packed-stream.md`, "The
//! trigger"): a [`TriggerTable`] and the samples go in one by one, and the sample it fires on
//! comes out. The design's trigger is checked against it (`examples/trigger_vectors.rs`); it
//! says what the rule is, not how the design keeps up with it. Added 2026-12-23 (#241).
//!
//! It looks at the samples the capture keeps, of all 32 inputs, captured or not:
//!
//! - A sample matches a level when every condition of the level holds. An edge compares with the
//!   kept sample before, so two edges in a level fall on the same sample.
//! - A level is complete when it has counted to its count; the next one looks from the sample
//!   after. The sample that completes the last level is the one the trigger fires on.
//! - A level with an edge condition counts every sample that matches. A level of low and high
//!   only counts each time it *becomes* true, and counts at once if it is true at the first
//!   sample it looks at. So a level with no condition at all is true once: with a count above 1
//!   it never completes.

use crate::settings::{Condition, SettingsError, TriggerTable};

/// A level as masks over the 32 inputs.
#[derive(Debug, Clone, Copy, Default)]
struct Level {
    low: u32,
    high: u32,
    rising: u32,
    falling: u32,
    change: u32,
    count: u8,
}

impl Level {
    const fn has_edge(&self) -> bool {
        self.rising | self.falling | self.change != 0
    }

    fn matches(&self, sample: u32, before: Option<u32>) -> bool {
        if sample & self.low != 0 || !sample & self.high != 0 {
            return false;
        }
        if !self.has_edge() {
            return true;
        }
        // there is no edge at the capture's first sample
        before.is_some_and(|before| {
            let rose = sample & !before;
            let fell = before & !sample;
            self.rising & !rose == 0 && self.falling & !fell == 0 && self.change & !(sample ^ before) == 0
        })
    }
}

/// The trigger of one capture.
#[derive(Debug, Clone)]
pub struct Trigger {
    levels: Vec<Level>,
    /// The first sample that is looked at.
    from: u64,
    /// The index of the next sample.
    index: u64,
    /// Levels completed.
    level: usize,
    /// How often the level in work has counted.
    counted: u8,
    /// The level in work matched the sample before.
    held: bool,
    before: Option<u32>,
    fired: Option<u64>,
}

impl Trigger {
    /// A trigger that looks from sample `from` on: the design looks once it holds the block of
    /// 250 words that comes before the trigger, so `from` is 250 times the samples in a word.
    pub fn new(table: &TriggerTable, from: u64) -> Result<Self, SettingsError> {
        // the frame's limits are the trigger's
        table.words()?;
        let levels = table
            .levels
            .iter()
            .map(|level| {
                let mut masks = Level { count: level.count, ..Level::default() };
                for (input, condition) in level.inputs.iter().enumerate() {
                    let bit = 1 << input;
                    match condition {
                        Condition::Low => masks.low |= bit,
                        Condition::High => masks.high |= bit,
                        Condition::Off => {}
                        Condition::Rising => masks.rising |= bit,
                        Condition::Falling => masks.falling |= bit,
                        Condition::Change => masks.change |= bit,
                    }
                }
                masks
            })
            .collect();
        Ok(Self { levels, from, index: 0, level: 0, counted: 0, held: false, before: None, fired: None })
    }

    /// Takes the next kept sample, all 32 inputs. True for the one sample it fires on.
    pub fn push(&mut self, sample: u32) -> bool {
        let index = self.index;
        self.index += 1;
        let before = self.before.replace(sample);
        if index < self.from || self.fired.is_some() {
            return false;
        }
        let level = self.levels[self.level];
        let matches = level.matches(sample, before);
        let counts = matches && (level.has_edge() || !self.held);
        self.held = matches;
        if !counts {
            return false;
        }
        self.counted += 1;
        if self.counted < level.count {
            return false;
        }
        self.level += 1;
        self.counted = 0;
        self.held = false;
        if self.level < self.levels.len() {
            return false;
        }
        self.fired = Some(index);
        true
    }

    /// The index of the sample it fired on.
    pub const fn fired(&self) -> Option<u64> {
        self.fired
    }

    /// The levels completed so far.
    pub const fn completed(&self) -> usize {
        self.level
    }

    /// The index of the sample `table` fires on in `samples`, looking from `from`.
    pub fn find(
        table: &TriggerTable,
        from: u64,
        samples: impl IntoIterator<Item = u32>,
    ) -> Result<Option<u64>, SettingsError> {
        let mut trigger = Self::new(table, from)?;
        for sample in samples {
            if trigger.push(sample) {
                break;
            }
        }
        Ok(trigger.fired())
    }
}

#[cfg(test)]
mod tests;
