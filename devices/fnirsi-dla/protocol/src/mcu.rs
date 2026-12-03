//! The DLA MCU's application packets (see `PROTOCOL.md`, Identification).
//!
//! These are 512-byte packets written to endpoint `0x02` with replies read on `0x82`. They
//! are not the 8-byte-preamble/CRC FPGA frames; the full application framing has not been
//! decoded. The captured startup sequence is `0x0b`, `0x81`, `0x10`; the `0x10` reply
//! contains ASCII `DL32`, which the app uses to recognise the model (the USB VID:PID is
//! shared with other WCH devices).

/// The MCU packet length.
pub const PACKET_LEN: usize = 512;
/// The reply buffer size.
///
/// Read at least the endpoint's max packet (1024 on USB 3): a 512-byte read on `0x82` failed
/// on nusb's macOS backend, while a 1024-byte read returned the short 512-byte reply.
pub const REPLY_LEN: usize = 1024;
/// The packet start marker; the same byte as the FPGA frames.
pub const START: u8 = 0x0a;
/// The model bytes in the `0x10` reply.
pub const MODEL_DL32: &[u8] = b"DL32";
/// The model bytes' length.
const MODEL_DL32_LEN: usize = 4;
/// The commands the app sends before the FPGA frames: reset/clear, MCU information, device
/// information.
pub const IDENTIFY_COMMANDS: [u8; 3] = [0x0b, 0x81, 0x10];

/// A zero-filled MCU packet with the start marker, command and little-endian size.
///
/// The size field is not fully understood; the app sends `0x0000` for `0x0b`, `0x81` and
/// `0x10`, and `0x0001` for `0x87`.
pub fn request(cmd: u8, size: u16) -> [u8; PACKET_LEN] {
    let mut out = [0; PACKET_LEN];
    out[0] = START;
    out[1] = cmd;
    out[2..4].copy_from_slice(&size.to_le_bytes());
    out
}

/// The firmware version from the `0x10` reply.
///
/// The captured reply has `01 03 20` before the model, which reads as 1.3.32; the bytes after it
/// (`01 00 01 00`) are not yet understood and are not shown. Without a plausible three-part
/// version the raw bytes are returned as hex instead of a guess.
pub fn firmware(response: &[u8]) -> Option<String> {
    let start = response.windows(MODEL_DL32_LEN).position(|w| w == MODEL_DL32)?;
    let from = start.checked_sub(8)?;
    let bytes = &response[from..start];
    let version = &bytes[1..4.min(bytes.len())];
    if version.len() == 3 {
        return Some(format!("{}.{}.{}", version[0], version[1], version[2]));
    }
    let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    (!hex.is_empty()).then_some(hex)
}

/// The model named by an MCU reply, if it is the DLA-32 Plus.
///
/// Other WCH devices share `1a86:5537`; a reply without `DL32` is not this analyser.
pub fn model(response: &[u8]) -> Option<&'static str> {
    if response.windows(MODEL_DL32.len()).any(|window| window == MODEL_DL32) {
        Some("DLA-32 Plus")
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    const FIXTURE: &str = include_str!("../../fixtures/wire-frames-2026-12-02.jsonl");

    fn bytes(hex: &str) -> Vec<u8> {
        let hex: String = hex.chars().filter(|c| c.is_ascii_hexdigit()).collect();
        (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).expect("hex")).collect()
    }

    #[test]
    fn requests_are_the_captured_prefixes() {
        for (cmd, size, prefix) in
            [(0x0b, 0u16, "0a0b0000"), (0x81, 0, "0a810000"), (0x10, 0, "0a100000"), (0x87, 1, "0a870100")]
        {
            let packet = request(cmd, size);
            assert_eq!(packet.len(), PACKET_LEN);
            assert_eq!(&packet[..4], bytes(prefix).as_slice(), "0x{cmd:02x}");
            assert!(packet[4..].iter().all(|&b| b == 0));
        }
    }

    #[test]
    fn the_firmware_bytes_become_a_version() {
        let reply = bytes("0a020d00ff0001032001000100444c3332000b");
        assert_eq!(firmware(&reply).as_deref(), Some("1.3.32"));
        assert_eq!(firmware(&[0xff; PACKET_LEN]), None);
    }

    #[test]
    fn the_dl32_reply_names_the_model() {
        let reply = bytes("0a020d00ff0001032001000100444c3332000b");
        assert_eq!(model(&reply), Some("DLA-32 Plus"));
        assert_eq!(model(&[0xff; PACKET_LEN]), None);
        assert_eq!(model(&bytes("0a810161010101000100")), None);
    }

    #[test]
    fn the_fixture_identification_rows_match() {
        let rows: Vec<Value> = FIXTURE
            .lines()
            .filter(|line| !line.trim().is_empty())
            .map(|line| serde_json::from_str(line).expect("fixture line"))
            .collect();
        let mut checked = 0;
        for row in rows.iter().filter(|row| row["kind"] == "mcu-identification") {
            let cmd_text = row["cmd"].as_str().expect("cmd");
            let cmd = u8::from_str_radix(cmd_text.trim_start_matches("0x"), 16).expect("cmd id");
            let prefix = bytes(row["request_prefix"].as_str().expect("request prefix"));
            let size = u16::from_le_bytes([prefix[2], prefix[3]]);
            assert_eq!(&request(cmd, size)[..4], prefix.as_slice());
            if let Some(prefix) = row.get("response_prefix").and_then(Value::as_str) {
                let reply = bytes(prefix);
                if row.get("model").and_then(Value::as_str).is_some() {
                    assert_eq!(model(&reply), Some("DLA-32 Plus"));
                }
            }
            checked += 1;
        }
        assert_eq!(checked, 3);
    }
}
