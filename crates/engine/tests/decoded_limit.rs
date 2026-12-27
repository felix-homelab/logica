//! No decoder may end the engine or cost the capture, however much it decodes. The app's allocator
//! refuses a single request of about 2 GB and ends the process, so what is decoded is never one
//! list that grows with the capture, and all of it together has a limit.

// the allocator below only passes requests on and notes their size
#![allow(unsafe_code)]

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use logica_core::Level;
use logica_core::capture::ChannelInfo;
use logica_device::{
    Block, BlockSink, Capabilities, CaptureConfig, Device, DeviceError, DeviceInfo, RunOutcome, StopSignal,
    VirtualDriver,
};
use logica_engine::guard::GuardConfig;
use logica_engine::{Actor, Engine, EngineConfig, Invocation};

/// Notes the largest single request while it is watched.
struct Watching;

static LARGEST: AtomicUsize = AtomicUsize::new(0);

unsafe impl GlobalAlloc for Watching {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        LARGEST.fetch_max(l.size(), Ordering::Relaxed);
        unsafe { System.alloc(l) }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        unsafe { System.dealloc(p, l) }
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, size: usize) -> *mut u8 {
        LARGEST.fetch_max(size, Ordering::Relaxed);
        unsafe { System.realloc(p, l, size) }
    }
}

#[global_allocator]
static ALLOCATOR: Watching = Watching;

const BUS: &str = "bus/spi";
/// Samples of one transfer with the pause after it: 32 bytes, two samples a bit.
const TRANSFER: u64 = 640;
/// Transfers in one block.
const BLOCK: u64 = 100;

/// A complete SPI bus (clock, chip select, MOSI, MISO), sent as fast as the engine takes it, up to
/// where the test lets it.
struct Bus {
    inner: Box<dyn Device>,
    info: DeviceInfo,
    samples: Arc<AtomicU64>,
    end: Arc<AtomicBool>,
    held: Arc<AtomicBool>,
}

/// The words of one block: per channel, a bit per sample.
fn block() -> [Vec<u64>; 4] {
    let mut words = [(); 4].map(|()| vec![0u64; (BLOCK * TRANSFER / 64) as usize]);
    for at in 0..BLOCK * TRANSFER {
        let (transfer, t) = (at / TRANSFER, at % TRANSFER);
        let (byte, bit) = (t.saturating_sub(32) / 16, t.saturating_sub(32) / 2 % 8);
        let busy = (32..32 + 512).contains(&t);
        let data = |salt: u64| busy && ((transfer + 1) * (byte + salt) * 37) >> (7 - bit) & 1 == 1;
        let levels = [busy && t % 2 == 1, !(16..560).contains(&t), data(3), data(8)];
        for (w, high) in words.iter_mut().zip(levels) {
            w[(at / 64) as usize] |= u64::from(high) << (at % 64);
        }
    }
    words
}

impl Device for Bus {
    fn gone(&mut self) -> bool {
        false
    }

    fn info(&self) -> &DeviceInfo {
        &self.info
    }
    fn capabilities(&self) -> &Capabilities {
        self.inner.capabilities()
    }
    fn configure(&mut self, _: &CaptureConfig) -> Result<(), DeviceError> {
        Ok(())
    }
    fn run(&mut self, sink: &mut dyn BlockSink, stop: &StopSignal) -> Result<RunOutcome, DeviceError> {
        let names = ["CLK", "CS", "MOSI", "MISO"];
        let channels: Vec<ChannelInfo> = (0u32..)
            .zip(names)
            .map(|(index, name)| ChannelInfo {
                index,
                name: name.into(),
                colour: None,
                enabled: true,
                threshold_volts: None,
            })
            .collect();
        sink.begin(&channels, &[Level::Low, Level::High, Level::Low, Level::Low], 250e6)?;
        let mut words = block();
        if self.held.load(Ordering::SeqCst) {
            words[1].fill(0);
        }
        let mut at = 0;
        while !stop.is_stopped() && !self.end.load(Ordering::SeqCst) {
            if at >= self.samples.load(Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(1));
                continue;
            }
            for (slot, words) in words.iter().enumerate() {
                sink.block(Block::Bits { slot, start: at, words, count: BLOCK * TRANSFER })?;
            }
            at += BLOCK * TRANSFER;
        }
        Ok(RunOutcome { samples: at, stopped: stop.is_stopped() })
    }
    fn close(&mut self) {}
}

