//! One capture: the setup, the stream and its end.
//!
//! The stream has no counter, so a lost stretch cannot be seen in the data. What can be seen:
//! the device stops by itself and says nothing when the computer falls behind, so half a second
//! without data ends the capture, marked as cut; and fewer samples than the time that passed
//! allows are warned about. A short gap in a stream that goes on would not be noticed.

use std::sync::mpsc::{SyncSender, sync_channel};
use std::time::{Duration, Instant};

use logica_core::capture::{ChannelInfo, Note, NoteLevel};
use logica_core::store::Level;
use logica_device::{Block, BlockSink, CaptureConfig, DeviceError, RunOutcome, StopSignal, Transport};
use logica_weact_la_protocol::{
    COMMAND_OUT, Command, REPLY_IN, SAMPLES_IN, Samples, Setup, reply_payload, version,
};

use crate::usb::{ask, drain, refused, send};

/// No data for this long means the device stopped (the maker's recommendation).
const SILENCE: Duration = Duration::from_millis(500);
/// Reads kept in flight.
const DEPTH: usize = 32;
const LARGEST_TRANSFER: u64 = 256 * 1024;
/// Transfers that may wait for the engine; at the largest size this is 64 MiB. When they are
/// full the reading waits and the device stops, which ends the capture.
const WAITING: usize = 256;
/// What the device holds, and so the most a stream that loses nothing can be behind.
const DEVICE_BUFFER: u64 = 256 * 1024;

/// How the reading ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum End {
    Full,
    Stopped,
    Silent,
}

/// About 20 ms of data, in whole packets, so that slow captures still show as they arrive.
fn transfer_len(bytes_per_second: u64) -> usize {
    let len = (bytes_per_second / 50).next_multiple_of(1024).clamp(4096, LARGEST_TRANSFER);
    usize::try_from(len).unwrap_or(4096)
}

/// The bytes missing from a stream that ran for `elapsed`, when more are missing than the
/// device's buffer, one transfer, 50 ms of delays and 1 % of clock difference explain.
fn shortfall(bytes_per_second: u64, received: u64, elapsed: Duration) -> Option<u64> {
    let expected = u128::from(bytes_per_second) * elapsed.as_micros() / 1_000_000;
    let expected = u64::try_from(expected).unwrap_or(u64::MAX);
    let allowed = DEVICE_BUFFER + LARGEST_TRANSFER + bytes_per_second / 20 + expected / 100;
    let missing = expected.saturating_sub(received);
    (missing > allowed).then_some(missing)
}

struct Read {
    end: End,
    received: u64,
    /// From the start command to the last data.
    elapsed: Duration,
}

/// Starts the capture and reads until `wanted` bytes, a stop or silence. Runs on a thread that
/// does nothing else: the device stops when its 256 KiB are full.
fn read(
    transport: &mut dyn Transport,
    len: usize,
    wanted: u64,
    stop: &StopSignal,
    out: &SyncSender<Vec<u8>>,
) -> Result<Read, DeviceError> {
    for _ in 0..DEPTH {
        transport.submit_bulk_in(SAMPLES_IN, len)?;
    }
    // queued behind the reads, so its completion comes back after theirs
    let start = transport.submit_bulk_out(COMMAND_OUT, Command::Start.encode().to_vec())?;
    let started = Instant::now();
    let mut last = started;
    let mut received = 0;
    let end = loop {
        if received >= wanted {
            break End::Full;
        }
        if stop.is_stopped() {
            break End::Stopped;
        }
        let Some(done) = transport.reap(SILENCE)? else { break End::Silent };
        if done.id == start {
            continue;
        }
        if done.data.is_empty() {
            if last.elapsed() >= SILENCE {
                break End::Silent;
            }
        } else {
            last = Instant::now();
            received += done.data.len() as u64;
            // the receiver is gone when the engine refused a block; its error is the reason
            if out.send(done.data).is_err() {
                break End::Stopped;
            }
        }
        if received < wanted {
            transport.submit_bulk_in(SAMPLES_IN, len)?;
        }
    };
    Ok(Read { end, received, elapsed: last - started })
}

fn rate_text(hz: u64) -> String {
    let khz = hz / 1000;
    let text = format!("{}.{:03}", khz / 1000, khz % 1000);
    text.trim_end_matches('0').trim_end_matches('.').to_string()
}

fn warning(message: String) -> Note {
    Note { level: NoteLevel::Warning, message }
}

