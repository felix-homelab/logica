//! Data is taken in beside the engine's commands (ADR 0024, issue #396): no command holds up the
//! device, whatever it takes, and the capture has every sample at the end. Also what ends a capture
//! while the engine is busy or gone.

#![allow(clippy::cast_possible_truncation)]

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use logica_core::Level;
use logica_core::capture::{ChannelInfo, Note, NoteLevel};
use logica_device::{
    Block, BlockSink, Capabilities, CaptureConfig, CaptureMode, Device, DeviceError, DeviceInfo, RateLimit,
    RunOutcome, StopSignal, VirtualDriver,
};
use logica_engine::guard::GuardConfig;
use logica_engine::live::QUEUE_BYTES;
use logica_engine::{Actor, Engine, EngineConfig, Invocation};

/// Only a test that fails waits this long.
const SOON: Duration = Duration::from_secs(60);
const RATE: f64 = 100e6;
/// Samples a block, 1 MiB of bits.
const BLOCK: u64 = 1 << 23;

/// What the device says after its last block.
const LAST_NOTE: &str = "The last samples were dropped.";

/// What a device did.
#[derive(Default)]
struct Seen {
    blocks: AtomicU64,
    done: AtomicBool,
    /// After this many blocks it sends nothing more until it is stopped.
    hold: AtomicU64,
}

/// One busy channel and a UART line, as fast as they are taken.
struct Fast {
    info: DeviceInfo,
    capabilities: Capabilities,
    samples: u64,
    seen: Arc<Seen>,
}

/// 1 MiB of a signal that changes about every other sample; each block is turned by its number.
fn noise() -> Vec<u64> {
    let mut x = 0x9E37_79B9_7F4A_7C15u64;
    let word = |_| {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        x
    };
    (0..BLOCK / 64).map(word).collect()
}

fn block(noise: &[u64], n: u64) -> Vec<u64> {
    noise.iter().map(|w| w.rotate_left((n % 64) as u32) ^ n).collect()
}

/// The edges of the UART line in block `n`: a byte 0x55 at 1 MBd every 20 us.
fn uart(n: u64) -> Vec<u64> {
    let (from, to) = (n * BLOCK, (n + 1) * BLOCK);
    let edges =
        (from / 2_000..=to / 2_000).flat_map(|b| (0..10u64).map(move |bit| b * 2_000 + 100 + bit * 100));
    edges.filter(|e| (from..to).contains(e)).collect()
}

impl Device for Fast {
    fn gone(&mut self) -> bool {
        false
    }

    fn info(&self) -> &DeviceInfo {
        &self.info
    }
    fn capabilities(&self) -> &Capabilities {
        &self.capabilities
    }
    fn configure(&mut self, config: &CaptureConfig) -> Result<(), DeviceError> {
        self.samples = config.samples;
        Ok(())
    }
    fn run(&mut self, sink: &mut dyn BlockSink, stop: &StopSignal) -> Result<RunOutcome, DeviceError> {
        struct Done(Arc<Seen>);
        impl Drop for Done {
            fn drop(&mut self) {
                self.0.done.store(true, Ordering::Release);
            }
        }
        let _done = Done(self.seen.clone());
        let channel = |index: u32| ChannelInfo {
            index,
            name: format!("CH{index}"),
            colour: None,
            enabled: true,
            threshold_volts: None,
        };
        sink.begin(&[channel(0), channel(1)], &[Level::Low, Level::High], RATE)?;
        let noise = noise();
        let mut n = 0;
        while n * BLOCK < self.samples && !stop.is_stopped() {
            sink.block(Block::Bits { slot: 0, start: n * BLOCK, words: &block(&noise, n), count: BLOCK })?;
            sink.block(Block::Transitions { slot: 1, edges: &uart(n) })?;
            n += 1;
            sink.block(Block::Advance { end: n * BLOCK })?;
            self.seen.blocks.store(n, Ordering::Release);
            while n == self.seen.hold.load(Ordering::Acquire) && !stop.is_stopped() {
                std::thread::sleep(Duration::from_millis(1));
            }
        }
        // what a driver finds out about its last block comes after it
        sink.note(Note { level: NoteLevel::Warning, message: LAST_NOTE.into() });
        Ok(RunOutcome { samples: n * BLOCK, stopped: stop.is_stopped() })
    }
    fn close(&mut self) {}
}

