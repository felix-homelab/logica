//! What our firmware keeps of a failure of its USB 3 link (#300): the wire format of the record,
//! of the requests that read it, and of the behaviours of the firmware that the bench compares.
//! `firmware/application/src/failure.rs` makes the record and says when.
//!
//! It is read in two ways. On USB 3, the vendor request [`REQUEST`] on endpoint 0 gives the whole
//! record at once, also while the command endpoints are dead. On either link, the command
//! [`FAILURE`] gives it in pieces of [`PIECE_BYTES`]. Neither is for beside a stream: any transfer
//! there can break it (bench, 2026-12-25).

use crate::boot::{MARK, REPLY_BYTES};
use crate::ours::{Error, Refused, TICKS_PER_US, body};

/// `0xDD`: read or forget the record, or switch behaviours.
pub const FAILURE: u8 = 0xDD;
/// How much of the record one reply holds.
pub const PIECE_BYTES: usize = REPLY_BYTES - 8;

/// The vendor request on endpoint 0, to the host and for the device (`bmRequestType` [`TO_HOST`]):
/// value [`HELD`] gives the record, [`RECORD_BYTES`] long and all zero without one; value [`NOW`]
/// the head of one made at that moment, [`HEAD_BYTES`] long. It changes nothing.
pub const REQUEST: u8 = 0x4C;
pub const TO_HOST: u8 = 0xC0;
pub const HELD: u16 = 0;
pub const NOW: u16 = 1;

pub const RECORD_BYTES: usize = 512;
pub const HEAD_BYTES: usize = 128;
const HEAD_WORDS: usize = HEAD_BYTES / 4;
const STEP_WORDS: usize = 3;
const RECORD_MARK: u32 = u32::from_le_bytes(*b"LGFR");
/// The layout this code reads.
pub const FORMAT: u8 = 1;

/// The behaviours, as bits. None is on after a start of the firmware.
pub const NO_SEARCH: u8 = 0x01;
pub const BETWEEN_BURSTS: u8 = 0x02;
pub const SPACED_READY: u8 = 0x04;
pub const HELD_LOOKS_AGAIN: u8 = 0x08;
pub const RESTARTS_SILENT: u8 = 0x10;
pub const QUICK_RELAY: u8 = 0x20;
pub const ANNOUNCES_4: u8 = 0x40;
pub const ANNOUNCES_5: u8 = 0x80;
/// Their names for a command line, and what each does.
pub const BEHAVIOURS: [(u8, &str, &str); 8] = [
    (
        NO_SEARCH,
        "no-search",
        "an event that never came is not looked for; one that came and was held still is",
    ),
    (
        BETWEEN_BURSTS,
        "between-bursts",
        "a request on endpoint 0, a command and a taken reply are handled once no burst of a stream is out, after 1 ms at the latest",
    ),
    (SPACED_READY, "spaced-ready", "at least 2 µs pass between two \"ready\"s to the computer"),
    (
        HELD_LOOKS_AGAIN,
        "held-looks-again",
        "an event of the command's or the reply's endpoint that is held counts after all if the block has no buffer left there; if it has, the computer is told again",
    ),
    (
        RESTARTS_SILENT,
        "restarts-silent",
        "the firmware starts its USB 3 side again when something waits for the computer and nothing was heard for 1 s",
    ),
    (
        QUICK_RELAY,
        "quick-relay",
        "a relay with frames in reserve looks only at its burst when that is about to end, with the next one worked out before",
    ),
    (
        ANNOUNCES_4,
        "announces-4",
        "the stream's endpoint is announced with bursts of 4 packets and not 16, from the next start of USB 3 on",
    ),
    (ANNOUNCES_5, "announces-5", "the same with bursts of 5; not together with announces-4"),
];

/// Reads the record from byte `offset` on.
pub fn read(offset: u16) -> [u8; 6] {
    let [low, high] = offset.to_le_bytes();
    [MARK, FAILURE, 0, 0, low, high]
}

/// Forgets the record, its steps and its counts. The behaviours stay.
pub fn forget() -> [u8; 3] {
    [MARK, FAILURE, 1]
}

/// Switches exactly these behaviours on.
pub fn behave(behaviours: u8) -> [u8; 4] {
    [MARK, FAILURE, 2, behaviours]
}

/// The reply to `0xDD`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Piece {
    pub is_held: bool,
    pub offset: u16,
    pub behaviours: u8,
    pub bytes: [u8; PIECE_BYTES],
}

pub fn parse_piece(raw: &[u8]) -> Result<Piece, Error> {
    let reply = body(FAILURE, raw)?;
    if reply[2] != 1 {
        // a firmware from before it does not know the command and gives no reason
        return Err(Error::Refused(if reply[3] == 1 {
            Refused::Malformed
        } else {
            Refused::Other(reply[3])
        }));
    }
    let mut bytes = [0; PIECE_BYTES];
    bytes.copy_from_slice(&reply[8..]);
    Ok(Piece {
        is_held: reply[3] != 0,
        offset: u16::from_le_bytes([reply[4], reply[5]]),
        behaviours: reply[6],
        bytes,
    })
}

