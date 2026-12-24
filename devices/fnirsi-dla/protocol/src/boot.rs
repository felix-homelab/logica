//! The commands of our own bootloader and its replies (`firmware/bootloader/DESIGN.md`,
//! "Commands"; the authoritative byte layout is the head of `firmware/bootloader/src/commands.rs`).
//!
//! This module uses `core` only, with no allocation, so that the firmware side could share it
//! later (ADR 0012). It builds commands and reads replies; it does no I/O. The command that
//! replaces the bootloader itself (`0xC5`) is not here on purpose.
//!
//! A command is `0x0A`, a command byte and its arguments, as a single bulk transfer on `0x02`.
//! A reply is 64 bytes on `0x82`: `0x0A`, the command byte, a status (1 done, 0 refused), the
//! reason in byte 3 when refused, and the result from byte 4. Numbers are little-endian. Unknown
//! commands and the restart command get no reply at all.

/// Where a command and a reply start.
pub const MARK: u8 = 0x0A;
/// Every reply is this long.
pub const REPLY_BYTES: usize = 64;
/// The bulk endpoint commands go to.
pub const COMMAND_ENDPOINT: u8 = 0x02;
/// The bulk endpoint replies come from.
pub const REPLY_ENDPOINT: u8 = 0x82;

/// The protocol version a bootloader of ours reports for `0xC0` and on.
pub const PROTOCOL_VERSION: u8 = 1;
/// Byte 9 of the `0x81` reply that says "this is our bootloader".
pub const BOOTLOADER_KIND: u8 = 2;

pub const VERSION: u8 = 0x81;
pub const BOOT_SELECT: u8 = 0x89;
pub const RESTART: u8 = 0x90;
pub const DESCRIBE: u8 = 0xC0;
pub const ERASE: u8 = 0xC1;
pub const PROGRAM: u8 = 0xC2;
pub const CHECK: u8 = 0xC3;
pub const COMMIT: u8 = 0xC4;
pub const REPLACE: u8 = 0xC5;

/// The code flash.
pub const MEMORY_CODE: u8 = 0;
/// U38, the flash with the FPGA image.
pub const MEMORY_FPGA: u8 = 1;

/// The first address of the application in the code flash; an application is linked here.
pub const APPLICATION_START: u32 = 0x1000;
/// The first address above the application's range.
pub const APPLICATION_END: u32 = 0x64000;
/// One erase block of both memories.
pub const SECTOR_BYTES: u32 = 0x1000;
/// One program page of both memories; a program stays inside one.
pub const PAGE_BYTES: u32 = 0x100;
/// The size of U38 in bytes.
pub const FPGA_BYTES: u32 = 0x100_0000;

/// The word of the code flash that holds the two model bytes: bytes `0x18` to `0x1B` of the
/// factory block at `0x6F000`, outside everything the bootloader erases or programs
/// (`devices/fnirsi-dla/docs/mcu-firmware.md`, "Model selection").
pub const MODEL_WORD_AT: u32 = 0x6_F018;

/// Record kind: FNIRSI's application.
pub const KIND_VENDOR: u8 = 1;
/// Record kind: an application of ours.
pub const KIND_OURS: u8 = 2;
/// Record flag: the FPGA image in U38 is whole.
pub const FPGA_WHOLE: u8 = 0x01;
/// Record flag: start the watchdog before the application.
pub const WATCHDOG: u8 = 0x02;

/// The longest command: the program command with a whole page.
pub const MAX_COMMAND_BYTES: usize = 12 + PAGE_BYTES as usize;

/// The four bytes whose CRC-32 is `crc`. The bootloader does not read the flash out, but over
/// one word the sum can be run backwards: every word has its own, so `0xC3` of 4 bytes says
/// what they are.
pub fn word_of_crc32(crc: u32) -> [u8; 4] {
    // the register after the last bit, then 32 steps back; its top bit says whether the
    // polynomial (which has it set) was put in
    let mut register = !crc;
    for _ in 0..32 {
        register =
            if register & 0x8000_0000 == 0 { register << 1 } else { (register ^ 0xEDB8_8320) << 1 | 1 };
    }
    // the sum starts with all ones, to which the word is added
    (!register).to_le_bytes()
}

