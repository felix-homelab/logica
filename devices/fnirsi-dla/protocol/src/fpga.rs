// SPDX-License-Identifier: Apache-2.0

//! The settings our capture designs take from the MCU (gateware/stream/rtl/stream_core.v):
//! frames that go to the FPGA over the HSPI link, through our firmware's send command
//! ([`crate::ours::hspi_send`]). The frame's 26 free header bits say what it is; its payload
//! words carry the values. A frame with a wrong CRC, or of a kind the design does not know,
//! changes nothing.
//!
//! - [`START`]: word 0 the clocks of [`CLOCK_HZ`] per sample (0: the design's own), word 1 the
//!   word for the design's top ([`InputsSetting`] for gateware/inputs), and for a [`Trigger`]
//!   words 2 to 5. Everything starts
//!   again: nothing owed, the count of frames and the frames' numbers at 0, both buffers empty,
//!   the sample index at 0. Sampling begins at the next credit. The MCU's HSPI block must be
//!   switched on before it, as that puts its number back to 0 too.
//! - [`STOP`]: no more samples; the block in work goes out as the capture's last.

/// The free bits of a start frame.
pub const START: u32 = 1;
/// The free bits of a stop frame.
pub const STOP: u32 = 2;
/// The clock the designs sample on: 100 MHz, made by the FPGA's PLL from the board's 50 MHz
/// oscillator (gateware/stream/rtl/sample_clock.v).
pub const CLOCK_HZ: u32 = 100_000_000;
/// The fastest rate is the clock: a sample in every clock (the window before the packer takes
/// one in every clock, with the drops before it).
pub const LEAST_DIVIDE: u32 = 1;
/// The most clocks per sample the design's divider holds (24 bits): about 6 samples a second.
pub const MOST_DIVIDE: u32 = (1 << 24) - 1;

/// The clocks per sample for a rate in samples per second: `None` unless the rate divides the
/// clock into [`LEAST_DIVIDE`] to [`MOST_DIVIDE`] clocks exactly.
pub fn divide(rate_hz: u32) -> Option<u32> {
    if rate_hz == 0 || !CLOCK_HZ.is_multiple_of(rate_hz) {
        return None;
    }
    Some(CLOCK_HZ / rate_hz).filter(|divide| (LEAST_DIVIDE..=MOST_DIVIDE).contains(divide))
}

/// A start's payload: the clocks per sample (0 for the design's own) and the top's word.
pub fn start(divide: u32, top: u32) -> [u32; 2] {
    [divide, top]
}

/// A start's word 0: the clocks per sample (bits 23:0) and the channels in a sample (bits
/// 25:24: 0 all 32, 1 the first 16, 2 the first 8). With fewer channels a block holds more
/// samples, so the link carries a faster rate of signals that do not make runs.
pub fn rate_word(divide: u32, width: crate::packed::Width) -> u32 {
    let channels = match width {
        crate::packed::Width::W32 => 0,
        crate::packed::Width::W16 => 1,
        crate::packed::Width::W8 => 2,
    };
    (divide & MOST_DIVIDE) | channels << 24
}

/// What a capture waits for (gateware/stream/rtl/sample_window.v): the first sample that has
/// `value` on the lines of `mask`, if `edge` has a line differs on one of those from the
/// sample before, and has `before` samples before it (a match sooner after the start is passed
/// over). The capture then holds those `before` samples and everything after; the block that starts with the trigger's sample says so (`packed::Taken::trigger`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Trigger {
    pub mask: u32,
    pub value: u32,
    pub edge: u32,
    /// Samples kept from before the trigger's: at most [`MOST_BEFORE`].
    pub before: u16,
}

/// The most samples a capture design keeps from before its trigger: its window of 4,096
/// samples, less a few for the samples that come while it is read.
pub const MOST_BEFORE: u16 = 4088;

impl Trigger {
    /// A rising edge on one line.
    pub const fn rising(line: u8, before: u16) -> Self {
        let bit = 1 << (line & 31);
        Self { mask: bit, value: bit, edge: bit, before }
    }

    /// A falling edge on one line.
    pub const fn falling(line: u8, before: u16) -> Self {
        let bit = 1 << (line & 31);
        Self { mask: bit, value: 0, edge: bit, before }
    }

    /// Whether it waits for anything: with no line in the mask or the edge it fires at once.
    pub const fn waits(&self) -> bool {
        self.mask != 0 || self.edge != 0
    }
}

/// A start's payload with a trigger.
pub fn start_triggered(divide: u32, top: u32, trigger: Trigger) -> [u32; 6] {
    [divide, top, trigger.mask, trigger.value, trigger.edge, u32::from(trigger.before.min(MOST_BEFORE))]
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
        assert_eq!(divide(50_000_000), Some(2));
        assert_eq!(divide(25_000_000), Some(4));
        assert_eq!(divide(1_000_000), Some(100));
        assert_eq!(divide(1_000), Some(100_000));
        assert_eq!(divide(10), Some(10_000_000));
        assert_eq!(divide(100_000_000), Some(1), "a sample in every clock");
        assert_eq!(divide(200_000_000), None, "faster than the clock");
        assert_eq!(divide(3_000_000), None, "not a whole number of clocks");
        assert_eq!(divide(5), None, "more clocks than 24 bits hold");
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

    #[test]
    fn the_channels_go_above_the_divider() {
        use crate::packed::Width;
        assert_eq!(rate_word(4, Width::W32), 4);
        assert_eq!(rate_word(4, Width::W16), 0x0100_0004);
        assert_eq!(rate_word(MOST_DIVIDE, Width::W8), 0x02FF_FFFF);
        assert_eq!(
            rate_word(1 << 24, Width::W8),
            0x0200_0000,
            "a divider too large does not reach the channels"
        );
    }

    #[test]
    fn a_trigger_goes_as_words_2_to_5() {
        let rising = Trigger::rising(3, 100);
        assert_eq!(rising, Trigger { mask: 8, value: 8, edge: 8, before: 100 });
        assert!(rising.waits());
        assert_eq!(
            Trigger::falling(35, 0),
            Trigger { mask: 8, value: 0, edge: 8, before: 0 },
            "line 35 is 3"
        );
        assert_eq!(start_triggered(4, 0x180, rising), [4, 0x180, 8, 8, 8, 100]);
        let all = Trigger { mask: 0xF, value: 0x5, edge: 0, before: 60_000 };
        assert_eq!(start_triggered(2, 0, all)[5], u32::from(MOST_BEFORE), "the window holds no more");
        assert!(!Trigger { mask: 0, value: 7, edge: 0, before: 9 }.waits());
    }
}
