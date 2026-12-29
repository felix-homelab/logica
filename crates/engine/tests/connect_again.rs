//! A device that could not be used when it was last looked at (issue #445): a command that would
//! refuse it for that asks its driver again first, so that a client that never lists the devices
//! gets through as soon as the device is ready.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use logica_core::Level;
use logica_core::capture::ChannelInfo;
use logica_device::{
    BlockSink, Capabilities, CaptureConfig, CaptureMode, Device, DeviceError, DeviceInfo, RateLimit,
    RunOutcome, StopSignal, VirtualDriver,
};
use logica_engine::{Actor, Engine, EngineConfig, Invocation};

/// Always ready.
const OTHER: &str = "test/other";
const DLA: &str = "test/dla";
const STARTING: &str = "Its FPGA design is still starting.";
const IN_USE: &str = "Another program has it open.";
const RATE: f64 = 1e6;

#[derive(Clone, Copy, Default, PartialEq)]
enum State {
    #[default]
    Out,
    Starting,
    InUse,
    Ready,
}

#[derive(Default)]
struct Usb {
    dla: State,
    /// How often the driver was asked for its devices.
    asked: u32,
}

type Shared = Arc<Mutex<Usb>>;

struct Analyser {
    info: DeviceInfo,
    capabilities: Capabilities,
}

impl Device for Analyser {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }
    fn capabilities(&self) -> &Capabilities {
        &self.capabilities
    }
    fn configure(&mut self, _: &CaptureConfig) -> Result<(), DeviceError> {
        Ok(())
    }
    /// Captures nothing until it is stopped.
    fn run(&mut self, sink: &mut dyn BlockSink, stop: &StopSignal) -> Result<RunOutcome, DeviceError> {
        let channel =
            ChannelInfo { index: 0, name: "CH0".into(), colour: None, enabled: true, threshold_volts: None };
        sink.begin(&[channel], &[Level::High], RATE)?;
        while !stop.is_stopped() {
            std::thread::sleep(Duration::from_millis(1));
        }
        Ok(RunOutcome { samples: 0, stopped: true })
    }
    fn gone(&mut self) -> bool {
        false
    }
    fn close(&mut self) {}
}

struct Driver(Shared);

fn info(id: &str) -> DeviceInfo {
    let mut info = logica_synthetic::SyntheticDriver.enumerate().remove(0);
    (info.id, info.driver) = (id.into(), "test".into());
    info
}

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
        let mut usb = self.0.lock().unwrap();
        usb.asked += 1;
        let mut dla = info(DLA);
        match usb.dla {
            State::Out => return vec![info(OTHER)],
            State::Starting => dla.waiting = Some(STARTING.into()),
            State::InUse => dla.problem = Some(IN_USE.into()),
            State::Ready => {}
        }
        vec![info(OTHER), dla]
    }
    fn open(&self, id: &str) -> Result<Box<dyn Device>, DeviceError> {
        let limit = RateLimit { max_channels: 1, max_rate_hz: RATE, modes: Vec::new(), max_samples: None };
        let capabilities = Capabilities {
            channels: vec![0],
            rates_hz: vec![RATE],
            limits: vec![limit],
            modes: vec![CaptureMode::Stream],
            ..Capabilities::none()
        };
        Ok(Box::new(Analyser { info: info(id), capabilities }))
    }
}

fn try_run(e: &mut Engine, command: &str, input: Value) -> Result<Value, String> {
    e.execute(&Actor::User, &Invocation { command: command.into(), input }).map_err(|x| x.message)
}

fn connect(e: &mut Engine) -> Result<Value, String> {
    try_run(e, "device.connect", json!({ "device": DLA }))
}

/// An engine that listed its devices once, while the analyser was not plugged in.
fn listed_without_it() -> (Engine, Shared) {
    let usb = Shared::default();
    let mut e = Engine::new(EngineConfig::default());
    e.add_driver(Box::new(Driver(usb.clone())));
    let listed = try_run(&mut e, "device.list", json!({})).unwrap();
    assert_eq!(listed["devices"].as_array().unwrap().len(), 1);
    (e, usb)
}

