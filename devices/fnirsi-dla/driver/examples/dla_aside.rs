//! Commands sent while a capture's samples flow, as a second program could send them: whether the
//! firmware refuses each one and the capture still comes whole (#300). It needs an analyser on USB 3
//! with Logica's firmware and a release build of the fast design (`gateware/fast`). No output is
//! switched on.
//!
//! ```text
//! cargo run --release -p logica-fnirsi-dla --example dla_aside -- <channels> <MS/s> [captures] [seconds] [ms] [commands|packets|status|back] [quiet [settle us] [reads]]
//! ```
//!
//! Each of the `captures` (10) takes `seconds` (2). One command is on its way at a time, `0xD3`
//! and `0xDC` 0 in turn, some `ms` (5) after the last and at any moment of a burst: on 2026-12-24
//! the commands followed a burst's end by a fixed time, so that some rates never had the two meet.
//! With 0 ms none is sent: the same capture otherwise, as a control. It exits with a failure when
//! a capture was not whole, a command was not refused with reason 8, or none was sent. Afterwards
//! `dla_fw usb3 leave` and `dla_fw usb3 last` say how often two events met in the firmware.
//!
//! The last word says what is sent: `commands` as above; `packets`, two bytes on the command
//! endpoint that are no command and have no reply; or `status`, the standard status request on
//! endpoint 0, one at a time while the reads wait. So a failure can be put down to an endpoint.
//!
//! `back` sends nothing. It makes the driver take its waiting reads back every `ms` and ask again, in
//! the middle of the stream: the driver does that before it speaks to a quiet stream, which may begin
//! at that moment. A right capture says that no sample was lost by it; `cut off` counts the reads that
//! had brought a part of theirs, without which the run says little. It needs a capture (1 to 32 channels).
//!
//! `quiet` sends each only while the computer asks for nothing of the stream: no new read is queued,
//! the queued ones finish, nothing happens for `settle us` (300), then the command goes and its reply
//! is taken, and only then are reads queued again. The analyser keeps what comes meanwhile, in the
//! DDR3 with a design that has it; what did not fit is in the capture's notes, which make it WRONG. It
//! says how long the stream was not asked for. `reads` is how many reads wait at once (the driver's
//! number): with its 256 reads of 4 KiB a command waits some 40 ms at 10 MS/s until they are through,
//! and few commands fit into a run; 32 make that 5 ms.
//!
//! With 0 channels the stream is the firmware's own test pattern, as fast as the computer takes it
//! and without the FPGA: `captures` of 256 MiB each; the rate and `seconds` are not used.
//!
//! It stops at the first capture with a failed transfer and says which endpoint failed first,
//! what was on its way then, and what the other endpoints did in the 300 ms after it. On
//! 2026-12-25 further captures after a failure ended with an analyser that answered nothing;
//! `dla_fw recover` tries to bring that back.

mod common;

use std::collections::HashMap;
use std::process::ExitCode;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use logica_device::{
    CaptureConfig, CaptureMode, ControlRequest, Device, DeviceError, StopSignal, TransferDone, Transport,
    VirtualDriver,
};
use logica_fnirsi_dla::FnirsiDlaEngineDriver;
use logica_fnirsi_dla::boot::{Link, UsbLink};
use logica_fnirsi_dla::boot_wire::{COMMAND_ENDPOINT, REPLY_ENDPOINT};
use logica_fnirsi_dla::capture::OurAnalyser;
use logica_fnirsi_dla::find;
use logica_fnirsi_dla::ours::Firmware;
use logica_fnirsi_dla::ours_wire as wire;

use common::Edges;

/// Up to so much more than asked is between two commands, so that they meet a burst anywhere.
const SPREAD_US: u64 = 200;
/// So much of a stream has come before the first command.
const UNDER_WAY: usize = 1 << 20;
const REFUSED_RELAYING: u8 = 8;
/// So long the other transfers are watched after one failed.
const WATCHED: Duration = Duration::from_millis(300);

#[derive(Debug, Default, Clone, PartialEq, Eq)]
struct Tally {
    sent: u32,
    refused: u32,
    /// Replies that were not the refusal, by their first bytes.
    others: Vec<Vec<u8>>,
    failure: Option<Failure>,
    pauses: Pauses,
    /// The reads that were taken back with a part of theirs.
    cut: usize,
}

/// How long a stream was not asked for in the quiet mode, and how long the queued reads took before.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
struct Pauses {
    times: u32,
    all: Duration,
    longest: Duration,
    longest_drain: Duration,
}

impl Pauses {
    fn show(&self) {
        if self.times > 0 {
            println!(
                "  the stream was not asked for {} times, {:.3} ms on average, {:.3} ms at most; the reads queued before took up to {:.1} ms",
                self.times,
                self.all.as_secs_f64() * 1e3 / f64::from(self.times),
                self.longest.as_secs_f64() * 1e3,
                self.longest_drain.as_secs_f64() * 1e3,
            );
        }
    }
}

/// Where the quiet mode is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    /// Reads are queued as the driver asks.
    Open,
    /// New reads are held back since then, and the queued ones finish.
    Draining(Instant),
    /// None is queued; the command is on its way.
    Paused,
}

