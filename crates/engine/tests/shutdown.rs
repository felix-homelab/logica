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
use logica_engine::{Actor, Engine, EngineConfig, Invocation, Kept};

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
    /// The folder captures are kept in, which is to be empty when a device is closed.
    kept: Option<PathBuf>,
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
        // "empty" waits for a trigger that does not come
        while self.info.id.contains("empty") {
            if stop.is_stopped() {
                return Ok(RunOutcome { samples: 0, stopped: true });
            }
            std::thread::sleep(Duration::from_millis(1));
        }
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
        // slow enough that anything saved beside it would be there first
        std::thread::sleep(Duration::from_millis(100));
        let written = self.kept.as_ref().is_some_and(|k| std::fs::read_dir(k).is_ok_and(|d| d.count() > 0));
        self.tell(if written { "closed after keeping" } else { "closed" });
    }
}

/// Offers `made/<name>` for each name; those starting with "hang" do not answer.
struct Driver(Vec<&'static str>, Told, PathBuf);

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
        Ok(Box::new(Made {
            info,
            capabilities,
            output,
            hangs,
            told: self.1.clone(),
            kept: Some(self.2.clone()),
        }))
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
    e.add_driver(Box::new(Driver(names.clone(), told.clone(), dir.join("kept"))));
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

/// Both steps of the end, as the app runs them.
fn end(e: &mut Engine, keep: &Path) -> Kept {
    end_with(e, keep, &[])
}

fn end_with(e: &mut Engine, keep: &Path, promised: &[String]) -> Kept {
    let closed = e.shut_down(LIMIT, promised);
    let mut all = e.keep_captures(keep);
    assert_eq!(closed.to_keep, all.kept.len() + all.problems.len(), "{closed:?} {all:?}");
    all.problems.splice(0..0, closed.problems);
    all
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

    let ended = end(&mut e, &keep);

    assert!(ended.problems.is_empty(), "{:?}", ended.problems);
    assert_eq!(ended.kept, [keep.join("Capture 1.lacap")]);
    let c = reopened(&ended.kept[0]);
    assert!(c["sampleCount"].as_u64().unwrap() >= 100, "{c}");
    assert_eq!(told(&t), ["made/a output on", "made/a output off", "made/a closed"]);
    assert!(keep.join("Capture 1.lacap.unlisted").exists(), "for the app to list");
    assert!(!dir.0.join("c1.lacap").exists(), "the working file moved, so a later c1 cannot overwrite it");

    // quitting again does nothing more, and nothing new starts
    let again = end(&mut e, &keep);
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
    let ended = end(&mut e, &keep);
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

    let ended = end(&mut e, &keep);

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

    let ended = end(&mut e, &keep);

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
        // as a long one has them, and a file of someone else's beside them
        for name in ["c1.lacap.1", "c1.lacap.12", "c1.lacap.old"] {
            std::fs::write(dir.0.join(name), b"x").unwrap();
        }
        let ended = end(&mut e, &keep);
        assert!(ended.problems.is_empty(), "{:?}", ended.problems);
        names.extend(ended.kept);
        for (name, there) in
            [("c1.lacap", false), ("c1.lacap.1", false), ("c1.lacap.12", false), ("c1.lacap.old", true)]
        {
            assert_eq!(dir.0.join(name).exists(), there, "{name}");
        }
    }
    assert_eq!(names, [keep.join("Capture 1.lacap"), keep.join("Capture 1 (2).lacap")]);
    assert!(reopened(&names[1])["sampleCount"].as_u64().unwrap() >= 100);
}

#[test]
fn a_capture_that_ended_while_the_person_was_asked_is_kept_as_promised() {
    let dir = Folder::new("asked");
    let keep = dir.0.join("kept");
    let (mut e, _) = engine(&dir.0, vec!["a"]);
    capture(&mut e, "a", json!({}));
    // it ends before the person has answered
    try_run(&mut e, "capture.stop", json!({ "device": "made/a" })).unwrap();

    let ended = end_with(&mut e, &keep, &["c1".into(), "c9".into()]);

    assert_eq!(ended.kept, [keep.join("Capture 1.lacap")], "{:?}", ended.problems);
}

#[test]
fn a_capture_nobody_was_promised_or_without_a_sample_is_not_kept() {
    let dir = Folder::new("unpromised");
    let keep = dir.0.join("kept");
    let (mut e, _) = engine(&dir.0, vec!["a", "empty"]);
    capture(&mut e, "a", json!({}));
    try_run(&mut e, "capture.stop", json!({ "device": "made/a" })).unwrap();
    configure(&mut e, "empty");
    try_run(&mut e, "capture.start", json!({ "device": "made/empty", "wait": false })).unwrap();

    let ended = end(&mut e, &keep);

    assert!(ended.kept.is_empty() && ended.problems.is_empty(), "{ended:?}");
}

