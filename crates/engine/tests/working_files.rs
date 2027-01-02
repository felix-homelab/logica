//! What becomes of a capture's working file, `c1.lacap` in the working folder: it goes with the
//! capture when that is closed, and never a file a person opened or saved to. Nothing is written
//! onto a file that an open capture reads its data from.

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
fn a_file_a_person_opened_in_the_working_folder_stays() {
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

/// An engine that keeps almost nothing in memory, so that captures depend on their files.
fn engine_on_disk(dir: &Folder) -> Engine {
    let data_dir = Some(dir.0.join("work"));
    Engine::new(EngineConfig { synthetic: true, data_dir, cache_budget: 1, ..EngineConfig::default() })
}

/// That saving `capture` to `path` is refused, saying `why`, and every open capture still has its
/// data.
fn refused(e: &mut Engine, dir: &Folder, capture: &str, path: &Path, why: &str) {
    let said = try_run(e, "file.save", json!({ "capture": capture, "path": path })).unwrap_err();
    assert!(said.contains(why) && said.contains("Choose another name"), "{}: {said}", path.display());
    let ids: Vec<String> = run(e, "session.get", json!({}))["captures"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["id"].as_str().unwrap().to_string())
        .collect();
    for id in ids {
        // reads every chunk
        let whole = dir.0.join("whole.lacap");
        run(e, "file.save", json!({ "capture": id, "path": whole }));
        std::fs::remove_file(whole).unwrap();
    }
}

/// Whether the folder's disk takes upper and lower case for the same name.
fn ignores_case(dir: &Folder) -> bool {
    std::fs::write(dir.0.join("case"), b"").unwrap();
    dir.0.join("CASE").exists()
}

#[test]
fn saving_onto_the_working_file_of_an_open_capture_is_refused() {
    let dir = Folder::new("onto");
    let mut e = engine_on_disk(&dir);
    let a = capture(&mut e, 50_000_000, json!({}));
    let b = capture(&mut e, 50_000_000, json!({ "keep": { "seconds": 10.0 } }));
    let size = || std::fs::metadata(dir.work("c1.lacap")).unwrap().len();
    let before = size();
    assert!(before > 1000, "the data is in the file");

    refused(&mut e, &dir, &a, &dir.work("c1.lacap"), "the data of this capture");
    refused(&mut e, &dir, &b, &dir.work("c1.lacap"), "the data of the open capture c1");
    refused(&mut e, &dir, &a, &dir.work("c2.lacap"), "the data of the open capture c2");
    refused(&mut e, &dir, &a, &dir.0.join("work/../work/./c1.lacap"), "the data of this capture");
    if ignores_case(&dir) {
        refused(&mut e, &dir, &a, &dir.0.join("WORK/C1.LACAP"), "the data of this capture");
    }
    assert!(size() >= before);

    // it has no file there once it is closed, and the name is free
    close(&mut e, &b);
    run(&mut e, "file.save", json!({ "capture": a, "path": dir.work("c2.lacap") }));
}

#[cfg(unix)]
#[test]
fn saving_through_a_link_onto_a_working_file_is_refused() {
    let dir = Folder::new("links");
    let mut e = engine_on_disk(&dir);
    let a = capture(&mut e, 50_000_000, json!({ "keep": { "seconds": 10.0 } }));
    std::fs::write(dir.work("c1.lacap.1"), b"a segment").unwrap();
    std::os::unix::fs::symlink(dir.0.join("work"), dir.0.join("folder")).unwrap();
    std::os::unix::fs::symlink(dir.work("c1.lacap"), dir.0.join("soft.lacap")).unwrap();
    std::os::unix::fs::symlink(dir.work("c1.lacap.1"), dir.0.join("segment.lacap")).unwrap();
    std::fs::hard_link(dir.work("c1.lacap"), dir.0.join("hard.lacap")).unwrap();
    for path in ["folder/c1.lacap", "soft.lacap", "segment.lacap", "hard.lacap"] {
        refused(&mut e, &dir, &a, &dir.0.join(path), "the data of this capture");
    }
}

#[test]
fn saving_onto_a_file_open_in_another_tab_is_refused_and_onto_its_own_is_not() {
    let dir = Folder::new("tab");
    let mut e = engine_on_disk(&dir);
    let file = dir.0.join("mine.lacap");
    let a = capture(&mut e, 50_000_000, json!({}));
    run(&mut e, "file.save", json!({ "capture": a, "path": file }));
    let b = open(&mut e, &file);

    // without a path it would go to the file saved before, which the other tab now reads
    let said = try_run(&mut e, "file.save", json!({ "capture": a })).unwrap_err();
    assert!(said.contains("open as mine.lacap (c2)") && said.contains("close c2 first"), "{said}");
    refused(&mut e, &dir, &a, &file, "open as mine.lacap");

    // an opened file is saved in place, also in another spelling, and when it was saved as another
    // one meanwhile (as `refused` does)
    let spelled = if ignores_case(&dir) { dir.0.join("MINE.lacap") } else { file.clone() };
    for path in [&file, &spelled, &dir.0.join("other.lacap"), &file] {
        run(&mut e, "channel.rename", json!({ "capture": b, "channel": 0, "name": "RX" }));
        run(&mut e, "file.save", json!({ "capture": b, "path": path }));
        let again = open(&mut e, path);
        let open = run(&mut e, "session.get", json!({}))["captures"].as_array().unwrap().clone();
        let channels = &open.iter().find(|c| c["id"] == again.as_str()).unwrap()["channels"];
        assert_eq!(channels[0]["name"], "RX", "{}", path.display());
        close(&mut e, &again);
    }
    close(&mut e, &b);
    run(&mut e, "file.save", json!({ "capture": a, "path": file }));
}

#[test]
fn exporting_values_onto_a_working_file_is_refused() {
    let dir = Folder::new("export");
    let mut e = engine_on_disk(&dir);
    let c = capture(&mut e, 50_000_000, json!({}));
    let pwm = json!({ "capture": c, "source": "pwm", "roles": { "signal": 0 }, "settings": { "measure": "frequency" },
                      "scaling": { "kind": "linear", "gain": 1 } });
    run(&mut e, "analog.add", pwm);
    let export = json!({ "capture": c, "path": dir.work("c1.lacap") });
    let said = try_run(&mut e, "analog.export", export).unwrap_err();
    assert!(said.contains("the data of this capture"), "{said}");
    refused(&mut e, &dir, &c, &dir.work("c1.lacap"), "the data of this capture");
}