/// The quiet mode's part: the reads of the stream.
#[derive(Debug)]
struct Quiet {
    settle: Duration,
    phase: Phase,
    /// The stream's reads that wait at the computer, by the ids the driver has for them.
    queued: HashMap<u64, u64>,
    /// The lengths of those held back, and the ids the driver was given for them.
    held: Vec<(u64, usize)>,
    next_held: u64,
    /// When the last read of the stream finished.
    last_read: Instant,
}

/// The ids given for reads that are held back are from here on, away from the transport's.
const HELD_IDS: u64 = 1 << 63;

impl Quiet {
    fn new(settle: Duration) -> Self {
        Self {
            settle,
            phase: Phase::Open,
            queued: HashMap::new(),
            held: Vec::new(),
            next_held: HELD_IDS,
            last_read: Instant::now(),
        }
    }

    /// A command is due: whether nothing of the stream is asked for, so that it may go now.
    fn silent(&mut self) -> bool {
        if self.phase == Phase::Open {
            self.phase = Phase::Draining(Instant::now());
        }
        self.queued.is_empty()
    }
}

/// What is sent beside the stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Traffic {
    Commands,
    Packets,
    Status,
    /// Nothing: the driver takes its reads back.
    Back,
}

impl Traffic {
    fn named(word: &str) -> Option<Self> {
        Some(match word {
            "commands" => Self::Commands,
            "packets" => Self::Packets,
            "status" => Self::Status,
            "back" => Self::Back,
            _ => return None,
        })
    }
}

/// Two bytes the firmware takes for no command: it changes nothing and does not reply.
const NO_COMMAND: [u8; 2] = [0, 0];

/// The first transfer that failed, and what went on around it.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
struct Failure {
    endpoint: Option<u8>,
    said: String,
    streamed: usize,
    /// Where the quiet mode was, and the reads of the stream that were queued.
    quiet: Option<(Phase, usize)>,
    /// Since the last command was sent, if there was one.
    since_command: Option<Duration>,
    /// Whether the last command had not been taken yet, and its reply not come.
    command_out: bool,
    reply_out: bool,
    /// What came of the transfers that still waited: when, and what.
    after: Vec<(Duration, String)>,
    /// What came of starting the endpoints again.
    restarted: Vec<String>,
}

fn endpoint_name(endpoint: Option<u8>) -> String {
    match endpoint {
        Some(wire::STREAM_ENDPOINT) => "0x81, the stream".into(),
        Some(COMMAND_ENDPOINT) => "0x02, a command".into(),
        Some(0) => "0x00, a status request".into(),
        Some(REPLY_ENDPOINT) => "0x82, a reply".into(),
        Some(other) => format!("{other:#04x}"),
        None => "one the transport does not name".into(),
    }
}

impl Failure {
    fn show(&self) {
        println!(
            "  first to fail: endpoint {}, {} bytes into the stream",
            endpoint_name(self.endpoint),
            self.streamed
        );
        println!("    {}", self.said);
        if let Some((phase, queued)) = self.quiet {
            let phase = match phase {
                Phase::Open => "nothing was held back",
                Phase::Draining(_) => "the queued reads were to finish",
                Phase::Paused => "the stream was not asked for",
            };
            println!("  {phase}; {queued} reads of the stream were queued");
        }
        match self.since_command {
            None => println!("  nothing had been sent beside it"),
            Some(since) => println!(
                "  last one sent {:.2} ms before; {}, {}",
                since.as_secs_f64() * 1e3,
                if self.command_out { "not taken yet" } else { "taken" },
                if self.reply_out { "no reply yet" } else { "its reply had come" }
            ),
        }
        for (at, what) in &self.after {
            println!("  {:.2} ms after it: {what}", at.as_secs_f64() * 1e3);
        }
        println!("  endpoints started again: {}", self.restarted.join(", "));
    }
}

/// A transport that sends commands of its own between a stream's reads.
struct Aside<T: Transport> {
    usb: T,
    tally: Arc<Mutex<Tally>>,
    streamed: usize,
    out: Option<u64>,
    reply: Option<u64>,
    code: u8,
    /// The time between two commands; `None` sends none.
    every: Option<Duration>,
    traffic: Traffic,
    sent_at: Option<Instant>,
    first_failed: Option<u8>,
    due: Instant,
    random: u64,
    quiet: Option<Quiet>,
}

impl<T: Transport> Aside<T> {
    fn new(usb: T, tally: Arc<Mutex<Tally>>, every: Option<Duration>, traffic: Traffic) -> Self {
        Self {
            usb,
            tally,
            streamed: 0,
            out: None,
            reply: None,
            code: 0,
            every,
            traffic,
            sent_at: None,
            first_failed: None,
            due: Instant::now(),
            random: 0x9E37_79B9,
            quiet: None,
        }
    }

    /// Sends only while the stream is not asked for ([`Quiet`]).
    fn quietly(mut self, settle: Option<Duration>) -> Self {
        self.quiet = settle.map(Quiet::new);
        self
    }

