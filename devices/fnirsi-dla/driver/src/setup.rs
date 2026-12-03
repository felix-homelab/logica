//! The DLA setup (0x11) and channel (0x12) bodies.
//!
//! The offsets come from the captured Stream, Buffer and Instant frames and from our own
//! measurements on the device (2026-12-03, the PWM outputs wired to the inputs); see
//! `PROTOCOL.md`, "Setup and channel bodies".

use super::wire::{Frame, WireError, cmd};

/// The setup body length.
pub const SETUP_BODY_LEN: usize = 28;
/// The channel body length.
pub const CHANNELS_BODY_LEN: usize = 37;

/// The sample rates by their setup index (body byte 9), measured against the PWM outputs.
/// Index 15 and above fall back to 40 MS/s and are never sent.
pub const RATES_HZ: [u32; 15] = [
    1_000_000,
    2_000_000,
    4_000_000,
    5_000_000,
    10_000_000,
    20_000_000,
    25_000_000,
    40_000_000,
    50_000_000,
    100_000_000,
    125_000_000,
    200_000_000,
    250_000_000,
    500_000_000,
    1_000_000_000,
];

/// The setup index of a rate the device offers.
pub fn rate_index(rate_hz: u32) -> Option<u8> {
    RATES_HZ.iter().position(|&r| r == rate_hz).and_then(|i| u8::try_from(i).ok())
}

/// The capture mode, from setup body byte 1.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Mode {
    /// Continuous stream (vendor "Stream").
    Stream = 0,
    /// Capture to memory and download (vendor "Buffer").
    Buffer = 1,
}

/// The capture method, from setup body byte 2.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Method {
    /// Wait for the trigger.
    Normal = 0,
    /// Capture immediately, ignoring the trigger.
    Instant = 2,
}

/// The setup fields.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Setup {
    pub mode: Mode,
    pub method: Method,
    /// The sample rate in Hz, little-endian at body 5. The vendor app writes it; the device
    /// takes its rate from `rate_index`.
    pub rate_hz: u32,
    /// The rate index at body 9 (see [`RATES_HZ`]).
    pub rate_index: u8,
    /// The threshold in signed hundredths of a volt, little-endian at body 10.
    pub threshold_hundredths: i16,
    /// The threshold preset code at body 12 (0 custom); the device follows the hundredths.
    pub preset: u8,
    /// Body 13-15: the vendor app writes its capture time in ms (low 16 bits) and a list
    /// index; the device was not seen to use them.
    pub app: [u8; 3],
    /// Body 16-17: where the trigger sits in tenths of a percent of the length, little-endian.
    /// Zero starts at once without waiting for the trigger.
    pub trigger_permille: u16,
    /// The total sample count, little-endian in five bytes at body 20.
    pub samples: u64,
}

impl Setup {
    /// The 28-byte setup body.
    pub fn body(&self) -> Result<[u8; SETUP_BODY_LEN], WireError> {
        if self.samples >= 1 << 40 {
            return Err(WireError::SamplesTooLarge);
        }
        let mut body = [0; SETUP_BODY_LEN];
        body[1] = self.mode as u8;
        body[2] = self.method as u8;
        body[3] = 1;
        body[5..9].copy_from_slice(&self.rate_hz.to_le_bytes());
        body[9] = self.rate_index;
        body[10..12].copy_from_slice(&self.threshold_hundredths.to_le_bytes());
        body[12] = self.preset;
        body[13..16].copy_from_slice(&self.app);
        body[16..18].copy_from_slice(&self.trigger_permille.to_le_bytes());
        body[20..25].copy_from_slice(&self.samples.to_le_bytes()[..5]);
        Ok(body)
    }

    /// The setup frame, before it is padded to the 2048-byte write.
    pub fn frame(&self) -> Result<Frame, WireError> {
        Frame::new(cmd::SETUP, self.body()?.to_vec())
    }
}