fn is_now(usb: &Shared, state: State) {
    usb.lock().unwrap().dla = state;
}

#[test]
fn a_client_that_only_connects_gets_through_once_the_analyser_has_started() {
    let (mut e, usb) = listed_without_it();
    is_now(&usb, State::Starting);
    for _ in 0..2 {
        let refused = connect(&mut e).unwrap_err();
        assert!(refused.contains("cannot be connected") && refused.ends_with(STARTING), "{refused}");
    }
    is_now(&usb, State::Ready);
    let d = connect(&mut e).unwrap();
    assert_eq!((&d["connected"], &d["info"]["waiting"]), (&json!(true), &Value::Null), "{d}");
    assert_eq!(d["capabilities"]["channels"], json!([0]), "what it can do is from now too");
}

#[test]
fn the_driver_is_asked_once_for_a_refusal_and_not_at_all_for_a_ready_analyser() {
    let (mut e, usb) = listed_without_it();
    is_now(&usb, State::Starting);
    connect(&mut e).unwrap_err();
    let asked = || usb.lock().unwrap().asked;
    let before = asked();
    connect(&mut e).unwrap_err();
    assert_eq!(asked(), before + 1);
    is_now(&usb, State::Ready);
    connect(&mut e).unwrap();
    assert_eq!(asked(), before + 2);
    connect(&mut e).unwrap();
    assert_eq!(asked(), before + 2, "connected already");
}

#[test]
fn an_analyser_that_left_meanwhile_is_not_refused_for_what_it_was() {
    let (mut e, usb) = listed_without_it();
    is_now(&usb, State::Starting);
    connect(&mut e).unwrap_err();
    is_now(&usb, State::Out);
    let refused = connect(&mut e).unwrap_err();
    assert!(refused.starts_with("There is no device"), "{refused}");
}

#[test]
fn a_firmware_file_is_looked_at_once_no_other_program_holds_the_analyser() {
    let (mut e, usb) = listed_without_it();
    is_now(&usb, State::InUse);
    let input = json!({ "device": DLA, "path": "/no/such/firmware/file" });
    for command in ["firmware.inspect", "firmware.update"] {
        let refused = try_run(&mut e, command, input.clone()).unwrap_err();
        assert!(refused.ends_with(IN_USE), "{command}: {refused}");
    }
    is_now(&usb, State::Ready);
    for command in ["firmware.inspect", "firmware.update"] {
        let refused = try_run(&mut e, command, input.clone()).unwrap_err();
        assert!(refused.contains("could not be read"), "{command}: {refused}");
    }
}

#[test]
fn during_a_capture_nobody_is_asked_and_the_refusal_says_so() {
    let (mut e, usb) = listed_without_it();
    is_now(&usb, State::Starting);
    connect(&mut e).unwrap_err();
    let config = json!({ "channels": [0], "sampleRateHz": RATE, "samples": 1000, "mode": "stream" });
    for (command, input) in [
        ("device.connect", json!({ "device": OTHER })),
        ("device.configure", json!({ "device": OTHER, "config": config })),
        ("capture.start", json!({ "device": OTHER, "wait": false })),
    ] {
        try_run(&mut e, command, input).unwrap();
    }
    is_now(&usb, State::Ready);
    let asked = usb.lock().unwrap().asked;
    let refused = connect(&mut e).unwrap_err();
    assert!(refused.contains("when the running capture has ended"), "{refused}");
    assert_eq!(usb.lock().unwrap().asked, asked);

    try_run(&mut e, "capture.stop", json!({ "device": OTHER })).unwrap();
    let since = Instant::now();
    while e.is_busy() {
        assert!(since.elapsed() < Duration::from_secs(20), "the capture does not end");
        e.poll();
    }
    connect(&mut e).unwrap();
}
