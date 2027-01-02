//! The host side of our own MCU firmware (`firmware/application`): say what it is, switch the
//! FPGA's supply, read the MCU's ports, set single lines to the FPGA, talk to the flash on the
//! FPGA's bus and listen there, load an FPGA image without writing the flash, try the USB 3 link,
//! send frames to a design and ask it for its report, have the design's blocks relayed, and go
//! back to the bootloader. The firmware samples nothing itself: a capture design in the FPGA
//! does, and the capture (`capture.rs`) goes through here.
//!
//! The wire format is in [`crate::ours_wire`] (the protocol crate's `ours` module). This talks
//! through the same [`Link`] as the bootloader's client, so the tests run it against the
//! firmware's own command code. The bench tool `examples/dla_fw.rs` uses it directly, and the
//! adapter uses it to list such an analyser. None of it is an engine command or reachable
//! through MCP.
//!
//! It has run against the firmware on a DLA-32 Plus since 2026-12-14; what ran there of what was
//! added since is in `firmware/application/README.md`. The trigger table and a start with settings
//! ran there on 2026-12-23: captures with a trigger through the driver of `main` at `16b1c2c`,
//! changed locally (not committed) to ask the design for its report twice, with the fast design's
//! release pattern build 228 and the firmware of #227 (`gateware/fast/README.md`, "The release
//! build on a device"). The driver of `main` at `2f89fa1` ran there on 2026-12-24 with firmware
//! 0.1.0 and builds 245 and 246, which have the fixes of the faults of 2026-12-23
//! (#274, #275, #276, #277, #282, #285): the faults were not seen again, but the stop is not proven
//! gone (`firmware/application/README.md`, "Installed on 2026-12-24: what ran"). No output has
//! been switched on there, and the lanes in use have not been checked on their own.

use std::cell::Cell;
use std::fmt;
use std::time::{Duration, SystemTime};

use logica_device::DeviceError;

use crate::boot::{Beside, KeepAlive, Link, Stream};
use crate::boot_wire;
use crate::design::{Report, ReportError};
use crate::ours_wire::{
    self as wire, Description, Flash, Heard, HspiBurst, HspiFrames, HspiRegisters, HspiSent, Loaded, Mode,
    Port, Ports, Refused, Supply, Usb3Registers, Usb3Trial,
};

/// Why an operation stopped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FirmwareError {
    /// The USB link failed.
    Link(DeviceError),
    /// The command got no reply in time.
    NoReply { command: u8 },
    /// The reply was not a reply to this command.
    BadReply { command: u8 },
    /// The device is not a firmware of ours that this code can talk to.
    NotOurs(String),
    /// The firmware refused the command.
    Refused { command: u8, refused: Refused },
    /// A frame to the FPGA was not taken within 10 ms: the design loaded takes no settings.
    NotTaken,
}

fn name(command: u8) -> &'static str {
    match command {
        boot_wire::VERSION => "the version request (0x81)",
        wire::DESCRIBE => "the description request (0xD0)",
        wire::ENTER_BOOTLOADER => "the restart into the bootloader (0xD1)",
        wire::FPGA_SUPPLY => "the FPGA supply command (0xD2)",
        wire::READ_PORTS => "the port readout (0xD3)",
        wire::SET_LINE => "the line command (0xD4)",
        wire::FLASH => "the flash command (0xD5)",
        wire::LISTEN => "the listening command (0xD6)",
        wire::LOAD => "the FPGA load (0xD7)",
        wire::READ_USB3 => "the USB 3 register readout (0xD8)",
        wire::TRY_USB3 => "the USB 3 link trial (0xD9)",
        wire::READ_USB3_TRIAL => "the request for what the USB 3 link trial saw (0xDA)",
        wire::STREAM_TEST => "the stream test (0xDB)",
        wire::HSPI => "the command for the link to the FPGA (0xDC)",
        crate::failure_wire::FAILURE => "the command for the record of a failure (0xDD)",
        _ => "a command",
    }
}

impl fmt::Display for FirmwareError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Link(error) => write!(f, "{error}"),
            Self::NoReply { command } => write!(
                f,
                "The analyser did not answer {} in time. It may have restarted, or it does not run Logica's firmware.",
                name(*command)
            ),
            Self::BadReply { command } => {
                write!(f, "The analyser answered {} with something that is not its reply.", name(*command))
            }
            Self::NotOurs(why) => write!(f, "{why}"),
            Self::Refused { command, refused } => {
                write!(f, "The firmware refused {}: {}.", name(*command), refused.reason())
            }
            Self::NotTaken => f.write_str(
                "The FPGA did not take the frame within 10 ms: the design loaded takes no settings. The firmware switched its HSPI block off and on again.",
            ),
        }
    }
}

impl std::error::Error for FirmwareError {}

impl From<DeviceError> for FirmwareError {
    fn from(error: DeviceError) -> Self {
        Self::Link(error)
    }
}

/// Switching the supply off and on again waits 200 ms in the firmware before it answers.
const ANSWER_WITHIN: Duration = Duration::from_secs(3);

/// How many bytes one read of a stream asks for: whole bursts of `burst` bytes, as many as
/// fit in `most`, or one burst only where that is faster ([`crate::boot::BURST_READS`]).
fn read_size(burst: usize, most: usize) -> usize {
    if crate::boot::BURST_READS { burst } else { burst * (most / burst).max(1) }
}
/// Listening takes the supply off for 200 ms and then listens for up to 4 s.
const HEARD_WITHIN: Duration = Duration::from_secs(8);

/// A load takes the supply off for 200 ms, then at most 3 s to fill and 8 s to load.
const LOADED_WITHIN: Duration = Duration::from_secs(14);
/// The image is sent in transfers of this size: whole packets, and small enough that one is
/// taken well within the link's time for a transfer even while the firmware holds the host back.
const IMAGE_CHUNK: usize = 16 * 512;

/// How often a relay that brings nothing is sent a command ([`Firmware::set_quiet_command`]): at
/// half the time after which the firmware takes the computer for gone. No oftener, as the stream
/// is not asked for meanwhile, and a design without a memory for what comes then drops it.
pub(crate) const SPEAK_EVERY: Duration = Duration::from_millis(wire::HOST_SILENT_MS as u64 / 2);

/// When a relay that is quiet at `now` was last spoken to for sure: [`SPEAK_EVERY`] before, or at
/// `heard` when that was later.
fn spoken_by(now: SystemTime, heard: SystemTime) -> SystemTime {
    now.checked_sub(SPEAK_EVERY).map_or(heard, |spoken| spoken.max(heard))
}

/// A firmware of ours that has been identified.
pub struct Firmware<L: Link> {
    link: L,
    description: Description,
    /// The relay's arming time to ask for ([`Self::set_relay_arming`]); 0 asks for nothing.
    arm_tenths: u8,
    /// Whether a quiet relay is sent a command ([`Self::set_quiet_command`]).
    speaks_when_quiet: bool,
    /// What tells the time. The wall clock, because it goes on while the computer sleeps:
    /// `Instant` does not on macOS and Linux. A clock that was set back counts as silence too,
    /// which only costs a question.
    clock: Box<dyn Fn() -> SystemTime + Send>,
    /// When a command last went through.
    heard: SystemTime,
    /// Whether two commands that went through were further apart than the firmware waits.
    lapsed: bool,
    /// How long this program took nothing of the last stream just before it ended
    /// ([`Self::held_up`]).
    held_up: Option<Duration>,
    /// What was sent again, and what the design refused ([`crate::tally`]).
    pub(crate) counted: crate::tally::Counted,
}

/// A program that takes nothing of a stream for this long is held up: the firmware gives a burst
/// that is not taken up after this time.
pub(crate) const HELD_UP: Duration = Duration::from_secs(2);
/// A stream that ends within this time of it ended because of it: what the computer had read
/// before comes first, and a design that has gone silent is given 3 s.
const AFTER_IT: Duration = Duration::from_secs(5);

/// Words read past a report's own for the status that follows it (6 today).
const STATUS_ROOM: usize = 16;

/// How often a design is asked for an answer that belongs to what was just sent: firmware from
/// before the fix of #276 passes on an older one about every other time.
pub(crate) const DESIGN_ASKS: usize = 4;
/// How long a design is given to answer a describe frame, in milliseconds: a design that reports
/// itself answers at once, one from before the report never does.
pub const DESIGN_ANSWERS_WITHIN_MS: u8 = 20;

impl<L: Link> Firmware<L> {
    /// Whether the analyser has left the bus, so that nothing sent reaches it any more.
    pub fn gone(&mut self) -> bool {
        self.link.gone()
    }

    fn ask<T>(
        link: &mut L,
        command: &[u8],
        parse: impl FnOnce(&[u8]) -> Result<T, wire::Error>,
    ) -> Result<T, FirmwareError> {
        let code = command[1];
        link.send(command)?;
        let raw = link.receive(ANSWER_WITHIN)?.ok_or(FirmwareError::NoReply { command: code })?;
        parse(&raw).map_err(|error| match error {
            wire::Error::Refused(refused) => FirmwareError::Refused { command: code, refused },
            wire::Error::Reply(_) => FirmwareError::BadReply { command: code },
        })
    }

