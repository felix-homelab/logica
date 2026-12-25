//! Whose event the USB 3 block reports, an event that was lost behind another endpoint's, and one
//! that is reported again.
//!
//! The block has one register that says a transaction has ended and on which endpoint
//! (`USB_STATUS`), and writing it clears what it says. While a stream runs, a burst can end
//! between the moment a command's event is read and the moment it is acknowledged, and the other
//! way round. How the block keeps two events is not documented: it may drop the older one, or show
//! either of them first. So:
//!
//! - an event is acknowledged only while the register names it ([`acknowledge`]);
//! - when the register still names one afterwards, whichever it is, an event of this endpoint may
//!   come again. One that does finds nothing gone, or a burst that is still on its way, and leaves
//!   what is armed alone;
//! - an endpoint whose packets have gone, by its sequence number, and that stays without an event is
//!   handled without one ([`Burst::look`], [`Aside::look`]). That also takes care of an event that
//!   was wrongly held for a second report, or wiped between the look at the register and the write.
//!
//! The order of the steps is here, and the registers behind [`Block`]: `usb3_block.rs` runs it on
//! the chip, the tests on stand-ins for the block.

use crate::failure::LATER_US;

/// The registers of the block that the handling of events touches. `event` names an endpoint and
/// a direction.
pub trait Block {
    /// `USB_STATUS`, and the write that clears the transaction it says.
    fn status(&mut self) -> u32;
    fn clear(&mut self);
    /// An endpoint's control register.
    fn control(&mut self, event: Event) -> u32;
    fn set_control(&mut self, event: Event, value: u32);
    /// Where an endpoint's data is.
    fn point(&mut self, event: Event, address: u32);
    /// Tells the host that an endpoint is ready.
    fn tell(&mut self, value: u32);
    /// The timer, and the ticks since a reading of it.
    fn now(&mut self) -> u32;
    fn since(&mut self, start: u32) -> u32;
}

/// The timer's ticks in a microsecond.
pub const TICKS_PER_US: u32 = 15;
/// The block is given this long to finish counting when an event finds fewer packets gone than
/// were armed: the event can come first.
pub const SETTLE_TICKS: u32 = 3 * TICKS_PER_US;
/// A register that names no event this long after an arming holds none from before it either.
const NOTHING_LEFT: u32 = 2 * SETTLE_TICKS;
/// A burst is not looked at for a lost event before it can have gone: it takes 13 to 17 µs.
const ON_ITS_WAY: u32 = 16 * TICKS_PER_US;
/// How long a burst that has gone whole stands without an event before that counts as lost, and
/// one that the host has stopped in the middle.
const WHOLE_STANDS: u32 = 5 * TICKS_PER_US;
const PART_STANDS: u32 = 50 * TICKS_PER_US;

/// The part of an endpoint's control register that holds its sequence number: kept when the
/// rest is cleared.
pub const SEQUENCE: u32 = 0x03E0_0000;
/// The part that counts the packets an endpoint still has a buffer or data for.
const PACKETS_LEFT: u32 = 0x1F << 16;
/// The bytes of a full packet.
const PACKET: u32 = 1024;
/// Full packets to send, with the bit the examples set whenever data is armed.
const SEND: u32 = (1 << 28) | (1 << 26) | PACKET;
/// "Ready" for the stream's endpoint; the number of packets is added.
const STREAM_READY: u32 = 0x7;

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
}

/// Acknowledges an endpoint's event, once the endpoint is quiet or armed with what the host has
/// not been told of yet. The register is written only while it names `event`, or the write would
/// clear another endpoint's. Returns whether the register names an event afterwards: then one of
/// this endpoint may be kept behind it, or not have been cleared, and be reported again.
#[inline(always)]
pub fn acknowledge(block: &mut impl Block, event: Event) -> bool {
    if event.is_named_by(block.status()) {
        block.clear();
    }
    block.status() & TRANSACTION != 0
}

