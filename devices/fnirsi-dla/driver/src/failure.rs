//! The record our firmware keeps of a failure of its USB 3 link (#300): read it, also from an
//! analyser that answers no command, and say in words what it shows. The bench tool `dla_fw`
//! (`usb3 failure`) uses it; the format is in [`crate::failure_wire`].

use std::fmt;
use std::fmt::Write as _;
use std::time::Duration;

use logica_device::{ControlRequest, Transport};

use crate::boot::Link;
use crate::failure_wire::{self as wire, Reason, Record, Side, Step, Stream, Unreadable, microseconds};
use crate::ours::{Firmware, FirmwareError};
use crate::ours_wire::{CAN_RECORD_FAILURE, TICKS_PER_MS, link_flag_name};

/// Why there is no record to show.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FailureError {
    Firmware(FirmwareError),
    /// The firmware is from before the record.
    KeepsNone,
    Unreadable(Unreadable),
}

impl fmt::Display for FailureError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Firmware(error) => write!(f, "{error}"),
            Self::KeepsNone => f.write_str(
                "This firmware keeps no record of a failure: it is older than that. Nothing was asked of it.",
            ),
            Self::Unreadable(Unreadable::Layout(layout)) => write!(
                f,
                "The firmware's record has layout {layout}, and this program reads layout {}: use the program of the firmware's version.",
                wire::FORMAT
            ),
            Self::Unreadable(Unreadable::Damaged) => f.write_str(
                "The record does not match its checksum. If it is from before a restart, the memory did not keep it whole.",
            ),
            Self::Unreadable(Unreadable::Short | Unreadable::NotARecord) => {
                f.write_str("The analyser answered with something that is not a record.")
            }
        }
    }
}

impl std::error::Error for FailureError {}

impl<E: Into<FirmwareError>> From<E> for FailureError {
    fn from(error: E) -> Self {
        Self::Firmware(error.into())
    }
}

/// Whether the firmware kept a record, or what one of now says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Which {
    Held,
    Now,
}

const ANSWER_WITHIN: Duration = Duration::from_secs(1);

/// Asks for the record over endpoint 0, which works on USB 3 and can work while the command
/// endpoints are dead. Not for beside a stream, which it can break, and when endpoint 0 is silent
/// too, after a reset over USB, which the record outlasts. `None` when the firmware holds none. A firmware from before the record, and any on
/// USB 2, refuses the request, which is an error of the transport.
pub fn over_endpoint0(transport: &mut impl Transport, which: Which) -> Result<Option<Record>, FailureError> {
    let (value, bytes) = match which {
        Which::Held => (wire::HELD, wire::RECORD_BYTES),
        Which::Now => (wire::NOW, wire::HEAD_BYTES),
    };
    let request = ControlRequest { request_type: wire::TO_HOST, request: wire::REQUEST, value, index: 0 };
    let answer = transport.control_in(request, bytes, ANSWER_WITHIN)?;
    match which {
        Which::Held => wire::parse(&answer),
        Which::Now => wire::parse_now(&answer).map(Some),
    }
    .map_err(FailureError::Unreadable)
}

impl<L: Link> Firmware<L> {
    /// Whether the firmware keeps a record of a failure ([`CAN_RECORD_FAILURE`]).
    pub fn records_failure(&self) -> bool {
        self.description().more_capabilities & CAN_RECORD_FAILURE != 0
    }

    fn failure_command(&mut self, command: &[u8]) -> Result<wire::Piece, FailureError> {
        if !self.records_failure() {
            return Err(FailureError::KeepsNone);
        }
        Ok(self.exchange(command, wire::parse_piece)?)
    }

    /// Reads the record with commands, on either link. It is read once more when it changed
    /// meanwhile.
    pub fn failure(&mut self) -> Result<Option<Record>, FailureError> {
        let mut read = self.failure_once()?;
        if read == Err(Unreadable::Damaged) {
            read = self.failure_once()?;
        }
        read.map_err(FailureError::Unreadable)
    }

    fn failure_once(&mut self) -> Result<Result<Option<Record>, Unreadable>, FailureError> {
        let mut bytes = Vec::with_capacity(wire::RECORD_BYTES + wire::PIECE_BYTES);
        while bytes.len() < wire::RECORD_BYTES {
            let offset = u16::try_from(bytes.len()).unwrap_or(u16::MAX);
            let piece = self.failure_command(&wire::read(offset))?;
            if piece.offset != offset {
                return Err(FirmwareError::BadReply { command: wire::FAILURE }.into());
            }
            if !piece.is_held {
                return Ok(Ok(None));
            }
            bytes.extend(piece.bytes);
        }
        Ok(wire::parse(&bytes))
    }

    /// Has the firmware forget its record, so that the next failure makes one.
    pub fn forget_failure(&mut self) -> Result<(), FailureError> {
        self.failure_command(&wire::forget()).map(drop)
    }

