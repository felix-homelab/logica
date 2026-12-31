//! What a device says of its outputs stands in the device list (`Device::output_state`): a
//! value it rounded, an output it switched off by itself, and an off it could not confirm.

use serde_json::{Value, json};

use logica_device::{
    BlockSink, Capabilities, CaptureConfig, Device, DeviceError, DeviceInfo, Output, RunOutcome, StopSignal,
    VirtualDriver,
};
use logica_engine::{Actor, Engine, EngineConfig, Invocation};

const DEVICE: &str = "rounding/outputs";

/// Makes frequencies in whole kilohertz. Its capture fails and switches the output off; with
/// `stuck` its close cannot confirm the off.
struct Rounding {
    info: DeviceInfo,
    capabilities: Capabilities,
    output: Output,
    stuck: bool,
    /// The device switched it off without a command, and says so once asked again.
    slept: bool,
    /// Its capture runs until it is stopped, and leaves the output alone.
    captures: bool,
}

impl Device for Rounding {
    fn gone(&mut self) -> bool {
        false
    }

    fn info(&self) -> &DeviceInfo {
        &self.info
    }
    fn capabilities(&self) -> &Capabilities {
        &self.capabilities
    }
    fn configure(&mut self, _: &CaptureConfig) -> Result<(), DeviceError> {
        Ok(())
    }
    fn run(&mut self, _: &mut dyn BlockSink, stop: &StopSignal) -> Result<RunOutcome, DeviceError> {
        if self.captures {
            while !stop.is_stopped() {
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
            return Err(DeviceError::new("Stopped before the first sample."));
        }
        self.output.enabled = false;
        Err(DeviceError::new("The cable came loose."))
    }
    fn set_output(&mut self, output: Output) -> Result<(), DeviceError> {
        if output.frequency_hz > 1e6 {
            self.output.enabled = false;
            return Err(DeviceError::new("Not confirmed; every output was switched off."));
        }
        let frequency_hz = (output.frequency_hz / 1e3).round() * 1e3;
        self.output = Output { frequency_hz, ..output };
        Ok(())
    }
    fn output_state(&self, index: u32) -> Option<Output> {
        (index == 0).then_some(self.output)
    }
    fn refresh_outputs(&mut self) {
        self.output.enabled &= !self.slept;
    }
    fn close(&mut self) {
        self.output.enabled &= self.stuck;
    }
}

#[derive(Default)]
struct Driver {
    stuck: bool,
    slept: bool,
    captures: bool,
}

impl VirtualDriver for Driver {
    fn id(&self) -> &str {
        "rounding"
    }
    fn name(&self) -> &str {
        "Rounding device"
    }
    fn enumerate(&self) -> Vec<DeviceInfo> {
        let mut info = logica_synthetic::SyntheticDriver.enumerate().remove(0);
        info.id = DEVICE.into();
        info.driver = "rounding".into();
        vec![info]
    }
    fn open(&self, _: &str) -> Result<Box<dyn Device>, DeviceError> {
        let inner = logica_synthetic::SyntheticDriver.open("synthetic/mix")?;
        let capabilities = Capabilities { outputs: 1, ..inner.capabilities().clone() };
        let info = self.enumerate().remove(0);
        let output = Output { index: 0, enabled: false, frequency_hz: 1e3, duty_percent: 50.0 };
        Ok(Box::new(Rounding {
            info,
            capabilities,
            output,
            stuck: self.stuck,
            slept: self.slept,
            captures: self.captures,
        }))
    }
}

fn try_run(e: &mut Engine, command: &str, input: Value) -> Result<Value, String> {
    e.execute(&Actor::User, &Invocation { command: command.into(), input }).map_err(|x| x.message)
}

fn connected(stuck: bool) -> Engine {
    engine_with(Driver { stuck, ..Driver::default() })
}

fn engine_with(driver: Driver) -> Engine {
    let mut e = Engine::new(EngineConfig::default());
    e.add_driver(Box::new(driver));
    try_run(&mut e, "device.list", json!({})).unwrap();
    try_run(&mut e, "device.connect", json!({ "device": DEVICE })).unwrap();
    e
}

fn set(e: &mut Engine, frequency_hz: f64) -> Result<Value, String> {
    let output = json!({ "index": 0, "enabled": true, "frequencyHz": frequency_hz, "dutyPercent": 50.0 });
    try_run(e, "output.set", json!({ "device": DEVICE, "output": output }))
}

fn listed(e: &mut Engine) -> Value {
    let list = try_run(e, "device.list", json!({})).unwrap();
    let devices = list["devices"].as_array().unwrap();
    devices.iter().find(|d| d["info"]["id"] == DEVICE).unwrap()["outputs"][0].clone()
}

#[test]
fn the_list_has_the_devices_own_values() {
    let mut e = connected(false);
    set(&mut e, 12_345.0).unwrap();
    assert_eq!(listed(&mut e)["frequencyHz"], 12_000.0);
    // an error after which the device switched it off
    let error = set(&mut e, 2e6).unwrap_err();
    assert!(error.contains("switched off"), "{error}");
    assert_eq!(listed(&mut e)["enabled"], false);
}

#[test]
fn the_list_and_the_session_ask_the_device_again() {
    for command in ["device.list", "session.get"] {
        let mut e = engine_with(Driver { slept: true, ..Driver::default() });
        set(&mut e, 1_000.0).unwrap();
        let out = try_run(&mut e, command, json!({})).unwrap();
        let devices = out["devices"].as_array().unwrap();
        let entry = devices.iter().find(|d| d["info"]["id"] == DEVICE).unwrap();
        assert_eq!(entry["outputs"][0]["enabled"], false, "{command}");
    }
}

#[test]
fn an_output_a_failed_capture_switched_off_is_listed_off() {
    let mut e = connected(false);
    set(&mut e, 1_000.0).unwrap();
    let config = json!({ "channels": [0], "sampleRateHz": 1e8, "samples": 100, "mode": "stream" });
    try_run(&mut e, "device.configure", json!({ "device": DEVICE, "config": config })).unwrap();
    let _ = try_run(&mut e, "capture.start", json!({ "device": DEVICE }));
    assert_eq!(listed(&mut e)["enabled"], false);
}

#[test]
fn a_change_a_running_capture_cannot_take_is_refused_and_not_made_later() {
    let mut e = engine_with(Driver { captures: true, ..Driver::default() });
    set(&mut e, 1_000.0).unwrap();
    let config = json!({ "channels": [0], "sampleRateHz": 1e8, "samples": 100, "mode": "stream" });
    try_run(&mut e, "device.configure", json!({ "device": DEVICE, "config": config })).unwrap();
    try_run(&mut e, "capture.start", json!({ "device": DEVICE, "wait": false })).unwrap();
    let error = set(&mut e, 5_000.0).unwrap_err();
    assert!(error.contains("The output was not changed"), "{error}");
    assert!(error.contains("once the capture has ended, or stop the capture first"), "{error}");
    assert_eq!(listed(&mut e)["frequencyHz"], 1_000.0, "the list says what the output does");
    // stopped, as the message says: what was refused is not made up for, and a new change goes
    let _ = try_run(&mut e, "capture.stop", json!({ "device": DEVICE }));
    assert!(!e.is_capturing());
    assert_eq!(listed(&mut e)["frequencyHz"], 1_000.0);
    set(&mut e, 7_000.0).unwrap();
    assert_eq!(listed(&mut e)["frequencyHz"], 7_000.0);
}

#[test]
fn an_off_that_is_not_confirmed_at_disconnect_is_an_error() {
    let mut e = connected(true);
    set(&mut e, 1_000.0).unwrap();
    let error = try_run(&mut e, "device.disconnect", json!({ "device": DEVICE })).unwrap_err();
    assert!(error.contains("could not confirm that output 0 is off"), "{error}");
    let mut e = connected(false);
    set(&mut e, 1_000.0).unwrap();
    try_run(&mut e, "device.disconnect", json!({ "device": DEVICE })).unwrap();
}