    /// The command and its reply are through: the reads that were held back go.
    fn ask_again(&mut self) -> Result<(), DeviceError> {
        let Some(quiet) = &mut self.quiet else { return Ok(()) };
        if quiet.phase != Phase::Paused || self.out.is_some() || self.reply.is_some() {
            return Ok(());
        }
        for (promised, length) in quiet.held.drain(..) {
            let id = self.usb.submit_bulk_in(wire::STREAM_ENDPOINT, length)?;
            quiet.queued.insert(id, promised);
        }
        quiet.phase = Phase::Open;
        let paused = quiet.last_read.elapsed();
        let pauses = &mut self.tally.lock().unwrap().pauses;
        pauses.times += 1;
        pauses.all += paused;
        pauses.longest = pauses.longest.max(paused);
        Ok(())
    }

    fn command(&mut self) -> Result<(), DeviceError> {
        let Some(every) = self.every else { return Ok(()) };
        let idle = self.out.is_none() && self.reply.is_none() && self.traffic != Traffic::Back;
        if self.streamed < UNDER_WAY || !idle || Instant::now() < self.due {
            return Ok(());
        }
        if let Some(quiet) = &mut self.quiet {
            // the reads held back for the last command go first, or a reply that takes longer than the pace
            // would keep the stream from being asked for at all
            if quiet.phase == Phase::Paused || !quiet.silent() {
                return Ok(());
            }
            while quiet.last_read.elapsed() < quiet.settle {
                std::hint::spin_loop();
            }
            if let Phase::Draining(since) = quiet.phase {
                let drain = quiet.last_read.saturating_duration_since(since);
                let longest = &mut self.tally.lock().unwrap().pauses.longest_drain;
                *longest = drain.max(*longest);
            }
            quiet.phase = Phase::Paused;
            return self.send(every);
        }
        self.random ^= self.random << 13;
        self.random ^= self.random >> 7;
        self.random ^= self.random << 17;
        let from = Instant::now();
        let wait = Duration::from_micros((self.random >> 16) % SPREAD_US);
        while from.elapsed() < wait {
            std::hint::spin_loop();
        }
        self.send(every)
    }

    fn send(&mut self, every: Duration) -> Result<(), DeviceError> {
        if self.traffic == Traffic::Status {
            return self.status(every);
        }
        let mut tally = self.tally.lock().unwrap();
        let command = if self.traffic == Traffic::Packets {
            NO_COMMAND.to_vec()
        } else if tally.sent.is_multiple_of(2) {
            wire::read_ports().to_vec()
        } else {
            wire::hspi_read().to_vec()
        };
        self.code = command[1];
        self.out = Some(self.usb.submit_bulk_out(COMMAND_ENDPOINT, command)?);
        if self.traffic == Traffic::Commands {
            self.reply = Some(self.usb.submit_bulk_in(REPLY_ENDPOINT, 1024)?);
        }
        tally.sent += 1;
        let now = Instant::now();
        (self.sent_at, self.due) = (Some(now), now + every);
        Ok(())
    }

    /// Whether the driver is to believe that nothing comes, until it takes its reads back.
    fn acts_quiet(&self) -> bool {
        self.traffic == Traffic::Back
            && self.every.is_some()
            && self.streamed >= UNDER_WAY
            && Instant::now() >= self.due
    }

    /// Asks for the status on endpoint 0 and waits for it.
    fn status(&mut self, every: Duration) -> Result<(), DeviceError> {
        let request = ControlRequest { request_type: 0x80, request: 0, value: 0, index: 0 };
        self.tally.lock().unwrap().sent += 1;
        self.sent_at = Some(Instant::now());
        if let Err(error) = self.usb.control_in(request, 2, Duration::from_secs(1)) {
            self.failed(&error, Some(0));
            return Err(error);
        }
        self.tally.lock().unwrap().refused += 1;
        self.due = Instant::now() + every;
        Ok(())
    }

    /// Notes the first transfer that failed and watches what else was on its way.
    fn failed(&mut self, error: &DeviceError, endpoint: Option<u8>) {
        let from = Instant::now();
        let mut failure = Failure {
            endpoint,
            said: error.0.clone(),
            streamed: self.streamed,
            since_command: self.sent_at.map(|at| at.elapsed()),
            command_out: self.out.is_some(),
            reply_out: self.reply.is_some(),
            quiet: self.quiet.as_ref().map(|quiet| (quiet.phase, quiet.queued.len())),
            ..Failure::default()
        };
        let (mut bytes, mut reads, mut last) = (0, 0u32, Duration::ZERO);
        let mut failures: Vec<(Option<u8>, u32)> = Vec::new();
        while from.elapsed() < WATCHED {
            match self.usb.reap(WATCHED.saturating_sub(from.elapsed())) {
                Ok(Some(done)) if self.out == Some(done.id) => {
                    self.out = None;
                    failure.after.push((from.elapsed(), "the command was taken".into()));
                }
                Ok(Some(done)) if self.reply == Some(done.id) => {
                    self.reply = None;
                    let start: Vec<u8> = done.data.iter().copied().take(4).collect();
                    failure.after.push((from.elapsed(), format!("the reply came: {start:02x?}")));
                }
                Ok(Some(done)) => {
                    (bytes, reads, last) = (bytes + done.data.len(), reads + 1, from.elapsed());
                }
                Ok(None) => break,
                Err(error) => {
                    let Some(endpoint) = self.usb.failed_endpoint() else { break };
                    // many reads of the stream wait, and fail one after another
                    match failures.iter_mut().find(|(failed, _)| *failed == Some(endpoint)) {
                        Some((_, times)) => *times += 1,
                        None => {
                            failures.push((Some(endpoint), 1));
                            failure.after.push((from.elapsed(), error.0));
                        }
                    }
                }
            }
        }
        for (endpoint, times) in failures.iter().filter(|(_, times)| *times > 1) {
            failure
                .after
                .push((from.elapsed(), format!("{times} such on endpoint {}", endpoint_name(*endpoint))));
        }
        if reads > 0 {
            failure
                .after
                .push((last, format!("the last of {reads} more reads of the stream, {bytes} bytes in all")));
        }
        for (waits, endpoint, what) in
            [(self.out, COMMAND_ENDPOINT, "the command"), (self.reply, REPLY_ENDPOINT, "the reply")]
        {
            let failed = failure.endpoint == Some(endpoint)
                || failures.iter().any(|(failed, _)| *failed == Some(endpoint));
            if waits.is_some() && !failed {
                failure.after.push((from.elapsed(), format!("{what} was still waited for")));
            }
        }
        self.first_failed = failure.endpoint;
        self.tally.lock().unwrap().failure.get_or_insert(failure);
    }

