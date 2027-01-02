//! Held inputs (issue #449): what the engine asks a device and when, what the device list, the
//! event and the two commands say. The device is made up: `Wires` are the levels its captures see
//! and the inputs it holds.

use std::sync::{Arc, Mutex};

use serde_json::{Value, json};

use logica_core::capture::ChannelInfo;
use logica_core::store::Level;
use logica_device::{
    Block, BlockSink, Capabilities, CaptureConfig, Device, DeviceError, DeviceInfo, Output, RunOutcome,
    StopSignal, VirtualDriver,
};
use logica_engine::{Actor, Engine, EngineConfig, Event, Invocation};

const A: &str = "wires/a";
const B: &str = "wires/b";

#[derive(Default)]
struct Wires {
    /// HIGH throughout, and with an edge.
    high: Vec<u32>,
    busy: Vec<u32>,
    held: Vec<u32>,
    /// A device that cannot tell, as one with FNIRSI's firmware.
    mute: bool,
    /// Pulled out: every command to it fails.
    gone: bool,
    /// Every look and reload fails, with the device still there.
    fails: bool,
    looks: u32,
    reloads: u32,
}

struct Wired {
    info: DeviceInfo,
    capabilities: Capabilities,
    config: Option<CaptureConfig>,
    wires: Arc<Mutex<Wires>>,
    output: Output,
}

impl Device for Wired {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }
    fn capabilities(&self) -> &Capabilities {
        &self.capabilities
    }
    fn configure(&mut self, config: &CaptureConfig) -> Result<(), DeviceError> {
        self.config = Some(config.clone());
        Ok(())
    }
    fn run(&mut self, sink: &mut dyn BlockSink, _: &StopSignal) -> Result<RunOutcome, DeviceError> {
        let config = self.config.clone().unwrap();
        let wires = self.wires.lock().unwrap();
        let infos: Vec<ChannelInfo> = config
            .channels
            .iter()
            .map(|&index| ChannelInfo {
                index,
                name: format!("CH{index}"),
                colour: None,
                enabled: true,
                threshold_volts: None,
            })
            .collect();
        let high = |c: &u32| wires.high.contains(c) || wires.held.contains(c);
        let initial: Vec<Level> =
            config.channels.iter().map(|c| if high(c) { Level::High } else { Level::Low }).collect();
        sink.begin(&infos, &initial, config.sample_rate_hz)?;
        for (slot, channel) in config.channels.iter().enumerate() {
            if wires.busy.contains(channel) {
                sink.block(Block::Transitions { slot, edges: &[10, 20] })?;
            }
        }
        sink.block(Block::Advance { end: config.samples })?;
        Ok(RunOutcome { samples: config.samples, stopped: false })
    }
    fn held_inputs(&mut self) -> Result<Option<Vec<u32>>, DeviceError> {
        let mut wires = self.wires.lock().unwrap();
        if wires.gone {
            return Err(DeviceError::new("made up: the transfer failed"));
        }
        if wires.fails {
            return Err(DeviceError::new("made up: the design did not answer"));
        }
        if wires.mute {
            return Ok(None);
        }
        wires.looks += 1;
        Ok(Some(wires.held.clone()))
    }
    fn can_reload(&self) -> bool {
        !self.wires.lock().unwrap().mute
    }
    fn reload_fpga(&mut self) -> Result<(), DeviceError> {
        let mut wires = self.wires.lock().unwrap();
        if wires.gone {
            return Err(DeviceError::new("made up: the transfer failed"));
        }
        if wires.fails {
            return Err(DeviceError::new("made up: the design did not load"));
        }
        wires.reloads += 1;
        // the fake keeps what is wired HIGH (a device may free it), the rest is freed
        let high = wires.high.clone();
        wires.held.retain(|c| high.contains(c));
        self.output.enabled = false;
        Ok(())
    }
    fn set_output(&mut self, output: Output) -> Result<(), DeviceError> {
        self.output = output;
        Ok(())
    }
    fn output_state(&self, index: u32) -> Option<Output> {
        (index == 0).then_some(self.output)
    }
    fn gone(&mut self) -> bool {
        self.wires.lock().unwrap().gone
    }
    fn close(&mut self) {}
}

struct Driver([Arc<Mutex<Wires>>; 2]);

impl VirtualDriver for Driver {
    fn id(&self) -> &str {
        "wires"
    }
    fn name(&self) -> &str {
        "Made-up wires"
    }
    fn enumerate(&self) -> Vec<DeviceInfo> {
        [A, B]
            .map(|id| {
                let mut info = logica_synthetic::SyntheticDriver.enumerate().remove(0);
                (info.id, info.driver) = (id.into(), "wires".into());
                info
            })
            .to_vec()
    }
    fn open(&self, id: &str) -> Result<Box<dyn Device>, DeviceError> {
        let inner = logica_synthetic::SyntheticDriver.open("synthetic/mix")?;
        Ok(Box::new(Wired {
            info: self.enumerate().into_iter().find(|i| i.id == id).unwrap(),
            capabilities: Capabilities { outputs: 1, ..inner.capabilities().clone() },
            config: None,
            wires: Arc::clone(&self.0[usize::from(id == B)]),
            output: Output { index: 0, enabled: false, frequency_hz: 1e3, duty_percent: 50.0 },
        }))
    }
}

