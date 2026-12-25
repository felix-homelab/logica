//! Commands sent while a capture's samples flow, as a second program could send them: whether the
//! firmware refuses each one and the capture still comes whole (#300). It needs an analyser on USB 3
//! with Logica's firmware and a release build of the fast design (`gateware/fast`). No output is
//! switched on.
//!
//! ```text
//! cargo run --release -p logica-fnirsi-dla --example dla_aside -- <channels> <MS/s> [captures] [seconds]
//! ```
//!
//! Each of the `captures` (10) takes `seconds` (2). One command is on its way at a time, `0xD3`
//! and `0xDC` 0 in turn, some 5 ms after the last and at any moment of a burst: on 2026-12-24 the
//! commands followed a burst's end by a fixed time, so that some rates never had the two meet. It
//! exits with a failure when a capture was not whole, a command was not refused with reason 8, or
//! none was sent. Afterwards `dla_fw usb3 leave` and `dla_fw usb3 last` say how often two events
//! met in the firmware.

mod common;

use std::process::ExitCode;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use logica_device::{
    CaptureConfig, CaptureMode, ControlRequest, Device, DeviceError, StopSignal, TransferDone, Transport,
    VirtualDriver,
};
use logica_fnirsi_dla::FnirsiDlaEngineDriver;
use logica_fnirsi_dla::boot::UsbLink;
use logica_fnirsi_dla::boot_wire::{COMMAND_ENDPOINT, REPLY_ENDPOINT};
use logica_fnirsi_dla::capture::OurAnalyser;
use logica_fnirsi_dla::find;
use logica_fnirsi_dla::ours::Firmware;
use logica_fnirsi_dla::ours_wire as wire;

use common::Edges;

/// The time between two commands, and up to how much more, so that they meet a burst anywhere.
const EVERY: Duration = Duration::from_millis(5);
const SPREAD_US: u64 = 200;
/// So much of a stream has come before the first command.
const UNDER_WAY: usize = 1 << 20;
const REFUSED_RELAYING: u8 = 8;

#[derive(Debug, Default, Clone, PartialEq, Eq)]
struct Tally {
    sent: u32,
    refused: u32,
    /// Replies that were not the refusal, by their first bytes.
    others: Vec<Vec<u8>>,
}

/// A transport that sends commands of its own between a stream's reads.
struct Aside<T: Transport> {
    usb: T,
    tally: Arc<Mutex<Tally>>,
    streamed: usize,
    out: Option<u64>,
    reply: Option<u64>,
    code: u8,
    due: Instant,
    random: u64,
}

impl<T: Transport> Aside<T> {
    fn new(usb: T, tally: Arc<Mutex<Tally>>) -> Self {
        Self {
            usb,
            tally,
            streamed: 0,
            out: None,
            reply: None,
            code: 0,
            due: Instant::now(),
            random: 0x9E37_79B9,
        }
    }

    fn command(&mut self) -> Result<(), DeviceError> {
        let idle = self.out.is_none() && self.reply.is_none();
        if self.streamed < UNDER_WAY || !idle || Instant::now() < self.due {
            return Ok(());
        }
        self.random ^= self.random << 13;
        self.random ^= self.random >> 7;
        self.random ^= self.random << 17;
        let from = Instant::now();
        let wait = Duration::from_micros((self.random >> 16) % SPREAD_US);
        while from.elapsed() < wait {
            std::hint::spin_loop();
        }
        let mut tally = self.tally.lock().unwrap();
        let command = if tally.sent.is_multiple_of(2) {
            wire::read_ports().to_vec()
        } else {
            wire::hspi_read().to_vec()
        };
        self.code = command[1];
        self.out = Some(self.usb.submit_bulk_out(COMMAND_ENDPOINT, command)?);
        self.reply = Some(self.usb.submit_bulk_in(REPLY_ENDPOINT, 1024)?);
        tally.sent += 1;
        self.due = Instant::now() + EVERY;
        Ok(())
    }

