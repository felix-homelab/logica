//! The host side of our own bootloader's update protocol (`firmware/bootloader/DESIGN.md`,
//! "An update, as the host does it").
//!
//! The wire format is in [`crate::boot_wire`] (the protocol crate's `boot` module). This module
//! is the logic on top of it: identify the bootloader, check a range, verify an image against
//! the flash, commit, install an application, choose what starts, restart. Writing both images of
//! a firmware in the one safe order is in `boot/update.rs`. It talks through the small [`Link`]
//! trait, so the tests run it against the bootloader's own command code on a simulated flash.
//! [`UsbLink`] is the link over a `logica_device::Transport`.
//!
//! The standalone flasher (`examples/dla_boot.rs`) uses it directly; the engine reaches it through
//! [`crate::firmware`], for the person's update in the app (ADR 0016). It is not reachable through
//! MCP.
//!
//! All of it but writing U38 has run against a DLA-32 Plus (2026-12-09): FNIRSI's application
//! was installed, committed and started through it, and the bootloader replaced itself.
//!
//! Safety of the update does not rest on this code: the bootloader starts nothing that does not
//! match its commit record. What this code adds is order and care: it sends no erase, program,
//! check or commit before it has identified our bootloader ([`Bootloader::identify`] is the only
//! way to get one), it stops before the commit when a read-back differs, and it says why.

use std::collections::VecDeque;
use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use logica_device::{DeviceError, TransferDone, Transport};

use crate::boot_wire::{
    self as wire, BuildError, Command, Description, MEMORY_CODE, MEMORY_FPGA, Record, Refusal, ReplyError,
};

mod bench;
mod update;

pub use bench::{Hang, TRIAL_SECTOR, TrialLook, hang, model_report, rewrite_refusal, trial_pattern};
pub use update::{Held, Pair, Stage};

/// How a command and its reply cross the USB link.
pub trait Link {
    /// Whether the analyser this link was opened to has left the bus ([`Transport::gone`]).
    fn gone(&mut self) -> bool;

    /// Sends one command as a single bulk transfer.
    fn send(&mut self, command: &[u8]) -> Result<(), DeviceError>;
    /// The next reply, or `None` when none came within `timeout`.
    fn receive(&mut self, timeout: Duration) -> Result<Option<Vec<u8>>, DeviceError>;

    /// Reads `total` bytes from another bulk endpoint, in reads of `chunk` bytes of which
    /// several wait at once, and hands each to `take`, which says whether to go on. When
    /// nothing comes for `timeout`, `take` gets an empty piece, and saying go on waits again.
    /// When it says no, the reads still waiting are cancelled and the endpoint is started
    /// again (our firmware ends its stream then); returns whether all `total` bytes came. A
    /// link that has only the command and reply endpoints refuses.
    fn read_stream(
        &mut self,
        _endpoint: u8,
        _total: usize,
        _chunk: usize,
        _timeout: Duration,
        _take: &mut dyn FnMut(&[u8]) -> bool,
    ) -> Result<bool, DeviceError> {
        Err(DeviceError::new("This link has no stream endpoint."))
    }

    /// Sends `command`, hands its reply to `answer` (an error there ends it), then reads a
    /// stream as [`Self::read_stream`] does. A link that can has the stream's reads wait before
    /// the command goes: what the command starts then does not wait for the computer, and a
    /// capture design does not drop samples while it would (#58). Without a reply within the
    /// stream's `timeout` it fails. A link that can sends what `beside` has while the stream runs.
    fn command_then_stream(
        &mut self,
        command: &[u8],
        answer: &mut dyn FnMut(&[u8]) -> Result<(), DeviceError>,
        stream: Stream,
        _beside: &mut dyn Beside,
        take: &mut dyn FnMut(&[u8]) -> bool,
    ) -> Result<bool, DeviceError> {
        self.send(command)?;
        let reply = self.receive(stream.timeout)?.ok_or_else(no_answer)?;
        answer(&reply)?;
        self.read_stream(stream.endpoint, stream.total, stream.chunk, stream.timeout, take)
    }
}

/// Commands for the analyser while a stream runs. Each goes between two reads, while the computer
/// asks for nothing of the stream ([`UsbLink::speak`]), and only firmware that takes it beside a
/// relay may be sent one.
pub trait Beside {
    /// The next command, when one is due; asked for before every read.
    fn due(&mut self) -> Option<Vec<u8>> {
        None
    }
    /// The reply to it. An error ends the stream.
    fn answered(&mut self, _reply: &[u8]) -> Result<(), DeviceError> {
        Ok(())
    }
}

/// Nothing to send.
impl Beside for () {}

/// A stream to read: `total` bytes from `endpoint`, in reads of `chunk`, each waited for
/// `timeout` at a time.
#[derive(Debug, Clone, Copy)]
pub struct Stream {
    pub endpoint: u8,
    pub total: usize,
    pub chunk: usize,
    pub timeout: Duration,
    /// For our firmware's relay, which refuses the command and runs on.
    pub when_quiet: Option<KeepAlive>,
}

/// A command sent into a stream each time nothing has come for `every`, counted in whole waits of
/// the stream's `timeout`; its reply is read and dropped. While it is on its way the computer
/// asks for nothing of the stream ([`UsbLink::speak`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeepAlive {
    pub command: [u8; 2],
    pub every: Duration,
}