/// Why the record was made.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    Now,
    HostStopped,
    LinkReset,
    ToldAgain,
    ReplyLeft,
    CommandUnarmed,
    HaltCleared,
    LinkLost,
    Restarted,
    Silent,
    /// One this version does not know.
    Other(u8),
}

/// The record's flags.
pub const CONFIRMED: u8 = 0x01;
pub const GIVEN_UP: u8 = 0x02;
pub const SURVIVED: u8 = 0x04;
pub const STOPPED: u8 = 0x08;
pub const BLOCK_RESTARTED: u8 = 0x10;

/// Where the loop was, in the detail of a record of a restart; [`PLACE_COMMAND`] has the command
/// byte below it.
pub const PLACE_START: u16 = 0;
pub const PLACE_USB3: u16 = 1;
pub const PLACE_USB2: u16 = 2;
pub const PLACE_FOLLOW: u16 = 3;
pub const PLACE_BETWEEN: u16 = 4;
pub const PLACE_PANIC: u16 = 6;
pub const PLACE_COMMAND: u16 = 0x100;

/// The block's registers at that moment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Registers {
    pub usb_status: u32,
    pub usb_control: u32,
    pub link_status: u32,
    pub link_ctrl: u32,
    pub link_flags: u32,
    pub uep_cfg: u32,
    pub link_err_count: u32,
    pub stream_ctrl: u32,
    pub command_ctrl: u32,
    pub reply_ctrl: u32,
    pub control_rx: u32,
    pub control_tx: u32,
}

/// The stream, as the firmware believed it to be.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stream {
    /// The next burst's number, its packets that had not gone (0: none was armed) and the sequence
    /// number the first of them has.
    pub number: u32,
    pub waiting: u8,
    pub sequence: u8,
    pub packets: u8,
    /// Of the FPGA's frames, and not of the firmware's own test pattern.
    pub relay: bool,
    pub repeats: bool,
    pub armed_ticks: u32,
    pub frames: u16,
    pub starved: u16,
    pub trouble: u16,
    pub stops: u16,
}

/// The command's or the reply's endpoint, as the firmware believed it to be.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Side {
    /// The sequence number it was armed with, if it was.
    pub armed: Option<u8>,
    pub repeats: bool,
    pub counts: bool,
    pub later: bool,
}

/// One of the last steps before the record.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Step {
    /// Ticks from it to the record; `None` when it was too long before for the timer.
    pub before_ticks: Option<u32>,
    pub kind: u8,
    pub detail: u8,
    /// The low 16 bits of the stream's burst it met, and the ticks since that was armed: `None`
    /// when none was, and 65,534 for as many or more.
    pub burst: u16,
    pub armed_ticks: Option<u16>,
    /// The low bytes of the stream's counts of events that met and that were lost.
    pub crossed: u8,
    pub lost: u8,
}

impl Step {
    /// Where the processor stopped, for [`STEP_TRAP`], whose detail is the cause: `mepc` is where
    /// the burst is in the others.
    pub fn trap(&self) -> Option<u32> {
        let high = u32::from(self.armed_ticks.unwrap_or(u16::MAX));
        (self.kind == STEP_TRAP).then_some(high << 16 | u32::from(self.burst))
    }
}

/// The kinds of steps.
pub const STEP_COMMAND: u8 = 1;
pub const STEP_ANSWERED: u8 = 2;
pub const STEP_REPLY_TAKEN: u8 = 3;
pub const STEP_HELD: u8 = 4;
pub const STEP_LOST: u8 = 5;
pub const STEP_TOLD_AGAIN: u8 = 6;
pub const STEP_STREAM_STARTED: u8 = 7;
pub const STEP_STREAM_ENDED: u8 = 8;
pub const STEP_HALT_CLEARED: u8 = 9;
pub const STEP_CONFIGURED: u8 = 10;
pub const STEP_LINK: u8 = 11;
pub const STEP_PAUSE: u8 = 12;
pub const STEP_LATER: u8 = 13;
/// The processor stopped on an exception; [`Step::trap`] has its address.
pub const STEP_TRAP: u8 = 14;

/// Counts of the stream's endpoint, and of the command's and the reply's together.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Counts {
    pub stream: u16,
    pub commands: u16,
}

/// A record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Record {
    pub reason: Reason,
    pub flags: u8,
    pub behaviours: u8,
    /// Milliseconds from the firmware's start to the record.
    pub ms: u32,
    pub detail: u32,
    /// The turns of the firmware's loop, and the longest time one took in ticks.
    pub loops: u32,
    pub longest_ticks: u32,
    pub registers: Registers,
    pub stream: Option<Stream>,
    pub command: Side,
    pub reply: Side,
    pub commands: u32,
    pub replies_taken: u32,
    /// Events that met another; that were lost; that were held for a second report.
    pub crossed: Counts,
    pub lost: Counts,
    pub held: Counts,
    /// Bursts the host was told of again, and records let go because it went on after all.
    pub told_again: u16,
    pub recovered: u16,
    /// The last steps, oldest first. None in the state of now.
    pub steps: Vec<Step>,
}

