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
//! FPGA's supply, read its ports, set single lines to the FPGA, receive frames from the FPGA
//! for the bench, and go back to the bootloader.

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
pub const FLASH: u8 = 0xD5;
pub const LISTEN: u8 = 0xD6;
pub const LOAD: u8 = 0xD7;
pub const READ_USB3: u8 = 0xD8;
pub const TRY_USB3: u8 = 0xD9;
pub const READ_USB3_TRIAL: u8 = 0xDA;

/// Description, byte 10: the firmware switches the FPGA's supply.
pub const CAN_SWITCH_FPGA_SUPPLY: u8 = 0x01;
/// Description, byte 10: the firmware reads its ports and sets single lines to the FPGA.
pub const CAN_SET_LINES: u8 = 0x02;
/// Description, byte 10: the firmware talks to the flash U38 and listens on its bus.
pub const CAN_TRY_FLASH_BUS: u8 = 0x04;
/// Description, byte 10: the firmware loads an FPGA image that is sent over USB.
pub const CAN_LOAD_FPGA: u8 = 0x08;
/// Description, byte 10: the firmware reads out registers of the USB 3 block.
pub const CAN_READ_USB3: u8 = 0x10;
/// Description, byte 10: the firmware can try the USB 3 link.
pub const CAN_TRY_USB3: u8 = 0x20;

/// The model byte of a DLA-32 Plus and of a DLA-16 Plus.
pub const MODEL_DLA32: u8 = 0xFA;
pub const MODEL_DLA16: u8 = 0xFC;

/// What bytes 4 to 7 of an image of our firmware hold (`firmware/application/src/start.rs`);
/// its version is in the three bytes after them.
pub const FIRMWARE_MARK: [u8; 4] = *b"LGFW";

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

/// What to ask of the flash U38, which holds the FPGA's image.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Flash {
    /// Read its ID.
    Id = 0,
    /// Deep power-down: it then ignores everything but the release, until it loses power.
    Sleep = 1,
    /// Release it from deep power-down.
    Wake = 2,
}

/// `0xD5`: talk to the flash. Refused while the FPGA has its supply.
pub fn flash(what: Flash) -> [u8; 3] {
    [MARK, FLASH, what as u8]
}

/// `0xD6`: switch the FPGA's supply off and on and listen on the flash's bus meanwhile.
pub fn listen() -> [u8; 2] {
    [MARK, LISTEN]
}

/// The system timer's ticks in a millisecond: an eighth of the 120 MHz clock.
pub const TICKS_PER_MS: u32 = 15_000;
pub const TICKS_PER_US: u32 = 15;

/// What the firmware heard on the flash's bus while the FPGA started.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Heard {
    /// Whether the FPGA selected the flash at all.
    pub selected: bool,
    /// Bits recorded after the first select and after the second.
    pub first_bits: u8,
    pub second_bits: u8,
    /// How often the clock paused while the flash stayed selected (255: that or more).
    pub pauses: u8,
    /// How often the flash was selected.
    pub selects: u16,
    /// Clock edges counted; a lower bound.
    pub edges: u32,
    /// Timer ticks from the supply to the first select, and from there to the last release.
    pub ticks_to_select: u32,
    pub ticks_selected: u32,
    /// The first 16 bytes to the flash and from it after the first select.
    pub to_flash: [u8; 16],
    pub from_flash: [u8; 16],
    /// The first 8 bytes to the flash after the second select.
    pub second_to_flash: [u8; 8],
}

/// Reads the reply to `0xD6`.
pub fn parse_listen(raw: &[u8]) -> Result<Heard, Error> {
    let reply = body(LISTEN, raw)?;
    if reply[2] != 1 {
        return Err(Error::Refused(Refused::of_command(reply[3])));
    }
    let word = |at: usize| u32::from_le_bytes([reply[at], reply[at + 1], reply[at + 2], reply[at + 3]]);
    let mut heard = Heard {
        selected: reply[4] != 0,
        first_bits: reply[5],
        second_bits: reply[6],
        pauses: reply[7],
        selects: u16::from_le_bytes([reply[8], reply[9]]),
        edges: word(12),
        ticks_to_select: word(16),
        ticks_selected: word(20),
        to_flash: [0; 16],
        from_flash: [0; 16],
        second_to_flash: [0; 8],
    };
    heard.to_flash.copy_from_slice(&reply[24..40]);
    heard.from_flash.copy_from_slice(&reply[40..56]);
    heard.second_to_flash.copy_from_slice(&reply[56..64]);
    Ok(heard)
}

/// Flags of `0xD7`: write the SPI block's byte counter before the load, and keep writing it
/// meanwhile. Whether the block needs either as a slave is not documented.
pub const LOAD_SET_COUNTER: u8 = 0x01;
pub const LOAD_KEEP_COUNTER: u8 = 0x02;

/// `0xD7`: load an FPGA image of `bytes` bytes without writing the flash. The image follows
/// on the same endpoint; the reply comes when the load is over.
pub fn load(bytes: u32, flags: u8) -> [u8; 8] {
    let [a, b, c, d] = bytes.to_le_bytes();
    [MARK, LOAD, flags, 0, a, b, c, d]
}

/// How a load ended: bits of [`Loaded::ended`].
pub const ENDED_RELEASED: u8 = 0x01;
pub const ENDED_UNDERRUN: u8 = 0x02;
pub const ENDED_TIMED_OUT: u8 = 0x04;
pub const ENDED_NOT_SELECTED: u8 = 0x08;
pub const ENDED_FLASH_AWAKE: u8 = 0x10;

/// What a load did, as the firmware counted it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Loaded {
    pub ended: u8,
    /// Bytes of the image the firmware took, and bytes the FPGA clocked out of it (the five
    /// bytes before the data and any filler behind the image included).
    pub received: u32,
    pub sent: u32,
    /// The least the firmware was ahead of the FPGA while the image still came in.
    pub least_ahead: u32,
    /// Timer ticks from the FPGA's supply to the end.
    pub ticks: u32,
    /// The SPI block's byte counter, flags and state at the end.
    pub counter: u16,
    pub spi_flags: u8,
    pub spi_state: u8,
    /// How often the FPGA selected the flash, bytes waiting in the SPI block at the first
    /// release, timer ticks from there to the second select, bytes clocked out up to it.
    pub selects: u8,
    pub waiting: u8,
    pub gap_ticks: u32,
    pub sent_first: u32,
    /// As sampled at the pins: what the MCU put out after the first select, and after the
    /// second what the FPGA sent and what the MCU put out.
    pub first_from: [u8; 8],
    pub second_to: [u8; 8],
    pub second_from: [u8; 8],
}

impl Loaded {
    /// Whether the FPGA took the image to its end and let go of the bus. That the image then
    /// runs is not something the firmware can see.
    pub fn taken(&self) -> bool {
        self.ended == ENDED_RELEASED
    }

    /// Why the load ended, in words.
    pub fn how(&self) -> &'static str {
        match self.ended {
            ENDED_RELEASED => "the FPGA read to the end and let go of the bus",
            ENDED_UNDERRUN => {
                "the FPGA read faster than the image arrived, so it got bytes that were not the image"
            }
            ENDED_TIMED_OUT => {
                "the time was up: the image did not arrive, or the FPGA went on reading without an end"
            }
            ENDED_NOT_SELECTED => "the FPGA did not ask for an image after its supply came on",
            ENDED_FLASH_AWAKE => {
                "the flash did not go to sleep, so the load was not started and the FPGA loads from the flash"
            }
            _ => "the firmware gave an end this program does not know",
        }
    }
}

/// Reads the reply to `0xD7`.
pub fn parse_load(raw: &[u8]) -> Result<Loaded, Error> {
    let reply = body(LOAD, raw)?;
    if reply[2] != 1 {
        return Err(Error::Refused(Refused::of_command(reply[3])));
    }
    let word = |at: usize| u32::from_le_bytes([reply[at], reply[at + 1], reply[at + 2], reply[at + 3]]);
    let eight = |at: usize| {
        let mut bytes = [0; 8];
        bytes.copy_from_slice(&reply[at..at + 8]);
        bytes
    };
    Ok(Loaded {
        ended: reply[4],
        received: word(8),
        sent: word(12),
        least_ahead: word(16),
        ticks: word(20),
        counter: u16::from_le_bytes([reply[24], reply[25]]),
        spi_flags: reply[26],
        spi_state: reply[27],
        selects: reply[28],
        waiting: reply[29],
        gap_ticks: word(32),
        sent_first: word(36),
        first_from: eight(40),
        second_to: eight(48),
        second_from: eight(56),
    })
}