#[test]
fn an_unfinished_copy_is_cleared_at_the_next_start_and_nothing_else() {
    let dir = Folder::new("partial");
    let keep = dir.0.join("kept");
    std::fs::create_dir_all(&keep).unwrap();
    for name in [".keeping-Capture 1.lacap.partial", "Capture 2.lacap", "notes.partial"] {
        std::fs::write(keep.join(name), b"x").unwrap();
    }

    engine(&dir.0, vec![]);

    let mut left: Vec<_> =
        std::fs::read_dir(&keep).unwrap().map(|f| f.unwrap().file_name().into_string().unwrap()).collect();
    left.sort();
    assert_eq!(left, ["Capture 2.lacap", "notes.partial"]);
}

/// The names in `dir`.
fn names(dir: &Path) -> Vec<String> {
    let mut all: Vec<_> =
        std::fs::read_dir(dir).unwrap().map(|f| f.unwrap().file_name().into_string().unwrap()).collect();
    all.sort();
    all
}

fn stop(e: &mut Engine, name: &str) {
    try_run(e, "capture.stop", json!({ "device": format!("made/{name}") })).unwrap();
}

/// What is done about each leftover, as the app does it.
fn clear(e: &mut Engine) -> Vec<Result<(), String>> {
    e.leftovers().into_iter().map(|l| l.check().and_then(|w| e.remove_leftover(&w))).collect()
}

#[test]
fn quitting_removes_the_working_files_of_what_is_not_kept() {
    let dir = Folder::new("removes");
    let keep = dir.0.join("kept");
    let (mut e, _) = engine(&dir.0, vec!["a", "b"]);
    // one over and never saved, one over and saved, one that runs
    capture(&mut e, "a", json!({}));
    stop(&mut e, "a");
    capture(&mut e, "a", json!({ "keep": { "seconds": 10.0 } }));
    stop(&mut e, "a");
    let saved = dir.0.join("mine.lacap");
    try_run(&mut e, "file.save", json!({ "capture": "c2", "path": saved })).unwrap();
    std::fs::write(dir.0.join("c2.lacap.1"), b"a segment").unwrap();
    capture(&mut e, "b", json!({}));
    std::fs::write(dir.0.join("c9.lacap"), b"someone else's").unwrap();

    let ended = end(&mut e, &keep);
    assert_eq!(ended.kept.len(), 1, "{ended:?}");
    assert_eq!(names(&dir.0), ["c1.lacap", "c2.lacap", "c2.lacap.1", "c9.lacap", "kept", "mine.lacap"]);
    e.remove_working_files();

    assert_eq!(names(&dir.0), ["c9.lacap", "kept", "mine.lacap"]);
    for file in [&ended.kept[0], &saved] {
        assert!(reopened(file)["sampleCount"].as_u64().unwrap() > 0, "{}", file.display());
    }
}

#[test]
fn a_capture_that_was_not_kept_or_still_runs_keeps_its_working_file() {
    let dir = Folder::new("unkept");
    let keep = dir.0.join("kept");
    std::fs::write(&keep, b"in the way").unwrap();
    let (mut e, _) = engine(&dir.0, vec!["a", "hang"]);
    capture(&mut e, "a", json!({}));
    stop(&mut e, "a");
    capture(&mut e, "a", json!({}));
    configure(&mut e, "hang");
    try_run(&mut e, "capture.start", json!({ "device": "made/hang", "wait": false })).unwrap();
    std::thread::sleep(Duration::from_millis(50));

    let closed = e.shut_down(LIMIT, &[]);
    assert_eq!(closed.to_keep, 1, "{closed:?}");
    let kept = e.keep_captures(&keep);
    assert_eq!(kept.problems.len(), 1, "{kept:?}");
    e.remove_working_files();

    assert_eq!(names(&dir.0), ["c2.lacap", "c3.lacap", "kept"]);
}

#[test]
fn captures_still_to_be_kept_keep_their_working_files() {
    let dir = Folder::new("order");
    let (mut e, _) = engine(&dir.0, vec!["a"]);
    capture(&mut e, "a", json!({}));
    assert_eq!(e.shut_down(LIMIT, &[]).to_keep, 1);
    e.remove_working_files();
    assert_eq!(e.keep_captures(&dir.0.join("kept")).kept.len(), 1);
}