    /// A command that must go through: [`Self::ask`], noting when it did.
    pub(crate) fn exchange<T>(
        &mut self,
        command: &[u8],
        parse: impl FnOnce(&[u8]) -> Result<T, wire::Error>,
    ) -> Result<T, FirmwareError> {
        let answer = Self::ask(&mut self.link, command, parse)?;
        self.note_heard();
        Ok(answer)
    }

    fn silent_since_heard(&self) -> bool {
        let limit = Duration::from_millis(wire::HOST_SILENT_MS.into());
        (self.clock)().duration_since(self.heard).map_or(true, |quiet| quiet > limit)
    }

    fn note_heard(&mut self) {
        self.lapsed |= self.silent_since_heard();
        self.heard = (self.clock)();
    }

    /// Whether the firmware has, at some time since [`Self::silence_seen`], heard nothing for
    /// longer than it waits ([`wire::HOST_SILENT_MS`]), as while the computer slept: it has
    /// then switched the design's outputs off.
    pub(crate) fn was_silent(&self) -> bool {
        self.lapsed || self.silent_since_heard()
    }

    /// What followed from a silence has been seen to.
    pub(crate) fn silence_seen(&mut self) {
        self.lapsed = false;
    }

    #[cfg(test)]
    pub(crate) fn set_clock(&mut self, clock: impl Fn() -> SystemTime + Send + 'static) {
        self.heard = clock();
        self.clock = Box::new(clock);
    }

    /// Finds out whether `link` leads to a firmware of ours: `0x81` must answer with byte 9
    /// equal to 3, and `0xD0` with protocol version 1. Only then is a `Firmware` made.
    pub fn identify(mut link: L) -> Result<Self, FirmwareError> {
        link.send(boot_wire::version().as_bytes())?;
        let raw =
            link.receive(ANSWER_WITHIN)?.ok_or(FirmwareError::NoReply { command: boot_wire::VERSION })?;
        if !wire::is_ours(&raw) {
            return Err(FirmwareError::NotOurs(
                "The analyser answered the version request, but not as Logica's firmware (byte 9 is not 3): it runs FNIRSI's firmware or waits in a bootloader.".to_string(),
            ));
        }
        let description = Self::ask(&mut link, &wire::describe(), wire::parse_describe)?;
        if description.protocol != wire::PROTOCOL_VERSION {
            return Err(FirmwareError::NotOurs(format!(
                "The firmware speaks protocol version {}; this program speaks {}.",
                description.protocol,
                wire::PROTOCOL_VERSION
            )));
        }
        Ok(Self {
            link,
            description,
            arm_tenths: 0,
            speaks_when_quiet: false,
            clock: Box::new(SystemTime::now),
            heard: SystemTime::now(),
            lapsed: false,
            held_up: None,
            counted: crate::tally::Counted::default(),
        })
    }

    /// What the firmware said about itself when it was identified.
    pub fn description(&self) -> &Description {
        &self.description
    }

    /// Whether the firmware's relay runs until it is stopped ([`wire::CAN_RELAY_UNTIL_STOPPED`]).
    /// The firmware before it, also 0.2.0, relays at most 2^32 - 1 packets in one command.
    pub fn relays_until_stopped(&self) -> bool {
        self.description.more_capabilities & wire::CAN_RELAY_UNTIL_STOPPED != 0
    }

    /// Whether the firmware asks the design for its report ([`wire::CAN_ASK_DESIGN`]). The
    /// firmware before it, also 0.2.0, is not asked, and the analyser keeps the fixed
    /// capabilities.
    pub fn asks_design(&self) -> bool {
        self.description.more_capabilities & wire::CAN_ASK_DESIGN != 0
    }

    /// Whether the relay has its short path and takes an arming time
    /// ([`wire::CAN_RELAY_SHORT_PATH`]).
    pub fn relays_on_short_path(&self) -> bool {
        self.description.more_capabilities & wire::CAN_RELAY_SHORT_PATH != 0
    }

    /// Whether the firmware switches the design's outputs off when the host goes away
    /// ([`wire::CAN_GUARD_OUTPUTS`]).
    pub fn guards_outputs(&self) -> bool {
        self.description.more_capabilities & wire::CAN_GUARD_OUTPUTS != 0
    }

    /// Whether the firmware sends the design an outputs frame while a relay runs
    /// ([`wire::CAN_SET_OUTPUTS_RELAYING`]).
    pub fn sets_outputs_relaying(&self) -> bool {
        self.description.more_capabilities & wire::CAN_SET_OUTPUTS_RELAYING != 0
    }

    /// For the relays that follow: whether one that brings nothing for [`SPEAK_EVERY`] is sent a
    /// command the firmware refuses while it relays (`0xD3`), so that it knows the computer is
    /// there. The stream's reads are taken back while it is on its way (#300). Without it, 5 s of quiet after an outputs frame end the relay
    /// ([`wire::HOST_SILENT_MS`]); `0xD0` would end it too.
    pub fn set_quiet_command(&mut self, speak: bool) {
        self.speaks_when_quiet = speak;
    }

    /// The least time from a burst's end to the relay's next arming, in tenths of a microsecond,
    /// for the relays that follow (0: the firmware's own, 0.3 µs). For the bench's sweep. False,
    /// and nothing changes, on firmware without the short path.
    pub fn set_relay_arming(&mut self, tenths: u8) -> bool {
        if !self.relays_on_short_path() {
            return false;
        }
        self.arm_tenths = tenths;
        true
    }

    /// Sends a capture design a trigger table ([`logica_fnirsi_dla_protocol::settings`]), its
    /// words as [`TriggerTable::words`](logica_fnirsi_dla_protocol::settings::TriggerTable::words)
    /// makes them.
    pub fn fpga_trigger_table(&mut self, words: &[u32]) -> Result<HspiSent, FirmwareError> {
        self.fpga_frame(logica_fnirsi_dla_protocol::settings::TRIGGER_TABLE, words)
    }

    /// Sends a capture design an outputs frame, its words as
    /// [`Outputs::words`](logica_fnirsi_dla_protocol::settings::Outputs::words) makes them. Only
    /// [`crate::outputs`] does, for a person who confirmed it in the app.
    pub(crate) fn fpga_outputs(&mut self, words: &[u32]) -> Result<HspiSent, FirmwareError> {
        self.fpga_frame(logica_fnirsi_dla_protocol::settings::OUTPUTS_FRAME, words)
    }

    /// Sends a capture design a start of 12 words, as [`logica_fnirsi_dla_protocol::settings::start`]
    /// makes it: with the settings words 10 and 11.
    pub fn fpga_start_settings(&mut self, words: &[u32]) -> Result<HspiSent, FirmwareError> {
        self.fpga_frame(crate::fpga_wire::START, words)
    }

    /// `0xDC` with 10: has the firmware send the design a describe frame and gives the words of
    /// the frame that answered within `within_ms` milliseconds, as far as a report's own count
    /// says they go (at most
    /// [`logica_fnirsi_dla_protocol::design::MOST_WORDS`]). `None` when the firmware cannot ask
    /// ([`Self::asks_design`]), when the design sent nothing (every design from before the
    /// report) or when it takes no settings. The HSPI block must be on with
    /// [`wire::HSPI_CFG_TOGGLE`].
    pub fn ask_design(&mut self, within_ms: u8) -> Result<Option<Vec<u32>>, FirmwareError> {
        use logica_fnirsi_dla_protocol::design;
        if !self.asks_design() {
            return Ok(None);
        }
        let asked = self.exchange(&wire::hspi_ask(within_ms), wire::parse_hspi_ask)?;
        if asked.asked != wire::Asked::Answered {
            return Ok(None);
        }
        let mut bytes = asked.head.to_vec();
        // a report says how many words it has; anything else is passed on as it came
        let [head, count, ..] = *bytes.as_chunks::<4>().0 else { unreachable!("56 bytes") };
        let words = if u32::from_le_bytes(head) >> 16 == design::MARK {
            (usize::try_from(u32::from_le_bytes(count)).unwrap_or(usize::MAX).saturating_add(3))
                .min(design::MOST_WORDS)
                // and the status words that follow the checksum, when the design sends them
                + STATUS_ROOM
        } else {
            0
        };
        if 4 * words > bytes.len() {
            let more = u16::try_from(4 * words - bytes.len()).unwrap_or(u16::MAX);
            bytes.extend(self.hspi_buffer(asked.buffer, wire::HSPI_PIECE_BYTES, more)?);
        }
        Ok(Some(bytes.as_chunks::<4>().0.iter().map(|word| u32::from_le_bytes(*word)).collect()))
    }

    /// Asks the loaded design for its report ([`Self::ask_design`]), with the HSPI block
    /// switched on for it and off afterwards: `None` when the firmware cannot ask or the design
    /// does not answer, an error in words when it answers with something that is not a report
    /// this version of Logica reads.
    ///
    /// Firmware from before the fix of #276 often passes on an answer from before (an earlier
    /// report, or a block of a capture) instead of the one to the frame just sent (#241), and the
    /// describe frame carries nothing that an answer gives back. So the design is asked up to
    /// [`DESIGN_ASKS`] times, and a report is taken when two answers in a row are the same
    /// (or, failing that, the last one that read). Each ask is bounded: at most 10 ms for the
    /// describe frame to go and [`DESIGN_ANSWERS_WITHIN_MS`] for the answer.
    pub fn design_report(&mut self) -> Result<Option<Result<Report, ReportError>>, FirmwareError> {
        if !self.asks_design() {
            return Ok(None);
        }
        self.hspi_start(wire::HSPI_CFG_TOGGLE, wire::HSPI_AUX_PLAIN)?;
        let answer = self.settled_report();
        let stopped = self.hspi_stop();
        let answer = answer?;
        stopped?;
        Ok(answer)
    }