/// The bench's variants of the order of steps (#356): without a look at whether the event is still
/// named; without the look after the clear; no second report is expected and nothing is searched
/// for (the three together are #227's order); the endpoint quiet before the clear; a look at the
/// control register after the clear.
pub const NO_NAME: u8 = 0x01;
pub const NOT_AFTER: u8 = 0x02;
pub const NEVER_UNSURE: u8 = 0x04;
pub const QUIET_FIRST: u8 = 0x08;
pub const READS_CONTROL: u8 = 0x10;
/// The variants' own code with the usual order, for the cost of the code itself.
pub const AS_USUAL: u8 = 0x20;
/// Nothing of the failure record is kept in the loop.
pub const NO_RECORD: u8 = 0x40;
/// The steps are timed and counted.
pub const TRACED: u8 = 0x80;

/// The packets that went since an arming, from the two sequence numbers (5 bits).
#[inline(always)]
pub const fn moved(now: u32, armed: u32) -> u32 {
    now.wrapping_sub(armed) & 0x1F
}

/// The stream's burst that is armed, as far as its events are concerned.
#[derive(Debug, Clone)]
pub struct Burst {
    /// Where it starts.
    base: u32,
    /// Its packets that have not gone, and the sequence number the next of them has.
    pub waiting: u32,
    sequence: u32,
    /// When it was armed, or the host told of it again.
    pub armed: u32,
    /// An event from before the arming may still come.
    repeats: bool,
    /// How much of it had gone when it was found without an event, and when that was.
    gone: Option<(u32, u32)>,
    /// How often one looked cut short and was whole a moment later.
    pub settled: u32,
    /// How often another event was there after one was acknowledged, and how often one was lost.
    pub crossed: u32,
    pub lost: u32,
    /// Since the arming an event was held for a second report; and how often one was at all.
    held: bool,
    pub holds: u32,
}

impl Burst {
    /// None is armed yet. An event of the stream before may still come.
    pub fn new(now: u32) -> Self {
        Self {
            base: 0,
            waiting: 0,
            sequence: 0,
            armed: now,
            repeats: true,
            gone: None,
            settled: 0,
            crossed: 0,
            lost: 0,
            held: false,
            holds: 0,
        }
    }

    /// An event of the stream's endpoint, or (`late`) what [`Self::look`] found without one. Gives
    /// the endpoint's control register when packets have gone, all of them or as many as the host
    /// took before it stopped. `None` for a second report of an event from before, which is
    /// acknowledged and changes nothing: the burst may be on its way.
    #[inline(always)]
    pub fn ended(&mut self, block: &mut impl Block, late: bool) -> Option<u32> {
        let control = block.control(Event::STREAM);
        self.ended_from(block, late, control)
    }

    /// [`Self::ended`], from a first reading of the control register.
    #[inline(always)]
    pub fn ended_from(&mut self, block: &mut impl Block, late: bool, first: u32) -> Option<u32> {
        let mut control = first;
        let mut went = moved(control >> 21, self.sequence);
        if went != self.waiting && !late {
            if went != 0 || !self.repeats {
                let from = block.now();
                while went != self.waiting && block.since(from) < SETTLE_TICKS {
                    control = block.control(Event::STREAM);
                    went = moved(control >> 21, self.sequence);
                }
            }
            if went == self.waiting {
                self.settled = self.settled.wrapping_add(1);
            } else if self.repeats {
                self.held = true;
                self.holds = self.holds.wrapping_add(1);
                self.acknowledge(block);
                return None;
            }
        } else if self.waiting == 0 {
            self.acknowledge(block);
            return None;
        }
        if late {
            // it may have been slow and not lost
            self.repeats = true;
            self.lost = self.lost.wrapping_add(1);
        }
        Some(control)
    }

    /// Whether the burst has gone whole, by the control register.
    #[inline(always)]
    pub fn is_whole(&self, control: u32) -> bool {
        moved(control >> 21, self.sequence) == self.waiting
    }

