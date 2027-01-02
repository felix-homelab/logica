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
/// Fails after its first channel ran ahead of the second.
const AHEAD: &str = "failing/ahead";
/// Panics instead of returning an error: a bug in a driver.
const PANICS: &str = "failing/panic";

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
    fn gone(&mut self) -> bool {
        false
    }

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
        let ch = |index: u32| ChannelInfo {
            index,
            name: format!("CH{index}"),
            colour: None,
            enabled: true,
            threshold_volts: None,
        };
        let ahead = self.info.id == AHEAD;
        if ahead {
            sink.begin(&[ch(0), ch(1)], &[Level::Low, Level::Low], 1e8)?;
        } else {
            sink.begin(&[ch(0)], &[Level::Low], 1e8)?;
        }
        sink.block(Block::Transitions { slot: 0, edges: &[10, 20, 30] })?;
        sink.block(Block::Advance { end: 1_000 })?;
        assert!(self.info.id != PANICS, "a driver bug, on purpose");
        if ahead {
            // the next tile reached the first channel only
            sink.block(Block::Transitions { slot: 0, edges: &[1_500, 2_500] })?;
        }
        Err(DeviceError::new("The cable came loose."))
    }
    fn close(&mut self) {}
}

struct FailingDriver(Box<dyn VirtualDriver>, &'static str);

impl VirtualDriver for FailingDriver {
    fn id(&self) -> &str {
        self.1
    }
    fn name(&self) -> &str {
        "Failing device"
    }
    fn enumerate(&self) -> Vec<DeviceInfo> {
        let mut info = self.0.enumerate().remove(0);
        info.id = self.1.into();
        info.driver = self.1.into();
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
    e.add_driver(Box::new(FailingDriver(Box::new(logica_synthetic::SyntheticDriver), FAILING)));
    e.add_driver(Box::new(FailingDriver(Box::new(logica_synthetic::SyntheticDriver), AHEAD)));
    e.add_driver(Box::new(FailingDriver(Box::new(logica_synthetic::SyntheticDriver), PANICS)));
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
    assert_eq!(c["failure"], "The cable came loose. What was captured until then is kept.");
    assert_eq!(c["sampleCount"], 1_000, "what arrived is kept");
    let notes = c["notes"].to_string();
    assert!(notes.contains("failed after 1000 samples"), "{notes}");
    // the event says it ended early (as before) and why
    let Event::CaptureDone { stopped, failure, samples, .. } = done(&rx, &id) else { unreachable!() };
    assert!(stopped);
    assert_eq!(failure.as_deref(), Some("The cable came loose. What was captured until then is kept."));
    assert_eq!(samples, 1_000);
    let json =
        serde_json::to_value(Event::CaptureDone { capture: id, samples, stopped, failure, limit: None })
            .unwrap();
    assert_eq!(json["failure"], "The cable came loose. What was captured until then is kept.");
}

#[test]
fn a_driver_that_panics_mid_capture_is_a_failure_with_the_data_kept() {
    let mut e = engine();
    let rx = e.subscribe();
    configure(&mut e, PANICS, 1_000_000);
    let o = run(&mut e, "capture.start", json!({ "device": PANICS }));
    let id = o["id"].as_str().unwrap().to_string();
    let c = summary(&mut e, &id);
    assert_eq!(c["state"], "aborted");
    let why =
        "The device driver stopped unexpectedly, so the device was disconnected. Connect it again to use it.";
    assert_eq!(c["failure"], format!("{why} What was captured until then is kept."));
    assert_eq!(c["sampleCount"], 1_000, "what arrived is kept");
    let Event::CaptureDone { stopped, failure, .. } = done(&rx, &id) else { unreachable!() };
    assert!(stopped);
    assert_eq!(failure.as_deref(), Some(format!("{why} What was captured until then is kept.").as_str()));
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
    assert_eq!(c["failure"], "The cable came loose. What was captured until then is kept.");

    // a capture stopped by the person has none, in the summary or the event
    let rx = e.subscribe();
    // so long that it cannot be done before
    configure(&mut e, "synthetic/mix", 1 << 52);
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

#[test]
fn a_failure_while_one_channel_ran_ahead_ends_readable_and_saveable() {
    // issue #186: the capture stayed unfinished, "still running" to file.save, and left a 0-byte file
    let dir = std::env::temp_dir().join(format!("logica-capture-ahead-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("ahead.lacap");
    let mut e = engine();
    run(&mut e, "device.list", json!({}));
    run(&mut e, "device.connect", json!({ "device": AHEAD }));
    run(
        &mut e,
        "device.configure",
        json!({ "device": AHEAD, "config": { "channels": [0, 1], "sampleRateHz": 1e8, "samples": 1_000_000, "mode": "stream" } }),
    );
    let o = run(&mut e, "capture.start", json!({ "device": AHEAD }));
    let id = o["id"].as_str().unwrap().to_string();
    let c = summary(&mut e, &id);
    assert_eq!(c["state"], "aborted");
    assert_eq!(c["sampleCount"], 1_000, "the samples every channel has");
    let notes = c["notes"].to_string();
    assert!(!notes.contains("could not be finished"), "{notes}");
    let edges =
        run(&mut e, "measure.edges", json!({ "capture": id, "channels": [0], "from": 0, "to": 1_000 }));
    assert_eq!(edges["edges"].as_array().map(Vec::len), Some(3), "{edges}");
    let saved = run(&mut e, "file.save", json!({ "capture": id, "path": path }));
    assert!(saved["bytes"].as_u64().unwrap() > 0);
    run(&mut e, "capture.close", json!({ "capture": id }));
    let opened = run(&mut e, "file.open", json!({ "path": path }));
    assert_eq!(opened["capture"]["sampleCount"], 1_000);
    assert_eq!(opened["capture"]["failure"], "The cable came loose. What was captured until then is kept.");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_refused_save_leaves_no_file() {
    let dir = std::env::temp_dir().join(format!("logica-refused-save-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("running.lacap");
    let mut e = engine();
    // long enough that it is still running when saved: one quiet-ish channel goes fast
    configure(&mut e, "synthetic/mix", 1 << 52);
    let o = run(&mut e, "capture.start", json!({ "device": "synthetic/mix", "wait": false }));
    let id = o["id"].as_str().unwrap().to_string();
    // the capture joins the session with its first block
    for _ in 0..400 {
        e.poll();
        if run(&mut e, "session.get", json!({}))["captures"].as_array().is_some_and(|c| !c.is_empty()) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let x = e
        .execute(
            &Actor::User,
            &Invocation { command: "file.save".into(), input: json!({ "capture": id, "path": path }) },
        )
        .unwrap_err();
    assert!(x.message.contains("still running"), "{}", x.message);
    assert!(!path.exists(), "no empty file is left at the target");
    run(&mut e, "capture.stop", json!({ "device": "synthetic/mix" }));
    std::fs::remove_dir_all(&dir).ok();
}

/// Fills a real, small disk: `LOGICA_FULL_DISK_DIR` names a folder on a volume of a few MiB (for
/// example a disk image, `docs/development/testing.md`), and the capture's working file goes there.
#[test]
#[ignore = "needs a small volume in LOGICA_FULL_DISK_DIR"]
fn a_full_disk_ends_the_capture_readable_and_saveable() {
    let full = std::path::PathBuf::from(std::env::var("LOGICA_FULL_DISK_DIR").expect("LOGICA_FULL_DISK_DIR"));
    let elsewhere = std::env::temp_dir().join(format!("logica-full-disk-{}", std::process::id()));
    std::fs::create_dir_all(&elsewhere).unwrap();
    let mut e = Engine::new(EngineConfig {
        synthetic: true,
        data_dir: Some(full.clone()),
        cache_budget: 1 << 20,
        ..EngineConfig::default()
    });
    let rx = e.subscribe();
    run(&mut e, "device.list", json!({}));
    run(&mut e, "device.connect", json!({ "device": "synthetic/mix" }));
    run(
        &mut e,
        "device.configure",
        json!({ "device": "synthetic/mix", "config": { "channels": [0, 1, 2, 3, 4, 5, 6, 7], "sampleRateHz": 1e8, "samples": 1u64 << 50, "mode": "stream" } }),
    );
    let o = run(&mut e, "capture.start", json!({ "device": "synthetic/mix", "wait": false }));
    let id = o["id"].as_str().unwrap().to_string();
    let started = std::time::Instant::now();
    let failure = loop {
        e.poll();
        if let Some(Event::CaptureDone { failure, .. }) =
            rx.try_iter().find(|ev| matches!(ev, Event::CaptureDone { .. }))
        {
            break failure;
        }
        assert!(started.elapsed().as_secs() < 600, "the disk did not fill in 10 minutes");
        std::thread::sleep(std::time::Duration::from_millis(2));
    };
    let failure = failure.expect("a failure");
    assert!(
        failure.contains("Could not write chunk")
            && failure.ends_with("Save the capture to another disk. What was captured until then is kept."),
        "{failure}"
    );
    let c = summary(&mut e, &id);
    assert_eq!(c["state"], "aborted");
    assert!(!c["notes"].to_string().contains("could not be finished"), "{c}");
    let n = c["sampleCount"].as_u64().unwrap();
    run(&mut e, "analysis.detect", json!({ "capture": id }));
    run(&mut e, "measure.stats", json!({ "capture": id, "channel": 0 }));
    let path = elsewhere.join("kept.lacap");
    let saved = run(&mut e, "file.save", json!({ "capture": id, "path": path }));
    eprintln!("kept {n} samples, saved {} bytes elsewhere after: {failure}", saved["bytes"]);
    run(&mut e, "capture.close", json!({ "capture": id }));
    let opened = run(&mut e, "file.open", json!({ "path": path }));
    assert_eq!(opened["capture"]["sampleCount"].as_u64(), Some(n));
    std::fs::remove_dir_all(&elsewhere).ok();
}

/// Takes the capture's data in until there is some.
fn some_data(e: &mut Engine, id: &str) {
    let started = std::time::Instant::now();
    // the capture is listed only once it has begun
    let count = |e: &mut Engine| {
        let s = run(e, "session.get", json!({}));
        let c = s["captures"].as_array().unwrap().iter().find(|c| c["id"] == id);
        c.and_then(|c| c["sampleCount"].as_u64()).unwrap_or(0)
    };
    while count(e) < 1_000 {
        assert!(started.elapsed().as_secs() < 30, "no data");
        e.poll();
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
}

#[test]
fn a_capture_nobody_moved_the_view_of_ends_showing_all_of_it() {
    // issue #519: the view stayed as the capture began, mostly empty
    let mut e = engine();
    configure(&mut e, "synthetic/mix", 1_000_000);
    let o = run(&mut e, "capture.start", json!({ "device": "synthetic/mix" }));
    let c = summary(&mut e, o["id"].as_str().unwrap());
    assert_eq!((&c["view"]["from"], &c["view"]["to"]), (&json!(0), &json!(1_000_000)), "{c}");

    // and one stopped, which shows all that was captured until then
    configure(&mut e, "synthetic/mix", 1 << 52);
    let o = run(&mut e, "capture.start", json!({ "device": "synthetic/mix", "wait": false }));
    let id = o["id"].as_str().unwrap().to_string();
    some_data(&mut e, &id);
    run(&mut e, "capture.stop", json!({ "device": "synthetic/mix" }));
    let c = summary(&mut e, &id);
    assert_eq!((&c["view"]["from"], &c["view"]["to"]), (&json!(0), &c["sampleCount"]), "{c}");
}

#[test]
fn a_view_set_while_capturing_stays_when_the_capture_ends() {
    let mut e = engine();
    configure(&mut e, "synthetic/mix", 1 << 52);
    let o = run(&mut e, "capture.start", json!({ "device": "synthetic/mix", "wait": false }));
    let id = o["id"].as_str().unwrap().to_string();
    some_data(&mut e, &id);
    run(&mut e, "view.set", json!({ "capture": id, "from": 100, "to": 900 }));
    run(&mut e, "capture.stop", json!({ "device": "synthetic/mix" }));
    let c = summary(&mut e, &id);
    assert_eq!((&c["view"]["from"], &c["view"]["to"]), (&json!(100), &json!(900)), "{c}");
}

/// Runs a command as an agent, whose view changes are in the history (the person's are not).
fn agent(e: &mut Engine, command: &str, input: Value) -> Value {
    e.execute(&Actor::Agent("test".into()), &Invocation { command: command.into(), input })
        .unwrap_or_else(|x| panic!("{command}: {}", x.message))
}

/// A capture that runs until it is stopped, with some data already.
fn running(e: &mut Engine) -> String {
    configure(e, "synthetic/mix", 1 << 52);
    let o = run(e, "capture.start", json!({ "device": "synthetic/mix", "wait": false }));
    let id = o["id"].as_str().unwrap().to_string();
    some_data(e, &id);
    id
}

fn range(e: &mut Engine, id: &str) -> (u64, u64) {
    let c = summary(e, id);
    (c["view"]["from"].as_u64().unwrap(), c["view"]["to"].as_u64().unwrap())
}

fn whole(e: &mut Engine, id: &str) -> (u64, u64) {
    (0, summary(e, id)["sampleCount"].as_u64().unwrap())
}

fn stop(e: &mut Engine) {
    run(e, "capture.stop", json!({ "device": "synthetic/mix" }));
}

#[test]
fn undoing_a_view_set_while_capturing_after_the_end_shows_the_whole_capture() {
    // issue #523: the view the capture began with came back, mostly "0 s to 0 s"
    let mut e = engine();
    let id = running(&mut e);
    agent(&mut e, "view.set", json!({ "capture": id, "from": 100, "to": 900 }));
    stop(&mut e);
    agent(&mut e, "history.undo", json!({}));
    assert_eq!(range(&mut e, &id), whole(&mut e, &id));
    agent(&mut e, "history.redo", json!({}));
    assert_eq!(range(&mut e, &id), (100, 900));
    agent(&mut e, "history.undo", json!({}));
    assert_eq!(range(&mut e, &id), whole(&mut e, &id));
}

#[test]
fn undoing_a_view_set_while_capturing_during_it_shows_what_there_is_and_still_ends_whole() {
    let mut e = engine();
    let id = running(&mut e);
    agent(&mut e, "view.set", json!({ "capture": id, "from": 100, "to": 900 }));
    agent(&mut e, "history.undo", json!({}));
    assert_eq!(range(&mut e, &id), whole(&mut e, &id));
    // nobody's view again: the end shows all of it
    stop(&mut e);
    assert_eq!(range(&mut e, &id), whole(&mut e, &id));
}

#[test]
fn a_view_redone_while_capturing_stays_and_can_be_undone_after_the_end() {
    let mut e = engine();
    let id = running(&mut e);
    agent(&mut e, "view.set", json!({ "capture": id, "from": 100, "to": 900 }));
    agent(&mut e, "history.undo", json!({}));
    agent(&mut e, "history.redo", json!({}));
    assert_eq!(range(&mut e, &id), (100, 900));
    stop(&mut e);
    assert_eq!(range(&mut e, &id), (100, 900));
    agent(&mut e, "history.undo", json!({}));
    assert_eq!(range(&mut e, &id), whole(&mut e, &id));
}

#[test]
fn undo_brings_back_a_view_someone_set_while_capturing_exactly() {
    let mut e = engine();
    let id = running(&mut e);
    run(&mut e, "view.set", json!({ "capture": id, "from": 10, "to": 500 }));
    agent(&mut e, "view.set", json!({ "capture": id, "from": 100, "to": 900 }));
    agent(&mut e, "history.undo", json!({}));
    assert_eq!(range(&mut e, &id), (10, 500));
    stop(&mut e);
    assert_eq!(range(&mut e, &id), (10, 500));
}
