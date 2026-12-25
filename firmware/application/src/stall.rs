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

/// How long an endpoint has been armed with the same number.
#[derive(Debug, Clone, Copy, Default)]
pub struct Rests {
    armed: Option<u32>,
    ms: u32,
}

impl Rests {
    /// Whether that is [`NUDGE_MS`] or a multiple of it now, `passed_ms` after the last look.
    pub fn is_due(&mut self, passed_ms: u32, armed: Option<u32>) -> bool {
        if armed.is_none() || armed != self.armed {
            *self = Self { armed, ms: 0 };
            return false;
        }
        self.ms = self.ms.saturating_add(passed_ms);
        let due = self.ms >= NUDGE_MS;
        if due {
            self.ms = 0;
        }
        due
    }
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

/// With [`crate::failure::RESTARTS_SILENT`]: after this long without a word from the host, while
/// something waits for it, the USB 3 block is started again. Before a stream is given up, which
/// would halt an endpoint of a block that may be stuck.
pub const SILENT_MS: u32 = 1_000;
const _: () = assert!(SILENT_MS < GIVE_UP_MS);

/// How long nothing was heard while something waited for the host. A program that is frozen looks
/// the same from here as a block that is stuck.
#[derive(Debug, Clone, Copy, Default)]
pub struct Silence {
    waits: Option<(u32, u32)>,
    ms: u32,
}

impl Silence {
    /// So much time passed. `waits` names what is armed for the host, so that it changes with every
    /// packet taken, or is `None`; `heard` says that an endpoint had an event since the last call.
    /// Returns whether the silence has lasted long enough.
    pub fn lasts(&mut self, passed_ms: u32, waits: Option<(u32, u32)>, heard: bool) -> bool {
        let quiet = !heard && waits.is_some() && waits == self.waits;
        self.ms = if quiet { self.ms.saturating_add(passed_ms) } else { 0 };
        self.waits = waits;
        self.ms >= SILENT_MS
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_silence_counts_only_while_something_waits_and_nothing_is_heard() {
        let mut silence = Silence::default();
        for _ in 0..60_000 {
            assert!(!silence.lasts(1, None, false), "an idle host is not silent");
        }
        let burst = Some((7, 4));
        for _ in 0..SILENT_MS {
            assert!(!silence.lasts(1, burst, false));
        }
        assert!(silence.lasts(1, burst, false));
        // a packet taken, another burst, or an event of any endpoint starts it again
        for (waits, heard) in [(Some((7, 3)), false), (Some((8, 3)), false), (Some((8, 3)), true)] {
            assert!(!silence.lasts(SILENT_MS, waits, heard), "{waits:?}, {heard}");
        }
        assert!(!silence.lasts(SILENT_MS - 1, Some((8, 3)), false));
        assert!(silence.lasts(1, Some((8, 3)), false));
    }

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

    #[test]
    fn an_endpoint_that_rests_is_due_every_few_milliseconds_until_its_number_moves() {
        let mut rests = Rests::default();
        assert!(!rests.is_due(100, None), "nothing is armed");
        let mut due = |armed, looks| (0..looks).filter(|_| rests.is_due(1, armed)).count();
        assert_eq!(due(Some(3), 5), 0, "the first look only sees the number");
        assert_eq!(due(Some(3), 1), 1);
        assert_eq!(due(Some(3), 10), 2, "again and again");
        assert_eq!(due(Some(4), 5), 0, "a command came");
        assert_eq!(due(None, 9), 0);
    }
}
