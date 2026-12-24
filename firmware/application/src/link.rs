//! Which USB link the firmware is on, and when it changes. The firmware starts on USB 3 by
//! itself, falls back to USB 2, and always leaves a way to the bootloader.
//!
//! No registers and no clock here: the chip's loop says how much time passed and what it saw
//! ([`Seen`]) and does what [`Link::turn`] answers ([`Go`]). A device is never on both links.
//!
//! - **Enumerated** means that a computer has set the device up: it gave it an address and read
//!   its configuration. Whether a program speaks to it does not matter. The stay then has no time
//!   limit; every command is taken, also the way into the bootloader.
//! - **Not enumerated** always has a time limit. USB 3: [`HOST_MS`] when nothing at the other end
//!   speaks USB 3, else [`ENUMERATE_MS`]. USB 2: [`USB2_MS`], then USB 3 again.
//! - **A link that is lost** is tried again on USB 3, [`TRIES`] times within [`MEND_MS`], then
//!   USB 2. The tries are only given back by a stay of [`HELD_MS`], so a link that comes and goes
//!   ends on USB 2.
//! - **Told to be on USB 2** (`usb3 leave`, and after every try of the bench) it stays off USB 3
//!   until it is told to stay there or is unplugged.
//! - **A computer that comes back** (it slept, or was off) may find the device in one of the
//!   moments on USB 2. So when nobody was there (USB 2 was left without an enumeration, or a
//!   lost USB 3 link ended with no computer asking), the next computer that enumerates it on
//!   USB 2 is given one more look for USB 3, [`LOOK_AGAIN_MS`] after, if no command came until
//!   then; [`LOOKS`] looks at most without a stay that held. Plugged into a port that only does
//!   USB 2, it does not switch at all; a computer with only USB 2 that comes back sees it go
//!   and come once.
//! - **Last way out:** a computer that keeps trying and could not enumerate it on either link for
//!   [`FAILING_MS`] gets the bootloader, which has a USB 2 stack of its own.
//!
//! The times are proposals, to be set on the device.

/// How long USB 3 waits for something at the other end that speaks USB 3.
pub const HOST_MS: u32 = 300;
/// How long a computer that is there may take to enumerate the device on USB 3.
pub const ENUMERATE_MS: u32 = 3_000;
/// How long USB 2 waits to be enumerated.
pub const USB2_MS: u32 = 5_000;
/// How often a lost link is tried again, and within which time the last try starts.
pub const TRIES: u8 = 3;
pub const MEND_MS: u32 = 5_000;
/// How long after a computer enumerated it on USB 2 the firmware looks for USB 3 again. A
/// program that speaks before that keeps the device where it is.
pub const LOOK_AGAIN_MS: u32 = 200;
/// How many such looks are made at most until USB 3 holds or the computer goes.
pub const LOOKS: u8 = 3;
/// A stay this long has held: the next loss has all its tries again.
pub const HELD_MS: u32 = 10_000;
/// How long a computer may try in vain before the bootloader gets its turn.
pub const FAILING_MS: u32 = 60_000;
/// A computer that did nothing for this long has stopped trying: it sleeps, or it is gone.
/// Longer than a round through both links with every try, so that one which fails is not missed.
pub const STOPPED_MS: u32 = 20_000;
/// The computer still asks for things after it has read the configuration. So long after that,
/// or at the first command, the firmware may be busy with something else for a few milliseconds.
pub const SETTLED_MS: u32 = 1_000;
/// Off both links between two stays, so that the computer sees the device go.
pub const GAP_MS: u32 = 100;

/// What a computer has done to set the device up on the link it is on, from the control endpoint.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Host {
    addressed: bool,
    read: bool,
    tried: bool,
}

impl Host {
    /// The computer reset the device: it sets it up from the beginning.
    pub fn reset(&mut self) {
        *self = Self { tried: true, ..Self::default() };
    }