/// What takes the reply to a command sent with a stream.
type Answer<'a> = dyn FnMut(&[u8]) -> Result<(), DeviceError> + 'a;

pub(crate) fn no_answer() -> DeviceError {
    DeviceError::new("The analyser did not answer the command.")
}

/// How much of a stream came; one that runs until it is stopped has no whole.
fn so_much(got: usize, total: usize) -> String {
    let (got, of) = (grouped(got), total);
    if of == usize::MAX { format!("{got} bytes") } else { format!("{got} of {} bytes", grouped(of)) }
}

/// A count with its thousands apart, as 2,367,488.
fn grouped(count: usize) -> String {
    let digits = count.to_string();
    let mut out = String::new();
    for (n, digit) in digits.chars().enumerate() {
        if n > 0 && (digits.len() - n).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

/// The link over a `logica_device` transport: commands on bulk `0x02`, replies on bulk `0x82`.
pub struct UsbLink<T: Transport> {
    transport: T,
    /// How many reads of a stream wait at once ([`Self::with_reads_waiting`]).
    reads_waiting: usize,
    /// Told how each read of a stream was got, for a bench program.
    reaps: Option<Arc<Reaps>>,
}

/// How the reads of a stream were got: a program that finds each one finished is what the stream
/// waits for; one that waits for each is quicker than the analyser and the link.
#[derive(Debug, Default)]
pub struct Reaps {
    /// Reads that were finished when they were asked about, as far as the time it took says.
    ready: AtomicU64,
    waited: AtomicU64,
    /// Nanoseconds waited for the link.
    waiting: AtomicU64,
    /// Nanoseconds in which new reads were asked for.
    asking: AtomicU64,
}

/// The sums of [`Reaps`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Reaped {
    pub ready: u64,
    pub waited: u64,
    pub waiting: Duration,
    pub asking: Duration,
}

impl Reaps {
    /// Getting a read that is there takes about a microsecond; one that is not is slept for, and
    /// being woken alone takes longer than this.
    const READY: Duration = Duration::from_micros(3);

    fn got(&self, took: Duration) {
        let counter = if took < Self::READY { &self.ready } else { &self.waited };
        counter.fetch_add(1, Ordering::Relaxed);
        if took >= Self::READY {
            Self::add(&self.waiting, took);
        }
    }

    fn asked(&self, took: Duration) {
        Self::add(&self.asking, took);
    }

    fn add(sum: &AtomicU64, took: Duration) {
        sum.fetch_add(u64::try_from(took.as_nanos()).unwrap_or(u64::MAX), Ordering::Relaxed);
    }

    /// What was counted since the last call.
    pub fn take(&self) -> Reaped {
        let sum = |counter: &AtomicU64| counter.swap(0, Ordering::Relaxed);
        Reaped {
            ready: sum(&self.ready),
            waited: sum(&self.waited),
            waiting: Duration::from_nanos(sum(&self.waiting)),
            asking: Duration::from_nanos(sum(&self.asking)),
        }
    }
}

/// What `0x82` is read with. The bootloader answers with 64 bytes; FNIRSI's application answers
/// `0x81` with a longer packet, and a read must be whole max packets (1024 on USB 3).
const READ_BYTES: usize = 1024;
const COMMAND_ENDPOINTS: [u8; 2] = [wire::COMMAND_ENDPOINT, wire::REPLY_ENDPOINT];
const SEND_TIMEOUT: Duration = Duration::from_secs(2);
/// The least a reply sent with a stream is waited for, however short the stream's waits are.
const REPLY_WAIT: Duration = Duration::from_secs(3);
/// How long nothing happens between taking a stream's reads back and a command: as long as the
/// bench had it, where 21,501 commands went beside a stream that was not asked for and none
/// failed (#300).
const SETTLE: Duration = Duration::from_micros(300);

/// Whether a read of a stream asks for one burst only, with more of them waiting.
///
/// On macOS the host's controller takes a burst faster when it ends a read: a DLA-32 Plus on a
/// MacBook's own port gave 277 MB/s of the firmware's test pattern with reads of one burst of
/// four packets and 220 MB/s with reads of a megabyte, and its relay 242 against 197 MB/s
/// (firmware/usb3-research.md, "Read on a device"). Elsewhere this was not measured, and the
/// reads stay as large as they were.
pub(crate) const BURST_READS: bool = cfg!(target_os = "macos");

/// How many reads of a stream wait at once: many more where they are one burst each, as each
/// then holds little of the stream.
///
/// 256 reads of one burst of four packets hold about 4 ms of the stream at the relay's best,
/// 32 held 0.5 ms. On a busy MacBook 32 let the relay fall to 181 to 207 MB/s where 256 kept
/// 231 to 242; on an idle one the firmware's test pattern came no faster with more than 32
/// (firmware/usb3-research.md, "A busy computer and the reads that wait"). Elsewhere nothing
/// was measured and the reads are large, so it stays 4.
///
/// The default of [`UsbLink::with_reads_waiting`].
pub const READS_WAITING: usize = if BURST_READS { 256 } else { 4 };

impl<T: Transport> UsbLink<T> {
    pub fn new(transport: T) -> Self {
        Self { transport, reads_waiting: READS_WAITING, reaps: None }
    }

    /// Counts in `reaps` how the reads of a stream are got.
    #[must_use]
    pub fn counting(mut self, reaps: Arc<Reaps>) -> Self {
        self.reaps = Some(reaps);
        self
    }

    /// Keeps `reads` reads of a stream waiting instead of [`READS_WAITING`], at least one. More
    /// of them hold more of the stream while the reading thread is held up, and are more to
    /// cancel when it stops.
    #[must_use]
    pub fn with_reads_waiting(mut self, reads: usize) -> Self {
        self.reads_waiting = reads.max(1);
        self
    }

    /// Cancels what waits and starts these endpoints again, up to the first where that fails: the
    /// analyser is then gone or answers nothing, and each more would only take its time. A failure
    /// of that is not reported: the caller is already reporting what went wrong before, and the
    /// next use says if it is stuck.
    fn restart(&mut self, endpoints: &[u8]) {
        self.transport.cancel_all();
        for &endpoint in endpoints {
            if self.transport.clear_halt(endpoint).is_err() {
                break;
            }
        }
    }

    /// The next finished transfer of a command or a reply. After one that failed both endpoints
    /// are started again: a failed one stays stopped on the computer, also for the next program,
    /// and then every later command fails.
    fn reap_command(&mut self, timeout: Duration) -> Result<Option<TransferDone>, DeviceError> {
        let reaped = self.transport.reap(timeout);
        if reaped.is_err() {
            self.restart(&COMMAND_ENDPOINTS);
        }
        reaped
    }

    /// A stream read, with a command sent once its first reads wait when `first` has one.
    /// However the stream ends early, its endpoint is started again, on the computer and in
    /// the analyser: without that the next stream fails at once. After a failure the command
    /// endpoints are too, as it may have been theirs.
    fn stream(
        &mut self,
        first: Option<(&[u8], &mut Answer<'_>)>,
        stream: Stream,
        beside: &mut dyn Beside,
        take: &mut dyn FnMut(&[u8]) -> bool,
    ) -> Result<bool, DeviceError> {
        let Stream { endpoint, total, chunk, timeout, when_quiet } = stream;
        let all = [endpoint, wire::COMMAND_ENDPOINT, wire::REPLY_ENDPOINT];
        let (mut asked, mut got, mut waiting) = (0, 0, 0);
        let ask = |link: &mut Self, asked: &mut usize, waiting: &mut usize| -> Result<(), DeviceError> {
            while *asked < total && *waiting < link.reads_waiting {
                // after a read that was cut off, the next only asks for the rest of its piece
                let bytes = (chunk - *asked % chunk).min(total - *asked);
                link.transport.submit_bulk_in(endpoint, bytes)?;
                *asked += bytes;
                *waiting += 1;
            }
            Ok(())
        };
        ask(self, &mut asked, &mut waiting)?;
        // what of the stream came before the command's reply
        let mut early = VecDeque::new();
        if let Some((command, answer)) = first {
            let sent = self.transport.submit_bulk_out(wire::COMMAND_ENDPOINT, command.to_vec())?;
            let read = self.transport.submit_bulk_in(wire::REPLY_ENDPOINT, READ_BYTES)?;
            let (mut went, mut replied) = (false, false);
            while !(went && replied) {
                match self.transport.reap(timeout.max(REPLY_WAIT)) {
                    Ok(Some(done)) if done.id == sent => went = true,
                    Ok(Some(done)) if done.id == read => {
                        replied = true;
                        if let Err(error) = answer(&done.data) {
                            self.restart(&[endpoint]);
                            return Err(error);
                        }
                    }
                    Ok(Some(done)) => early.push_back(done),
                    Ok(None) => {
                        self.restart(&all);
                        return Err(no_answer());
                    }
                    Err(error) => {
                        self.restart(&all);
                        return Err(error);
                    }
                }
            }
        }
        let broke = |link: &Self, got: usize, error: DeviceError| {
            let what = match link.transport.failed_endpoint() {
                Some(failed) if failed != endpoint => "A command beside the stream failed",
                _ => "The stream failed",
            };
            // one sentence, so that it reads as the detail of a plainer one
            let error = error.to_string();
            let error = error.trim_end().trim_end_matches('.');
            let error =
                error.strip_prefix("The ").map_or_else(|| error.to_string(), |rest| format!("the {rest}"));
            DeviceError::new(format!("{what} after {} ({error}).", so_much(got, total)))
        };
        // for how long nothing has come and nothing was sent
        let mut silent = Duration::ZERO;
        let ended = loop {
            if got >= total {
                break Ok(true);
            }
            if let Some(command) = beside.due() {
                silent = Duration::ZERO;
                let reply = match self.speak(endpoint, &command, true) {
                    Ok((came, reply)) => {
                        early.extend(came);
                        reply
                    }
                    Err(error) => break Err(broke(self, got, error)),
                };
                // none of the reads waits any more
                waiting = early.len();
                asked = got + early.iter().map(|done| done.data.len()).sum::<usize>();
                if let Err(error) = beside.answered(&reply) {
                    break Err(error);
                }
            }
            let from = self.reaps.is_some().then(Instant::now);
            if let Err(error) = ask(self, &mut asked, &mut waiting) {
                break Err(error);
            }
            let ready = from.map(|from| {
                let now = Instant::now();
                self.reaps.iter().for_each(|reaps| reaps.asked(now - from));
                now
            });
            let done = match early.pop_front() {
                Some(done) => done,
                None => match self.transport.reap(timeout) {
                    Ok(Some(done)) => {
                        if let (Some(reaps), Some(from)) = (&self.reaps, ready) {
                            reaps.got(from.elapsed());
                        }
                        done
                    }
                    Ok(None) => {
                        if !take(&[]) {
                            break Ok(false);
                        }
                        silent += timeout;
                        if let Some(keep) = when_quiet.filter(|keep| silent >= keep.every) {
                            silent = Duration::ZERO;
                            match self.speak(endpoint, &keep.command, false) {
                                Ok((came, _)) => early = came,
                                Err(error) => break Err(broke(self, got, error)),
                            }
                            // none of the reads waits any more
                            waiting = early.len();
                            asked = got + early.iter().map(|done| done.data.len()).sum::<usize>();
                        }
                        continue;
                    }
                    Err(error) => {
                        // the analyser ends a stream by halting its endpoint: what this read had
                        // brought by then is the stream's last part
                        let ours = self.transport.failed_endpoint().is_none_or(|failed| failed == endpoint);
                        let last = if ours { self.transport.take_failed() } else { Vec::new() };
                        got += last.len();
                        if !last.is_empty() && !take(&last) {
                            break Ok(false);
                        }
                        break Err(broke(self, got, error));
                    }
                },
            };
            silent = Duration::ZERO;
            waiting -= 1;
            if done.data.is_empty() {
                break Err(DeviceError::new(format!("The stream ended after {}.", so_much(got, total))));
            }
            got += done.data.len();
            if !take(&done.data) {
                break Ok(false);
            }
        };
        // Whoever stops a stream early speaks to the analyser next: the reads are cancelled first,
        // so that the stream is no longer asked for when that command goes (#300).
        match ended {
            Ok(true) => {}
            Ok(false) => self.restart(&[endpoint]),
            Err(_) => self.restart(&all),
        }
        ended
    }

    /// Sends a command into a stream that is quiet, takes its reply and drops it. A command that
    /// meets a burst of the stream breaks both (#300), and a quiet stream may begin at any moment;
    /// so the stream's reads are taken back first, and the caller asks again afterwards. They are
    /// not left to finish, as a quiet stream finishes none. What they had brought is returned: then
    /// the stream has begun, reading it keeps the analyser as a command would, and none is sent.
    fn speak(
        &mut self,
        endpoint: u8,
        command: &[u8],
        anyway: bool,
    ) -> Result<(VecDeque<TransferDone>, Vec<u8>), DeviceError> {
        let came = self.transport.take_back(endpoint)?;
        if !came.is_empty() && !anyway {
            return Ok((came.into(), Vec::new()));
        }
        std::thread::sleep(SETTLE);
        let sent = self.transport.submit_bulk_out(wire::COMMAND_ENDPOINT, command.to_vec())?;
        let reply = self.transport.submit_bulk_in(wire::REPLY_ENDPOINT, READ_BYTES)?;
        let mut out = vec![sent, reply];
        let mut said = Vec::new();
        while !out.is_empty() {
            let done = self.transport.reap(REPLY_WAIT)?.ok_or_else(no_answer)?;
            out.retain(|&id| id != done.id);
            if done.id == reply {
                said = done.data;
            }
        }
        Ok((came.into(), said))
    }
}

impl<T: Transport> Link for UsbLink<T> {
    fn gone(&mut self) -> bool {
        self.transport.gone()
    }

    fn send(&mut self, command: &[u8]) -> Result<(), DeviceError> {
        self.transport.submit_bulk_out(wire::COMMAND_ENDPOINT, command.to_vec())?;
        match self.reap_command(SEND_TIMEOUT)? {
            Some(_) => Ok(()),
            None => {
                self.restart(&COMMAND_ENDPOINTS);
                Err(DeviceError::new("The analyser did not take the command within 2 seconds."))
            }
        }
    }

    fn read_stream(
        &mut self,
        endpoint: u8,
        total: usize,
        chunk: usize,
        timeout: Duration,
        take: &mut dyn FnMut(&[u8]) -> bool,
    ) -> Result<bool, DeviceError> {
        self.stream(None, Stream { endpoint, total, chunk, timeout, when_quiet: None }, &mut (), take)
    }

    fn command_then_stream(
        &mut self,
        command: &[u8],
        answer: &mut dyn FnMut(&[u8]) -> Result<(), DeviceError>,
        stream: Stream,
        beside: &mut dyn Beside,
        take: &mut dyn FnMut(&[u8]) -> bool,
    ) -> Result<bool, DeviceError> {
        // The firmware halts the stream's endpoint when nobody takes the stream for two seconds,
        // and a program that was killed never read that: the halt would fail this stream's first
        // read (#353). Once, before anything waits, so that a stall of this stream is still told.
        self.transport.clear_halt(stream.endpoint)?;
        self.stream(Some((command, answer)), stream, beside, take)
    }

    fn receive(&mut self, timeout: Duration) -> Result<Option<Vec<u8>>, DeviceError> {
        self.transport.submit_bulk_in(wire::REPLY_ENDPOINT, READ_BYTES)?;
        match self.reap_command(timeout)? {
            Some(done) => Ok(Some(done.data)),
            None => {
                self.transport.cancel_all();
                Ok(None)
            }
        }
    }
}

/// Why an operation stopped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BootError {
    /// The USB link failed.
    Link(DeviceError),
    /// The command got no reply in time.
    NoReply { command: u8 },
    /// The reply was not a reply to this command.
    BadReply { command: u8, error: ReplyError },
    /// The device is not our bootloader, and nothing that changes flash was sent.
    NotOurs(String),
    /// The bootloader refused the command.
    Refused { command: u8, refusal: Refusal },
    /// A command could not be built.
    Unbuildable(BuildError),
    /// The image cannot be used.
    Image(String),
    /// A step of the bench does not go on, and why.
    Stopped(String),
    /// What the flash holds is not the image. Nothing was committed.
    ReadBack { what: &'static str, expected: u32, got: u32, consequence: &'static str },
}

impl fmt::Display for BootError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Link(error) => write!(f, "{error}"),
            Self::NoReply { command } => write!(
                f,
                "The bootloader did not answer {} in time. It may have restarted, or be busy, or the device is not our bootloader.",
                name(*command)
            ),
            Self::BadReply { command, error } => match error {
                ReplyError::WrongCommand { got, .. } => write!(
                    f,
                    "The device answered {} with a reply to {}. The replies are out of step.",
                    name(*command),
                    name(*got)
                ),
                _ => write!(
                    f,
                    "The device answered {} with something that is not a 64-byte reply.",
                    name(*command)
                ),
            },
            Self::NotOurs(why) => write!(f, "{why} No command that changes flash was sent."),
            Self::Refused { command, refusal } => {
                write!(f, "The bootloader refused {}: {}.", name(*command), refusal.reason())
            }
            Self::Unbuildable(error) => write!(f, "{}", error.reason()),
            Self::Image(why) | Self::Stopped(why) => write!(f, "{why}"),
            Self::ReadBack { what, expected, got, consequence } => {
                write!(f, "{what} reads back with CRC-32 {got:#010x}, not {expected:#010x}. {consequence}")
            }
        }
    }
}