/// Reads the reply to `0xD5`: the ID the flash gives afterwards.
pub fn parse_flash(raw: &[u8]) -> Result<[u8; 3], Error> {
    let reply = body(FLASH, raw)?;
    if reply[2] != 1 {
        return Err(Error::Refused(Refused::of_command(reply[3])));
    }
    Ok([reply[4], reply[5], reply[6]])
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
    /// The flash is the FPGA's while the FPGA has its supply.
    SupplyOn,
    /// The link to the FPGA is switched on only while the FPGA has its supply.
    FpgaSupplyOff,
    /// The command needs the HSPI block switched on.
    HspiOff,
    /// Nothing was tried yet, so there is nothing to read.
    NotTried,
    /// The command is for the other USB link than the one the analyser is on.
    WrongLink,
    /// A stream from the FPGA runs, which the command does not end.
    Relaying,
    /// The analyser's model is not known to the firmware, so it drives nothing on the board.
    UnknownModel,
    /// The design is made for another model, so its samples are not passed on.
    OtherModel,
    /// A reason this version does not know, or none.
    Other(u8),
}

/// The firmware's code for [`Refused::UnknownModel`].
const REFUSED_MODEL: u8 = 9;
/// The firmware's code for [`Refused::OtherModel`].
const REFUSED_DESIGN: u8 = 10;

impl Refused {
    /// For `0xD4`.
    fn of_line(reason: u8) -> Self {
        match reason {
            1 => Self::Malformed,
            2 => Self::NotALine,
            3 => Self::SupplyOff,
            REFUSED_MODEL => Self::UnknownModel,
            other => Self::Other(other),
        }
    }

    /// For the commands whose reasons are the same for all of them: the codes `1`, `4`, `5`, `6`,
    /// `7` to `10` of the firmware. `2` and `3` mean different things by command and are not here.
    fn of_command(reason: u8) -> Self {
        match reason {
            1 => Self::Malformed,
            4 => Self::SupplyOn,
            5 => Self::NotTried,
            6 => Self::WrongLink,
            7 => Self::HspiOff,
            8 => Self::Relaying,
            REFUSED_MODEL => Self::UnknownModel,
            REFUSED_DESIGN => Self::OtherModel,
            other => Self::Other(other),
        }
    }

    pub fn reason(&self) -> &'static str {
        match self {
            Self::Malformed => "the command names a port, pin or setting that does not exist",
            Self::NotALine => "that pin is not a line to the FPGA, or not one the MCU may drive",
            Self::SupplyOff => "a line is driven only while the FPGA has its supply",
            Self::SupplyOn => {
                "the flash is the FPGA's while the FPGA has its supply; switch the supply off first"
            }
            Self::FpgaSupplyOff => "the link is switched on only while the FPGA has its supply",
            Self::HspiOff => "the HSPI block is off; switch it on first",
            Self::Relaying => "a stream from the FPGA is running; stop it first",
            Self::UnknownModel => {
                "the firmware does not know this analyser's model, so it switches nothing on and drives no line"
            }
            Self::OtherModel => "the FPGA's design is made for another model than this analyser",
            Self::NotTried => "nothing was tried since the firmware started, so there is nothing to read",
            Self::WrongLink => {
                "loading a design, and trying USB 3, work on USB 2 only, and a stream test on USB 3 only: \
                 the analyser answers on the other link, which a command that moves the link's lines \
                 would cut off"
            }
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
pub(crate) fn body(expected: u8, raw: &[u8]) -> Result<&[u8; REPLY_BYTES], Error> {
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
    /// What it can do: [`CAN_SWITCH_FPGA_SUPPLY`], [`CAN_SET_LINES`] and the others of that
    /// byte; and more, in a second byte: [`CAN_SEND_TO_FPGA`] and [`CAN_RELAY_UNTIL_STOPPED`].
    /// Older firmware has 0 there.
    pub capabilities: u8,
    pub more_capabilities: u8,
    pub fpga_supply_on: bool,
    /// What the firmware knows of the design, and why it is on USB 2: `None` from a firmware
    /// that does not say ([`CAN_SAY_STATE`]).
    pub design: Option<DesignState>,
    pub usb2_why: Option<Usb2Why>,
    /// The last relay ended because a frame from the FPGA reached the MCU damaged. Older firmware
    /// never says so, and its relay stands still instead.
    pub damaged_frame: bool,
}

impl Description {
    /// The model's name and its number of channels, when the model byte is one we know.
    pub fn model_name(&self) -> Option<(&'static str, u8)> {
        model_name(self.model)
    }
}

/// The name and the number of channels of the analyser with this model byte, when it is one we
/// know.
pub fn model_name(model: u8) -> Option<(&'static str, u8)> {
    match model {
        MODEL_DLA32 => Some(("FNIRSI DLA-32 Plus", 32)),
        MODEL_DLA16 => Some(("FNIRSI DLA-16 Plus", 16)),
        _ => None,
    }
}

/// What the firmware knows of the design in the FPGA.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DesignState {
    /// The FPGA has its supply and the firmware does not know yet what it runs: it loads its
    /// image, or has not been asked.
    Starting,
    /// It answered with a report of this firmware's interface.
    Answered,
    /// No answer, also after the firmware switched the supply off and on once.
    Silent,
    /// Its report names another interface.
    OtherInterface,
    /// It answered with something that is not a report.
    NotAReport,
    /// The firmware does not know the analyser's model, so the FPGA gets no supply.
    UnknownModel,
    /// Its report names another model than the analyser's, so the firmware switched it off.
    OtherModel,
}

/// Why the firmware is on USB 2.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Usb2Why {
    /// Nothing answered on USB 3.
    NoHost,
    /// The USB 3 link came up and did not hold.
    DidNotHold,
    /// It was told to be there (`usb3 leave`, or after a try).
    Asked,
}

/// Reads the reply to `0xD0`.
pub fn parse_describe(raw: &[u8]) -> Result<Description, Error> {
    let reply = body(DESCRIBE, raw)?;
    if reply[2] != 1 {
        return Err(Error::Refused(Refused::Other(reply[3])));
    }
    let says_state = reply[12] & CAN_SAY_STATE != 0;
    Ok(Description {
        protocol: reply[4],
        version: [reply[5], reply[6], reply[7]],
        model: reply[8],
        link: reply[9],
        capabilities: reply[10],
        more_capabilities: reply[12],
        fpga_supply_on: reply[11] != 0,
        design: match says_state.then_some(reply[13]) {
            Some(1) => Some(DesignState::Starting),
            Some(2) => Some(DesignState::Answered),
            Some(3) => Some(DesignState::Silent),
            Some(4) => Some(DesignState::OtherInterface),
            Some(5) => Some(DesignState::NotAReport),
            Some(6) => Some(DesignState::UnknownModel),
            Some(7) => Some(DesignState::OtherModel),
            // no supply, or a state this version does not know
            _ => None,
        },
        usb2_why: match says_state.then_some(reply[14]) {
            Some(1) => Some(Usb2Why::NoHost),
            Some(2) => Some(Usb2Why::DidNotHold),
            Some(3) => Some(Usb2Why::Asked),
            _ => None,
        },
        damaged_frame: reply[15] == 1,
    })
}

