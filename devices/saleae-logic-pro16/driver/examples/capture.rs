//! Captures D0 at 6.25 MS/s through the driver and prints statistics.

use logica_core::capture::{ChannelInfo, Note};
use logica_core::store::Level;
use logica_device::usb::NusbTransport;
use logica_device::{
    Block, BlockSink, CaptureConfig, CaptureMode, DeviceError, RunOutcome, StopSignal, UsbDriver,
};
use logica_saleae_logic_pro16::SaleaeLogicPro16;

#[derive(Default)]
struct Stats {
    samples: u64,
    ones: u64,
    edges: u64,
    last: Option<bool>,
}

impl BlockSink for Stats {
    fn begin(&mut self, channels: &[ChannelInfo], _: &[Level], rate: f64) -> Result<(), DeviceError> {
        println!("begin: {} channel(s), {} Hz", channels.len(), rate);
        Ok(())
    }

    fn block(&mut self, block: Block<'_>) -> Result<(), DeviceError> {
        let Block::Bits { words, count, .. } = block else {
            return Ok(());
        };
        for i in 0..count {
            let bit = (words[(i / 64) as usize] >> (i % 64)) & 1 == 1;
            self.ones += u64::from(bit);
            if let Some(last) = self.last
                && last != bit
            {
                self.edges += 1;
            }
            self.last = Some(bit);
        }
        self.samples += count;
        Ok(())
    }

    fn note(&mut self, note: Note) {
        println!("note: {}", note.message);
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let filter = SaleaeLogicPro16.filters()[0];
    let Some(transport) = NusbTransport::open(filter.vendor_id, filter.product_id.unwrap_or_default())?
    else {
        println!("No Saleae Logic Pro 16 is connected.");
        return Ok(());
    };
    let mut device = SaleaeLogicPro16.open(Box::new(transport))?;
    let config = CaptureConfig {
        channels: vec![0],
        sample_rate_hz: 6_250_000.0,
        samples: 1_703_936,
        mode: CaptureMode::Stream,
        threshold_volts: None,
        trigger: None,
    };
    device.configure(&config)?;
    let mut sink = Stats::default();
    let outcome: RunOutcome = device.run(&mut sink, &StopSignal::new())?;
    println!(
        "captured {} samples, {} high, {} edges (configured {})",
        outcome.samples, sink.ones, sink.edges, config.samples
    );
    Ok(())
}
