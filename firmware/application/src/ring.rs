//! The counts of a relay: which of the FPGA's frames goes to which slot of the ring, when the
//! HSPI block may be pointed at the next one and the FPGA given its credit, and when the frames of
//! the next burst have all come. Nothing here touches a register; `usb3_block.rs` does that with
//! what this says, and the tests run it on the computer.
//!
//! A relay that runs until it is stopped passes on more than 2^32 frames: 2^32 KiB at the
//! 250 MB/s of a capture at 100 MS/s on 32 channels is about 4.9 hours. So the counts are 32 bits
//! that wrap, and only their differences are compared: those stay within the ring's 48 slots, and
//! a wrap changes nothing. A frame's slot is followed on its own, not taken as its number modulo
//! the ring's slots, because 48 does not divide 2^32: at the wrap that would put frames into
//! slots that still hold frames the host has not taken.

/// The ring has room for this many frames.
pub const RING_SLOTS: u32 = 48;

/// Where a relay stands. Frame k counts from the relay's start; the counts are taken modulo 2^32.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ring {
    /// The slots in use: the most whole bursts that fit in [`RING_SLOTS`].
    slots: u32,
    /// The packets in a burst.
    packets: u32,
    /// Frames that came.
    received: u32,
    /// Frames the block has been pointed at a slot for, and credits given: as many.
    pointed: u32,
    /// The slot of the next frame to be pointed for.
    pointed_slot: u32,
    /// Frames the host has taken: their slots may be filled again.
    taken: u32,
    /// The slot the next burst starts at.
    taken_slot: u32,
    /// Frames still to be pointed for; `None` while the relay runs until it is stopped.
    left: Option<u32>,
}

impl Ring {
    /// A relay in bursts of `packets` packets (1 to 16): `frames` frames, or until it is stopped.
    pub const fn new(packets: u32, frames: Option<u32>) -> Self {
        Self::starting_at(packets, frames, 0)
    }

    /// The same as a relay that has already passed `count` frames on and has none on their way:
    /// every count starts at `count`. The tests start just below 2^32 with it.
    pub const fn starting_at(packets: u32, frames: Option<u32>, count: u32) -> Self {
        let packets = if packets == 0 { 1 } else { packets };
        Self {
            slots: packets * (RING_SLOTS / packets),
            packets,
            received: count,
            pointed: count,
            pointed_slot: 0,
            taken: count,
            taken_slot: 0,
            left: frames,
        }
    }

    /// The slots in use.
    pub const fn slots(&self) -> u32 {
        self.slots
    }

    /// Notes `frames` more frames that came.
    #[inline(always)]
    pub fn received(&mut self, frames: u32) {
        self.received = self.received.wrapping_add(frames);
    }

    /// The next frame the block may be pointed for, with its slot: at most two frames are on
    /// their way, one for each of the block's buffer registers, and the frame's slot and the one
    /// after it, which the 16 bytes behind a payload reach, must have been taken. Counts the
    /// frame as pointed for. The first number says which buffer register: frame k has register
    /// `(k + first) % 2`.
    #[inline(always)]
    pub fn point(&mut self) -> Option<(u32, u32)> {
        if self.left == Some(0) {
            return None;
        }
        // differences of counts that wrap, read as signed: a frame that came without its
        // credit leaves `received` ahead, which lets the next credit go as before
        #[allow(clippy::cast_possible_wrap)]
        let on_their_way = self.pointed.wrapping_sub(self.received) as i32;
        #[allow(clippy::cast_possible_wrap)]
        let in_the_ring = self.pointed.wrapping_sub(self.taken) as i32;
        #[allow(clippy::cast_possible_wrap)]
        if on_their_way >= 2 || in_the_ring + 1 >= self.slots as i32 {
            return None;
        }
        let point = (self.pointed, self.pointed_slot);
        self.pointed = self.pointed.wrapping_add(1);
        self.pointed_slot = if self.pointed_slot + 1 == self.slots { 0 } else { self.pointed_slot + 1 };
        if let Some(left) = &mut self.left {
            *left -= 1;
        }
        Some(point)
    }

    /// Asks for no more frames, as after one that came damaged: no later one counts, as each has
    /// another number than the block expects. What came whole before it can still go.
    #[cold]
    pub fn ask_no_more(&mut self) {
        self.left = Some(0);
    }

    /// Whether every frame of the next burst has come.
    #[inline(always)]
    pub fn burst_ready(&self) -> bool {
        #[allow(clippy::cast_possible_wrap)]
        let waiting = self.received.wrapping_sub(self.taken) as i32;
        #[allow(clippy::cast_possible_wrap)]
        let whole = waiting >= self.packets as i32;
        whole
    }

    /// The slot the next burst starts at. Its packets are in that slot and the ones after it:
    /// the slots in use are whole bursts, so a burst never runs past the ring's end.
    #[inline(always)]
    pub fn burst_slot(&self) -> u32 {
        self.taken_slot
    }

    /// The host took the burst: its slots may be filled again.
    #[inline(always)]
    pub fn burst_taken(&mut self) {
        self.taken = self.taken.wrapping_add(self.packets);
        self.taken_slot = self.slot_after(self.taken_slot);
    }