struct Driver(String, Arc<Seen>);

impl VirtualDriver for Driver {
    fn id(&self) -> &str {
        &self.0
    }
    fn name(&self) -> &str {
        "Fast"
    }
    fn enumerate(&self) -> Vec<DeviceInfo> {
        let mut info = logica_synthetic::SyntheticDriver.enumerate().remove(0);
        (info.id, info.driver) = (self.0.clone(), self.0.clone());
        vec![info]
    }
    fn open(&self, _: &str) -> Result<Box<dyn Device>, DeviceError> {
        let limit = RateLimit { max_channels: 2, max_rate_hz: RATE, modes: Vec::new(), max_samples: None };
        let capabilities = Capabilities {
            channels: vec![0, 1],
            rates_hz: vec![RATE],
            limits: vec![limit],
            max_samples: None,
            modes: vec![CaptureMode::Stream],
            ..Capabilities::none()
        };
        let info = self.enumerate().remove(0);
        Ok(Box::new(Fast { info, capabilities, samples: 0, seen: self.1.clone() }))
    }
}

fn run(e: &mut Engine, command: &str, input: Value) -> Value {
    e.execute(&Actor::User, &Invocation { command: command.into(), input })
        .unwrap_or_else(|x| panic!("{command}: {}", x.message))
}

/// Starts a capture of `blocks` blocks; returns its id and what its device does.
fn start(e: &mut Engine, name: &str, blocks: u64) -> (String, Arc<Seen>) {
    start_with(e, name, blocks, json!({ "wait": false }))
}

fn start_with(e: &mut Engine, name: &str, blocks: u64, mut input: Value) -> (String, Arc<Seen>) {
    let seen = Arc::new(Seen::default());
    let device = format!("fast/{name}");
    e.add_driver(Box::new(Driver(device.clone(), seen.clone())));
    run(e, "device.list", json!({}));
    run(e, "device.connect", json!({ "device": device }));
    let config =
        json!({ "channels": [0, 1], "sampleRateHz": RATE, "samples": blocks * BLOCK, "mode": "stream" });
    run(e, "device.configure", json!({ "device": device, "config": config }));
    input["device"] = json!(device);
    let started = run(e, "capture.start", input);
    (started["id"].as_str().unwrap().to_string(), seen)
}

