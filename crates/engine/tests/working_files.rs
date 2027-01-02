//! What becomes of a capture's working file, `c1.lacap` in the working folder: it goes with the
//! capture when that is closed, and never a file a person opened or saved to.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use logica_engine::{Actor, Engine, EngineConfig, Invocation};

const DEVICE: &str = "synthetic/mix";

/// A folder of its own, with a working folder in it.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("logica-working-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("work")).unwrap();
        Folder(dir)
    }

    fn work(&self, file: &str) -> PathBuf {
        self.0.join("work").join(file)
    }

    /// The names in the working folder.
    fn left(&self) -> Vec<String> {
        let files = std::fs::read_dir(self.0.join("work")).unwrap();
        let mut names: Vec<_> = files.map(|f| f.unwrap().file_name().into_string().unwrap()).collect();
        names.sort();
        names
    }

    fn engine(&self) -> Engine {
        let data_dir = Some(self.0.join("work"));
        Engine::new(EngineConfig { synthetic: true, data_dir, ..EngineConfig::default() })
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures").join(name)
}

fn try_run(e: &mut Engine, command: &str, input: Value) -> Result<Value, String> {
    e.execute(&Actor::User, &Invocation { command: command.into(), input }).map_err(|x| x.message)
}

fn run(e: &mut Engine, command: &str, input: Value) -> Value {
    try_run(e, command, input).unwrap_or_else(|why| panic!("{command}: {why}"))
}

/// Starts a capture of `samples` and returns its id.
fn capture(e: &mut Engine, samples: u64, more: Value) -> String {
    run(e, "device.list", json!({}));
    run(e, "device.connect", json!({ "device": DEVICE }));
    let config = json!({ "channels": [0, 3], "sampleRateHz": 1e8, "samples": samples, "mode": "stream" });
    run(e, "device.configure", json!({ "device": DEVICE, "config": config }));
    let mut input = json!({ "device": DEVICE });
    input.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    run(e, "capture.start", input)["id"].as_str().unwrap().to_string()
}

fn open(e: &mut Engine, path: &Path) -> String {
    run(e, "file.open", json!({ "path": path }))["capture"]["id"].as_str().unwrap().to_string()
}

fn close(e: &mut Engine, capture: &str) {
    run(e, "capture.close", json!({ "capture": capture }));
}

#[test]
fn closing_an_ordinary_capture_removes_its_working_file_and_no_other() {
    let dir = Folder::new("ordinary");
    let mut e = dir.engine();
    let first = capture(&mut e, 100_000, json!({}));
    let second = capture(&mut e, 100_000, json!({}));
    assert_eq!((first.as_str(), second.as_str()), ("c1", "c2"));
    // another ring capture's segment, and files of someone else
    for name in ["c1.lacap.1", "c1.lacap.old", "c10.lacap"] {
        std::fs::write(dir.work(name), b"x").unwrap();
    }
    assert!(std::fs::metadata(dir.work("c1.lacap")).unwrap().len() > 0);

    close(&mut e, &first);

    assert_eq!(dir.left(), ["c1.lacap.1", "c1.lacap.old", "c10.lacap", "c2.lacap"]);
    // the other capture still has its data, and closing cannot be undone
    run(&mut e, "file.save", json!({ "capture": second, "path": dir.0.join("second.lacap") }));
    assert!(try_run(&mut e, "history.undo", json!({})).unwrap_err().contains("nothing of yours"));
}

#[test]
fn closing_a_ring_capture_removes_all_its_segments() {
    let dir = Folder::new("ring");
    let mut e = dir.engine();
    let c = capture(&mut e, 100_000, json!({ "keep": { "seconds": 10.0 } }));
    // as a long one has them, and files of someone else beside them
    for name in ["c1.lacap.1", "c1.lacap.12", "c1.lacap.old", "c10.lacap.1"] {
        std::fs::write(dir.work(name), b"x").unwrap();
    }

    close(&mut e, &c);

    assert_eq!(dir.left(), ["c1.lacap.old", "c10.lacap.1"]);
}

#[test]
fn a_saved_capture_loses_its_working_file_and_keeps_the_saved_one() {
    for (name, more) in [("saved", json!({})), ("saved-ring", json!({ "keep": { "seconds": 10.0 } }))] {
        let dir = Folder::new(name);
        let saved = dir.0.join("mine.lacap");
        let mut e = dir.engine();
        let c = capture(&mut e, 100_000, more);
        run(&mut e, "file.save", json!({ "capture": c, "path": saved }));
        // the capture goes on with its working file
        assert_eq!(dir.left(), ["c1.lacap"]);

        close(&mut e, &c);

        assert!(dir.left().is_empty(), "{:?}", dir.left());
        let again = run(&mut e, "file.open", json!({ "path": saved }));
        assert_eq!(again["capture"]["sampleCount"], 100_000);
        close(&mut e, again["capture"]["id"].as_str().unwrap());
        assert!(saved.exists(), "a file that was opened stays");
    }
}