    /// Whether a finished transfer is one of its own.
    fn mine(&mut self, done: &TransferDone) -> bool {
        if self.out.take_if(|id| *id == done.id).is_some() {
            if self.traffic == Traffic::Packets {
                self.tally.lock().unwrap().refused += 1;
            }
            return true;
        }
        if self.reply.take_if(|id| *id == done.id).is_none() {
            return false;
        }
        let mut tally = self.tally.lock().unwrap();
        if done.data.get(1..4) == Some(&[self.code, 0, REFUSED_RELAYING]) {
            tally.refused += 1;
        } else {
            tally.others.push(done.data.iter().copied().take(8).collect());
        }
        true
    }
}

impl<T: Transport> Transport for Aside<T> {
    fn gone(&mut self) -> bool {
        self.usb.gone()
    }

    fn control_in(
        &mut self,
        request: ControlRequest,
        length: usize,
        timeout: Duration,
    ) -> Result<Vec<u8>, DeviceError> {
        self.usb.control_in(request, length, timeout)
    }

    fn control_out(
        &mut self,
        request: ControlRequest,
        data: &[u8],
        timeout: Duration,
    ) -> Result<(), DeviceError> {
        self.usb.control_out(request, data, timeout)
    }

    fn submit_bulk_in(&mut self, endpoint: u8, length: usize) -> Result<u64, DeviceError> {
        let Some(quiet) = self.quiet.as_mut().filter(|_| endpoint == wire::STREAM_ENDPOINT) else {
            return self.usb.submit_bulk_in(endpoint, length);
        };
        if quiet.phase == Phase::Open {
            let id = self.usb.submit_bulk_in(endpoint, length)?;
            quiet.queued.insert(id, id);
            return Ok(id);
        }
        let promised = quiet.next_held;
        quiet.next_held += 1;
        quiet.held.push((promised, length));
        Ok(promised)
    }

    fn submit_bulk_out(&mut self, endpoint: u8, data: Vec<u8>) -> Result<u64, DeviceError> {
        self.usb.submit_bulk_out(endpoint, data)
    }

    fn reap(&mut self, timeout: Duration) -> Result<Option<TransferDone>, DeviceError> {
        let from = Instant::now();
        loop {
            if self.acts_quiet() {
                return Ok(None);
            }
            self.command()?;
            self.ask_again()?;
            let mut done = match self.usb.reap(timeout.saturating_sub(from.elapsed())) {
                Ok(Some(done)) => done,
                Ok(None) => return Ok(None),
                Err(error) => {
                    self.failed(&error, self.usb.failed_endpoint());
                    return Err(error);
                }
            };
            if !self.mine(&done) {
                if let Some(quiet) = &mut self.quiet
                    && let Some(promised) = quiet.queued.remove(&done.id)
                {
                    done.id = promised;
                    quiet.last_read = Instant::now();
                }
                // the replies to the driver's own commands are shorter
                if done.data.len() >= wire::STREAM_PACKET {
                    self.streamed += done.data.len();
                }
                return Ok(Some(done));
            }
        }
    }

    fn failed_endpoint(&self) -> Option<u8> {
        // not that of a transfer that failed while the others were watched
        self.first_failed
    }

    fn take_failed(&mut self) -> Vec<u8> {
        self.usb.take_failed()
    }

    fn cancel_all(&mut self) {
        // the stream is over, and with it the commands beside it
        (self.streamed, self.out, self.reply, self.sent_at) = (0, None, None, None);
        if let Some(quiet) = &mut self.quiet {
            *quiet = Quiet::new(quiet.settle);
        }
        self.usb.cancel_all();
    }

    fn take_back(&mut self, endpoint: u8) -> Result<Vec<TransferDone>, DeviceError> {
        let back = self.usb.take_back(endpoint)?;
        self.streamed += back.iter().map(|done| done.data.len()).sum::<usize>();
        self.due = Instant::now() + self.every.unwrap_or_default();
        let mut tally = self.tally.lock().unwrap();
        (tally.sent, tally.refused) = (tally.sent + 1, tally.refused + 1);
        tally.cut +=
            back.iter().filter(|done| !done.data.len().is_multiple_of(4 * wire::STREAM_PACKET)).count();
        Ok(back)
    }