impl std::error::Error for BootError {}

impl From<DeviceError> for BootError {
    fn from(error: DeviceError) -> Self {
        Self::Link(error)
    }
}

impl From<BuildError> for BootError {
    fn from(error: BuildError) -> Self {
        Self::Unbuildable(error)
    }
}

/// What a command is called in messages.
pub fn name(command: u8) -> String {
    match command {
        wire::VERSION => "the version command (0x81)".into(),
        wire::BOOT_SELECT => "the boot selection (0x89)".into(),
        wire::RESTART => "the restart (0x90)".into(),
        wire::DESCRIBE => "describe (0xC0)".into(),
        wire::ERASE => "erase (0xC1)".into(),
        wire::PROGRAM => "program (0xC2)".into(),
        wire::CHECK => "check (0xC3)".into(),
        wire::COMMIT => "commit (0xC4)".into(),
        wire::REPLACE => "replace the bootloader (0xC5)".into(),
        other => format!("command {other:#04x}"),
    }
}

/// An image as it is written: filled up to whole words with `0xFF`, with its CRC-32.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Image {
    bytes: Vec<u8>,
    given: usize,
    crc: u32,
}

impl Image {
    /// Pads `bytes` to a multiple of 4 and checks that at most `limit` bytes remain.
    pub fn new(bytes: &[u8], limit: u32, what: &str) -> Result<Self, BootError> {
        if bytes.is_empty() {
            return Err(BootError::Image(format!("The {what} file is empty.")));
        }
        let mut padded = bytes.to_vec();
        padded.resize(bytes.len().next_multiple_of(4), 0xFF);
        if u32::try_from(padded.len()).map_or(true, |length| length > limit) {
            return Err(BootError::Image(format!(
                "The {what} is {} bytes; the room for it is {limit} bytes.",
                padded.len()
            )));
        }
        let crc = wire::crc32(&padded);
        Ok(Self { bytes: padded, given: bytes.len(), crc })
    }

