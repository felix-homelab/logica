//! The DLA-32 Plus wire packets (facts in `PROTOCOL.md`).
//!
//! A frame is 8 zero preamble bytes, the `0x0a` start marker, the command id, a little-endian
//! size that includes its own two bytes, the body, the `0x0b` end marker, and a little-endian
//! CRC. The CRC covers the bytes from the start marker through the last body byte; the
//! preamble and the end marker are not covered.
//!
//! The CRC is a reflected CRC-32 with polynomial `0x04C11DB7`, initial value `0x50000000` and
//! final XOR `0xffffffff`. This was verified against the captured frames and the written
//! example in the spike (`usb-spike.md`).

use std::fmt;

/// The eight zero bytes before the start marker.
pub const PREAMBLE_LEN: usize = 8;
/// The packet start marker.
pub const START: u8 = 0x0a;
/// The packet end marker, after the body.
pub const END: u8 = 0x0b;
/// The CRC's initial register value, before reflection.
pub const CRC_INIT: u32 = 0x5000_0000;
/// The CRC's final XOR.
pub const CRC_XOROUT: u32 = 0xffff_ffff;
/// The shortest frame: preamble, start, command, size, end and CRC, with no body.
pub const MIN_FRAME_LEN: usize = PREAMBLE_LEN + 1 + 1 + 2 + 1 + 4;

/// The command ids seen or described so far.
pub mod cmd {
    /// Setup and configure.
    pub const SETUP: u8 = 0x11;
    /// Channel configuration; in the captured app this also starts the stream.
    pub const CHANNELS: u8 = 0x12;
    /// Advanced trigger, Buffer mode only.
    pub const ADVANCED_TRIGGER: u8 = 0x13;
    /// Stop the stream.
    pub const STOP: u8 = 0x15;
    /// The PWM outputs: a channel byte alone switches one on, and the channel byte plus
    /// its frequency and duty switches it off (and sets those parameters).
    pub const PWM: u8 = 0x17;
    /// MCU query; a 512-byte packet outside the preamble/CRC framing.
    pub const MCU: u8 = 0x87;
}

/// A command and its body, before framing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frame {
    pub cmd: u8,
    pub body: Vec<u8>,
}

/// A wire packet that cannot be built or read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WireError {
    /// The buffer is shorter than a frame.
    TooShort { got: usize },
    /// The eight bytes before the start marker are not zero.
    Preamble,
    /// The start marker is not `0x0a`.
    Start(u8),
    /// The size is less than its own two bytes.
    Size(u16),
    /// The buffer ends before the size says it does.
    Truncated { size: usize, got: usize },
    /// The end marker is not `0x0b`.
    End(u8),
    /// The stored CRC does not match the bytes.
    Crc { found: u32, expected: u32 },
    /// The body does not fit the 16-bit size field.
    BodyTooLong,
    /// A padded frame does not fit the requested buffer length.
    PaddedTooShort { needed: usize, got: usize },
    /// The sample count does not fit the five-byte setup field.
    SamplesTooLarge,
}

impl fmt::Display for WireError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            WireError::TooShort { got } => {
                write!(f, "A DLA packet needs at least {MIN_FRAME_LEN} bytes; this one has {got}.")
            }
            WireError::Preamble => f.write_str("The eight bytes before a DLA packet must be zero."),
            WireError::Start(b) => {
                write!(f, "A DLA packet must start with 0x0a; this one starts with 0x{b:02x}.")
            }
            WireError::Size(size) => {
                write!(f, "A DLA packet size includes its two size bytes, so it is at least 2; it is {size}.")
            }
            WireError::Truncated { size, got } => {
                write!(f, "The packet needs {size} bytes, but only {got} arrived.")
            }
            WireError::End(b) => {
                write!(f, "A DLA packet must end its body with 0x0b; this one has 0x{b:02x}.")
            }
            WireError::Crc { found, expected } => {
                write!(f, "The packet CRC is 0x{found:08x}, but its bytes give 0x{expected:08x}.")
            }
            WireError::BodyTooLong => f.write_str("The packet body is too long for the 16-bit size field."),
            WireError::PaddedTooShort { needed, got } => {
                write!(f, "The packet is {needed} bytes, longer than the {got}-byte buffer.")
            }
            WireError::SamplesTooLarge => {
                f.write_str("The sample count does not fit the five-byte setup field.")
            }
        }
    }
}

impl std::error::Error for WireError {}