#[derive(Clone, Default)]
struct BusDriver {
    samples: Arc<AtomicU64>,
    end: Arc<AtomicBool>,
    /// Whether chip select is held active from the start instead of framing the transfers.
    held: Arc<AtomicBool>,
}

impl VirtualDriver for BusDriver {
    fn id(&self) -> &str {
        BUS
    }
    fn name(&self) -> &str {
        "SPI bus"
    }
    fn enumerate(&self) -> Vec<DeviceInfo> {
        let mut info = logica_synthetic::SyntheticDriver.enumerate().remove(0);
        info.id = BUS.into();
        info.driver = BUS.into();
        vec![info]
    }
    fn open(&self, _: &str) -> Result<Box<dyn Device>, DeviceError> {
        let inner = logica_synthetic::SyntheticDriver.open("synthetic/mix")?;
        let info = self.enumerate().remove(0);
        let (samples, end) = (self.samples.clone(), self.end.clone());
        Ok(Box::new(Bus { inner, info, samples, end, held: self.held.clone() }))
    }
}

fn run(e: &mut Engine, command: &str, input: Value) -> Value {
    e.execute(&Actor::User, &Invocation { command: command.into(), input })
        .unwrap_or_else(|x| panic!("{command}: {}", x.message))
}

/// An engine whose decoders may take `limit` bytes together, with a capture of the bus running.
fn start(limit: u64, keep: Value) -> (Engine, BusDriver, Value) {
    start_on(BusDriver::default(), limit, keep)
}

fn start_on(bus: BusDriver, limit: u64, keep: Value) -> (Engine, BusDriver, Value) {
    let guard = GuardConfig { decoded_end: limit, ..GuardConfig::default() };
    let mut e = Engine::new(EngineConfig { synthetic: true, guard, ..EngineConfig::default() });
    e.add_driver(Box::new(bus.clone()));
    run(&mut e, "device.connect", json!({ "device": BUS }));
    let config = json!({ "channels": [0], "sampleRateHz": 1e8, "samples": 100, "mode": "stream" });
    run(&mut e, "device.configure", json!({ "device": BUS, "config": config }));
    let o = run(&mut e, "capture.start", json!({ "device": BUS, "wait": false, "keep": keep }));
    record(&mut e, &bus, 1);
    let id = o["id"].clone();
    (e, bus, id)
}

/// Takes in the bus until the capture holds `transfers`, and all its decoders read them.
fn record(e: &mut Engine, bus: &BusDriver, transfers: u64) {
    let samples = transfers.next_multiple_of(BLOCK) * TRANSFER;
    bus.samples.store(samples, Ordering::SeqCst);
    let mut c = until(e, |c| c["sampleCount"].as_u64().unwrap_or(0) >= samples);
    // its decoders may be a few polls behind
    loop {
        (0..3).for_each(|_| e.poll());
        let now = until(e, |_| true);
        if now["decoders"] == c["decoders"] {
            return;
        }
        c = now;
    }
}

/// Ends the bus; the capture ends with it.
fn end(e: &mut Engine, bus: &BusDriver) -> Value {
    bus.end.store(true, Ordering::SeqCst);
    until(e, |c| c["state"] != "capturing");
    // its decoders may still have some of it to read
    until(e, |c| c["decoders"].as_array().unwrap().iter().all(|d| d.get("decoding").is_none()))
}

fn until(e: &mut Engine, done: impl Fn(&Value) -> bool) -> Value {
    let since = Instant::now();
    loop {
        e.poll();
        let c = run(e, "session.get", json!({}))["captures"][0].clone();
        if done(&c) {
            return c;
        }
        assert!(since.elapsed() < Duration::from_secs(120), "the capture does not go on: {}", c["state"]);
    }
}

