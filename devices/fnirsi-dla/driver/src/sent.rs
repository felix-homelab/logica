//! Reads the frames of the FPGA design `gateware/send` off the MCU's pins. That design sends
//! frames for the MCU's HSPI block; built with a link clock of a few hertz it can be watched by
//! a computer that asks the MCU for its pins' levels over USB, which shows what the FPGA
//! really puts on the lines, word by word, without the block (`gateware/send/README.md`).
//! Nothing here talks to an analyser: it takes readings of the MCU's pins, each a `u64` with
//! port A in the low half and port B in the high half, as [`crate::tell`] does.
//!
//! Which pin is which line was measured on a DLA-32 Plus
//! (`devices/fnirsi-dla/docs/pinout.md`, "The MCU's pins").

/// The bit of a reading for each data line, `hspi_data[0]` first.
pub const DATA: [u8; 32] = [
    5, 4, 22, 3, 2, 1, 0, 53, 52, 51, 50, 49, 17, 48, 47, 46, 32, 33, 34, 20, 35, 36, 37, 38, 16, 39, 40, 41,
    42, 43, 44, 45,
];
/// The link's clock from the FPGA, PA19.
pub const CLOCK: u8 = 19;
/// The FPGA's request, PA18.
pub const REQUEST: u8 = 18;
/// The FPGA's valid, PA6.
pub const VALID: u8 = 6;

fn bit(reading: u64, place: u8) -> bool {
    reading >> place & 1 != 0
}

/// The word on the data lines in a reading.
pub fn word(reading: u64) -> u32 {
    DATA.iter().enumerate().fold(0, |word, (line, &place)| word | u32::from(bit(reading, place)) << line)
}

/// The frames in the readings: for each, the words that stood on the data lines where the
/// link's clock rose while valid was high. A frame is whole when valid was seen low before it
/// and after it; one cut off by the start or the end of the readings is left out.
///
/// The readings must come several times in each half of a clock period: a word is taken from
/// the first reading that shows the clock high, and the design holds the lines still from
/// half a period before the clock rises to half a period after.
pub fn frames(readings: &[u64]) -> Vec<Vec<u32>> {
    let mut frames = Vec::new();
    let mut words: Option<Vec<u32>> = None;
    // Nothing counts before valid was seen low once: the readings may start within a frame.
    let mut seen_low = false;
    let mut clock = true;
    for &reading in readings {
        let rose = bit(reading, CLOCK) && !clock;
        clock = bit(reading, CLOCK);
        if !bit(reading, VALID) {
            seen_low = true;
            if let Some(words) = words.take() {
                frames.push(words);
            }
        } else if seen_low && rose {
            words.get_or_insert_with(Vec::new).push(word(reading));
        }
    }
    frames
}

/// The CRC-32 the frames end with, as `firmware/hspi-research.md` has it from the open
/// project's design: the common one (polynomial `0x04C11DB7`, reflected, started at all ones,
/// inverted), over the words' bytes with the low byte of each word first.
pub fn crc32(words: &[u32]) -> u32 {
    let mut crc = u32::MAX;
    for byte in words.iter().flat_map(|word| word.to_le_bytes()) {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = if crc & 1 != 0 { crc >> 1 ^ 0xEDB8_8320 } else { crc >> 1 };
        }
    }
    !crc
}

/// What a frame's header says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Header {
    /// The frame's number, 0 to 15.
    pub number: u8,
    /// The frame's count since the design was loaded, the header's 26 free bits.
    pub count: u32,
}

/// Why a frame is not one the send design should have sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wrong {
    /// Not a header, the payload and a CRC: this many words were read.
    Words(usize),
    /// The two top bits of the header are not 0.
    Top(u32),
    /// The payload word at this index is not `{count, index}`: what was read.
    Payload(usize, u32),
    /// The last word is not the CRC of the others: what was read and what they give.
    Crc(u32, u32),
}

