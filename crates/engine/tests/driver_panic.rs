//! A driver that panics during a capture takes its handle with it (issue #317): the device counts
//! as disconnected, with why, its outputs are not reported as off, and connecting opens it anew.

use std::time::Duration;

use serde_json::{Value, json};

use logica_core::Level;
use logica_core::capture::ChannelInfo;
use logica_device::{
    Block, BlockSink, Capabilities, CaptureConfig, Device, DeviceError, DeviceInfo, OutputQueue, RunOutcome,
    StopSignal, VirtualDriver,
};
use logica_engine::{Actor, Engine, EngineConfig, Event, Invocation};

/// Panics before it begins the capture.
const AT_START: &str = "panic/start";
/// Panics after its first samples.
const MID: &str = "panic/mid";
/// Panics once asked to stop.
const AT_STOP: &str = "panic/stop";
/// Begins, then panics before anything arrives, as while a trigger is awaited.
const WAITING: &str = "panic/waiting";

struct Panics {
    inner: Box<dyn Device>,
    info: DeviceInfo,
    capabilities: Capabilities,
}

impl Device for Panics {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }
    fn capabilities(&self) -> &Capabilities {
        &self.capabilities
    }
    fn configure(&mut self, c: &CaptureConfig) -> Result<(), DeviceError> {
        self.inner.configure(c)
    }
    fn run(&mut self, sink: &mut dyn BlockSink, stop: &StopSignal) -> Result<RunOutcome, DeviceError> {
        assert!(self.info.id != AT_START, "a driver bug, on purpose");
        let channel =
            ChannelInfo { index: 0, name: "CH0".into(), colour: None, enabled: true, threshold_volts: None };
        sink.begin(&[channel], &[Level::Low], 1e8)?;
        assert!(self.info.id != WAITING, "a driver bug, on purpose");
        sink.block(Block::Advance { end: 1_000 })?;
        assert!(self.info.id != MID, "a driver bug, on purpose");
        while !stop.is_stopped() {
            std::thread::sleep(Duration::from_millis(1));
        }
        panic!("a driver bug, on purpose");
    }
    fn output_queue(&self) -> Option<OutputQueue> {
        Some(OutputQueue::new(|_| Ok(())))
    }
    fn close(&mut self) {}
}

