//! Prints which inputs of a connected DLA read high, through the driver (needs hardware).
//!
//! ```text
//! cargo run --release -p logica-fnirsi-dla --example dla_levels
//! ```
//!
//! It captures every channel for 100 ms at 1 MS/s with the threshold at 1.65 V and prints one
//! line: `LEVELS <hex>`, bit n set when channel n was high for more than half of the samples,
//! and behind it the channels that were neither low nor high throughout. It is the driver's
//! side of the bench's channel check: the test board holds a known pattern on the
//! inputs (`bench/weact-h743` in the repository's root) and this says what the software sees. It does not touch the outputs.
//!
//! It speaks FNIRSI's protocol only: with Logica's firmware it ends with "did not answer an
//! identification reply".

use std::process::ExitCode;

use logica_core::capture::{ChannelInfo, Note};
use logica_core::store::Level;
use logica_device::usb::NusbTransport;
use logica_device::{
    Block, BlockSink, CaptureConfig, CaptureMode, Device, DeviceError, StopSignal, UsbDriver,
};
use logica_fnirsi_dla::FnirsiDla;

const SAMPLES: u64 = 100_000;

/// How many samples of each slot were high.
#[derive(Default)]
struct Highs {
    channels: Vec<u32>,
    high: Vec<u64>,
    samples: Vec<u64>,
}

impl BlockSink for Highs {
    fn begin(&mut self, channels: &[ChannelInfo], _initial: &[Level], _rate: f64) -> Result<(), DeviceError> {
        self.channels = channels.iter().map(|c| c.index).collect();
        self.high = vec![0; channels.len()];
        self.samples = vec![0; channels.len()];
        Ok(())
    }

    fn block(&mut self, block: Block<'_>) -> Result<(), DeviceError> {
        let Block::Bits { slot, start, words, count } = block else {
            return Err(DeviceError::new("expected bit words"));
        };
        for (k, &word) in words.iter().enumerate() {
            let base = k as u64 * 64;
            let n = (count - base).min(64);
            let word = if n == 64 { word } else { word & ((1 << n) - 1) };
            self.high[slot] += u64::from(word.count_ones());
        }
        self.samples[slot] = start + count;
        Ok(())
    }

    fn note(&mut self, _note: Note) {}

    fn trigger(&mut self, _at: u64) {}
}

/// The mask of channels that were high for more than half of their samples, and the channels
/// that were neither low nor high throughout.
fn summarise(highs: &Highs) -> (u32, Vec<u32>) {
    let mut mask = 0;
    let mut mixed = Vec::new();
    for (slot, &channel) in highs.channels.iter().enumerate() {
        let (high, samples) = (highs.high[slot], highs.samples[slot]);
        if high * 2 > samples {
            mask |= 1 << channel;
        }
        if high != 0 && high != samples {
            mixed.push(channel);
        }
    }
    (mask, mixed)
}

fn main() -> ExitCode {
    let run = || -> Result<(), DeviceError> {
        let transport = NusbTransport::open(0x1a86, 0x5537)?
            .ok_or_else(|| DeviceError::new("No FNIRSI DLA is connected."))?;
        let mut device: Box<dyn Device> = FnirsiDla.open(Box::new(transport))?;
        let channels = device.info().channels;
        device.configure(&CaptureConfig {
            channels: (0..channels).collect(),
            sample_rate_hz: 1e6,
            samples: SAMPLES,
            mode: CaptureMode::Buffer,
            threshold_volts: Some(1.65),
            trigger: None,
        })?;
        let mut highs = Highs::default();
        let outcome = device.run(&mut highs, &StopSignal::new());
        device.close();
        outcome?;
        if let Some(short) = highs.samples.iter().position(|&n| n != SAMPLES) {
            return Err(DeviceError::new(format!(
                "CH{} delivered {} of {SAMPLES} samples",
                highs.channels[short], highs.samples[short]
            )));
        }
        let (mask, mixed) = summarise(&highs);
        let mixed: Vec<String> = mixed.iter().map(|c| format!("CH{c}")).collect();
        println!("LEVELS {mask:08x} channels {channels} mixed [{}]", mixed.join(" "));
        Ok(())
    };
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{}", error.0);
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_channel_is_high_when_most_of_its_samples_are() {
        let highs = Highs { channels: vec![0, 5, 31], high: vec![0, 100, 60], samples: vec![100, 100, 100] };
        assert_eq!(summarise(&highs), (1 << 5 | 1 << 31, vec![31]));
    }

    #[test]
    fn exactly_half_is_not_high_and_is_mixed() {
        let highs = Highs { channels: vec![3], high: vec![50], samples: vec![100] };
        assert_eq!(summarise(&highs), (0, vec![3]));
    }
}
