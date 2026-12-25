//! Hardware experiments on the DLA (not part of the tests): raw setups, PWM and bit statistics.
//!
//! ```text
//! cargo run -p logica-fnirsi-dla --example dla_lab -- id
//! cargo run -p logica-fnirsi-dla --example dla_lab -- pwm ch=0x10 hz=1000 duty=50
//! cargo run -p logica-fnirsi-dla --example dla_lab -- cap mode=1 method=2 rate=50000000 n=32 mask=ffffffff samples=1000000
//! ```
//!
//! The arguments are typed by the person running it and trusted; the numeric casts below are
//! deliberate.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    clippy::cast_possible_wrap,
    clippy::needless_range_loop
)]

use std::collections::HashMap;
use std::time::{Duration, Instant};

use logica_fnirsi_dla::find::{may_be_dla, only};
use logica_fnirsi_dla::mcu;
use logica_fnirsi_dla::setup::{self, Method, Mode, Setup};
use logica_fnirsi_dla::wire::{Frame, cmd};
use nusb::MaybeFuture;
use nusb::transfer::{Buffer, Bulk, In, Out};

fn arg(args: &HashMap<String, String>, key: &str, default: &str) -> String {
    args.get(key).cloned().unwrap_or_else(|| default.to_string())
}

fn num(args: &HashMap<String, String>, key: &str, default: u64) -> u64 {
    match args.get(key) {
        Some(v) if v.starts_with("0x") => u64::from_str_radix(&v[2..], 16).expect("hex"),
        Some(v) => v.replace('_', "").parse().expect("number"),
        None => default,
    }
}

struct Dla {
    _iface: nusb::Interface,
    out: nusb::Endpoint<Bulk, Out>,
    data: nusb::Endpoint<Bulk, In>,
    mcu_in: nusb::Endpoint<Bulk, In>,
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
        println!("speed {:?}", info.speed());
        let dev = info.open().wait().unwrap();
        if dev.active_configuration().is_err() {
            dev.set_configuration(1).wait().unwrap();
        }
        let iface = dev.claim_interface(0).wait().unwrap();
        let out = iface.endpoint::<Bulk, Out>(0x02).unwrap();
        let data = iface.endpoint::<Bulk, In>(0x81).unwrap();
        let mcu_in = iface.endpoint::<Bulk, In>(0x82).unwrap();
        println!("max packet out {} in {}", out.max_packet_size(), data.max_packet_size());
        Dla { _iface: iface, out, data, mcu_in }
    }

    fn write(&mut self, bytes: Vec<u8>) {
        let c = self.out.transfer_blocking(bytes.into(), Duration::from_secs(1));
        c.status.expect("write");
    }

    fn frame(&mut self, cmd: u8, body: Vec<u8>) {
        let f = Frame::new(cmd, body).unwrap().encode_padded(2048).unwrap();
        self.write(f);
    }

    fn mcu(&mut self, command: u8, size: u16) -> Option<Vec<u8>> {
        self.write(mcu::request(command, size).to_vec());
        let mp = self.mcu_in.max_packet_size();
        let c = self.mcu_in.transfer_blocking(Buffer::new(mp.max(1024)), Duration::from_millis(500));
        match c.status {
            Ok(()) => Some(c.buffer.into_vec()),
            Err(e) => {
                println!("  mcu 0x{command:02x} read: {e}");
                None
            }
        }
    }

    fn drain(&mut self) -> usize {
        let mut total = 0;
        loop {
            let c = self.data.transfer_blocking(Buffer::new(1 << 16), Duration::from_millis(200));
            if c.status.is_err() || c.buffer.is_empty() {
                return total;
            }
            total += c.buffer.len();
        }
    }
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// Per-bit statistics over 32-bit samples.
#[derive(Default)]
struct Stats {
    samples: u64,
    high: [u64; 32],
    edges: [u64; 32],
    last: Option<u32>,
    zeros_runs: u64,
}