    /// An application, linked at [`wire::APPLICATION_START`].
    pub fn application(bytes: &[u8]) -> Result<Self, BootError> {
        Self::new(bytes, wire::APPLICATION_END - wire::APPLICATION_START, "application")
    }

    /// An FPGA image, written to U38 from address 0.
    pub fn fpga(bytes: &[u8]) -> Result<Self, BootError> {
        Self::new(bytes, wire::FPGA_BYTES, "FPGA image")
    }

    /// The length that is written, a multiple of 4.
    pub fn length(&self) -> u32 {
        u32::try_from(self.bytes.len()).unwrap_or(u32::MAX)
    }

    /// How many bytes were given, before the fill.
    pub fn given(&self) -> usize {
        self.given
    }

    pub fn crc(&self) -> u32 {
        self.crc
    }

    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// How many 4 KiB sectors it covers.
    pub fn sectors(&self) -> u32 {
        self.length().div_ceil(wire::SECTOR_BYTES)
    }
}

/// Which application a commit record is for. The record's watchdog flag follows from it and never
/// from the record before: a flag that was kept would start FNIRSI's application, put back after
/// ours, with a watchdog that it may not feed, and it would be reset at every start.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// FNIRSI's. Whether it feeds the watchdog is not known, so it is never started with one.
    Vendor,
    /// One of ours, which feeds the watchdog when the bootloader starts it.
    Ours { watchdog: bool },
}

