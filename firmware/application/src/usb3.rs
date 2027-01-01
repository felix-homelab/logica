//! The words of the chip's USB 3 link that need no register: what is kept of a try or a stay for
//! the host to read afterwards, what a try is to do, and what a stream is to send.
//!
//! A device must not be on USB 2 and USB 3 at once. So a try takes the firmware off USB 2,
//! switches the USB 3 block on, serves the link for a while, switches it off and comes back on
//! USB 2; a stay serves it until the link is to change (`link.rs`). Asked to, the control
//! endpoint answers and the computer enumerates the device. What happened is kept here and asked
//! for afterwards (`README.md`, "The USB 3 link"). The block itself is in `usb3_block.rs`.

/// The most events that are kept; more are counted.
pub const EVENTS: usize = 16;

/// Event kinds below this are bits of the link's flag register; from here on, bits of the
/// USB status register.
pub const USB_STATUS_EVENT: u8 = 0x40;

/// How a try ended. Flags of the reply, byte 4.
pub const TRIED: u8 = 0x01;
/// The link reported ready: it reached U0.
pub const LINK_READY: u8 = 0x02;
/// The host's port configuration packet arrived and was answered.
pub const CONFIGURED: u8 = 0x04;
/// The link ended in SS.Disabled: training failed.
pub const LINK_DISABLED: u8 = 0x08;
/// The block stayed busy when its power state was to be changed.
pub const STAYED_BUSY: u8 = 0x10;
/// A far-end termination was seen: something that speaks USB 3 is at the other end.
pub const HOST_PRESENT: u8 = 0x20;
/// The host gave the device an address, and it set the configuration.
pub const ADDRESSED: u8 = 0x40;
pub const SET_UP: u8 = 0x80;

/// Event kinds from here on are requests on the control endpoint: the request number in the
/// low six bits, or with [`DESCRIPTOR_EVENT`] the type of the descriptor that was asked for.
pub const REQUEST_EVENT: u8 = 0x80;
pub const DESCRIPTOR_EVENT: u8 = 0x40;

/// What a try does. Byte 3 of the command.
pub const MODE_LINK: u8 = 0;
/// Leave USB 2 and come back, without touching the USB 3 block and without resetting the
/// USB 2 block's engine: the way that does not come back.
pub const MODE_AWAY: u8 = 1;
/// The same, with the USB 2 block's engine reset on the way, as every other mode has it.
pub const MODE_AWAY_ENGINE_RESET: u8 = 2;
/// The same, coming back by a reset of the whole chip.
pub const MODE_AWAY_CHIP_RESET: u8 = 3;
/// Try the link and answer on the control endpoint, so that the host can enumerate the
/// device. Only the link's larger events and each kind of request are noted then.
pub const MODE_ENUMERATE: u8 = 4;
/// Go to USB 3 and stay there: the commands are taken on USB 3 from then on, as after the
/// start. The firmware goes back to USB 2 when it is told to, when nothing at the other end
/// speaks USB 3 or enumerates it, or when the link is lost and does not come back
/// ([`crate::link`]).
pub const MODE_STAY: u8 = 5;
/// Go back to USB 2 and stay off USB 3 until [`MODE_STAY`] or unplugging. Only on USB 3.
pub const MODE_LEAVE: u8 = 6;
/// Bring the link up several times in a row, the control endpoint answering, and note for
/// each time how it went: for finding out why some starts are unclean. The command's bytes 4
/// to 7 are the number of times (at most [`EVENTS`] are kept), the time off between them in
/// tenths of a second, and the link configuration to start with (0 for the usual one).
pub const MODE_SURVEY: u8 = 7;

pub const RECORD_SURVEY: u8 = 1;
pub const RECORD_LAST: u8 = 2;

