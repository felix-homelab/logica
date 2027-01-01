//! The orderly end of the engine when its program quits (issue #504): captures stop and are
//! kept, outputs go off, devices are closed, and a device that does not answer holds up nothing.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use logica_core::Level;
use logica_core::capture::ChannelInfo;
use logica_device::{
    Block, BlockSink, Capabilities, CaptureConfig, Device, DeviceError, DeviceInfo, Output, RunOutcome,
    StopSignal, VirtualDriver,
};
use logica_engine::{Actor, Engine, EngineConfig, Invocation};

const LIMIT: Duration = Duration::from_millis(1500);

/// What a device was told, by id.
type Told = Arc<Mutex<Vec<String>>>;

/// Captures until stopped. `hangs`: it never ends a capture and never finishes closing.
struct Made {
    info: DeviceInfo,
    capabilities: Capabilities,
    output: Output,
    hangs: bool,
    told: Told,
}

impl Made {
    fn tell(&self, what: &str) {
        self.told.lock().unwrap().push(format!("{} {what}", self.info.id));
    }
}

fn never() -> ! {
    loop {
        std::thread::sleep(Duration::from_secs(60));
    }
}

impl Device for Made {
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
    fn run(&mut self, sink: &mut dyn BlockSink, stop: &StopSignal) -> Result<RunOutcome, DeviceError> {
        let channel =
            ChannelInfo { index: 0, name: "CH0".into(), colour: None, enabled: true, threshold_volts: None };
        sink.begin(&[channel], &[Level::Low], 1e6)?;
        let mut end = 0;
        loop {
            if self.hangs {
                sink.block(Block::Advance { end: 100 })?;
                never();
            }
            end += 100;
            sink.block(Block::Advance { end })?;
            if stop.is_stopped() {
                return Ok(RunOutcome { samples: end, stopped: true });
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    }
    fn set_output(&mut self, output: Output) -> Result<(), DeviceError> {
        self.output = output;
        self.tell(if output.enabled { "output on" } else { "output off" });
        Ok(())
    }
    fn output_state(&self, index: u32) -> Option<Output> {
        (index == 0).then_some(self.output)
    }
    fn close(&mut self) {
        if self.hangs {
            never();
        }
        self.tell("closed");
    }
}

/// Offers `made/<name>` for each name; those starting with "hang" do not answer.
struct Driver(Vec<&'static str>, Told);

impl VirtualDriver for Driver {
    fn id(&self) -> &str {
        "made"
    }
    fn name(&self) -> &str {
        "Made-up device"
    }
    fn enumerate(&self) -> Vec<DeviceInfo> {
        let one = logica_synthetic::SyntheticDriver.enumerate().remove(0);
        self.0
            .iter()
            .map(|n| {
                let mut info = one.clone();
                info.id = format!("made/{n}");
                info.driver = "made".into();
                info
            })
            .collect()
    }
    fn open(&self, id: &str) -> Result<Box<dyn Device>, DeviceError> {
        let inner = logica_synthetic::SyntheticDriver.open("synthetic/mix")?;
        let capabilities = Capabilities { outputs: 1, ..inner.capabilities().clone() };
        let info = self.enumerate().into_iter().find(|i| i.id == id).unwrap();
        let hangs = id.contains("hang");
        let output = Output { index: 0, enabled: false, frequency_hz: 1e3, duty_percent: 50.0 };
        Ok(Box::new(Made { info, capabilities, output, hangs, told: self.1.clone() }))
    }
}

struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("logica-shutdown-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Folder(dir)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn try_run(e: &mut Engine, command: &str, input: Value) -> Result<Value, String> {
    e.execute(&Actor::User, &Invocation { command: command.into(), input }).map_err(|x| x.message)
}

fn engine(dir: &Path, names: Vec<&'static str>) -> (Engine, Told) {
    let told = Told::default();
    let mut e = Engine::new(EngineConfig { data_dir: Some(dir.to_path_buf()), ..EngineConfig::default() });
    e.add_driver(Box::new(Driver(names.clone(), told.clone())));
    try_run(&mut e, "device.list", json!({})).unwrap();
    for n in names {
        try_run(&mut e, "device.connect", json!({ "device": format!("made/{n}") })).unwrap();
    }
    (e, told)
}

fn configure(e: &mut Engine, name: &str) {
    let config =
        json!({ "channels": [0], "sampleRateHz": 1e6, "samples": 1_000_000_000u64, "mode": "stream" });
    let device = format!("made/{name}");
    try_run(e, "device.configure", json!({ "device": device, "config": config })).unwrap();
}

fn capture(e: &mut Engine, name: &str, more: Value) {
    configure(e, name);
    let mut input = json!({ "device": format!("made/{name}"), "wait": false });
    input.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    try_run(e, "capture.start", input).unwrap();
    // until it has begun and has data
    let until = Instant::now() + Duration::from_secs(5);
    while try_run(e, "session.get", json!({})).unwrap()["captures"].as_array().unwrap().is_empty() {
        assert!(Instant::now() < until);
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn output_on(e: &mut Engine, name: &str) {
    let output = json!({ "index": 0, "enabled": true, "frequencyHz": 1e3, "dutyPercent": 50.0 });
    try_run(e, "output.set", json!({ "device": format!("made/{name}"), "output": output })).unwrap();
}

fn reopened(file: &Path) -> Value {
    let mut e = Engine::new(EngineConfig::default());
    try_run(&mut e, "file.open", json!({ "path": file })).unwrap()["capture"].clone()
}

fn told(t: &Told) -> Vec<String> {
    t.lock().unwrap().clone()
}

#[test]
fn a_running_capture_is_kept_outputs_go_off_and_the_device_is_closed() {
    let dir = Folder::new("orderly");
    let keep = dir.0.join("kept");
    let (mut e, t) = engine(&dir.0, vec!["a"]);
    output_on(&mut e, "a");
    capture(&mut e, "a", json!({}));

    let ended = e.shut_down(LIMIT, Some(&keep));

    assert!(ended.problems.is_empty(), "{:?}", ended.problems);
    assert_eq!(ended.kept, [keep.join("Capture 1.lacap")]);
    let c = reopened(&ended.kept[0]);
    assert!(c["sampleCount"].as_u64().unwrap() >= 100, "{c}");
    assert_eq!(told(&t), ["made/a output on", "made/a output off", "made/a closed"]);
    assert!(!dir.0.join("c1.lacap").exists(), "the working file moved, so a later c1 cannot overwrite it");

    // quitting again does nothing more, and nothing new starts
    let again = e.shut_down(LIMIT, Some(&keep));
    assert!(again.kept.is_empty() && again.problems.is_empty());
    let refused = try_run(&mut e, "device.connect", json!({ "device": "made/a" })).unwrap_err();
    assert!(refused.contains("closing"), "{refused}");
}

#[test]
fn a_device_that_never_answers_holds_up_no_other_and_not_the_end() {
    let dir = Folder::new("hang");
    let keep = dir.0.join("kept");
    let (mut e, t) = engine(&dir.0, vec!["hang", "a", "hang-idle", "b"]);
    output_on(&mut e, "b");
    capture(&mut e, "hang", json!({ "title": "Stuck" }));
    configure(&mut e, "a");
    try_run(&mut e, "capture.start", json!({ "device": "made/a", "wait": false })).unwrap();
    std::thread::sleep(Duration::from_millis(50));

    let began = Instant::now();
    let ended = e.shut_down(LIMIT, Some(&keep));
    let took = began.elapsed();

    assert!(took >= LIMIT && took < LIMIT + Duration::from_millis(500), "{took:?}");
    assert_eq!(ended.kept.len(), 1, "{ended:?}");
    let told = told(&t);
    for wanted in ["made/a closed", "made/b output off", "made/b closed"] {
        assert!(told.iter().any(|x| x == wanted), "{wanted}: {told:?}");
    }
    let problems = ended.problems.join("\n");
    assert!(problems.contains("made/hang did not stop in time"), "{problems}");
    assert!(problems.contains("made/hang-idle did not answer"), "{problems}");
}

#[test]
fn a_folder_that_cannot_be_written_is_said_and_the_outputs_still_go_off() {
    let dir = Folder::new("full");
    let keep = dir.0.join("kept");
    std::fs::write(&keep, b"in the way").unwrap();
    let (mut e, t) = engine(&dir.0, vec!["a"]);
    output_on(&mut e, "a");
    capture(&mut e, "a", json!({}));

    let ended = e.shut_down(LIMIT, Some(&keep));

    assert!(ended.kept.is_empty());
    assert!(ended.problems[0].starts_with("Capture 1 could not be kept:"), "{:?}", ended.problems);
    assert!(told(&t).contains(&"made/a closed".to_string()));
}

#[test]
fn a_command_that_waits_for_its_capture_is_ended_and_the_capture_kept() {
    let dir = Folder::new("waiting");
    let keep = dir.0.join("kept");
    let (mut e, _) = engine(&dir.0, vec!["a"]);
    configure(&mut e, "a");
    let ending = e.ending();
    let quit = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(100));
        ending.begin();
    });
    try_run(&mut e, "capture.start", json!({ "device": "made/a", "title": "a/b" })).unwrap();
    quit.join().unwrap();

    let ended = e.shut_down(LIMIT, Some(&keep));

    assert_eq!(ended.kept, [keep.join("a-b.lacap")], "{:?}", ended.problems);
}

#[test]
fn a_ring_capture_is_kept_beside_an_earlier_one_of_the_same_name() {
    let dir = Folder::new("ring");
    let keep = dir.0.join("kept");
    let mut names = Vec::new();
    for _ in 0..2 {
        let (mut e, _) = engine(&dir.0, vec!["a"]);
        capture(&mut e, "a", json!({ "keep": { "seconds": 10.0 } }));
        let ended = e.shut_down(LIMIT, Some(&keep));
        assert!(ended.problems.is_empty(), "{:?}", ended.problems);
        names.extend(ended.kept);
    }
    assert_eq!(names, [keep.join("Capture 1.lacap"), keep.join("Capture 1 (2).lacap")]);
    assert!(reopened(&names[1])["sampleCount"].as_u64().unwrap() >= 100);
}
