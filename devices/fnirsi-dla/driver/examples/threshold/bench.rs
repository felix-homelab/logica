//! `usb3 threshold`: the search on the analyser. It sends starts that set the threshold and
//! nothing else, and never an outputs frame: **no output is switched on**, and it does not begin
//! while one is on.

use std::time::{Duration, Instant};

use logica_fnirsi_dla::boot::Link;
use logica_fnirsi_dla::fpga_wire;
use logica_fnirsi_dla::ours::{DESIGN_ANSWERS_WITHIN_MS, Firmware, FirmwareError};
use logica_fnirsi_dla::ours_wire::{CAN_RELAY, HSPI_AUX_PLAIN, HSPI_CFG_TOGGLE};
use logica_fnirsi_dla_protocol::design::Report;
use logica_fnirsi_dla_protocol::packed::{BLOCK_BYTES, Decoder, Width, block_from_bytes};

use super::fit::MOST_SETTLE_US;
use super::record::Record;
use super::{Followed, Probe, Setting, search, settling};
use crate::{FAST_BASE_HZ, failed};

/// All 32 inputs at 1 MS/s: a sample a microsecond.
const RATE: u32 = 1_000_000;
/// The samples of one reading: 20 ms, a whole period of 50 Hz hum.
const READING: u64 = 20_000;
/// How long an input is watched after a jump: 0.5 s.
const WATCHED: u64 = 500_000;
/// Waits before a reading: after a step of at most 64 duties (the sweep of 2026-12-15 counted
/// from 20 ms on, `gateware/inputs/README.md`), and after a jump.
const NEAR: Duration = Duration::from_millis(20);
const FAR: Duration = Duration::from_micros(MOST_SETTLE_US);
/// The packets a second given to the relay, so few that each USB read is one burst: four blocks,
/// about 5 ms. A larger read would come back only when full, after up to half a second.
const SLOW: u32 = 1;
/// A design that captures sends a block at least every 1.3 ms.
const SILENCE: Duration = Duration::from_secs(1);

/// Counts what the inputs read in the blocks of one capture.
struct Watch {
    decoder: Decoder,
    high: [u64; 32],
    samples: u64,
    /// Each input's level and, in samples from the first, its last change.
    last: Option<u32>,
    changed: [u64; 32],
}

impl Watch {
    fn new() -> Self {
        Self { decoder: Decoder::new(Width::W32), high: [0; 32], samples: 0, last: None, changed: [0; 32] }
    }

    fn push(&mut self, piece: &[u8]) -> Result<(), String> {
        for packet in piece.chunks(BLOCK_BYTES) {
            let packet = <&[u8; BLOCK_BYTES]>::try_from(packet)
                .map_err(|_| format!("A packet of {} bytes came.", packet.len()))?;
            let (high, samples, last, changed) =
                (&mut self.high, &mut self.samples, &mut self.last, &mut self.changed);
            let taken = self.decoder.take(&block_from_bytes(packet), &mut |run| {
                let new = last.map_or(0, |last| last ^ run.value);
                for input in 0..32 {
                    if run.value >> input & 1 != 0 {
                        high[input] += run.count;
                    }
                    if new >> input & 1 != 0 {
                        changed[input] = *samples;
                    }
                }
                *last = Some(run.value);
                *samples += run.count;
            });
            let taken = taken.map_err(|error| format!("A block could not be decoded: {error:?}"))?;
            if let Some(gap) = taken.gap {
                return Err(format!(
                    "The design dropped {} samples, at 1 MS/s: something is wrong.",
                    gap.samples
                ));
            }
        }
        Ok(())
    }

    #[allow(clippy::cast_precision_loss)]
    fn shares(&self) -> [f64; 32] {
        self.high.map(|high| high as f64 / self.samples.max(1) as f64)
    }
}

struct Analyser<'a, L: Link> {
    firmware: &'a mut Firmware<L>,
    word: u32,
    map: fpga_wire::LaneMap,
    set: Option<Setting>,
}