impl Kind {
    /// The record for `application`, with `fpga_whole` as its FPGA flag.
    fn record(self, application: &Image, fpga_whole: bool) -> Record {
        let (kind, watchdog) = match self {
            Self::Vendor => (wire::KIND_VENDOR, false),
            Self::Ours { watchdog } => (wire::KIND_OURS, watchdog),
        };
        let flag = |set: bool, flag: u8| if set { flag } else { 0 };
        Record {
            kind,
            flags: flag(fpga_whole, wire::FPGA_WHOLE) | flag(watchdog, wire::WATCHDOG),
            length: application.length(),
            crc: application.crc(),
        }
    }
}

/// What is being done, for a progress display.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Progress {
    Erase { address: u32 },
    Program { done: u32, total: u32 },
    Check,
    Commit,
}

/// The result of comparing an image with the flash.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Verification {
    pub length: u32,
    pub expected: u32,
    pub flash: u32,
}

impl Verification {
    pub fn matches(&self) -> bool {
        self.expected == self.flash
    }
}

/// Which flash a range is in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Memory {
    /// The CH569's code flash.
    Code,
    /// U38, with the FPGA image.
    Fpga,
}

impl Memory {
    fn number(self) -> u8 {
        match self {
            Self::Code => MEMORY_CODE,
            Self::Fpga => MEMORY_FPGA,
        }
    }
}