/// Reads the reply to `0xD2`: whether the supply is on now.
pub fn parse_fpga_supply(raw: &[u8]) -> Result<bool, Error> {
    let reply = body(FPGA_SUPPLY, raw)?;
    if reply[2] != 1 {
        // for an argument it does not know, byte 3 is still the supply's state
        let model = reply[3] == REFUSED_MODEL;
        return Err(Error::Refused(if model { Refused::UnknownModel } else { Refused::Other(0) }));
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

/// `0xD8`: read registers of the MCU's USB 3 block. Nothing is changed by it.
pub fn read_usb3() -> [u8; 2] {
    [MARK, READ_USB3]
}

/// Registers of the CH569's USB 3 block as they read. WCH does not document them; the names
/// are those of `firmware/usb3-research.md`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Usb3Registers {
    pub link_cfg: u32,
    pub link_ctrl: u32,
    pub link_int_ctrl: u32,
    pub link_int_flag: u32,
    pub link_status: u32,
    pub usb_control: u32,
    pub usb_status: u32,
    pub uep_cfg: u32,
}

/// Reads the reply to `0xD8`.
pub fn parse_usb3(raw: &[u8]) -> Result<Usb3Registers, Error> {
    let reply = body(READ_USB3, raw)?;
    if reply[2] != 1 {
        return Err(Error::Refused(Refused::Other(reply[3])));
    }
    let word = |at: usize| u32::from_le_bytes([reply[at], reply[at + 1], reply[at + 2], reply[at + 3]]);
    Ok(Usb3Registers {
        link_cfg: word(4),
        link_ctrl: word(8),
        link_int_ctrl: word(12),
        link_int_flag: word(16),
        link_status: word(20),
        usb_control: word(24),
        usb_status: word(28),
        uep_cfg: word(32),
    })
}

/// `0xD9`: leave USB 2, try the USB 3 link for `tenths` tenths of a second (1 to 50) and
/// come back on USB 2. The reply comes before the device leaves.
///
/// `mode` 0 tries the link; 4 tries it and answers on the control endpoint as well; 5 goes
/// to USB 3 and takes the commands there until 6 is sent on USB 3, the link is lost, or no
/// command came for 10 s after the change. 1 to 3 leave the USB 3 block alone and only take the device off
/// USB 2 for that long: 1 plainly, 2 with the USB 2 block's engine reset meanwhile, 3 coming
/// back by a reset of the chip.
/// `0xD9` with mode 7: bring the USB 3 link up `starts` times (16 are kept), each for `on`
/// tenths of a second with `off` tenths between, starting with the link configuration
/// `link_cfg` (0 for the usual one), and note how each start went.
pub fn survey_usb3(starts: u8, on: u8, off: u8, link_cfg: u16) -> [u8; 8] {
    let [low, high] = link_cfg.to_le_bytes();
    [MARK, TRY_USB3, on, 7, starts, off, low, high]
}

pub fn try_usb3(tenths: u8, mode: u8) -> [u8; 4] {
    [MARK, TRY_USB3, tenths, mode]
}

/// The endpoint the firmware's stream leaves on, and the bytes of one of its packets.
pub const STREAM_ENDPOINT: u8 = 0x81;
pub const STREAM_PACKET: usize = 1024;
pub const STREAM_TEST: u8 = 0xDB;

/// `0xDB`: send a test pattern on the stream endpoint, `bursts` bursts of `packets` packets
/// (1 to 16). On USB 3 only. The bytes are 32-bit words, least significant byte first: the
/// first word of a burst is the burst's number from 0, every other word its place in the
/// burst.
pub fn stream_test(packets: u8, bursts: u32) -> [u8; 8] {
    let [a, b, c, d] = bursts.to_le_bytes();
    [MARK, STREAM_TEST, packets, 0, a, b, c, d]
}

/// `0xDB`, byte 3 = 1: send the frames that come from the FPGA over the HSPI block on the
/// stream endpoint, one 1,024-byte payload in each packet, `bursts` bursts of `packets`
/// packets (1 to 16). On USB 3 only, with the block on and its two buffers in turn
/// ([`HSPI_CFG_TOGGLE`]); refused with 7 otherwise. The reply is read with
/// [`parse_stream_test`]. Firmware without [`CAN_RELAY`] sends a test pattern instead.
///
/// [`RELAY_UNTIL_STOPPED`] bursts (0) asks for a relay without a count, which runs until the
/// host starts the stream endpoint again (a cleared halt), on firmware that says
/// [`CAN_RELAY_UNTIL_STOPPED`]. Firmware without it refuses that as malformed (1); its relay
/// counts packets in 32 bits, so `packets` times `bursts` must stay below 2^32.
pub fn stream_relay(packets: u8, bursts: u32) -> [u8; 8] {
    let [a, b, c, d] = bursts.to_le_bytes();
    [MARK, STREAM_TEST, packets, 1, a, b, c, d]
}

/// The bursts of [`stream_relay`] that ask for a relay until the host stops it.
pub const RELAY_UNTIL_STOPPED: u32 = 0;

/// [`stream_relay`] with the least time from a burst's end to the arming of the next in the
/// relay's short path, in tenths of a microsecond (byte 8); 0, and anything below 3, is the
/// firmware's own 0.3 µs. For the bench's sweep against the host's moments; firmware without
/// [`CAN_RELAY_SHORT_PATH`] ignores the byte.
pub fn stream_relay_armed(packets: u8, bursts: u32, arm_tenths: u8) -> [u8; 9] {
    let [a, b, c, d] = bursts.to_le_bytes();
    [MARK, STREAM_TEST, packets, 1, a, b, c, d, arm_tenths]
}

/// Reads the reply to `0xDB`.
pub fn parse_stream_test(raw: &[u8]) -> Result<(), Error> {
    let reply = body(STREAM_TEST, raw)?;
    if reply[2] != 1 {
        return Err(Error::Refused(Refused::of_command(reply[3])));
    }
    Ok(())
}

/// Checks one burst of the test pattern. `None` when it is as it should be, else the place
/// of the first word that is not.
pub fn check_stream_burst(burst: &[u8], number: u32) -> Option<usize> {
    burst.as_chunks::<4>().0.iter().enumerate().position(|(place, word)| {
        let expected = if place == 0 { number } else { u32::try_from(place).unwrap_or(u32::MAX) };
        *word != expected.to_le_bytes()
    })
}

/// Reads the reply to `0xD9`.
pub fn parse_try_usb3(raw: &[u8]) -> Result<(), Error> {
    let reply = body(TRY_USB3, raw)?;
    if reply[2] != 1 {
        return Err(Error::Refused(Refused::of_command(reply[3])));
    }
    Ok(())
}

/// `0xDA`: what the last try of the USB 3 link saw.
pub fn read_usb3_trial() -> [u8; 2] {
    [MARK, READ_USB3_TRIAL]
}

/// How a try ended: bits of [`Usb3Trial::ended`].
pub const TRIAL_LINK_READY: u8 = 0x02;
pub const TRIAL_CONFIGURED: u8 = 0x04;
pub const TRIAL_LINK_DISABLED: u8 = 0x08;
pub const TRIAL_STAYED_BUSY: u8 = 0x10;
pub const TRIAL_HOST_PRESENT: u8 = 0x20;
pub const TRIAL_ADDRESSED: u8 = 0x40;
pub const TRIAL_SET_UP: u8 = 0x80;
/// Event kinds from here on are requests on the control endpoint: the request number in the
/// low six bits, or with [`TRIAL_DESCRIPTOR_EVENT`] the type of the descriptor asked for.
pub const TRIAL_REQUEST_EVENT: u8 = 0x80;
pub const TRIAL_DESCRIPTOR_EVENT: u8 = 0x40;

/// Event kinds from here on are bits of the USB status register; below, link flags.
pub const TRIAL_USB_STATUS_EVENT: u8 = 0x40;

/// What a try of the USB 3 link saw.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Usb3Trial {
    pub ended: u8,
    /// Events seen; the first 16 are in `events`.
    pub count: u8,
    /// How the firmware came back on USB 2: 1 it started USB 2 again and the host spoke,
    /// 2 the host stayed silent and the chip was reset, 3 by a reset of the chip as asked.
    pub came_back: u8,
    /// Whether the events are a survey's starts: the kind then says how the start went (1
    /// ready, 2 Recovery after that, 4 addressed, 8 configuration set, 16 reset by the host)
    /// and the time holds when the link was ready (top four bits, units of 4 ms) and when it
    /// first went to Recovery after that (the other twelve, units of 4 ms, `0xFFF` never).
    pub survey: bool,
    /// Whether the events are the last ones of the try and not the first: so with an
    /// endpoint served, where every event of the control endpoint is noted (`0x70` the host
    /// took the data, `0x71` it ended the request, `0x72` its data arrived, `0x73` an event
    /// nothing was waiting for).
    pub last: bool,
    pub link_status: u32,
    pub link_cfg: u32,
    /// What was reported and how many milliseconds after the block was switched on.
    pub events: Vec<(u8, u16)>,
}

/// What a link flag means, by its bit. The names are the CH569 header's; the meanings are
/// those documented for a sibling chip (`firmware/usb3-research.md`, 1.4).
pub fn link_flag_name(bit: u8) -> &'static str {
    match bit {
        0 => "the link is ready (U0)",
        1 => "the link entered Recovery",
        2 => "the link entered SS.Inactive",
        3 => "the link entered SS.Disabled",
        4 => "the link entered U3",
        5 => "the link entered U2",
        6 => "the link entered U1",
        7 => "the link entered U0",
        8 => "leaving U3 timed out",
        9 => "the partner refused a low-power request",
        10 => "the far-end termination appeared or went away",
        11 => "the Polling handshake is done",
        12 => "the partner asks to leave a low-power state",
        13 => "a warm reset began or ended",
        14 => "LFPS seen while the PHY is off",
        15 => "a hot reset was received",
        20 => "the link entered Rx.Detect",
        _ => "a flag nothing names",
    }
}

/// Reads the reply to `0xDA`.
pub fn parse_usb3_trial(raw: &[u8]) -> Result<Usb3Trial, Error> {
    let reply = body(READ_USB3_TRIAL, raw)?;
    if reply[2] != 1 {
        return Err(Error::Refused(Refused::of_command(reply[3])));
    }
    let word = |at: usize| u32::from_le_bytes([reply[at], reply[at + 1], reply[at + 2], reply[at + 3]]);
    let kept = usize::from(reply[5]).min(16);
    let events = (0..kept)
        .map(|index| {
            let at = 16 + 3 * index;
            (reply[at], u16::from_le_bytes([reply[at + 1], reply[at + 2]]))
        })
        .collect();
    Ok(Usb3Trial {
        ended: reply[4],
        count: reply[5],
        came_back: reply[6],
        survey: reply[7] == 1,
        last: reply[7] == 2,
        link_status: word(8),
        link_cfg: word(12),
        events,
    })
}

/// Reads the reply to `0xD4`.
pub fn parse_set_line(raw: &[u8]) -> Result<(), Error> {
    let reply = body(SET_LINE, raw)?;
    if reply[2] != 1 {
        return Err(Error::Refused(Refused::of_line(reply[3])));
    }
    Ok(())
}