fn try_run(e: &mut Engine, command: &str, input: Value) -> Result<Value, String> {
    e.execute(&Actor::User, &Invocation { command: command.into(), input }).map_err(|x| x.message)
}

/// An engine with both devices connected and the given wires on the first.
fn engine(first: Wires) -> (Engine, [Arc<Mutex<Wires>>; 2]) {
    let wires = [Arc::new(Mutex::new(first)), Arc::default()];
    let mut e = Engine::new(EngineConfig::default());
    e.add_driver(Box::new(Driver(wires.clone())));
    try_run(&mut e, "device.list", json!({})).unwrap();
    for device in [A, B] {
        try_run(&mut e, "device.connect", json!({ "device": device })).unwrap();
    }
    (e, wires)
}

fn capture(e: &mut Engine, channels: &[u32], with: &[&str]) {
    let config = json!({ "channels": channels, "sampleRateHz": 1e6, "samples": 1000, "mode": "stream",
        "thresholdVolts": null, "trigger": null });
    for device in [A].iter().chain(with) {
        try_run(e, "device.configure", json!({ "device": device, "config": config })).unwrap();
    }
    let mut start = json!({ "device": A, "wait": true });
    if !with.is_empty() {
        start["with"] = json!(with);
    }
    try_run(e, "capture.start", start).unwrap();
    assert!(!e.is_capturing());
}

/// `heldInputs` of `device` in the list; `Null` when the list says nothing.
fn listed(e: &mut Engine, device: &str) -> Value {
    let list = try_run(e, "device.list", json!({})).unwrap();
    let devices = list["devices"].as_array().unwrap();
    devices.iter().find(|d| d["info"]["id"] == device).map_or(Value::Null, |d| d["heldInputs"].clone())
}

fn looks(wires: &Arc<Mutex<Wires>>) -> u32 {
    wires.lock().unwrap().looks
}

#[test]
fn connecting_looks_once_and_says_what_is_held() {
    let wires = Arc::new(Mutex::new(Wires { held: vec![3], ..Wires::default() }));
    let mut e = Engine::new(EngineConfig::default());
    e.add_driver(Box::new(Driver([wires.clone(), Arc::default()])));
    let events = e.subscribe();
    try_run(&mut e, "device.list", json!({})).unwrap();
    let entry = try_run(&mut e, "device.connect", json!({ "device": A })).unwrap();
    assert_eq!(entry["heldInputs"], json!([3]));
    assert_eq!(looks(&wires), 1);
    let said = events
        .try_iter()
        .any(|event| matches!(event, Event::DeviceInputs { device, held } if device == A && held == [3]));
    assert!(said);
}

#[test]
fn a_steady_high_on_a_free_input_is_the_signal_and_is_not_asked_about() {
    // 3.3 V that stays on a healthy input
    let (mut e, wires) = engine(Wires { high: vec![1], busy: vec![2], ..Wires::default() });
    capture(&mut e, &[0, 1, 2], &[]);
    capture(&mut e, &[0, 1, 2], &[]);
    assert_eq!(looks(&wires[0]), 1, "only at connecting");
    assert_eq!(listed(&mut e, A), json!([]));
}

#[test]
fn a_held_input_is_asked_again_after_a_capture_and_an_edge_or_a_low_frees_it_without_a_look() {
    let (mut e, wires) = engine(Wires { held: vec![1, 2], ..Wires::default() });
    capture(&mut e, &[0, 1], &[]);
    assert_eq!((looks(&wires[0]), listed(&mut e, A)), (2, json!([1, 2])));
    let session = try_run(&mut e, "session.get", json!({})).unwrap().to_string();
    assert!(session.contains("Held HIGH: CH1."), "{session}");
    // a channel that is not enabled gives no reason
    capture(&mut e, &[0], &[]);
    assert_eq!(looks(&wires[0]), 2);
    // driven LOW, then toggling: free
    wires[0].lock().unwrap().held.clear();
    capture(&mut e, &[1], &[]);
    wires[0].lock().unwrap().busy = vec![2];
    capture(&mut e, &[2], &[]);
    assert_eq!((looks(&wires[0]), listed(&mut e, A)), (2, json!([])));
}