#[test]
fn closing_a_running_capture_stops_it_and_removes_its_working_file() {
    let dir = Folder::new("running");
    let mut e = dir.engine();
    let c = capture(&mut e, 1 << 40, json!({ "wait": false }));
    while try_run(&mut e, "capture.close", json!({ "capture": c })).is_err() {
        // it has yet to begin
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    assert!(!e.is_capturing());
    assert!(dir.left().is_empty(), "{:?}", dir.left());
}

#[test]
fn an_imported_file_stays_and_its_working_copy_goes_also_by_undo() {
    let dir = Folder::new("import");
    let source = dir.0.join("features.vcd");
    std::fs::copy(fixture("formats/vcd/features.vcd"), &source).unwrap();
    let mut e = dir.engine();
    open(&mut e, &source);
    assert_eq!(dir.left(), ["c1.lacap"]);

    run(&mut e, "history.undo", json!({}));
    assert!(dir.left().is_empty());
    // opened again from the file itself
    run(&mut e, "history.redo", json!({}));
    assert_eq!(dir.left(), ["c1.lacap"]);
    close(&mut e, "c1");

    assert!(dir.left().is_empty());
    assert!(source.exists());
}

#[test]
fn an_import_that_fails_leaves_no_working_file() {
    let dir = Folder::new("broken");
    let source = dir.0.join("broken.vcd");
    std::fs::write(&source, "$timescale 1 ns $end\n$var wire 1").unwrap();
    let mut e = dir.engine();

    try_run(&mut e, "file.open", json!({ "path": source })).unwrap_err();

    assert!(dir.left().is_empty(), "{:?}", dir.left());
    assert!(source.exists());
}

#[test]
fn a_file_a_person_opened_or_saved_to_in_the_working_folder_stays() {
    let dir = Folder::new("theirs");
    // the working file of an earlier run, opened under the number it had
    let mut e = dir.engine();
    let c = capture(&mut e, 100_000, json!({}));
    run(&mut e, "file.save", json!({ "capture": c, "path": dir.0.join("copy.lacap") }));
    drop(e);
    std::fs::copy(dir.0.join("copy.lacap"), dir.work("c1.lacap")).unwrap();
    let mut e = dir.engine();
    run(&mut e, "file.open", json!({ "path": dir.work("c1.lacap"), "id": "c1" }));
    close(&mut e, "c1");
    assert_eq!(dir.left(), ["c1.lacap"]);

    // another capture saved over the working file of one that is open
    let a = capture(&mut e, 100_000, json!({}));
    let b = capture(&mut e, 100_000, json!({}));
    let working = dir.work(&format!("{b}.lacap"));
    run(&mut e, "file.save", json!({ "capture": a, "path": working }));
    close(&mut e, &a);
    close(&mut e, &b);
    assert!(working.exists(), "the only copy of {a}");
    assert!(!dir.work(&format!("{a}.lacap")).exists());
}

#[test]
fn an_id_that_leads_out_of_the_working_folder_removes_nothing_there() {
    let dir = Folder::new("outside");
    let mut e = dir.engine();
    let path = fixture("formats/vcd/features.vcd");
    run(&mut e, "file.open", json!({ "path": path, "id": "../outside" }));
    close(&mut e, "../outside");
    assert!(dir.0.join("outside.lacap").exists());
}

#[test]
fn a_capture_never_takes_the_number_of_a_file_that_is_there() {
    let dir = Folder::new("quit");
    let mut e = dir.engine();
    capture(&mut e, 100_000, json!({}));
    e.shut_down(std::time::Duration::from_secs(1), &[]);
    drop(e);
    assert_eq!(dir.left(), ["c1.lacap"]);

    let mut e = dir.engine();
    assert_eq!(dir.left(), ["c1.lacap"], "starting removes nothing");
    let c = capture(&mut e, 1000, json!({}));
    assert_eq!((c.as_str(), dir.left()), ("c2", vec!["c1.lacap".to_string(), "c2.lacap".to_string()]));
    // nor does an import under an id of the client's
    let import = json!({ "path": fixture("formats/vcd/features.vcd"), "id": "c1" });
    let said = try_run(&mut e, "file.open", import).unwrap_err();
    assert!(said.contains("Choose another id"), "{said}");
    close(&mut e, &c);
    assert_eq!(dir.left(), ["c1.lacap"]);
}