/// `0xDC`: the link to the FPGA, the MCU's HSPI block, receiving
/// (`firmware/hspi-research.md`). For the bench.
pub const HSPI: u8 = 0xDC;
/// Describe, byte 10: the firmware can receive frames from the FPGA on the HSPI block.
pub const CAN_HSPI: u8 = 0x40;
/// Describe, byte 10: the firmware can pass the FPGA's frames on to its stream endpoint
/// ([`stream_relay`]).
pub const CAN_RELAY: u8 = 0x80;
/// In [`Description::more_capabilities`]: frames go to the FPGA ([`hspi_send`],
/// [`hspi_put`], [`hspi_send_put`]).
pub const CAN_SEND_TO_FPGA: u8 = 0x01;
/// In [`Description::more_capabilities`]: a relay runs until the host stops it
/// ([`RELAY_UNTIL_STOPPED`]), past 2^32 packets. The firmware installed before this bit (also
/// version 0.2.0) does not set it; the two are told apart by it, not by the version.
pub const CAN_RELAY_UNTIL_STOPPED: u8 = 0x02;
/// In [`Description::more_capabilities`]: the firmware asks the design for its report
/// ([`hspi_ask`]). Without it the host does not ask, and the analyser offers what designs from
/// before the report offer.
pub const CAN_ASK_DESIGN: u8 = 0x04;
/// In [`Description::more_capabilities`]: the relay arms the next burst as soon as the host has
/// taken one and the next one's frames are all there (its short path), and takes the least time
/// to that arming ([`stream_relay_armed`]). Firmware without it ignores that byte.
pub const CAN_RELAY_SHORT_PATH: u8 = 0x08;
/// `R8_HSPI_CFG` for receiving without an acknowledge: 32 bits wide, dual DMA, the upper
/// end, always into the first buffer. Bit 6 (`0x40`) fills the two buffers in turn and
/// bit 7 (`0x80`) switches the acknowledge on.
/// The same byte: the firmware sets the light of a design that reports tag 12, and switches its
/// outputs off when the host goes away: the USB link is lost, the stay on USB 3 ends, the
/// analyser is restarted, or the host is silent for [`HOST_SILENT_MS`].
pub const CAN_GUARD_OUTPUTS: u8 = 0x10;
/// A host that keeps an output on must send the firmware a command (any, the describe request
/// will do) or take a running stream at least this often; after this long without either, the
/// firmware switches every output off.
pub const HOST_SILENT_MS: u32 = 5_000;
/// Describe, byte 12: the reply says the design's state in byte 13 ([`DesignState`]) and why
/// the firmware is on USB 2 in byte 14 ([`Usb2Why`]). Older firmware has 0 in all three.
pub const CAN_SAY_STATE: u8 = 0x20;
/// The same byte: the firmware keeps a record of a failure of the USB 3 link ([`crate::failure`]).
pub const CAN_RECORD_FAILURE: u8 = 0x40;
/// The same byte: an outputs frame goes to the design while a relay runs (#470).
pub const CAN_SET_OUTPUTS_RELAYING: u8 = 0x80;

pub const HSPI_CFG_PLAIN: u8 = 0x0B;
/// The same, filling the two buffers in turn.
pub const HSPI_CFG_TOGGLE: u8 = 0x4B;
/// `R8_HSPI_AUX` as every example sets it: the fast DMA request, and the chip's own frames
/// changing where its clock falls.
pub const HSPI_AUX_PLAIN: u8 = 0x21;
/// The payload words of a frame of the send design (`gateware/send`).
pub const HSPI_SEND_WORDS: u16 = 256;
/// A receive buffer: the largest payload and 16 bytes behind it.
pub const HSPI_BUFFER_BYTES: u16 = 4_096 + 16;
/// One reply to [`hspi_buffer`] holds this many bytes.
pub const HSPI_PIECE_BYTES: u16 = 56;

/// `0xDC` with 0: read the block's registers. Nothing is changed by it.
pub fn hspi_read() -> [u8; 3] {
    [MARK, HSPI, 0]
}

/// `0xDC` with 1: switch the block on to receive, with these values for `R8_HSPI_CFG` and
/// `R8_HSPI_AUX`. The chip then drives its clock towards the FPGA.
pub fn hspi_start(cfg: u8, aux: u8) -> [u8; 5] {
    [MARK, HSPI, 1, cfg, aux]
}

/// `0xDC` with 2: switch the block off.
pub fn hspi_stop() -> [u8; 3] {
    [MARK, HSPI, 2]
}

/// `0xDC` with 3: give the FPGA `frames` credits, one after the frame of the one before,
/// and check each frame: what the block says of it, that its count follows, and its first
/// `words` payload words (0: none). A frame is waited for `within_ms` milliseconds, 1 to 100.
pub fn hspi_frames(frames: u8, words: u16, within_ms: u8) -> [u8; 7] {
    let [low, high] = words.to_le_bytes();
    [MARK, HSPI, 3, frames, low, high, within_ms]
}

/// `0xDC` with 4: read [`HSPI_PIECE_BYTES`] bytes of receive buffer 0 or 1 from `offset`.
pub fn hspi_buffer(buffer: u8, offset: u16) -> [u8; 6] {
    let [low, high] = offset.to_le_bytes();
    [MARK, HSPI, 4, buffer, low, high]
}

/// `0xDC` with 5: write the register at this offset in the block. The firmware takes only
/// registers that cannot do harm, and only while the block is on.
pub fn hspi_write(offset: u8, value: u32) -> [u8; 8] {
    let [a, b, c, d] = value.to_le_bytes();
    [MARK, HSPI, 5, offset, a, b, c, d]
}

/// `0xDC` with 6: give the FPGA `credits` credits at once, so that it sends as many frames
/// back to back, and count the frames as the block reports them, until all came or none
/// came for `within_ms` milliseconds (1 to 100). The payload is not looked at.
pub fn hspi_burst(credits: u8, within_ms: u8) -> [u8; 5] {
    [MARK, HSPI, 6, credits, within_ms]
}

/// The most payload words of a frame [`hspi_send`] carries, and the most words one
/// [`hspi_put`] puts.
pub const HSPI_SEND_MOST: usize = 14;
/// The firmware's send buffer in words, and so the longest frame [`hspi_send_put`] sends.
pub const HSPI_SEND_BUFFER_WORDS: usize = 256;

/// `0xDC` with 7: has the firmware send one frame to the FPGA, with these free bits (the low
/// 26) and 1 to [`HSPI_SEND_MOST`] payload words. `None` for another number of words.
pub fn hspi_send(user: u32, words: &[u32]) -> Option<Vec<u8>> {
    if !(1..=HSPI_SEND_MOST).contains(&words.len()) {
        return None;
    }
    let mut command = vec![MARK, HSPI, 7, u8::try_from(words.len()).ok()?];
    command.extend_from_slice(&user.to_le_bytes());
    for word in words {
        command.extend_from_slice(&word.to_le_bytes());
    }
    Some(command)
}

/// `0xDC` with 8: puts 1 to [`HSPI_SEND_MOST`] words into the firmware's send buffer from
/// word `at`. `None` for another number of words or past the buffer's end.
pub fn hspi_put(at: u16, words: &[u32]) -> Option<Vec<u8>> {
    if !(1..=HSPI_SEND_MOST).contains(&words.len()) || usize::from(at) + words.len() > HSPI_SEND_BUFFER_WORDS
    {
        return None;
    }
    let mut command = vec![MARK, HSPI, 8, u8::try_from(words.len()).ok()?];
    command.extend_from_slice(&at.to_le_bytes());
    command.extend_from_slice(&[0, 0]);
    for word in words {
        command.extend_from_slice(&word.to_le_bytes());
    }
    Some(command)
}

/// Reads the reply to `0xDC` with 8.
pub fn parse_hspi_put(raw: &[u8]) -> Result<(), Error> {
    let reply = body(HSPI, raw)?;
    if reply[2] != 1 {
        return Err(hspi_refused(reply[3]));
    }
    Ok(())
}

/// `0xDC` with 9: sends the first `words` words of the send buffer (1 to
/// [`HSPI_SEND_BUFFER_WORDS`]) as one frame with these free bits.
pub fn hspi_send_put(user: u32, words: u16) -> [u8; 10] {
    let [a, b, c, d] = user.to_le_bytes();
    let [low, high] = words.to_le_bytes();
    [MARK, HSPI, 9, 0, a, b, c, d, low, high]
}

/// `0xDC` with 10: has the firmware send the design a describe frame ([`crate::fpga::DESCRIBE`]),
/// give it one credit and wait `within_ms` milliseconds (1 to 100) for the frame that answers.
/// Firmware with [`CAN_ASK_DESIGN`] only; refused with 7 while the block is off.
pub fn hspi_ask(within_ms: u8) -> [u8; 4] {
    [MARK, HSPI, 10, within_ms]
}

