//! The DLA advanced parallel trigger (0x13).
//!
//! The captured frame has a 301-byte body: a 29-byte header (the total trigger level at
//! byte 6), sixteen per-level count bytes, and a 256-byte pattern of sixteen levels by
//! sixteen bytes. Each pattern byte holds two 4-bit channel codes; the written mapping is
//! low = 0, high = 1, disabled = 2, rising = 3, falling = 4, change = 5. A level's sixteen bytes
//! run from channel 31 down to channel 0, so channels 1 and 0 share the last byte (channel 0 in
//! the low nibble); we measured this on the device with the PWM outputs wired to the inputs. The
//! trigger only waits when the setup carries a trigger position; see `PROTOCOL.md`.

use std::fmt;

use super::wire::{Frame, cmd};

/// The advanced trigger body length.
pub const ADVANCED_BODY_LEN: usize = 301;
/// The number of trigger levels.
pub const LEVELS: usize = 16;
/// The number of channels.
pub const CHANNELS: usize = 32;
/// The pattern bytes per level (two channels per byte).
pub const LEVEL_BYTES: usize = CHANNELS / 2;
/// The header length before the per-level counts.
pub const HEADER_LEN: usize = 29;
/// The per-level continuous flags' offset (frame 0x10-0x1f).
pub const CONTINUOUS_OFFSET: usize = 13;
/// The per-level count bytes' offset.
pub const COUNTS_OFFSET: usize = HEADER_LEN;
/// The pattern's offset.
pub const PATTERN_OFFSET: usize = COUNTS_OFFSET + LEVELS;

/// The per-channel trigger code.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Code {
    Low = 0,
    High = 1,
    Disabled = 2,
    Rising = 3,
    Falling = 4,
    Change = 5,
}

/// A level or channel outside the trigger grid.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TriggerError {
    OutOfRange,
}

impl fmt::Display for TriggerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("A trigger level or channel is out of range.")
    }
}

impl std::error::Error for TriggerError {}

/// The parallel trigger's levels and pattern.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AdvancedTrigger {
    /// The total trigger level byte, at header offset 6.
    pub total_level: u8,
    /// The sixteen per-level counts.
    pub counts: [u8; LEVELS],
    /// The sixteen levels, each sixteen bytes of paired 4-bit codes.
    pub pattern: [u8; LEVELS * LEVEL_BYTES],
    /// Whether each level keeps triggering (the captured app leaves every one off).
    pub continuous: [bool; LEVELS],
}

impl AdvancedTrigger {
    /// The captured default: level `total_level`, every count 1, every channel disabled.
    pub fn all_disabled(total_level: u8) -> Self {
        Self {
            total_level,
            counts: [1; LEVELS],
            pattern: [Code::Disabled as u8 * 0x11; LEVELS * LEVEL_BYTES],
            continuous: [false; LEVELS],
        }
    }

    /// The 301-byte body.
    pub fn body(&self) -> [u8; ADVANCED_BODY_LEN] {
        let mut body = [0; ADVANCED_BODY_LEN];
        body[6] = self.total_level;
        for (level, &on) in self.continuous.iter().enumerate() {
            body[CONTINUOUS_OFFSET + level] = u8::from(on);
        }
        body[COUNTS_OFFSET..COUNTS_OFFSET + LEVELS].copy_from_slice(&self.counts);
        body[PATTERN_OFFSET..].copy_from_slice(&self.pattern);
        body
    }

    /// The 0x13 frame.
    pub fn frame(&self) -> Frame {
        Frame::new(cmd::ADVANCED_TRIGGER, self.body().to_vec()).expect("a 301-byte body fits the size field")
    }

    /// Sets one channel's code in one level.
    pub fn set(&mut self, level: usize, channel: usize, code: Code) -> Result<(), TriggerError> {
        if level >= LEVELS || channel >= CHANNELS {
            return Err(TriggerError::OutOfRange);
        }
        let index = level * LEVEL_BYTES + (LEVEL_BYTES - 1 - channel / 2);
        let shift = if channel.is_multiple_of(2) { 0 } else { 4 };
        let mask = 0x0f << shift;
        self.pattern[index] = (self.pattern[index] & !mask) | ((code as u8) << shift);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bytes(hex: &str) -> Vec<u8> {
        let hex: String = hex.chars().filter(|c| c.is_ascii_hexdigit()).collect();
        (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).expect("hex")).collect()
    }

    const CAPTURED_BODY: &str = "00000000000001000000000000000000000000000000000000000000000101010101010101010101010101010122222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222";

    #[test]
    fn the_captured_default_round_trips() {
        let trigger = AdvancedTrigger::all_disabled(1);
        assert_eq!(trigger.body().to_vec(), bytes(CAPTURED_BODY));
        let frame = format!("00000000000000000a132f01{CAPTURED_BODY}0b41e071cf");
        assert_eq!(trigger.frame().encode(), bytes(&frame));
    }

    #[test]
    fn a_channel_code_lands_in_its_nibble() {
        let mut trigger = AdvancedTrigger::all_disabled(1);
        // measured: level 0 with its last byte 0x23 fired on a channel-0 rising edge, 0x32 on
        // channel 1's
        trigger.set(0, 0, Code::Rising).expect("channel 0");
        assert_eq!(trigger.body()[PATTERN_OFFSET + LEVEL_BYTES - 1], 0x23);
        trigger.set(0, 1, Code::High).expect("channel 1");
        assert_eq!(trigger.body()[PATTERN_OFFSET + LEVEL_BYTES - 1], 0x13);
        trigger.set(1, 31, Code::Falling).expect("channel 31");
        assert_eq!(trigger.body()[PATTERN_OFFSET + LEVEL_BYTES], 0x42, "level 1 starts with channel 31");
    }

    #[test]
    fn out_of_range_levels_are_rejected() {
        let mut trigger = AdvancedTrigger::all_disabled(1);
        assert_eq!(trigger.set(LEVELS, 0, Code::High), Err(TriggerError::OutOfRange));
        assert_eq!(trigger.set(0, CHANNELS, Code::High), Err(TriggerError::OutOfRange));
    }
}