    /// [`Self::design_report`] with the HSPI block already on.
    fn settled_report(&mut self) -> Result<Option<Result<Report, ReportError>>, FirmwareError> {
        let (mut read, mut unread) = (None, None);
        for _ in 0..DESIGN_ASKS {
            let Some(words) = self.ask_design(DESIGN_ANSWERS_WITHIN_MS)? else {
                continue;
            };
            match Report::decode(&words) {
                Ok(report) if read.as_ref() == Some(&report) => return Ok(Some(Ok(report))),
                Ok(report) => read = Some(report),
                Err(newer @ ReportError::Newer { .. }) => return Ok(Some(Err(newer))),
                Err(error) => unread = Some(error),
            }
        }
        Ok(read.map(Ok).or_else(|| unread.map(Err)))
    }

    /// `0xD0`: asks again, for what may have changed (the FPGA's supply).
    pub fn describe(&mut self) -> Result<Description, FirmwareError> {
        self.description = self.exchange(&wire::describe(), wire::parse_describe)?;
        Ok(self.description)
    }

    /// `0xD2`: switches the FPGA's supply; says whether it is on afterwards.
    pub fn fpga_supply(&mut self, supply: Supply) -> Result<bool, FirmwareError> {
        self.exchange(&wire::fpga_supply(supply), wire::parse_fpga_supply)
    }

    /// `0xD3`: the levels at the MCU's pins and which of them it drives.
    pub fn ports(&mut self) -> Result<Ports, FirmwareError> {
        self.exchange(&wire::read_ports(), wire::parse_ports)
    }

    /// `0xD8`: registers of the MCU's USB 3 block as they read.
    pub fn usb3_registers(&mut self) -> Result<Usb3Registers, FirmwareError> {
        self.exchange(&wire::read_usb3(), wire::parse_usb3)
    }

    /// `0xD9`: the firmware leaves USB 2, tries the USB 3 link for `tenths` tenths of a
    /// second and comes back on USB 2. This link is gone after the reply: the analyser has to
    /// be opened anew, and [`Firmware::usb3_trial`] then says what the link reported.
    /// `mode` is the wire's: 0 tries the link, 1 to 3 only take the device off USB 2.
    pub fn try_usb3(mut self, tenths: u8, mode: u8) -> Result<(), FirmwareError> {
        self.exchange(&wire::try_usb3(tenths, mode), wire::parse_try_usb3)
    }

    /// `0xD9`, mode 7: a survey of the USB 3 link's starts (the wire's `survey_usb3`). As
    /// with a try, this link is gone after the reply.
    pub fn survey_usb3(mut self, starts: u8, on: u8, off: u8, link_cfg: u16) -> Result<(), FirmwareError> {
        self.exchange(&wire::survey_usb3(starts, on, off, link_cfg), wire::parse_try_usb3)
    }

    /// `0xDB`: has the firmware send a test pattern on its stream endpoint, `bursts` bursts
    /// of `packets` packets, and reads it. `take` gets the bytes as they come, in pieces that
    /// are whole bursts. On USB 3 only.
    pub fn stream_test(
        &mut self,
        packets: u8,
        bursts: u32,
        take: &mut dyn FnMut(&[u8]),
    ) -> Result<(), FirmwareError> {
        self.stream(&wire::stream_test(packets, bursts), packets, bursts, take)
    }

    /// `0xDB`, relaying: has the firmware pass the frames that come from the FPGA on to its
    /// stream endpoint, `bursts` bursts of `packets` packets of one payload each, and reads
    /// them. On USB 3 only, with the HSPI block on with [`wire::HSPI_CFG_TOGGLE`].
    ///
    /// `per_second` is the fewest packets a second the design is sure to send: the reads are
    /// made small enough to fill within half a second of that, as each must fill within the
    /// time a reply is waited for. A capture design sends a block at least every 1.3 ms, or
    /// with every sample when they come slower (gateware/stream).
    pub fn stream_relay(
        &mut self,
        packets: u8,
        bursts: u32,
        per_second: u32,
        take: &mut dyn FnMut(&[u8]),
    ) -> Result<(), FirmwareError> {
        let burst = usize::from(packets) * wire::STREAM_PACKET;
        let half_second =
            usize::try_from(per_second / 2).unwrap_or(usize::MAX).saturating_mul(wire::STREAM_PACKET);
        let chunk = read_size(burst, half_second.min(1 << 20));
        Self::whole(self.stream_in(
            &wire::stream_relay(packets, bursts),
            packets,
            bursts,
            chunk,
            ANSWER_WITHIN,
            &mut (),
            &mut |piece| {
                take(piece);
                !piece.is_empty()
            },
        ))
    }

    /// A stream read to its end, or the error of one that stopped.
    fn whole(read: Result<bool, FirmwareError>) -> Result<(), FirmwareError> {
        match read? {
            true => Ok(()),
            false => Err(FirmwareError::Link(DeviceError::new(format!(
                "The stream stopped: nothing came for {} ms.",
                ANSWER_WITHIN.as_millis()
            )))),
        }
    }

    /// A relay as [`Self::stream_relay`] that `take` may end early by returning false: the
    /// reads still waiting are cancelled and the stream endpoint is started again, which
    /// ends the firmware's relay. When nothing came for `quiet`, `take` gets an empty piece
    /// (a design waiting for its trigger sends nothing). Returns whether every burst came.
    ///
    /// `bursts` of `None` asks for a relay without a count, which only `take` ends; firmware that
    /// cannot ([`Self::relays_until_stopped`]) refuses it.
    pub fn relay_until(
        &mut self,
        packets: u8,
        bursts: Option<u32>,
        per_second: u32,
        quiet: Duration,
        take: &mut dyn FnMut(&[u8]) -> bool,
    ) -> Result<bool, FirmwareError> {
        self.relay_beside(packets, bursts, per_second, quiet, &mut (), take)
    }

    /// The same, and what `beside` has is sent while the relay runs.
    pub fn relay_beside(
        &mut self,
        packets: u8,
        bursts: Option<u32>,
        per_second: u32,
        quiet: Duration,
        beside: &mut dyn Beside,
        take: &mut dyn FnMut(&[u8]) -> bool,
    ) -> Result<bool, FirmwareError> {
        let burst = usize::from(packets) * wire::STREAM_PACKET;
        let half_second =
            usize::try_from(per_second / 2).unwrap_or(usize::MAX).saturating_mul(wire::STREAM_PACKET);
        let chunk = read_size(burst, half_second.min(1 << 20));
        let bursts = bursts.unwrap_or(wire::RELAY_UNTIL_STOPPED);
        let command = if self.arm_tenths == 0 {
            wire::stream_relay(packets, bursts).to_vec()
        } else {
            wire::stream_relay_armed(packets, bursts, self.arm_tenths).to_vec()
        };
        self.stream_in(&command, packets, bursts, chunk, quiet, beside, take)
    }

    fn stream(
        &mut self,
        command: &[u8],
        packets: u8,
        bursts: u32,
        take: &mut dyn FnMut(&[u8]),
    ) -> Result<(), FirmwareError> {
        // about a megabyte at a time, in whole bursts
        let burst = usize::from(packets) * wire::STREAM_PACKET;
        let chunk = read_size(burst, 1 << 20);
        Self::whole(self.stream_in(command, packets, bursts, chunk, ANSWER_WITHIN, &mut (), &mut |piece| {
            take(piece);
            !piece.is_empty()
        }))
    }

    /// How long this program took nothing of the last stream, when that was for 2 s or more and
    /// just before the stream ended: it was stopped, or the computer slept. By the wall clock.
    pub fn held_up(&self) -> Option<Duration> {
        self.held_up
    }

