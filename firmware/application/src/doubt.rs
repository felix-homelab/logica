//! What a relay makes of a frame that the HSPI block reports as damaged, with a wrong CRC or number.
//!
//! A frame that is really damaged is lost: the design does not send it again and the block does not
//! count it, so the receive number stands and every later frame has a wrong one. But the block also
//! reports one, seldom, when a frame to the design goes out beside the relay, and the block that was
//! due then comes with the right number (seen on a DLA-32 Plus, #484). Most likely both ends asked at
//! once: the design takes its request back then and sends the block again under the same number.
//!
//! So the report alone ends nothing. The receive number says which it was: it moves on only for a
//! good frame with the number that was due, and at most two frames are on their way, too few for the
//! number to come round.

use crate::hspi::{SC_NUMBER, STATUS_NUMBER};

/// So long the number has to stand, in milliseconds, before a frame counts as lost. The design sends
/// a block that gave way as soon as ours is through, which takes microseconds.
pub const STANDS_MS: u32 = 1;

/// A report of the block: the status, and the receive sequence register read after it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Report {
    pub status: u8,
    pub sequence: u8,
}

impl Report {
    /// As a number that is never 0, for a place that is one word.
    pub const fn to_word(self) -> u32 {
        u32::from_le_bytes([self.status, self.sequence, 0, 1])
    }

    /// `None` for 0.
    pub const fn from_word(word: u32) -> Option<Self> {
        let [status, sequence, ..] = word.to_le_bytes();
        if word == 0 { None } else { Some(Self { status, sequence }) }
    }

    /// This report after `before`, neither of which was looked at yet.
    #[must_use]
    pub const fn after(self, before: Option<Self>) -> Self {
        match before {
            Some(before) if (before.sequence ^ self.sequence) & SC_NUMBER == 0 => {
                Self { status: self.status | STATUS_NUMBER, ..self }
            }
            _ => self,
        }
    }
}

/// What is known of the frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// Not yet: the number stands.
    Open,
    /// The block that was due has come.
    Arrived,
    /// It is lost, and nothing that comes later can be passed on.
    Lost,
}

/// A frame that was reported as damaged.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Doubt {
    number: u8,
    /// The timer when it was reported; it counts down.
    since: u32,
    /// A later frame came with a wrong number.
    followed: bool,
}

impl Doubt {
    /// The block reported `report` at the timer's reading `at`; `open` is the doubt from before.
    #[cold]
    pub fn new(report: Report, at: u32, open: Option<Self>) -> Self {
        let number = report.sequence & SC_NUMBER;
        let wrong_number = report.status & STATUS_NUMBER != 0;
        match open {
            Some(open) if open.number == number => Self { followed: true, ..open },
            _ => Self { number, since: at, followed: wrong_number },
        }
    }

    /// Looks again: `sequence` is the receive sequence register now. While nothing follows, as before a
    /// trigger, it stays open: nobody can tell.
    #[cold]
    pub fn look(&self, sequence: u8, at: u32, ticks_per_ms: u32) -> Verdict {
        if sequence & SC_NUMBER != self.number {
            Verdict::Arrived
        } else if self.followed && self.since.wrapping_sub(at) >= STANDS_MS * ticks_per_ms {
            Verdict::Lost
        } else {
            Verdict::Open
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hspi::STATUS_CRC;

    const MS: u32 = 1_000;

    fn report(status: u8, sequence: u8) -> Report {
        Report { status, sequence }
    }

    #[test]
    fn a_block_that_comes_again_under_its_number_ends_the_doubt() {
        for status in [STATUS_CRC, STATUS_NUMBER] {
            // the timer wraps meanwhile
            let doubt = Doubt::new(report(status, 15), 5, None);
            assert_eq!(doubt.look(15, 0, MS), Verdict::Open);
            // number 15 came: the next is 0
            assert_eq!(doubt.look(0x10, 0u32.wrapping_sub(9_000), MS), Verdict::Arrived);
        }
    }

    #[test]
    fn a_lost_block_is_told_by_the_one_after_it_and_a_number_that_stands() {
        let first = Doubt::new(report(STATUS_CRC, 7), 50_000, None);
        // alone it can be either, however long nothing comes
        assert_eq!(first.look(7, 1, MS), Verdict::Open);
        let second = Doubt::new(report(STATUS_NUMBER, 7), 49_900, Some(first));
        assert_eq!(second.look(7, 49_001, MS), Verdict::Open);
        assert_eq!(second.look(7, 49_000, MS), Verdict::Lost);
        // both before the first look
        for only in [report(STATUS_NUMBER, 7), report(STATUS_CRC, 7).after(Some(report(STATUS_CRC, 7)))] {
            assert_eq!(Doubt::new(only, 50_000, None).look(7, 49_000, MS), Verdict::Lost);
        }
    }

    #[test]
    fn a_report_after_a_good_block_is_a_new_doubt() {
        let first = Doubt::new(report(STATUS_CRC, 7), 50_000, None);
        assert_eq!(
            Doubt::new(report(STATUS_CRC, 8), 9, Some(first)),
            Doubt::new(report(STATUS_CRC, 8), 9, None)
        );
        let later = report(STATUS_CRC, 8);
        assert_eq!(later.after(Some(report(STATUS_CRC, 7))), later);
    }

    #[test]
    fn a_report_goes_through_a_word() {
        assert_eq!(Report::from_word(0), None);
        for one in [report(0, 0), report(STATUS_CRC, 0x1F)] {
            assert_eq!(Report::from_word(one.to_word()), Some(one));
        }
    }
}
