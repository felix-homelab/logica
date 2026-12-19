//! How a capture ends (`docs/architecture.md`, "Captures"): a stop by the person and a failure
//! both leave the state `aborted` and keep the data, and only a failure carries its reason in
//! `failure`, in the summary, the event and a saved file.

use serde_json::{Value, json};

use logica_core::Level;
use logica_core::capture::ChannelInfo;
use logica_device::{
    Block, BlockSink, Capabilities, CaptureConfig, Device, DeviceError, DeviceInfo, RunOutcome, StopSignal,
    VirtualDriver,
};
use logica_engine::{Actor, Engine, EngineConfig, Event, Invocation};

const FAILING: &str = "failing/cable";

fn run(e: &mut Engine, command: &str, input: Value) -> Value {
    e.execute(&Actor::User, &Invocation { command: command.into(), input })
        .unwrap_or_else(|x| panic!("{command}: {}", x.message))
}

/// A device that delivers a little and then fails, as when the cable is pulled.
struct Failing {
    inner: Box<dyn Device>,
    info: DeviceInfo,
}

impl Device for Failing {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }
    fn capabilities(&self) -> &Capabilities {
        self.inner.capabilities()
    }
    fn configure(&mut self, c: &CaptureConfig) -> Result<(), DeviceError> {
        self.inner.configure(c)
    }
    fn run(&mut self, sink: &mut dyn BlockSink, _: &StopSignal) -> Result<RunOutcome, DeviceError> {
        let ch =
            ChannelInfo { index: 0, name: "CH0".into(), colour: None, enabled: true, threshold_volts: None };
        sink.begin(&[ch], &[Level::Low], 1e8)?;
        sink.block(Block::Transitions { slot: 0, edges: &[10, 20, 30] })?;
        sink.block(Block::Advance { end: 1_000 })?;
        Err(DeviceError::new("The cable came loose."))
    }
    fn close(&mut self) {}
}

struct FailingDriver(Box<dyn VirtualDriver>);

impl VirtualDriver for FailingDriver {
    fn id(&self) -> &str {
        "failing"
    }
    fn name(&self) -> &str {
        "Failing device"
    }
    fn enumerate(&self) -> Vec<DeviceInfo> {
        let mut info = self.0.enumerate().remove(0);
        info.id = FAILING.into();
        info.driver = "failing".into();
        vec![info]
    }
    fn open(&self, _: &str) -> Result<Box<dyn Device>, DeviceError> {
        let inner = self.0.open("synthetic/mix")?;
        let info = self.enumerate().remove(0);
        Ok(Box::new(Failing { inner, info }))
    }
}

fn engine() -> Engine {
    let mut e = Engine::new(EngineConfig { synthetic: true, ..EngineConfig::default() });
    e.add_driver(Box::new(FailingDriver(Box::new(logica_synthetic::SyntheticDriver))));
    e
}

fn configure(e: &mut Engine, device: &str, samples: u64) {
    run(e, "device.list", json!({}));
    run(e, "device.connect", json!({ "device": device }));
    run(
        e,
        "device.configure",
        json!({ "device": device, "config": { "channels": [0], "sampleRateHz": 1e8, "samples": samples, "mode": "stream" } }),
    );
}

fn summary(e: &mut Engine, id: &str) -> Value {
    let s = run(e, "session.get", json!({}));
    s["captures"].as_array().unwrap().iter().find(|c| c["id"] == id).cloned().unwrap()
}

fn done(rx: &std::sync::mpsc::Receiver<Event>, id: &str) -> Event {
    rx.try_iter()
        .find(|ev| matches!(ev, Event::CaptureDone { capture, .. } if capture == id))
        .expect("capture.done")
}

#[test]
fn a_complete_capture_has_no_failure() {
    let mut e = engine();
    let rx = e.subscribe();
    configure(&mut e, "synthetic/mix", 1_000_000);
    let o = run(&mut e, "capture.start", json!({ "device": "synthetic/mix" }));
    let id = o["id"].as_str().unwrap();
    let c = summary(&mut e, id);
    assert_eq!(c["state"], "complete");
    assert!(c.get("failure").is_none(), "{c}");
    let Event::CaptureDone { stopped, failure, .. } = done(&rx, id) else { unreachable!() };
    assert!(!stopped);
    assert_eq!(failure, None);
}

#[test]
fn a_device_error_mid_capture_is_a_failure_with_its_reason_and_the_data_kept() {
    let mut e = engine();
    let rx = e.subscribe();
    configure(&mut e, FAILING, 1_000_000);
    let o = run(&mut e, "capture.start", json!({ "device": FAILING }));
    let id = o["id"].as_str().unwrap().to_string();
    let c = summary(&mut e, &id);
    assert_eq!(c["state"], "aborted");
    assert_eq!(c["failure"], "The cable came loose.");
    assert_eq!(c["sampleCount"], 1_000, "what arrived is kept");
    let notes = c["notes"].to_string();
    assert!(notes.contains("failed after 1000 samples"), "{notes}");
    // the event says it ended early (as before) and why
    let Event::CaptureDone { stopped, failure, samples, .. } = done(&rx, &id) else { unreachable!() };
    assert!(stopped);
    assert_eq!(failure.as_deref(), Some("The cable came loose."));
    assert_eq!(samples, 1_000);
    let json = serde_json::to_value(Event::CaptureDone { capture: id, samples, stopped, failure }).unwrap();
    assert_eq!(json["failure"], "The cable came loose.");
}

#[test]
fn a_failure_is_saved_and_read_back_and_a_stop_leaves_none() {
    let dir = std::env::temp_dir().join(format!("logica-capture-end-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("failed.lacap");
    let mut e = engine();
    configure(&mut e, FAILING, 1_000_000);
    let o = run(&mut e, "capture.start", json!({ "device": FAILING }));
    let id = o["id"].as_str().unwrap().to_string();
    run(&mut e, "file.save", json!({ "capture": id, "path": path }));
    run(&mut e, "capture.close", json!({ "capture": id }));
    let opened = run(&mut e, "file.open", json!({ "path": path }));
    let c = &opened["capture"];
    assert_eq!(c["state"], "aborted");
    assert_eq!(c["failure"], "The cable came loose.");

    // a capture stopped by the person has none, in the summary or the event
    let rx = e.subscribe();
    configure(&mut e, "synthetic/mix", 50_000_000_000);
    let o = run(&mut e, "capture.start", json!({ "device": "synthetic/mix", "wait": false }));
    let id = o["id"].as_str().unwrap().to_string();
    run(&mut e, "capture.stop", json!({ "device": "synthetic/mix" }));
    let c = summary(&mut e, &id);
    assert_eq!(c["state"], "aborted");
    assert!(c.get("failure").is_none(), "{c}");
    let Event::CaptureDone { stopped, failure, .. } = done(&rx, &id) else { unreachable!() };
    assert!(stopped);
    assert_eq!(failure, None);
    std::fs::remove_dir_all(&dir).ok();
}
