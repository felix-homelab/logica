//! What a relay makes of what the HSPI block says of the frames that come, where one look is not enough
//! to end a capture: a frame that is reported as damaged ([`Doubt`]), and a buffer that is not the one
//! the good frames say ([`Buffers`]).
//!
//! A frame that is really damaged is lost: the design does not send it again and the block does not
//! count it, so the receive number stands and every later frame has a wrong one. But the block also
//! reports one, seldom, when a frame to the design goes out beside the relay, and the block that was
//! due then comes with the right number (measured on a DLA-32 Plus, #484). Why was not measured. One
//! way: both ends ask at once, and the design takes its request back and sends the block again under
//! the same number.
//!
//! While a frame comes in, the buffer bit of the receive sequence register moves before the number
//! (measured there too). A trial image that ended a relay when they did not fit in two reads ended
//! every capture at its first frame.
//!
//! So only what stands ends a relay: the same value for [`STANDS_MS`], with no good frame meanwhile
//! and nothing on its way from the design ([`Rest`]). While frames come, the driver finds a block
//! that is not in its place, by its number and checksum.

use crate::hspi::{SC_NUMBER, STATUS_NUMBER};

/// So long a value has to stand, in milliseconds, before it ends a relay. A frame, and a block that
/// gave way and comes again, take microseconds.
pub const STANDS_MS: u32 = 1;

/// Whether `ticks_per_ms` of a timer that counts down say that `since` is long enough ago at `at`.
const fn stood(since: u32, at: u32, ticks_per_ms: u32) -> bool {
    since.wrapping_sub(at) >= STANDS_MS * ticks_per_ms
}

/// What the link shows beside the receive sequence register, read after it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rest {
    /// The FPGA neither sends nor asks to.
    pub quiet: bool,
    /// The block's status of the last frame. It stays when the flags are cleared.
    pub status: u8,
}

/// What is known of a frame that was reported as damaged.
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
}

impl Doubt {
    /// The block reported a damaged frame, and its receive sequence register was `sequence` after
    /// that. The timer reads `at`; `open` is the doubt from before.
    #[cold]
    pub fn new(sequence: u8, at: u32, open: Option<Self>) -> Self {
        let number = sequence & SC_NUMBER;
        open.filter(|open| open.number == number).unwrap_or(Self { number, since: at })
    }

    /// Looks again: `sequence` is the receive sequence register now. It is lost when the last frame that
    /// came had a wrong number and nothing moves any more. While nothing follows, as before a
    /// trigger, it stays open: nobody can tell.
    #[cold]
    pub fn look(&self, sequence: u8, rest: Rest, at: u32, ticks_per_ms: u32) -> Verdict {
        if sequence & SC_NUMBER != self.number {
            Verdict::Arrived
        } else if rest.quiet && rest.status & STATUS_NUMBER != 0 && stood(self.since, at, ticks_per_ms) {
            Verdict::Lost
        } else {
            Verdict::Open
        }
    }
}

/// Whether the block is at the buffer that the good frames say, from looks a millisecond apart, and what
/// was seen when it was not.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Buffers {
    /// The register's value that does not fit, how many good frames had come, and the timer when that
    /// was first seen.
    open: Option<(u8, u32, u32)>,
    pub looks: u32,
    /// How many of them found a value that did not fit and was gone at the next one.
    pub gone: u32,
    /// The first one, with the value that came next in the upper byte.
    pub first: Option<u16>,
}