fn until(limit: Duration, mut done: impl FnMut() -> bool) -> bool {
    let began = Instant::now();
    while !done() {
        if began.elapsed() > limit {
            return false;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    true
}

fn poll_to_the_end(e: &mut Engine) {
    let ended = until(SOON, || {
        e.poll();
        !e.is_busy()
    });
    assert!(ended, "the capture does not end");
}

fn state(e: &mut Engine, capture: &str) -> Value {
    state_of(e, capture).expect("the capture is there")
}

/// That no decoder of the capture was cut short by the memory limit for decoded data, so that a
/// failure on a small computer names its reason.
fn all_was_decoded(e: &mut Engine, capture: &str) {
    for d in state(e, capture)["decoders"].as_array().unwrap() {
        let said = d["notes"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|n| n.as_str().unwrap().starts_with("Decoding stopped at "));
        assert!(said.is_none(), "{}: {said:?}", d["id"]);
    }
}

fn state_of(e: &mut Engine, capture: &str) -> Option<Value> {
    let s = run(e, "session.get", json!({}));
    s["captures"].as_array().unwrap().iter().find(|c| c["id"] == capture).cloned()
}

fn has_last_note(capture: &Value) -> bool {
    capture["notes"].as_array().unwrap().iter().any(|n| n["message"] == LAST_NOTE)
}

/// Checks every sample of both channels, through the saved file.
fn has_everything(e: &mut Engine, capture: &str, blocks: u64) {
    has_all_of(e, capture, blocks * BLOCK);
}

/// [`has_everything`] for a capture that may end inside a block.
fn has_all_of(e: &mut Engine, capture: &str, samples: u64) {
    static FILES: AtomicU64 = AtomicU64::new(0);
    let n = FILES.fetch_add(1, Ordering::Relaxed);
    let name = format!("logica-intake-{}-{n}.lacap", std::process::id());
    let file = std::env::temp_dir().join(name);
    run(e, "file.save", json!({ "capture": capture, "path": file }));
    let backing = Arc::new(logica_formats::fs::StdFile::open(&file).unwrap());
    let store = logica_core::lacap::open(backing, 64 << 20).unwrap().store;
    assert_eq!(store.sample_count(), samples);
    let (noise, mut level) = (noise(), 0);
    for n in 0..samples.div_ceil(BLOCK) {
        let (from, to) = (n * BLOCK, ((n + 1) * BLOCK).min(samples));
        let mut edges = Vec::new();
        for (k, w) in block(&noise, n).into_iter().enumerate() {
            let mut changes = w ^ (w << 1 | level);
            level = w >> 63;
            while changes != 0 {
                edges.push(from + k as u64 * 64 + u64::from(changes.trailing_zeros()));
                changes &= changes - 1;
            }
        }
        // a level at sample 0 is the one the capture begins with, not a change
        edges.retain(|&e| e > 0 && e < to);
        let mut line = uart(n);
        line.retain(|&e| e < to);
        assert!(store.edges_in(0, from, to).unwrap() == edges, "channel 0, block {n}");
        assert!(store.edges_in(1, from, to).unwrap() == line, "channel 1, block {n}");
    }
    let _ = std::fs::remove_file(&file);
}

/// Four times what the queue between device and engine holds.
const LONG: u64 = 4 * QUEUE_BYTES as u64 / (BLOCK / 8);

#[test]
fn the_device_is_never_held_up_by_a_command() {
    let mut e = Engine::new(EngineConfig { intake_thread: true, ..EngineConfig::default() });
    let (capture, seen) = start(&mut e, "a", LONG);
    // nothing calls the engine, as while a command runs that takes as long as this
    assert!(until(SOON, || seen.done.load(Ordering::Acquire)), "the device waits for the engine");
    assert_eq!(seen.blocks.load(Ordering::Acquire), LONG);
    poll_to_the_end(&mut e);
    assert_eq!(state(&mut e, &capture)["state"], "complete");
    has_everything(&mut e, &capture, LONG);
}

#[test]
fn taken_in_between_commands_the_device_waits() {
    let mut e = Engine::new(EngineConfig { intake_thread: false, ..EngineConfig::default() });
    let (capture, seen) = start(&mut e, "a", LONG);
    assert!(!until(Duration::from_secs(2), || seen.done.load(Ordering::Acquire)));
    poll_to_the_end(&mut e);
    has_everything(&mut e, &capture, LONG);
}

#[test]
fn two_captures_stay_whole_beside_decoders_and_reads() {
    let e = &mut Engine::new(EngineConfig { intake_thread: true, ..EngineConfig::default() });
    let (a, _) = start(e, "a", 40);
    let (b, _) = start(e, "b", 40);
    let both = until(SOON, || {
        e.poll();
        let s = run(e, "session.get", json!({}));
        let captures = s["captures"].as_array().unwrap();
        captures.iter().filter(|c| c["sampleCount"].as_u64().unwrap() > 0).count() == 2
    });
    assert!(both, "no data arrives");
    let uart = json!({ "capture": a, "protocol": "uart", "roles": { "data": 1 }, "settings": { "baud": 1_000_000 } });
    let live = run(e, "decoder.add", uart.clone())["decoder"]["id"].as_str().unwrap().to_string();
    while e.is_capturing() {
        for c in [&a, &b] {
            run(e, "waveform.get", json!({ "capture": c, "from": 0, "to": 40 * BLOCK, "buckets": 500 }));
        }
    }
    // on a slow computer the decoder has not read all of it yet
    assert!(until(SOON, || {
        e.poll();
        !e.is_busy()
    }));
    let after = run(e, "decoder.add", uart)["decoder"]["id"].as_str().unwrap().to_string();
    let mut frames = |d: &str| run(e, "decoder.frames", json!({ "capture": a, "decoder": d, "limit": 1000 }));
    let (live, after) = (frames(&live), frames(&after));
    all_was_decoded(e, &a);
    assert!(live["total"].as_u64().unwrap() > 100_000, "{}", live["total"]);
    assert_eq!((&live["total"], &live["frames"]), (&after["total"], &after["frames"]));
    has_everything(e, &a, 40);
    has_everything(e, &b, 40);
}

#[test]
fn a_decoder_slower_than_the_capture_costs_no_samples_and_catches_up() {
    let e = &mut Engine::new(EngineConfig { intake_thread: true, ..EngineConfig::default() });
    let (c, seen) = start(e, "slow", 30);
    seen.hold.store(15, Ordering::Release);
    let ready = until(SOON, || {
        e.poll();
        let s = run(e, "session.get", json!({}));
        s["captures"].as_array().unwrap().iter().any(|c| c["sampleCount"].as_u64().unwrap() > 0)
    });
    assert!(ready, "no data arrives");
    let busy = json!({ "capture": c, "protocol": "uart", "roles": { "data": 0 }, "settings": { "baud": 10_000_000 } });
    let live = run(e, "decoder.add", busy.clone())["decoder"]["id"].as_str().unwrap().to_string();
    let frames = |e: &mut Engine, d: &str| {
        let last = json!({ "capture": c, "decoder": d, "limit": 1000, "from": (30 - 1) * BLOCK });
        run(e, "decoder.frames", last)
    };
    let half = until(SOON, || {
        e.poll();
        seen.blocks.load(Ordering::Acquire) >= 15
    });
    assert!(half, "the device waits for the decoder that reads beside it");
    // The test makes the decoder slow, not the computer: a decoder reads only while the engine is
    // polled, and nothing polls it, no command either, until the device is done.
    seen.hold.store(0, Ordering::Release);
    assert!(until(SOON, || seen.done.load(Ordering::Acquire)), "the device waits for the decoder");
    // this command polls once, which is far too short for the 15 blocks
    let read = state(e, &c)["decoders"][0]["decodedTo"].as_u64().unwrap_or(0);
    assert!(read < 30 * BLOCK, "the decoder was not slower, so this shows nothing");
    let ended = until(5 * SOON, || {
        e.poll();
        !e.is_busy()
    });
    assert!(ended, "the capture does not end");
    assert_eq!(state(e, &c)["state"], "complete");
    let was = frames(e, &live);
    // both together can be more than a small computer gives to decoded data
    run(e, "decoder.remove", json!({ "capture": c, "decoder": live }));
    let after = run(e, "decoder.add", busy)["decoder"]["id"].as_str().unwrap().to_string();
    let (live, after) = (was, frames(e, &after));
    assert!(live["total"].as_u64().unwrap() > 1_000, "{live}");
    assert_eq!((&live["total"], &live["frames"]), (&after["total"], &after["frames"]));
    has_everything(e, &c, 30);
}

#[test]
fn stopping_answers_before_a_slow_decoder_has_read_the_capture() {
    let e = &mut Engine::new(EngineConfig { intake_thread: true, ..EngineConfig::default() });
    let (c, seen) = start(e, "stopped", 10_000);
    seen.hold.store(20, Ordering::Release);
    let begun = until(SOON, || {
        e.poll();
        state_of(e, &c).is_some_and(|c| c["sampleCount"].as_u64().unwrap() > 0)
    });
    assert!(begun, "no data arrives");
    let uart = |name: &str| {
        json!({ "capture": c, "protocol": "uart", "name": name, "roles": { "data": 0 },
                "settings": { "baud": 10_000_000 } })
    };
    let live = run(e, "decoder.add", uart("kept"))["decoder"]["id"].as_str().unwrap().to_string();
    let gone = run(e, "decoder.add", uart("removed"))["decoder"]["id"].as_str().unwrap().to_string();
    let long = until(5 * SOON, || state(e, &c)["sampleCount"].as_u64().unwrap() >= 20 * BLOCK);
    assert!(long, "the device waits");
    run(e, "capture.stop", json!({ "device": "fast/stopped" }));

    let of = |e: &mut Engine, d: &str| {
        run(e, "decoder.frames", json!({ "capture": c, "decoder": d, "limit": 1000 }))
    };
    let early = of(e, &live);
    assert_eq!(early["decoding"], true, "the decoder was not slower, so this shows nothing");
    assert_ne!(state(e, &c)["state"], "capturing");
    // everything works meanwhile, and what is saved is the whole capture
    has_everything(e, &c, 20);
    let found = run(e, "search.run", json!({ "capture": c, "query": { "decoded": { "decoder": live } } }));
    assert_eq!(found["decoding"], true);
    run(e, "decoder.remove", json!({ "capture": c, "decoder": gone }));
    run(e, "history.undo", json!({}));
    let back = of(e, &gone);
    assert!(back.get("decoding").is_none(), "what is added to an ended capture is decoded at once");

    let last = |e: &mut Engine, d: &str| {
        run(e, "decoder.frames", json!({ "capture": c, "decoder": d, "limit": 1000, "from": 19 * BLOCK }))
                ["frames"]
                .clone()
    };
    let back_last = last(e, &gone);
    all_was_decoded(e, &c);
    // both together can be more than a small computer gives to decoded data
    run(e, "decoder.remove", json!({ "capture": c, "decoder": gone }));
    poll_to_the_end(e);
    let done = of(e, &live);
    all_was_decoded(e, &c);
    assert!(done.get("decoding").is_none());
    assert!(done["total"].as_u64() > early["total"].as_u64());
    assert_eq!((&done["total"], &done["frames"]), (&back["total"], &back["frames"]));
    assert_eq!(last(e, &live), back_last);
}

/// An engine whose capture was stopped while a decoder is far behind it, and the decoder's id.
fn stopped_behind(name: &str) -> (Engine, String, String) {
    let mut engine = Engine::new(EngineConfig { intake_thread: true, ..EngineConfig::default() });
    let e = &mut engine;
    let (c, seen) = start(e, name, 10_000);
    seen.hold.store(20, Ordering::Release);
    let begun = until(SOON, || {
        e.poll();
        state_of(e, &c).is_some_and(|c| c["sampleCount"].as_u64().unwrap() > 0)
    });
    assert!(begun, "no data arrives");
    let uart = json!({ "capture": c, "protocol": "uart", "roles": { "data": 0 }, "settings": { "baud": 10_000_000 } });
    let live = run(e, "decoder.add", uart)["decoder"]["id"].as_str().unwrap().to_string();
    let long = until(5 * SOON, || state(e, &c)["sampleCount"].as_u64().unwrap() >= 20 * BLOCK);
    assert!(long, "the device waits");
    run(e, "capture.stop", json!({ "device": format!("fast/{name}") }));
    assert!(!e.is_capturing() && e.is_busy(), "the decoder was not slower, so this shows nothing");
    (engine, c, live)
}

#[test]
fn a_decoder_added_to_a_running_capture_starts_empty_and_catches_up() {
    let e = &mut Engine::new(EngineConfig { intake_thread: true, ..EngineConfig::default() });
    let (c, seen) = start(e, "late", 30);
    seen.hold.store(20, Ordering::Release);
    let slow = json!({ "capture": c, "protocol": "uart", "roles": { "data": 1 }, "settings": { "baud": 1_000_000 } });
    let begun = until(SOON, || {
        e.poll();
        state_of(e, &c).is_some_and(|c| c["sampleCount"].as_u64().unwrap() > 0)
    });
    assert!(begun, "no data arrives");
    // one that keeps up, then one on the busy channel that has 20 blocks to read
    let first = run(e, "decoder.add", slow.clone())["decoder"]["id"].as_str().unwrap().to_string();
    let long = until(5 * SOON, || {
        let s = state(e, &c);
        s["sampleCount"].as_u64().unwrap() >= 20 * BLOCK
            && s["decoders"][0]["decodedTo"].as_u64().unwrap() >= 20 * BLOCK
    });
    assert!(long, "the first decoder does not keep up");
    let busy = json!({ "capture": c, "protocol": "uart", "roles": { "data": 0 }, "settings": { "baud": 10_000_000 } });
    let added = run(e, "decoder.add", busy.clone())["decoder"].clone();
    assert_eq!(added["decoding"], true);
    let at = added["decodedTo"].as_u64().unwrap();
    assert!(at > 0 && at < 20 * BLOCK, "read up to {at} before it answered");
    let late = added["id"].as_str().unwrap().to_string();
    // new settings make it begin again: what it counts so far says nothing about what changed
    let input = json!({ "capture": c, "decoder": late, "settings": { "baud": 5_000_000 } });
    let updated = run(e, "decoder.update", input);
    assert_eq!((&updated["decoder"]["decoding"], &updated["problemChanges"]), (&json!(true), &json!([])));
    // the first one is not held back by it
    seen.hold.store(0, Ordering::Release);
    let mut together = false;
    let ended = until(5 * SOON, || {
        e.poll();
        let s = state(e, &c);
        let to = |id: &str| {
            let all = s["decoders"].as_array().unwrap();
            all.iter().find(|d| d["id"] == id).unwrap()["decodedTo"].as_u64().unwrap_or(0)
        };
        together |= to(&first) > 20 * BLOCK && to(&late) < 20 * BLOCK;
        !e.is_busy()
    });
    assert!(ended, "the decoder does not catch up");
    assert!(together, "the first decoder waited for the one added later");
    let read = |e: &mut Engine, d: &str| {
        let all = [0, 19 * BLOCK, 29 * BLOCK].map(|from| {
            run(e, "decoder.frames", json!({ "capture": c, "decoder": d, "limit": 1000, "from": from }))
        });
        // both a live and a new decode can be more than a small computer gives to decoded data
        run(e, "decoder.remove", json!({ "capture": c, "decoder": d }));
        all
    };
    let busy = json!({ "capture": c, "protocol": "uart", "roles": { "data": 0 }, "settings": { "baud": 5_000_000 } });
    let live = [read(e, &first), read(e, &late)];
    for (live, input) in live.into_iter().zip([slow, busy]) {
        let after = run(e, "decoder.add", input)["decoder"]["id"].as_str().unwrap().to_string();
        for (live, after) in live.into_iter().zip(read(e, &after)) {
            assert!(
                live["total"].as_u64().unwrap() > 0 && live.get("decoding").is_none(),
                "{}",
                live["total"]
            );
            assert_eq!((&live["total"], &live["frames"]), (&after["total"], &after["frames"]));
        }
    }
    has_everything(e, &c, 30);
}

#[test]
fn a_decoder_still_reading_an_ended_capture_can_be_removed() {
    let (mut e, c, live) = stopped_behind("remove");
    run(&mut e, "decoder.remove", json!({ "capture": c, "decoder": live }));
    // nothing is left to read, so this takes no longer than a poll or two
    e.poll();
    e.poll();
    assert!(!e.is_busy(), "a decoder that is gone is still waited for");
    assert_eq!(state(&mut e, &c)["decoders"], json!([]));
    has_everything(&mut e, &c, 20);
}

#[test]
fn an_ended_capture_can_be_closed_while_it_is_decoded() {
    let (mut e, c, _) = stopped_behind("close");
    run(&mut e, "capture.close", json!({ "capture": c }));
    assert!(state_of(&mut e, &c).is_none());
    e.poll();
    assert!(!e.is_busy(), "a capture that is gone is still decoded");
    // the engine goes on as before
    let (next, seen) = start(&mut e, "next", 3);
    assert!(until(SOON, || seen.done.load(Ordering::Acquire)), "the device waits");
    poll_to_the_end(&mut e);
    has_everything(&mut e, &next, 3);
}

#[test]
fn the_app_can_be_closed_while_an_ended_capture_is_decoded() {
    let (mut e, c, live) = stopped_behind("quit");
    let file = std::env::temp_dir().join(format!("logica-intake-{}-quit.lacap", std::process::id()));
    run(&mut e, "file.save", json!({ "capture": c, "path": file }));
    assert!(e.is_busy(), "the decoder was done, so this shows nothing");
    let (ended, closed) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        drop(e);
        let _ = ended.send(());
    });
    assert!(closed.recv_timeout(SOON).is_ok(), "the engine does not end");
    // the file saved before has the decoder, and all it decodes
    let e = &mut Engine::new(EngineConfig::default());
    let c = run(e, "file.open", json!({ "path": file }))["capture"]["id"].as_str().unwrap().to_string();
    let last = json!({ "capture": c, "decoder": live, "limit": 10, "from": 19 * BLOCK });
    let last = run(e, "decoder.frames", last);
    assert!(last["total"].as_u64().unwrap() > 0 && last.get("decoding").is_none(), "{}", last["total"]);
    let _ = std::fs::remove_file(&file);
}