/// Why a record cannot be read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unreadable {
    Short,
    NotARecord,
    Damaged,
    /// Of a layout this version does not know.
    Layout(u8),
}

fn checksum(words: &[u32]) -> u32 {
    let counted = words.iter().enumerate().filter(|&(at, _)| at != HEAD_WORDS - 1);
    counted.fold(0x4C47, |sum: u32, (_, &word)| sum.rotate_left(5) ^ word)
}

/// Reads a whole record; `None` when the firmware holds none.
pub fn parse(bytes: &[u8]) -> Result<Option<Record>, Unreadable> {
    let words = words(bytes.get(..RECORD_BYTES).ok_or(Unreadable::Short)?);
    if words[0] == 0 {
        return Ok(None);
    }
    let mut record = head(&words)?;
    if checksum(&words) != words[HEAD_WORDS - 1] {
        return Err(Unreadable::Damaged);
    }
    let steps = words[HEAD_WORDS..].as_chunks::<STEP_WORDS>().0.iter();
    record.steps = steps.filter(|[.., what]| *what != 0).map(|step| read_step(*step)).collect();
    Ok(Some(record))
}

/// Reads the state of now.
pub fn parse_now(bytes: &[u8]) -> Result<Record, Unreadable> {
    head(&words(bytes.get(..HEAD_BYTES).ok_or(Unreadable::Short)?))
}

fn words(bytes: &[u8]) -> Vec<u32> {
    bytes.as_chunks::<4>().0.iter().map(|four| u32::from_le_bytes(*four)).collect()
}

fn read_step([before, met, what]: [u32; STEP_WORDS]) -> Step {
    let [kind, detail, crossed, lost] = what.to_le_bytes();
    let [low, high, armed_low, armed_high] = met.to_le_bytes();
    let armed = u16::from_le_bytes([armed_low, armed_high]);
    Step {
        before_ticks: (before != u32::MAX).then_some(before),
        kind,
        detail,
        burst: u16::from_le_bytes([low, high]),
        armed_ticks: (armed != u16::MAX).then_some(armed),
        crossed,
        lost,
    }
}

fn head(words: &[u32]) -> Result<Record, Unreadable> {
    if words[0] != RECORD_MARK {
        return Err(Unreadable::NotARecord);
    }
    let [format, reason, flags, behaviours] = words[1].to_le_bytes();
    if format != FORMAT {
        return Err(Unreadable::Layout(format));
    }
    let pair = |at: usize| {
        let [a, b, c, d] = words[at].to_le_bytes();
        (u16::from_le_bytes([a, b]), u16::from_le_bytes([c, d]))
    };
    let counts = |at: usize| Counts { stream: pair(at).0, commands: pair(at).1 };
    let side = |bits: u16| {
        let [armed, more] = bits.to_le_bytes();
        Side {
            armed: (armed != 0xFF).then_some(armed),
            repeats: more & 1 != 0,
            counts: more & 2 != 0,
            later: more & 4 != 0,
        }
    };
    let [waiting, sequence, packets, bits] = words[19].to_le_bytes();
    let (frames, starved) = pair(21);
    let (trouble, stops) = pair(22);
    let stream = Stream {
        number: words[18],
        waiting,
        sequence,
        packets,
        relay: bits & 2 != 0,
        repeats: bits & 4 != 0,
        armed_ticks: words[20],
        frames,
        starved,
        trouble,
        stops,
    };
    let (command, reply) = pair(23);
    let (told_again, recovered) = pair(29);
    Ok(Record {
        reason: match reason {
            0 => Reason::Now,
            1 => Reason::HostStopped,
            2 => Reason::LinkReset,
            3 => Reason::ToldAgain,
            4 => Reason::ReplyLeft,
            5 => Reason::CommandUnarmed,
            6 => Reason::HaltCleared,
            7 => Reason::LinkLost,
            8 => Reason::Restarted,
            9 => Reason::Silent,
            other => Reason::Other(other),
        },
        flags,
        behaviours,
        ms: words[2],
        detail: words[3],
        loops: words[4],
        longest_ticks: words[5],
        registers: Registers {
            usb_status: words[6],
            usb_control: words[7],
            link_status: words[8],
            link_ctrl: words[9],
            link_flags: words[10],
            uep_cfg: words[11],
            link_err_count: words[12],
            stream_ctrl: words[13],
            command_ctrl: words[14],
            reply_ctrl: words[15],
            control_rx: words[16],
            control_tx: words[17],
        },
        stream: (bits & 1 != 0).then_some(stream),
        command: side(command),
        reply: side(reply),
        commands: words[24],
        replies_taken: words[25],
        crossed: counts(26),
        lost: counts(27),
        held: counts(28),
        told_again,
        recovered,
        steps: Vec::new(),
    })
}

/// Ticks of the firmware's timer in microseconds.
pub fn microseconds(ticks: u32) -> f64 {
    f64::from(ticks) / f64::from(TICKS_PER_US)
}