    /// The slot the burst after the next one starts at, when all its frames have come: what the
    /// relay's short path arms the moment the host has taken the next burst, before
    /// [`Self::burst_taken`] is counted. Changes nothing.
    #[inline(always)]
    pub fn burst_after_ready(&self) -> Option<u32> {
        #[allow(clippy::cast_possible_wrap)]
        let waiting = self.received.wrapping_sub(self.taken) as i32;
        #[allow(clippy::cast_possible_wrap)]
        let two = 2 * self.packets as i32;
        (waiting >= two).then(|| self.slot_after(self.taken_slot))
    }

    /// The same, but only while half of the ring or more waits for the host: then the FPGA is ahead,
    /// and it does no harm when its next credit comes some microseconds late.
    #[inline(always)]
    pub fn burst_after_in_reserve(&self) -> Option<u32> {
        #[allow(clippy::cast_possible_wrap)]
        let waiting = self.received.wrapping_sub(self.taken) as i32;
        #[allow(clippy::cast_possible_wrap)]
        let half = (self.slots / 2).max(2 * self.packets) as i32;
        (waiting >= half).then(|| self.slot_after(self.taken_slot))
    }

    #[inline(always)]
    fn slot_after(&self, slot: u32) -> u32 {
        let next = slot + self.packets;
        if next >= self.slots { 0 } else { next }
    }