/// Events of the control endpoint that are not a request: the host took the data, the host
/// ended the request, the host's data arrived, and an event nothing was waiting for.
pub const STAGE_IN_TAKEN: u8 = 0x70;
pub const STAGE_STATUS: u8 = 0x71;
pub const STAGE_DATA_OUT: u8 = 0x72;
pub const STAGE_UNEXPECTED: u8 = 0x73;
/// After the host stopped a burst of the stream, the block's count of unsent packets (the
/// low five bits) was not what the sequence number says (in place of the time).
pub const STREAM_MISCOUNTED: u8 = 0x20;
/// The stream's last burst has gone. In place of the time: how often the host stopped a
/// burst, as far as sixteen bits count.
pub const STREAM_ENDED: u8 = 0x75;
/// After the stream's end, in place of the time: the timer ticks from an arming to the
/// event that followed it, on average, and those from an event to the arming that answered.
pub const STREAM_AWAY_TICKS: u8 = 0x76;
pub const STREAM_BUSY_TICKS: u8 = 0x77;
/// After the stream's end, in place of the time: how often a burst looked cut short at its
/// event and was whole a moment later.
pub const STREAM_UNSETTLED: u8 = 0x78;
/// The stream was given up: the host took nothing of it for two seconds. The time is the
/// burst's number.
pub const STREAM_GIVEN_UP: u8 = 0x79;
/// The host started the stream's endpoint again (a cleared halt, or a new configuration)
/// while a stream ran, which ends the stream. The time is the burst's number.
pub const STREAM_RESET: u8 = 0x7A;
/// The host took nothing of the stream for a while and was told again that it waits. The
/// time is the burst's number.
pub const STREAM_NUDGED: u8 = 0x74;
/// After a relay's end, in place of the time: how often the HSPI block reported a frame with
/// a wrong CRC or number, or an overflow.
pub const STREAM_TROUBLE: u8 = 0x7B;
/// After a relay's end, in place of the time: how often a burst could have gone and its
/// frames had not all come yet.
pub const STREAM_STARVED: u8 = 0x7C;
/// After a relay's end, in place of the time: how often the buffer the HSPI block was at did not fit
/// its receive number and that went away by itself, out of how many looks, one a millisecond or less.
/// And, when there was one, the first such value of the receive sequence register, with the value that
/// came next in the upper byte. The kinds are bits of the link's flag register that
/// mean nothing.
pub const BUFFERS_GONE: u8 = 0x1D;
pub const BUFFERS_LOOKS: u8 = 0x1E;
pub const BUFFERS_FIRST: u8 = 0x1F;
/// After a stream's end, in place of the time and only when there were any: how often another
/// endpoint's event came while one was being acknowledged, and how often an endpoint's packets
/// had gone without an event, which was then handled without it ([`crate::events`]).
pub const EVENTS_CROSSED: u8 = 0x7D;
pub const EVENTS_LATE: u8 = 0x7E;
/// After a relay's end, in place of the time: how many of a thousand bursts were followed on the
/// short path, right at their event. The others cost the host's reads some microseconds each.
pub const STREAM_QUICK: u8 = 0x7F;

/// A survey's events: one per start. The kind says how it went, the time's top four bits when the
/// link was ready, in units of 4 ms (15 for 60 ms or more, or never), and its other twelve when
/// the link first went to Recovery after that, in units of 4 ms (`0xFFF` for never).
pub const START_READY: u8 = 0x01;
/// The link went to Recovery after it was ready.
pub const START_RECOVERY: u8 = 0x02;
pub const START_ADDRESSED: u8 = 0x04;
pub const START_SET_UP: u8 = 0x08;
/// The link went to SS.Inactive or was reset by the host.
pub const START_RESET: u8 = 0x10;

/// What the stream endpoint is to send: `bursts` bursts of `packets` packets of 1,024 bytes.
/// Without `relay` a test pattern: the bytes are 32-bit words, least significant byte first;
/// the first word of a burst is the burst's number from 0, every other word its place in the
/// burst. With `relay` the payloads of the frames that come from the FPGA, one in a packet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StreamTest {
    pub packets: u8,
    pub bursts: u32,
    pub relay: bool,
    /// The least time from a burst's end to the relay's arming of the next, in tenths of a
    /// microsecond: 0 for the firmware's own, which is also the least it takes (0.3 µs).
    pub arm_tenths: u8,
}

