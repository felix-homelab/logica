//! The commands of our own MCU firmware and its replies (`firmware/application/README.md`; the
//! authoritative byte layout is the head of `firmware/application/src/commands.rs`).
//!
//! Like [`crate::boot`] this uses `core` only and does no I/O. Commands and replies have the
//! bootloader's shape: a command is `0x0A`, a command byte and its arguments; a reply is 64
//! bytes, `0x0A`, the command byte, a status (1 done, 0 refused), the reason in byte 3 when
//! refused, and the result from byte 4. The firmware also takes the boot selection and the
//! restart of [`crate::boot`] (`0x89`, `0x90`).
//!
//! The firmware cannot capture. What is here is what it can do: say what it is, switch the
//! FPGA's supply, read its ports, set single lines to the FPGA, and go back to the bootloader.

use crate::boot::{MARK, REPLY_BYTES, ReplyError, VERSION};

/// The protocol version a firmware of ours reports in its description.
pub const PROTOCOL_VERSION: u8 = 1;
/// Byte 9 of the `0x81` reply that says "this is our firmware" (2 is our bootloader).
pub const FIRMWARE_KIND: u8 = 3;

pub const DESCRIBE: u8 = 0xD0;
pub const ENTER_BOOTLOADER: u8 = 0xD1;
pub const FPGA_SUPPLY: u8 = 0xD2;
pub const READ_PORTS: u8 = 0xD3;
pub const SET_LINE: u8 = 0xD4;

/// Description, byte 10: the firmware switches the FPGA's supply.
pub const CAN_SWITCH_FPGA_SUPPLY: u8 = 0x01;
/// Description, byte 10: the firmware reads its ports and sets single lines to the FPGA.
pub const CAN_SET_LINES: u8 = 0x02;

/// The model byte of a DLA-32 Plus and of a DLA-16 Plus.
pub const MODEL_DLA32: u8 = 0xFA;
pub const MODEL_DLA16: u8 = 0xFC;

/// Whether the reply to `0x81` comes from a firmware of ours.
pub fn is_ours(raw: &[u8]) -> bool {
    matches!(raw.first_chunk::<REPLY_BYTES>(), Some(reply) if reply[0] == MARK && reply[1] == VERSION && reply[9] == FIRMWARE_KIND)
}

/// `0xD0`: what the firmware is.
pub fn describe() -> [u8; 2] {
    [MARK, DESCRIBE]
}

/// `0xD1`: restart into the bootloader and stay there. It gets no reply.
pub fn enter_bootloader() -> [u8; 2] {
    [MARK, ENTER_BOOTLOADER]
}

/// What to do with the FPGA's supply.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Supply {
    Off = 0,
    On = 1,
    /// Off and on again: the FPGA loads the image in its flash anew.
    OffAndOn = 2,
}

/// `0xD2`: switch the FPGA's supply.
pub fn fpga_supply(supply: Supply) -> [u8; 3] {
    [MARK, FPGA_SUPPLY, supply as u8]
}

/// `0xD3`: read the ports.
pub fn read_ports() -> [u8; 2] {
    [MARK, READ_PORTS]
}

/// A port of the MCU.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Port {
    A = 0,
    B = 1,
}

/// What the MCU does with a line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Mode {
    /// An input with no resistor.
    Float = 0,
    /// An input, pulled down weakly.
    PullDown = 1,
    /// An input, pulled up weakly.
    PullUp = 2,
    DriveLow = 3,
    DriveHigh = 4,
}

/// `0xD4`: set one line to the FPGA. The firmware refuses pins that are no such line.
pub fn set_line(port: Port, pin: u8, mode: Mode) -> [u8; 5] {
    [MARK, SET_LINE, port as u8, pin, mode as u8]
}

/// Why the firmware refused a command.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refused {
    /// The command was too short or named something that does not exist.
    Malformed,
    /// The pin is not a line to the FPGA, or not one the MCU may drive.
    NotALine,
    /// A line is driven only while the FPGA has its supply.
    SupplyOff,
    /// A reason this version does not know, or none.
    Other(u8),
}

impl Refused {
    /// For `0xD4`. `0xD2` gives no reason: it is refused only for an argument it does not know.
    fn of_line(reason: u8) -> Self {
        match reason {
            1 => Self::Malformed,
            2 => Self::NotALine,
            3 => Self::SupplyOff,
            other => Self::Other(other),
        }
    }

