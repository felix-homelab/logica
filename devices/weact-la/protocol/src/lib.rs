//! The wire format of the WeAct Studio Logic Analyzer V2 (`devices/weact-la/docs/PROTOCOL.md`).
//!
//! No I/O and no dependencies. Every fact here is from the maker's description of the protocol
//! and none is measured. There is deliberately no command for the restart into the bootloader
//! (code `0xAE`): [`Command`] cannot express it.

use std::fmt;

/// WCH's IDs; other devices use them too, so the names below decide which device it is.
pub const VENDOR_ID: u16 = 0x1a86;
pub const PRODUCT_ID: u16 = 0x5537;
pub const MANUFACTURER: &str = "WeAct Studio";
pub const PRODUCT: &str = "Logic Analyzer V2";

pub const COMMAND_OUT: u8 = 0x01;
pub const REPLY_IN: u8 = 0x81;
pub const SAMPLES_IN: u8 = 0x82;

/// A command is always written as this many bytes.
pub const COMMAND_LEN: usize = 64;

/// What the device says it is out of band: which of the two links it enumerated on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Link {
    HighSpeed,
    SuperSpeed,
}

impl Link {
    /// From `bcdUSB` of the device descriptor; `None` for a value the device does not report.
    pub fn from_bcd_usb(bcd: u16) -> Option<Self> {
        match bcd >> 8 {
            2 => Some(Link::HighSpeed),
            3 => Some(Link::SuperSpeed),
            _ => None,
        }
    }
}

/// How many channels a sample holds on the wire.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Width {
    /// One byte per sample: CH0 to CH7.
    Eight,
    /// Two bytes per sample, little-endian: CH0 to CH15.
    Sixteen,
}

impl Width {
    /// The narrowest width that carries all of `channels`; `None` when there is none, or a
    /// channel above 15.
    pub fn for_channels(channels: &[u32]) -> Option<Self> {
        match channels.iter().max()? {
            0..=7 => Some(Width::Eight),
            8..=15 => Some(Width::Sixteen),
            _ => None,
        }
    }

    pub fn bytes(self) -> usize {
        match self {
            Width::Eight => 1,
            Width::Sixteen => 2,
        }
    }

    fn code(self) -> u8 {
        match self {
            Width::Eight => 8,
            Width::Sixteen => 16,
        }
    }
}

/// The rates on USB 3 in hertz, in the order of their index.
pub const SUPER_SPEED_RATES_HZ: [u32; 25] = [
    200_000_000,
    187_500_000,
    175_000_000,
    162_500_000,
    156_250_000,
    150_000_000,
    137_500_000,
    125_000_000,
    112_500_000,
    100_000_000,
    93_750_000,
    87_500_000,
    81_250_000,
    78_125_000,
    75_000_000,
    68_750_000,
    50_000_000,
    40_000_000,
    30_000_000,
    20_000_000,
    16_000_000,
    12_000_000,
    8_000_000,
    6_000_000,
    4_000_000,
];

/// The rates a link and width offer, in the order of their index. On USB 2 they are the end of
/// the USB 3 table.
pub fn rates_hz(link: Link, width: Width) -> &'static [u32] {
    match (link, width) {
        (Link::SuperSpeed, _) => &SUPER_SPEED_RATES_HZ,
        (Link::HighSpeed, Width::Eight) => &SUPER_SPEED_RATES_HZ[17..],
        (Link::HighSpeed, Width::Sixteen) => &SUPER_SPEED_RATES_HZ[19..],
    }
}

/// The setup of a capture. It can only be made from a rate the tables have, because the device
/// samples at 4 MHz and says nothing when it gets an index it does not know.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Setup {
    width: Width,
    rate_index: u8,
    button_ends: bool,
}

impl Setup {
    /// `None` when `rate_hz` is not offered on this link with this width.
    pub fn new(link: Link, width: Width, rate_hz: u32, button_ends: bool) -> Option<Self> {
        let at = rates_hz(link, width).iter().position(|&r| r == rate_hz)?;
        Some(Setup { width, rate_index: u8::try_from(at).ok()?, button_ends })
    }

    pub fn width(&self) -> Width {
        self.width
    }

    pub fn rate_index(&self) -> u8 {
        self.rate_index
    }
}

/// The commands Logica sends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    SetUp(Setup),
    /// The raw 16 bits. Which voltage a value gives is not known, so nothing offers volts.
    SetThreshold(u16),
    /// Answered by samples, not by a reply.
    Start,
    /// No reply.
    Stop,
    ReadSetup,
    ReadThreshold,
    Version,
}

impl Command {
    pub fn code(&self) -> u8 {
        match self {
            Command::SetUp(_) => 0xa0,
            Command::SetThreshold(_) => 0xa1,
            Command::Start => 0xa2,
            Command::Stop => 0xa3,
            Command::ReadSetup => 0xa4,
            Command::ReadThreshold => 0xa5,
            Command::Version => 0xac,
        }
    }