/// The model byte in the word at [`MODEL_WORD_AT`]: the second one, unless it was never written
/// (`0x00` or `0xFF`), then the first, as FNIRSI's application and our firmware read it.
pub fn model_byte(word: [u8; 4]) -> u8 {
    let [first, second, ..] = word;
    if second == 0x00 || second == 0xFF { first } else { second }
}

/// A command that cannot be built.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BuildError {
    /// A program of no bytes, or of more than a page, or one that crosses a page.
    ProgramSize,
    /// An address or a length that is not a multiple of 4, which the flash cannot take.
    Unaligned,
}

impl BuildError {
    pub fn reason(self) -> &'static str {
        match self {
            Self::ProgramSize => "A program is 1 to 256 bytes and stays inside one 256-byte page.",
            Self::Unaligned => {
                "Addresses and lengths are multiples of 4, because the flash is written in whole words."
            }
        }
    }
}

/// One command, ready to be sent as a single bulk transfer.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Command {
    bytes: [u8; MAX_COMMAND_BYTES],
    len: usize,
}

impl core::fmt::Debug for Command {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "Command({:02x?})", self.as_bytes())
    }
}

impl Command {
    fn new(code: u8, first: u8, second: u8) -> Self {
        let mut bytes = [0; MAX_COMMAND_BYTES];
        bytes[..4].copy_from_slice(&[MARK, code, first, second]);
        Self { bytes, len: 4 }
    }

    fn number(mut self, value: u32) -> Self {
        self.bytes[self.len..self.len + 4].copy_from_slice(&value.to_le_bytes());
        self.len += 4;
        self
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.bytes[..self.len]
    }

    /// The command byte.
    pub fn code(&self) -> u8 {
        self.bytes[1]
    }

    /// Whether the bootloader answers it. The restart command does not.
    pub fn has_reply(&self) -> bool {
        self.code() != RESTART
    }
}

fn aligned(value: u32) -> Result<(), BuildError> {
    if value.is_multiple_of(4) { Ok(()) } else { Err(BuildError::Unaligned) }
}

/// `0x81`: the version. Our bootloader answers with byte 9 equal to 2; the vendor's application
/// and the other bootloaders answer too, with other values there.
pub fn version() -> Command {
    Command::new(VERSION, 0, 0)
}

/// `0x89`: stay in the bootloader at the next start (`true`) or start the application.
pub fn boot_selection(stay: bool) -> Command {
    Command::new(BOOT_SELECT, u8::from(stay), 0)
}

/// `0x90`: restart. There is no reply.
pub fn restart() -> Command {
    Command::new(RESTART, 0, 0)
}

/// `0xC0`: describe the bootloader.
pub fn describe() -> Command {
    Command::new(DESCRIBE, 0, 0)
}

/// `0xC1`: erase the 4 KiB sector that holds `address`.
pub fn erase(memory: u8, address: u32) -> Result<Command, BuildError> {
    aligned(address)?;
    Ok(Command::new(ERASE, memory, 0).number(address).number(0))
}

/// `0xC2`: program `data` at `address`, which stays inside one page.
pub fn program(memory: u8, address: u32, data: &[u8]) -> Result<Command, BuildError> {
    let length = u32::try_from(data.len()).map_err(|_| BuildError::ProgramSize)?;
    aligned(address)?;
    aligned(length)?;
    if length == 0 || (address % PAGE_BYTES) + length > PAGE_BYTES {
        return Err(BuildError::ProgramSize);
    }
    let mut command = Command::new(PROGRAM, memory, 0).number(address).number(length);
    command.bytes[12..12 + data.len()].copy_from_slice(data);
    command.len += data.len();
    Ok(command)
}