struct Driver(&'static str);

impl VirtualDriver for Driver {
    fn id(&self) -> &str {
        self.0
    }
    fn name(&self) -> &str {
        "Panicking device"
    }
    fn enumerate(&self) -> Vec<DeviceInfo> {
        let mut info = logica_synthetic::SyntheticDriver.enumerate().remove(0);
        info.id = self.0.into();
        info.driver = self.0.into();
        vec![info]
    }
    fn open(&self, _: &str) -> Result<Box<dyn Device>, DeviceError> {
        let inner = logica_synthetic::SyntheticDriver.open("synthetic/mix")?;
        let capabilities = Capabilities { outputs: 1, ..inner.capabilities().clone() };
        Ok(Box::new(Panics { inner, info: self.enumerate().remove(0), capabilities }))
    }
}

fn engine() -> Engine {
    let mut e = Engine::new(EngineConfig { synthetic: true, ..EngineConfig::default() });
    for id in [AT_START, MID, AT_STOP, WAITING] {
        e.add_driver(Box::new(Driver(id)));
    }
    e
}

fn try_run(e: &mut Engine, command: &str, input: Value) -> Result<Value, String> {
    e.execute(&Actor::User, &Invocation { command: command.into(), input }).map_err(|x| x.message)
}

fn run(e: &mut Engine, command: &str, input: Value) -> Value {
    try_run(e, command, input).unwrap_or_else(|x| panic!("{command}: {x}"))
}

fn config(device: &str, samples: u64) -> Value {
    json!({ "device": device, "config": { "channels": [0], "sampleRateHz": 1e8, "samples": samples, "mode": "stream" } })
}

fn ready(e: &mut Engine, device: &str, samples: u64) {
    run(e, "device.list", json!({}));
    run(e, "device.connect", json!({ "device": device }));
    run(e, "device.configure", config(device, samples));
}

fn listed(e: &mut Engine, device: &str) -> Value {
    let list = run(e, "device.list", json!({}));
    list["devices"].as_array().unwrap().iter().find(|d| d["info"]["id"] == device).unwrap().clone()
}

fn failure(rx: &std::sync::mpsc::Receiver<Event>) -> String {
    rx.try_iter()
        .find_map(|ev| match ev {
            Event::CaptureDone { failure, .. } => failure,
            _ => None,
        })
        .expect("a failed capture.done")
}

/// The device is disconnected and says why, refuses what needs it, and works once connected.
fn is_lost_and_comes_back(e: &mut Engine, device: &str) {
    let d = listed(e, device);
    assert_eq!(d["connected"], false, "{d}");
    assert_eq!(d["capturing"], false, "{d}");
    assert_eq!(d["outputs"], json!([]), "nothing is reported as off: {d}");
    let why = d["disconnectedWhy"].as_str().expect("why").to_string();
    assert!(why.contains("Connect it again"), "{why}");
    assert!(why.contains("could not confirm that its outputs are off"), "{why}");
    assert_eq!(d["holder"], "user", "the lease is kept, as for any failed capture");

    // no setting goes to the dead handle's queue
    let output = json!({ "index": 0, "enabled": true, "frequencyHz": 1000.0, "dutyPercent": 50.0 });
    for (command, input) in [
        ("output.set", json!({ "device": device, "output": output })),
        ("capture.start", json!({ "device": device })),
        ("device.configure", config(device, 1_000)),
    ] {
        assert_eq!(try_run(e, command, input).unwrap_err(), why, "{command}");
    }
    // disconnecting what is disconnected already does not make the outputs known
    run(e, "device.disconnect", json!({ "device": device }));
    assert_eq!(listed(e, device)["disconnectedWhy"], why.as_str());

    ready(e, device, 1_000);
    let d = listed(e, device);
    assert_eq!(d["connected"], true, "{d}");
    assert!(d.get("disconnectedWhy").is_none_or(Value::is_null), "{d}");
    assert_eq!(d["outputs"][0]["enabled"], false);
}

#[test]
fn a_panic_at_the_start_or_mid_capture_disconnects_the_device() {
    for (device, kept) in [(AT_START, None), (MID, Some(1_000)), (WAITING, Some(0))] {
        let mut e = engine();
        let rx = e.subscribe();
        ready(&mut e, device, 1_000_000);
        let o = try_run(&mut e, "capture.start", json!({ "device": device }));
        assert!(failure(&rx).contains("so the device was disconnected"), "{device}");
        match kept {
            Some(n) => assert_eq!(o.expect("a capture began")["capture"]["sampleCount"], n, "{device}"),
            // no capture was made, so a start that waits fails with the reason
            None => {
                let why = o.expect_err("no capture");
                assert!(why.starts_with("The capture did not start on "), "{why}");
                assert!(why.contains("so the device was disconnected"), "{why}");
            }
        }
        is_lost_and_comes_back(&mut e, device);
    }
}

#[test]
fn a_panic_when_stopping_disconnects_the_device_and_leaves_others_alone() {
    let mut e = engine();
    let rx = e.subscribe();
    ready(&mut e, "synthetic/mix", 1_000);
    ready(&mut e, AT_STOP, 1_000_000);
    run(&mut e, "capture.start", json!({ "device": AT_STOP, "wait": false }));
    run(&mut e, "capture.stop", json!({ "device": AT_STOP }));
    assert!(failure(&rx).contains("so the device was disconnected"));
    is_lost_and_comes_back(&mut e, AT_STOP);
    assert_eq!(listed(&mut e, "synthetic/mix")["connected"], true);
    run(&mut e, "capture.start", json!({ "device": "synthetic/mix" }));
}

#[test]
fn a_panic_in_a_capture_of_two_devices_stops_the_other_and_keeps_it_connected() {
    let mut e = engine();
    let rx = e.subscribe();
    // longer than the test would wait: the other device has to be told to stop
    ready(&mut e, "synthetic/mix", 1 << 40);
    ready(&mut e, MID, 1 << 40);
    run(&mut e, "capture.start", json!({ "device": "synthetic/mix", "with": [MID], "wait": false }));
    let started = std::time::Instant::now();
    while e.is_capturing() {
        assert!(started.elapsed() < Duration::from_secs(60), "the other device was not stopped");
        e.poll();
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(failure(&rx).contains("so the device was disconnected"));
    let other = listed(&mut e, "synthetic/mix");
    assert_eq!(other["connected"], true, "{other}");
    run(&mut e, "device.configure", config("synthetic/mix", 1_000));
    run(&mut e, "capture.start", json!({ "device": "synthetic/mix" }));
    is_lost_and_comes_back(&mut e, MID);
}