    #[allow(clippy::too_many_arguments)]
    fn stream_in(
        &mut self,
        command: &[u8],
        packets: u8,
        bursts: u32,
        chunk: usize,
        quiet: Duration,
        beside: &mut dyn Beside,
        take: &mut dyn FnMut(&[u8]) -> bool,
    ) -> Result<bool, FirmwareError> {
        let code = command[1];
        let burst = usize::from(packets) * wire::STREAM_PACKET;
        // a relay without a count has no end but the one `take` gives it
        let total = if bursts == wire::RELAY_UNTIL_STOPPED {
            usize::MAX
        } else {
            burst.saturating_mul(usize::try_from(bursts).unwrap_or(usize::MAX))
        };
        let relay = command.get(1) == Some(&wire::STREAM_TEST);
        let stream = Stream {
            endpoint: wire::STREAM_ENDPOINT,
            total,
            chunk,
            timeout: quiet,
            when_quiet: (relay && self.speaks_when_quiet)
                .then(|| KeepAlive { command: wire::read_ports(), every: SPEAK_EVERY }),
        };
        // the reply is read with the stream's reads already waiting (`command_then_stream`)
        let (mut answered, mut refused) = (false, None);
        let speaks = stream.when_quiet.is_some();
        // when something last came from the stream, or was sent into it while it was quiet
        let (clock, mut heard, mut lapsed) = (&self.clock, self.heard, false);
        let limit = Duration::from_millis(wire::HOST_SILENT_MS.into());
        // when `take` was last called, from the firmware's reply on, and the last long wait for it
        let last = Cell::new(None);
        let held: Cell<Option<(Duration, SystemTime)>> = Cell::new(None);
        let looked = |now: SystemTime| {
            let gap = last.replace(Some(now)).and_then(|last| now.duration_since(last).ok());
            if let Some(gap) = gap.filter(|&gap| gap >= HELD_UP) {
                held.set(Some((gap, now)));
            }
        };
        let take = &mut |piece: &[u8]| {
            let now = clock();
            looked(now);
            if speaks || !piece.is_empty() {
                lapsed |= now.duration_since(heard).map_or(true, |quiet| quiet > limit);
                heard = if piece.is_empty() { spoken_by(now, heard) } else { now };
            }
            take(piece)
        };
        let read = self.link.command_then_stream(
            command,
            &mut |reply| {
                answered = true;
                last.set(Some(clock()));
                match wire::parse_stream_test(reply) {
                    Ok(_) => Ok(()),
                    Err(error) => {
                        refused = Some(match error {
                            wire::Error::Refused(refused) => {
                                FirmwareError::Refused { command: code, refused }
                            }
                            wire::Error::Reply(_) => FirmwareError::BadReply { command: code },
                        });
                        Err(DeviceError::new("The stream was refused."))
                    }
                }
            },
            stream,
            beside,
            take,
        );
        let ended = clock();
        if last.get().is_some() {
            looked(ended);
        }
        self.held_up = held
            .get()
            .filter(|(_, at)| ended.duration_since(*at).is_ok_and(|since| since <= AFTER_IT))
            .map(|(gap, _)| gap);
        (self.heard, self.lapsed) = (heard, self.lapsed || lapsed);
        if let Some(refused) = refused {
            return Err(refused);
        }
        match read {
            // only a reply that did not come is "no reply"; a link that failed says why
            Err(error) if !answered && error == crate::boot::no_answer() => {
                Err(FirmwareError::NoReply { command: code })
            }
            read => Ok(read?),
        }
    }

    /// `0xDA`: what the last try of the USB 3 link saw. Refused while none was made since
    /// the firmware started.
    pub fn usb3_trial(&mut self) -> Result<Usb3Trial, FirmwareError> {
        self.exchange(&wire::read_usb3_trial(), wire::parse_usb3_trial)
    }

    /// `0xD4`: sets one line to the FPGA. The firmware decides whether it may.
    pub fn set_line(&mut self, port: Port, pin: u8, mode: Mode) -> Result<(), FirmwareError> {
        self.exchange(&wire::set_line(port, pin, mode), wire::parse_set_line)
    }

    /// `0xDC`: the registers of the MCU's HSPI block, the link to the FPGA, as they read.
    pub fn hspi_registers(&mut self) -> Result<HspiRegisters, FirmwareError> {
        self.exchange(&wire::hspi_read(), wire::parse_hspi_registers)
    }

    /// `0xDC`: switches the HSPI block on to receive, with these values for its two
    /// configuration registers ([`wire::HSPI_CFG_PLAIN`], [`wire::HSPI_AUX_PLAIN`]). The MCU
    /// then drives its clock towards the FPGA. Refused while the FPGA has no supply.
    pub fn hspi_start(&mut self, cfg: u8, aux: u8) -> Result<HspiRegisters, FirmwareError> {
        self.exchange(&wire::hspi_start(cfg, aux), wire::parse_hspi_registers)
    }

    /// `0xDC`: switches the HSPI block off.
    pub fn hspi_stop(&mut self) -> Result<HspiRegisters, FirmwareError> {
        self.exchange(&wire::hspi_stop(), wire::parse_hspi_registers)
    }

    /// `0xDC`: gives the FPGA `frames` credits one after the other and checks the frame each
    /// brings, as the send design (`gateware/send`) makes them: `words` payload words each
    /// (0: the payload is not looked at). The firmware stops at the first frame that does
    /// not come within `within_ms` milliseconds. Refused while the block is off.
    pub fn hspi_frames(
        &mut self,
        frames: u8,
        words: u16,
        within_ms: u8,
    ) -> Result<HspiFrames, FirmwareError> {
        self.exchange(&wire::hspi_frames(frames, words, within_ms), wire::parse_hspi_frames)
    }

    /// `0xDC`: gives the FPGA `credits` credits at once and counts the frames that come back
    /// to back, until all came or none came for `within_ms` milliseconds. The payload is not
    /// looked at. Refused while the block is off.
    pub fn hspi_burst(&mut self, credits: u8, within_ms: u8) -> Result<HspiBurst, FirmwareError> {
        self.exchange(&wire::hspi_burst(credits, within_ms), wire::parse_hspi_burst)
    }

    /// `0xDC`: has the firmware send one frame to the FPGA with these free bits and 1 to
    /// [`wire::HSPI_SEND_BUFFER_WORDS`] payload words, and says what the block did: up to
    /// [`wire::HSPI_SEND_MOST`] words in one command, more put into the firmware's send
    /// buffer piece by piece first. Refused while the block is off, and refused here as
    /// malformed for another number of words.
    pub fn hspi_send(&mut self, user: u32, words: &[u32]) -> Result<HspiSent, FirmwareError> {
        let malformed = || FirmwareError::Refused { command: wire::HSPI, refused: Refused::Malformed };
        if words.len() <= wire::HSPI_SEND_MOST {
            let command = wire::hspi_send(user, words).ok_or_else(malformed)?;
            return self.exchange(&command, wire::parse_hspi_sent);
        }
        if words.len() > wire::HSPI_SEND_BUFFER_WORDS {
            return Err(malformed());
        }
        let count = u16::try_from(words.len()).map_err(|_| malformed())?;
        for (piece, part) in words.chunks(wire::HSPI_SEND_MOST).enumerate() {
            let at = u16::try_from(piece * wire::HSPI_SEND_MOST).map_err(|_| malformed())?;
            let command = wire::hspi_put(at, part).ok_or_else(malformed)?;
            self.exchange(&command, wire::parse_hspi_put)?;
        }
        self.exchange(&wire::hspi_send_put(user, count), wire::parse_hspi_sent)
    }

    /// Sends a capture design a start ([`crate::fpga_wire::START`]): `divide` clocks per sample
    /// (0 for the design's own) and its top's word. The HSPI block must be on; switching it on
    /// just before puts its frame number back to 0, as the start does the design's. An error
    /// when the design did not take the frame: one without settings never answers, and the
    /// firmware then switches the block off and on again.
    pub fn fpga_start(&mut self, divide: u32, top: u32) -> Result<HspiSent, FirmwareError> {
        self.fpga_frame(crate::fpga_wire::START, &crate::fpga_wire::start(divide, top))
    }

    /// Sends a capture design a start that waits for `trigger` (gateware/stream/rtl/sample_window.v):
    /// no block comes before it fires.
    pub fn fpga_start_triggered(
        &mut self,
        divide: u32,
        top: u32,
        trigger: crate::fpga_wire::Trigger,
    ) -> Result<HspiSent, FirmwareError> {
        self.fpga_frame(crate::fpga_wire::START, &crate::fpga_wire::start_triggered(divide, top, trigger))
    }

    /// Sends a capture design a start with a lane map ([`crate::fpga_wire::LaneMap`]): lane i
    /// reads input `map[i]`, and the trigger, if any, names lanes. A design that reported no
    /// lane selection is not sent this, and takes only the first inputs.
    pub fn fpga_start_mapped(
        &mut self,
        divide: u32,
        top: u32,
        trigger: Option<crate::fpga_wire::Trigger>,
        map: &crate::fpga_wire::LaneMap,
    ) -> Result<HspiSent, FirmwareError> {
        self.fpga_frame(crate::fpga_wire::START, &crate::fpga_wire::start_mapped(divide, top, trigger, map))
    }

    /// Sends the fast design (`gateware/fast`) its start: the threshold and the lane map, the
    /// PWM outputs off ([`crate::fpga_wire::start_fast`]).
    pub fn fpga_start_fast(
        &mut self,
        duty: u16,
        sign: bool,
        map: &crate::fpga_wire::LaneMap,
    ) -> Result<HspiSent, FirmwareError> {
        self.fpga_frame(crate::fpga_wire::START, &crate::fpga_wire::start_fast(duty, sign, map))
    }

    /// Starts the fast design's test pattern build with the pattern that changes every `period`
    /// samples ([`crate::fpga_wire::start_pattern`]); no output is switched on.
    pub fn fpga_start_pattern(&mut self, word: u32, period: u32) -> Result<HspiSent, FirmwareError> {
        self.fpga_frame(crate::fpga_wire::START, &crate::fpga_wire::start_pattern(word, period))
    }

    /// Sends a capture design a stop ([`crate::fpga_wire::STOP`]).
    pub fn fpga_stop(&mut self) -> Result<HspiSent, FirmwareError> {
        self.fpga_frame(crate::fpga_wire::STOP, &[0])
    }