/// `0xC3`: the CRC-32 of `length` bytes from `address`.
pub fn check(memory: u8, address: u32, length: u32) -> Result<Command, BuildError> {
    aligned(address)?;
    aligned(length)?;
    Ok(Command::new(CHECK, memory, 0).number(address).number(length))
}

/// `0xC4`: commit the application in the code flash, which is `length` bytes long from
/// [`APPLICATION_START`] and has this CRC-32. The bootloader sums the flash itself and writes
/// the record only if the sum is `crc`.
pub fn commit(kind: u8, flags: u8, length: u32, crc: u32) -> Result<Command, BuildError> {
    aligned(length)?;
    Ok(Command::new(COMMIT, kind, flags).number(length).number(crc))
}

/// Where a new bootloader is programmed before `0xC5` puts it in place: the last sector of the
/// application's part.
pub const STAGED_BOOTLOADER_START: u32 = 0x6_3000;
/// The most a bootloader can be: the first sector of the code flash.
pub const BOOTLOADER_BYTES: u32 = 0x1000;
/// What every bootloader of ours has at byte 4.
pub const BOOTLOADER_MARK: [u8; 4] = *b"LGCA";
/// Where the chip's configuration word lies in a bootloader image, and the value that says
/// "not set", so that the chip keeps the configuration it has.
pub const CONFIGURATION_WORD_AT: usize = 0x14;
pub const CONFIGURATION_NOT_SET: u32 = 0xF7F9_BF11;

/// `0xC5`: put the bootloader that was programmed at [`STAGED_BOOTLOADER_START`], `length` bytes
/// with this CRC-32, in the place of the running one. The bootloader checks both and its mark
/// before it erases anything.
pub fn replace(length: u32, crc: u32) -> Result<Command, BuildError> {
    aligned(length)?;
    Ok(Command::new(REPLACE, 0, 0).number(length).number(crc))
}

/// Why a command was refused: byte 3 of the reply.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    /// The command is too short, or its numbers do not go together.
    Malformed,
    /// The flash did not do it, the address is outside what the command may touch, or what was
    /// programmed read back differently.
    Flash,
    /// The flash does not hold what the commit describes.
    Mismatch,
    /// A reason this module does not know.
    Other(u8),
}

impl Refusal {
    pub fn from_byte(byte: u8) -> Self {
        match byte {
            1 => Self::Malformed,
            2 => Self::Flash,
            3 => Self::Mismatch,
            other => Self::Other(other),
        }
    }

    pub fn reason(self) -> &'static str {
        match self {
            Self::Malformed => "the command was too short or its numbers did not go together",
            Self::Flash => {
                "the flash would not do it: the address is outside what the command may change, or what was written did not read back the same"
            }
            Self::Mismatch => "the flash does not hold the application that was described",
            Self::Other(_) => "the bootloader gave a reason this tool does not know",
        }
    }
}

/// Why the bootloader did not start the application: byte 5 of the `0xC0` reply.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wait {
    /// The application was running and did not feed the watchdog.
    Watchdog,
    /// Our firmware asked for the bootloader.
    StayMark,
    /// The boot selection in the settings block asks for the bootloader.
    BootSelection,
    /// No application has been committed.
    NoRecord,
    /// The flash does not hold the application that was committed.
    Damaged,
    /// The record says the FPGA image is not whole.
    FpgaNotWhole,
    /// A value this module does not know.
    Other(u8),
}

impl Wait {
    pub fn from_byte(byte: u8) -> Self {
        match byte {
            1 => Self::Watchdog,
            2 => Self::StayMark,
            3 => Self::BootSelection,
            4 => Self::NoRecord,
            5 => Self::Damaged,
            6 => Self::FpgaNotWhole,
            other => Self::Other(other),
        }
    }