fn spi(e: &mut Engine, capture: &Value) -> Value {
    let roles = json!({ "clk": 0, "cs": 1, "mosi": 2, "miso": 3 });
    run(e, "decoder.add", json!({ "capture": capture, "protocol": "spi", "roles": roles }))["decoder"].clone()
}

fn decoder(e: &mut Engine, n: usize) -> Value {
    run(e, "session.get", json!({}))["captures"][0]["decoders"][n].clone()
}

fn count(d: &Value) -> u64 {
    d["frames"].as_u64().unwrap_or_else(|| panic!("no decoder: {d}"))
}

/// Whether a decoder says that it stopped for want of memory.
fn stopped(d: &Value) -> bool {
    let notes = d["notes"].as_array().unwrap();
    let said = |n: &&Value| n.as_str().unwrap().starts_with("Decoding stopped at ");
    assert!(notes.iter().filter(said).count() <= 1, "{notes:?}");
    notes.iter().any(|n| said(&n) && n.as_str().unwrap().contains("the most Logica lets it take"))
}

/// Bytes of one byte's frame in this decode, at least.
const FRAME: u64 = 150;
/// Most edges a decoder takes in at once (`BATCH` in `crates/protocols/src/analyse.rs`).
const BATCH: u64 = 1 << 16;
/// Edges that one frame takes at least: a byte has 16 of the clock and gives two frames, one of
/// MOSI and one of MISO.
const EDGES: u64 = 8;

#[test]
fn a_long_decode_never_asks_for_much_memory_at_once() {
    let (mut e, bus, id) = start(u64::MAX, Value::Null);
    let path = std::env::temp_dir().join(format!("logica-decoded-{}.lacap", std::process::id()));
    LARGEST.store(0, Ordering::SeqCst);
    // one decoder follows from the start, one comes when there is much to catch up with
    spi(&mut e, &id);
    record(&mut e, &bus, 15_000);
    spi(&mut e, &id);
    run(&mut e, "decoder.add", json!({ "capture": id, "protocol": "spi-flash", "input": "spi-2" }));
    record(&mut e, &bus, 20_000);
    let c = end(&mut e, &bus);
    assert_eq!(c["state"], "complete");
    for n in [0, 1] {
        assert_eq!(count(&c["decoders"][n]), 20_000 * 64, "{}", c["decoders"][n]);
    }
    // finished, every edge is there from the start; and once more from its file
    spi(&mut e, &id);
    run(&mut e, "file.save", json!({ "capture": id, "path": path }));
    run(&mut e, "capture.close", json!({ "capture": id }));
    run(&mut e, "file.open", json!({ "path": path }));
    assert_eq!(count(&decoder(&mut e, 0)), 20_000 * 64);
    drop(e);
    std::fs::remove_file(&path).unwrap();
    // as one list these frames alone are 150 MB, and their edges 200 MB
    let largest = LARGEST.load(Ordering::SeqCst);
    assert!(largest < 20 << 20, "{largest} bytes in one request");
}

#[test]
fn a_chip_select_held_active_is_decoded_as_it_comes() {
    let (mut e, bus, id) =
        start_on(BusDriver { held: Arc::new(true.into()), ..BusDriver::default() }, u64::MAX, Value::Null);
    spi(&mut e, &id);
    record(&mut e, &bus, 5_000);
    let first = count(&decoder(&mut e, 0));
    record(&mut e, &bus, 10_000);
    let second = count(&decoder(&mut e, 0));
    // all but the last bytes, long before the packet ends
    assert!(first > 5_000 * 64 - 1_024 && second > 10_000 * 64 - 1_024, "{first} {second}");
    let c = end(&mut e, &bus);
    let d = &c["decoders"][0];
    assert_eq!((count(d), &d["packets"], &d["notes"]), (10_000 * 64, &json!(1), &json!([])));
}