impl Frame {
    /// Builds a frame, checking that the body fits the size field.
    pub fn new(cmd: u8, body: impl Into<Vec<u8>>) -> Result<Self, WireError> {
        let body = body.into();
        if body.len() > usize::from(u16::MAX) - 2 {
            return Err(WireError::BodyTooLong);
        }
        Ok(Frame { cmd, body })
    }

    /// The frame's length on the wire, including the preamble and CRC.
    pub fn encoded_len(&self) -> usize {
        PREAMBLE_LEN + 1 + 1 + 2 + self.body.len() + 1 + 4
    }

    /// The frame with no trailing padding.
    pub fn encode(&self) -> Vec<u8> {
        self.encode_padded(self.encoded_len()).expect("a frame always encodes")
    }

    /// The frame inside a buffer of at least `min_len` bytes, zero-filled after the CRC.
    ///
    /// The app sends the setup, channel and stop frames in a 2048-byte buffer.
    pub fn encode_padded(&self, min_len: usize) -> Result<Vec<u8>, WireError> {
        let len = self.encoded_len();
        if min_len < len {
            return Err(WireError::PaddedTooShort { needed: len, got: min_len });
        }
        let size = u16::try_from(self.body.len() + 2).map_err(|_| WireError::BodyTooLong)?;
        let mut out = Vec::with_capacity(min_len);
        out.resize(PREAMBLE_LEN, 0);
        out.push(START);
        out.push(self.cmd);
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&self.body);
        out.push(END);
        let crc = crc32(&out[PREAMBLE_LEN..out.len() - 1]);
        out.extend_from_slice(&crc.to_le_bytes());
        out.resize(min_len, 0);
        Ok(out)
    }

    /// Reads the first frame in `buf`, returning it and its length on the wire.
    pub fn decode(buf: &[u8]) -> Result<(Self, usize), WireError> {
        if buf.len() < MIN_FRAME_LEN {
            return Err(WireError::TooShort { got: buf.len() });
        }
        if buf[..PREAMBLE_LEN].iter().any(|&b| b != 0) {
            return Err(WireError::Preamble);
        }
        let start = buf[PREAMBLE_LEN];
        if start != START {
            return Err(WireError::Start(start));
        }
        let cmd = buf[PREAMBLE_LEN + 1];
        let size = u16::from_le_bytes([buf[PREAMBLE_LEN + 2], buf[PREAMBLE_LEN + 3]]);
        if size < 2 {
            return Err(WireError::Size(size));
        }
        let body_len = usize::from(size - 2);
        let body_start = PREAMBLE_LEN + 1 + 1 + 2;
        let end = body_start + body_len;
        let frame_len = end + 1 + 4;
        if buf.len() < frame_len {
            return Err(WireError::Truncated { size: frame_len, got: buf.len() });
        }
        if buf[end] != END {
            return Err(WireError::End(buf[end]));
        }
        let found = u32::from_le_bytes([buf[end + 1], buf[end + 2], buf[end + 3], buf[end + 4]]);
        let expected = crc32(&buf[PREAMBLE_LEN..end]);
        if found != expected {
            return Err(WireError::Crc { found, expected });
        }
        Ok((Frame { cmd, body: buf[body_start..end].to_vec() }, frame_len))
    }
}