    pub fn reason(self) -> &'static str {
        match self {
            Self::Watchdog => {
                "the application ran and then the watchdog reset the chip, so the bootloader waits"
            }
            Self::StayMark => "firmware asked for the bootloader before it restarted the chip",
            Self::BootSelection => {
                "the boot selection in the settings block says to stay in the bootloader (use leave to clear it)"
            }
            Self::NoRecord => "no application has been committed yet, so there is nothing it may start",
            Self::Damaged => {
                "the flash does not hold the application that was committed (an update stopped, or the flash is damaged)"
            }
            Self::FpgaNotWhole => "the record says the FPGA image is not whole (an FPGA update stopped)",
            Self::Other(_) => "the bootloader gave a reason this tool does not know",
        }
    }
}

/// Why a reply could not be used.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReplyError {
    /// Shorter than 64 bytes, or it does not start with `0x0A`.
    NotAReply,
    /// It answers another command than the one that was sent.
    WrongCommand { expected: u8, got: u8 },
    /// The bootloader refused the command.
    Refused(Refusal),
}

/// The reply to `expected`, checked for its mark, its command byte and its status.
fn body(expected: u8, raw: &[u8]) -> Result<&[u8; REPLY_BYTES], ReplyError> {
    let reply = raw.first_chunk::<REPLY_BYTES>().ok_or(ReplyError::NotAReply)?;
    if reply[0] != MARK {
        return Err(ReplyError::NotAReply);
    }
    if reply[1] != expected {
        return Err(ReplyError::WrongCommand { expected, got: reply[1] });
    }
    if reply[2] != 1 {
        return Err(ReplyError::Refused(Refusal::from_byte(reply[3])));
    }
    Ok(reply)
}

fn word(reply: &[u8; REPLY_BYTES], at: usize) -> u32 {
    u32::from_le_bytes([reply[at], reply[at + 1], reply[at + 2], reply[at + 3]])
}

/// The reply to `0x81`. What an application or another bootloader answers has the same shape.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Version {
    /// Byte 3: `0x62` when the bootloader stays at the next start, `0x61` otherwise (as FNIRSI's
    /// application reports it).
    pub state: u8,
    /// Byte 9: 2 for our bootloader.
    pub kind: u8,
}

impl Version {
    pub fn is_ours(&self) -> bool {
        self.kind == BOOTLOADER_KIND
    }

    /// Whether the device says it stays in the bootloader at the next start.
    pub fn stays(&self) -> bool {
        self.state == 0x62
    }
}

/// Reads the reply to `0x81`.
///
/// The vendor's application answers `0x81` in a shape of its own (`0a 81 01 61 ...`), so the
/// status is not required to be 1 here; only the mark and the command byte are.
pub fn parse_version(raw: &[u8]) -> Result<Version, ReplyError> {
    let reply = raw.first_chunk::<REPLY_BYTES>().ok_or(ReplyError::NotAReply)?;
    if reply[0] != MARK {
        return Err(ReplyError::NotAReply);
    }
    if reply[1] != VERSION {
        return Err(ReplyError::WrongCommand { expected: VERSION, got: reply[1] });
    }
    Ok(Version { state: reply[3], kind: reply[9] })
}

/// The commit record in force.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Record {
    pub kind: u8,
    pub flags: u8,
    /// The application's length in bytes.
    pub length: u32,
    /// The application's CRC-32.
    pub crc: u32,
}

impl Record {
    pub fn fpga_whole(&self) -> bool {
        self.flags & FPGA_WHOLE != 0
    }
}

/// The reply to `0xC0`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Description {
    pub protocol: u8,
    /// Why the application was not started at this start.
    pub waiting: Wait,
    /// The record in force, if there is one.
    pub record: Option<Record>,
}

