//! Looking for a trigger in a capture while it is recorded (#508, `docs/architecture.md`, "The
//! trigger"). A [`Rule`] says what to wait for, a [`Search`] goes through the store once, in as
//! many looks as the samples take to come.
//!
//! What the rule means, for every analyser:
//!
//! - A sample matches a step when all conditions of the step hold on it. An edge compares with the
//!   sample before, so two edges in a step fall on the same sample. The capture's first sample has
//!   no edge.
//! - A step with an edge counts every sample that matches. A step of low and high only counts each
//!   time it *becomes* true, and counts at once if it is true at the first sample it looks at. So
//!   a step without a condition is true once.
//! - A step is complete when it has counted to its count; the next one looks from the sample
//!   after. The sample that completes the last step is the trigger.
//!
//! The search compares 64 samples at once, reads only the channels of the step in work, and passes
//! over stretches where they do not change.

use std::fmt;

use crate::Sample;
use crate::store::bits::low_mask;
use crate::store::words::{Word, WordReader};
use crate::store::{CaptureStore, StoreError, StoreResult};

/// The most steps a rule can have.
pub const MAX_STEPS: usize = 16;

/// What a condition asks of its channel.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Low,
    High,
    Rising,
    Falling,
    /// Either edge.
    Change,
}

impl Kind {
    pub const fn is_edge(self) -> bool {
        matches!(self, Kind::Rising | Kind::Falling | Kind::Change)
    }

    /// The samples of `word` it holds on.
    const fn holds(self, word: &Word) -> u64 {
        match self {
            Kind::Low => !word.levels,
            Kind::High => word.levels,
            Kind::Rising => word.edges() & word.levels,
            Kind::Falling => word.edges() & !word.levels,
            Kind::Change => word.edges(),
        }
    }
}

/// One thing asked of one channel of the store.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Condition {
    pub slot: usize,
    pub kind: Kind,
}

/// One step of a rule. More kinds of step may follow.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Step {
    /// All `conditions` on the same sample, `count` times.
    Inputs { conditions: Vec<Condition>, count: u8 },
}

/// Why a rule is refused. Steps are numbered from 1.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RuleError {
    NoSteps,
    TooManySteps {
        steps: usize,
    },
    /// A count of 0 would never complete.
    NoCount {
        step: usize,
    },
    /// Two different conditions on one channel in one step.
    TwoConditions {
        step: usize,
        slot: usize,
    },
}

impl fmt::Display for RuleError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RuleError::NoSteps => write!(f, "A trigger needs at least one step."),
            RuleError::TooManySteps { steps } => {
                write!(f, "A trigger has at most {MAX_STEPS} steps; this one has {steps}.")
            }
            RuleError::NoCount { step } => {
                write!(
                    f,
                    "Step {step} of the trigger counts to 0, so it would never complete; count to 1 or more."
                )
            }
            RuleError::TwoConditions { step, slot } => write!(
                f,
                "A trigger step asks one thing of each channel; step {step} asks two of channel {slot}."
            ),
        }
    }
}

impl std::error::Error for RuleError {}

/// What to wait for: 1 to [`MAX_STEPS`] steps, one after the other.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rule {
    steps: Vec<Step>,
}

impl Rule {
    pub fn new(mut steps: Vec<Step>) -> Result<Self, RuleError> {
        if steps.is_empty() {
            return Err(RuleError::NoSteps);
        }
        if steps.len() > MAX_STEPS {
            return Err(RuleError::TooManySteps { steps: steps.len() });
        }
        for (i, step) in steps.iter_mut().enumerate() {
            let Step::Inputs { conditions, count } = step;
            if *count == 0 {
                return Err(RuleError::NoCount { step: i + 1 });
            }
            // edges first: a channel that does not change rules out the longest stretches
            conditions.sort_by_key(|c| (!c.kind.is_edge(), c.slot));
            conditions.dedup();
            for (n, c) in conditions.iter().enumerate() {
                if conditions[..n].iter().any(|other| other.slot == c.slot) {
                    return Err(RuleError::TwoConditions { step: i + 1, slot: c.slot });
                }
            }
        }
        Ok(Self { steps })
    }