pub(crate) fn run(
    transport: &mut dyn Transport,
    config: &CaptureConfig,
    setup: Setup,
    sink: &mut dyn BlockSink,
    stop: &StopSignal,
) -> Result<RunOutcome, DeviceError> {
    let width = setup.width();
    let unit = width.bytes();
    // `configure` took the rate from the table, whose entries are whole numbers of hertz
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let rate = config.sample_rate_hz.round() as u64;
    let bytes_per_second = rate * unit as u64;

    // the order the maker's description gives
    drain(transport, REPLY_IN)?;
    let reply = ask(transport, Command::Version)?;
    version(&reply).map_err(|e| refused(Command::Version, e))?;
    send(transport, Command::Stop)?;
    drain(transport, SAMPLES_IN)?;
    let set_up = Command::SetUp(setup);
    let reply = ask(transport, set_up)?;
    reply_payload(set_up, &reply).map_err(|e| refused(set_up, e))?;

    let infos: Vec<ChannelInfo> = config
        .channels
        .iter()
        .map(|&index| ChannelInfo {
            index,
            name: format!("D{index}"),
            colour: None,
            enabled: true,
            threshold_volts: None,
        })
        .collect();
    sink.begin(&infos, &vec![Level::Low; infos.len()], config.sample_rate_hz)?;
    sink.note(Note {
        level: NoteLevel::Info,
        message: "The threshold is whatever the analyser holds: Logica does not set it yet, because which voltage a setting gives has not been measured. After power-up it is higher than the maker's stated range, and a high level may read as low.".into(),
    });

    let wanted = config.samples.saturating_mul(unit as u64);
    let len = transfer_len(bytes_per_second);
    let mut samples = Samples::new(width);
    let mut got = 0;
    let (read, fed) = std::thread::scope(|scope| {
        let (out, blocks) = sync_channel(WAITING);
        let transport = &mut *transport;
        let reader = scope.spawn(move || read(transport, len, wanted, stop, &out));
        let fed = blocks.iter().try_for_each(|data| {
            let data = samples.join(data);
            let count = ((data.len() / unit) as u64).min(config.samples - got);
            // at most the transfer's own samples
            let bytes = usize::try_from(count).unwrap_or(0) * unit;
            let block =
                Block::Packed { start: got, unit_size: unit, data: &data[..bytes], bits: &config.channels };
            got += count;
            sink.block(block)
        });
        drop(blocks);
        let read = reader.join().unwrap_or_else(|_| Err(DeviceError::new("Reading the analyser failed.")));
        (read, fed)
    });

    // whatever happened: one stop, and nothing left for the next capture
    transport.cancel_all();
    let stopped_device = send(transport, Command::Stop)
        .and_then(|()| drain(transport, SAMPLES_IN))
        .and_then(|()| drain(transport, REPLY_IN));
    fed?;
    let read = read?;
    // a failed stop does not take the samples with it
    if let Err(error) = stopped_device {
        sink.note(warning(error.0));
    }

    match read.end {
        End::Silent if got == 0 => {
            return Err(DeviceError::new(
                "The analyser sent no samples after the start. Unplug it and plug it in again.",
            ));
        }
        End::Silent => sink.note(warning(format!(
            "The analyser stopped sending after {got} of {} samples. At {} MS/s on {} channels it sends {} MB/s and stops by itself, without a word, when the computer falls behind. Use D0 to D7 only or a lower rate. The stream has no counter, so whether every sample before the stop arrived cannot be checked.",
            config.samples,
            rate_text(rate),
            8 * unit,
            rate_text(bytes_per_second),
        ))),
        End::Full | End::Stopped => {
            if let Some(missing) = shortfall(bytes_per_second, read.received, read.elapsed) {
                sink.note(warning(format!(
                    "About {} samples fewer arrived than the analyser takes in the time the capture ran. Samples may be missing inside this capture, and the stream has no counter to show where.",
                    missing / unit as u64
                )));
            }
        }
    }
    Ok(RunOutcome { samples: got, stopped: read.end != End::Full })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stream_far_behind_the_clock_is_noticed() {
        let second = Duration::from_secs(1);
        assert_eq!(shortfall(100_000_000, 100_000_000, second), None);
        assert_eq!(shortfall(100_000_000, 99_000_000, second), None, "the buffer and delays");
        assert_eq!(shortfall(100_000_000, 90_000_000, second), Some(10_000_000));
        assert_eq!(shortfall(100_000_000, 200_000_000, second), None, "more is not less");
        assert_eq!(shortfall(400_000_000, 0, Duration::ZERO), None);
    }

    #[test]
    fn transfers_are_about_twenty_milliseconds_of_whole_packets() {
        assert_eq!(transfer_len(4_000_000), 79 * 1024);
        assert_eq!(transfer_len(400_000_000), 256 * 1024);
        assert_eq!(transfer_len(1000), 4096);
    }

    #[test]
    fn rates_read_as_megahertz() {
        assert_eq!(rate_text(200_000_000), "200");
        assert_eq!(rate_text(187_500_000), "187.5");
        assert_eq!(rate_text(78_125_000), "78.125");
    }
}
