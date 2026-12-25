//! When does the filler after a Buffer capture arrive? Read exactly the capture, then watch.
#![allow(clippy::cast_precision_loss)]

use std::time::{Duration, Instant};

use logica_fnirsi_dla::find::{may_be_dla, only};
use logica_fnirsi_dla::setup::{self, Method, Mode, Setup};
use logica_fnirsi_dla::wire::{Frame, cmd};
use nusb::MaybeFuture;
use nusb::transfer::{Buffer, Bulk, In, Out};

struct Dla {
    _iface: nusb::Interface,
    out: nusb::Endpoint<Bulk, Out>,
    data: nusb::Endpoint<Bulk, In>,
}

impl Dla {
    fn open() -> Dla {
        only().expect("one DLA");
        let info = nusb::list_devices()
            .wait()
            .unwrap()
            .find(|d| {
                d.vendor_id() == 0x1a86
                    && d.product_id() == 0x5537
                    && may_be_dla(d.manufacturer_string(), d.product_string())
            })
            .expect("no DLA");
        let dev = info.open().wait().unwrap();
        if dev.active_configuration().is_err() {
            dev.set_configuration(1).wait().unwrap();
        }
        let iface = dev.claim_interface(0).wait().unwrap();
        let out = iface.endpoint::<Bulk, Out>(0x02).unwrap();
        let data = iface.endpoint::<Bulk, In>(0x81).unwrap();
        Dla { _iface: iface, out, data }
    }

    fn frame(&mut self, cmd: u8, body: Vec<u8>) {
        let f = Frame::new(cmd, body).unwrap().encode_padded(2048).unwrap();
        let c = self.out.transfer_blocking(f.into(), Duration::from_secs(1));
        c.status.expect("write");
    }

    fn drain(&mut self, quiet: Duration) {
        loop {
            let c = self.data.transfer_blocking(Buffer::new(1 << 20), quiet);
            if c.status.is_err() || c.buffer.is_empty() {
                return;
            }
        }
    }
}

fn main() {
    let mut dla = Dla::open();
    dla.frame(cmd::STOP, Vec::new());
    dla.drain(Duration::from_millis(300));

    let setup = Setup {
        mode: Mode::Buffer,
        method: Method::Instant,
        rate_hz: 1_000_000,
        rate_index: 0,
        threshold_hundredths: 165,
        preset: 0,
        samples: 1_000_000,
        app: [0; 3],
        trigger_permille: 0,
    };
    dla.frame(cmd::SETUP, setup.body().unwrap().to_vec());
    let ch = setup::channels(true, 0xf);
    dla.frame(ch.cmd, ch.body);
    let t0 = Instant::now();

    // exactly the capture: 1,000,000 samples, 8 bytes per group, groups of 8 samples
    let capture_bytes = 1_000_000usize;
    let mut got = 0usize;
    let mut last = t0;
    while got < capture_bytes {
        let c = dla.data.transfer_blocking(Buffer::new(1 << 20), Duration::from_secs(5));
        let now = Instant::now();
        match c.status {
            Ok(()) => {
                let n = c.buffer.len();
                got += n;
                println!(
                    "{:7.3} s +{n:8} capture total {got} (gap {:.3})",
                    now.duration_since(t0).as_secs_f64(),
                    now.duration_since(last).as_secs_f64()
                );
                last = now;
            }
            Err(error) => {
                println!("capture read ended: {error}");
                break;
            }
        }
    }
    println!("--- capture complete at {:.3} s, now watching for filler", t0.elapsed().as_secs_f64());
    let mut filler = 0usize;
    loop {
        let c = dla.data.transfer_blocking(Buffer::new(1 << 20), Duration::from_millis(2000));
        let now = Instant::now();
        match c.status {
            Ok(()) if !c.buffer.is_empty() => {
                filler += c.buffer.len();
                println!(
                    "{:7.3} s +{:8} filler total {filler} (gap {:.3})",
                    now.duration_since(t0).as_secs_f64(),
                    c.buffer.len(),
                    now.duration_since(last).as_secs_f64()
                );
                last = now;
            }
            _ => {
                println!("quiet at {:.3} s, filler {filler} bytes", t0.elapsed().as_secs_f64());
                break;
            }
        }
    }
    dla.frame(cmd::STOP, Vec::new());
}