impl StreamTest {
    /// The least time from a burst's end to the relay's arming of the next, in ticks of a timer
    /// that counts `ticks_per_ms` a millisecond: what was asked for, and never less than
    /// 0.3 µs. An address written sooner after the event is at times taken bursts later
    /// (`firmware/usb3-research.md`, "Right at its event the block's registers are not final").
    pub const fn arm_ticks(&self, ticks_per_ms: u32) -> u32 {
        let least = (3 * ticks_per_ms).div_ceil(10_000);
        let asked = (self.arm_tenths as u32 * ticks_per_ms).div_ceil(10_000);
        if asked > least { asked } else { least }
    }
}

/// What a survey is asked to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Survey {
    pub starts: u8,
    pub on_ms: u32,
    pub off_ms: u32,
    /// The link configuration register's value at the start, 0 for the usual one.
    pub link_cfg: u16,
}

/// How the firmware came back on USB 2. Byte 6 of the reply.
pub const BACK_BY_USB2: u8 = 1;
/// The host did not speak after USB 2 was started again, so the chip was reset.
pub const BACK_BY_RESET_AFTER_SILENCE: u8 = 2;
pub const BACK_BY_RESET_AS_ASKED: u8 = 3;

/// One thing the link reported, and when.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Event {
    pub kind: u8,
    /// Milliseconds since the block was switched on; 65,535 for that or more.
    pub ms: u16,
}

/// What a try saw.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Trial {
    pub ended: u8,
    /// Events seen, also those that were not kept.
    pub count: u8,
    /// [`BACK_BY_USB2`] and the others.
    pub came_back: u8,
    /// What the events are, byte 7 of the reply: 0 the first ones of a try, [`RECORD_SURVEY`]
    /// a survey's starts, [`RECORD_LAST`] the last ones of a try.
    pub survey: u8,
    /// The link status and link configuration registers just before the block was switched off.
    pub link_status: u32,
    pub link_cfg: u32,
    pub events: [Event; EVENTS],
}

impl Trial {
    pub const fn new() -> Self {
        Self {
            ended: 0,
            count: 0,
            came_back: 0,
            survey: 0,
            link_status: 0,
            link_cfg: 0,
            events: [Event { kind: 0, ms: 0 }; EVENTS],
        }
    }

    /// Notes an event. The first [`EVENTS`] are kept.
    /// Notes an event and, when there is no room, forgets the oldest one for it.
    pub fn note_last(&mut self, kind: u8, ms: u32) {
        if usize::from(self.count) >= EVENTS {
            self.events.rotate_left(1);
            self.events[EVENTS - 1] = Event { kind, ms: u16::try_from(ms).unwrap_or(u16::MAX) };
            self.count = self.count.saturating_add(1);
        } else {
            self.note(kind, ms);
        }
    }

    pub fn note(&mut self, kind: u8, ms: u32) {
        if let Some(slot) = self.events.get_mut(usize::from(self.count)) {
            *slot = Event { kind, ms: u16::try_from(ms).unwrap_or(u16::MAX) };
        }
        self.count = self.count.saturating_add(1);
    }

    /// Writes the try into a reply from byte 4 on.
    pub fn write(&self, reply: &mut [u8; 64]) {
        reply[4] = self.ended;
        reply[5] = self.count;
        reply[6] = self.came_back;
        reply[7] = self.survey;
        reply[8..12].copy_from_slice(&self.link_status.to_le_bytes());
        reply[12..16].copy_from_slice(&self.link_cfg.to_le_bytes());
        for (index, event) in self.events.iter().enumerate() {
            let at = 16 + 3 * index;
            reply[at] = event.kind;
            reply[at + 1..at + 3].copy_from_slice(&event.ms.to_le_bytes());
        }
    }