/// What the design did with a describe frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Asked {
    /// A frame came: its first bytes are in [`HspiAsked::head`].
    Answered,
    /// None came within the time: a design from before the report.
    Silent,
    /// The describe frame did not go: the design takes no settings. The firmware switched the
    /// block off and on again.
    NotTaken,
}

/// The reply to [`hspi_ask`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HspiAsked {
    pub asked: Asked,
    /// The receive buffer the answer went to: the rest of a longer one is read from it
    /// ([`hspi_buffer`]).
    pub buffer: u8,
    /// The block's flags and status after the answer.
    pub flags: u8,
    pub status: u8,
    /// The answer's first bytes.
    pub head: [u8; HSPI_PIECE_BYTES as usize],
}

/// Reads the reply to `0xDC` with 10.
pub fn parse_hspi_ask(raw: &[u8]) -> Result<HspiAsked, Error> {
    let reply = body(HSPI, raw)?;
    if reply[2] != 1 {
        return Err(hspi_refused(reply[3]));
    }
    let asked = match reply[4] {
        0 => Asked::Answered,
        1 => Asked::Silent,
        2 => Asked::NotTaken,
        _ => return Err(Error::Reply(ReplyError::NotAReply)),
    };
    let mut head = [0; HSPI_PIECE_BYTES as usize];
    head.copy_from_slice(&reply[8..]);
    Ok(HspiAsked { asked, buffer: reply[5] & 1, flags: reply[6], status: reply[7], head })
}

/// What the block did with a frame of [`hspi_send`] or [`hspi_send_put`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HspiSent {
    /// The block said it was sent within 10 ms.
    pub done: bool,
    pub flags: u8,
    pub status: u8,
    /// The send sequence register before and after.
    pub sc_before: u8,
    pub sc_after: u8,
    /// In ticks of [`TICKS_PER_MS`].
    pub ticks: u32,
    /// The frame did not go, and the firmware switched the block off and on again (its
    /// receive side is back at number 0 and buffer 0).
    pub reset: bool,
}

/// Reads the reply to `0xDC` with 7.
pub fn parse_hspi_sent(raw: &[u8]) -> Result<HspiSent, Error> {
    let reply = body(HSPI, raw)?;
    if reply[2] != 1 {
        return Err(hspi_refused(reply[3]));
    }
    Ok(HspiSent {
        done: reply[4] != 0,
        flags: reply[5],
        status: reply[6],
        sc_before: reply[7],
        sc_after: reply[8],
        ticks: u32::from_le_bytes([reply[12], reply[13], reply[14], reply[15]]),
        reset: reply[9] != 0,
    })
}

/// The frames of one [`hspi_burst`], as the firmware counted them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HspiBurst {
    pub asked: u8,
    pub arrived: u8,
    /// Frames the block took and whose count follows the one before.
    pub good: u8,
    pub crc_errors: u8,
    pub number_errors: u8,
    pub overflows: u8,
    pub wrong_counts: u8,
    /// No frame came for the time allowed, and the firmware stopped waiting.
    pub timed_out: bool,
    /// The block's flags and status at the last frame, or when the wait ran out, and its
    /// receive sequence register before the credits and at the end.
    pub flags: u8,
    pub status: u8,
    pub sc_before: u8,
    pub sc_after: u8,
    pub first_user: u32,
    pub last_user: u32,
    /// From the first credit to the last frame's flag, and the longest time between two
    /// flags, in ticks of [`TICKS_PER_MS`].
    pub ticks: u32,
    pub longest_gap: u32,
}

/// Reads the reply to `0xDC` with 6.
pub fn parse_hspi_burst(raw: &[u8]) -> Result<HspiBurst, Error> {
    let reply = body(HSPI, raw)?;
    if reply[2] != 1 {
        return Err(hspi_refused(reply[3]));
    }
    let word = |at: usize| u32::from_le_bytes([reply[at], reply[at + 1], reply[at + 2], reply[at + 3]]);
    Ok(HspiBurst {
        asked: reply[4],
        arrived: reply[5],
        good: reply[6],
        crc_errors: reply[7],
        number_errors: reply[8],
        overflows: reply[9],
        wrong_counts: reply[11],
        timed_out: reply[12] != 0,
        flags: reply[13],
        status: reply[14],
        sc_after: reply[15],
        first_user: word(20),
        last_user: word(24),
        ticks: word(40),
        longest_gap: word(44),
        sc_before: reply[48],
    })
}

/// The HSPI block's registers as they read; the names are the datasheet's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HspiRegisters {
    pub cfg: u8,
    pub ctrl: u8,
    pub int_en: u8,
    pub aux: u8,
    pub rx_addr: [u32; 2],
    pub rx_len: [u16; 2],
    pub udf: [u32; 2],
    pub int_flag: u8,
    pub status: u8,
    pub tx_sc: u8,
    pub rx_sc: u8,
}

impl HspiRegisters {
    /// Whether the block is switched on (`RB_HSPI_ENABLE`).
    pub fn is_on(&self) -> bool {
        self.ctrl & 0x01 != 0
    }
}

fn hspi_refused(reason: u8) -> Error {
    Error::Refused(match reason {
        1 => Refused::Malformed,
        3 => Refused::FpgaSupplyOff,
        7 => Refused::HspiOff,
        other => Refused::of_command(other),
    })
}

/// Reads the reply to `0xDC` with 0, 1, 2 or 5: the registers afterwards.
pub fn parse_hspi_registers(raw: &[u8]) -> Result<HspiRegisters, Error> {
    let reply = body(HSPI, raw)?;
    if reply[2] != 1 {
        return Err(hspi_refused(reply[3]));
    }
    let word = |at: usize| u32::from_le_bytes([reply[at], reply[at + 1], reply[at + 2], reply[at + 3]]);
    let half = |at: usize| u16::from_le_bytes([reply[at], reply[at + 1]]);
    Ok(HspiRegisters {
        cfg: reply[4],
        ctrl: reply[5],
        int_en: reply[6],
        aux: reply[7],
        rx_addr: [word(8), word(12)],
        rx_len: [half(16), half(18)],
        udf: [word(20), word(24)],
        int_flag: reply[28],
        status: reply[29],
        tx_sc: reply[30],
        rx_sc: reply[31],
    })
}

/// What was wrong with a frame, as bits of [`HspiFrames::bad_what`].
pub const HSPI_WRONG_CRC: u8 = 0x01;
pub const HSPI_WRONG_NUMBER: u8 = 0x02;
pub const HSPI_WRONG_WORD: u8 = 0x04;
pub const HSPI_WRONG_COUNT: u8 = 0x08;
pub const HSPI_WRONG_OVERFLOW: u8 = 0x10;

/// The frames of one [`hspi_frames`], as the firmware counted them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HspiFrames {
    pub asked: u8,
    /// Frames the block reported.
    pub arrived: u8,
    /// Of those, the ones with nothing wrong.
    pub good: u8,
    pub crc_errors: u8,
    pub number_errors: u8,
    pub overflows: u8,
    /// Frames with a payload word that is not the send design's.
    pub wrong_words: u8,
    /// Frames whose count does not follow the count of the frame before.
    pub wrong_counts: u8,
    /// A frame did not come in time, and the firmware stopped asking.
    pub timed_out: bool,
    /// Registers after the last frame, or after the wait that ran out: the flags before
    /// they were cleared, the status, the receive sequence register before the credit and
    /// after, the two length registers and the two user fields.
    pub flags: u8,
    pub status: u8,
    pub sc_before: u8,
    pub sc_after: u8,
    pub rx_len: [u16; 2],
    pub udf: [u32; 2],
    /// The header's free bits of the first and the last frame that arrived: their counts.
    pub first_user: u32,
    pub last_user: u32,
    /// The first frame with something wrong: its place among those asked for, what was
    /// wrong, and for a wrong word its index, what was read and what was expected.
    pub bad: Option<HspiBad>,
    /// The longest and the shortest time from a credit to the block's flag, in ticks of
    /// [`TICKS_PER_MS`].
    pub slowest: u32,
    pub fastest: u32,
}

/// The first wrong frame of an [`HspiFrames`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HspiBad {
    pub frame: u8,
    pub what: u8,
    pub index: u16,
    pub got: u32,
    pub expected: u32,
}

/// Reads the reply to `0xDC` with 3.
pub fn parse_hspi_frames(raw: &[u8]) -> Result<HspiFrames, Error> {
    let reply = body(HSPI, raw)?;
    if reply[2] != 1 {
        return Err(hspi_refused(reply[3]));
    }
    let word = |at: usize| u32::from_le_bytes([reply[at], reply[at + 1], reply[at + 2], reply[at + 3]]);
    let half = |at: usize| u16::from_le_bytes([reply[at], reply[at + 1]]);
    Ok(HspiFrames {
        asked: reply[4],
        arrived: reply[5],
        good: reply[6],
        crc_errors: reply[7],
        number_errors: reply[8],
        overflows: reply[9],
        wrong_words: reply[10],
        wrong_counts: reply[11],
        timed_out: reply[12] != 0,
        flags: reply[13],
        status: reply[14],
        sc_after: reply[15],
        rx_len: [half(16), half(18)],
        first_user: word(20),
        last_user: word(24),
        bad: (reply[28] != 0xFF).then(|| HspiBad {
            frame: reply[28],
            what: reply[29],
            index: half(30),
            got: word(32),
            expected: word(36),
        }),
        slowest: word(40),
        fastest: word(44),
        sc_before: reply[48],
        udf: [word(52), word(56)],
    })
}