/// Checks one frame of `words` payload words as the send design makes them.
pub fn check(frame: &[u32], words: usize) -> Result<Header, Wrong> {
    if frame.len() != words + 2 {
        return Err(Wrong::Words(frame.len()));
    }
    let header = frame[0];
    if header >> 30 != 0 {
        return Err(Wrong::Top(header));
    }
    let count = header & 0x03FF_FFFF;
    for (index, (&got, place)) in frame[1..=words].iter().zip(0u32..).enumerate() {
        // the count's low 16 bits, and the word's index
        if got != (count & 0xFFFF) << 16 | place & 0xFFFF {
            return Err(Wrong::Payload(index, got));
        }
    }
    let (sent, made) = (frame[words + 1], crc32(&frame[..=words]));
    if sent != made {
        return Err(Wrong::Crc(sent, made));
    }
    let [.., top] = header.to_le_bytes();
    Ok(Header { number: top >> 2 & 0xF, count })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(number: u8, count: u32, words: u32) -> Vec<u32> {
        let mut frame = vec![u32::from(number) << 26 | count];
        frame.extend((0..words).map(|index| (count & 0xFFFF) << 16 | index));
        frame.push(crc32(&frame));
        frame
    }

    /// A reading with this word on the data lines.
    fn lines(word: u32) -> u64 {
        DATA.iter()
            .enumerate()
            .fold(0, |reading, (line, &place)| reading | u64::from(word >> line & 1) << place)
    }

    /// Readings of the pins while the design sends these frames: `per_half` readings in each
    /// half of a clock period, the lines changing where the clock falls. Other pins are high,
    /// as the flash's are.
    fn readings(frames: &[Vec<u32>], per_half: usize) -> Vec<u64> {
        let other = 1 << 12 | 1 << 13 | 1 << 56;
        let mut readings = Vec::new();
        let mut period = |lines: u64| {
            readings.extend(std::iter::repeat_n(other | lines, per_half));
            readings.extend(std::iter::repeat_n(other | lines | 1 << CLOCK, per_half));
        };
        for frame in frames {
            period(0);
            for _ in 0..9 {
                period(1 << REQUEST);
            }
            for &word in frame {
                period(1 << REQUEST | 1 << VALID | lines(word));
            }
            // valid goes first; the data lines are let go and keep what they had
            period(1 << REQUEST | lines(*frame.last().unwrap()));
            period(0);
        }
        readings
    }

    #[test]
    fn every_data_line_has_a_pin_of_its_own_that_is_no_control_line() {
        let mut seen = 0u64;
        for &place in &DATA {
            assert_eq!(seen >> place & 1, 0, "bit {place} twice");
            seen |= 1 << place;
        }
        assert_eq!(seen.count_ones(), 32);
        assert_eq!(seen & (1 << CLOCK | 1 << REQUEST | 1 << VALID), 0);
        // a few from the measured table: hspi_data[0] is PA5, [7] is PB21, [31] is PB13
        assert_eq!((DATA[0], DATA[7], DATA[31]), (5, 32 + 21, 32 + 13));
        for value in [0, 1, 0x8000_0000, 0xDEAD_BEEF, u32::MAX] {
            assert_eq!(word(lines(value)), value);
        }
    }

    #[test]
    fn the_crc_is_the_common_one_over_the_bytes_low_byte_first() {
        // "1234" and "56789" as bytes give the check value of CRC-32 for "123456789" only
        // when taken together; as two words and a byte they are not that, so take whole words
        assert_eq!(crc32(&[u32::from_le_bytes(*b"1234"), u32::from_le_bytes(*b"5678")]), 0x9AE0_DAAF);
        assert_eq!(crc32(&[]), 0);
    }

    #[test]
    fn frames_are_read_off_the_pins_and_are_right() {
        let sent = [frame(0, 0, 4), frame(1, 1, 4), frame(2, 2, 4)];
        for per_half in [1, 3, 10] {
            let read = frames(&readings(&sent, per_half));
            assert_eq!(read, sent, "{per_half} readings in half a period");
            for (place, frame) in (0u8..).zip(&read) {
                assert_eq!(check(frame, 4), Ok(Header { number: place, count: u32::from(place) }));
            }
        }
    }

    #[test]
    fn a_frame_cut_off_by_the_readings_is_left_out() {
        let sent = [frame(5, 0x12345, 4), frame(6, 0x12346, 4)];
        let all = readings(&sent, 4);
        // from the middle of the first frame: only the second is whole
        let first = all.iter().position(|&reading| bit(reading, VALID)).unwrap();
        assert_eq!(frames(&all[first + 20..]), sent[1..]);
        // up to the middle of the second: only the first
        let last = all.iter().rposition(|&reading| bit(reading, VALID)).unwrap();
        assert_eq!(frames(&all[..last - 20]), sent[..1]);
        assert_eq!(frames(&[]), Vec::<Vec<u32>>::new());
    }

    #[test]
    fn a_wrong_frame_is_named() {
        let good = frame(3, 0x0002_0007, 4);
        assert_eq!(check(&good, 4), Ok(Header { number: 3, count: 0x0002_0007 }));

        assert_eq!(check(&good[..5], 4), Err(Wrong::Words(5)));
        let mut top = good.clone();
        top[0] |= 0x4000_0000;
        assert_eq!(check(&top, 4), Err(Wrong::Top(top[0])));
        let mut payload = good.clone();
        payload[3] ^= 1;
        assert_eq!(check(&payload, 4), Err(Wrong::Payload(2, payload[3])));
        let mut crc = good.clone();
        crc[5] = !crc[5];
        assert_eq!(check(&crc, 4), Err(Wrong::Crc(crc[5], good[5])));
        // a CRC that is not inverted, as a sender with that mistake would send it
        let mut plain = good.clone();
        plain[5] = !good[5];
        assert!(matches!(check(&plain, 4), Err(Wrong::Crc(..))));
        // a missed clock edge shows as a word too few
        let mut readings = readings(std::slice::from_ref(&good), 2);
        let at = readings.iter().position(|&reading| bit(reading, VALID) && bit(reading, CLOCK)).unwrap();
        readings.drain(at + 4..at + 8);
        assert_eq!(frames(&readings).first().map(Vec::len), Some(5));
    }
}