#[test]
fn a_ring_capture_stopped_before_its_decoder_is_done_keeps_what_it_should() {
    let e = &mut Engine::new(EngineConfig { intake_thread: true, ..EngineConfig::default() });
    let keep = json!({ "wait": false, "keep": { "seconds": 0.3 } });
    let (c, seen) = start_with(e, "ringstop", 10_000, keep);
    seen.hold.store(40, Ordering::Release);
    let begun = until(SOON, || {
        e.poll();
        state_of(e, &c).is_some_and(|c| c["sampleCount"].as_u64().unwrap() > 0)
    });
    assert!(begun, "no data arrives");
    let uart = json!({ "capture": c, "protocol": "uart", "roles": { "data": 0 }, "settings": { "baud": 10_000_000 } });
    let live = run(e, "decoder.add", uart.clone())["decoder"]["id"].as_str().unwrap().to_string();
    let long = until(5 * SOON, || state(e, &c)["sampleCount"].as_u64().unwrap() >= 40 * BLOCK);
    assert!(long, "the device waits");
    run(e, "capture.stop", json!({ "device": "fast/ringstop" }));

    let s = state(e, &c);
    let (first, count) = (s["firstSample"].as_u64().unwrap(), s["sampleCount"].as_u64().unwrap());
    let kept = count - first;
    assert_eq!(count, 40 * BLOCK);
    assert!(first > 0 && kept < (0.3 * RATE) as u64 + (2 << 24), "{kept} samples kept");
    poll_to_the_end(e);
    let after = run(e, "decoder.add", uart)["decoder"]["id"].as_str().unwrap().to_string();
    let frames = |e: &mut Engine, d: &str, from: u64| {
        run(e, "decoder.frames", json!({ "capture": c, "decoder": d, "limit": 1000, "from": from }))
    };
    for from in [first, count - BLOCK] {
        let (live, after) = (frames(e, &live, from), frames(e, &after, from));
        assert!(live["total"].as_u64().unwrap() > 0 && live.get("decoding").is_none(), "{}", live["total"]);
        assert_eq!((&live["total"], &live["frames"]), (&after["total"], &after["frames"]));
    }
}

