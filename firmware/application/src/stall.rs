//! When a stream that waits is told of again, and when it is given up. Only a burst that is
//! armed and not taken counts: a relay with nothing to send, as while a capture waits for its
//! trigger, waits as long as the host wants. Nothing here touches a register; `usb3_block.rs`
//! looks every [`NUDGE_MS`] and does what this says, and the tests run it on the computer.

/// The host is told again after this long without it taking anything.
pub const NUDGE_MS: u32 = 5;

/// After this long without a packet of an armed burst taken, a stream is given up.
pub const GIVE_UP_MS: u32 = 2000;

/// What to do with a stream at a look.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Look {
    /// No burst is armed: there is nothing to tell and nothing to give up.
    Leave,
    /// Tell the host again that the burst waits: a "ready" can be lost.
    TellAgain,
    /// The host has not taken the burst for [`GIVE_UP_MS`].
    GiveUp,
}

/// How long the armed burst has stood where it is.
#[derive(Debug, Clone, Copy, Default)]
pub struct Patience {
    place: Option<u32>,
    looks: u32,
}

impl Patience {
    /// One look, [`NUDGE_MS`] after the last. `armed` names the burst that is armed and what
    /// of it has not gone, so that it changes with every packet the host takes; `None` while
    /// no burst is armed.
    pub fn look(&mut self, armed: Option<u32>) -> Look {
        self.looks = if armed == self.place { self.looks.saturating_add(1) } else { 1 };
        self.place = armed;
        match armed {
            None => Look::Leave,
            Some(_) if self.looks >= GIVE_UP_MS / NUDGE_MS => Look::GiveUp,
            Some(_) => Look::TellAgain,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TWO_SECONDS: u32 = GIVE_UP_MS / NUDGE_MS;

    #[test]
    fn a_wait_of_a_minute_with_nothing_armed_ends_nothing_and_the_blocks_still_come() {
        let mut patience = Patience::default();
        for _ in 0..60_000 / NUDGE_MS {
            assert_eq!(patience.look(None), Look::Leave);
        }
        // the trigger fires: the first burst has the whole two seconds
        for _ in 1..TWO_SECONDS {
            assert_eq!(patience.look(Some(16)), Look::TellAgain);
        }
        // and the host takes it at the last moment, then the next
        assert_eq!(patience.look(Some(1 << 5 | 16)), Look::TellAgain);
        assert_eq!(patience.look(None), Look::Leave);
    }

    #[test]
    fn a_host_that_stops_reading_an_armed_burst_is_given_up_after_two_seconds() {
        let mut patience = Patience::default();
        for _ in 1..TWO_SECONDS {
            assert_eq!(patience.look(Some(16)), Look::TellAgain);
        }
        assert_eq!(patience.look(Some(16)), Look::GiveUp);
    }

    #[test]
    fn every_packet_taken_and_every_time_without_a_burst_starts_the_count_again() {
        let mut patience = Patience::default();
        for waiting in [16, 9, 3] {
            for _ in 1..TWO_SECONDS {
                assert_eq!(patience.look(Some(waiting)), Look::TellAgain);
            }
        }
        // the same place after a time with nothing armed is a new count
        assert_eq!(patience.look(None), Look::Leave);
        assert_eq!(patience.look(Some(3)), Look::TellAgain);
    }
}