    /// The control register once two readings agree and `least` ticks have passed since `noticed`:
    /// right at an event the block's registers are not final. `None` when they do not agree.
    #[inline(always)]
    pub fn steady(&self, block: &mut impl Block, mut last: u32, noticed: u32, least: u32) -> Option<u32> {
        loop {
            let control = block.control(Event::STREAM);
            let waited = block.since(noticed);
            if control == last && waited >= least {
                return Some(control);
            }
            if waited >= least + SETTLE_TICKS {
                return None;
            }
            last = control;
        }
    }

    /// The burst has gone whole: arms the next with one write, acknowledges the event and only
    /// then tells the host, which is what it answers.
    #[inline(always)]
    pub fn follow(&mut self, block: &mut impl Block, control: u32, base: u32, packets: u32) {
        block.point(Event::STREAM, base);
        block.set_control(Event::STREAM, (control & SEQUENCE) | SEND | (packets << 16));
        self.acknowledge(block);
        block.tell(STREAM_READY | (packets << 6));
        self.armed = block.now();
        self.base = base;
        self.sequence = (control >> 21) & 0x1F;
        self.waiting = packets;
        self.gone = None;
        self.held = false;
    }

    /// The bench's variants of [`Self::follow`] (#356), by the bits of `order`; `mark` is called
    /// after each step. Gives whether an event was there right after the clear.
    #[inline(always)]
    pub fn follow_as<B: Block>(
        &mut self,
        block: &mut B,
        next: (u32, u32, u32),
        order: u8,
        mark: &mut impl FnMut(usize),
    ) -> bool {
        let (control, base, packets) = next;
        let armed = (control & SEQUENCE) | SEND | (packets << 16);
        let there;
        if order & QUIET_FIRST == 0 {
            block.point(Event::STREAM, base);
            block.set_control(Event::STREAM, armed);
            mark(3);
            there = self.clear_as(block, order, mark);
        } else {
            block.set_control(Event::STREAM, control & SEQUENCE);
            there = self.clear_as(block, order, mark);
            block.point(Event::STREAM, base);
            block.set_control(Event::STREAM, armed);
            mark(3);
        }
        block.tell(STREAM_READY | (packets << 6));
        self.armed = block.now();
        mark(6);
        self.base = base;
        self.sequence = (control >> 21) & 0x1F;
        self.waiting = packets;
        self.gone = None;
        self.held = false;
        there
    }

    #[inline(always)]
    fn clear_as<B: Block>(&mut self, block: &mut B, order: u8, mark: &mut impl FnMut(usize)) -> bool {
        if order & NO_NAME != 0 || Event::STREAM.is_named_by(block.status()) {
            block.clear();
        }
        mark(4);
        let mut there = false;
        if order & READS_CONTROL != 0 {
            let _ = block.control(Event::STREAM);
        }
        if order & NOT_AFTER == 0 {
            there = block.status() & TRANSACTION != 0;
            if there {
                self.repeats = true;
                self.crossed = self.crossed.wrapping_add(1);
            }
        }
        mark(5);
        there
    }

    /// [`Self::take`] in a variant.
    #[inline(always)]
    pub fn take_as(&mut self, block: &mut impl Block, control: u32, order: u8) {
        block.set_control(Event::STREAM, control & SEQUENCE);
        self.clear_as(block, order, &mut |_| {});
        self.waiting = self.waiting.saturating_sub(moved(control >> 21, self.sequence));
        self.sequence = (control >> 21) & 0x1F;
        self.gone = None;
    }

    /// No event from before is expected ([`NEVER_UNSURE`]).
    #[inline(always)]
    pub fn sure(&mut self) {
        self.repeats = false;
    }

    /// The packets that have gone by a reading of the control register.
    #[inline(always)]
    pub fn went(&self, control: u32) -> u32 {
        moved(control >> 21, self.sequence)
    }

