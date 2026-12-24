//! What the driver put right by itself, for a bench program to read: nothing of it is told to a
//! person in the app. Counted for the process, because a program that uses the analyser through
//! the engine's interface has no other way to it.

use std::sync::atomic::{AtomicU64, Ordering};

static TABLES_AGAIN: AtomicU64 = AtomicU64::new(0);
static REFUSED_FRAMES: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Tally {
    /// Trigger tables a design did not take at first and that were sent again after a stop: the
    /// table was refused, or the stop before it had not ended the capture (#241).
    pub tables_again: u64,
    /// By how much the design's own count of refused frames went up while the analyser was open.
    /// A refused table counts here too. One without a table sent again is another frame, such as
    /// a first copy the firmware sent again by itself (#282), which cost nothing.
    pub refused_frames: u64,
}

/// What was counted since the program started, over every analyser it opened.
pub fn so_far() -> Tally {
    Tally {
        tables_again: TABLES_AGAIN.load(Ordering::Relaxed),
        refused_frames: REFUSED_FRAMES.load(Ordering::Relaxed),
    }
}

/// The count for one opened analyser, which goes into the process's as well.
#[derive(Debug, Default)]
pub(crate) struct Counted {
    tally: Tally,
    /// The design's count when it was last read.
    refused: Option<u32>,
}

impl Counted {
    pub(crate) fn table_again(&mut self) {
        self.tally.tables_again += 1;
        TABLES_AGAIN.fetch_add(1, Ordering::Relaxed);
    }

    /// The design says it has refused `count` frames since it was loaded. A first count, or one
    /// that is lower, as after the design was loaded again, is only where counting starts.
    pub(crate) fn design_refused(&mut self, count: u32) {
        let more = self.refused.map_or(0, |before| u64::from(count.saturating_sub(before)));
        self.refused = Some(count);
        self.tally.refused_frames += more;
        REFUSED_FRAMES.fetch_add(more, Ordering::Relaxed);
    }

    #[cfg(test)]
    pub(crate) fn tally(&self) -> Tally {
        self.tally
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_rise_of_the_designs_count_is_counted() {
        let mut counted = Counted::default();
        // the design refused 7 before this program came
        for (count, refused) in [(7, 0), (7, 0), (9, 2), (0, 2), (1, 3)] {
            counted.design_refused(count);
            assert_eq!(counted.tally().refused_frames, refused, "at {count}");
        }
    }

    #[test]
    fn what_one_analyser_counts_is_in_the_programs_count() {
        // other tests count at the same time
        let before = so_far();
        let mut counted = Counted::default();
        counted.table_again();
        counted.design_refused(0);
        counted.design_refused(2);
        let after = so_far();
        assert!(after.tables_again > before.tables_again);
        assert!(after.refused_frames >= before.refused_frames + 2);
    }
}