impl<L: Link> Analyser<'_, L> {
    fn start(&mut self, at: Setting) -> Result<(), String> {
        self.set = None;
        // the threshold's word has no bit that switches an output on
        let top = fpga_wire::fast_top_word(at.duty, at.sign);
        match self.firmware.fpga_start_mapped(self.word, top, None, &self.map) {
            Ok(_) => {
                self.set = Some(at);
                Ok(())
            }
            Err(FirmwareError::NotTaken) => Err("The design did not take the start.".into()),
            Err(error) => Err(failed(error)),
        }
    }

    /// Takes at least `samples` of the capture that was started. Gives also when, after `since`,
    /// its first sample was taken at the latest: when the first piece came, less what it holds.
    fn take(&mut self, samples: u64, since: Instant) -> Result<(Watch, Duration), String> {
        let mut watch = Watch::new();
        let (mut wrong, mut first) = (None, None);
        // a count for firmware that needs one, more than is ever taken
        let bursts = (!self.firmware.relays_until_stopped()).then_some(1 << 16);
        let read = self.firmware.relay_until(4, bursts, SLOW, SILENCE, &mut |piece| {
            let came = since.elapsed();
            if piece.is_empty() {
                wrong = Some("Nothing came from the design for 1 s.".to_string());
                return false;
            }
            if let Err(error) = watch.push(piece) {
                wrong = Some(error);
                return false;
            }
            first.get_or_insert_with(|| came.saturating_sub(Duration::from_micros(watch.samples)));
            watch.samples < samples
        });
        let stopped = self.firmware.fpga_stop();
        if let Some(wrong) = wrong {
            return Err(wrong);
        }
        read.map_err(failed)?;
        stopped.map_err(failed)?;
        Ok((watch, first.unwrap_or_default()))
    }

    fn on(&mut self) -> Result<(), String> {
        self.firmware.hspi_start(HSPI_CFG_TOGGLE, HSPI_AUX_PLAIN).map_err(failed).map(drop)
    }

    fn off(&mut self) {
        let _ = self.firmware.hspi_stop();
    }
}

impl<L: Link> Probe for Analyser<'_, L> {
    fn read(&mut self, at: Setting) -> Result<[f64; 32], String> {
        let near = self.set.is_some_and(|set| set.sign == at.sign && set.duty.abs_diff(at.duty) <= 64);
        self.on()?;
        let read = self.start(at).and_then(|()| {
            std::thread::sleep(if near { NEAR } else { FAR });
            self.take(READING, Instant::now())
        });
        self.off();
        Ok(read?.0.shares())
    }

    fn follow(&mut self, from: Setting, to: Setting, input: u8) -> Result<Followed, String> {
        self.on()?;
        let watched = self.start(from).and_then(|()| {
            std::thread::sleep(2 * FAR);
            let since = Instant::now();
            self.start(to)?;
            self.take(WATCHED, since)
        });
        self.off();
        let (watch, first) = watched?;
        let before = u64::try_from(first.as_micros()).unwrap_or(u64::MAX);
        Ok(Followed {
            within_us: before.saturating_add(watch.changed[usize::from(input)]),
            high: watch.last.unwrap_or(0) >> input & 1 != 0,
        })
    }
}

/// Whether the design can be measured, from its report and how many outputs its status says are
/// on (`None`: no status came).
fn fits(report: &Report, inputs: &[(u8, i32)], outputs_on: Option<u8>) -> Result<(), String> {
    if report.name.contains("pattern") {
        return Err(format!(
            "The design loaded, \"{}\", sends a test pattern and not what is on the inputs. Load an inputs build.",
            report.name
        ));
    }
    if let Some((input, _)) = inputs.iter().find(|(input, _)| *input >= report.inputs) {
        return Err(format!("The design loaded has no IN{input}."));
    }
    let divide = FAST_BASE_HZ / RATE;
    if report.base_rate_hz != FAST_BASE_HZ
        || !report.offered().iter().any(|mode| mode.lanes == 32 && mode.takes(divide, report.most_divide))
    {
        return Err(
            "The design loaded does not take 32 channels at 1 MS/s. Load an inputs build of gateware/fast."
                .into(),
        );
    }
    match outputs_on {
        _ if report.features.outputs.is_none() => Ok(()),
        Some(0) => Ok(()),
        Some(_) => Err("An output of the analyser is on. Switch it off in Logica first.".into()),
        None => Err("The design does not say whether its outputs are off, so nothing is measured.".into()),
    }
}

/// The outputs the design says are on. The last of a few answers counts: one before it can be
/// from an earlier capture (#276).
fn outputs_on<L: Link>(firmware: &mut Firmware<L>) -> Result<Option<u8>, String> {
    firmware.hspi_start(HSPI_CFG_TOGGLE, HSPI_AUX_PLAIN).map_err(failed)?;
    let mut on = None;
    let mut asked = Ok(());
    for _ in 0..3 {
        match firmware.ask_design(DESIGN_ANSWERS_WITHIN_MS) {
            Ok(words) => {
                on = words
                    .and_then(|words| Report::status(&words).ok())
                    .map(|status| status.outputs_on)
                    .or(on);
            }
            Err(error) => asked = Err(failed(error)),
        }
    }
    let _ = firmware.hspi_stop();
    asked.map(|()| on)
}