#[test]
fn at_the_limit_a_decoder_stops_with_its_reason_and_the_capture_goes_on() {
    let limit = 30_000_000;
    let (mut e, bus, id) = start(limit, Value::Null);
    spi(&mut e, &id);
    record(&mut e, &bus, 1_000);
    let d = decoder(&mut e, 0);
    // the last transfer may still wait for its end
    assert!(!stopped(&d) && count(&d) >= 999 * 64, "{d}");
    record(&mut e, &bus, 10_000);
    let d = decoder(&mut e, 0);
    let kept = count(&d);
    assert!(stopped(&d) && kept > 64_000 && kept <= limit / FRAME, "{d}");
    // One added now stops in its first batch, says so, and is a decoder like any other. How much of
    // that batch it keeps depends on the memory the first one gave back when it stopped (#424).
    let late = spi(&mut e, &id);
    assert!(stopped(&late) && count(&late) <= BATCH / EDGES, "{late}");
    // the capture did not notice
    record(&mut e, &bus, 12_000);
    let c = end(&mut e, &bus);
    assert_eq!((&c["state"], c["sampleCount"].as_u64()), (&json!("complete"), Some(12_000 * TRANSFER)));
    assert_eq!((count(&c["decoders"][0]), &c["limit"]), (kept, &Value::Null));
    let frames = json!({ "capture": id, "decoder": d["id"], "limit": 1000 });
    let page = run(&mut e, "decoder.frames", frames);
    assert_eq!((page["total"].as_u64(), page["frames"].as_array().unwrap().len()), (Some(kept), 1000));

    // removed, there is room for the other; undone, it is back with what there is room for
    run(&mut e, "decoder.remove", json!({ "capture": id, "decoder": late["id"] }));
    run(&mut e, "decoder.remove", json!({ "capture": id, "decoder": d["id"] }));
    let again = spi(&mut e, &id);
    assert!(stopped(&again) && count(&again) > kept / 10 * 9, "{again}");
    for _ in 0..2 {
        e.execute(&Actor::User, &Invocation { command: "history.undo".into(), input: json!({}) }).unwrap();
    }
    let back = decoder(&mut e, 0);
    assert_eq!(back["id"], d["id"]);
    assert!(stopped(&back) && count(&back) > kept / 10 * 9, "{back}");
    // changed, it gets the room it had, not what it left over
    let to = json!({ "capture": id, "decoder": d["id"], "settings": { "bitOrder": "lsb" } });
    run(&mut e, "decoder.update", to);
    let changed = decoder(&mut e, 0);
    assert!(stopped(&changed) && count(&changed) > kept / 10 * 9, "{changed}");
    // and a change that does not fit leaves it as it is
    let wrong = json!({ "capture": id, "decoder": d["id"], "roles": { "clk": 9 } });
    let refused = e.execute(&Actor::User, &Invocation { command: "decoder.update".into(), input: wrong });
    assert!(refused.unwrap_err().message.contains("Channel 9"));
    assert_eq!(decoder(&mut e, 0), changed);
}

#[test]
fn a_decoder_on_another_stops_at_the_limit_too() {
    let (mut e, bus, id) = start(60_000_000, Value::Null);
    let below = spi(&mut e, &id);
    run(&mut e, "decoder.add", json!({ "capture": id, "protocol": "spi-flash", "input": below["id"] }));
    record(&mut e, &bus, 12_000);
    let c = end(&mut e, &bus);
    assert_eq!(c["state"], "complete");
    let (low, high) = (&c["decoders"][0], &c["decoders"][1]);
    assert!(stopped(low) && stopped(high), "{low} {high}");
    assert!(count(low) > 64_000 && count(high) > 0, "{low} {high}");
}

#[test]
fn a_ring_capture_goes_on_past_the_limit_and_decodes_what_it_kept() {
    let limit = 30_000_000;
    let (mut e, bus, id) = start(limit, json!({ "megabytes": 2 }));
    spi(&mut e, &id);
    // what the ring holds fits: it never stops, however long the capture is
    record(&mut e, &bus, 1_000);
    record(&mut e, &bus, 15_000);
    let d = decoder(&mut e, 0);
    assert!(count(&d) > 0, "{d}");
    let c = end(&mut e, &bus);
    assert_eq!((&c["state"], c["sampleCount"].as_u64()), (&json!("complete"), Some(15_000 * TRANSFER)));
    // it ended, so what it kept is decoded anew, up to the limit
    let d = &c["decoders"][0];
    assert!(count(d) > 64_000 && count(d) <= limit / FRAME, "{d}");
}
