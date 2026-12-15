//! Reads what the FPGA design `gateware/tell` sends to the MCU. That design is for the bench: it
//! says, over the four lines the FPGA sends in every design, which levels it sees on the other
//! 37 lines of the MCU link, so that the wiring between the two chips can be found over USB
//! (`gateware/tell/README.md`). Nothing here talks to an analyser: it takes readings of the MCU's
//! pins, each a `u64` with port A in the low half and port B in the high half, and finds the
//! frames in them.
//!
//! A frame is 48 bits. One wire changes at every bit, one is high during a frame's first bit,
//! one carries the bit and one its inverse. Bits 0 to 31 are the data lines 0 to 31, bits 32 to
//! 36 the five lines the MCU sends besides data, bits 37 to 47 the fixed [`MARK`].

/// Bits in a frame.
pub const FRAME_BITS: usize = 48;
/// The lines whose levels a frame holds.
pub const LINES: usize = 37;
/// The fixed bits 37 to 47 of every frame, lowest first.
pub const MARK: u64 = 0x4D3;

/// Which bit of a reading each of the design's four wires is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Wires {
    /// Changes at every bit.
    pub number: u8,
    /// High during a frame's first bit.
    pub first: u8,
    /// The bit.
    pub bit: u8,
    /// The bit, inverted.
    pub inverse: u8,
}

/// Why the four wires were not found in the readings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WiresError {
    /// Not four bits changed while the readings were taken. Holds the bits that did.
    NotFour(Vec<u8>),
    /// Four bits changed, but in no order do they carry frames.
    NoFrames([u8; 4]),
}

fn level(reading: u64, bit: u8) -> bool {
    reading >> bit & 1 != 0
}

/// The levels of the 37 lines in every whole frame of `readings`, lowest line in bit 0.
///
/// A frame counts when it starts at a first-bit mark, is followed by the next frame's mark
/// exactly 48 bits later, has the bit and its inverse differ throughout, and ends in [`MARK`].
/// A frame the readings were too slow for, so that a bit was missed, is left out by that.
#[must_use]
pub fn frames(readings: &[u64], wires: &Wires) -> Vec<u64> {
    // One entry for each stretch in which the number wire stood still: the reading in its
    // middle, where the four wires have settled whatever the pins' delays.
    let mut stretches: Vec<u64> = Vec::new();
    let mut start = 0;
    for index in 1..=readings.len() {
        let ends = index == readings.len()
            || level(readings[index], wires.number) != level(readings[start], wires.number);
        if ends {
            stretches.push(readings[start + (index - start) / 2]);
            start = index;
        }
    }
    // The first and the last stretch may be cut short by the readings' ends. That does not
    // matter: a stretch counts for its levels, not for how long it lasted.
    let mut found = Vec::new();
    let mut at = 0;
    while at + FRAME_BITS < stretches.len() {
        if let Some(lines) = frame_at(&stretches[at..=at + FRAME_BITS], wires) {
            found.push(lines);
            at += FRAME_BITS;
        } else {
            at += 1;
        }
    }
    found
}

/// The lines of the frame in 49 stretches, the last being the next frame's first bit.
fn frame_at(stretches: &[u64], wires: &Wires) -> Option<u64> {
    let mut value = 0u64;
    for (index, &reading) in stretches.iter().enumerate() {
        let first = index == 0 || index == FRAME_BITS;
        if level(reading, wires.first) != first || level(reading, wires.bit) == level(reading, wires.inverse)
        {
            return None;
        }
        if index < FRAME_BITS && level(reading, wires.bit) {
            value |= 1 << index;
        }
    }
    (value >> LINES == MARK).then_some(value & ((1 << LINES) - 1))
}

/// Finds the design's four wires in readings taken over at least three frames: the four bits
/// that changed, in the one order in which they carry frames.
pub fn find_wires(readings: &[u64]) -> Result<Wires, WiresError> {
    let changed = readings.windows(2).fold(0u64, |all, pair| all | (pair[0] ^ pair[1]));
    let bits: Vec<u8> = (0..64).filter(|&bit| level(changed, bit)).collect();
    let Ok(four) = <[u8; 4]>::try_from(bits.as_slice()) else {
        return Err(WiresError::NotFour(bits));
    };
    for number in four {
        for first in four {
            for bit in four {
                for inverse in four {
                    let wires = Wires { number, first, bit, inverse };
                    let mut all = [number, first, bit, inverse];
                    all.sort_unstable();
                    if all.windows(2).all(|pair| pair[0] != pair[1]) && frames(readings, &wires).len() >= 2 {
                        return Ok(wires);
                    }
                }
            }
        }
    }
    Err(WiresError::NoFrames(four))
}

#[cfg(test)]
mod tests {
    use super::*;

    const WIRES: Wires = Wires { number: 19, first: 6, bit: 18, inverse: 23 };