impl Buffers {
    /// Looks at the receive sequence register: whether `sequence` is `turned`, so that its buffer is
    /// not the one the good frames say. `received` is the count of good frames, which tells a value
    /// that stands from one that has come round again. `next` waits a moment for the value after
    /// the first that does not fit, which says whether the number or the buffer moved first.
    /// Returns whether it has stood for [`STANDS_MS`].
    pub fn look(
        &mut self,
        sequence: u8,
        turned: bool,
        received: u32,
        at: u32,
        ticks_per_ms: u32,
        next: impl FnOnce() -> u8,
    ) -> bool {
        self.looks = self.looks.wrapping_add(1);
        if let Some((value, frames, since)) = self.open {
            if turned && (value, frames) == (sequence, received) {
                return stood(since, at, ticks_per_ms);
            }
            self.gone = self.gone.wrapping_add(1);
        }
        self.open = turned.then_some((sequence, received, at));
        if turned && self.first.is_none() {
            self.first = Some(u16::from_le_bytes([sequence, next()]));
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hspi::STATUS_CRC;

    const MS: u32 = 1_000;
    const WRONG_NUMBER: Rest = Rest { quiet: true, status: STATUS_NUMBER };

    #[test]
    fn a_block_that_comes_again_under_its_number_ends_the_doubt() {
        // the timer wraps meanwhile
        let doubt = Doubt::new(15, 5, None);
        assert_eq!(doubt.look(15, WRONG_NUMBER, 0, MS), Verdict::Open);
        // number 15 came: the next is 0
        assert_eq!(doubt.look(0x10, WRONG_NUMBER, 0u32.wrapping_sub(9_000), MS), Verdict::Arrived);
    }

    #[test]
    fn a_lost_block_is_told_by_the_one_after_it_and_a_number_that_stands() {
        let first = Doubt::new(7, 50_000, None);
        // alone it can be either, however long nothing comes
        assert_eq!(first.look(7, Rest { quiet: true, status: STATUS_CRC }, 1, MS), Verdict::Open);
        // the one after it is reported too, and the time goes on from the first
        let second = Doubt::new(7, 49_900, Some(first));
        assert_eq!(second.look(7, WRONG_NUMBER, 49_001, MS), Verdict::Open);
        assert_eq!(second.look(7, WRONG_NUMBER, 49_000, MS), Verdict::Lost);
        let both = Rest { status: STATUS_CRC | STATUS_NUMBER, ..WRONG_NUMBER };
        assert_eq!(second.look(7, both, 49_000, MS), Verdict::Lost);
    }

    #[test]
    fn a_status_of_a_moment_ends_nothing() {
        let doubt = Doubt::new(7, 50_000, None);
        // the block that was due is still on its way, or the status has gone
        for rest in [Rest { quiet: false, ..WRONG_NUMBER }, Rest { quiet: true, status: 0 }] {
            assert_eq!(doubt.look(7, rest, 1, MS), Verdict::Open);
        }
        assert_eq!(doubt.look(8, Rest { quiet: true, status: 0 }, 0, MS), Verdict::Arrived);
    }

    #[test]
    fn a_report_after_a_good_block_is_a_new_doubt() {
        let first = Doubt::new(7, 50_000, None);
        assert_eq!(Doubt::new(0x18, 9, Some(first)), Doubt::new(8, 9, None));
    }

    #[test]
    fn a_value_that_comes_round_again_does_not_stand() {
        // the buffer first, then the number; and the other way round
        for (between, next) in [(0x10u8, 0x11u8), (0x01, 0x11)] {
            let mut buffers = Buffers::default();
            // sixteen good frames in each two milliseconds, and each look meets the same moment
            for look in 0..200u32 {
                let at = 100_000u32.wrapping_sub(look * 2 * MS);
                assert!(!buffers.look(between, true, look * 16, at, MS, || next), "{look}");
            }
            // the last one still stands
            assert_eq!((buffers.looks, buffers.gone), (200, 199));
            assert_eq!(buffers.first, Some(u16::from_le_bytes([between, next])));
        }
    }

    #[test]
    fn a_wrong_buffer_that_stands_is_told_and_one_that_goes_is_counted() {
        let mut buffers = Buffers::default();
        let never = || unreachable!("only the first is waited for");
        assert!(!buffers.look(0x11, false, 1, 2_000, MS, never));
        // the timer wraps meanwhile
        assert!(!buffers.look(0x12, true, 2, 500, MS, || 0x12));
        assert!(!buffers.look(0x12, true, 2, 500u32.wrapping_sub(999), MS, never));
        assert!(buffers.look(0x12, true, 2, 500u32.wrapping_sub(1_000), MS, never));
        assert_eq!((buffers.gone, buffers.first), (0, Some(0x1212)));
        assert!(!buffers.look(0x02, false, 2, 500u32.wrapping_sub(1_100), MS, never));
        assert!(!buffers.look(0x13, false, 3, 500u32.wrapping_sub(2_200), MS, never));
        assert_eq!((buffers.looks, buffers.gone, buffers.first), (6, 1, Some(0x1212)));
    }
}