/// Finds the flips of `inputs`, measures the settling, prints the table and writes the file.
pub fn run<L: Link>(
    firmware: &mut Firmware<L>,
    inputs: &[(u8, i32)],
    runs: u32,
    path: &str,
) -> Result<(), String> {
    if firmware.description().link != 3 || firmware.description().capabilities & CAN_RELAY == 0 {
        return Err("This runs on USB 3 with firmware that relays: load the design, then usb3 stay.".into());
    }
    let report = match firmware.design_report().map_err(failed)? {
        Some(Ok(report)) => report,
        Some(Err(error)) => return Err(error.to_string()),
        None => return Err("The design did not report itself: load an inputs build of gateware/fast.".into()),
    };
    let on = outputs_on(firmware)?;
    fits(&report, inputs, on)?;
    let [major, minor, patch] = report.version;
    let design = format!("{} {major}.{minor}.{patch}", report.name);
    println!("{design}: looking for the flips of {} inputs, {runs} times each way.", inputs.len());

    let first: Vec<u8> = (0..16).collect();
    let mut analyser = Analyser {
        firmware,
        word: fpga_wire::fast_rate_word(FAST_BASE_HZ / RATE, 32).ok_or("no such mode")?,
        map: fpga_wire::LaneMap::folded(&first).map_err(|error| error.to_string())?,
        set: None,
    };
    let began = Instant::now();
    let found = search(&mut analyser, inputs, runs)?;
    // what was found is kept also when the settling fails
    let settled = settling(&mut analyser, &found);
    let (settled, wrong) = match settled {
        Ok(settled) => (settled, None),
        Err(wrong) => (Vec::new(), Some(wrong)),
    };
    let record = Record { design, found, settled };
    print!("{}", record.table());
    std::fs::write(path, record.to_file()).map_err(|error| format!("{path} cannot be written: {error}."))?;
    println!("Written to {path} after {:.0} s.", began.elapsed().as_secs_f64());
    wrong.map_or(Ok(()), Err)
}

#[cfg(test)]
mod tests {
    use logica_fnirsi_dla_protocol::design::{fast, fast_release};
    use logica_fnirsi_dla_protocol::packed::{Encoder, block_to_bytes};

    use super::*;

    #[test]
    fn the_shares_and_the_last_change_come_from_the_blocks() {
        // IN0 high throughout, IN16 from sample 700 on, IN31 every other 100 samples
        let mut bytes = Vec::new();
        let mut encoder = Encoder::new(Width::W32);
        for index in 0..1_000u32 {
            let value = 1 | u32::from(index >= 700) << 16 | (index / 100 % 2) << 31;
            encoder.push(value, &mut |block| bytes.extend(block_to_bytes(block)));
        }
        encoder.finish(&mut |block| bytes.extend(block_to_bytes(block)));
        let mut watch = Watch::new();
        watch.push(&bytes).unwrap();
        assert_eq!(watch.samples, 1_000);
        let shares = watch.shares();
        assert_eq!((shares[0], shares[1], shares[16], shares[31]), (1.0, 0.0, 0.3, 0.5));
        assert_eq!((watch.changed[0], watch.changed[16], watch.changed[31]), (0, 700, 900));
        assert!(Watch::new().push(&bytes[..100]).is_err(), "a part of a block");
        bytes[200] ^= 1;
        assert!(Watch::new().push(&bytes).is_err(), "a damaged block");
    }

    #[test]
    fn only_an_inputs_design_with_its_outputs_off_is_measured() {
        let inputs = [(16, 1_650)];
        let release = fast_release(false, true);
        assert_eq!(fits(&release, &inputs, Some(0)), Ok(()));
        assert!(fits(&release, &inputs, Some(1)).unwrap_err().contains("output of the analyser is on"));
        assert!(fits(&release, &inputs, None).unwrap_err().contains("does not say"));
        // a design without outputs has none to be on
        assert_eq!(fits(&fast(false, true), &inputs, None), Ok(()));
        assert!(fits(&fast_release(true, true), &inputs, Some(0)).unwrap_err().contains("test pattern"));
        let small = Report { inputs: 16, ..release.clone() };
        assert!(fits(&small, &inputs, Some(0)).unwrap_err().contains("no IN16"));
        let quick = Report { most_divide: 100, ..release };
        assert!(fits(&quick, &inputs, Some(0)).unwrap_err().contains("1 MS/s"));
    }
}