/// Reads the reply to `0xC0`.
pub fn parse_describe(raw: &[u8]) -> Result<Description, ReplyError> {
    let reply = body(DESCRIBE, raw)?;
    let record = (reply[6] == 1).then(|| Record {
        kind: reply[7],
        flags: reply[8],
        length: word(reply, 12),
        crc: word(reply, 16),
    });
    Ok(Description { protocol: reply[4], waiting: Wait::from_byte(reply[5]), record })
}

/// Reads the reply to `0xC3`: the CRC-32 of the range.
pub fn parse_check(raw: &[u8]) -> Result<u32, ReplyError> {
    body(CHECK, raw).map(|reply| word(reply, 4))
}

/// Reads the reply to a command that has no result (`0x89`, `0xC1`, `0xC2`, `0xC4`).
pub fn parse_done(expected: u8, raw: &[u8]) -> Result<(), ReplyError> {
    body(expected, raw).map(|_| ())
}

/// The CRC-32 the bootloader uses: reflected, polynomial `0xEDB88320`, start and end `0xFFFFFFFF`.
/// The CRC-32 of `"123456789"` is `0xCBF43926`.
pub fn crc32(data: &[u8]) -> u32 {
    let mut crc = !0u32;
    for &byte in data {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xEDB8_8320 & 0u32.wrapping_sub(crc & 1));
        }
    }
    !crc
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reply(code: u8, status: u8, reason: u8) -> [u8; REPLY_BYTES] {
        let mut reply = [0; REPLY_BYTES];
        reply[..4].copy_from_slice(&[MARK, code, status, reason]);
        reply
    }

    #[test]
    fn crc_has_its_check_value() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
        assert_eq!(crc32(&[]), 0);
    }

    #[test]
    fn commands_have_the_documented_bytes() {
        assert_eq!(version().as_bytes(), [0x0A, 0x81, 0, 0]);
        assert_eq!(boot_selection(true).as_bytes(), [0x0A, 0x89, 1, 0]);
        assert_eq!(boot_selection(false).as_bytes(), [0x0A, 0x89, 0, 0]);
        assert_eq!(restart().as_bytes(), [0x0A, 0x90, 0, 0]);
        assert!(!restart().has_reply());
        assert_eq!(describe().as_bytes(), [0x0A, 0xC0, 0, 0]);
        assert_eq!(erase(1, 0x2000).unwrap().as_bytes(), [0x0A, 0xC1, 1, 0, 0, 0x20, 0, 0, 0, 0, 0, 0]);
        assert_eq!(
            check(0, 0x1000, 0x100).unwrap().as_bytes(),
            [0x0A, 0xC3, 0, 0, 0, 0x10, 0, 0, 0, 1, 0, 0]
        );
        assert_eq!(
            commit(2, 3, 0x40, 0x1122_3344).unwrap().as_bytes(),
            [0x0A, 0xC4, 2, 3, 0x40, 0, 0, 0, 0x44, 0x33, 0x22, 0x11]
        );
        let program = program(0, 0x1100, &[1, 2, 3, 4]).unwrap();
        assert_eq!(program.as_bytes(), [0x0A, 0xC2, 0, 0, 0, 0x11, 0, 0, 4, 0, 0, 0, 1, 2, 3, 4]);
        assert_eq!(program.code(), PROGRAM);
    }

    #[test]
    fn a_whole_page_fits_the_longest_command() {
        let page = [0xAB; 256];
        assert_eq!(program(0, 0x1000, &page).unwrap().as_bytes().len(), MAX_COMMAND_BYTES);
    }

    #[test]
    fn commands_that_cannot_work_are_not_built() {
        assert_eq!(program(0, 0x1000, &[]), Err(BuildError::ProgramSize));
        assert_eq!(program(0, 0x1000, &[0; 260]), Err(BuildError::ProgramSize));
        assert_eq!(program(0, 0x10C0, &[0; 68]), Err(BuildError::ProgramSize), "crosses a page");
        assert_eq!(program(0, 0x1001, &[0; 4]), Err(BuildError::Unaligned));
        assert_eq!(program(0, 0x1000, &[0; 3]), Err(BuildError::Unaligned));
        assert_eq!(erase(0, 0x1002), Err(BuildError::Unaligned));
        assert_eq!(check(0, 0x1000, 3), Err(BuildError::Unaligned));
        assert_eq!(commit(1, 0, 5, 0), Err(BuildError::Unaligned));
    }

    #[test]
    fn replies_are_read_into_their_results() {
        let mut raw = reply(DESCRIBE, 1, 0);
        raw[4..9].copy_from_slice(&[1, 4, 1, 2, 3]);
        raw[12..16].copy_from_slice(&0x1234u32.to_le_bytes());
        raw[16..20].copy_from_slice(&0xDEAD_BEEFu32.to_le_bytes());
        let description = parse_describe(&raw).unwrap();
        assert_eq!(description.protocol, 1);
        assert_eq!(description.waiting, Wait::NoRecord);
        let record = description.record.unwrap();
        assert_eq!((record.kind, record.flags, record.length, record.crc), (2, 3, 0x1234, 0xDEAD_BEEF));
        assert!(record.fpga_whole());

        raw[6] = 0;
        assert_eq!(parse_describe(&raw).unwrap().record, None);

        let mut raw = reply(CHECK, 1, 0);
        raw[4..8].copy_from_slice(&0xCBF4_3926u32.to_le_bytes());
        assert_eq!(parse_check(&raw), Ok(0xCBF4_3926));
        assert_eq!(parse_done(ERASE, &reply(ERASE, 1, 0)), Ok(()));
    }

    #[test]
    fn the_version_reply_tells_our_bootloader_from_others() {
        let mut raw = reply(VERSION, 1, 0x62);
        raw[9] = 2;
        let ours = parse_version(&raw).unwrap();
        assert!(ours.is_ours() && ours.stays());
        // FNIRSI's application: `0a 81 01 61 01 01 01 00 01`.
        let vendor =
            parse_version(&[0x0A, 0x81, 1, 0x61, 1, 1, 1, 0, 1, 0, 0, 0, 0, 0, 0, 0].repeat(4)).unwrap();
        assert!(!vendor.is_ours() && !vendor.stays());
    }

    #[test]
    fn refusals_and_bad_replies_are_told_apart() {
        assert_eq!(parse_done(COMMIT, &reply(COMMIT, 0, 3)), Err(ReplyError::Refused(Refusal::Mismatch)));
        assert_eq!(parse_done(COMMIT, &reply(COMMIT, 0, 1)), Err(ReplyError::Refused(Refusal::Malformed)));
        assert_eq!(parse_done(COMMIT, &reply(COMMIT, 0, 2)), Err(ReplyError::Refused(Refusal::Flash)));
        assert_eq!(parse_done(COMMIT, &reply(COMMIT, 0, 9)), Err(ReplyError::Refused(Refusal::Other(9))));
        assert_eq!(
            parse_done(COMMIT, &reply(ERASE, 1, 0)),
            Err(ReplyError::WrongCommand { expected: COMMIT, got: ERASE })
        );
        assert_eq!(parse_done(COMMIT, &[0x0A, 0xC4, 1]), Err(ReplyError::NotAReply));
        let mut raw = reply(COMMIT, 1, 0);
        raw[0] = 0;
        assert_eq!(parse_done(COMMIT, &raw), Err(ReplyError::NotAReply));
        assert_eq!(parse_version(&[0; 64]), Err(ReplyError::NotAReply));
    }

    #[test]
    fn every_reason_has_a_sentence() {
        for byte in 0..8 {
            assert!(!Refusal::from_byte(byte).reason().is_empty());
            assert!(!Wait::from_byte(byte).reason().is_empty());
        }
        assert_eq!(Wait::from_byte(6), Wait::FpgaNotWhole);
    }
}
