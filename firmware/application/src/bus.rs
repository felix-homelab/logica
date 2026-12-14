//! The bus between the FPGA and the flash U38 that holds its image, which the MCU's pins PA12
//! to PA15 are on as well. Two experiments, for finding out whether the MCU can answer the
//! FPGA in the flash's place (`firmware/README.md`):
//!
//! - **Talking to the flash** while the FPGA has no supply: read its ID, send it into deep
//!   power-down (it then ignores everything but the release) and release it again.
//! - **Listening** while the FPGA starts: the MCU drives nothing, switches the FPGA's supply
//!   on and records what crosses the bus: the first bits after each of the first two times
//!   the FPGA selects the flash, how often it selects it, and how long that takes.

/// The flash's commands used here.
pub const READ_ID: u8 = 0x9F;
pub const DEEP_POWER_DOWN: u8 = 0xB9;
pub const RELEASE: u8 = 0xAB;

/// How many clock edges are recorded after the first select and after the second.
pub const FIRST_BITS: usize = 128;
pub const SECOND_BITS: usize = 64;

/// In a recorded sample: the line the flash's commands come on (PA14) and the line its
/// answers come on (PA15). A sample is the levels of PA12 to PA15 in bits 0 to 3.
pub const SAMPLE_TO_FLASH: u8 = 0x04;
pub const SAMPLE_FROM_FLASH: u8 = 0x08;

/// What the chip saw on the bus while the FPGA started.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Heard {
    /// How often the flash was selected.
    pub selects: u16,
    /// How often the clock paused while the flash stayed selected.
    pub pauses: u16,
    /// Clock edges counted. Edges can be missed: a lower bound.
    pub edges: u32,
    /// Timer ticks from the supply to the first select, and from there to the last release.
    pub ticks_to_select: u32,
    pub ticks_selected: u32,
    /// One sample per clock edge after the first select and after the second.
    pub first: [u8; FIRST_BITS],
    pub first_count: u8,
    pub second: [u8; SECOND_BITS],
    pub second_count: u8,
}

impl Heard {
    pub const fn nothing() -> Self {
        Self {
            selects: 0,
            pauses: 0,
            edges: 0,
            ticks_to_select: 0,
            ticks_selected: 0,
            first: [0; FIRST_BITS],
            first_count: 0,
            second: [0; SECOND_BITS],
            second_count: 0,
        }
    }
}

/// Packs one line of the samples into bytes, first bit highest, as a flash reads them. Bits
/// beyond `count` are 0.
pub fn bytes<const N: usize>(samples: &[u8], count: u8, line: u8) -> [u8; N] {
    let mut packed = [0; N];
    for (index, sample) in samples.iter().take(usize::from(count)).take(N * 8).enumerate() {
        if sample & line != 0 {
            packed[index / 8] |= 0x80 >> (index % 8);
        }
    }
    packed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn samples_are_packed_first_bit_highest() {
        // 0x0B on the line to the flash, 0xA5 on the line from it
        let to = [0, 0, 0, 0, 1, 0, 1, 1];
        let from = [1, 0, 1, 0, 0, 1, 0, 1];
        let samples: Vec<u8> =
            (0..8).map(|bit| (to[bit] * SAMPLE_TO_FLASH) | (from[bit] * SAMPLE_FROM_FLASH)).collect();
        assert_eq!(bytes::<2>(&samples, 8, SAMPLE_TO_FLASH), [0x0B, 0]);
        assert_eq!(bytes::<2>(&samples, 8, SAMPLE_FROM_FLASH), [0xA5, 0]);
    }

    #[test]
    fn only_the_bits_that_were_recorded_count() {
        let samples = [SAMPLE_TO_FLASH; 16];
        assert_eq!(bytes::<2>(&samples, 3, SAMPLE_TO_FLASH), [0xE0, 0]);
        assert_eq!(bytes::<1>(&samples, 16, SAMPLE_TO_FLASH), [0xFF], "no more than fit");
        assert_eq!(bytes::<2>(&samples, 0, SAMPLE_TO_FLASH), [0, 0]);
    }
}