    fn clear_halt(&mut self, endpoint: u8) -> Result<(), DeviceError> {
        let cleared = self.usb.clear_halt(endpoint);
        if let Some(failure) = &mut self.tally.lock().unwrap().failure {
            let said = cleared.as_ref().map_or_else(|error| format!("no ({})", error.0), |()| "yes".into());
            failure.restarted.push(format!("{endpoint:#04x} {said}"));
        }
        cleared
    }

    fn port_path(&self) -> Option<String> {
        self.usb.port_path()
    }

    fn link_speed(&self) -> Option<String> {
        self.usb.link_speed()
    }
}

/// The firmware's test pattern instead of a capture: neither the FPGA nor its link has a part.
fn test_pattern<L: Link>(
    firmware: &mut Firmware<L>,
    tally: &Mutex<Tally>,
    streams: u32,
    sends: bool,
) -> Result<bool, String> {
    const BURSTS: u32 = 65_536;
    const PACKETS: u8 = 4;
    let burst = usize::from(PACKETS) * wire::STREAM_PACKET;
    for stream in 1..=streams {
        *tally.lock().unwrap() = Tally::default();
        let (mut number, mut wrong) = (0, 0u32);
        let outcome = firmware.stream_test(PACKETS, BURSTS, &mut |piece| {
            for one in piece.chunks(burst) {
                wrong += u32::from(wire::check_stream_burst(one, number).is_some());
                number += 1;
            }
        });
        let Tally { sent, refused, others, failure, pauses, .. } = tally.lock().unwrap().clone();
        let good = outcome.is_ok() && wrong == 0 && (sent > 0) == sends;
        let said = outcome.map_or_else(|error| error.to_string(), |_| "whole".into());
        println!(
            "{} stream {stream}: {said}; {number} of {BURSTS} bursts, {wrong} wrong; {sent} sent beside it, {refused} taken or refused, {} answered otherwise",
            if good { "right" } else { "WRONG" },
            others.len()
        );
        pauses.show();
        if let Some(failure) = failure {
            failure.show();
        }
        if !good {
            return Ok(false);
        }
    }
    Ok(true)
}

/// The quiet mode's settling time, when it is asked for, and how many reads wait at once.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
struct Quietly {
    settle: Option<Duration>,
    reads: Option<usize>,
}

impl Quietly {
    /// From the words after the kind of traffic. `None` when they say nothing known.
    fn from_words(words: &[String]) -> Option<Self> {
        let number = |at: usize, usual: Option<u32>| match words.get(at) {
            None => Some(usual),
            Some(word) => word.parse().ok().map(Some),
        };
        match words.first().map(String::as_str) {
            None => Some(Self::default()),
            Some("quiet") if words.len() <= 3 => Some(Self {
                settle: number(1, Some(300))?.map(|us| Duration::from_micros(us.into())),
                reads: number(2, None)?.map(|reads| reads as usize),
            }),
            Some(_) => None,
        }
    }
}

fn run(
    channels: u32,
    rate_hz: f64,
    captures: u32,
    seconds: f64,
    every: Option<Duration>,
    traffic: Traffic,
    quietly: Quietly,
) -> Result<bool, String> {
    if channels == 0 && traffic == Traffic::Back {
        return Err("The driver speaks to a capture only, not to the test pattern: give channels.".into());
    }
    find::only().map_err(|error| error.0)?;
    let listed = FnirsiDlaEngineDriver.enumerate();
    let info = listed.into_iter().next().ok_or("No FNIRSI DLA is connected.")?;
    let usb = find::open_only().map_err(|error| error.0)?.ok_or("It cannot be opened.")?;
    let tally = Arc::new(Mutex::new(Tally::default()));
    let settle = quietly.settle.filter(|_| traffic != Traffic::Back);
    let mut link = UsbLink::new(Aside::new(usb, Arc::clone(&tally), every, traffic).quietly(settle));
    if let Some(reads) = quietly.reads {
        link = link.with_reads_waiting(reads);
    }
    let mut firmware = Firmware::identify(link).map_err(|error| error.to_string())?;
    if channels == 0 {
        return test_pattern(&mut firmware, &tally, captures, every.is_some());
    }
    // as the app opens it, which switches the outputs off
    let mut device = OurAnalyser::opened(firmware, info).with_outputs().map_err(|error| error.0)?;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let samples = (rate_hz * seconds) as u64;
    let config = CaptureConfig {
        channels: (0..channels).collect(),
        sample_rate_hz: rate_hz,
        samples,
        mode: CaptureMode::Stream,
        threshold_volts: None,
        trigger: None,
    };
    device.configure(&config).map_err(|error| error.0)?;
    let mut right = true;
    for capture in 1..=captures {
        *tally.lock().unwrap() = Tally::default();
        let mut sink = Edges::keeping(0);
        let outcome = device.run(&mut sink, &StopSignal::new());
        let notes: Vec<&String> =
            sink.notes.iter().filter(|note| !note.starts_with("The capture ended at the")).collect();
        let Tally { sent, refused, others, failure, pauses, cut } = tally.lock().unwrap().clone();
        let whole = outcome.as_ref().is_ok_and(|outcome| outcome.samples == samples && !outcome.stopped);
        // the last command may have no reply yet when the stream is over
        let good = whole
            && notes.is_empty()
            && others.is_empty()
            && (sent > 0) == every.is_some()
            && refused + 1 >= sent;
        right &= good;
        let said = match outcome {
            Ok(outcome) => format!("{} of {samples} samples", outcome.samples),
            Err(error) => error.0,
        };
        println!(
            "{} capture {capture}: {said}; {sent} sent beside it, {refused} taken or refused as they should, others {others:02x?}, notes {notes:?}",
            if good { "right" } else { "WRONG" }
        );
        pauses.show();
        if traffic == Traffic::Back {
            println!("  the waiting reads were taken back {sent} times, {cut} of them cut off");
        }
        if let Some(failure) = failure {
            failure.show();
            println!("Stopped after the first failed transfer, {} of {captures} captures run.", capture);
            break;
        }
    }
    device.close();
    Ok(right)
}