/// The reflected CRC-32 used by DLA frames.
///
/// `data` starts at the `0x0a` start marker and ends at the last body byte; the preamble and
/// the `0x0b` end marker are not included.
pub fn crc32(data: &[u8]) -> u32 {
    let mut crc = CRC_INIT.reverse_bits();
    for &byte in data {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = if crc & 1 != 0 { (crc >> 1) ^ 0xedb8_8320 } else { crc >> 1 };
        }
    }
    crc ^ CRC_XOROUT
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    const FIXTURE: &str = include_str!("../../fixtures/wire-frames-2026-12-02.jsonl");

    fn bytes(hex: &str) -> Vec<u8> {
        let hex: String = hex.chars().filter(|c| c.is_ascii_hexdigit()).collect();
        assert!(hex.len().is_multiple_of(2), "odd hex string");
        (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).expect("hex")).collect()
    }

    fn command(row: &Value) -> u8 {
        let text = row["cmd"].as_str().expect("cmd");
        u8::from_str_radix(text.trim_start_matches("0x"), 16).expect("command id")
    }

    fn body(row: &Value) -> Vec<u8> {
        row.get("body").and_then(Value::as_str).map(bytes).unwrap_or_default()
    }

    /// The exact frame the captured row describes, built from its fields.
    fn expected_frame(row: &Value) -> Vec<u8> {
        let cmd = command(row);
        let body = body(row);
        let size = u16::try_from(body.len() + 2).expect("size");
        let mut out = vec![0; PREAMBLE_LEN];
        out.push(START);
        out.push(cmd);
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&body);
        out.push(END);
        let crc = crc32(&out[PREAMBLE_LEN..out.len() - 1]);
        out.extend_from_slice(&crc.to_le_bytes());
        out
    }

    fn rows() -> Vec<Value> {
        FIXTURE
            .lines()
            .filter(|l| !l.trim().is_empty())
            .map(|l| serde_json::from_str(l).expect("fixture line"))
            .collect()
    }

    #[test]
    fn captured_frames_round_trip() {
        let mut checked = 0;
        for row in rows() {
            let kind = row["kind"].as_str().unwrap_or_default();
            if kind != "fpga-wire-frame" && kind != "verification" {
                continue;
            }
            let cmd = command(&row);
            let body = body(&row);
            let frame = Frame::new(cmd, body.clone()).expect("frame");
            let encoded = frame.encode();
            assert_eq!(encoded, expected_frame(&row), "encoded bytes for 0x{cmd:02x}");
            assert_eq!(
                encoded[encoded.len() - 4..].to_vec(),
                bytes(row["crc"].as_str().expect("crc")),
                "stored CRC for 0x{cmd:02x}"
            );
            let crc_bytes = bytes(row["crc"].as_str().expect("crc"));
            let stored = u32::from_le_bytes([crc_bytes[0], crc_bytes[1], crc_bytes[2], crc_bytes[3]]);
            assert_eq!(crc32(&encoded[PREAMBLE_LEN..encoded.len() - 5]), stored);
            let (decoded, len) = Frame::decode(&encoded).expect("decode");
            assert_eq!(decoded, frame);
            assert_eq!(len, encoded.len());
            checked += 1;
        }
        assert_eq!(
            checked, 9,
            "the stream, buffer, instant and advanced-trigger frames plus the written example"
        );
    }

    #[test]
    fn frames_pad_to_the_usb_buffer() {
        let frame = Frame::new(cmd::STOP, Vec::new()).expect("frame");
        let padded = frame.encode_padded(2048).expect("padding");
        assert_eq!(padded.len(), 2048);
        assert_eq!(&padded[..frame.encoded_len()], frame.encode());
        assert!(padded[frame.encoded_len()..].iter().all(|&b| b == 0));
        let (decoded, len) = Frame::decode(&padded).expect("decode");
        assert_eq!(decoded, frame);
        assert_eq!(len, frame.encoded_len());
        assert_eq!(
            frame.encode_padded(10).unwrap_err(),
            WireError::PaddedTooShort { needed: frame.encoded_len(), got: 10 }
        );
    }

    #[test]
    fn errors_explain_what_is_wrong() {
        let frame = Frame::new(cmd::CHANNELS, vec![0, 0xff]).expect("frame").encode();

        let err = Frame::decode(&frame[..10]).unwrap_err();
        assert_eq!(err, WireError::TooShort { got: 10 });
        assert!(err.to_string().contains("at least"));

        let mut bad = frame.clone();
        bad[0] = 1;
        assert_eq!(Frame::decode(&bad).unwrap_err(), WireError::Preamble);

        let mut bad = frame.clone();
        bad[PREAMBLE_LEN] = 0;
        assert_eq!(Frame::decode(&bad).unwrap_err(), WireError::Start(0));

        let mut bad = frame.clone();
        bad[PREAMBLE_LEN + 2] = 1;
        bad[PREAMBLE_LEN + 3] = 0;
        assert_eq!(Frame::decode(&bad).unwrap_err(), WireError::Size(1));

        let err = Frame::decode(&frame[..frame.len() - 1]).unwrap_err();
        assert!(matches!(err, WireError::Truncated { .. }), "{err}");

        let mut bad = frame.clone();
        let end = frame.len() - 5;
        bad[end] = 0;
        assert_eq!(Frame::decode(&bad).unwrap_err(), WireError::End(0));

        let mut bad = frame.clone();
        let last = bad.len() - 1;
        bad[last] ^= 0xff;
        let err = Frame::decode(&bad).unwrap_err();
        assert!(matches!(err, WireError::Crc { .. }), "{err}");
        assert!(err.to_string().contains("CRC"));

        assert_eq!(
            Frame::new(cmd::SETUP, vec![0; usize::from(u16::MAX)]).unwrap_err(),
            WireError::BodyTooLong
        );
    }
}
