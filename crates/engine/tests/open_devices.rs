//! What `device.list` does with analysers that are open (issue #397): the driver leaves them out,
//! as it cannot open them again, and the engine keeps them listed, once, without touching them.

use std::sync::{Arc, Mutex};

use serde_json::{Value, json};

use logica_device::{
    BlockSink, Capabilities, CaptureConfig, Device, DeviceError, DeviceInfo, RunOutcome, StopSignal,
    VirtualDriver,
};
use logica_engine::{Actor, Engine, EngineConfig, Invocation};

const A: &str = "test/sn-a";
const B: &str = "test/sn-b";
const TAKEN: &str = "It is connected, but another program has it open.";

/// The analysers on USB, and what was done with them.
#[derive(Default)]
struct Usb {
    connected: Vec<&'static str>,
    open: Vec<String>,
    /// What another program holds.
    taken: Vec<&'static str>,
    /// How often one was opened.
    opened: u32,
}

type Shared = Arc<Mutex<Usb>>;

struct Analyser {
    info: DeviceInfo,
    capabilities: Capabilities,
    usb: Shared,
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
    fn run(&mut self, _: &mut dyn BlockSink, _: &StopSignal) -> Result<RunOutcome, DeviceError> {
        Err(DeviceError::new("It captures nothing here."))
    }
    fn gone(&mut self) -> bool {
        !self.usb.lock().unwrap().connected.iter().any(|id| *id == self.info.id)
    }
    fn close(&mut self) {}
}

impl Drop for Analyser {
    fn drop(&mut self) {
        self.usb.lock().unwrap().open.retain(|id| *id != self.info.id);
    }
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
        let usb = self.0.lock().unwrap();
        let free = usb.connected.iter().filter(|id| !usb.open.iter().any(|open| open == *id));
        free.map(|id| {
            let mut info = info(id);
            info.problem = usb.taken.contains(id).then(|| TAKEN.into());
            info
        })
        .collect()
    }
    fn open(&self, id: &str) -> Result<Box<dyn Device>, DeviceError> {
        let mut usb = self.0.lock().unwrap();
        assert!(!usb.open.iter().any(|open| open == id), "{id} is open and was opened again");
        usb.open.push(id.into());
        usb.opened += 1;
        Ok(Box::new(Analyser { info: info(id), capabilities: Capabilities::none(), usb: self.0.clone() }))
    }
}

fn try_run(e: &mut Engine, command: &str, input: Value) -> Result<Value, String> {
    e.execute(&Actor::User, &Invocation { command: command.into(), input }).map_err(|x| x.message)
}

fn connect(e: &mut Engine, id: &str) {
    try_run(e, "device.connect", json!({ "device": id })).unwrap();
}

/// The ids `device.list` gives, each with whether it is connected.
fn list(e: &mut Engine) -> Vec<(String, bool)> {
    let listed = try_run(e, "device.list", json!({})).unwrap();
    let entry = |d: &Value| (d["info"]["id"].as_str().unwrap().into(), d["connected"].as_bool().unwrap());
    listed["devices"].as_array().unwrap().iter().map(entry).collect()
}

/// An engine that is connected to A.
fn connected() -> (Engine, Shared) {
    let usb = Shared::default();
    usb.lock().unwrap().connected.push(A);
    let mut e = Engine::new(EngineConfig::default());
    e.add_driver(Box::new(Driver(usb.clone())));
    assert_eq!(list(&mut e), [(A.into(), false)]);
    connect(&mut e, A);
    (e, usb)
}

#[test]
fn a_connected_analyser_is_listed_once_with_its_state_and_not_opened_again() {
    let (mut e, usb) = connected();
    let opened = usb.lock().unwrap().opened;
    for _ in 0..3 {
        assert_eq!(list(&mut e), [(A.into(), true)]);
    }
    assert_eq!(usb.lock().unwrap().opened, opened);
    try_run(&mut e, "device.disconnect", json!({ "device": A })).unwrap();
    assert_eq!(list(&mut e), [(A.into(), false)], "closed, the driver lists it again");
}

#[test]
fn a_second_analyser_appears_and_connects_while_the_first_is_open() {
    let (mut e, usb) = connected();
    usb.lock().unwrap().connected.push(B);
    assert_eq!(list(&mut e), [(A.into(), true), (B.into(), false)]);
    connect(&mut e, B);
    assert_eq!(list(&mut e), [(A.into(), true), (B.into(), true)]);
}

#[test]
fn an_open_analyser_that_is_gone_leaves_the_list_and_the_other_stays() {
    let (mut e, usb) = connected();
    usb.lock().unwrap().connected.push(B);
    connect(&mut e, B);
    usb.lock().unwrap().connected.retain(|id| *id != A);
    assert_eq!(list(&mut e), [(B.into(), true)]);
    usb.lock().unwrap().connected.push(A);
    assert_eq!(list(&mut e), [(B.into(), true), (A.into(), false)]);
}

#[test]
fn an_analyser_that_another_program_holds_is_listed_with_the_reason() {
    let (mut e, usb) = connected();
    {
        let mut usb = usb.lock().unwrap();
        usb.connected.push(B);
        usb.taken.push(B);
    }
    assert_eq!(list(&mut e), [(A.into(), true), (B.into(), false)]);
    let why = try_run(&mut e, "device.connect", json!({ "device": B })).unwrap_err();
    assert!(why.contains(TAKEN), "{why}");
}