    /// Makes the endpoint quiet, acknowledges the event and counts the packets that have gone.
    /// How many is taken from the sequence number, which the host has followed.
    #[inline(always)]
    pub fn take(&mut self, block: &mut impl Block, control: u32) {
        block.set_control(Event::STREAM, control & SEQUENCE);
        self.acknowledge(block);
        self.waiting = self.waiting.saturating_sub(moved(control >> 21, self.sequence));
        self.sequence = (control >> 21) & 0x1F;
        self.gone = None;
    }

    /// Arms a burst on a quiet endpoint and tells the host.
    #[inline(always)]
    pub fn start(&mut self, block: &mut impl Block, base: u32, packets: u32) {
        self.base = base;
        self.waiting = packets;
        self.arm(block, base);
    }

    /// Arms what the host left of a burst of `packets` when it stopped, from its own place.
    #[inline(always)]
    pub fn rest(&mut self, block: &mut impl Block, packets: u32) {
        self.arm(block, self.base + (packets - self.waiting) * PACKET);
    }

    /// Arms what waits of a burst of `packets` once more, with the same number, and tells the host
    /// ([`crate::failure::ARMS_AGAIN`]). `false` when a packet has gone: its event will come, or is
    /// found.
    pub fn again(&mut self, block: &mut impl Block, packets: u32) -> bool {
        let control = block.control(Event::STREAM);
        if self.waiting == 0 || moved(control >> 21, self.sequence) != 0 {
            return false;
        }
        block.set_control(Event::STREAM, control & SEQUENCE);
        self.rest(block, packets);
        true
    }

    /// Counts the one packet that is left of a burst as taken, and leaves the endpoint quiet with the
    /// number after it ([`crate::failure::LAST_WENT`]). `false` when it is not the only one left, or
    /// has gone by its number.
    pub fn last_went(&mut self, block: &mut impl Block) -> bool {
        let control = block.control(Event::STREAM);
        if self.waiting != 1 || moved(control >> 21, self.sequence) != 0 {
            return false;
        }
        self.sequence = (self.sequence + 1) & 0x1F;
        block.set_control(Event::STREAM, self.sequence << 21);
        (self.waiting, self.gone) = (0, None);
        self.lost = self.lost.wrapping_add(1);
        true
    }

    #[inline(always)]
    fn arm(&mut self, block: &mut impl Block, address: u32) {
        block.point(Event::STREAM, address);
        let kept = block.control(Event::STREAM) & SEQUENCE;
        self.sequence = kept >> 21;
        block.set_control(Event::STREAM, kept | SEND | (self.waiting << 16));
        block.tell(STREAM_READY | (self.waiting << 6));
        self.armed = block.now();
        self.gone = None;
        self.held = false;
    }

    #[inline(always)]
    fn acknowledge(&mut self, block: &mut impl Block) {
        if acknowledge(block, Event::STREAM) {
            self.repeats = true;
            self.crossed = self.crossed.wrapping_add(1);
        }
    }

    /// Whether [`Self::look`] is wanted now rather than at the next interval.
    #[inline(always)]
    pub fn is_unsure(&self) -> bool {
        self.repeats
    }

    /// The sequence number its next packet has, and whether an event from before may still come:
    /// for the record of a failure.
    pub fn stands(&self) -> (u32, bool) {
        (self.sequence, self.repeats)
    }

    /// [`Self::look`], and whether what it found is to be handled. Without `search`
    /// ([`crate::failure::NO_SEARCH`]) that is so only after an event was held, which nothing else
    /// would look after.
    #[inline(always)]
    pub fn finds(&mut self, block: &mut impl Block, search: bool) -> bool {
        self.look(block) && (search || self.held)
    }

    /// One look at the burst right after the register named no event: whether it has gone, or
    /// stands where the host stopped it, and its event was lost.
    #[inline(always)]
    pub fn look(&mut self, block: &mut impl Block) -> bool {
        let armed_for = block.since(self.armed);
        if armed_for >= NOTHING_LEFT {
            self.repeats = false;
        }
        if armed_for < ON_ITS_WAY || self.waiting == 0 {
            return false;
        }
        let went = moved(block.control(Event::STREAM) >> 21, self.sequence);
        match self.gone {
            _ if went == 0 => self.gone = None,
            Some((place, from)) if place == went => {
                let stands = if went == self.waiting { WHOLE_STANDS } else { PART_STANDS };
                return block.since(from) >= stands;
            }
            _ => self.gone = Some((went, block.now())),
        }
        false
    }
}