/// A bootloader of ours that has been identified. Everything that changes flash is a method of
/// this type, so nothing can be sent to another device by mistake.
pub struct Bootloader<L: Link> {
    link: L,
}

fn timeout(command: &Command) -> Duration {
    let bytes = command.as_bytes();
    let memory = bytes[2];
    // The length is at byte 8 of a check and at byte 4 of a commit.
    let at = if command.code() == wire::COMMIT { 4 } else { 8 };
    let length = bytes.get(at..at + 4).map_or(0, |b| u64::from(u32::from_le_bytes([b[0], b[1], b[2], b[3]])));
    match command.code() {
        // A sector erase takes tens of milliseconds; the margin is for U38 and a busy chip.
        wire::ERASE | wire::BOOT_SELECT => Duration::from_secs(3),
        // The bootloader sums what the flash holds. The rates are guesses with a large margin:
        // the code flash is read word by word, U38 over a bit-banged bus. Nobody has measured it.
        wire::CHECK => {
            let per_byte_micros = if memory == MEMORY_FPGA { 60 } else { 10 };
            Duration::from_secs(5) + Duration::from_micros(length * per_byte_micros)
        }
        // One sector erased and at most sixteen pages programmed, each read back.
        wire::REPLACE => Duration::from_secs(15),
        // The commit sums the application and may erase the record sector.
        wire::COMMIT => Duration::from_secs(5) + Duration::from_micros(length * 10),
        _ => Duration::from_secs(2),
    }
}

impl<L: Link> Bootloader<L> {
    fn exchange(link: &mut L, command: &Command) -> Result<Vec<u8>, BootError> {
        link.send(command.as_bytes())?;
        link.receive(timeout(command))?.ok_or(BootError::NoReply { command: command.code() })
    }

    /// Reads the reply with `parse`, which turns a refusal into [`BootError::Refused`].
    fn ask<T>(
        link: &mut L,
        command: &Command,
        parse: impl FnOnce(&[u8]) -> Result<T, ReplyError>,
    ) -> Result<T, BootError> {
        let raw = Self::exchange(link, command)?;
        let code = command.code();
        parse(&raw).map_err(|error| match error {
            ReplyError::Refused(refusal) => BootError::Refused { command: code, refusal },
            error => BootError::BadReply { command: code, error },
        })
    }

    /// Finds out whether `link` leads to our bootloader: `0x81` must answer with byte 9 equal to
    /// 2, and `0xC0` with protocol version 1. Only then is a `Bootloader` made.
    pub fn identify(mut link: L) -> Result<Self, BootError> {
        let raw = Self::exchange(&mut link, &wire::version())?;
        let version = wire::parse_version(&raw)
            .map_err(|error| BootError::BadReply { command: wire::VERSION, error })?;
        if !version.is_ours() {
            return Err(BootError::NotOurs(format!(
                "The device answered the version command, but byte 9 is {}, not {}: it is FNIRSI's application or another bootloader, not ours.",
                version.kind,
                wire::BOOTLOADER_KIND
            )));
        }
        let mut bootloader = Self { link };
        let description = bootloader.describe()?;
        if description.protocol != wire::PROTOCOL_VERSION {
            return Err(BootError::NotOurs(format!(
                "The bootloader speaks protocol version {}; this tool speaks {}.",
                description.protocol,
                wire::PROTOCOL_VERSION
            )));
        }
        Ok(bootloader)
    }

    /// Takes the link back.
    pub fn into_link(self) -> L {
        self.link
    }