    /// The link is no use any more until the computer resets it.
    pub fn gone(&mut self) {
        (self.addressed, self.read) = (false, false);
    }

    /// A request came on the control endpoint.
    pub fn request(&mut self, setup: &[u8; 8]) {
        self.tried = true;
        // "get descriptor", the configuration
        self.read |= self.addressed && setup[..2] == [0x80, 6] && setup[3] == 2;
    }

    /// The device has taken the address the computer gave it.
    pub fn addressed(&mut self) {
        self.addressed = true;
    }

    pub fn enumerated(&self) -> bool {
        self.addressed && self.read
    }

    /// Whether a computer did something since the last call.
    pub fn take_tried(&mut self) -> bool {
        core::mem::take(&mut self.tried)
    }
}

/// What the chip saw of the link it is on.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Seen {
    /// Something that speaks USB 3 is at the other end. Not for USB 2.
    pub present: bool,
    /// A computer reset the device or sent it a request since the last look. A termination alone
    /// does not count: a sleeping computer and a hub without one show that too.
    pub tried: bool,
    pub enumerated: bool,
    /// A command came since the last look.
    pub spoken: bool,
    /// The other end went away, or the link did not train.
    pub lost: bool,
}

/// What the chip is to do: start this link afresh, or restart into the bootloader.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Go {
    Usb3,
    Usb2,
    Bootloader,
}

/// Why the device is on USB 2, for the describe reply.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    /// Nothing at the other end speaks USB 3.
    NoHost,
    /// The link came up and was not enumerated, or was lost too often.
    DidNotHold,
    Asked,
}

/// Which link the device is on, and since when.
#[derive(Debug, Clone, Copy)]
pub struct Link {
    usb3: bool,
    /// Told to be on USB 2.
    held: bool,
    why: Option<Why>,
    /// How long it has been waiting to be enumerated, or enumerated for how long.
    waiting_ms: u32,
    enumerated_ms: Option<u32>,
    /// It was enumerated at some time in this stay; a computer has tried in this stay.
    used: bool,
    trying: bool,
    settled: bool,
    newly_settled: bool,
    /// A program has spoken in this stay.
    spoken: bool,
    /// Nobody was there since USB 3 was last looked for with a computer, and how many looks
    /// that has led to.
    look_again: bool,
    looks: u8,
    /// The tries used up, and how long ago the link was lost while it is being tried again.
    tries: u8,
    lost_ms: Option<u32>,
    /// How long a computer has been trying in vain, and when one last did something.
    failing_ms: Option<u32>,
    idle_ms: u32,
}

impl Link {
    /// The link at the start: USB 3, or USB 2 after a try of the bench that ended in a reset.
    pub const fn start(held: bool) -> (Self, Go) {
        let link = Self {
            usb3: !held,
            held,
            why: if held { Some(Why::Asked) } else { None },
            waiting_ms: 0,
            enumerated_ms: None,
            used: false,
            trying: false,
            settled: false,
            newly_settled: false,
            spoken: false,
            look_again: false,
            looks: 0,
            tries: 0,
            lost_ms: None,
            failing_ms: None,
            idle_ms: 0,
        };
        (link, if held { Go::Usb2 } else { Go::Usb3 })
    }

    /// The command to go to USB 3 and stay there.
    pub fn stay(&mut self) -> Go {
        self.held = false;
        self.asked(true)
    }

    /// The command to go to USB 2, or the end of a try, which leaves the device there.
    pub fn leave(&mut self) -> Go {
        self.held = true;
        self.why = Some(Why::Asked);
        self.asked(false)
    }

    fn asked(&mut self, usb3: bool) -> Go {
        (self.tries, self.lost_ms, self.failing_ms) = (0, None, None);
        (self.look_again, self.looks) = (false, 0);
        self.go(usb3)
    }

    /// Why the device is on USB 2; `None` on USB 3.
    pub fn why(&self) -> Option<Why> {
        if self.usb3 { None } else { self.why }
    }