    fn fpga_frame(&mut self, kind: u32, words: &[u32]) -> Result<HspiSent, FirmwareError> {
        let sent = self.hspi_send(kind, words)?;
        if !sent.done {
            return Err(FirmwareError::NotTaken);
        }
        Ok(sent)
    }

    /// `0xDC`: reads `bytes` bytes of receive buffer 0 or 1 from `offset`, in as many pieces
    /// as that takes. What the block wrote there last.
    pub fn hspi_buffer(&mut self, buffer: u8, offset: u16, bytes: u16) -> Result<Vec<u8>, FirmwareError> {
        let end = offset.saturating_add(bytes).min(wire::HSPI_BUFFER_BYTES);
        let mut read = Vec::with_capacity(usize::from(bytes));
        let mut at = offset;
        while at < end {
            // the last piece is moved back so that it ends with the buffer
            let from = at.min(wire::HSPI_BUFFER_BYTES - wire::HSPI_PIECE_BYTES);
            let (_, _, piece) = self.exchange(&wire::hspi_buffer(buffer, from), wire::parse_hspi_buffer)?;
            let skip = at - from;
            let take = (end - at).min(wire::HSPI_PIECE_BYTES - skip);
            read.extend_from_slice(&piece[usize::from(skip)..][..usize::from(take)]);
            at += take;
        }
        Ok(read)
    }

    /// `0xDC`: writes one register of the HSPI block, named by its offset. The firmware takes
    /// only those that cannot do harm, without their reserved bits, and only while the block
    /// is on. Gives the registers afterwards.
    pub fn hspi_write(&mut self, offset: u8, value: u32) -> Result<HspiRegisters, FirmwareError> {
        self.exchange(&wire::hspi_write(offset, value), wire::parse_hspi_registers)
    }

    /// `0xD5`: asks the flash U38 for its ID, or sends it to sleep or wakes it first. The
    /// firmware refuses while the FPGA has its supply. Gives the ID the flash answers with.
    pub fn flash(&mut self, what: Flash) -> Result<[u8; 3], FirmwareError> {
        self.exchange(&wire::flash(what), wire::parse_flash)
    }

    /// `0xD6`: switches the FPGA's supply off and on and says what crossed the flash's bus
    /// while the FPGA started.
    pub fn listen(&mut self) -> Result<Heard, FirmwareError> {
        let command = wire::listen();
        self.link.send(&command)?;
        let raw = self.link.receive(HEARD_WITHIN)?.ok_or(FirmwareError::NoReply { command: wire::LISTEN })?;
        wire::parse_listen(&raw).map_err(|_| FirmwareError::BadReply { command: wire::LISTEN })
    }

    /// `0xD7`: loads `image` into the FPGA without writing the flash. The firmware sends the
    /// flash to sleep and answers the FPGA in its place; the flash keeps its own image, which
    /// the FPGA loads again when its supply is next switched or the analyser is unplugged. `flags` are the wire's `LOAD_` flags.
    ///
    /// The result says what the firmware counted. A load the firmware ended early is a
    /// result, not an error: the firmware drops what is left of the image.
    pub fn load_fpga(&mut self, image: &[u8], flags: u8) -> Result<Loaded, FirmwareError> {
        let refused = FirmwareError::Refused { command: wire::LOAD, refused: Refused::Malformed };
        let bytes = u32::try_from(image.len()).map_err(|_| refused.clone())?;
        self.link.send(&wire::load(bytes, flags))?;
        // A refusal comes at once and nothing is sent after it.
        if let Some(raw) = self.link.receive(Duration::from_millis(50))? {
            return Self::loaded(&raw);
        }
        for chunk in image.chunks(IMAGE_CHUNK) {
            if self.link.send(chunk).is_err() {
                // the firmware has stopped taking the image: its reply says why
                break;
            }
        }
        let raw = self.link.receive(LOADED_WITHIN)?.ok_or(FirmwareError::NoReply { command: wire::LOAD })?;
        Self::loaded(&raw)
    }

    fn loaded(raw: &[u8]) -> Result<Loaded, FirmwareError> {
        wire::parse_load(raw).map_err(|error| match error {
            wire::Error::Refused(refused) => FirmwareError::Refused { command: wire::LOAD, refused },
            wire::Error::Reply(_) => FirmwareError::BadReply { command: wire::LOAD },
        })
    }