#[test]
fn a_ring_capture_does_not_grow_for_a_decoder_that_is_too_slow() {
    let e = &mut Engine::new(EngineConfig { intake_thread: true, ..EngineConfig::default() });
    let keep = json!({ "wait": false, "keep": { "seconds": 0.5 } });
    let (c, _) = start_with(e, "ring", ENDLESS, keep);
    let ready = until(SOON, || {
        e.poll();
        !run(e, "session.get", json!({}))["captures"].as_array().unwrap().is_empty()
    });
    assert!(ready, "the capture did not begin");
    // a byte about every ten samples: no decoder follows that
    let busy = json!({ "capture": c, "protocol": "uart", "roles": { "data": 0 }, "settings": { "baud": 50_000_000 } });
    let d = run(e, "decoder.add", busy)["decoder"]["id"].as_str().unwrap().to_string();
    let mut notes = String::new();
    let stopped = until(SOON, || {
        e.poll();
        notes = run(e, "decoder.frames", json!({ "capture": c, "decoder": d, "limit": 1 })).to_string();
        let s = state(e, &c);
        let kept = s["sampleCount"].as_u64().unwrap() - s["firstSample"].as_u64().unwrap_or(0);
        assert!(kept < 40 * BLOCK, "{kept} samples kept");
        s.to_string().contains("faster than its decoders") || notes.contains("faster than its decoders")
    });
    assert!(stopped, "{notes}");
    run(e, "capture.stop", json!({ "device": "fast/ring" }));
    let s = state(e, &c);
    assert!(
        s["firstSample"].as_u64().unwrap() > 0 && !s.to_string().contains("faster than its decoders"),
        "{s}"
    );
}

