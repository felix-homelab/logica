//! The samples a device said it lost, as it says them while it captures (`BlockSink::gap`): how many
//! in the whole capture, and where in the part that is still kept.

use std::collections::VecDeque;
use std::ops::Range;

use logica_core::Sample;

/// How much was lost.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Lost {
    pub samples: u64,
    /// In how many places.
    pub places: u64,
}

/// What was lost of one capture, on the capture's samples.
#[derive(Clone, Debug, Default)]
pub struct Gaps {
    all: Lost,
    /// In order, and none reaches into the next. A ring capture forgets those it has dropped.
    kept: VecDeque<Range<Sample>>,
}

impl Gaps {
    /// `samples` from `at` on were lost; `at` is never before that of the gap said last. In a
    /// capture of several devices two can lose the same samples, which count once.
    pub(crate) fn add(&mut self, at: Sample, samples: u64) {
        let end = at.saturating_add(samples);
        if end == at {
            return;
        }
        if let Some(last) = self.kept.back_mut().filter(|last| at < last.end) {
            self.all.samples += end.saturating_sub(last.end);
            last.end = last.end.max(end);
            return;
        }
        self.all.samples += end - at;
        self.all.places += 1;
        self.kept.push_back(at..end);
    }

    /// The capture has dropped what is before `first`. A gap across it stays whole.
    pub(crate) fn drop_before(&mut self, first: Sample) {
        while self.kept.front().is_some_and(|gap| gap.end <= first) {
            self.kept.pop_front();
        }
    }

    /// The capture ends at `end`, which is not before the part it keeps: what was lost from there on
    /// is not of it.
    pub(crate) fn end_at(&mut self, end: Sample) {
        while let Some(last) = self.kept.back_mut().filter(|last| last.end > end) {
            self.all.samples -= last.end - last.start.max(end);
            last.end = end;
            if last.start >= end {
                self.all.places -= 1;
                self.kept.pop_back();
            }
        }
    }

    /// The lost samples that `at` is one of or comes right after.
    pub(crate) fn touching(&self, at: Sample) -> Option<Range<Sample>> {
        self.kept.iter().find(|gap| (gap.start..=gap.end).contains(&at)).cloned()
    }

    /// What was lost since the capture began, also in the part a ring capture has dropped.
    pub fn all(&self) -> Lost {
        self.all
    }

    /// What was lost from `first` on, of a gap across it the part behind it. Of a ring capture,
    /// `first` is not before the part it keeps.
    pub fn from(&self, first: Sample) -> Lost {
        let after = self.kept.iter().filter(|gap| gap.end > first);
        after.fold(Lost::default(), |lost, gap| Lost {
            samples: lost.samples + (gap.end - gap.start.max(first)),
            places: lost.places + 1,
        })
    }

    /// The memory they take.
    pub(crate) fn bytes(&self) -> u64 {
        (self.kept.capacity() * size_of::<Range<Sample>>()) as u64
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lost(samples: u64, places: u64) -> Lost {
        Lost { samples, places }
    }

    #[test]
    fn gaps_before_across_and_after_the_cut_count_as_far_as_they_are_kept() {
        let mut gaps = Gaps::default();
        assert_eq!((gaps.all(), gaps.from(0)), (lost(0, 0), lost(0, 0)));
        gaps.add(0, 10);
        gaps.add(100, 50);
        gaps.add(300, 7);
        assert_eq!((gaps.all(), gaps.from(0)), (lost(67, 3), lost(67, 3)));
        for (first, kept) in [
            (10, lost(57, 2)),
            (100, lost(57, 2)),
            (120, lost(37, 2)),
            (149, lost(8, 2)),
            (150, lost(7, 1)),
            (307, lost(0, 0)),
        ] {
            assert_eq!(gaps.from(first), kept, "asked from {first}");
            gaps.drop_before(first);
            assert_eq!(gaps.from(first), kept, "cut at {first}");
        }
        assert_eq!(gaps.all(), lost(67, 3), "the whole capture's stay");
        assert!(gaps.kept.is_empty(), "nothing is remembered of what was dropped");
    }

    #[test]
    fn samples_two_devices_lost_count_once_and_gaps_side_by_side_are_two_places() {
        let mut gaps = Gaps::default();
        gaps.add(100, 50);
        gaps.add(120, 10);
        assert_eq!(gaps.all(), lost(50, 1), "inside the other");
        gaps.add(140, 30);
        assert_eq!(gaps.all(), lost(70, 1), "over its end");
        gaps.add(170, 5);
        assert_eq!(gaps.all(), lost(75, 2), "right behind it");
        assert_eq!(gaps.from(0), gaps.all());
    }

    #[test]
    fn gaps_past_the_end_are_not_of_the_capture() {
        let mut gaps = Gaps::default();
        for at in [10, 100, 200] {
            gaps.add(at, 20);
        }
        gaps.end_at(220);
        assert_eq!(gaps.all(), lost(60, 3), "the last one ends with it");
        gaps.end_at(105);
        assert_eq!((gaps.all(), gaps.from(0)), (lost(25, 2), lost(25, 2)));
        gaps.end_at(100);
        assert_eq!(gaps.all(), lost(20, 1), "the first sample after the end");
    }

    #[test]
    fn a_sample_touches_the_gap_it_is_in_or_right_behind() {
        let mut gaps = Gaps::default();
        gaps.add(10, 5);
        gaps.add(15, 5);
        for (at, gap) in [(9, None), (10, Some(10..15)), (15, Some(10..15)), (20, Some(15..20)), (21, None)] {
            assert_eq!(gaps.touching(at), gap, "{at}");
        }
    }

    #[test]
    fn a_gap_of_nothing_is_none_and_one_to_the_last_sample_there_is_ends_there() {
        let mut gaps = Gaps::default();
        gaps.add(5, 0);
        assert_eq!((gaps.all(), gaps.bytes()), (lost(0, 0), 0));
        gaps.add(Sample::MAX - 3, 100);
        assert_eq!(gaps.all(), lost(3, 1));
        assert!(gaps.bytes() > 0, "the capture guard counts them");
    }
}