    /// Whether the link needs the firmware at once: nothing that takes milliseconds may run. On
    /// USB 3 from its start until the computer is done with it, on USB 2 from the computer's
    /// first sign.
    pub fn setting_up(&self) -> bool {
        !self.settled && (self.usb3 || self.trying)
    }

    /// Whether a computer has finished setting the device up, once for each time it did.
    pub fn take_settled(&mut self) -> bool {
        core::mem::take(&mut self.newly_settled)
    }

    /// Lets this much time pass with what was seen in it. Gives what to do when the stay is over.
    pub fn turn(&mut self, passed_ms: u32, seen: Seen) -> Option<Go> {
        self.idle_ms = self.idle_ms.saturating_add(passed_ms);
        self.lost_ms = self.lost_ms.map(|ms| ms.saturating_add(passed_ms));
        self.failing_ms = self.failing_ms.map(|ms| ms.saturating_add(passed_ms));
        if seen.tried {
            self.idle_ms = 0;
            self.trying = true;
            self.failing_ms.get_or_insert(0);
        }
        if seen.enumerated && !seen.lost {
            let ms = self.enumerated_ms.map_or(0, |ms| ms.saturating_add(passed_ms));
            self.enumerated_ms = Some(ms);
            self.used = true;
            (self.waiting_ms, self.lost_ms, self.failing_ms) = (0, None, None);
            self.spoken |= seen.spoken;
            // on USB 3 there is nothing to look for any more
            self.look_again &= !self.usb3;
            if self.look_again && !self.held && !self.spoken && self.looks < LOOKS && ms >= LOOK_AGAIN_MS {
                (self.look_again, self.looks) = (false, self.looks + 1);
                return Some(self.go(true));
            }
            if !self.settled && (seen.spoken || ms >= SETTLED_MS) {
                (self.settled, self.newly_settled) = (true, true);
            }
            if ms >= HELD_MS {
                self.tries = 0;
                if self.usb3 {
                    self.looks = 0;
                }
            }
            return None;
        }
        (self.enumerated_ms, self.settled, self.newly_settled) = (None, false, false);
        self.waiting_ms = self.waiting_ms.saturating_add(passed_ms);
        if self.idle_ms >= STOPPED_MS {
            self.failing_ms = None;
        }
        if self.failing_ms.is_some_and(|ms| ms >= FAILING_MS) {
            return Some(Go::Bootloader);
        }
        let limit = match (self.usb3, seen.present) {
            (true, false) => HOST_MS,
            (true, true) => ENUMERATE_MS,
            (false, _) => USB2_MS,
        };
        let lost = self.usb3 && seen.lost;
        if !lost && self.waiting_ms < limit {
            return None;
        }
        if !self.usb3 {
            // nobody there for the whole stay
            (self.look_again, self.looks) = (true, 0);
            return Some(self.go(!self.held));
        }
        // a link that was good for something, or is already being tried again
        if lost || self.used || self.lost_ms.is_some() {
            let since = *self.lost_ms.get_or_insert(0);
            if self.tries < TRIES && since < MEND_MS {
                self.tries += 1;
                return Some(self.go(true));
            }
        }
        let held_badly = seen.present || lost || self.used || self.lost_ms.is_some();
        self.why = Some(if held_badly { Why::DidNotHold } else { Why::NoHost });
        // a link that was lost and that no computer asked about any more: it may sleep
        self.look_again = !self.trying && (self.look_again || self.used || self.lost_ms.is_some());
        (self.tries, self.lost_ms) = (0, None);
        Some(self.go(false))
    }

    fn go(&mut self, usb3: bool) -> Go {
        self.usb3 = usb3;
        self.waiting_ms = 0;
        self.enumerated_ms = None;
        (self.used, self.trying, self.settled, self.newly_settled) = (false, false, false, false);
        self.spoken = false;
        if usb3 { Go::Usb3 } else { Go::Usb2 }
    }
}

#[cfg(test)]
mod tests;