fn folder(name: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!("logica-intake-{}-{name}", std::process::id()))
}

/// An engine whose free disk space is what `free` says to the engine's thread (`true`) and to the
/// intake's.
fn watched(name: &str, free: impl Fn(bool) -> u64 + Send + Sync + 'static) -> Engine {
    let engine = std::thread::current().id();
    let guard = GuardConfig {
        disk_warn: 0,
        disk_end: 1_000,
        every: Duration::from_millis(10),
        free_space: Arc::new(move |_| Ok(free(std::thread::current().id() == engine))),
        ..GuardConfig::default()
    };
    let data_dir = Some(folder(name));
    Engine::new(EngineConfig { data_dir, guard, intake_thread: true, ..EngineConfig::default() })
}

/// A capture that goes on until it is stopped.
const ENDLESS: u64 = 1 << 24;

#[test]
fn a_limit_ends_a_capture_while_a_command_runs() {
    let mut e = watched("limit", |engine| if engine { 1 << 40 } else { 999 });
    let (capture, seen) = start(&mut e, "a", ENDLESS);
    assert!(until(SOON, || seen.done.load(Ordering::Acquire)), "the capture goes on");
    poll_to_the_end(&mut e);
    let c = state(&mut e, &capture);
    assert_eq!((&c["state"], &c["limit"]["resource"]), (&json!("aborted"), &json!("disk")), "{c}");
    assert!(has_last_note(&c), "{}", c["notes"]);
    has_everything(&mut e, &capture, seen.blocks.load(Ordering::Acquire));
    drop(e);
    let _ = std::fs::remove_dir_all(folder("limit"));
}

