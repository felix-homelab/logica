//! Do the trigger counts work? A 1 Hz source makes the wait measurable: count N should fire on
//! the Nth rising edge, about N seconds after the setup.
#![allow(clippy::cast_precision_loss)]

use std::time::{Duration, Instant};

use logica_core::Sample;
use logica_core::capture::{ChannelInfo, Note};
use logica_core::store::Level;
use logica_device::{
    Block, BlockSink, CaptureConfig, CaptureMode, Device, DeviceError, Output, StopSignal, Trigger,
    TriggerCondition, TriggerKind, TriggerLevel, UsbDriver,
};
use logica_fnirsi_dla::FnirsiDla;
use logica_fnirsi_dla::find;

#[derive(Default)]
struct Count {
    samples: u64,
}

impl BlockSink for Count {
    fn begin(&mut self, _c: &[ChannelInfo], _i: &[Level], _r: f64) -> Result<(), DeviceError> {
        Ok(())
    }
    fn block(&mut self, block: Block<'_>) -> Result<(), DeviceError> {
        let Block::Bits { count, start, .. } = block else { return Ok(()) };
        self.samples = start + count;
        Ok(())
    }
    fn note(&mut self, _n: Note) {}
    fn trigger(&mut self, _at: Sample) {}
}

fn main() {
    let transport = find::open_only().expect("usb").expect("no DLA");
    let mut device: Box<dyn Device> = FnirsiDla.open(Box::new(transport)).expect("open");
    // 100 Hz, so a count of 100 is a second and 255 is 2.55 s: larger than the overhead.
    device
        .set_output(Output { index: 1, enabled: true, frequency_hz: 100.0, duty_percent: 50.0 })
        .expect("output");
    for count in [10u8, 50, 100, 200] {
        let config = CaptureConfig {
            channels: vec![0, 1],
            sample_rate_hz: 1e6,
            samples: 100_000,
            mode: CaptureMode::Buffer,
            threshold_volts: Some(1.65),
            trigger: Some(Trigger {
                levels: vec![TriggerLevel {
                    conditions: vec![TriggerCondition { channel: 1, kind: TriggerKind::Rising }],
                    count,
                    continuous: false,
                }],
                position_percent: Some(50.0),
                ..Trigger::default()
            }),
        };
        device.configure(&config).expect("configure");
        let stop = StopSignal::new();
        let killer = stop.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs(6));
            killer.stop();
        });
        let started = Instant::now();
        let mut sink = Count::default();
        let outcome = device.run(&mut sink, &stop);
        println!(
            "count {count}: {:.2} s, samples {}, outcome {}",
            started.elapsed().as_secs_f64(),
            sink.samples,
            match outcome {
                Ok(o) => format!("stopped {}", o.stopped),
                Err(e) => e.0,
            }
        );
    }
    device
        .set_output(Output { index: 1, enabled: false, frequency_hz: 1.0, duty_percent: 0.0 })
        .expect("off");
    device.close();
}