/// The time between two looks at the command's and the reply's endpoint ([`Aside::look`]).
pub const LOOK_US: u32 = 50;

/// The command's endpoint, or the reply's: one packet at a time.
#[derive(Debug, Clone, Copy, Default)]
pub struct Aside {
    /// The sequence number it was armed with; `None` when it is not armed.
    armed: Option<u32>,
    /// An event from before the arming may still come.
    repeats: bool,
    /// Its sequence number has been seen to move with a packet. Until then no event is held for a
    /// second report by it.
    counts: bool,
    /// The looks since the arming that found no event, up to 2, and whether the packet had gone at
    /// the last of them.
    looks: u8,
    gone: bool,
    /// Since the arming an event was held for a second report.
    held: bool,
}

impl Aside {
    /// Armed with this sequence number. An arming before it that is still open, as of a reply whose
    /// taking has not been noticed when the next command is answered, may still bring its event.
    pub fn arm(&mut self, sequence: u32) {
        self.repeats |= self.armed.is_some();
        (self.armed, self.looks, self.gone, self.held) = (Some(sequence & 0x1F), 0, false, false);
    }

    /// Nothing is armed.
    pub fn disarm(&mut self) {
        (self.armed, self.looks, self.gone, self.held) = (None, 0, false, false);
    }

    fn has_gone(&self, control: u32) -> bool {
        self.armed.is_some_and(|armed| moved(control >> 21, armed) != 0)
    }

    /// An event of this endpoint, or (`late`) what [`Self::look`] found without one: gives its
    /// control register. `None` for a second report of an event from before, which is acknowledged
    /// and changes nothing.
    pub fn ended(&mut self, block: &mut impl Block, event: Event, late: bool) -> Option<u32> {
        let mut control = block.control(event);
        if self.armed.is_some() {
            let from = block.now();
            while !self.has_gone(control) && block.since(from) < SETTLE_TICKS {
                control = block.control(event);
            }
        }
        let gone = self.has_gone(control);
        self.counts |= gone;
        if !gone && self.repeats && (self.counts || self.armed.is_none()) {
            self.held = true;
            acknowledge(block, event);
            return None;
        }
        // it may have been slow and not lost
        self.repeats |= late;
        Some(control)
    }

    /// Makes the endpoint quiet, which turns the host away, and acknowledges the event. Returns
    /// whether another event was there afterwards.
    pub fn take(&mut self, block: &mut impl Block, event: Event, control: u32) -> bool {
        block.set_control(event, control & SEQUENCE);
        let more = acknowledge(block, event);
        self.repeats |= more;
        self.disarm();
        more
    }

    /// Acknowledges an event that is handled later ([`Later`]). The endpoint turns the host away
    /// meanwhile, as its one packet has gone. Returns whether another event was there afterwards.
    pub fn put_off(&mut self, block: &mut impl Block, event: Event) -> bool {
        let more = acknowledge(block, event);
        self.repeats |= more;
        more
    }

    /// Looks again at the endpoint of an event that was just held ([`Self::ended`] gave `None`),
    /// for [`crate::failure::HELD_LOOKS_AGAIN`].
    pub fn look_again(&self, block: &mut impl Block, event: Event) -> Again {
        let from = block.now();
        loop {
            let control = block.control(event);
            if self.armed.is_none() || self.has_gone(control) {
                return Again::Nothing;
            }
            if control & PACKETS_LEFT != 0 {
                return Again::Tell;
            }
            if block.since(from) >= SETTLE_TICKS {
                return Again::Real(control);
            }
        }
    }