/// The channel frame.
///
/// Byte 0 is the instant flag (0 normal, 1 instant); bytes 1-4 are the little-endian
/// channel mask (bit n enables channel n).
pub fn channels(instant: bool, mask: u32) -> Frame {
    let mut body = [0; CHANNELS_BODY_LEN];
    body[0] = u8::from(instant);
    body[1..5].copy_from_slice(&mask.to_le_bytes());
    Frame::new(cmd::CHANNELS, body.to_vec()).expect("a 37-byte body fits the size field")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bytes(hex: &str) -> Vec<u8> {
        let hex: String = hex.chars().filter(|c| c.is_ascii_hexdigit()).collect();
        (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).expect("hex")).collect()
    }

    fn check(setup: Setup, body: &str, frame: &str) {
        assert_eq!(setup.body().expect("body").to_vec(), bytes(body), "body");
        assert_eq!(setup.frame().expect("frame").encode(), bytes(frame), "frame");
    }

    #[test]
    fn captured_setups_round_trip() {
        check(
            Setup {
                mode: Mode::Stream,
                method: Method::Normal,
                rate_hz: 50_000_000,
                rate_index: 8,
                threshold_hundredths: 250,
                preset: 1,
                samples: 15_000_000_000,
                app: [0xe0, 0x93, 0x11],
                trigger_permille: 10,
            },
            "000000010080f0fa0208fa0001e093110a00000000d6117e03000000",
            "00000000000000000a111e00000000010080f0fa0208fa0001e093110a00000000d6117e030000000b688ad255",
        );
        check(
            Setup {
                mode: Mode::Buffer,
                method: Method::Normal,
                rate_hz: 50_000_000,
                rate_index: 8,
                threshold_hundredths: 250,
                preset: 1,
                samples: 500_000_000,
                app: [0x10, 0x27, 0x0c],
                trigger_permille: 10,
            },
            "000100010080f0fa0208fa000110270c0a0000000065cd1d00000000",
            "00000000000000000a111e00000100010080f0fa0208fa000110270c0a0000000065cd1d000000000bcd72e109",
        );
        check(
            Setup {
                mode: Mode::Buffer,
                method: Method::Instant,
                rate_hz: 50_000_000,
                rate_index: 8,
                threshold_hundredths: 250,
                preset: 1,
                samples: 50_000_000,
                app: [0xe8, 0x03, 0x09],
                trigger_permille: 10,
            },
            "000102010080f0fa0208fa0001e803090a00000080f0fa0200000000",
            "00000000000000000a111e00000102010080f0fa0208fa0001e803090a00000080f0fa02000000000be5701a47",
        );
        check(
            Setup {
                mode: Mode::Buffer,
                method: Method::Normal,
                rate_hz: 50_000_000,
                rate_index: 8,
                threshold_hundredths: 250,
                preset: 1,
                samples: 50_000_000,
                app: [0xe8, 0x03, 0x09],
                trigger_permille: 10,
            },
            "000100010080f0fa0208fa0001e803090a00000080f0fa0200000000",
            "00000000000000000a111e00000100010080f0fa0208fa0001e803090a00000080f0fa02000000000b8a3b5052",
        );
    }

    #[test]
    fn captured_channel_frames_round_trip() {
        assert_eq!(
            channels(false, 0xff).encode(),
            bytes(
                "00000000000000000a12270000ff00000000000000000000000000000000000000000000000000000000000000000000000b0808c95b"
            )
        );
        assert_eq!(
            channels(true, 0xff).encode(),
            bytes(
                "00000000000000000a12270001ff00000000000000000000000000000000000000000000000000000000000000000000000b171f39db"
            )
        );
    }

    #[test]
    fn a_sample_count_that_does_not_fit_is_rejected() {
        let setup = Setup {
            mode: Mode::Buffer,
            method: Method::Normal,
            rate_hz: 50_000_000,
            rate_index: 8,
            threshold_hundredths: 250,
            preset: 1,
            samples: 1 << 40,
            app: [0x00, 0x00, 0x00],
            trigger_permille: 0,
        };
        assert_eq!(setup.body().unwrap_err(), WireError::SamplesTooLarge);
    }

    #[test]
    fn every_measured_rate_has_its_index() {
        assert_eq!(rate_index(1_000_000), Some(0));
        assert_eq!(rate_index(50_000_000), Some(8));
        assert_eq!(rate_index(1_000_000_000), Some(14));
        assert_eq!(rate_index(30_000_000), None);
    }

    #[test]
    fn the_rate_threshold_and_trigger_position_land_in_their_bytes() {
        let body = Setup {
            mode: Mode::Buffer,
            method: Method::Normal,
            rate_hz: 250_000_000,
            rate_index: 12,
            threshold_hundredths: -100,
            preset: 0,
            app: [0; 3],
            trigger_permille: 778,
            samples: 1_000_000,
        }
        .body()
        .unwrap();
        assert_eq!(body[9], 12);
        assert_eq!(&body[10..13], &[0x9c, 0xff, 0], "-1.00 V, custom");
        assert_eq!(&body[13..16], &[0, 0, 0]);
        assert_eq!(&body[16..18], &[0x0a, 0x03], "77.8 %");
        assert_eq!(&body[20..25], &[0x40, 0x42, 0x0f, 0, 0]);
    }
}