    /// Readings of the design sending `frames_of_lines`, `per_bit` readings for each bit, with
    /// `rest` in the bits that are not its wires.
    fn readings(frames_of_lines: &[u64], per_bit: usize, rest: u64) -> Vec<u64> {
        let mut all = Vec::new();
        for &lines in frames_of_lines {
            let frame = MARK << LINES | lines;
            for number in 0..FRAME_BITS {
                let bit = frame >> number & 1;
                let reading = rest
                    | ((number as u64 & 1) << WIRES.number)
                    | (u64::from(number == 0) << WIRES.first)
                    | (bit << WIRES.bit)
                    | ((bit ^ 1) << WIRES.inverse);
                all.extend(std::iter::repeat_n(reading, per_bit));
            }
        }
        all
    }

    #[test]
    fn whole_frames_are_read_and_the_cut_ones_at_the_ends_are_not() {
        let lines = [0x1A_5A5A_00FF, 0, 1 << 36, 0x1F_FFFF_FFFF];
        let all = readings(&lines, 3, 0);
        // the last frame has no mark after it, so it cannot be told from a cut one
        assert_eq!(frames(&all, &WIRES), lines[..3]);
        // starting in the middle of the first frame loses that frame only
        assert_eq!(frames(&all[40..], &WIRES), lines[1..3]);
        // one reading for each bit is enough
        assert_eq!(frames(&readings(&lines, 1, 0), &WIRES), lines[..3]);
    }

    #[test]
    fn other_pins_do_not_disturb_the_reading() {
        let lines = [5, 6, 7];
        let rest = 0xFFFF_0000_0F00_1000;
        assert_eq!(frames(&readings(&lines, 2, rest), &WIRES), lines[..2]);
    }

    #[test]
    fn a_frame_with_a_missed_bit_is_left_out() {
        let lines = [1, 2, 3, 4];
        let mut all = readings(&lines, 2, 0);
        // the two readings of bit 10 of the second frame are lost: bits 9 and 11 run together
        let lost = (FRAME_BITS + 10) * 2;
        all.drain(lost..lost + 2);
        assert_eq!(frames(&all, &WIRES), [1, 3]);
    }

    #[test]
    fn a_frame_whose_bit_and_inverse_agree_is_left_out() {
        let lines = [1, 2, 3, 4];
        let mut all = readings(&lines, 2, 0);
        for reading in &mut all[(FRAME_BITS + 20) * 2..(FRAME_BITS + 21) * 2] {
            *reading |= 1 << WIRES.bit | 1 << WIRES.inverse;
        }
        assert_eq!(frames(&all, &WIRES), [1, 3]);
    }

    #[test]
    fn a_frame_with_a_wrong_mark_is_left_out() {
        let lines = [1, 2, 3, 4];
        let mut all = readings(&lines, 2, 0);
        // bit 40 of the second frame, a bit of the mark, turned over
        for reading in &mut all[(FRAME_BITS + 40) * 2..(FRAME_BITS + 41) * 2] {
            *reading ^= 1 << WIRES.bit | 1 << WIRES.inverse;
        }
        assert_eq!(frames(&all, &WIRES), [1, 3]);
    }

    #[test]
    fn a_reading_torn_at_the_edge_of_a_bit_does_not_matter() {
        let lines = [0x15_5555_5555, 0x0A_AAAA_AAAA, 9];
        let mut all = readings(&lines, 3, 0);
        // the first reading of a bit still shows the bit before on the bit wire
        let torn = (FRAME_BITS + 7) * 3;
        all[torn] ^= 1 << WIRES.bit;
        assert_eq!(frames(&all, &WIRES), lines[..2]);
    }

    #[test]
    fn the_wires_are_found_whatever_the_lines_hold() {
        for lines in [[0u64; 4], [0x1F_FFFF_FFFF; 4], [3, 1 << 20, 0x10_0000_0000, 7]] {
            assert_eq!(find_wires(&readings(&lines, 2, 0x8000_0000_0000_0001)), Ok(WIRES));
        }
    }

    #[test]
    fn finding_the_wires_says_what_is_wrong() {
        // nothing changes: the design is not loaded
        assert_eq!(find_wires(&[7; 400]), Err(WiresError::NotFour(Vec::new())));
        // a fifth pin changes too
        let mut all = readings(&[0; 4], 2, 0);
        all[100] |= 1 << 40;
        assert_eq!(find_wires(&all), Err(WiresError::NotFour(vec![6, 18, 19, 23, 40])));
        // four pins change, but not as frames
        let noise: Vec<u64> = (0..400u64).map(|index| (index & 3) | (index >> 3 & 3) << 2).collect();
        assert_eq!(find_wires(&noise), Err(WiresError::NoFrames([0, 1, 2, 3])));
    }
}