#[test]
fn a_device_that_cannot_tell_gets_no_claim() {
    let (mut e, wires) = engine(Wires { mute: true, high: vec![1], ..Wires::default() });
    capture(&mut e, &[1], &[]);
    assert_eq!((looks(&wires[0]), listed(&mut e, A)), (0, Value::Null));
    for (command, why) in [("device.checkInputs", "cannot tell"), ("device.reload", "cannot reload")] {
        let error = try_run(&mut e, command, json!({ "device": A })).unwrap_err();
        assert!(error.contains(why), "{error}");
    }
    assert_eq!(wires[0].lock().unwrap().reloads, 0);
}

#[test]
fn a_look_that_failed_at_connecting_is_made_up_after_a_capture_with_a_steady_high() {
    let (mut e, wires) = engine(Wires::default());
    try_run(&mut e, "device.disconnect", json!({ "device": A })).unwrap();
    wires[0].lock().unwrap().mute = true;
    try_run(&mut e, "device.connect", json!({ "device": A })).unwrap();
    let mut first = wires[0].lock().unwrap();
    (first.mute, first.looks, first.held) = (false, 0, vec![1]);
    drop(first);
    capture(&mut e, &[1], &[]);
    assert_eq!((looks(&wires[0]), listed(&mut e, A)), (1, json!([1])));
}

#[test]
fn each_device_of_a_capture_is_judged_by_its_own_channels() {
    let (mut e, wires) = engine(Wires::default());
    wires[1].lock().unwrap().held = vec![1];
    try_run(&mut e, "device.checkInputs", json!({ "device": B })).unwrap();
    capture(&mut e, &[0, 1], &[B]);
    let session = try_run(&mut e, "session.get", json!({})).unwrap().to_string();
    let model = logica_synthetic::SyntheticDriver.enumerate().remove(0).model;
    assert!(session.contains(&format!("{model} 2: Held HIGH: CH1.")), "{session}");
    assert_eq!((looks(&wires[0]), looks(&wires[1])), (1, 3));
    assert_eq!((listed(&mut e, A), listed(&mut e, B)), (json!([]), json!([1])));
}

#[test]
fn a_reload_frees_what_is_not_wired_high_switches_outputs_off_and_looks_again() {
    let (mut e, wires) = engine(Wires { held: vec![1, 2], high: vec![2], ..Wires::default() });
    let output = json!({ "index": 0, "enabled": true, "frequencyHz": 1000.0, "dutyPercent": 50.0 });
    try_run(&mut e, "output.set", json!({ "device": A, "output": output })).unwrap();
    let reloaded = try_run(&mut e, "device.reload", json!({ "device": A })).unwrap();
    assert_eq!(reloaded, json!({ "held": [2] }));
    let reloads = wires[0].lock().unwrap().reloads;
    assert_eq!((reloads, listed(&mut e, A)), (1, json!([2])));
    let list = try_run(&mut e, "device.list", json!({})).unwrap();
    assert_eq!(list["devices"][0]["outputs"][0]["enabled"], false, "and stays off");
    let session = try_run(&mut e, "session.get", json!({})).unwrap();
    let recent = session.to_string();
    assert!(recent.contains("held HIGH"), "{recent}");
}

#[test]
fn a_reload_needs_the_lease_and_is_not_undone() {
    let (mut e, _wires) = engine(Wires::default());
    let agent = Actor::Agent("a".into());
    let call = Invocation { command: "device.reload".into(), input: json!({ "device": A }) };
    assert!(e.execute(&agent, &call).is_err(), "the person holds the device");
    try_run(&mut e, "device.reload", json!({ "device": A })).unwrap();
    assert!(try_run(&mut e, "history.undo", json!({})).is_err());
}

#[test]
fn a_device_unplugged_during_a_look_or_a_reload_is_dropped_and_claims_nothing() {
    for command in ["device.checkInputs", "device.reload"] {
        let (mut e, wires) = engine(Wires { held: vec![1], ..Wires::default() });
        wires[0].lock().unwrap().gone = true;
        let error = try_run(&mut e, command, json!({ "device": A })).unwrap_err();
        assert!(error.contains("unplugged"), "{error}");
        assert_eq!(listed(&mut e, A), Value::Null);
    }
}

#[test]
fn a_failed_look_or_reload_keeps_what_was_found_and_the_reload_stays_possible() {
    let (mut e, wires) = engine(Wires { held: vec![1], ..Wires::default() });
    wires[0].lock().unwrap().fails = true;
    for (command, why) in [("device.checkInputs", "look for held"), ("device.reload", "reload failed")] {
        let error = try_run(&mut e, command, json!({ "device": A })).unwrap_err();
        assert!(error.contains(why), "{error}");
        assert_eq!(listed(&mut e, A), json!([1]));
    }
    wires[0].lock().unwrap().fails = false;
    assert_eq!(try_run(&mut e, "device.reload", json!({ "device": A })).unwrap(), json!({ "held": [] }));
}