    /// `0xC0`: what the bootloader is waiting for and which record is in force.
    pub fn describe(&mut self) -> Result<Description, BootError> {
        Self::ask(&mut self.link, &wire::describe(), wire::parse_describe)
    }

    /// The analyser's model byte, from the CRC-32 of the word that holds it
    /// ([`wire::MODEL_WORD_AT`]). It only reads. The byte may be one of no model we know.
    pub fn model_byte(&mut self) -> Result<u8, BootError> {
        Ok(wire::model_byte(self.model_word()?))
    }

    /// The four bytes at [`wire::MODEL_WORD_AT`], found the same way. It only reads.
    pub fn model_word(&mut self) -> Result<[u8; 4], BootError> {
        self.code_word(wire::MODEL_WORD_AT)
    }

    /// The four bytes at `address` of the code flash, from their CRC-32. It only reads.
    pub(crate) fn code_word(&mut self, address: u32) -> Result<[u8; 4], BootError> {
        Ok(wire::word_of_crc32(self.check(Memory::Code, address, 4)?))
    }

    /// Whether the device says it stays in the bootloader at the next start (`0x81`).
    pub fn stays(&mut self) -> Result<bool, BootError> {
        Self::ask(&mut self.link, &wire::version(), wire::parse_version).map(|version| version.stays())
    }

    /// `0xC3`: the CRC-32 of a range, as the bootloader reads it from the flash.
    pub fn check(&mut self, memory: Memory, address: u32, length: u32) -> Result<u32, BootError> {
        let command = wire::check(memory.number(), address, length)?;
        Self::ask(&mut self.link, &command, wire::parse_check)
    }

    /// Compares `image` with what the flash holds from `address`. It only reads.
    pub fn verify(&mut self, memory: Memory, address: u32, image: &Image) -> Result<Verification, BootError> {
        let flash = self.check(memory, address, image.length())?;
        Ok(Verification { length: image.length(), expected: image.crc(), flash })
    }

    /// Whether the record in force says that the FPGA image is whole; a new record for an
    /// application alone keeps that. With no record it is taken to be whole, because the analyser
    /// came with one; [`Bootloader::fpga_unproven`] says when that may be wrong.
    fn fpga_whole(&mut self) -> Result<bool, BootError> {
        Ok(self.describe()?.record.as_ref().is_none_or(Record::fpga_whole))
    }

    /// Whether [`Bootloader::install`] and [`Bootloader::commit`] would call the FPGA image whole
    /// with nothing to show for it: no record is in force, or it says "whole" of an application
    /// the flash does not hold. An update of both images that stops in that state cannot leave a
    /// record of it, so U38 may be half written. [`Bootloader::update`] compares U38 itself.
    pub fn fpga_unproven(&mut self) -> Result<bool, BootError> {
        let Some(record) = self.describe()?.record else {
            return Ok(true);
        };
        Ok(record.fpga_whole() && !self.holds_recorded(&record)?)
    }

    /// Whether the code flash holds the application `record` describes.
    fn holds_recorded(&mut self, record: &Record) -> Result<bool, BootError> {
        match self.check(Memory::Code, wire::APPLICATION_START, record.length) {
            Ok(crc) => Ok(crc == record.crc),
            // a length no application can have
            Err(BootError::Refused { .. } | BootError::Unbuildable(_)) => Ok(false),
            Err(error) => Err(error),
        }
    }

    /// `0xC4` with this record. The bootloader sums the application in the flash itself and
    /// refuses a record that does not describe it.
    fn commit_record(&mut self, record: &Record) -> Result<(), BootError> {
        let command = wire::commit(record.kind, record.flags, record.length, record.crc)?;
        Self::ask(&mut self.link, &command, |raw| wire::parse_done(wire::COMMIT, raw))
    }

    /// Commits the application that is in the flash already; a file that is not what the flash
    /// holds is refused. What the record in force says about the FPGA image is kept.
    pub fn commit(&mut self, image: &Image, kind: Kind) -> Result<(), BootError> {
        let fpga_whole = self.fpga_whole()?;
        self.commit_record(&kind.record(image, fpga_whole))
    }

    fn erase(&mut self, memory: Memory, address: u32) -> Result<(), BootError> {
        let command = wire::erase(memory.number(), address)?;
        Self::ask(&mut self.link, &command, |raw| wire::parse_done(wire::ERASE, raw))
    }

    /// Writes `image` from `address`: each sector is erased when it is reached, then programmed
    /// a page at a time.
    fn write(
        &mut self,
        memory: Memory,
        start: u32,
        image: &Image,
        progress: &mut dyn FnMut(Progress),
    ) -> Result<(), BootError> {
        let sector = usize::try_from(wire::SECTOR_BYTES).unwrap_or(0x1000);
        let page = usize::try_from(wire::PAGE_BYTES).unwrap_or(0x100);
        let total = image.length();
        let mut address = start;
        for sector_bytes in image.bytes().chunks(sector) {
            progress(Progress::Erase { address });
            self.erase(memory, address)?;
            for page_bytes in sector_bytes.chunks(page) {
                let command = wire::program(memory.number(), address, page_bytes)?;
                Self::ask(&mut self.link, &command, |raw| wire::parse_done(wire::PROGRAM, raw))?;
                address += u32::try_from(page_bytes.len()).unwrap_or(0);
                progress(Progress::Program { done: address - start, total });
            }
        }
        Ok(())
    }