impl Stats {
    fn add(&mut self, data: &[u8]) {
        for w in data.as_chunks::<4>().0 {
            let v = u32::from_le_bytes([w[0], w[1], w[2], w[3]]);
            for bit in 0..32 {
                if v >> bit & 1 == 1 {
                    self.high[bit] += 1;
                }
            }
            if let Some(last) = self.last {
                let x = last ^ v;
                if x != 0 {
                    for bit in 0..32 {
                        if x >> bit & 1 == 1 {
                            self.edges[bit] += 1;
                        }
                    }
                }
            }
            if v == 0 {
                self.zeros_runs += 1;
            }
            self.last = Some(v);
            self.samples += 1;
        }
    }

    fn print(&self, rate: f64) {
        println!("  samples {} (zero words {})", self.samples, self.zeros_runs);
        for bit in 0..32 {
            if self.high[bit] > 0 || self.edges[bit] > 0 {
                let duty = self.high[bit] as f64 / self.samples as f64 * 100.0;
                let freq = self.edges[bit] as f64 / 2.0 / (self.samples as f64 / rate);
                println!("  bit {bit:2}: high {duty:6.2} %  edges {:9}  ~{freq:.1} Hz", self.edges[bit]);
            }
        }
    }
}

fn main() {
    let mut it = std::env::args().skip(1);
    let what = it.next().unwrap_or_else(|| "id".into());
    let args: HashMap<String, String> =
        it.filter_map(|a| a.split_once('=').map(|(k, v)| (k.to_string(), v.to_string()))).collect();
    let mut dla = Dla::open();
    if num(&args, "drain", 1) == 1 {
        let d = dla.drain();
        if d > 0 {
            println!("drained {d} bytes");
        }
    }
    match what.as_str() {
        "id" => {
            for c in [0x0b, 0x81, 0x10] {
                if let Some(r) = dla.mcu(c, 0) {
                    println!("mcu 0x{c:02x}: {} bytes {}", r.len(), hex(&r[..r.len().min(40)]));
                }
            }
        }
        "mcu" => {
            let c = num(&args, "c", 0x87) as u8;
            let size = num(&args, "size", 0) as u16;
            let r = dla.mcu(c, size);
            println!("mcu 0x{c:02x}: {:?}", r.map(|r| hex(&r[..r.len().min(64)])));
        }
        "frame" => {
            let c = num(&args, "c", 0x15) as u8;
            let body = arg(&args, "body", "");
            let body: Vec<u8> = (0..body.len())
                .step_by(2)
                .map(|i| u8::from_str_radix(&body[i..i + 2], 16).unwrap())
                .collect();
            dla.frame(c, body);
            println!("sent 0x{c:02x}");
        }
        "pwm" => {
            let ch = num(&args, "ch", 0x10) as u8;
            let hz = num(&args, "hz", 1000) as u32;
            let duty = num(&args, "duty", 50) as u8;
            // The channel-and-parameters frame switches the output on; the channel byte alone
            // switches it off. Send both only when the caller asks for the output to end off.
            let off = num(&args, "off", 0);
            let mut body = vec![ch];
            body.extend_from_slice(&hz.to_le_bytes());
            body.push(duty);
            body.extend_from_slice(&[0, 0, 0]);
            if num(&args, "params", 1) == 1 {
                dla.frame(cmd::PWM, body);
            }
            if off == 1 {
                dla.frame(cmd::PWM, vec![ch]);
            }
            println!("pwm 0x{ch:02x} {hz} Hz {duty} % off={off}");
        }
        "cap" => {
            let mode = if num(&args, "mode", 1) == 1 { Mode::Buffer } else { Mode::Stream };
            let method = if num(&args, "method", 2) == 2 { Method::Instant } else { Method::Normal };
            let rate = num(&args, "rate", 50_000_000) as u32;
            let n = num(&args, "n", 32) as u8;
            let mask = num(&args, "mask", 0xffff_ffff) as u32;
            let samples = num(&args, "samples", 1_000_000);
            let unknown = num(&args, "unk", 0x0a09_03e8) as u32;
            let thr = num(&args, "thr", 165) as u16;
            let preset = num(&args, "preset", 0) as u8;
            let instant_flag = num(&args, "inst", u64::from(method == Method::Instant)) == 1;
            let xfer = num(&args, "xfer", 1 << 20) as usize;
            let depth = num(&args, "depth", 8) as usize;
            let read = num(&args, "read", samples * 4);
            let timeout = Duration::from_millis(num(&args, "timeout", 3000));
            let setup = Setup {
                mode,
                method,
                rate_hz: rate,
                rate_index: n,
                threshold_hundredths: thr as i16,
                preset,
                samples,
                app: [unknown as u8, (unknown >> 8) as u8, (unknown >> 16) as u8],
                trigger_permille: (unknown >> 24) as u16,
            };
            let mut sbody = setup.body().unwrap();
            if let Some(b17) = args.get("b17") {
                sbody[17] = u8::from_str_radix(b17, 16).unwrap();
            }
            println!("setup {}", hex(&sbody));
            dla.frame(cmd::SETUP, sbody.to_vec());
            if let Some(t) = args.get("trig") {
                let body: Vec<u8> =
                    (0..t.len()).step_by(2).map(|i| u8::from_str_radix(&t[i..i + 2], 16).unwrap()).collect();
                dla.frame(cmd::ADVANCED_TRIGGER, body);
            }
            let ch = setup::channels(instant_flag, mask);
            dla.frame(ch.cmd, ch.body);
            let t0 = Instant::now();
            let mut stats = Stats::default();
            let mut got = 0u64;
            let mut first_at = None;
            let mut last_at = Duration::ZERO;
            let mut pending = 0;
            let mut first_words = Vec::new();
            let mut short = 0u64;
            let mut dump = Vec::new();
            let dump_path = args.get("dump").cloned();
            loop {
                while pending < depth && got + (pending as u64) * xfer as u64 <= read.saturating_sub(1) {
                    dla.data.submit(Buffer::new(xfer));
                    pending += 1;
                }
                if pending == 0 {
                    break;
                }
                let Some(c) = dla.data.wait_next_complete(timeout) else {
                    println!(
                        "  timeout after {got} bytes ({} samples), {:.3} s",
                        got / 4,
                        t0.elapsed().as_secs_f64()
                    );
                    break;
                };
                pending -= 1;
                if let Err(e) = c.status {
                    println!("  error {e} after {got} bytes");
                    break;
                }
                let d = c.buffer.into_vec();
                if first_at.is_none() {
                    first_at = Some(t0.elapsed());
                }
                if num(&args, "trace", 0) == 1 {
                    let now = t0.elapsed();
                    if now.saturating_sub(last_at) > Duration::from_millis(30) {
                        println!("  gap: {:?} -> {:?} at byte {got}", last_at, now);
                    }
                    last_at = now;
                }
                if d.len() < xfer {
                    short += 1;
                }
                if first_words.len() < 8 {
                    first_words.extend(d.as_chunks::<4>().0.iter().take(8).map(|w| hex(w)));
                }
                if dump_path.is_some() && dump.len() < 1 << 30 {
                    dump.extend_from_slice(&d);
                }
                if num(&args, "stats", 1) == 1 {
                    stats.add(&d);
                }
                got += d.len() as u64;
            }
            let el = t0.elapsed().as_secs_f64();
            dla.data.cancel_all();
            while dla.data.pending() > 0 {
                let _ = dla.data.wait_next_complete(Duration::from_millis(500));
            }
            if num(&args, "stop", 1) == 1 {
                if num(&args, "mcustop", 0) == 1 {
                    dla.write(mcu::request(0x87, 0).to_vec());
                }
                dla.frame(cmd::STOP, vec![]);
            }
            let after = dla.drain();
            println!(
                "  got {got} bytes = {} samples in {el:.3} s (first data at {:?}), {:.1} MB/s, short xfers {short}, drained after stop {after}",
                got / 4,
                first_at,
                got as f64 / el / 1e6
            );
            println!("  first words {}", first_words.join(" "));
            stats.print(f64::from(rate));
            if let Some(p) = dump_path {
                std::fs::write(&p, &dump).unwrap();
                println!("  dumped {} bytes to {p}", dump.len());
            }
        }
        other => println!("unknown {other}"),
    }
}
