// SPDX-License-Identifier: Apache-2.0

//! The settings our capture designs take from the MCU (gateware/stream/rtl/stream_core.v):
//! frames that go to the FPGA over the HSPI link, through our firmware's send command
//! ([`crate::ours::hspi_send`]). The frame's 26 free header bits say what it is; its payload
//! words carry the values. A frame with a wrong CRC, or of a kind the design does not know,
//! changes nothing.
//!
//! - [`START`]: word 0 the clocks of [`CLOCK_HZ`] per sample (0: the design's own), word 1 the
//!   word for the design's top ([`InputsSetting`] for gateware/inputs). Everything starts
//!   again: nothing owed, the count of frames and the frames' numbers at 0, both buffers empty,
//!   the sample index at 0. Sampling begins at the next credit. The MCU's HSPI block must be
//!   switched on before it, as that puts its number back to 0 too.
//! - [`STOP`]: no more samples; the block in work goes out as the capture's last.

/// The free bits of a start frame.
pub const START: u32 = 1;
/// The free bits of a stop frame.
pub const STOP: u32 = 2;
/// The clock the designs sample on: the board's oscillator.
pub const CLOCK_HZ: u32 = 50_000_000;
/// The fastest rate one sample in each clock allows is half the clock: a sample every 2 clocks.
pub const LEAST_DIVIDE: u32 = 2;

/// The clocks per sample for a rate in samples per second: `None` unless the rate divides the
/// clock into 2 to 65,535 clocks exactly.
pub fn divide(rate_hz: u32) -> Option<u16> {
    if rate_hz == 0 || !CLOCK_HZ.is_multiple_of(rate_hz) {
        return None;
    }
    let divide = CLOCK_HZ / rate_hz;
    if divide < LEAST_DIVIDE {
        return None;
    }
    u16::try_from(divide).ok()
}

/// A start's payload: the clocks per sample (0 for the design's own) and the top's word.
pub fn start(divide: u16, top: u32) -> [u32; 2] {
    [u32::from(divide), top]
}

/// What the inputs design (gateware/inputs) does after a start: its word for the top.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InputsSetting {
    /// The threshold's PWM, of 2,048 (11 bits).
    pub duty: u16,
    /// The threshold's sign line.
    pub sign: bool,
    /// Square waves of 1 MHz, 500 kHz, 250 kHz and 125 kHz on the PWM outputs 0 to 3: a
    /// hardware output, off unless the person at the bench asked for it.
    pub test_outputs: bool,
    /// Step the threshold through 64 settings instead and put the setting into each sample.
    pub sweep: bool,
}

impl InputsSetting {
    /// For 3.3 V logic, as measured on a DLA-32 Plus: sign 0, duty 384, the outputs off.
    pub const LOGIC_3V3: Self = Self { duty: 384, sign: false, test_outputs: false, sweep: false };

    /// The word: duty in bits 10 to 0, the sign in 11, the outputs in 12, sweep in 13.
    pub fn word(&self) -> u32 {
        u32::from(self.duty & 0x7FF)
            | u32::from(self.sign) << 11
            | u32::from(self.test_outputs) << 12
            | u32::from(self.sweep) << 13
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rate_is_whole_clocks_per_sample() {
        assert_eq!(divide(25_000_000), Some(2));
        assert_eq!(divide(1_000_000), Some(50));
        assert_eq!(divide(1_000), Some(50_000));
        assert_eq!(divide(50_000_000), None, "a sample in every clock is too fast");
        assert_eq!(divide(3_000_000), None, "not a whole number of clocks");
        assert_eq!(divide(500), None, "more clocks than 16 bits hold");
        assert_eq!(divide(0), None);
    }

    #[test]
    fn the_inputs_word_has_its_bits_where_the_design_reads_them() {
        assert_eq!(InputsSetting::LOGIC_3V3.word(), 384);
        let all = InputsSetting { duty: 0xFFFF, sign: true, test_outputs: true, sweep: true };
        assert_eq!(all.word(), 0x3FFF, "the duty is 11 bits");
        assert_eq!(InputsSetting { duty: 1500, sign: true, test_outputs: true, sweep: false }.word(), 0x1DDC);
        assert_eq!(start(5, 0xABC), [5, 0xABC]);
    }
}