    /// Whether a finished transfer is one of its own.
    fn mine(&mut self, done: &TransferDone) -> bool {
        if self.out.take_if(|id| *id == done.id).is_some() {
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
        self.usb.submit_bulk_in(endpoint, length)
    }

    fn submit_bulk_out(&mut self, endpoint: u8, data: Vec<u8>) -> Result<u64, DeviceError> {
        self.usb.submit_bulk_out(endpoint, data)
    }

    fn reap(&mut self, timeout: Duration) -> Result<Option<TransferDone>, DeviceError> {
        let from = Instant::now();
        loop {
            self.command()?;
            let Some(done) = self.usb.reap(timeout.saturating_sub(from.elapsed()))? else {
                return Ok(None);
            };
            if !self.mine(&done) {
                // the replies to the driver's own commands are shorter
                if done.data.len() >= wire::STREAM_PACKET {
                    self.streamed += done.data.len();
                }
                return Ok(Some(done));
            }
        }
    }

    fn cancel_all(&mut self) {
        // the stream is over, and with it the commands beside it
        (self.streamed, self.out, self.reply) = (0, None, None);
        self.usb.cancel_all();
    }

    fn clear_halt(&mut self, endpoint: u8) -> Result<(), DeviceError> {
        self.usb.clear_halt(endpoint)
    }

    fn port_path(&self) -> Option<String> {
        self.usb.port_path()
    }

    fn link_speed(&self) -> Option<String> {
        self.usb.link_speed()
    }
}

fn run(channels: u32, rate_hz: f64, captures: u32, seconds: f64) -> Result<bool, String> {
    find::only().map_err(|error| error.0)?;
    let listed = FnirsiDlaEngineDriver.enumerate();
    let info = listed.into_iter().next().ok_or("No FNIRSI DLA is connected.")?;
    let usb = find::open_only().map_err(|error| error.0)?.ok_or("It cannot be opened.")?;
    let tally = Arc::new(Mutex::new(Tally::default()));
    let link = UsbLink::new(Aside::new(usb, Arc::clone(&tally)));
    let firmware = Firmware::identify(link).map_err(|error| error.to_string())?;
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
        let Tally { sent, refused, others } = tally.lock().unwrap().clone();
        let whole = outcome.as_ref().is_ok_and(|outcome| outcome.samples == samples && !outcome.stopped);
        // the last command may have no reply yet when the stream is over
        let good = whole && notes.is_empty() && others.is_empty() && sent > 0 && refused + 1 >= sent;
        right &= good;
        let said = match outcome {
            Ok(outcome) => format!("{} of {samples} samples", outcome.samples),
            Err(error) => error.0,
        };
        println!(
            "{} capture {capture}: {said}; {sent} commands, {refused} refused as they should, others {others:02x?}, notes {notes:?}",
            if good { "right" } else { "WRONG" }
        );
    }
    device.close();
    Ok(right)
}

fn main() -> ExitCode {
    let words: Vec<String> = std::env::args().skip(1).collect();
    let number = |at: usize| words.get(at).and_then(|word| word.parse::<f64>().ok());
    let (Some(channels), Some(rate)) = (words.first().and_then(|word| word.parse().ok()), number(1)) else {
        println!("Usage: dla_aside <channels 1 to 32> <MS/s> [captures] [seconds]");
        return ExitCode::FAILURE;
    };
    let captures = words.get(2).and_then(|word| word.parse().ok()).unwrap_or(10);
    match run(channels, rate * 1e6, captures, number(3).unwrap_or(2.0)) {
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
    }

    impl Transport for Fake {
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
            Ok(self.done.pop_front())
        }

        fn cancel_all(&mut self) {
            self.done.clear();
            self.cancelled = true;
        }
    }

    /// Reads `bytes` of a stream, and gives what the commands beside it came to.
    fn beside(answer: &[u8], bytes: usize) -> Tally {
        let tally = Arc::new(Mutex::new(Tally::default()));
        let fake = Fake { answer: answer.to_vec(), ..Fake::default() };
        let mut usb = Aside::new(fake, Arc::clone(&tally));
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
    fn a_command_that_was_taken_is_not_counted_as_refused() {
        let tally = beside(&[0x0A, 0, 1, 0, 0], 2 * UNDER_WAY);
        assert!(tally.sent > 0 && tally.refused == 0, "{tally:?}");
        assert_eq!(tally.others.len(), tally.sent as usize);
    }
}
