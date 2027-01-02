//! An analyser that is unplugged and plugged in again under the same id (issue #425): its dead
//! connection is dropped, and the same engine captures with it again.

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use logica_core::Level;
use logica_core::capture::ChannelInfo;
use logica_device::{
    Block, BlockSink, Capabilities, CaptureConfig, CaptureMode, Device, DeviceError, DeviceInfo, Output,
    RateLimit, RunOutcome, StopSignal, VirtualDriver,
};
use logica_engine::contract::Event;
use logica_engine::{Actor, Engine, EngineConfig, Invocation};

const ID: &str = "test/sn-1";
const RATE: f64 = 1e6;
const BLOCK: u64 = 10_000;
const FAILS: &str = "The USB read from endpoint 0x81 failed: device not responding.";

/// Even while it is plugged in; every change of the plug counts one up.
type Plug = Arc<AtomicU32>;

struct Analyser {
    info: DeviceInfo,
    capabilities: Capabilities,
    samples: u64,
    plug: Plug,
    /// The plug when it was opened.
    opened: u32,
}

impl Analyser {
    fn there(&self) -> Result<(), DeviceError> {
        if self.plug.load(Ordering::Acquire) == self.opened { Ok(()) } else { Err(DeviceError::new(FAILS)) }
    }
}

impl Device for Analyser {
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
    /// A UART line with 0x55 at 100 kBd every 200 us; a long capture runs until it is ended.
    fn run(&mut self, sink: &mut dyn BlockSink, stop: &StopSignal) -> Result<RunOutcome, DeviceError> {
        self.there()?;
        let channel =
            ChannelInfo { index: 0, name: "CH0".into(), colour: None, enabled: true, threshold_volts: None };
        sink.begin(&[channel], &[Level::High], RATE)?;
        let mut at = 0;
        while at < self.samples && !stop.is_stopped() {
            self.there()?;
            let edges: Vec<u64> =
                (0..BLOCK / 200).flat_map(|b| (0..10).map(move |bit| at + b * 200 + 10 + bit * 10)).collect();
            sink.block(Block::Transitions { slot: 0, edges: &edges })?;
            at += BLOCK;
            sink.block(Block::Advance { end: at })?;
            std::thread::sleep(Duration::from_millis(1));
        }
        Ok(RunOutcome { samples: at, stopped: stop.is_stopped() })
    }
    fn set_output(&mut self, _: Output) -> Result<(), DeviceError> {
        self.there()
    }
    fn gone(&mut self) -> bool {
        self.there().is_err()
    }
    fn close(&mut self) {}
}

struct Driver(Plug);

impl VirtualDriver for Driver {
    fn id(&self) -> &str {
        "test"
    }
    fn name(&self) -> &str {
        "Test"
    }
    fn hotplug(&self) -> bool {
        true
    }
    fn enumerate(&self) -> Vec<DeviceInfo> {
        let mut info = logica_synthetic::SyntheticDriver.enumerate().remove(0);
        (info.id, info.driver) = (ID.into(), "test".into());
        if self.0.load(Ordering::Acquire).is_multiple_of(2) { vec![info] } else { Vec::new() }
    }
    fn open(&self, _: &str) -> Result<Box<dyn Device>, DeviceError> {
        let info = self.enumerate().pop().ok_or_else(|| DeviceError::new("No analyser is connected."))?;
        let limit = RateLimit { max_channels: 1, max_rate_hz: RATE, modes: Vec::new(), max_samples: None };
        let capabilities = Capabilities {
            channels: vec![0],
            rates_hz: vec![RATE],
            limits: vec![limit],
            modes: vec![CaptureMode::Stream],
            outputs: 1,
            ..Capabilities::none()
        };
        let opened = self.0.load(Ordering::Acquire);
        Ok(Box::new(Analyser { info, capabilities, samples: 0, plug: self.0.clone(), opened }))
    }
}

fn try_run(e: &mut Engine, command: &str, input: Value) -> Result<Value, String> {
    e.execute(&Actor::User, &Invocation { command: command.into(), input }).map_err(|x| x.message)
}

fn run(e: &mut Engine, command: &str, input: Value) -> Value {
    try_run(e, command, input).unwrap_or_else(|x| panic!("{command}: {x}"))
}

/// An engine that is connected to the analyser, and its plug.
fn connected() -> (Engine, Plug) {
    let plug = Plug::default();
    let mut e = Engine::new(EngineConfig { intake_thread: true, ..EngineConfig::default() });
    e.add_driver(Box::new(Driver(plug.clone())));
    run(&mut e, "device.list", json!({}));
    run(&mut e, "device.connect", json!({ "device": ID }));
    (e, plug)
}

fn change(plug: &Plug) {
    plug.fetch_add(1, Ordering::AcqRel);
}

fn configure(e: &mut Engine, samples: u64) {
    let config = json!({ "channels": [0], "sampleRateHz": RATE, "samples": samples, "mode": "stream" });
    run(e, "device.configure", json!({ "device": ID, "config": config }));
}