    /// Whether the device answers; a host must not wait for a reply to the others.
    pub fn has_reply(&self) -> bool {
        !matches!(self, Command::Start | Command::Stop)
    }

    /// The packet to write to [`COMMAND_OUT`].
    pub fn encode(&self) -> [u8; COMMAND_LEN] {
        let mut packet = [0; COMMAND_LEN];
        packet[0] = self.code();
        let data: &[u8] = match self {
            Command::SetUp(s) => &[s.width.code(), s.rate_index, u8::from(s.button_ends)],
            Command::SetThreshold(value) => &value.to_be_bytes(),
            _ => &[],
        };
        // at most three bytes of data
        packet[1] = data.len().to_le_bytes()[0];
        packet[2..2 + data.len()].copy_from_slice(data);
        packet
    }
}

/// Why a reply cannot be used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReplyError {
    /// Fewer bytes than the reply's own length needs.
    Short,
    /// A length that cannot hold the status, or goes beyond the packet.
    Length(u8),
    /// The device does not know the command.
    Unknown,
    /// A reply to another command, such as one left over from an earlier session.
    Other(u8),
    /// A status other than success.
    Status(u8),
    /// A payload that does not have the size this command's reply has.
    Payload(usize),
}

impl fmt::Display for ReplyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ReplyError::Short => f.write_str("the reply is cut short"),
            ReplyError::Length(n) => write!(f, "the reply has an impossible length of {n}"),
            ReplyError::Unknown => f.write_str("the device does not know the command"),
            ReplyError::Other(code) => write!(f, "the reply is for another command (0x{code:02x})"),
            ReplyError::Status(s) => write!(f, "the device reports failure {s}"),
            ReplyError::Payload(n) => write!(f, "the reply carries {n} bytes, which does not fit"),
        }
    }
}

impl std::error::Error for ReplyError {}

/// The payload of the reply to `command` in `packet`, as read from [`REPLY_IN`].
pub fn reply_payload(command: Command, packet: &[u8]) -> Result<&[u8], ReplyError> {
    let [code, length, status, rest @ ..] = packet else {
        return Err(ReplyError::Short);
    };
    if *code == 0xfa {
        return Err(ReplyError::Unknown);
    }
    // only Start and Stop have no reply, so whatever arrives for them is left over
    if !command.has_reply() || *code != command.code() + 0x10 {
        return Err(ReplyError::Other(*code));
    }
    let payload = usize::from(*length).checked_sub(1).ok_or(ReplyError::Length(*length))?;
    // the packet has 32 bytes; a length beyond what was read is cut or damaged
    let payload = rest.get(..payload).ok_or(ReplyError::Short)?;
    if *status != 0 {
        return Err(ReplyError::Status(*status));
    }
    Ok(payload)
}

/// The versions the device reports.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Version {
    pub software: u8,
    /// 0 when the firmware was not started by a bootloader.
    pub bootloader: u8,
}

/// Reads the reply to [`Command::Version`].
pub fn version(packet: &[u8]) -> Result<Version, ReplyError> {
    match reply_payload(Command::Version, packet)? {
        &[software, bootloader] => Ok(Version { software, bootloader }),
        other => Err(ReplyError::Payload(other.len())),
    }
}

/// What the device says it is set up to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SetupReadback {
    pub width: u8,
    pub rate_index: u8,
    /// Presses of the button so far, wrapping; software version 1 has no counter.
    pub presses: Option<u8>,
}

/// Reads the reply to [`Command::ReadSetup`].
pub fn setup_readback(packet: &[u8]) -> Result<SetupReadback, ReplyError> {
    match reply_payload(Command::ReadSetup, packet)? {
        &[width, rate_index] => Ok(SetupReadback { width, rate_index, presses: None }),
        &[width, rate_index, presses] => Ok(SetupReadback { width, rate_index, presses: Some(presses) }),
        other => Err(ReplyError::Payload(other.len())),
    }
}

/// Reads the reply to [`Command::ReadThreshold`]: the bits last written, 0 after power-up.
pub fn threshold_bits(packet: &[u8]) -> Result<u16, ReplyError> {
    match reply_payload(Command::ReadThreshold, packet)? {
        &[high, low] => Ok(u16::from_be_bytes([high, low])),
        other => Err(ReplyError::Payload(other.len())),
    }
}

/// Puts the sample stream back into whole samples: a transfer may end inside one.
#[derive(Clone, Debug)]
pub struct Samples {
    width: Width,
    half: Option<u8>,
}

impl Samples {
    pub fn new(width: Width) -> Self {
        Samples { width, half: None }
    }

    /// Takes the next transfer and returns the whole samples that are now complete. What is
    /// left of a sample waits for the next call, and is dropped at the end of a capture.
    pub fn join(&mut self, mut data: Vec<u8>) -> Vec<u8> {
        if let Some(low) = self.half.take() {
            data.insert(0, low);
        }
        if !data.len().is_multiple_of(self.width.bytes()) {
            self.half = data.pop();
        }
        data
    }
}