    /// The behaviours that are on ([`wire::BEHAVIOURS`]).
    pub fn behaviours(&mut self) -> Result<u8, FailureError> {
        Ok(self.failure_command(&wire::read(0))?.behaviours)
    }

    /// Switches exactly these behaviours on, until the firmware starts again. Returns those that
    /// are on. The firmware refuses it while a relay runs.
    pub fn set_behaviours(&mut self, behaviours: u8) -> Result<u8, FailureError> {
        Ok(self.failure_command(&wire::behave(behaviours))?.behaviours)
    }
}

/// The names of these behaviours.
pub fn behaviour_names(behaviours: u8) -> String {
    let on = wire::BEHAVIOURS.iter().filter(|(bit, ..)| behaviours & bit != 0);
    let names: Vec<&str> = on.map(|&(_, name, _)| name).collect();
    if names.is_empty() { "as usual".to_string() } else { names.join(", ") }
}

/// The behaviours a command line names: `usual` for none, or names of [`wire::BEHAVIOURS`].
pub fn behaviours_named(names: &[&str]) -> Result<u8, String> {
    if names == ["usual"] {
        return Ok(0);
    }
    let all = names.iter().try_fold(0, |all, name| {
        let found = wire::BEHAVIOURS.iter().find(|(_, known, _)| known == name);
        found.map(|(bit, ..)| all | bit).ok_or_else(|| {
            let known: Vec<&str> = wire::BEHAVIOURS.iter().map(|&(_, known, _)| known).collect();
            format!(
                "{name} is not a behaviour. There are {}; usual switches all of them off.",
                known.join(", ")
            )
        })
    })?;
    let both = wire::ANNOUNCES_4 | wire::ANNOUNCES_5;
    if all & both == both {
        return Err("announces-4 and announces-5 exclude each other: one burst is announced.".to_string());
    }
    Ok(all)
}

/// Says in words what a record holds: why it was made, what the firmware believed and what the
/// block said of each endpoint, the counts, and the last steps.
pub fn explain(record: &Record) -> String {
    let mut text = String::new();
    let mut line = |words: String| {
        // writing to a string does not fail
        let _ = writeln!(text, "{words}");
    };
    line(why(record));
    #[allow(clippy::cast_precision_loss)]
    let seconds = f64::from(record.ms) / 1000.0;
    line(format!(
        "{} {seconds:.3} s after the firmware started. Its loop had turned {} times, the longest turn took {}.",
        if record.reason == Reason::Now { "Asked" } else { "Made" },
        record.loops,
        span(record.longest_ticks)
    ));
    line(format!("Behaviour: {}.", behaviour_names(record.behaviours)));
    if record.reason != Reason::Restarted {
        // a record of a restart is made after it, and says nothing of the endpoints
        line(stream(record.stream.as_ref(), record.registers.stream_ctrl));
        line(side("Command", &record.command, record.registers.command_ctrl));
        line(side("Reply", &record.reply, record.registers.reply_ctrl));
        line(event(record.registers.usb_status));
    }
    line(format!(
        "Commands taken: {}. Replies the computer took: {}. Bursts it was told of again: {}; it went on by itself after {} of the records made of that.",
        record.commands, record.replies_taken, record.told_again, record.recovered
    ));
    line(format!(
        "Events that met another, that never came, that were held for a second report: {}, {}, {} on the stream; {}, {}, {} on the command endpoints.",
        record.crossed.stream,
        record.lost.stream,
        record.held.stream,
        record.crossed.commands,
        record.lost.commands,
        record.held.commands
    ));
    if record.reason != Reason::Restarted {
        let r = &record.registers;
        line(format!(
            "Registers: USB_STATUS {:#010x}, USB_CONTROL {:#010x}, LINK_STATUS {:#010x}, LINK_CTRL {:#010x}, LINK_INT_FLAG {:#010x}, UEP_CFG {:#010x}, LINK_ERR_CNT {:#010x}, stream {:#010x}, command {:#010x}, reply {:#010x}, endpoint 0 {:#010x} and {:#010x}.",
            r.usb_status,
            r.usb_control,
            r.link_status,
            r.link_ctrl,
            r.link_flags,
            r.uep_cfg,
            r.link_err_count,
            r.stream_ctrl,
            r.command_ctrl,
            r.reply_ctrl,
            r.control_rx,
            r.control_tx
        ));
    }
    if record.reason != Reason::Now {
        line(if record.steps.is_empty() {
            "No steps were noted before it.".into()
        } else {
            "The last steps, counted back from it:".into()
        });
        for one in &record.steps {
            line(format!("  {}", step(one)));
        }
    }
    text
}