fn main() -> ExitCode {
    let words: Vec<String> = std::env::args().skip(1).collect();
    let number = |at: usize| words.get(at).and_then(|word| word.parse::<f64>().ok());
    let (Some(channels), Some(rate)) = (words.first().and_then(|word| word.parse().ok()), number(1)) else {
        println!(
            "Usage: dla_aside <channels 1 to 32, or 0> <MS/s> [captures] [seconds] [ms between commands, 0: none] [commands|packets|status|back] [quiet [settle us] [reads waiting]]"
        );
        return ExitCode::FAILURE;
    };
    let Some(traffic) = words.get(5).map_or(Some(Traffic::Commands), |word| Traffic::named(word)) else {
        println!("The sixth word is commands, packets, status or back.");
        return ExitCode::FAILURE;
    };
    let Some(quietly) = Quietly::from_words(words.get(6..).unwrap_or_default()) else {
        println!("After that comes nothing, or quiet with the settling time in us and the reads that wait.");
        return ExitCode::FAILURE;
    };
    let captures = words.get(2).and_then(|word| word.parse().ok()).unwrap_or(10);
    let every = number(4).unwrap_or(5.0);
    let every = (every > 0.0).then(|| Duration::from_secs_f64(every / 1e3));
    match run(channels, rate * 1e6, captures, number(3).unwrap_or(2.0), every, traffic, quietly) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(error) => {
            println!("{error}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wire::STREAM_ENDPOINT;

    /// Finishes every transfer at once: a stream's read with a burst, a reply with `answer`.
    #[derive(Default)]
    struct Fake {
        next: u64,
        done: std::collections::VecDeque<TransferDone>,
        answer: Vec<u8>,
        cancelled: bool,
        /// The transfer that fails, and the endpoint it was on.
        fails: Option<(u64, u8)>,
        failed: Option<u8>,
    }

    impl Transport for Fake {
        fn gone(&mut self) -> bool {
            false
        }

        fn control_in(&mut self, _: ControlRequest, _: usize, _: Duration) -> Result<Vec<u8>, DeviceError> {
            Ok(Vec::new())
        }

        fn control_out(&mut self, _: ControlRequest, _: &[u8], _: Duration) -> Result<(), DeviceError> {
            Ok(())
        }

        fn submit_bulk_in(&mut self, endpoint: u8, length: usize) -> Result<u64, DeviceError> {
            let data = if endpoint == STREAM_ENDPOINT { vec![0; length] } else { self.answer.clone() };
            self.next += 1;
            self.done.push_back(TransferDone { id: self.next, data });
            Ok(self.next)
        }

        fn submit_bulk_out(&mut self, _: u8, data: Vec<u8>) -> Result<u64, DeviceError> {
            // answered as the firmware does: with the command's code
            self.answer[1] = data[1];
            self.next += 1;
            self.done.push_back(TransferDone { id: self.next, data: Vec::new() });
            Ok(self.next)
        }

        fn reap(&mut self, _: Duration) -> Result<Option<TransferDone>, DeviceError> {
            self.failed = None;
            let done = self.done.pop_front();
            if let (Some(done), Some((id, endpoint))) = (&done, self.fails)
                && done.id == id
            {
                self.failed = Some(endpoint);
                return Err(DeviceError::new("Not responding."));
            }
            Ok(done)
        }

        fn failed_endpoint(&self) -> Option<u8> {
            self.failed
        }

        fn cancel_all(&mut self) {
            self.done.clear();
            self.cancelled = true;
        }

        fn take_back(&mut self, _: u8) -> Result<Vec<TransferDone>, DeviceError> {
            Ok(self.done.drain(..).collect())
        }
    }

    const PACE: Option<Duration> = Some(Duration::from_millis(5));

    /// Reads `bytes` of a stream, and gives what the commands beside it came to.
    fn beside(answer: &[u8], bytes: usize) -> Tally {
        paced(answer, bytes, PACE, Traffic::Commands)
    }

    fn paced(answer: &[u8], bytes: usize, every: Option<Duration>, traffic: Traffic) -> Tally {
        let tally = Arc::new(Mutex::new(Tally::default()));
        let fake = Fake { answer: answer.to_vec(), ..Fake::default() };
        let mut usb = Aside::new(fake, Arc::clone(&tally), every, traffic);
        let mut read = 0;
        while read < bytes {
            let id = usb.submit_bulk_in(STREAM_ENDPOINT, 1 << 16).unwrap();
            let done = usb.reap(Duration::from_secs(1)).unwrap().unwrap();
            assert_eq!((done.id, done.data.len()), (id, 1 << 16), "the driver sees only its own");
            read += done.data.len();
        }
        // what is still on its way comes with the next look
        assert!(usb.reap(Duration::ZERO).unwrap().is_none());
        usb.cancel_all();
        assert!(usb.usb.cancelled && usb.streamed == 0);
        tally.lock().unwrap().clone()
    }

    #[test]
    fn commands_go_only_into_a_stream_that_is_under_way_and_their_replies_stay_here() {
        assert_eq!(beside(&[0x0A, 0, 0, 8, 0], UNDER_WAY / 2), Tally::default());
        let tally = beside(&[0x0A, 0, 0, 8, 0], 2 * UNDER_WAY);
        assert!(tally.sent > 0 && tally.refused == tally.sent && tally.others.is_empty(), "{tally:?}");
    }

    #[test]
    fn with_no_pace_no_command_is_sent() {
        assert_eq!(paced(&[0x0A, 0, 0, 8, 0], 2 * UNDER_WAY, None, Traffic::Commands), Tally::default());
    }

    #[test]
    fn packets_and_status_requests_wait_for_no_reply() {
        for traffic in [Traffic::Packets, Traffic::Status] {
            let tally = paced(&[0xEE; 4], 2 * UNDER_WAY, PACE, traffic);
            assert!(tally.sent > 0 && tally.refused == tally.sent && tally.others.is_empty(), "{tally:?}");
        }
        assert!(Traffic::named("packets").is_some() && Traffic::named("5").is_none());
    }

    #[test]
    fn a_stream_acts_quiet_until_the_driver_takes_its_reads_back() {
        let tally = Arc::new(Mutex::new(Tally::default()));
        let mut usb = Aside::new(Fake::default(), Arc::clone(&tally), PACE, Traffic::Back);
        while usb.streamed < UNDER_WAY {
            usb.submit_bulk_in(STREAM_ENDPOINT, 1 << 16).unwrap();
            assert!(usb.reap(Duration::ZERO).unwrap().is_some());
        }
        usb.submit_bulk_in(STREAM_ENDPOINT, 1024).unwrap();
        for _ in 0..3 {
            assert_eq!(usb.reap(Duration::ZERO).unwrap(), None, "though a read has finished");
        }
        assert_eq!(usb.take_back(STREAM_ENDPOINT).unwrap().len(), 1);
        usb.submit_bulk_in(STREAM_ENDPOINT, 1024).unwrap();
        assert!(usb.reap(Duration::ZERO).unwrap().is_some(), "the stream goes on");
        let tally = tally.lock().unwrap().clone();
        assert_eq!((tally.sent, tally.refused, tally.cut), (1, 1, 1));
        assert!(Traffic::named("back").is_some());
    }

    #[test]
    fn the_first_failure_names_its_endpoint_and_what_was_on_its_way() {
        // the stream's reads are the transfers 1 to 16, the command 17 and its reply 18
        let reads = (UNDER_WAY >> 16) as u64;
        for (id, endpoint) in [(reads + 1, COMMAND_ENDPOINT), (reads + 2, REPLY_ENDPOINT)] {
            let tally = Arc::new(Mutex::new(Tally::default()));
            let answer = vec![0x0A, 0, 0, 8, 0];
            let fake = Fake { answer, fails: Some((id, endpoint)), ..Fake::default() };
            let mut usb = Aside::new(fake, Arc::clone(&tally), PACE, Traffic::Commands);
            for _ in 0..reads {
                usb.submit_bulk_in(STREAM_ENDPOINT, 1 << 16).unwrap();
                usb.reap(Duration::from_secs(1)).unwrap().unwrap();
            }
            assert!(usb.reap(Duration::from_millis(1)).is_err());
            assert_eq!(usb.failed_endpoint(), Some(endpoint));
            usb.cancel_all();
            usb.clear_halt(STREAM_ENDPOINT).unwrap();
            let failure = tally.lock().unwrap().failure.clone().expect("a failure was noted");
            assert_eq!((failure.endpoint, failure.streamed), (Some(endpoint), UNDER_WAY));
            assert!(failure.since_command.is_some() && failure.reply_out);
            assert_eq!(failure.command_out, endpoint == COMMAND_ENDPOINT);
            assert_eq!(
                failure.after.iter().any(|(_, what)| what.contains("the reply came")),
                failure.command_out
            );
            assert!(!failure.after.iter().any(|(_, what)| what.contains("waited for")));
            assert_eq!(failure.restarted, ["0x81 yes"]);
        }
    }

    /// Counts what is asked for of the stream whenever something is sent beside it.
    #[derive(Default)]
    struct Watched {
        fake: Fake,
        reads: std::collections::HashSet<u64>,
        sent_with: Vec<usize>,
        lengths: usize,
        /// `lengths` at the last command.
        lengths_then: Option<usize>,
    }

    impl Watched {
        fn sent(&mut self) {
            self.sent_with.push(self.reads.len());
            let then = self.lengths_then.replace(self.lengths);
            assert_ne!(then, Some(self.lengths), "the stream is asked for between two commands");
        }
    }

    impl Transport for Watched {
        fn gone(&mut self) -> bool {
            false
        }

        fn control_in(&mut self, a: ControlRequest, b: usize, c: Duration) -> Result<Vec<u8>, DeviceError> {
            self.sent();
            self.fake.control_in(a, b, c)
        }
        fn control_out(&mut self, _: ControlRequest, _: &[u8], _: Duration) -> Result<(), DeviceError> {
            Ok(())
        }
        fn submit_bulk_in(&mut self, endpoint: u8, length: usize) -> Result<u64, DeviceError> {
            let id = self.fake.submit_bulk_in(endpoint, length)?;
            if endpoint == STREAM_ENDPOINT {
                assert!(self.reads.insert(id));
                self.lengths += length;
            }
            Ok(id)
        }
        fn submit_bulk_out(&mut self, endpoint: u8, data: Vec<u8>) -> Result<u64, DeviceError> {
            self.sent();
            self.fake.submit_bulk_out(endpoint, data)
        }
        fn reap(&mut self, timeout: Duration) -> Result<Option<TransferDone>, DeviceError> {
            let done = self.fake.reap(timeout)?;
            if let Some(done) = &done {
                self.reads.remove(&done.id);
            }
            Ok(done)
        }
        fn cancel_all(&mut self) {
            self.reads.clear();
            self.fake.cancel_all();
        }
    }

    #[test]
    fn quietly_nothing_is_sent_while_the_stream_is_asked_for_and_no_read_is_lost() {
        const READ: usize = 1 << 14;
        for traffic in [Traffic::Commands, Traffic::Packets, Traffic::Status] {
            let tally = Arc::new(Mutex::new(Tally::default()));
            let fake = Fake { answer: vec![0x0A, 0, 0, 8, 0], ..Fake::default() };
            let watched = Watched { fake, ..Watched::default() };
            let settle = Duration::from_micros(50);
            // the next command is always due by the time the last one is through
            let pace = Some(Duration::ZERO);
            let mut usb = Aside::new(watched, Arc::clone(&tally), pace, traffic).quietly(Some(settle));
            // as the driver reads: eight at a time, and each finished one is followed by another
            let (mut waits, mut asked) = (std::collections::VecDeque::new(), 0);
            for _ in 0..4 * UNDER_WAY / READ {
                while waits.len() < 8 {
                    waits.push_back(usb.submit_bulk_in(STREAM_ENDPOINT, READ).unwrap());
                    asked += READ;
                }
                let done = usb.reap(Duration::from_secs(1)).unwrap().unwrap();
                assert_eq!(Some(done.id), waits.pop_front(), "{traffic:?}: in order, by the driver's ids");
            }
            let held: usize = usb.quiet.as_ref().unwrap().held.iter().map(|&(_, length)| length).sum();
            assert_eq!(usb.usb.lengths + held, asked, "{traffic:?}");
            assert!(usb.usb.sent_with.len() > 10, "{traffic:?}: {:?}", usb.usb.sent_with);
            assert!(usb.usb.sent_with.iter().all(|&reads| reads == 0), "{:?}", usb.usb.sent_with);
            let tally = tally.lock().unwrap().clone();
            assert!(tally.refused + 1 >= tally.sent && tally.others.is_empty(), "{tally:?}");
            assert!(tally.pauses.times + 1 >= tally.sent && tally.pauses.longest >= settle, "{tally:?}");
        }
    }

    #[test]
    fn a_stream_that_is_cancelled_in_a_pause_leaves_nothing_held_for_the_next() {
        let tally = Arc::new(Mutex::new(Tally::default()));
        let fake = Fake { answer: vec![0x0A, 0, 0, 8, 0], ..Fake::default() };
        let mut usb = Aside::new(fake, tally, PACE, Traffic::Commands).quietly(Some(Duration::ZERO));
        usb.quiet.as_mut().unwrap().phase = Phase::Paused;
        assert!(usb.submit_bulk_in(STREAM_ENDPOINT, 1024).unwrap() >= HELD_IDS);
        assert!(usb.submit_bulk_in(REPLY_ENDPOINT, 1024).unwrap() < HELD_IDS, "only the stream's");
        usb.cancel_all();
        assert!(usb.submit_bulk_in(STREAM_ENDPOINT, 1024).unwrap() < HELD_IDS);
        assert!(usb.quiet.as_ref().unwrap().held.is_empty());
    }

    #[test]
    fn the_words_after_the_traffic_choose_the_quiet_mode() {
        let words =
            |said: &str| Quietly::from_words(&said.split_whitespace().map(String::from).collect::<Vec<_>>());
        let quiet = |us, reads| Some(Quietly { settle: Some(Duration::from_micros(us)), reads });
        assert_eq!(words(""), Some(Quietly::default()));
        assert_eq!(words("quiet"), quiet(300, None));
        assert_eq!(words("quiet 0 32"), quiet(0, Some(32)));
        for wrong in ["loud", "quiet much", "quiet 1 x", "quiet 1 2 3"] {
            assert_eq!(words(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn a_command_that_was_taken_is_not_counted_as_refused() {
        let tally = beside(&[0x0A, 0, 1, 0, 0], 2 * UNDER_WAY);
        assert!(tally.sent > 0 && tally.refused == 0, "{tally:?}");
        assert_eq!(tally.others.len(), tally.sent as usize);
    }
}
