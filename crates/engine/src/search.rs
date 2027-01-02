//! The software trigger of a running capture (#508): what it waits for, and the search for it in the
//! capture's intake, which alone says what may be dropped meanwhile. What a rule means and how it is
//! looked for is in `logica_core::trigger`.

use std::ops::Range;

use logica_core::Sample;
use logica_core::store::{CaptureStore, StoreResult};
use logica_core::trigger::{Rule, Search, Step};

use crate::gaps::Gaps;

/// A trigger that Logica looks for, and how much of the capture is kept around it. Only tests ask for
/// one until the API can.
#[derive(Clone, Debug)]
pub(crate) struct Wanted {
    /// On the slots of the capture's store.
    pub rule: Rule,
    /// Samples to keep before the trigger.
    pub before: Sample,
    /// Samples from the trigger on, itself included, so at least 1; `None` until stopped.
    pub samples: Option<Sample>,
}

impl Wanted {
    /// Where a capture that fired at `trigger` ends.
    pub fn end(&self, trigger: Sample) -> Option<Sample> {
        self.samples.map(|n| trigger.saturating_add(n))
    }
}

/// The trigger, once it was found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Fired {
    pub at: Sample,
    /// The lost samples it lies in or comes right after, if the devices of the rule's channels lost
    /// any there: what fired it may then have happened in them, or not at all.
    pub lost: Option<Range<Sample>>,
}

/// The search of one capture.
pub(crate) struct Seeker {
    wanted: Wanted,
    search: Search,
    /// What was lost on the rule's channels, from where the trigger can still be.
    gaps: Gaps,
    end: Option<Sample>,
}

impl Seeker {
    pub fn new(wanted: Wanted) -> Self {
        let search = Search::new(wanted.rule.clone(), 0);
        Self { wanted, search, gaps: Gaps::default(), end: None }
    }

    /// `samples` from `at` on were lost on the channels in `slots`, or on all of them. Said before the
    /// store has samples past `at`, as `BlockSink::gap` is.
    pub fn gap(&mut self, at: Sample, samples: u64, slots: Option<&Range<usize>>) {
        let in_rule = |slots: &Range<usize>| {
            self.wanted.rule.steps().iter().any(|step| match step {
                Step::Inputs { conditions, .. } => conditions.iter().any(|c| slots.contains(&c.slot)),
                _ => true,
            })
        };
        if slots.is_none_or(in_rule) {
            self.gaps.add(at, samples);
        }
    }

    /// Looks at what came into `store` since the last look. Gives the trigger once.
    pub fn look(&mut self, store: &CaptureStore) -> StoreResult<Option<Fired>> {
        let Some(at) = self.search.look(store)? else {
            self.gaps.drop_before(self.search.not_before().saturating_sub(1));
            return Ok(None);
        };
        self.end = self.wanted.end(at);
        Ok(Some(Fired { at, lost: self.gaps.touching(at) }))
    }

    /// What is before this sample is not needed any more, whatever still comes. It only ever rises.
    pub fn free_to(&self) -> Sample {
        self.search.not_before().saturating_sub(self.wanted.before)
    }

    /// Where the capture ends, known once the trigger fired.
    pub fn end(&self) -> Option<Sample> {
        self.end
    }
}

#[cfg(test)]
mod tests;
