//! Whose event the USB 3 block reports, and an event that was lost behind another endpoint's.
//!
//! The block has one register that says a transaction has ended and on which endpoint
//! (`USB_STATUS`), and writing it clears what it says. While a stream runs, a burst can end
//! between the moment a command's event is read and the moment it is acknowledged, and the other
//! way round: the write then clears an event nobody has seen, and that endpoint stands still with
//! nothing armed until the host's transaction fails. How the block keeps two events is not
//! documented, so nothing here relies on it:
//!
//! - an event is acknowledged only while the register still names it ([`Event::is_named_by`]),
//! - and one that was lost all the same is found by the endpoint's sequence number, which moves
//!   with every packet ([`Late`]).
//!
//! Nothing here touches a register; `usb3_block.rs` does that with what this says, and the tests
//! run it against stand-ins for the block.

/// `USB_STATUS`: a transaction has ended; its endpoint, and whether it went to the host.
pub const TRANSACTION: u32 = 1 << 0;
pub const ENDPOINT: u32 = 7 << 8;
pub const TO_HOST: u32 = 1 << 12;

/// An endpoint and a direction, as `USB_STATUS` names them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Event(u32);

impl Event {
    pub const CONTROL_OUT: Self = Self(0);
    pub const CONTROL_IN: Self = Self(TO_HOST);
    pub const STREAM: Self = Self(1 << 8 | TO_HOST);
    pub const COMMAND: Self = Self(2 << 8);
    pub const REPLY: Self = Self(2 << 8 | TO_HOST);

    /// The event `status` names, when a transaction has ended.
    #[inline(always)]
    pub const fn of(status: u32) -> Option<Self> {
        if status & TRANSACTION == 0 { None } else { Some(Self(status & (ENDPOINT | TO_HOST))) }
    }

    /// Whether `status` still names this event, so that writing it clears this one and no other.
    #[inline(always)]
    pub const fn is_named_by(self, status: u32) -> bool {
        status & (TRANSACTION | ENDPOINT | TO_HOST) == TRANSACTION | self.0
    }

    /// Whether this event may be reported a second time: `before` its acknowledgement the register
    /// named another one, so that it was not written, or `after` it this one is still there,
    /// because another came just then and was cleared in its place.
    #[inline(always)]
    pub const fn may_repeat(self, before: u32, after: u32) -> bool {
        (before & TRANSACTION != 0 && !self.is_named_by(before)) || self.is_named_by(after)
    }
}

/// The packets that went since an arming, from the two sequence numbers (5 bits).
#[inline(always)]
pub const fn moved(now: u32, armed: u32) -> u32 {
    now.wrapping_sub(armed) & 0x1F
}

/// Looks at an endpoint at intervals ([`LOOK_US`]) for an arming that has ended without an event.
#[derive(Debug, Clone, Copy, Default)]
pub struct Late {
    seen: Option<u32>,
}

/// The time between two looks. A burst takes 13 to 17 µs and its event comes with its end, so one
/// that a second look still finds without an event has lost it. The relay's ring takes up what the
/// FPGA sends meanwhile.
pub const LOOK_US: u32 = 50;

impl Late {
    /// One look while no event waits. `place` names the arming and how far it got, `None` when
    /// nothing is armed or nothing of it has gone. True when it stood there at the last look too.
    pub fn look(&mut self, place: Option<u32>) -> bool {
        let late = place.is_some() && place == self.seen;
        self.seen = if late { None } else { place };
        late
    }
}

/// An endpoint of the commands (or of their replies) while a stream runs beside it.
#[derive(Debug, Clone, Copy, Default)]
pub struct Aside {
    /// The sequence number it was armed with; `None` when it is not armed.
    armed: Option<u32>,
    /// A second report of its last event may come ([`Event::may_repeat`]).
    repeats: bool,
    late: Late,
}

impl Aside {
    /// Armed with this sequence number.
    pub fn arm(&mut self, sequence: u32) {
        (self.armed, self.late) = (Some(sequence), Late::default());
    }

    /// Nothing is armed, or that is not known.
    pub fn disarm(&mut self) {
        (self.armed, self.late) = (None, Late::default());
    }

    /// Its event was acknowledged, with what [`Event::may_repeat`] says of that.
    pub fn acknowledged(&mut self, repeats: bool) {
        self.repeats = repeats;
    }

    /// Whether an event is only the second report of the last one: nothing has gone since.
    pub fn is_repeated(&mut self, sequence: u32) -> bool {
        core::mem::take(&mut self.repeats) && self.armed.is_none_or(|armed| moved(sequence, armed) == 0)
    }

    /// One look while no event waits: whether its packet has gone and the event was lost.
    pub fn is_late(&mut self, sequence: u32) -> bool {
        let gone = self.armed.map(|armed| moved(sequence, armed)).filter(|&gone| gone != 0);
        self.late.look(gone)
    }
}

#[cfg(test)]
mod tests;