    /// Makes the endpoint quiet, to be armed once more ([`crate::failure::ARMS_AGAIN`]). `false` when
    /// it is not armed or its packet has gone: that is an event to handle.
    pub fn again(&self, block: &mut impl Block, event: Event) -> bool {
        let control = block.control(event);
        if self.armed.is_none() || self.has_gone(control) {
            return false;
        }
        block.set_control(event, control & SEQUENCE);
        true
    }

    /// The sequence number it is armed with, whether an event from before may still come, and
    /// whether its number has been seen to move: for the record of a failure.
    pub fn stands(&self) -> (Option<u32>, bool, bool) {
        (self.armed, self.repeats, self.counts)
    }

    /// [`Self::look`], and whether what it found is to be handled, as [`Burst::finds`].
    pub fn finds(&mut self, block: &mut impl Block, event: Event, search: bool) -> bool {
        self.look(block, event) && (search || self.held)
    }

    /// One look, [`LOOK_US`] after the last, right after the register named no event: whether the
    /// packet has gone and its event was lost.
    pub fn look(&mut self, block: &mut impl Block, event: Event) -> bool {
        self.looks = (self.looks + 1).min(2);
        if self.looks == 2 {
            self.repeats = false;
        }
        let gone = self.armed.is_some() && self.has_gone(block.control(event));
        core::mem::replace(&mut self.gone, gone) && gone
    }
}

/// What [`Aside::look_again`] found of a held event's endpoint.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Again {
    /// Nothing is armed, or its packet has gone by its number and [`Aside::look`] finds it.
    Nothing,
    /// It is armed: only the "ready" can have been lost.
    Tell,
    /// The block has no buffer there any more, though its number did not move: the event was no
    /// second report. The control register is given.
    Real(u32),
}

/// The events of endpoint 0 and of the command's and the reply's that wait until no burst of a
/// stream is out ([`crate::failure::BETWEEN_BURSTS`]).
#[derive(Debug, Clone, Copy, Default)]
pub struct Later {
    /// Endpoint 0's, with its control register as the event found it. One is enough: until it is
    /// handled nothing is armed there, and only a new request can come, which replaces the old.
    control: Option<(Event, u32)>,
    command: bool,
    reply: bool,
    since: u32,
}

impl Later {
    /// Keeps `event`, acknowledged at `now`.
    pub fn put(&mut self, event: Event, now: u32) {
        if !self.any() {
            self.since = now;
        }
        if event == Event::REPLY { self.reply = true } else { self.command = true }
    }

    /// Keeps an event of endpoint 0 and acknowledges it.
    pub fn put_control(&mut self, block: &mut impl Block, event: Event) {
        if !self.any() {
            self.since = block.now();
        }
        self.control = Some((event, block.control(event)));
        acknowledge(block, event);
    }

    /// The one of endpoint 0, which comes before the others: it can end what they belong to.
    pub fn take_control(&mut self) -> Option<(Event, u32)> {
        self.control.take()
    }

    #[inline(always)]
    pub fn any(&self) -> bool {
        self.command | self.reply | self.control.is_some()
    }

    pub fn has(&self, event: Event) -> bool {
        if event == Event::REPLY { self.reply } else { self.command }
    }

    /// Whether they are to be handled now: no burst is out, or they have waited long enough.
    pub fn is_due(&self, block: &mut impl Block, burst_out: bool) -> bool {
        self.any() && (!burst_out || block.since(self.since) >= LATER_US * TICKS_PER_US)
    }

    /// The others, a taken reply before the command that came after it. Both leave at once: one
    /// that is put back while they are handled, as a command that ends a relay is, stays for the
    /// next turn, after the design was told to stop.
    pub fn take(&mut self) -> impl Iterator<Item = Event> + use<> {
        let reply = core::mem::take(&mut self.reply).then_some(Event::REPLY);
        let command = core::mem::take(&mut self.command).then_some(Event::COMMAND);
        reply.into_iter().chain(command)
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }
}

#[cfg(test)]
mod tests;