    /// The steps, the conditions of each in the order they are looked at.
    pub fn steps(&self) -> &[Step] {
        &self.steps
    }
}

/// How far a search has come.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Progress {
    /// Steps completed: the index of the step in work, or the number of steps once it fired.
    pub completed: usize,
    /// How often the step in work has counted.
    pub counted: u32,
}

/// One search for the first trigger from a given sample on. To find the next one, start another
/// with the same rule from the sample after.
#[derive(Clone, Debug)]
pub struct Search {
    rule: Rule,
    /// The next sample to look at.
    next: Sample,
    completed: usize,
    counted: u32,
    /// The step in work matched the sample before `next`.
    held: bool,
    fired: Option<Sample>,
}

impl Search {
    /// Looks from sample `from` on. An edge on `from` compares with the sample before it, unless
    /// `from` is the capture's first.
    pub fn new(rule: Rule, from: Sample) -> Self {
        Self { rule, next: from, completed: 0, counted: 0, held: false, fired: None }
    }

    /// Looks at the samples `store` has on all channels since the last look. Gives the sample it
    /// fired on, once; after that it looks at nothing more.
    ///
    /// Samples the store dropped before they were looked at are an error, because a trigger may
    /// have been among them: drop nothing from [`Search::not_before`] on. After an error the next
    /// look goes on where this one stopped.
    pub fn look(&mut self, store: &CaptureStore) -> StoreResult<Option<Sample>> {
        let end = store.sample_count();
        if self.fired.is_some() || self.next >= end {
            return Ok(None);
        }
        let mut readers =
            (0..store.slots()).map(|slot| store.words(slot)).collect::<StoreResult<Vec<_>>>()?;
        while self.next < end {
            if self.look_at_word(&mut readers, end)? {
                self.fired = Some(self.next - 1);
                break;
            }
        }
        Ok(self.fired)
    }

    /// Looks from `next` to the end of its word, or to the sample that completes the step, and
    /// past what cannot change the result. True when that was the last step: `next` is then the
    /// sample after the trigger.
    fn look_at_word(&mut self, readers: &mut [WordReader<'_>], end: Sample) -> StoreResult<bool> {
        let Step::Inputs { conditions, count } = &self.rule.steps[self.completed];
        let start = self.next & !63;
        let stop = (start + 64).min(end);
        let from = self.next - start;
        let mut matches = low_mask(stop - start) & !low_mask(from);
        // up to here every sample is like the last one of this word
        let mut same = Sample::MAX;
        for c in conditions {
            let channels = readers.len();
            let reader =
                readers.get_mut(c.slot).ok_or(StoreError::NoSuchChannel { slot: c.slot, channels })?;
            let word = reader.word(self.next)?;
            matches &= c.kind.holds(&word);
            if matches == 0 {
                // and nothing matches for as long as this channel stays as it is
                same = word.steady;
                break;
            }
            same = same.min(word.steady);
        }
        // edges are first
        let counts = if conditions.first().is_some_and(|c| c.kind.is_edge()) {
            matches
        } else {
            matches & !((matches << 1) | (u64::from(self.held) << from))
        };
        let missing = u32::from(*count) - self.counted;
        let found = counts.count_ones();
        if found < missing {
            self.counted += found;
            self.held = (matches >> (stop - start - 1)) & 1 == 1;
            self.next = same.max(stop).min(end);
            return Ok(false);
        }
        let last = (1..missing).fold(counts, |left, _| left & (left - 1));
        self.next = start + u64::from(last.trailing_zeros()) + 1;
        self.completed += 1;
        self.counted = 0;
        self.held = false;
        Ok(self.completed == self.rule.steps.len())
    }

    /// The trigger cannot lie before this sample any more; once it fired, this is the trigger.
    pub fn not_before(&self) -> Sample {
        self.fired.unwrap_or(self.next)
    }

    pub const fn progress(&self) -> Progress {
        Progress { completed: self.completed, counted: self.counted }
    }
}