fn why(record: &Record) -> String {
    let mut words = match record.reason {
        Reason::Now => "The state of the USB 3 link now.".to_string(),
        Reason::HostStopped => {
            "The computer stopped a stream. Every program does that when it has enough, so this alone is no failure."
                .into()
        }
        Reason::LinkReset => format!("The link was reset with no stream running: {}.", flags(record.detail)),
        Reason::ToldAgain => {
            "The computer took nothing of a burst for 5 ms, and the firmware told it of the burst again.".into()
        }
        Reason::ReplyLeft => "The computer did not take a reply for 10 ms while a stream ran.".into(),
        Reason::CommandUnarmed => {
            "The firmware left the command endpoint without a buffer for 10 ms: the computer can send nothing."
                .into()
        }
        Reason::HaltCleared => format!(
            "The computer started endpoint 0x{:02x} again, which it does after a transfer there failed.",
            record.detail
        ),
        Reason::LinkLost => format!("The link went away under a stream: {}.", flags(record.detail)),
        Reason::Restarted => {
            let trap = record.steps.last().and_then(|step| Some((step.detail, step.trap()?)));
            restarted(record.detail) + &trap.map_or(String::new(), |(cause, at)| format!(" {}", trapped(cause, at)))
        }
        Reason::Silent => format!(
            "Something waited for the computer, and nothing was heard from it on any endpoint for {} ms.",
            record.detail
        ),
        Reason::Other(reason) => {
            format!("The firmware gives the reason {reason}, which this program does not know.")
        }
    };
    for (flag, said) in [
        (wire::GIVEN_UP, " Two seconds later the firmware gave the stream up."),
        (wire::STOPPED, " Then the stream was stopped before the burst was taken."),
        (
            wire::BLOCK_RESTARTED,
            " Nothing more was heard from the computer on any endpoint, and the firmware started its USB 3 side again by itself.",
        ),
        (wire::CONFIRMED, " What the computer did next says that a transfer had failed."),
        (wire::SURVIVED, " The record is from before the chip's last start."),
    ] {
        if record.flags & flag != 0 {
            words += said;
        }
    }
    words
}

/// The record of a restart: where the loop was, and the line of a panic.
fn restarted(detail: u32) -> String {
    let [low, high, line_low, line_high] = detail.to_le_bytes();
    let (place, at) = (u16::from_le_bytes([low, high]), u16::from_le_bytes([line_low, line_high]));
    let place = match place {
        wire::PLACE_START => "it was starting".to_string(),
        wire::PLACE_USB3 => "it served USB 3".into(),
        wire::PLACE_USB2 => "it served USB 2".into(),
        wire::PLACE_FOLLOW => "it was telling the design something, or asking it".into(),
        wire::PLACE_BETWEEN => "it changed from one USB link to the other".into(),
        wire::PLACE_PANIC => format!("it had stopped with a panic in line {at} of one of its files"),
        place if place & 0xFF00 == wire::PLACE_COMMAND => {
            format!("it was handling the command {:#04x}", place & 0xFF)
        }
        place => format!("it was at a place this program does not know ({place})"),
    };
    format!(
        "The chip started again without the firmware having asked for it, by the watchdog or a short loss of the supply. Before that {place}."
    )
}

/// An exception of the processor, by the numbers of the RISC-V specification.
fn trapped(cause: u8, at: u32) -> String {
    let name = match cause {
        0 => "a jump to an address that is not even",
        1 => "code read from where there is none",
        2 => "an instruction it does not know",
        3 => "a breakpoint",
        4 => "a read from an address that is not aligned",
        5 => "a read from where there is nothing",
        6 => "a write to an address that is not aligned",
        7 => "a write to where there is nothing",
        _ => "one this program has no name for",
    };
    format!("The processor had stopped on an exception at {at:#010x}: {name} (cause {cause}).")
}

fn flags(bits: u32) -> String {
    let names: Vec<&str> = (0..32u8)
        .filter(|bit| bits & 1 << bit != 0)
        .map(link_flag_name)
        .filter(|name| !name.is_empty())
        .collect();
    if names.is_empty() { "no flag says why".into() } else { names.join(", ") }
}

/// What the block does when the computer asks an endpoint, by its control register.
fn answers(control: u32) -> &'static str {
    match control >> 26 & 3 {
        0 => "the block turns the computer away",
        1 => "the block has a buffer for it",
        2 => "the block says it is halted",
        _ => "the block's setting is one nothing names",
    }
}

fn moved(control: u32, armed: u8) -> u32 {
    (control >> 21).wrapping_sub(armed.into()) & 0x1F
}