    /// Reads back what [`Trial::write`] wrote: a try is kept through a reset of the chip.
    pub fn read(kept: &[u8; 64]) -> Self {
        let word = |at: usize| u32::from_le_bytes([kept[at], kept[at + 1], kept[at + 2], kept[at + 3]]);
        let mut trial = Self::new();
        trial.ended = kept[4];
        trial.count = kept[5];
        trial.came_back = kept[6];
        trial.survey = kept[7];
        trial.link_status = word(8);
        trial.link_cfg = word(12);
        for (index, event) in trial.events.iter_mut().enumerate() {
            let at = 16 + 3 * index;
            *event = Event { kind: kept[at], ms: u16::from_le_bytes([kept[at + 1], kept[at + 2]]) };
        }
        trial
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn events_are_kept_in_order_and_counted_beyond_what_is_kept() {
        let mut trial = Trial::new();
        for index in 0..20u8 {
            trial.note(index, u32::from(index) * 10);
        }
        assert_eq!(trial.count, 20);
        assert_eq!(trial.events[0], Event { kind: 0, ms: 0 });
        assert_eq!(trial.events[15], Event { kind: 15, ms: 150 });
        trial.note(1, 70_000);
        assert_eq!(trial.count, 21);

        let mut late = Trial::new();
        late.note(USB_STATUS_EVENT | 1, 70_000);
        assert_eq!(late.events[0], Event { kind: 0x41, ms: u16::MAX });
    }

    #[test]
    fn the_last_events_are_kept_when_asked_for() {
        let mut trial = Trial::new();
        trial.survey = RECORD_LAST;
        for index in 0..20u8 {
            trial.note_last(index, u32::from(index) * 10);
        }
        assert_eq!(trial.count, 20);
        assert_eq!(trial.events[0], Event { kind: 4, ms: 40 }, "the oldest four are forgotten");
        assert_eq!(trial.events[15], Event { kind: 19, ms: 190 });

        let mut reply = [0u8; 64];
        trial.write(&mut reply);
        assert_eq!(reply[7], RECORD_LAST);
    }

    #[test]
    fn a_try_goes_into_the_reply_from_byte_four() {
        let mut trial = Trial::new();
        trial.ended = TRIED | LINK_READY;
        trial.link_status = 0x0000_1009;
        trial.link_cfg = 0x0000_0142;
        trial.note(20, 1);
        trial.note(10, 0x0123);
        let mut reply = [0; 64];
        trial.write(&mut reply);
        trial.came_back = BACK_BY_USB2;
        trial.write(&mut reply);
        assert_eq!(reply[..8], [0, 0, 0, 0, TRIED | LINK_READY, 2, BACK_BY_USB2, 0]);
        assert_eq!(Trial::read(&reply), trial, "and comes back out of it");
        assert_eq!(reply[8..16], [0x09, 0x10, 0, 0, 0x42, 0x01, 0, 0]);
        assert_eq!(reply[16..22], [20, 1, 0, 10, 0x23, 0x01]);
        assert!(reply[22..].iter().all(|&byte| byte == 0));
    }

    #[test]
    fn the_relay_arms_no_sooner_than_0_3_us_and_as_late_as_asked() {
        // the chip's timer: 15 ticks a microsecond
        let ticks =
            |arm_tenths| StreamTest { packets: 4, bursts: 0, relay: true, arm_tenths }.arm_ticks(15_000);
        assert_eq!(ticks(0), 5, "the firmware's own: 0.33 µs");
        assert_eq!(ticks(1), 5, "less than 0.3 µs is not taken");
        assert_eq!(ticks(3), 5);
        assert_eq!(ticks(4), 6);
        assert_eq!(ticks(17), 26, "the long path's 1.7 µs, rounded up");
        assert_eq!(ticks(20), 30);
        assert_eq!(ticks(u8::MAX), 383, "25.5 µs, the most there is");
    }
}