    /// Frames that came, pointed for and taken, modulo 2^32.
    pub const fn counts(&self) -> (u32, u32, u32) {
        (self.received, self.pointed, self.taken)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Runs a relay as the firmware does, with a host that takes every burst as soon as it is
    /// whole and an FPGA that sends a frame for every credit at once. Returns the frames that
    /// went in the order of their slots, burst by burst, and checks on the way that no slot is
    /// filled while it holds a frame the host has not taken.
    fn run(mut ring: Ring, bursts: u32) -> Vec<(u32, u32)> {
        // the frame in each slot, while the host has not taken it
        let mut held: Vec<Option<u32>> = vec![None; RING_SLOTS as usize + 1];
        let mut sent = Vec::new();
        let mut credits = 0u32;
        for _ in 0..bursts {
            let mut guard = 0;
            while !ring.burst_ready() {
                while let Some((frame, slot)) = ring.point() {
                    for reached in [slot, slot + 1] {
                        // the 16 bytes behind a payload reach the next slot
                        assert!(
                            held[reached as usize].is_none(),
                            "frame {frame} overwrites a frame not taken"
                        );
                    }
                    held[slot as usize] = Some(frame);
                    credits += 1;
                }
                // the FPGA sends what it has credits for
                ring.received(credits);
                credits = 0;
                guard += 1;
                assert!(guard < 100, "the relay stands still at {:?}", ring.counts());
            }
            let first = ring.burst_slot();
            assert!(first + ring.packets <= ring.slots(), "a burst runs past the ring's end");
            for slot in first..first + ring.packets {
                let frame = held[slot as usize].take().expect("a burst's slot holds a frame");
                sent.push((slot, frame));
            }
            ring.burst_taken();
        }
        sent
    }

    /// The frames went in their order, without a gap, from `first` on.
    fn in_order(sent: &[(u32, u32)], first: u32) {
        for (at, &(_, frame)) in sent.iter().enumerate() {
            assert_eq!(frame, first.wrapping_add(u32::try_from(at).unwrap()), "frame {at} of the relay");
        }
    }

    #[test]
    fn a_counted_relay_points_for_its_frames_and_no_more() {
        let mut ring = Ring::new(4, Some(8));
        let sent = run(ring, 2);
        in_order(&sent, 0);
        // after its frames, nothing more is pointed for
        for _ in 0..8 {
            assert!(ring.point().is_some());
            ring.received(1);
        }
        assert_eq!(ring.point(), None, "the relay's frames are all asked for");
    }

    #[test]
    fn the_next_burst_is_in_reserve_from_half_a_ring_on() {
        for (packets, half) in [(1, 24), (4, 24), (5, 22), (16, 32)] {
            // across the wrap of the counts too
            for from in [0, u32::MAX - 10] {
                let mut ring = Ring::starting_at(packets, None, from);
                for came in 1..=half {
                    assert_eq!(ring.burst_after_in_reserve(), None, "{packets} packets, {}", came - 1);
                    ring.received(1);
                }
                assert_eq!(ring.burst_after_in_reserve(), Some(packets), "{packets} packets");
                assert_eq!(ring.burst_after_in_reserve(), ring.burst_after_ready());
            }
        }
    }

    #[test]
    fn a_relay_that_asks_no_more_still_passes_on_the_whole_bursts_it_has() {
        for left in [None, Some(100)] {
            let mut ring = Ring::new(4, left);
            // ten frames came, two are on their way, and the first of those is damaged
            for _ in 0..10 {
                assert!(ring.point().is_some());
                ring.received(1);
            }
            while ring.point().is_some() {}
            ring.ask_no_more();
            let mut bursts = 0;
            while ring.burst_ready() {
                ring.burst_taken();
                assert_eq!(ring.point(), None, "nothing more is asked for");
                bursts += 1;
            }
            assert_eq!(bursts, 2, "frames 8 and 9 are no whole burst");
        }
    }

    #[test]
    fn at_most_two_frames_are_on_their_way() {
        let mut ring = Ring::new(4, None);
        assert_eq!(ring.point(), Some((0, 0)));
        assert_eq!(ring.point(), Some((1, 1)));
        assert_eq!(ring.point(), None, "both buffer registers wait for a frame");
        ring.received(1);
        assert_eq!(ring.point(), Some((2, 2)));
    }

    #[test]
    fn the_ring_is_not_filled_past_what_the_host_took() {
        let mut ring = Ring::new(4, None);
        let mut pointed = 0;
        while ring.point().is_some() {
            ring.received(1);
            pointed += 1;
        }
        // one slot stays free, for the 16 bytes behind the last payload
        assert_eq!(pointed, RING_SLOTS - 1);
        assert!(ring.burst_ready());
        ring.burst_taken();
        assert!(ring.point().is_some(), "a burst taken frees its slots");
    }

    #[test]
    fn a_relay_until_stopped_runs_on_past_any_count() {
        // well over the ring's slots and its whole bursts, from 0
        let sent = run(Ring::new(4, None), 1_000);
        in_order(&sent, 0);
        assert_eq!(sent.len(), 4_000);
    }

    #[test]
    fn the_counts_wrap_at_2_to_the_32_without_a_lost_or_overwritten_frame() {
        // for each burst size, from just below 2^32 across it; frames keep their order, a
        // burst's slots are whole and no slot is filled before it was taken
        for packets in 1..=16 {
            let start = 0u32.wrapping_sub(5 * RING_SLOTS);
            let sent = run(Ring::starting_at(packets, None, start), 40 * RING_SLOTS / packets);
            in_order(&sent, start);
            let crossed = sent.iter().any(|&(_, frame)| frame == 0);
            assert!(crossed, "{packets} packets: the run did not cross 2^32");
        }
    }

    #[test]
    fn the_slot_follows_the_ring_and_not_the_count() {
        // 2^32 is not a multiple of 48: frame 2^32 goes to the slot after that of 2^32 - 1
        let mut ring = Ring::starting_at(4, None, u32::MAX);
        let (frame, slot) = ring.point().unwrap();
        assert_eq!((frame, slot), (u32::MAX, 0));
        assert_eq!(ring.point(), Some((0, 1)), "the count wraps, the slot goes on");
    }

    #[test]
    fn a_burst_is_ready_across_the_wrap() {
        let mut ring = Ring::starting_at(4, None, u32::MAX - 1);
        ring.received(3);
        assert!(!ring.burst_ready(), "3 of 4 frames");
        ring.received(1);
        assert!(ring.burst_ready(), "the fourth frame is number 1, after the wrap");
        ring.burst_taken();
        assert_eq!(ring.counts().2, 2);
        assert!(!ring.burst_ready());
    }

    #[test]
    fn the_burst_after_the_next_is_the_one_taking_the_next_would_give() {
        // for each burst size, from just below 2^32 across it, with the ring at every fill: the
        // short path's look ahead says what the long path finds once it has counted the burst
        for packets in 1..=16 {
            let start = 0u32.wrapping_sub(3 * RING_SLOTS);
            let mut ring = Ring::starting_at(packets, None, start);
            let mut crossed = false;
            for turn in 0..40 * RING_SLOTS {
                if let Some((frame, _)) = ring.point() {
                    ring.received(1);
                    crossed |= frame == 0;
                }
                let mut taken = ring;
                taken.burst_taken();
                let expected = (ring.burst_ready() && taken.burst_ready()).then(|| taken.burst_slot());
                assert_eq!(ring.burst_after_ready(), expected, "{packets} packets, at {:?}", ring.counts());
                let before = ring;
                let _ = ring.burst_after_ready();
                assert_eq!(ring, before, "looking ahead changes nothing");
                // a host that takes a burst at every third look, so that the ring fills and empties
                if turn % 3 == 0 && ring.burst_ready() {
                    ring.burst_taken();
                }
            }
            assert!(crossed, "{packets} packets: the run did not cross 2^32");
        }
    }

    #[test]
    fn a_counted_relay_of_the_most_frames_ends_at_its_last() {
        // the host's counted relay: 2^32 - 4 frames, the last ones before the wrap
        let frames = u32::MAX / 4 * 4;
        let start = frames - 2 * RING_SLOTS;
        let mut ring = Ring::starting_at(4, Some(2 * RING_SLOTS), start);
        let sent = run(ring, 2 * RING_SLOTS / 4);
        in_order(&sent, start);
        assert_eq!(sent.last().map(|&(_, frame)| frame), Some(frames - 1));
        // and nothing beyond it is asked for
        for _ in 0..2 * RING_SLOTS {
            if ring.point().is_none() {
                break;
            }
            ring.received(1);
            if ring.burst_ready() {
                ring.burst_taken();
            }
        }
        assert_eq!(ring.counts().1, frames, "pointed for exactly the relay's frames");
    }
}