#[test]
fn what_the_device_says_after_its_last_block_is_kept_however_the_capture_ends() {
    let e = &mut Engine::new(EngineConfig { intake_thread: true, ..EngineConfig::default() });
    let (whole, _) = start(e, "whole", 3);
    poll_to_the_end(e);
    let (stopped, seen) = start(e, "stopped", ENDLESS);
    assert!(until(SOON, || seen.blocks.load(Ordering::Acquire) > 3), "no data arrives");
    run(e, "capture.stop", json!({ "device": "fast/stopped" }));
    for c in [whole, stopped] {
        let c = state(e, &c);
        assert!(has_last_note(&c), "{}", c["notes"]);
    }
}

#[test]
fn an_intake_that_panics_ends_the_capture_with_what_was_there() {
    let on_purpose = |engine| if engine { 1 << 40 } else { panic!("an error of ours, on purpose") };
    let mut e = watched("panic", on_purpose);
    let (capture, seen) = start(&mut e, "a", ENDLESS);
    let begun = until(SOON, || {
        e.poll();
        seen.blocks.load(Ordering::Acquire) > 3
    });
    assert!(begun, "no data arrives");
    assert!(until(SOON, || seen.done.load(Ordering::Acquire)), "the device goes on");
    poll_to_the_end(&mut e);
    let c = state(&mut e, &capture);
    assert_eq!(c["state"], "aborted");
    assert!(c["failure"].as_str().unwrap().contains("an error of its own"), "{c}");
    let samples = c["sampleCount"].as_u64().unwrap_or_else(|| panic!("{c}"));
    // the last view can be from the middle of a block
    assert!(samples > 0, "{c}");
    has_all_of(&mut e, &capture, samples);
    drop(e);
    let _ = std::fs::remove_dir_all(folder("panic"));
}

#[test]
fn the_device_ends_when_the_app_closes_during_a_capture() {
    let mut e = Engine::new(EngineConfig { intake_thread: true, ..EngineConfig::default() });
    let (_, seen) = start(&mut e, "a", ENDLESS);
    assert!(until(SOON, || seen.blocks.load(Ordering::Acquire) > 3), "no data arrives");
    drop(e);
    assert!(until(SOON, || seen.done.load(Ordering::Acquire)), "the device goes on");
}
