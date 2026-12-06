//! The DLA MCU's application packets (see `PROTOCOL.md`, Identification).
//!
//! These are 512-byte packets written to endpoint `0x02` with replies read on `0x82`. They
//! are not the 8-byte-preamble/CRC FPGA frames; the full application framing has not been
//! decoded. The captured startup sequence is `0x0b`, `0x81`, `0x10`; the `0x10` reply
//! contains ASCII `DL32` on a DLA-32 Plus and `DL16` on a DLA-16 Plus (the latter is expected
//! from the application's model table, not yet measured), which the app uses to recognise the
//! model (the USB VID:PID is shared with other WCH devices).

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
/// The DLA-16 Plus model bytes (expected; not yet measured).
pub const MODEL_DL16: &[u8] = b"DL16";
/// The model bytes' length.
const MODEL_LEN: usize = 4;
/// The model names the application carries, with the model each names.
const MODELS: [(&[u8], Model); 2] = [(MODEL_DL32, Model::Dla32), (MODEL_DL16, Model::Dla16)];

/// A model in the FNIRSI DLA family.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Model {
    Dla16,
    Dla32,
}

impl Model {
    /// The product name.
    pub fn name(self) -> &'static str {
        match self {
            Self::Dla16 => "DLA-16 Plus",
            Self::Dla32 => "DLA-32 Plus",
        }
    }

    /// The number of input channels.
    pub fn channels(self) -> u32 {
        match self {
            Self::Dla16 => 16,
            Self::Dla32 => 32,
        }
    }

    /// The hardware trigger levels.
    ///
    /// The DLA-16 Plus has the versatile single-level trigger; the DLA-32 Plus has the advanced
    /// serial/parallel trigger of up to 16 levels (product description, 2026).
    pub fn trigger_levels(self) -> u32 {
        match self {
            Self::Dla16 => 1,
            Self::Dla32 => 16,
        }
    }
}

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
    let start = model_at(response)?.0;
    let from = start.checked_sub(8)?;
    let bytes = &response[from..start];
    let version = &bytes[1..4.min(bytes.len())];
    if version.len() == 3 {
        return Some(format!("{}.{}.{}", version[0], version[1], version[2]));
    }
    let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    (!hex.is_empty()).then_some(hex)
}

/// The first model name in a reply and its offset.
fn model_at(response: &[u8]) -> Option<(usize, Model)> {
    for (offset, window) in response.windows(MODEL_LEN).enumerate() {
        for &(code, model) in &MODELS {
            if window == code {
                return Some((offset, model));
            }
        }
    }
    None
}

/// The model named by an MCU reply, if it is a DLA.
///
/// Other WCH devices share `1a86:5537`; a reply without a DLA model name is not this analyser.
pub fn model(response: &[u8]) -> Option<Model> {
    model_at(response).map(|(_, model)| model)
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
        let dl16 = bytes("0a020d00ff0001032001000100444c3136000b");
        assert_eq!(firmware(&dl16).as_deref(), Some("1.3.32"));
        assert_eq!(firmware(&[0xff; PACKET_LEN]), None);
    }

    #[test]
    fn the_model_reply_names_the_model() {
        let reply = bytes("0a020d00ff0001032001000100444c3332000b");
        let dl16 = bytes("0a020d00ff0001032001000100444c3136000b");
        assert_eq!(model(&reply), Some(Model::Dla32));
        assert_eq!(model(&dl16), Some(Model::Dla16));
        assert_eq!(model(&[0xff; PACKET_LEN]), None);
        assert_eq!(model(&bytes("0a810161010101000100")), None);
        assert_eq!(Model::Dla16.name(), "DLA-16 Plus");
        assert_eq!(Model::Dla16.channels(), 16);
        assert_eq!(Model::Dla16.trigger_levels(), 1);
        assert_eq!(Model::Dla32.channels(), 32);
        assert_eq!(Model::Dla32.trigger_levels(), 16);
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
                if let Some(code) = row.get("model").and_then(Value::as_str) {
                    let expected = match code {
                        "DL32" => Model::Dla32,
                        "DL16" => Model::Dla16,
                        other => panic!("unexpected model {other}"),
                    };
                    assert_eq!(model(&reply), Some(expected));
                }
            }
            checked += 1;
        }
        assert_eq!(checked, 3);
    }
}