    pub fn reason(&self) -> &'static str {
        match self {
            Self::Malformed => "the command names a port, pin or setting that does not exist",
            Self::NotALine => "that pin is not a line to the FPGA, or not one the MCU may drive",
            Self::SupplyOff => "a line is driven only while the FPGA has its supply",
            Self::Other(_) => "the firmware does not know that argument",
        }
    }
}

/// Why a reply could not be used.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    Reply(ReplyError),
    Refused(Refused),
}

/// The reply to `expected`, checked for its mark and its command byte. The status is the
/// caller's to read.
fn body(expected: u8, raw: &[u8]) -> Result<&[u8; REPLY_BYTES], Error> {
    let reply = raw.first_chunk::<REPLY_BYTES>().ok_or(Error::Reply(ReplyError::NotAReply))?;
    if reply[0] != MARK {
        return Err(Error::Reply(ReplyError::NotAReply));
    }
    if reply[1] != expected {
        return Err(Error::Reply(ReplyError::WrongCommand { expected, got: reply[1] }));
    }
    Ok(reply)
}

/// What a firmware of ours says about itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Description {
    pub protocol: u8,
    /// Major, minor, patch.
    pub version: [u8; 3],
    /// The model byte: [`MODEL_DLA32`], [`MODEL_DLA16`], or what the factory block holds.
    pub model: u8,
    /// The USB link the firmware runs: 2 or 3.
    pub link: u8,
    /// What it can do: [`CAN_SWITCH_FPGA_SUPPLY`], [`CAN_SET_LINES`].
    pub capabilities: u8,
    pub fpga_supply_on: bool,
}

impl Description {
    /// The model's name and its number of channels, when the model byte is one we know.
    pub fn model_name(&self) -> Option<(&'static str, u8)> {
        match self.model {
            MODEL_DLA32 => Some(("FNIRSI DLA-32 Plus", 32)),
            MODEL_DLA16 => Some(("FNIRSI DLA-16 Plus", 16)),
            _ => None,
        }
    }
}

/// Reads the reply to `0xD0`.
pub fn parse_describe(raw: &[u8]) -> Result<Description, Error> {
    let reply = body(DESCRIBE, raw)?;
    if reply[2] != 1 {
        return Err(Error::Refused(Refused::Other(reply[3])));
    }
    Ok(Description {
        protocol: reply[4],
        version: [reply[5], reply[6], reply[7]],
        model: reply[8],
        link: reply[9],
        capabilities: reply[10],
        fpga_supply_on: reply[11] != 0,
    })
}

/// Reads the reply to `0xD2`: whether the supply is on now.
pub fn parse_fpga_supply(raw: &[u8]) -> Result<bool, Error> {
    let reply = body(FPGA_SUPPLY, raw)?;
    if reply[2] != 1 {
        return Err(Error::Refused(Refused::Other(0)));
    }
    Ok(reply[3] != 0)
}

/// The MCU's two ports as `0xD3` reports them. Bit n is pin n.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ports {
    /// The levels at the pins of port A and port B.
    pub levels: [u32; 2],
    /// Which pins of port A and port B the MCU drives.
    pub driven: [u32; 2],
}

/// Reads the reply to `0xD3`.
pub fn parse_ports(raw: &[u8]) -> Result<Ports, Error> {
    let reply = body(READ_PORTS, raw)?;
    if reply[2] != 1 {
        return Err(Error::Refused(Refused::Other(reply[3])));
    }
    let word = |at: usize| u32::from_le_bytes([reply[at], reply[at + 1], reply[at + 2], reply[at + 3]]);
    Ok(Ports { levels: [word(4), word(8)], driven: [word(12), word(16)] })
}

