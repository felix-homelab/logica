//! Bench only (#449): captures with a raw threshold, one command a line on stdin:
//! `cap <duty> <sign> <rate> <samples>`; answers, per input, edges, the share of HIGH and the last level.
#![allow(clippy::all, clippy::pedantic)]
use std::io::{BufRead, Write};
use std::sync::atomic::Ordering;

use logica_core::capture::{ChannelInfo, Note};
use logica_core::store::Level;
use logica_device::{
    Block, BlockSink, CaptureConfig, CaptureMode, Device, DeviceError, StopSignal, VirtualDriver,
};
use logica_fnirsi_dla::{
    FnirsiDlaEngineDriver,
    boot::UsbLink,
    capture::{OurAnalyser, RAW_THRESHOLD},
    find,
    ours::Firmware,
};

#[derive(Default)]
struct S {
    ch: Vec<(u32, bool, u64, u64, u64)>,
    notes: usize,
} // input, level, edges, high samples, at
impl BlockSink for S {
    fn begin(&mut self, c: &[ChannelInfo], i: &[Level], _r: f64) -> Result<(), DeviceError> {
        self.ch = c.iter().zip(i).map(|(c, l)| (c.index, *l == Level::High, 0, 0, 0)).collect();
        Ok(())
    }
    fn block(&mut self, b: Block<'_>) -> Result<(), DeviceError> {
        match b {
            Block::Transitions { slot, edges } => {
                let c = &mut self.ch[slot];
                for &e in edges {
                    let e = e as u64;
                    if c.1 {
                        c.3 += e - c.4;
                    }
                    c.4 = e;
                    c.1 = !c.1;
                    c.2 += 1;
                }
            }
            Block::Bits { slot, start, words, count } => {
                let c = &mut self.ch[slot];
                for at in 0..count {
                    let h = words[(at / 64) as usize] >> (at % 64) & 1 == 1;
                    let t = start as u64 + at as u64;
                    if h != c.1 {
                        if c.1 {
                            c.3 += t - c.4;
                        }
                        c.4 = t;
                        c.1 = h;
                        c.2 += 1;
                    }
                }
            }
            _ => {}
        }
        Ok(())
    }
    fn note(&mut self, _n: Note) {
        self.notes += 1;
    }
}

fn main() {
    let info = FnirsiDlaEngineDriver.enumerate().into_iter().next().expect("no DLA");
    if let Some(w) = &info.waiting {
        panic!("waiting: {w}");
    }
    let t = find::open_only().expect("usb").expect("no DLA");
    let mut d = OurAnalyser::opened(Firmware::identify(UsbLink::new(t)).expect("identify"), info)
        .with_outputs()
        .map_err(|e| e.0)
        .expect("open");
    println!("READY");
    for line in std::io::stdin().lock().lines() {
        let line = line.unwrap();
        let w: Vec<u64> = line.split_whitespace().skip(1).map(|x| x.parse().unwrap()).collect();
        if !line.starts_with("cap") {
            break;
        }
        RAW_THRESHOLD.store(w[0] as u32 | (w[1] as u32) << 16, Ordering::Relaxed);
        let c = CaptureConfig {
            channels: (0..32).collect(),
            sample_rate_hz: w[2] as f64,
            samples: w[3] as _,
            mode: CaptureMode::Stream,
            threshold_volts: None,
            trigger: None,
        };
        let mut s = S::default();
        let r = d.configure(&c).map(|_| ()).and_then(|()| d.run(&mut s, &StopSignal::new()).map(|_| ()));
        match r {
            Err(e) => println!("ERR {}", e.0.replace('\n', " ")),
            Ok(()) => {
                let v: Vec<String> =
                    s.ch.iter()
                        .map(|c| {
                            let h = c.3 + if c.1 { w[3].saturating_sub(c.4) } else { 0 };
                            format!("[{},{:.3},{}]", c.2, h as f64 / w[3] as f64, c.1 as u8)
                        })
                        .collect();
                println!("{{\"n\":{},\"ch\":[{}]}}", s.notes, v.join(","));
            }
        }
        std::io::stdout().flush().unwrap();
    }
    logica_device::Device::close(&mut d);
}