    fn read_back(
        &mut self,
        memory: Memory,
        start: u32,
        image: &Image,
        what: &'static str,
        consequence: &'static str,
    ) -> Result<(), BootError> {
        let check = self.verify(memory, start, image)?;
        if check.matches() {
            Ok(())
        } else {
            Err(BootError::ReadBack { what, expected: check.expected, got: check.flash, consequence })
        }
    }

    /// Writes an application from `0x1000` and checks the whole range. Until all of it is there
    /// the record in force does not match, so the bootloader waits if anything stops.
    fn write_application(
        &mut self,
        image: &Image,
        progress: &mut dyn FnMut(Progress),
    ) -> Result<(), BootError> {
        self.write(Memory::Code, wire::APPLICATION_START, image, progress)?;
        progress(Progress::Check);
        self.read_back(
            Memory::Code,
            wire::APPLICATION_START,
            image,
            "The application in the flash",
            "It was not committed; the bootloader waits, and the update can be run again.",
        )
    }

    /// Installs an application alone: written, checked, and only if it reads back right,
    /// committed. U38 is not looked at; the new record keeps what the old one says about it.
    pub fn install(
        &mut self,
        image: &Image,
        kind: Kind,
        progress: &mut dyn FnMut(Progress),
    ) -> Result<(), BootError> {
        let fpga_whole = self.fpga_whole()?;
        self.write_application(image, progress)?;
        progress(Progress::Commit);
        self.commit_record(&kind.record(image, fpga_whole))
    }

    /// `0x89`: stay in the bootloader at the next start, or start the application.
    pub fn set_boot_selection(&mut self, stay: bool) -> Result<(), BootError> {
        Self::ask(&mut self.link, &wire::boot_selection(stay), |raw| wire::parse_done(wire::BOOT_SELECT, raw))
    }

    /// Replaces the bootloader itself with `new`, a bootloader image of ours.
    ///
    /// Checked here before anything is written: the image is at most one sector, carries our
    /// mark, and has "not set" as its configuration word (anything else could change the chip's
    /// memory split or boot pin); and the application in force does not reach the sector the
    /// new bootloader is staged in. Then the image is programmed into that sector and read back,
    /// and only then `0xC5` is sent: the bootloader checks it again, erases its own sector and
    /// programs it, the first page last. At the end the new bootloader is read back in place.
    ///
    /// **From the erase until the first page is written the analyser has no bootloader of
    /// ours.** If the power goes in that time, the way back is the chip's factory bootloader.
    /// The running bootloader goes on from RAM afterwards; the new one runs from the next start.
    pub fn replace(&mut self, new: &[u8], progress: &mut dyn FnMut(Progress)) -> Result<(), BootError> {
        let image = Image::new(new, wire::BOOTLOADER_BYTES, "bootloader")?;
        if new.get(4..8) != Some(&wire::BOOTLOADER_MARK[..]) {
            return Err(BootError::Image(
                "The file is not a bootloader of ours: it does not carry the mark LGCA at byte 4. Nothing was written."
                    .into(),
            ));
        }
        let word = new
            .get(wire::CONFIGURATION_WORD_AT..wire::CONFIGURATION_WORD_AT + 4)
            .and_then(|bytes| bytes.first_chunk::<4>())
            .map(|bytes| u32::from_le_bytes(*bytes));
        if word != Some(wire::CONFIGURATION_NOT_SET) {
            return Err(BootError::Image(format!(
                "The bootloader file does not hold {:#010x} (\"not set\") as the chip's configuration word at {:#04x}, so installing it could change the chip's memory split or boot pin. Nothing was written.",
                wire::CONFIGURATION_NOT_SET,
                wire::CONFIGURATION_WORD_AT
            )));
        }
        if let Some(record) = self.describe()?.record
            && wire::APPLICATION_START + record.length > wire::STAGED_BOOTLOADER_START
        {
            return Err(BootError::Image(format!(
                "The installed application is {} bytes and reaches the sector at {:#x} where a new bootloader is put first. Nothing was written.",
                record.length,
                wire::STAGED_BOOTLOADER_START
            )));
        }
        self.write(Memory::Code, wire::STAGED_BOOTLOADER_START, &image, progress)?;
        progress(Progress::Check);
        self.read_back(
            Memory::Code,
            wire::STAGED_BOOTLOADER_START,
            &image,
            "The new bootloader, where it is put first,",
            "The bootloader in place was not touched. Run it again.",
        )?;
        progress(Progress::Commit);
        let command = wire::replace(image.length(), image.crc())?;
        Self::ask(&mut self.link, &command, |raw| wire::parse_done(wire::REPLACE, raw))?;
        self.read_back(
            Memory::Code,
            0,
            &image,
            "The bootloader in place",
            "Do NOT unplug or restart the analyser: the old bootloader still runs from memory. Run the replacement again now.",
        )
    }

    /// `0x90`: restart the chip. There is no reply, so success only means it was sent.
    pub fn restart(&mut self) -> Result<(), BootError> {
        Ok(self.link.send(wire::restart().as_bytes())?)
    }
}

#[cfg(test)]
mod tests;