#[cfg(unix)]
#[test]
fn a_capture_saved_but_not_moved_survives_the_next_starts_and_can_be_opened() {
    use std::os::unix::fs::PermissionsExt;
    let dir = Folder::new("unmoved");
    let keep = dir.0.join("kept");
    std::fs::create_dir_all(&keep).unwrap();
    let (mut e, _) = engine(&dir.0, vec!["a"]);
    capture(&mut e, "a", json!({}));
    std::fs::set_permissions(&keep, std::fs::Permissions::from_mode(0o500)).unwrap();
    let ended = end(&mut e, &keep);
    std::fs::set_permissions(&keep, std::fs::Permissions::from_mode(0o700)).unwrap();
    if ended.problems.is_empty() {
        return; // run as root, which no permission stops
    }
    e.remove_working_files();
    drop(e);

    let (mut e, _) = engine(&dir.0, vec!["a"]);
    let said = clear(&mut e);
    assert!(said[0].as_ref().unwrap_err().contains("a capture is saved in it"), "{said:?}");
    capture(&mut e, "a", json!({}));
    assert_eq!(names(&dir.0), ["c1.lacap", "c2.lacap", "kept"], "the next capture has a number of its own");
    assert!(reopened(&dir.0.join("c1.lacap"))["sampleCount"].as_u64().unwrap() >= 100);
}

#[test]
fn leftovers_of_a_crash_go_and_whatever_may_be_someones_stays() {
    let dir = Folder::new("leftovers");
    let before = {
        let (mut e, _) = engine(&dir.0, vec!["a"]);
        capture(&mut e, "a", json!({}));
        stop(&mut e, "a");
        try_run(&mut e, "file.save", json!({ "capture": "c1", "path": dir.0.join("saved.lacap") })).unwrap();
        // what a crash leaves: the file as it is while the capture is open
        std::fs::read(dir.0.join("c1.lacap")).unwrap()
    };
    let put = |name: &str, data: &[u8]| std::fs::write(dir.0.join(name), data).unwrap();
    let saved = std::fs::read(dir.0.join("saved.lacap")).unwrap();
    std::fs::remove_file(dir.0.join("saved.lacap")).unwrap();
    put("c1.lacap", &[&before[..], &[7; 3000]].concat());
    put("c2.lacap", &saved);
    // a later save that was cut off: the one before it still opens
    put("c3.lacap", &[&saved[..], &[7; 3000]].concat());
    put("c4.lacap", b"not a capture at all, but a file of this name");
    put("c5.lacap", &before);
    put("c6.lacap.1", &before);
    put("mine.lacap", &before);
    std::fs::create_dir(dir.0.join("c7.lacap")).unwrap();

    let (mut e, _) = engine(&dir.0, vec!["a"]);
    let mut found = e.leftovers();
    assert_eq!(
        found.iter().map(|l| l.name()).collect::<Vec<_>>(),
        ["c1.lacap", "c2.lacap", "c3.lacap", "c4.lacap", "c5.lacap", "c7.lacap"]
    );
    // written to between the look and the removal
    let fifth = found.remove(4).check().unwrap();
    put("c5.lacap", &saved);
    assert!(e.remove_leftover(&fifth).unwrap_err().contains("changed a moment ago"));

    let said = clear(&mut e);

    assert_eq!(
        names(&dir.0),
        ["c2.lacap", "c3.lacap", "c4.lacap", "c5.lacap", "c6.lacap.1", "c7.lacap", "mine.lacap"]
    );
    assert_eq!(said.iter().filter(|r| r.is_ok()).count(), 1, "{said:?}");
    let why: Vec<_> = said.into_iter().filter_map(Result::err).collect();
    assert!(why[2].contains("not certain"), "{why:?}");
    assert!(why[4].contains("not a file"), "{why:?}");
    // and the next capture comes after all of them
    capture(&mut e, "a", json!({}));
    assert!(dir.0.join("c8.lacap").exists());
}

#[cfg(unix)]
#[test]
fn a_link_among_the_leftovers_stays() {
    let dir = Folder::new("linked");
    let elsewhere = Folder::new("elsewhere");
    std::fs::write(elsewhere.0.join("x.lacap"), b"LACAP").unwrap();
    std::os::unix::fs::symlink(elsewhere.0.join("x.lacap"), dir.0.join("c1.lacap")).unwrap();
    let (mut e, _) = engine(&dir.0, vec![]);
    assert!(clear(&mut e)[0].is_err());
    assert!(dir.0.join("c1.lacap").is_symlink() && elsewhere.0.join("x.lacap").exists());
}