fn stream(stream: Option<&Stream>, control: u32) -> String {
    let Some(stream) = stream else { return format!("Stream: none ran; {}.", answers(control)) };
    let mut words = format!(
        "Stream: {}, burst {} of {} packets",
        if stream.relay { "the FPGA's frames" } else { "the firmware's test pattern" },
        stream.number,
        stream.packets
    );
    if stream.waiting == 0 {
        words += &format!(". None was armed: {} frames from the FPGA waited", stream.frames);
    } else {
        let went = moved(control, stream.sequence);
        words += &format!(
            ", {} not gone as the firmware saw it, armed or told of {} before. ",
            stream.waiting,
            span(stream.armed_ticks)
        );
        words += &if went == 0 {
            format!("The block says the same: the computer did not come for them, and {}", answers(control))
        } else if went == u32::from(stream.waiting) {
            "The block says they have all gone: their event was lost or held, and the firmware did not know"
                .into()
        } else if went < u32::from(stream.waiting) {
            format!(
                "The block says {went} of them went: the computer stopped in the middle, or it was on its way"
            )
        } else {
            format!("The block's sequence number is {went} on, which fits no burst: the two do not agree")
        };
    }
    if stream.repeats {
        words += ". An event from before was still expected";
    }
    words += &format!(
        ". Until then the computer stopped {} bursts early, {} frames came with a fault, and {} times none was ready.",
        stream.stops, stream.trouble, stream.starved
    );
    words
}

fn side(name: &str, side: &Side, control: u32) -> String {
    let mut words = match side.armed {
        None => format!("{name} endpoint: not armed, and {}", answers(control)),
        Some(armed) if moved(control, armed) == 0 => {
            format!("{name} endpoint: armed, nothing has gone, and {}", answers(control))
        }
        Some(_) => format!(
            "{name} endpoint: armed as the firmware saw it, but the block says its packet has gone: the event was lost or held"
        ),
    };
    if side.later {
        words += ". Its event waited for the end of a burst";
    }
    if side.repeats {
        words += ". An event from before was still expected";
    }
    if !side.counts {
        words += ". Its sequence number had not been seen to move yet";
    }
    words + "."
}

/// What `USB_STATUS` named.
fn event(status: u32) -> String {
    if status & 1 == 0 {
        return "No event was waiting.".into();
    }
    let endpoint = match (status >> 8 & 7, status >> 12 & 1) {
        (0, _) => "endpoint 0's",
        (1, 1) => "the stream's",
        (2, 0) => "the command's",
        (2, 1) => "the reply's",
        _ => "one of an endpoint that is not used",
    };
    format!("An event was waiting: {endpoint}.")
}

fn span(ticks: u32) -> String {
    if ticks < TICKS_PER_MS {
        format!("{:.1} µs", microseconds(ticks))
    } else {
        format!("{:.1} ms", microseconds(ticks) / 1000.0)
    }
}

fn step(step: &Step) -> String {
    let detail = step.detail;
    let endpoint = |detail: u8| match detail {
        1 => "the stream's",
        2 => "the command's",
        _ => "the reply's",
    };
    let what = match step.kind {
        wire::STEP_COMMAND => format!("command {detail:#04x} came"),
        wire::STEP_ANSWERED => format!("its reply was armed (sequence {detail})"),
        wire::STEP_REPLY_TAKEN => format!("the computer took a reply (sequence {detail})"),
        wire::STEP_HELD => format!("{} event was held for a second report", endpoint(detail)),
        wire::STEP_LOST => format!("{} event had not come and was made up for", endpoint(detail)),
        wire::STEP_TOLD_AGAIN => format!("the computer was told again of {detail} packets that wait"),
        wire::STEP_STREAM_STARTED => format!("a stream began, in bursts of {detail}"),
        wire::STEP_STREAM_ENDED => match detail {
            0x75 => "the stream ended, all of it taken".into(),
            0x7A => "the stream was ended before all of it was taken".into(),
            _ => "the stream was given up, and its endpoint halted".into(),
        },
        wire::STEP_HALT_CLEARED => format!("the computer started endpoint 0x{detail:02x} again"),
        wire::STEP_CONFIGURED => format!("the computer set configuration {detail}"),
        wire::STEP_LINK => link_flag_name(detail).into(),
        wire::STEP_PAUSE => "minutes went by; the times above are not known".into(),
        wire::STEP_LATER => format!("{} event was kept for the end of the burst", endpoint(detail)),
        wire::STEP_TRAP => "the processor stopped on an exception".into(),
        kind => format!("a step this program does not know ({kind}, {detail})"),
    };
    let before = step.before_ticks.map_or("long before".to_string(), |ticks| format!("-{}", span(ticks)));
    let burst = step.armed_ticks.filter(|_| step.trap().is_none()).map_or(String::new(), |ticks| {
        let more = if ticks == u16::MAX - 1 { "over " } else { "" };
        format!(", {more}{} into burst {}", span(ticks.into()), step.burst)
    });
    format!("{before:>12}  {what}{burst}")
}

#[cfg(test)]
mod tests;