/// Starts a capture that only ends when something ends it, waits until it has data and gives its id.
fn long_capture(e: &mut Engine) -> String {
    configure(e, 1 << 40);
    let id =
        run(e, "capture.start", json!({ "device": ID, "wait": false }))["id"].as_str().unwrap().to_string();
    let since = Instant::now();
    while capture(e, &id).is_none_or(|c| c["sampleCount"].as_u64().unwrap() < 5 * BLOCK) {
        assert!(since.elapsed() < Duration::from_secs(20), "no data arrives");
        e.poll();
    }
    id
}

fn capture(e: &mut Engine, id: &str) -> Option<Value> {
    let s = run(e, "session.get", json!({}));
    s["captures"].as_array().unwrap().iter().find(|c| c["id"] == id).cloned()
}

fn wait_for_the_end(e: &mut Engine) {
    let since = Instant::now();
    while e.is_busy() {
        assert!(since.elapsed() < Duration::from_secs(20), "the capture does not end");
        e.poll();
    }
}

fn captures_whole(e: &mut Engine) {
    configure(e, 3 * BLOCK);
    let o = run(e, "capture.start", json!({ "device": ID }));
    assert_eq!(
        (&o["capture"]["sampleCount"], &o["capture"]["state"]),
        (&json!(3 * BLOCK), &json!("complete"))
    );
}

#[test]
fn unplugged_in_a_capture_it_keeps_the_samples_and_captures_again_once_plugged_in() {
    let (mut e, plug) = connected();
    let events = e.subscribe();
    let id = long_capture(&mut e);
    let uart =
        json!({ "capture": id, "protocol": "uart", "roles": { "data": 0 }, "settings": { "baud": 100_000 } });
    run(&mut e, "decoder.add", uart);
    change(&plug);
    wait_for_the_end(&mut e);

    let c = capture(&mut e, &id).unwrap();
    let samples = c["sampleCount"].as_u64().unwrap();
    assert_eq!(c["state"], "aborted");
    assert!(samples >= 5 * BLOCK, "{samples}");
    let why = c["failure"].as_str().unwrap();
    let plain = "The analyser was unplugged. What was captured until then is kept. Detail: ";
    assert!(why.starts_with(plain) && why.contains("not responding") && why.ends_with('.'), "{why}");
    assert_eq!(why.matches("is kept").count(), 1, "{why}");
    let note = format!("The capture failed after {samples} samples: {why}");
    assert!(c["notes"].as_array().unwrap().iter().any(|n| n["message"] == note.as_str()), "{c}");
    // one byte every 200 samples, up to the end
    let frames = c["decoders"][0]["frames"].as_u64().unwrap();
    assert!(frames.abs_diff(samples / 200) <= 1, "{frames} frames in {samples} samples");

    let events: Vec<Event> = events.try_iter().collect();
    assert!(events.iter().any(|ev| matches!(ev, Event::DeviceDisconnected { device } if device == ID)));
    assert!(
        events.iter().any(|ev| matches!(ev, Event::LeaseChanged { device, holder: None } if device == ID))
    );
    let listed = run(&mut e, "session.get", json!({}))["devices"][0].clone();
    assert_eq!(listed["connected"], false, "{listed}");
    assert!(listed["disconnectedWhy"].as_str().unwrap().contains("unplugged"), "{listed}");
    // while it is out, a start says so
    let refused = try_run(&mut e, "capture.start", json!({ "device": ID })).unwrap_err();
    assert!(refused.contains("Plug it in again"), "{refused}");
    assert_eq!(run(&mut e, "device.list", json!({}))["devices"], json!([]));

    change(&plug);
    let back = run(&mut e, "device.connect", json!({ "device": ID }));
    assert_eq!((&back["connected"], &back["disconnectedWhy"]), (&json!(true), &Value::Null), "{back}");
    captures_whole(&mut e);
}

#[test]
fn unplugged_and_back_while_idle_it_captures_without_a_failure() {
    // the window connects only what is not connected, so a new setting alone must do too
    for connect in [true, false] {
        let (mut e, plug) = connected();
        captures_whole(&mut e);
        change(&plug);
        change(&plug);
        if connect {
            run(&mut e, "device.connect", json!({ "device": ID }));
        }
        captures_whole(&mut e);
    }
}

#[test]
fn unplugged_while_idle_it_is_not_listed_as_connected() {
    let (mut e, plug) = connected();
    change(&plug);
    assert_eq!(run(&mut e, "device.list", json!({}))["devices"], json!([]));
    change(&plug);
    assert_eq!(run(&mut e, "device.list", json!({}))["devices"][0]["connected"], false);
}

#[test]
fn a_start_or_an_output_on_an_unplugged_analyser_says_so_and_lets_go_of_it() {
    let output = json!({ "index": 0, "enabled": true, "frequencyHz": 1000.0, "dutyPercent": 50.0 });
    for (command, input) in [
        ("capture.start", json!({ "device": ID })),
        ("output.set", json!({ "device": ID, "output": output })),
    ] {
        let (mut e, plug) = connected();
        configure(&mut e, BLOCK);
        change(&plug);
        let why = try_run(&mut e, command, input).unwrap_err();
        assert!(why.contains("The analyser was unplugged."), "{command}: {why}");
        assert_eq!(run(&mut e, "session.get", json!({}))["devices"][0]["connected"], false);
        change(&plug);
        run(&mut e, "device.connect", json!({ "device": ID }));
        captures_whole(&mut e);
    }
}