    /// `0xD1`: restarts into the bootloader, which then waits. There is no reply.
    pub fn enter_bootloader(mut self) -> Result<(), FirmwareError> {
        Ok(self.link.send(&wire::enter_bootloader())?)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    //! Against the firmware's own command code (`Commands::handle`) on a chip that only notes
    //! what was done to it, so that host and firmware are tested against each other.

    use logica_dla_bootloader::boot::STAY_MARK;
    use logica_dla_firmware::Hardware;
    use logica_dla_firmware::commands::{Commands, LINK_USB2, REPLY_BYTES};
    use logica_dla_firmware::hspi::{self, Config, Frame, Register, Registers};
    use logica_dla_firmware::identity::{MODEL_DLA16, MODEL_DLA32, VERSION};
    use logica_dla_firmware::lines::Setting;
    use logica_fnirsi_dla_protocol::design::{Status, TriggerState};
    use logica_fnirsi_dla_protocol::settings::TriggerTable;

    use super::*;

    pub(crate) mod design;

    #[test]
    fn a_read_asks_for_whole_bursts() {
        for packets in 1..=16 {
            let burst = packets * 1024;
            for most in [0, 1024, 4096, 350 * 1024, 1 << 20] {
                let size = super::read_size(burst, most);
                assert!(
                    size >= burst && size.is_multiple_of(burst),
                    "{packets} packets, at most {most}: {size}"
                );
                assert!(size == burst || size <= most, "{packets} packets, at most {most}: {size}");
                if crate::boot::BURST_READS {
                    assert_eq!(size, burst);
                }
            }
        }
    }

    #[derive(Default)]
    pub(crate) struct Chip {
        pub(crate) failures: logica_dla_firmware::failure::Recorder,
        reset_keep: u8,
        resets: u32,
        pub(crate) supply: Vec<bool>,
        lines: Vec<Setting>,
        asleep: bool,
        /// The HSPI block: what it was switched on with, the count of the next frame, the
        /// frame that does not come, the first receive buffer, and what was written.
        pub(crate) link: Option<Config>,
        count: u16,
        silent_at: Option<u16>,
        buffer: Vec<u8>,
        written: Vec<(Register, u32)>,
        /// The send buffer and the frames sent to the FPGA.
        put: Vec<u32>,
        pub(crate) sent: Vec<(u32, Vec<u32>)>,
        /// What the design answers a describe frame with; `None` plays a design from before
        /// the report, which sends nothing.
        pub(crate) report: Option<Vec<u32>>,
        /// The status a design with settings sends after its report, and what it makes of a
        /// trigger table: whether it takes it, and how many levels it says it reached at the stop.
        pub(crate) status: Option<Status>,
        pub(crate) takes_table: bool,
        pub(crate) reached: u8,
        /// Outputs frames the design refuses from now on, as for a damaged one.
        pub(crate) refuses_outputs: u8,
        /// An outputs frame does not go out at all.
        pub(crate) keeps_outputs: bool,
        /// Stops it takes until a capture that still runs ends; until then a table is refused.
        pub(crate) running: u8,
        /// Answers from before that the next describe frames get instead of the design's own,
        /// as the installed firmware passes them on; `None` in the queue is the design's own.
        pub(crate) old: std::collections::VecDeque<Option<Vec<u32>>>,
    }

    impl Hardware for Chip {
        fn failures(&mut self) -> &mut logica_dla_firmware::failure::Recorder {
            &mut self.failures
        }
        fn set_reset_keep(&mut self, value: u8) {
            self.reset_keep = value;
        }
        fn reset(&mut self) {
            self.resets += 1;
        }
        fn set_fpga_supply(&mut self, on: bool) {
            self.supply.push(on);
        }
        fn wait_ms(&mut self, _milliseconds: u32) {}
        fn read_ports(&mut self) -> [u32; 4] {
            [0x0004_0040, 0x00C0_0001, 0x0020_0E00, 0x01C0_0000]
        }
        fn read_usb3(&mut self) -> [u32; 8] {
            [0x1000, 0x1001, 0x1002, 0x1003, 0x1004, 0x1005, 0x1006, 0x1007]
        }
        fn set_line(&mut self, setting: Setting) {
            self.lines.push(setting);
        }
        fn flash_exchange(&mut self, out: &[u8], into: &mut [u8]) {
            match out {
                [0xB9] => self.asleep = true,
                [0xAB] => self.asleep = false,
                _ => into.fill(if self.asleep { 0xFF } else { 0x85 }),
            }
        }
        fn listen_while_fpga_starts(&mut self, heard: &mut logica_dla_firmware::bus::Heard) {
            self.supply.push(true);
            heard.selects = 1;
            heard.edges = 16;
            heard.first[..8].copy_from_slice(&[0, 0, 0, 0, 4, 0, 4, 4]);
            heard.first_count = 16;
        }
        fn hspi_start(&mut self, config: Config) {
            self.link = Some(config);
            self.buffer = vec![0xEE; usize::from(hspi::BUFFER_BYTES)];
        }
        fn hspi_stop(&mut self) {
            self.link = None;
        }
        fn hspi_registers(&mut self) -> Registers {
            Registers {
                cfg: self.link.map_or(0x82, |config| config.cfg),
                ctrl: if self.link.is_some() { 0x03 } else { 0x18 },
                aux: self.link.map_or(0, |config| config.aux),
                rx_addr: [0x2002_8000, 0x2002_9040],
                udf: [u32::from(self.count), 0],
                ..Registers::default()
            }
        }
        fn hspi_write(&mut self, register: Register, value: u32) {
            self.written.push((register, value));
        }
        /// The send design's next frame, into the first buffer; its number is always even
        /// here, so its count reads from the first user field.
        fn hspi_credit(&mut self, _within_ms: u32) -> Frame {
            if self.silent_at == Some(self.count) {
                return Frame::default();
            }
            if self.sent.last().is_some_and(|(user, _)| *user == crate::fpga_wire::DESCRIBE) {
                let answer = self.old.pop_front().flatten().or_else(|| {
                    let mut words = self.report.clone()?;
                    words.extend(self.status.map(|status| status.encode()).iter().flatten());
                    Some(words)
                });
                let Some(answer) = answer else {
                    return Frame::default();
                };
                for (at, word) in answer.iter().enumerate() {
                    self.buffer[4 * at..4 * at + 4].copy_from_slice(&word.to_le_bytes());
                }
                return Frame { arrived: true, flags: hspi::FLAG_RECEIVED, ..Frame::default() };
            }
            for index in 0..256 {
                let at = 4 * usize::from(index);
                self.buffer[at..at + 4].copy_from_slice(&hspi::word(self.count, index).to_le_bytes());
            }
            let frame = Frame {
                arrived: true,
                flags: hspi::FLAG_RECEIVED,
                udf: [u32::from(self.count), 0],
                rx_len: [5, 0],
                ticks: 900,
                ..Frame::default()
            };
            self.count += 1;
            frame
        }
        fn hspi_burst(&mut self, credits: u8, within_ms: u32) -> hspi::Burst {
            let mut burst = hspi::Burst::new(credits, 0);
            let mut ticks = 0;
            while !burst.full() {
                let frame = self.hspi_credit(within_ms);
                if !frame.arrived {
                    burst.gave_up(frame.flags, frame.status);
                    break;
                }
                ticks += frame.ticks;
                burst.frame(frame.flags, frame.status, 0, frame.udf, ticks);
            }
            burst
        }
        fn hspi_put(&mut self, at: u16, words: &[u32]) {
            self.put.resize(256, 0);
            self.put[usize::from(at)..usize::from(at) + words.len()].copy_from_slice(words);
        }
        fn hspi_send(&mut self, user: u32, words: u16) -> hspi::Sent {
            if self.keeps_outputs && user == logica_fnirsi_dla_protocol::settings::OUTPUTS_FRAME {
                return hspi::Sent::default();
            }
            self.put.resize(256, 0);
            self.sent.push((user, self.put[..usize::from(words)].to_vec()));
            if let Some(status) = &mut self.status {
                if user == logica_fnirsi_dla_protocol::settings::TRIGGER_TABLE {
                    if self.takes_table && self.running == 0 {
                        let table = TriggerTable::from_words(&self.put[..usize::from(words)]).unwrap();
                        status.trigger_table = table.nonce;
                    } else {
                        status.refused += 1;
                    }
                }
                if user == logica_fnirsi_dla_protocol::settings::OUTPUTS_FRAME {
                    if self.refuses_outputs > 0 {
                        self.refuses_outputs -= 1;
                        status.refused += 1;
                    } else {
                        let words = &self.put[..usize::from(words)];
                        let frame = logica_fnirsi_dla_protocol::settings::Outputs::from_words(words).unwrap();
                        status.outputs = frame.nonce;
                        status.outputs_on = (0..4).fold(0, |all, k| all | u8::from(frame.outputs[k].on) << k);
                    }
                }
                if user == crate::fpga_wire::STOP {
                    self.running = self.running.saturating_sub(1);
                }
                if user == crate::fpga_wire::START && words == 12 {
                    status.start = (self.put[11] >> 16) as u16;
                }
                if user == crate::fpga_wire::STOP {
                    (status.trigger, status.level) = (TriggerState::Waiting, self.reached);
                }
            }
            hspi::Sent { done: true, flags: hspi::FLAG_SENT, sc_after: 1, ticks: 60, ..hspi::Sent::default() }
        }
        fn hspi_buffer(&mut self, _buffer: u8, offset: u16, into: &mut [u8]) {
            let from = usize::from(offset);
            into.copy_from_slice(&self.buffer[from..from + into.len()]);
        }
    }

    /// The firmware's command code on a chip that notes what was done to it; also for the
    /// tests of `capture.rs`.
    pub(crate) struct Fake {
        pub(crate) chip: Chip,
        pub(crate) commands: Commands,
        reply: Option<Vec<u8>>,
        /// A load in progress: how long the image is, and what has arrived of it.
        loading: Option<(u32, Vec<u8>)>,
        /// The images that were loaded, as the chip would have passed them on.
        loaded: Vec<Vec<u8>>,
        /// Plays the firmware installed before the relay until stopped (also 0.2.0): its
        /// describe reply lacks the bit, and it refuses a relay of 0 bursts as malformed.
        pub(crate) older: bool,
        /// Plays the firmware installed since 2026-12-19 (also 0.2.0): it relays until stopped,
        /// but its describe reply lacks the bits for asking the design and the relay's short
        /// path, it refuses `0xDC` with 10 as malformed and reads no byte 8 of a relay.
        pub(crate) installed: bool,
        /// Plays firmware that does not switch the outputs off when the host goes.
        pub(crate) unguarded: bool,
        /// Plays firmware that passes an outputs frame on while it relays (#470), or does not.
        pub(crate) sets_relaying: bool,
        /// The streams the firmware was asked for, as it took them.
        pub(crate) streams: Vec<logica_dla_firmware::usb3::StreamTest>,
    }

    impl Fake {
        pub(crate) fn new(model: u8) -> Self {
            let mut fake = Self {
                chip: Chip::default(),
                commands: Commands::new(model, LINK_USB2),
                reply: None,
                loading: None,
                loaded: Vec::new(),
                older: false,
                installed: false,
                unguarded: false,
                sets_relaying: false,
                streams: Vec::new(),
            };
            fake.commands.start(&mut fake.chip);
            fake.chip.supply.clear();
            fake
        }
    }

    impl Link for &mut Fake {
        fn gone(&mut self) -> bool {
            false
        }

        fn send(&mut self, command: &[u8]) -> Result<(), DeviceError> {
            let mut reply = [0; REPLY_BYTES];
            // What the chip's part does (`firmware/application/src/ch569.rs`): the image
            // follows the command, and the reply is sent when it has all gone out.
            if let Some((bytes, mut image)) = self.loading.take() {
                image.extend_from_slice(command);
                if image.len() < bytes as usize {
                    self.loading = Some((bytes, image));
                    return Ok(());
                }
                let outcome = logica_dla_firmware::load::Outcome {
                    ended: logica_dla_firmware::load::ENDED_RELEASED,
                    received: bytes,
                    sent: bytes + 5,
                    ..Default::default()
                };
                self.commands.load_done(&outcome, &mut reply);
                self.loaded.push(image);
                self.reply = Some(reply.to_vec());
                return Ok(());
            }
            let older_refuses = self.older
                && command.len() >= 8
                && command[1] == wire::STREAM_TEST
                && command[4..8] == [0, 0, 0, 0];
            if older_refuses {
                let mut refused = vec![0; REPLY_BYTES];
                refused[..4].copy_from_slice(&[0x0A, wire::STREAM_TEST, 0, 1]);
                self.reply = Some(refused);
                return Ok(());
            }
            let before = self.older || self.installed;
            let unguarded = before || self.unguarded;
            if before && command.get(1..3) == Some(&[wire::HSPI, 10]) {
                let mut refused = vec![0; REPLY_BYTES];
                refused[..4].copy_from_slice(&[0x0A, wire::HSPI, 0, 1]);
                self.reply = Some(refused);
                return Ok(());
            }
            let command = if before && command.get(1) == Some(&wire::STREAM_TEST) {
                &command[..command.len().min(8)]
            } else {
                command
            };
            let deliver = self.commands.handle(&mut self.chip, command, &mut reply);
            if unguarded && command.get(1) == Some(&wire::DESCRIBE) {
                reply[12] &= !wire::CAN_GUARD_OUTPUTS;
            }
            if command.get(1) == Some(&wire::DESCRIBE) {
                reply[12] &= !wire::CAN_SET_OUTPUTS_RELAYING;
                reply[12] |= if self.sets_relaying { wire::CAN_SET_OUTPUTS_RELAYING } else { 0 };
            }
            if before && command.get(1) == Some(&wire::DESCRIBE) {
                reply[12] &= !(wire::CAN_ASK_DESIGN | wire::CAN_RELAY_SHORT_PATH | wire::CAN_RECORD_FAILURE);
            }
            if self.older && command.get(1) == Some(&wire::DESCRIBE) {
                reply[12] &= !wire::CAN_RELAY_UNTIL_STOPPED;
            }
            self.reply = deliver.then(|| reply.to_vec());
            if let Some(stream) = self.commands.take_stream() {
                self.streams.push(stream);
            }
            // the chip's part of a USB 3 trial: here a link that came up after 30 ms
            if self.commands.take_usb3_trial().is_some() {
                let mut trial = logica_dla_firmware::usb3::Trial::new();
                trial.ended = logica_dla_firmware::usb3::TRIED | logica_dla_firmware::usb3::LINK_READY;
                trial.note(20, 0);
                trial.note(0, 30);
                self.commands.usb3_tried(trial);
            }
            if let Some(request) = self.commands.take_load() {
                self.loading = Some((request.bytes, Vec::new()));
            }
            Ok(())
        }
        fn receive(&mut self, _timeout: Duration) -> Result<Option<Vec<u8>>, DeviceError> {
            Ok(self.reply.take())
        }
    }

    #[test]
    fn our_firmware_is_identified_and_says_what_it_is() {
        let mut fake = Fake::new(MODEL_DLA32);
        let firmware = Firmware::identify(&mut fake).unwrap();
        let description = firmware.description();
        assert_eq!(description.version, VERSION);
        assert_eq!(description.model_name(), Some(("FNIRSI DLA-32 Plus", 32)));
        assert_eq!(description.link, 2);
        assert_eq!(
            description.capabilities,
            wire::CAN_SWITCH_FPGA_SUPPLY
                | wire::CAN_SET_LINES
                | wire::CAN_TRY_FLASH_BUS
                | wire::CAN_LOAD_FPGA
                | wire::CAN_READ_USB3
                | wire::CAN_TRY_USB3
                | wire::CAN_HSPI
                | wire::CAN_RELAY
        );
        assert!(description.fpga_supply_on, "the firmware switches it on when it starts");

        let mut fake = Fake::new(MODEL_DLA16);
        assert_eq!(Firmware::identify(&mut fake).unwrap().description().model_name().unwrap().1, 16);
    }

    /// A link to something that answers `0x81` as given and nothing else.
    struct Other(Option<Vec<u8>>, Vec<Vec<u8>>);

    impl Link for &mut Other {
        fn gone(&mut self) -> bool {
            false
        }

        fn send(&mut self, command: &[u8]) -> Result<(), DeviceError> {
            self.1.push(command.to_vec());
            Ok(())
        }
        fn receive(&mut self, _timeout: Duration) -> Result<Option<Vec<u8>>, DeviceError> {
            Ok(self.0.take())
        }
    }

    #[test]
    fn what_is_not_our_firmware_is_asked_nothing_more() {
        // our bootloader's answer: byte 9 is 2
        let mut answer = vec![0; 64];
        answer[..4].copy_from_slice(&[0x0A, 0x81, 1, 0x62]);
        answer[9] = 2;
        let mut other = Other(Some(answer), Vec::new());
        assert!(matches!(Firmware::identify(&mut other), Err(FirmwareError::NotOurs(_))));
        assert_eq!(other.1, [vec![0x0A, 0x81, 0, 0]], "only the version request was sent");

        let mut silent = Other(None, Vec::new());
        assert!(matches!(
            Firmware::identify(&mut silent),
            Err(FirmwareError::NoReply { command: boot_wire::VERSION })
        ));
    }

    #[test]
    fn the_supply_is_switched_and_described() {
        let mut fake = Fake::new(MODEL_DLA32);
        let mut firmware = Firmware::identify(&mut fake).unwrap();
        assert_eq!(firmware.fpga_supply(Supply::Off), Ok(false));
        assert!(!firmware.describe().unwrap().fpga_supply_on);
        assert_eq!(firmware.fpga_supply(Supply::OffAndOn), Ok(true));
        assert_eq!(firmware.fpga_supply(Supply::On), Ok(true));
        assert_eq!(fake.chip.supply, [false, true]);
    }

    #[test]
    fn the_ports_are_read() {
        let mut fake = Fake::new(MODEL_DLA32);
        let mut firmware = Firmware::identify(&mut fake).unwrap();
        assert_eq!(
            firmware.ports(),
            Ok(Ports { levels: [0x0004_0040, 0x00C0_0001], driven: [0x0020_0E00, 0x01C0_0000] })
        );
    }

    #[test]
    fn the_link_is_switched_on_frames_are_counted_and_the_buffer_is_read() {
        let mut fake = Fake::new(MODEL_DLA32);
        let mut firmware = Firmware::identify(&mut fake).unwrap();
        assert!(firmware.description().capabilities & wire::CAN_HSPI != 0);
        assert!(!firmware.hspi_registers().unwrap().is_on());
        assert_eq!(
            firmware.hspi_frames(1, 0, 10),
            Err(FirmwareError::Refused { command: wire::HSPI, refused: Refused::HspiOff })
        );

        let registers = firmware.hspi_start(wire::HSPI_CFG_PLAIN, wire::HSPI_AUX_PLAIN).unwrap();
        assert!(registers.is_on());
        assert_eq!((registers.cfg, registers.aux), (0x0B, 0x21));
        assert_eq!(registers.rx_addr, [0x2002_8000, 0x2002_9040]);

        let frames = firmware.hspi_frames(12, wire::HSPI_SEND_WORDS, 10).unwrap();
        assert_eq!((frames.asked, frames.arrived, frames.good), (12, 12, 12));
        assert_eq!((frames.first_user, frames.last_user, frames.bad), (0, 11, None));
        assert_eq!((frames.slowest, frames.fastest, frames.rx_len), (900, 900, [5, 0]));
        assert!(!frames.timed_out);

        let burst = firmware.hspi_burst(100, 5).unwrap();
        assert_eq!((burst.asked, burst.arrived, burst.good), (100, 100, 100));
        assert_eq!((burst.first_user, burst.last_user), (12, 111));
        assert_eq!((burst.ticks, burst.longest_gap), (90_000, 900));
        assert!(!burst.timed_out);
        firmware.hspi_frames(1, wire::HSPI_SEND_WORDS, 10).unwrap();

        // the last frame's payload, read across the pieces' edges and up to the buffer's end
        let read = firmware.hspi_buffer(0, 52, 12).unwrap();
        assert_eq!(read, [13, 0, 112, 0, 14, 0, 112, 0, 15, 0, 112, 0], "words 13 to 15 of frame 112");
        let all = firmware.hspi_buffer(0, 0, wire::HSPI_BUFFER_BYTES).unwrap();
        assert_eq!(all.len(), 4112);
        assert_eq!(all[1020..1028], [255, 0, 112, 0, 0xEE, 0xEE, 0xEE, 0xEE], "the last word, then nothing");
        assert_eq!(firmware.hspi_buffer(0, 4100, 100).unwrap(), [0xEE; 12], "not past the end");

        assert!(firmware.hspi_write(0x2B, 0).unwrap().is_on());
        assert_eq!(
            firmware.hspi_write(0x02, 0x0F),
            Err(FirmwareError::Refused { command: wire::HSPI, refused: Refused::Malformed })
        );
        assert!(!firmware.hspi_stop().unwrap().is_on());
        let _ = firmware;
        assert_eq!(fake.chip.written, [(Register::RxSc, 0)]);
    }

    #[test]
    fn a_frame_that_does_not_come_is_a_result_and_the_supply_takes_the_link_down() {
        let mut fake = Fake::new(MODEL_DLA32);
        fake.chip.silent_at = Some(2);
        let mut firmware = Firmware::identify(&mut fake).unwrap();
        firmware.hspi_start(wire::HSPI_CFG_PLAIN, wire::HSPI_AUX_PLAIN).unwrap();
        let frames = firmware.hspi_frames(5, wire::HSPI_SEND_WORDS, 10).unwrap();
        assert_eq!((frames.asked, frames.arrived, frames.good), (5, 2, 2));
        assert!(frames.timed_out);
        let burst = firmware.hspi_burst(5, 10).unwrap();
        assert_eq!((burst.asked, burst.arrived), (5, 0));
        assert!(burst.timed_out);

        firmware.fpga_supply(Supply::OffAndOn).unwrap();
        assert!(!firmware.hspi_registers().unwrap().is_on());
        firmware.fpga_supply(Supply::Off).unwrap();
        assert_eq!(
            firmware.hspi_start(wire::HSPI_CFG_PLAIN, wire::HSPI_AUX_PLAIN),
            Err(FirmwareError::Refused { command: wire::HSPI, refused: Refused::FpgaSupplyOff })
        );
    }

    #[test]
    fn a_frame_goes_to_the_fpga_through_the_firmware() {
        let mut fake = Fake::new(MODEL_DLA32);
        let mut firmware = Firmware::identify(&mut fake).unwrap();
        let off = Err(FirmwareError::Refused { command: wire::HSPI, refused: Refused::HspiOff });
        assert_eq!(firmware.hspi_send(1, &[2]), off);
        firmware.hspi_start(wire::HSPI_CFG_PLAIN, wire::HSPI_AUX_PLAIN).unwrap();
        let sent = firmware.hspi_send(0x0300_0007, &[0xAABB_CCDD, 5]).unwrap();
        assert!(sent.done);
        assert_eq!((sent.flags, sent.sc_before, sent.sc_after, sent.ticks), (1, 0, 1, 60));
        let malformed = Err(FirmwareError::Refused { command: wire::HSPI, refused: Refused::Malformed });
        assert_eq!(firmware.hspi_send(0, &[]), malformed);
        assert_eq!(firmware.hspi_send(0, &[0; 257]), malformed);
        let long: Vec<u32> = (0..200).collect();
        assert!(firmware.hspi_send(4, &long).unwrap().done);
        assert_eq!(fake.chip.sent[0], (0x0300_0007, vec![0xAABB_CCDD, 5]), "26 free bits, every word");
        assert_eq!(fake.chip.sent[1], (4, long), "a long frame put in pieces");
    }

    #[test]
    fn a_start_and_a_stop_go_to_the_fpga_as_its_frames() {
        let mut fake = Fake::new(MODEL_DLA32);
        let mut firmware = Firmware::identify(&mut fake).unwrap();
        firmware.hspi_start(wire::HSPI_CFG_TOGGLE, wire::HSPI_AUX_PLAIN).unwrap();
        assert!(firmware.fpga_start(2, 0x1180).unwrap().done);
        assert!(firmware.fpga_stop().unwrap().done);
        let rising = crate::fpga_wire::Trigger::rising(0, 500);
        assert!(firmware.fpga_start_triggered(4, 0, rising).unwrap().done);
        assert_eq!(fake.chip.sent, [(1, vec![2, 0x1180]), (2, vec![0]), (1, vec![4, 0, 1, 1, 1, 500])]);
    }

    #[test]
    fn the_firmware_that_relays_until_stopped_is_told_from_the_one_before() {
        // both say 0.2.0: only the capability bit tells them apart
        let mut fake = Fake::new(MODEL_DLA32);
        let firmware = Firmware::identify(&mut fake).unwrap();
        assert!(firmware.relays_until_stopped());
        assert_eq!(firmware.description().version, VERSION);
        let mut older = Fake::new(MODEL_DLA32);
        older.older = true;
        let firmware = Firmware::identify(&mut older).unwrap();
        assert!(!firmware.relays_until_stopped());
        assert_eq!(firmware.description().version, VERSION);
        assert_ne!(firmware.description().more_capabilities & wire::CAN_SEND_TO_FPGA, 0);
    }

    #[test]
    fn the_usb_3_registers_come_back_in_their_order() {
        let mut fake = Fake::new(MODEL_DLA32);
        let mut firmware = Firmware::identify(&mut fake).unwrap();
        let registers = firmware.usb3_registers().unwrap();
        assert_eq!((registers.link_cfg, registers.link_status, registers.uep_cfg), (0x1000, 0x1004, 0x1007));
    }

    #[test]
    fn the_usb_3_link_is_tried_and_what_it_saw_is_read_afterwards() {
        let mut fake = Fake::new(MODEL_DLA32);
        let mut firmware = Firmware::identify(&mut fake).unwrap();
        assert_eq!(
            firmware.usb3_trial(),
            Err(FirmwareError::Refused { command: wire::READ_USB3_TRIAL, refused: Refused::NotTried })
        );
        firmware.try_usb3(20, 0).unwrap();
        let mut firmware = Firmware::identify(&mut fake).unwrap();
        let trial = firmware.usb3_trial().unwrap();
        assert_ne!(trial.ended & wire::TRIAL_LINK_READY, 0);
        assert_eq!(trial.events, [(20, 0), (0, 30)]);
        assert_eq!(
            Firmware::identify(&mut fake).unwrap().try_usb3(0, 0),
            Err(FirmwareError::Refused { command: wire::TRY_USB3, refused: Refused::Malformed })
        );
    }

    #[test]
    fn a_line_is_set_and_the_firmware_s_refusals_come_through() {
        use logica_dla_firmware::lines;

        let mut fake = Fake::new(MODEL_DLA32);
        let mut firmware = Firmware::identify(&mut fake).unwrap();
        assert_eq!(firmware.set_line(Port::B, 5, Mode::PullUp), Ok(()));
        assert_eq!(firmware.set_line(Port::A, 9, Mode::DriveHigh), Ok(()));
        let refused = |refused| Err(FirmwareError::Refused { command: wire::SET_LINE, refused });
        assert_eq!(firmware.set_line(Port::A, 13, Mode::PullUp), refused(Refused::NotALine));
        assert_eq!(firmware.set_line(Port::B, 0, Mode::DriveLow), refused(Refused::NotALine));
        assert_eq!(firmware.set_line(Port::A, 40, Mode::Float), refused(Refused::Malformed));
        firmware.fpga_supply(Supply::Off).unwrap();
        assert_eq!(firmware.set_line(Port::A, 9, Mode::DriveHigh), refused(Refused::SupplyOff));
        assert_eq!(
            fake.chip.lines,
            [
                Setting { port: lines::Port::B, pin: 5, mode: lines::Mode::PullUp },
                Setting { port: lines::Port::A, pin: 9, mode: lines::Mode::DriveHigh }
            ]
        );
    }

    #[test]
    fn the_flash_is_reached_only_while_the_fpga_is_off() {
        let mut fake = Fake::new(MODEL_DLA32);
        let mut firmware = Firmware::identify(&mut fake).unwrap();
        assert_eq!(
            firmware.flash(Flash::Id),
            Err(FirmwareError::Refused { command: wire::FLASH, refused: Refused::SupplyOn })
        );
        firmware.fpga_supply(Supply::Off).unwrap();
        assert_eq!(firmware.flash(Flash::Id), Ok([0x85; 3]));
        assert_eq!(firmware.flash(Flash::Sleep), Ok([0xFF; 3]));
        assert_eq!(firmware.flash(Flash::Wake), Ok([0x85; 3]));
    }

    #[test]
    fn a_quiet_relay_was_heard_when_it_was_last_spoken_to_at_the_latest() {
        let at = |ms| SystemTime::UNIX_EPOCH + Duration::from_millis(ms);
        let limit = Duration::from_millis(wire::HOST_SILENT_MS.into());
        // just begun: what started it counts; then each command, sent every 2.5 s
        assert_eq!(spoken_by(at(10_250), at(10_000)), at(10_000));
        let heard = spoken_by(at(20_000), at(10_000));
        assert_eq!(heard, at(17_500));
        // the next look of a relay that goes on is within the firmware's limit, and one after a
        // sleep of 3 s, which the firmware may have had enough of, is not
        assert!(at(20_250).duration_since(heard).unwrap() < limit);
        assert!(at(23_250).duration_since(heard).unwrap() > limit);
    }

    #[test]
    fn listening_brings_back_what_the_firmware_heard() {
        let mut fake = Fake::new(MODEL_DLA32);
        let mut firmware = Firmware::identify(&mut fake).unwrap();
        let heard = firmware.listen().unwrap();
        assert!(heard.selected);
        assert_eq!((heard.selects, heard.edges, heard.first_bits), (1, 16, 16));
        assert_eq!(heard.to_flash[..2], [0x0B, 0x00]);
        assert!(firmware.describe().unwrap().fpga_supply_on);
    }

    #[test]
    fn an_image_is_sent_whole_and_the_firmware_s_count_comes_back() {
        let mut fake = Fake::new(MODEL_DLA32);
        let mut firmware = Firmware::identify(&mut fake).unwrap();
        firmware.fpga_supply(Supply::Off).unwrap();
        // not a whole number of transfers, nor of packets
        let image: Vec<u8> = (0..3 * IMAGE_CHUNK + 333).map(|i| (i % 251).to_le_bytes()[0]).collect();
        let loaded = firmware.load_fpga(&image, wire::LOAD_KEEP_COUNTER).unwrap();
        assert!(loaded.taken());
        assert_eq!((loaded.received as usize, loaded.sent as usize), (image.len(), image.len() + 5));
        assert!(firmware.describe().unwrap().fpga_supply_on, "a load switches the supply on");
        assert_eq!(fake.loaded, [image]);
    }

    #[test]
    fn an_image_of_no_length_is_refused_and_nothing_is_sent_after_it() {
        let mut fake = Fake::new(MODEL_DLA32);
        let mut firmware = Firmware::identify(&mut fake).unwrap();
        assert_eq!(
            firmware.load_fpga(&[], 0),
            Err(FirmwareError::Refused { command: wire::LOAD, refused: Refused::Malformed })
        );
        assert!(fake.loading.is_none() && fake.loaded.is_empty());
    }

    #[test]
    fn it_goes_back_to_the_bootloader() {
        let mut fake = Fake::new(MODEL_DLA32);
        Firmware::identify(&mut fake).unwrap().enter_bootloader().unwrap();
        assert_eq!((fake.chip.reset_keep, fake.chip.resets), (STAY_MARK, 1));
    }

    #[test]
    fn every_refusal_and_failure_explains_itself() {
        for error in [
            FirmwareError::NoReply { command: wire::READ_PORTS },
            FirmwareError::BadReply { command: wire::DESCRIBE },
            FirmwareError::Refused { command: wire::SET_LINE, refused: Refused::SupplyOff },
            FirmwareError::Refused { command: wire::FPGA_SUPPLY, refused: Refused::Other(0) },
        ] {
            let text = error.to_string();
            assert!(text.ends_with('.') && text.contains("0x"), "{text}");
        }
    }
}