/// Reads the reply to `0xDC` with 4: the buffer, where the piece starts, and its bytes.
pub fn parse_hspi_buffer(raw: &[u8]) -> Result<(u8, u16, [u8; HSPI_PIECE_BYTES as usize]), Error> {
    let reply = body(HSPI, raw)?;
    if reply[2] != 1 {
        return Err(hspi_refused(reply[3]));
    }
    let mut piece = [0; HSPI_PIECE_BYTES as usize];
    piece.copy_from_slice(&reply[8..]);
    Ok((reply[4], u16::from_le_bytes([reply[6], reply[7]]), piece))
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

    /// The reasons the firmware defines (`REFUSED_*` in `firmware/application/src/commands.rs`)
    /// and what the commands that share them make of each. A new code there needs a line here.
    #[test]
    fn every_reason_the_firmware_gives_is_named() {
        let shared = [
            (1, Refused::Malformed),
            (4, Refused::SupplyOn),
            (5, Refused::NotTried),
            (6, Refused::WrongLink),
            (7, Refused::HspiOff),
            (8, Refused::Relaying),
            (9, Refused::UnknownModel),
            (10, Refused::OtherModel),
            (11, Refused::Other(11)),
        ];
        for (code, refused) in shared {
            let error = Error::Refused(refused);
            assert_eq!(parse_load(&reply(LOAD, 0, &[code])).unwrap_err(), error);
            assert_eq!(parse_flash(&reply(FLASH, 0, &[code])).unwrap_err(), error);
            assert_eq!(parse_try_usb3(&reply(TRY_USB3, 0, &[code])).unwrap_err(), error);
            assert_eq!(parse_stream_test(&reply(STREAM_TEST, 0, &[code])).unwrap_err(), error);
            assert_eq!(parse_usb3_trial(&reply(READ_USB3_TRIAL, 0, &[code])).unwrap_err(), error);
            assert!(!refused.reason().is_empty());
        }
        // 2 and 3 differ by command: a line, or the FPGA's supply.
        assert_eq!(parse_set_line(&reply(SET_LINE, 0, &[2])), Err(Error::Refused(Refused::NotALine)));
        assert_eq!(parse_set_line(&reply(SET_LINE, 0, &[3])), Err(Error::Refused(Refused::SupplyOff)));
        let hspi = |code| parse_hspi_registers(&reply(HSPI, 0, &[code])).unwrap_err();
        assert_eq!(hspi(3), Error::Refused(Refused::FpgaSupplyOff));
        assert_eq!(hspi(6), Error::Refused(Refused::WrongLink));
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
    fn the_link_commands_have_the_bytes_the_firmware_documents() {
        assert_eq!(hspi_read(), [0x0A, 0xDC, 0]);
        assert_eq!(hspi_start(HSPI_CFG_PLAIN, HSPI_AUX_PLAIN), [0x0A, 0xDC, 1, 0x0B, 0x21]);
        assert_eq!(hspi_stop(), [0x0A, 0xDC, 2]);
        assert_eq!(hspi_frames(20, 256, 10), [0x0A, 0xDC, 3, 20, 0x00, 0x01, 10]);
        assert_eq!(hspi_buffer(1, 0x0FD8), [0x0A, 0xDC, 4, 1, 0xD8, 0x0F]);
        assert_eq!(hspi_write(0x2B, 0x1234_5678), [0x0A, 0xDC, 5, 0x2B, 0x78, 0x56, 0x34, 0x12]);
        assert_eq!(hspi_burst(200, 5), [0x0A, 0xDC, 6, 200, 5]);
    }

    #[test]
    fn the_links_registers_are_read_from_their_places() {
        let mut raw = reply(HSPI, 1, &[0]);
        raw[4..8].copy_from_slice(&[0x0B, 0x03, 0x00, 0x21]);
        raw[8..16].copy_from_slice(&[0x00, 0x80, 0x02, 0x20, 0x40, 0x90, 0x02, 0x20]);
        raw[16..20].copy_from_slice(&[0x05, 0x00, 0x00, 0x04]);
        raw[20..28].copy_from_slice(&[1, 0, 0, 0, 2, 0, 0, 0]);
        raw[28..32].copy_from_slice(&[0x02, 0x04, 0x11, 0x13]);
        let registers = parse_hspi_registers(&raw).unwrap();
        assert_eq!((registers.cfg, registers.ctrl, registers.int_en, registers.aux), (0x0B, 0x03, 0, 0x21));
        assert_eq!(registers.rx_addr, [0x2002_8000, 0x2002_9040]);
        assert_eq!((registers.rx_len, registers.udf), ([5, 0x400], [1, 2]));
        assert_eq!(
            (registers.int_flag, registers.status, registers.tx_sc, registers.rx_sc),
            (2, 4, 0x11, 0x13)
        );
        assert!(registers.is_on());
    }

    #[test]
    fn a_refused_link_command_says_why() {
        for (reason, refused) in [
            (1, Refused::Malformed),
            (3, Refused::FpgaSupplyOff),
            (7, Refused::HspiOff),
            (9, Refused::UnknownModel),
            (10, Refused::OtherModel),
            (11, Refused::Other(11)),
        ] {
            let raw = reply(HSPI, 0, &[reason]);
            assert_eq!(parse_hspi_registers(&raw), Err(Error::Refused(refused)));
            assert_eq!(parse_hspi_frames(&raw).unwrap_err(), Error::Refused(refused));
            assert_eq!(parse_hspi_buffer(&raw).unwrap_err(), Error::Refused(refused));
            assert!(!refused.reason().is_empty());
        }
        assert!(matches!(parse_hspi_frames(&reply(READ_PORTS, 1, &[0])), Err(Error::Reply(_))));
    }

    #[test]
    fn the_count_of_frames_is_read_with_the_first_wrong_one() {
        let mut raw = reply(HSPI, 1, &[0]);
        raw[4..13].copy_from_slice(&[3, 3, 2, 0, 0, 0, 1, 0, 0]);
        raw[13..16].copy_from_slice(&[0x02, 0x00, 0x07]);
        raw[20..28].copy_from_slice(&[20, 0, 0, 0, 22, 0, 0, 0]);
        raw[28..32].copy_from_slice(&[1, HSPI_WRONG_WORD, 0xFF, 0x00]);
        raw[32..40].copy_from_slice(&[0xFF, 0x01, 21, 0, 0xFF, 0x00, 21, 0]);
        raw[40..48].copy_from_slice(&[0x10, 0x27, 0, 0, 0xE8, 0x03, 0, 0]);
        raw[48] = 0x06;
        let frames = parse_hspi_frames(&raw).unwrap();
        assert_eq!((frames.asked, frames.arrived, frames.good, frames.wrong_words), (3, 3, 2, 1));
        assert!(!frames.timed_out);
        assert_eq!((frames.first_user, frames.last_user), (20, 22));
        assert_eq!(
            frames.bad,
            Some(HspiBad {
                frame: 1,
                what: HSPI_WRONG_WORD,
                index: 255,
                got: 0x0015_01FF,
                expected: 0x0015_00FF
            })
        );
        assert_eq!((frames.slowest, frames.fastest), (10_000, 1_000));
        assert_eq!((frames.sc_before, frames.sc_after, frames.flags), (6, 7, 2));

        raw[28] = 0xFF;
        raw[12] = 1;
        let frames = parse_hspi_frames(&raw).unwrap();
        assert_eq!(frames.bad, None);
        assert!(frames.timed_out);
    }

    #[test]
    fn a_burst_is_read_with_its_times() {
        let mut raw = reply(HSPI, 1, &[0]);
        raw[4..13].copy_from_slice(&[200, 150, 148, 1, 0, 1, 0, 0, 1]);
        raw[13..16].copy_from_slice(&[0x06, 0x02, 0x16]);
        raw[20..28].copy_from_slice(&[7, 0, 0, 0, 156, 0, 0, 0]);
        raw[40..48].copy_from_slice(&[0x30, 0x75, 0, 0, 0xC8, 0, 0, 0]);
        raw[48] = 0x10;
        let burst = parse_hspi_burst(&raw).unwrap();
        assert_eq!((burst.asked, burst.arrived, burst.good), (200, 150, 148));
        assert_eq!(
            (burst.crc_errors, burst.number_errors, burst.overflows, burst.wrong_counts),
            (1, 0, 1, 0)
        );
        assert!(burst.timed_out);
        assert_eq!((burst.flags, burst.status, burst.sc_before, burst.sc_after), (6, 2, 0x10, 0x16));
        assert_eq!(
            (burst.first_user, burst.last_user, burst.ticks, burst.longest_gap),
            (7, 156, 30_000, 200)
        );
        assert_eq!(parse_hspi_burst(&reply(HSPI, 0, &[7])), Err(Error::Refused(Refused::HspiOff)));
    }

    #[test]
    fn a_frame_to_the_fpga_carries_its_free_bits_and_words() {
        assert_eq!(
            hspi_send(0x0102_0304, &[0x0A0B_0C0D, 1]),
            Some(vec![0x0A, 0xDC, 7, 2, 4, 3, 2, 1, 0x0D, 0x0C, 0x0B, 0x0A, 1, 0, 0, 0])
        );
        assert_eq!(hspi_send(0, &[]), None);
        assert_eq!(hspi_send(0, &[0; 15]), None);
        assert_eq!(hspi_send(0, &[0; 14]).map(|command| command.len()), Some(64));
        // from byte 3 of the reply
        let mut rest = [0u8; 13];
        rest[..6].copy_from_slice(&[0, 1, 1, 0, 3, 4]);
        rest[9..13].copy_from_slice(&900u32.to_le_bytes());
        let sent = parse_hspi_sent(&reply(HSPI, 1, &rest)).unwrap();
        assert_eq!(
            sent,
            HspiSent { done: true, flags: 1, status: 0, sc_before: 3, sc_after: 4, ticks: 900, reset: false }
        );
        rest[..7].copy_from_slice(&[0, 0, 0, 0, 3, 3, 1]);
        let sent = parse_hspi_sent(&reply(HSPI, 1, &rest)).unwrap();
        assert!(!sent.done && sent.reset);
        assert_eq!(
            hspi_put(242, &[1, 2]),
            Some(vec![0x0A, 0xDC, 8, 2, 242, 0, 0, 0, 1, 0, 0, 0, 2, 0, 0, 0])
        );
        assert_eq!(hspi_put(242, &[0; 14]).map(|command| command.len()), Some(64));
        assert_eq!(hspi_put(243, &[0; 14]), None);
        assert_eq!(hspi_put(0, &[]), None);
        assert_eq!(hspi_send_put(0x0403_0201, 0x0100), [0x0A, 0xDC, 9, 0, 1, 2, 3, 4, 0, 1]);
        assert_eq!(parse_hspi_put(&reply(HSPI, 1, &[0])), Ok(()));
        assert_eq!(parse_hspi_put(&reply(HSPI, 0, &[1])), Err(Error::Refused(Refused::Malformed)));
        assert_eq!(parse_hspi_sent(&reply(HSPI, 0, &[7])), Err(Error::Refused(Refused::HspiOff)));
    }

    #[test]
    fn a_piece_of_a_buffer_comes_with_its_place() {
        let mut raw = reply(HSPI, 1, &[0]);
        raw[4] = 1;
        raw[6..8].copy_from_slice(&[0xD8, 0x0F]);
        for (at, byte) in (0u8..).zip(raw[8..].iter_mut()) {
            *byte = at;
        }
        let (buffer, offset, piece) = parse_hspi_buffer(&raw).unwrap();
        assert_eq!((buffer, offset, piece[0], piece[55]), (1, 0x0FD8, 0, 55));
        assert_eq!(usize::from(offset) + piece.len(), usize::from(HSPI_BUFFER_BYTES));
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
    fn the_designs_state_is_read_only_from_a_firmware_that_says_it() {
        let mut raw = reply(DESCRIBE, 1, &[0, 1, 0, 2, 0, 0xFA, 2, 3, 1, 1, 3, 2]);
        let silent = parse_describe(&raw).unwrap();
        assert_eq!((silent.design, silent.usb2_why), (None, None), "without the bit");
        raw[12] |= CAN_SAY_STATE;
        let said = parse_describe(&raw).unwrap();
        assert_eq!((said.design, said.usb2_why), (Some(DesignState::Silent), Some(Usb2Why::DidNotHold)));
        (raw[13], raw[14]) = (9, 9);
        let later = parse_describe(&raw).unwrap();
        assert_eq!((later.design, later.usb2_why), (None, None), "numbers of a later firmware");
    }

    #[test]
    fn a_firmware_that_does_not_know_the_model_says_so() {
        let mut raw = reply(DESCRIBE, 1, &[0; 12]);
        (raw[8], raw[12], raw[13]) = (0x34, CAN_SAY_STATE, 6);
        let said = parse_describe(&raw).unwrap();
        assert_eq!((said.model_name(), said.design), (None, Some(DesignState::UnknownModel)));
        let refused = Some(Error::Refused(Refused::UnknownModel));
        assert_eq!(parse_fpga_supply(&reply(FPGA_SUPPLY, 0, &[9])).err(), refused);
        assert_eq!(parse_set_line(&reply(SET_LINE, 0, &[9])).err(), refused);
        assert_eq!(parse_flash(&reply(FLASH, 0, &[9])).err(), refused);
        assert_eq!(parse_listen(&reply(LISTEN, 0, &[9])).err(), refused);
        assert_eq!(parse_load(&reply(LOAD, 0, &[9])).err(), refused);
        // the supply's own refusal has its state there
        let malformed = Some(Error::Refused(Refused::Other(0)));
        assert_eq!(parse_fpga_supply(&reply(FPGA_SUPPLY, 0, &[1])).err(), malformed);
    }

    #[test]
    fn a_description_is_read() {
        let raw = reply(DESCRIBE, 1, &[0, 1, 0, 2, 0, 0xFA, 2, 3, 1, 1]);
        let description = parse_describe(&raw).unwrap();
        assert_eq!(
            description,
            Description {
                protocol: 1,
                version: [0, 2, 0],
                model: 0xFA,
                link: 2,
                capabilities: CAN_SWITCH_FPGA_SUPPLY | CAN_SET_LINES,
                more_capabilities: CAN_SEND_TO_FPGA,
                fpga_supply_on: true,
                design: None,
                usb2_why: None,
                damaged_frame: false,
            }
        );
        let damaged = reply(DESCRIBE, 1, &[0, 1, 0, 2, 0, 0xFA, 2, 3, 1, 1, 0, 0, 1]);
        assert!(parse_describe(&damaged).unwrap().damaged_frame);
        assert_eq!(description.model_name(), Some(("FNIRSI DLA-32 Plus", 32)));
        assert_eq!(Description { model: 0xFC, ..description }.model_name(), Some(("FNIRSI DLA-16 Plus", 16)));
        assert_eq!(Description { model: 0x00, ..description }.model_name(), None);
        // the firmware that relays until stopped says so in byte 12; the one before does not
        let mut raw = raw;
        raw[12] = CAN_SEND_TO_FPGA | CAN_RELAY_UNTIL_STOPPED;
        let newer = parse_describe(&raw).unwrap();
        assert_eq!(newer.more_capabilities & CAN_RELAY_UNTIL_STOPPED, CAN_RELAY_UNTIL_STOPPED);
        assert_eq!(description.more_capabilities & CAN_RELAY_UNTIL_STOPPED, 0);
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
        for (reason, refused) in [
            (1, Refused::Malformed),
            (2, Refused::NotALine),
            (3, Refused::SupplyOff),
            (10, Refused::Other(10)),
        ] {
            assert_eq!(parse_set_line(&reply(SET_LINE, 0, &[reason])), Err(Error::Refused(refused)));
        }
    }

    #[test]
    fn the_flash_commands_and_their_replies() {
        assert_eq!(flash(Flash::Id), [0x0A, 0xD5, 0]);
        assert_eq!(flash(Flash::Sleep), [0x0A, 0xD5, 1]);
        assert_eq!(flash(Flash::Wake), [0x0A, 0xD5, 2]);
        assert_eq!(listen(), [0x0A, 0xD6]);
        assert_eq!(parse_flash(&reply(FLASH, 1, &[0, 0x85, 0x20, 0x18])), Ok([0x85, 0x20, 0x18]));
        assert_eq!(parse_flash(&reply(FLASH, 0, &[4])), Err(Error::Refused(Refused::SupplyOn)));
        assert_eq!(parse_flash(&reply(FLASH, 0, &[1])), Err(Error::Refused(Refused::Malformed)));
    }

    #[test]
    fn what_was_heard_is_read() {
        let mut rest = vec![0, 1, 128, 64, 2, 3, 0, 0, 0];
        for word in [0x0058_0000u32, 30_000, 28_000_000] {
            rest.extend_from_slice(&word.to_le_bytes());
        }
        rest.extend_from_slice(&[0x0B, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        rest.extend_from_slice(&[0xFF; 16]);
        rest.extend_from_slice(&[0x0B, 0, 1, 0, 0, 0, 0, 0]);
        let heard = parse_listen(&reply(LISTEN, 1, &rest)).unwrap();
        assert!(heard.selected);
        assert_eq!((heard.first_bits, heard.second_bits, heard.pauses, heard.selects), (128, 64, 2, 3));
        assert_eq!(
            (heard.edges, heard.ticks_to_select, heard.ticks_selected),
            (0x0058_0000, 30_000, 28_000_000)
        );
        assert_eq!(heard.to_flash[..4], [0x0B, 0, 0, 0]);
        assert_eq!(heard.from_flash, [0xFF; 16]);
        assert_eq!(heard.second_to_flash, [0x0B, 0, 1, 0, 0, 0, 0, 0]);
    }

    #[test]
    fn a_load_is_asked_for_and_its_end_is_read() {
        assert_eq!(load(763_724, LOAD_KEEP_COUNTER), [0x0A, 0xD7, 2, 0, 0x4C, 0xA7, 0x0B, 0]);
        let mut rest = vec![0, ENDED_RELEASED, 0, 0, 0];
        for word in [763_724u32, 763_800, 40_000, 28_000_000] {
            rest.extend_from_slice(&word.to_le_bytes());
        }
        rest.extend_from_slice(&[0xFF, 0x0F, 0x40, 0x80, 2, 7, 0, 0]);
        rest.extend_from_slice(&30_000u32.to_le_bytes());
        rest.extend_from_slice(&481u32.to_le_bytes());
        rest.extend_from_slice(&[0x5A, 0xA1, 0xA2, 0xA3, 0xA4, 0xA5, 0xFF, 0xFF]);
        rest.extend_from_slice(&[0x0B, 0, 1, 0xD4, 0, 0, 0, 0]);
        rest.extend_from_slice(&[9; 8]);
        let loaded = parse_load(&reply(LOAD, 1, &rest)).unwrap();
        assert!(loaded.taken());
        assert_eq!((loaded.received, loaded.sent, loaded.least_ahead), (763_724, 763_800, 40_000));
        assert_eq!(
            (loaded.ticks, loaded.counter, loaded.spi_flags, loaded.spi_state),
            (28_000_000, 0x0FFF, 0x40, 0x80)
        );

        rest[1] = ENDED_UNDERRUN;
        let loaded = parse_load(&reply(LOAD, 1, &rest)).unwrap();
        assert!(!loaded.taken());
        assert_eq!(
            (loaded.selects, loaded.waiting, loaded.gap_ticks, loaded.sent_first),
            (2, 7, 30_000, 481)
        );
        assert_eq!((loaded.first_from[0], loaded.second_to[3], loaded.second_from), (0x5A, 0xD4, [9; 8]));
        for ended in [1, 2, 4, 8, 16, 3] {
            assert!(!Loaded { ended, ..loaded }.how().is_empty());
        }
        assert_eq!(parse_load(&reply(LOAD, 0, &[1])), Err(Error::Refused(Refused::Malformed)));
        assert_eq!(parse_load(&reply(LOAD, 0, &[7])), Err(Error::Refused(Refused::HspiOff)));
        assert_eq!(parse_load(&reply(LOAD, 0, &[6])), Err(Error::Refused(Refused::WrongLink)));
        assert!(Refused::WrongLink.reason().contains("USB 2 only"));
    }

    #[test]
    fn the_usb_3_registers_are_read() {
        assert_eq!(read_usb3(), [0x0A, 0xD8]);
        let mut rest = vec![0];
        for word in 1..=8u32 {
            rest.extend_from_slice(&(word * 0x0101).to_le_bytes());
        }
        let registers = parse_usb3(&reply(READ_USB3, 1, &rest)).unwrap();
        assert_eq!((registers.link_cfg, registers.link_status, registers.uep_cfg), (0x0101, 0x0505, 0x0808));
        assert_eq!(
            (registers.link_ctrl, registers.link_int_ctrl, registers.link_int_flag),
            (0x0202, 0x0303, 0x0404)
        );
        assert_eq!((registers.usb_control, registers.usb_status), (0x0606, 0x0707));
        assert_eq!(parse_usb3(&reply(READ_USB3, 0, &[0])), Err(Error::Refused(Refused::Other(0))));
    }

    #[test]
    fn a_try_of_the_usb_3_link_is_asked_for_and_read() {
        assert_eq!(try_usb3(20, 0), [0x0A, 0xD9, 20, 0]);
        assert_eq!(try_usb3(5, 3), [0x0A, 0xD9, 5, 3]);
        assert_eq!(read_usb3_trial(), [0x0A, 0xDA]);
        assert_eq!(parse_try_usb3(&reply(TRY_USB3, 1, &[])), Ok(()));
        assert_eq!(parse_try_usb3(&reply(TRY_USB3, 0, &[1])), Err(Error::Refused(Refused::Malformed)));

        let mut rest = vec![0, 0x01 | TRIAL_LINK_READY | TRIAL_HOST_PRESENT, 18, 2, 0];
        rest.extend_from_slice(&0x1009u32.to_le_bytes());
        rest.extend_from_slice(&0x0142u32.to_le_bytes());
        rest.extend_from_slice(&[20, 1, 0, 10, 0x23, 0x01]);
        let trial = parse_usb3_trial(&reply(READ_USB3_TRIAL, 1, &rest)).unwrap();
        assert_eq!((trial.count, trial.events.len(), trial.came_back), (18, 16, 2), "sixteen are kept");
        assert!(!trial.survey && !trial.last);
        for (kind, survey, last) in [(1, true, false), (2, false, true)] {
            rest[4] = kind;
            let trial = parse_usb3_trial(&reply(READ_USB3_TRIAL, 1, &rest)).unwrap();
            assert_eq!((trial.survey, trial.last), (survey, last));
        }
        assert_eq!(survey_usb3(16, 10, 30, 0x0140), [0x0A, 0xD9, 10, 7, 16, 30, 0x40, 0x01]);

        assert_eq!(stream_test(16, 0x0102_0304), [0x0A, 0xDB, 16, 0, 4, 3, 2, 1]);
        assert_eq!(stream_relay(16, 0x0102_0304), [0x0A, 0xDB, 16, 1, 4, 3, 2, 1]);
        assert_eq!(stream_relay(4, RELAY_UNTIL_STOPPED), [0x0A, 0xDB, 4, 1, 0, 0, 0, 0]);
        assert_eq!(parse_stream_test(&reply(STREAM_TEST, 1, &[])), Ok(()));
        assert_eq!(parse_stream_test(&reply(STREAM_TEST, 0, &[6])), Err(Error::Refused(Refused::WrongLink)));
        let mut burst: Vec<u8> = (0..512u32).flat_map(u32::to_le_bytes).collect();
        burst[..4].copy_from_slice(&7u32.to_le_bytes());
        assert_eq!(check_stream_burst(&burst, 7), None);
        assert_eq!(check_stream_burst(&burst, 8), Some(0));
        burst[40] ^= 1;
        assert_eq!(check_stream_burst(&burst, 7), Some(10));
        assert_eq!(trial.events[..2], [(20, 1), (10, 0x0123)]);
        assert_eq!((trial.link_status, trial.link_cfg), (0x1009, 0x0142));
        assert_ne!(trial.ended & TRIAL_LINK_READY, 0);
        assert_eq!(
            parse_usb3_trial(&reply(READ_USB3_TRIAL, 0, &[5])),
            Err(Error::Refused(Refused::NotTried))
        );
        assert!((0..32).all(|bit| !link_flag_name(bit).is_empty()));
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

    #[test]
    fn the_design_is_asked_and_its_answer_read() {
        assert_eq!(hspi_ask(20), [MARK, HSPI, 10, 20]);
        let mut rest = [0u8; 61];
        rest[1..5].copy_from_slice(&[0, 1, 0x10, 0]);
        rest[5..9].copy_from_slice(&0x4452_0100u32.to_le_bytes());
        rest[60] = 0xAB;
        let asked = parse_hspi_ask(&reply(HSPI, 1, &rest)).unwrap();
        assert_eq!((asked.asked, asked.buffer, asked.flags, asked.status), (Asked::Answered, 1, 0x10, 0));
        assert_eq!(asked.head[..4], [0x00, 0x01, 0x52, 0x44]);
        assert_eq!(asked.head[55], 0xAB, "all 56 bytes from byte 8");
        for (byte, what) in [(1, Asked::Silent), (2, Asked::NotTaken)] {
            assert_eq!(parse_hspi_ask(&reply(HSPI, 1, &[0, byte])).unwrap().asked, what);
        }
        assert_eq!(parse_hspi_ask(&reply(HSPI, 1, &[0, 3])), Err(Error::Reply(ReplyError::NotAReply)));
        assert_eq!(parse_hspi_ask(&reply(HSPI, 0, &[7])), Err(Error::Refused(Refused::HspiOff)));
    }

    #[test]
    fn a_relay_carries_its_arming_time_after_the_count() {
        let armed = stream_relay_armed(4, RELAY_UNTIL_STOPPED, 17);
        assert_eq!(armed[..8], stream_relay(4, RELAY_UNTIL_STOPPED), "the command firmware without it reads");
        assert_eq!(armed[8], 17);
    }
}