/// Reads the reply to `0xD4`.
pub fn parse_set_line(raw: &[u8]) -> Result<(), Error> {
    let reply = body(SET_LINE, raw)?;
    if reply[2] != 1 {
        return Err(Error::Refused(Refused::of_line(reply[3])));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reply(code: u8, status: u8, rest: &[u8]) -> [u8; REPLY_BYTES] {
        let mut raw = [0; REPLY_BYTES];
        raw[..3].copy_from_slice(&[MARK, code, status]);
        raw[3..3 + rest.len()].copy_from_slice(rest);
        raw
    }

    #[test]
    fn the_commands_have_the_bytes_the_firmware_documents() {
        assert_eq!(describe(), [0x0A, 0xD0]);
        assert_eq!(enter_bootloader(), [0x0A, 0xD1]);
        assert_eq!(fpga_supply(Supply::Off), [0x0A, 0xD2, 0]);
        assert_eq!(fpga_supply(Supply::On), [0x0A, 0xD2, 1]);
        assert_eq!(fpga_supply(Supply::OffAndOn), [0x0A, 0xD2, 2]);
        assert_eq!(read_ports(), [0x0A, 0xD3]);
        assert_eq!(set_line(Port::B, 23, Mode::DriveHigh), [0x0A, 0xD4, 1, 23, 4]);
        assert_eq!(set_line(Port::A, 6, Mode::PullDown), [0x0A, 0xD4, 0, 6, 1]);
    }

    #[test]
    fn our_firmware_is_known_by_byte_nine_of_the_version_reply() {
        let mut raw = reply(VERSION, 1, &[0x61, 0, 2, 1, 0, 0, 3]);
        assert!(is_ours(&raw));
        raw[9] = 2; // our bootloader
        assert!(!is_ours(&raw));
        raw[9] = 0; // FNIRSI's firmware
        assert!(!is_ours(&raw));
        assert!(!is_ours(&reply(DESCRIBE, 1, &[0, 0, 0, 0, 0, 0, 3])));
        assert!(!is_ours(&[0x0A, 0x81, 1]), "too short");
    }

    #[test]
    fn a_description_is_read() {
        let raw = reply(DESCRIBE, 1, &[0, 1, 0, 2, 0, 0xFA, 2, 3, 1]);
        let description = parse_describe(&raw).unwrap();
        assert_eq!(
            description,
            Description {
                protocol: 1,
                version: [0, 2, 0],
                model: 0xFA,
                link: 2,
                capabilities: CAN_SWITCH_FPGA_SUPPLY | CAN_SET_LINES,
                fpga_supply_on: true
            }
        );
        assert_eq!(description.model_name(), Some(("FNIRSI DLA-32 Plus", 32)));
        assert_eq!(Description { model: 0xFC, ..description }.model_name(), Some(("FNIRSI DLA-16 Plus", 16)));
        assert_eq!(Description { model: 0x00, ..description }.model_name(), None);
    }

    #[test]
    fn the_ports_are_four_little_endian_numbers() {
        let mut rest = vec![0];
        for word in [0x1122_3344u32, 0x5566_7788, 0x0020_0E00, 0x01C0_0000] {
            rest.extend_from_slice(&word.to_le_bytes());
        }
        assert_eq!(
            parse_ports(&reply(READ_PORTS, 1, &rest)),
            Ok(Ports { levels: [0x1122_3344, 0x5566_7788], driven: [0x0020_0E00, 0x01C0_0000] })
        );
    }

    #[test]
    fn the_supply_reply_says_whether_it_is_on_and_a_refusal_is_one() {
        assert_eq!(parse_fpga_supply(&reply(FPGA_SUPPLY, 1, &[1])), Ok(true));
        assert_eq!(parse_fpga_supply(&reply(FPGA_SUPPLY, 1, &[0])), Ok(false));
        // refused: byte 3 is still the supply, not a reason
        assert_eq!(parse_fpga_supply(&reply(FPGA_SUPPLY, 0, &[1])), Err(Error::Refused(Refused::Other(0))));
    }

    #[test]
    fn a_refused_line_says_why() {
        assert_eq!(parse_set_line(&reply(SET_LINE, 1, &[0])), Ok(()));
        for (reason, refused) in
            [(1, Refused::Malformed), (2, Refused::NotALine), (3, Refused::SupplyOff), (9, Refused::Other(9))]
        {
            assert_eq!(parse_set_line(&reply(SET_LINE, 0, &[reason])), Err(Error::Refused(refused)));
        }
    }

    #[test]
    fn what_is_not_the_reply_to_the_command_is_not_read() {
        assert_eq!(parse_ports(&[0x0A, 0xD3, 1]), Err(Error::Reply(ReplyError::NotAReply)));
        let mut raw = reply(READ_PORTS, 1, &[]);
        raw[0] = 0;
        assert_eq!(parse_ports(&raw), Err(Error::Reply(ReplyError::NotAReply)));
        assert_eq!(
            parse_describe(&reply(READ_PORTS, 1, &[])),
            Err(Error::Reply(ReplyError::WrongCommand { expected: DESCRIBE, got: READ_PORTS }))
        );
    }
}
