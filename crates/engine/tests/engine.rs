//! The engine through its command API, as every client uses it (`docs/development/testing.md`, "Engine and API"):
//! commands in-process, undo and redo of every mutating command, leases, events.

// the base64 helper slices bits on purpose
#![allow(clippy::cast_possible_truncation)]

use std::path::PathBuf;

use serde_json::{Value, json};

use logica_engine::{Actor, Engine, EngineConfig, ErrorCode, Event, Invocation};

fn fixtures() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures")
}

fn agent() -> Actor {
    Actor::Agent("Claude Code".into())
}

fn run(e: &mut Engine, a: &Actor, command: &str, input: Value) -> Value {
    e.execute(a, &Invocation { command: command.into(), input })
        .unwrap_or_else(|x| panic!("{command}: {}", x.message))
}

fn fail(e: &mut Engine, a: &Actor, command: &str, input: Value) -> (ErrorCode, String) {
    let x = e.execute(a, &Invocation { command: command.into(), input }).expect_err(command);
    (x.code, x.message)
}

fn open(e: &mut Engine, file: &str) -> String {
    let path = fixtures().join("captures").join(file);
    let o = run(e, &Actor::User, "file.open", json!({ "path": path }));
    o["capture"]["id"].as_str().unwrap().to_string()
}

fn session(e: &mut Engine) -> Value {
    run(e, &Actor::User, "session.get", json!({}))
}

fn capture<'a>(s: &'a Value, id: &str) -> &'a Value {
    s["captures"].as_array().unwrap().iter().find(|c| c["id"] == id).unwrap()
}

#[test]
fn an_agent_cannot_switch_an_output() {
    let mut e = Engine::new(EngineConfig::default());
    let id = "synthetic/mix".to_string();
    let (code, message) = fail(
        &mut e,
        &agent(),
        "output.set",
        json!({ "device": id, "output": { "index": 0, "enabled": false, "frequencyHz": 1000.0, "dutyPercent": 50.0 } }),
    );
    assert_eq!(code, ErrorCode::NotAllowed);
    assert!(message.contains("only the person in the app"), "{message}");
}

#[test]
fn an_agent_finds_reads_and_marks_mystery_c() {
    // the M1 exit scenario, through the command API
    let mut e = Engine::new(EngineConfig::default());
    let c = open(&mut e, "mystery_C.demo");
    let a = run(&mut e, &agent(), "analysis.detect", json!({ "capture": c }));
    let d = a["buses"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|b| b["chosen"].as_array().unwrap())
        .find(|d| d["protocolId"] == "i2c")
        .unwrap();
    assert_eq!(d["roles"], json!({ "scl": 5, "sda": 4 }));
    let text: Vec<&str> =
        d["evidence"].as_array().unwrap().iter().map(|x| x["text"].as_str().unwrap()).collect();
    assert!(text.iter().any(|t| t.contains("400 kHz")));
    let dec = run(
        &mut e,
        &agent(),
        "decoder.add",
        json!({ "capture": c, "protocol": "i2c", "roles": d["roles"], "settings": d["settings"] }),
    );
    let id = dec["decoder"]["id"].as_str().unwrap().to_string();
    assert_eq!(dec["decoder"]["packets"], 3);
    let p = run(
        &mut e,
        &agent(),
        "decoder.frames",
        json!({ "capture": c, "decoder": id, "packets": true, "text": "CALIBRATED" }),
    );
    assert_eq!(p["total"], 1);
    assert!(p["packets"][0]["text"].as_str().unwrap().contains("CALIBRATED 2026"));
    let at = p["packets"][0]["packet"]["start"].as_u64().unwrap();
    let m = run(
        &mut e,
        &agent(),
        "marker.add",
        json!({ "capture": c, "at": at, "label": "EEPROM read", "moveView": true }),
    );
    assert_eq!(m["marker"]["by"], "agent:Claude Code");
    // the agent changes a setting, then undoes it
    let u = run(
        &mut e,
        &agent(),
        "decoder.update",
        json!({ "capture": c, "decoder": id, "settings": { "addressFormat": "8bit" } }),
    );
    assert_eq!(u["decoder"]["config"]["settings"]["addressFormat"], "8bit");
    run(&mut e, &agent(), "history.undo", json!({}));
    let s = session(&mut e);
    assert_eq!(capture(&s, &c)["decoders"][0]["config"]["settings"]["addressFormat"], "7bit");
    assert_eq!(
        capture(&s, &c)["markers"][0]["label"],
        "EEPROM read",
        "the marker stays: only the last action was undone"
    );
}

#[test]
fn every_mutating_command_is_undone_and_redone_exactly() {
    let mut e = Engine::new(EngineConfig::default());
    let c = open(&mut e, "3_I2C_bus.demo");
    let state = |e: &mut Engine| {
        let mut s = session(e);
        // revision and history move on, and an undone change still counts as unsaved; the
        // capture itself must come back exactly
        capture(&s, &c)
            .clone()
            .as_object_mut()
            .map(std::mem::take)
            .map(|mut m| {
                m.remove("unsaved");
                m
            })
            .map(Value::Object)
            .unwrap_or_else(|| s.take())
    };
    let steps: Vec<(&str, Value)> = vec![
        ("capture.rename", json!({ "capture": c, "title": "Bus test" })),
        ("channel.rename", json!({ "capture": c, "channel": 1, "name": "CLOCK" })),
        ("channel.colour", json!({ "capture": c, "channel": 2, "colour": "#123456" })),
        ("channel.group", json!({ "capture": c, "group": "I2C", "channels": [1, 2] })),
        ("channel.hide", json!({ "capture": c, "channel": 2, "hidden": true })),
        ("decoder.add", json!({ "capture": c, "protocol": "i2c", "roles": { "scl": 1, "sda": 2 } })),
        ("marker.add", json!({ "capture": c, "at": 1000, "label": "here" })),
        ("view.set", json!({ "capture": c, "from": 100, "to": 5000, "cursorA": 200 })),
    ];
    for (cmd, input) in steps {
        let before = state(&mut e);
        run(&mut e, &agent(), cmd, input.clone());
        let after = state(&mut e);
        assert_ne!(before, after, "{cmd} changed nothing");
        run(&mut e, &agent(), "history.undo", json!({}));
        assert_eq!(state(&mut e), before, "undo of {cmd}");
        run(&mut e, &agent(), "history.redo", json!({}));
        assert_eq!(state(&mut e), after, "redo of {cmd}");
    }
    // update and remove of the decoder and the marker, with the ids they had
    let s = session(&mut e);
    let dec = capture(&s, &c)["decoders"][0]["id"].as_str().unwrap().to_string();
    let mk = capture(&s, &c)["markers"][0]["id"].as_str().unwrap().to_string();
    for (cmd, input) in [
        ("decoder.update", json!({ "capture": c, "decoder": dec, "settings": { "addressFormat": "8bit" } })),
        (
            "decoder.update",
            json!({ "capture": c, "decoder": dec, "dataFormat": "binary", "name": "EEPROM bus" }),
        ),
        ("marker.update", json!({ "capture": c, "marker": mk, "label": "there", "note": "a note" })),
        ("decoder.remove", json!({ "capture": c, "decoder": dec })),
        ("marker.remove", json!({ "capture": c, "marker": mk })),
    ] {
        let before = state(&mut e);
        run(&mut e, &agent(), cmd, input);
        let after = state(&mut e);
        run(&mut e, &agent(), "history.undo", json!({}));
        assert_eq!(state(&mut e), before, "undo of {cmd}");
        run(&mut e, &agent(), "history.redo", json!({}));
        assert_eq!(state(&mut e), after, "redo of {cmd}");
    }
}

#[test]
fn undo_works_per_actor_and_new_actions_discard_redo() {
    let mut e = Engine::new(EngineConfig::default());
    let c = open(&mut e, "1_UART_easy.demo");
    run(&mut e, &Actor::User, "channel.rename", json!({ "capture": c, "channel": 0, "name": "MINE" }));
    run(&mut e, &agent(), "channel.colour", json!({ "capture": c, "channel": 0, "colour": "#00ff00" }));
    // the person's undo takes their own last action, not the agent's
    run(&mut e, &Actor::User, "history.undo", json!({}));
    let s = session(&mut e);
    assert_eq!(capture(&s, &c)["channels"][0]["name"], "RX");
    assert_eq!(capture(&s, &c)["channels"][0]["colour"], "#00ff00");
    // the person can undo an agent's entry by id
    let entry =
        s["recent"].as_array().unwrap().iter().find(|h| h["actor"] == "agent:Claude Code").unwrap()["id"]
            .clone();
    run(&mut e, &Actor::User, "history.undo", json!({ "entry": entry }));
    assert_ne!(capture(&session(&mut e), &c)["channels"][0]["colour"], "#00ff00");
    // a new action by the person discards their redo
    run(&mut e, &Actor::User, "channel.hide", json!({ "capture": c, "channel": 0, "hidden": true }));
    let (code, msg) = fail(&mut e, &Actor::User, "history.redo", json!({}));
    assert_eq!(code, ErrorCode::NotFound, "{msg}");
    // the person's own view changes are not undo history
    run(&mut e, &Actor::User, "view.set", json!({ "capture": c, "from": 10, "to": 100 }));
    let last = session(&mut e)["recent"][0]["done"]["command"].clone();
    assert_eq!(last, "channel.hide");
    // saving is recorded but cannot be undone
    let dir = std::env::temp_dir().join(format!("logica-engine-undo-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("x.lacap");
    run(&mut e, &Actor::User, "file.save", json!({ "capture": c, "path": path }));
    let entry = session(&mut e)["recent"][0]["id"].clone();
    let (code, msg) = fail(&mut e, &Actor::User, "history.undo", json!({ "entry": entry }));
    assert_eq!(code, ErrorCode::NotUndoable);
    assert!(msg.contains("Writing a file cannot be undone"), "{msg}");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn opening_can_be_undone_and_redone_with_the_same_id() {
    let mut e = Engine::new(EngineConfig::default());
    let c = open(&mut e, "mystery_A.demo");
    run(&mut e, &Actor::User, "history.undo", json!({}));
    assert!(session(&mut e)["captures"].as_array().unwrap().is_empty());
    run(&mut e, &Actor::User, "history.redo", json!({}));
    assert_eq!(session(&mut e)["captures"][0]["id"], c);
}

#[test]
fn saving_and_reopening_keeps_decoders_markers_and_groups() {
    let dir = std::env::temp_dir().join(format!("logica-engine-save-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("bus.lacap");
    let mut e = Engine::new(EngineConfig::default());
    let c = open(&mut e, "3_I2C_bus.demo");
    run(
        &mut e,
        &Actor::User,
        "decoder.add",
        json!({ "capture": c, "protocol": "i2c", "roles": { "scl": 1, "sda": 2 }, "id": "bus", "dataFormat": "hex" }),
    );
    run(
        &mut e,
        &Actor::User,
        "marker.add",
        json!({ "capture": c, "at": 2_500_000, "label": "EEPROM write" }),
    );
    run(&mut e, &Actor::User, "channel.group", json!({ "capture": c, "group": "I2C", "channels": [1, 2] }));
    let saved = run(&mut e, &Actor::User, "file.save", json!({ "capture": c, "path": path }));
    assert!(saved["bytes"].as_u64().unwrap() > 0);
    // Save as gives a title that was the file's name the new file's name
    assert_eq!(capture(&session(&mut e), &c)["title"], "bus.lacap");
    let before = capture(&session(&mut e), &c).clone();

    let mut f = Engine::new(EngineConfig::default());
    let o = run(&mut f, &Actor::User, "file.open", json!({ "path": path }));
    let id = o["capture"]["id"].as_str().unwrap().to_string();
    let after = capture(&session(&mut f), &id).clone();
    assert_eq!(after["title"], "bus.lacap");
    assert_eq!(after["decoders"], before["decoders"]);
    assert_eq!(after["decoders"][0]["config"]["dataFormat"], "hex");
    assert_eq!(after["markers"], before["markers"]);
    assert_eq!(after["channels"], before["channels"]);
    assert_eq!(after["sampleCount"], before["sampleCount"]);
    // saving in place appends to the file it came from
    run(&mut f, &Actor::User, "marker.add", json!({ "capture": id, "at": 10, "label": "start" }));
    run(&mut f, &Actor::User, "file.save", json!({ "capture": id }));
    let mut g = Engine::new(EngineConfig::default());
    let o = run(&mut g, &Actor::User, "file.open", json!({ "path": path }));
    assert_eq!(o["capture"]["markers"].as_array().unwrap().len(), 2);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn every_format_opens_and_unknown_ones_are_explained() {
    let mut e = Engine::new(EngineConfig::default());
    for f in ["formats/sr/mixed-8ch-1mhz.sr", "formats/vcd/features.vcd", "captures/mystery_D.demo"] {
        run(&mut e, &Actor::User, "file.open", json!({ "path": fixtures().join(f) }));
    }
    assert_eq!(session(&mut e)["captures"].as_array().unwrap().len(), 3);
    let (code, msg) =
        fail(&mut e, &Actor::User, "file.open", json!({ "path": fixtures().join("README.md") }));
    assert_eq!(code, ErrorCode::InvalidInput);
    assert!(msg.contains("not a capture format"), "{msg}");
    let (code, _) = fail(&mut e, &Actor::User, "file.open", json!({ "path": "/no/such/file.demo" }));
    assert_eq!(code, ErrorCode::NotFound);
}

#[test]
fn inputs_are_checked_against_the_contract() {
    let mut e = Engine::new(EngineConfig::default());
    assert_eq!(session(&mut e)["apiVersion"], "1.0");
    let c = open(&mut e, "1_UART_easy.demo");
    let (code, msg) = fail(&mut e, &agent(), "decoder.add", json!({ "capture": c, "roles": { "data": 0 } }));
    assert_eq!(code, ErrorCode::InvalidInput);
    assert!(msg.contains("missing field `protocol`"), "{msg}");
    // roles may be left out (a stacked decoder has none); a protocol on channels then asks for them
    let (code, msg) = fail(&mut e, &agent(), "decoder.add", json!({ "capture": c, "protocol": "uart" }));
    assert_eq!((code, msg.as_str()), (ErrorCode::InvalidInput, "Choose a channel for the data line."));
    // a role the decoder does not have is named, with the roles it has
    let (code, msg) = fail(
        &mut e,
        &agent(),
        "decoder.add",
        json!({ "capture": c, "protocol": "uart", "roles": { "rx": 0 } }),
    );
    assert_eq!(code, ErrorCode::InvalidInput);
    assert!(msg.contains("\"rx\" is not a role this decoder has") && msg.contains("\"data\""), "{msg}");
    let (_, msg) =
        fail(&mut e, &agent(), "marker.add", json!({ "capture": c, "at": 5, "label": "x", "colour": "red" }));
    assert!(msg.contains("unknown field `colour`"), "{msg}");
    let (code, msg) =
        fail(&mut e, &agent(), "decoder.add", json!({ "capture": c, "protocol": "uart", "roles": {} }));
    assert_eq!((code, msg.as_str()), (ErrorCode::InvalidInput, "Choose a channel for the data line."));
    let (code, msg) = fail(&mut e, &agent(), "nope.nope", json!({}));
    assert_eq!(code, ErrorCode::NotFound);
    assert!(msg.contains("logica://commands"));
    let (code, _) =
        fail(&mut e, &agent(), "marker.add", json!({ "capture": c, "at": 99_999_999_999u64, "label": "x" }));
    assert_eq!(code, ErrorCode::InvalidInput);
}

#[test]
fn the_synthetic_device_is_only_offered_when_asked_for() {
    let mut e = Engine::new(EngineConfig::default());
    let list = run(&mut e, &Actor::User, "device.list", json!({}));
    assert_eq!(list["devices"].as_array().map(Vec::len), Some(0), "{list}");
    let (code, _) = fail(&mut e, &Actor::User, "device.connect", json!({ "device": "synthetic/mix" }));
    assert_eq!(code, ErrorCode::NotFound);

    let mut e = Engine::new(EngineConfig { synthetic: true, ..EngineConfig::default() });
    let list = run(&mut e, &Actor::User, "device.list", json!({}));
    assert!(list["devices"].as_array().unwrap().iter().any(|d| d["info"]["id"] == "synthetic/mix"), "{list}");
}

#[test]
fn a_channel_named_twice_is_refused_and_any_order_gives_each_channel_its_signal() {
    let mut e = Engine::new(EngineConfig { synthetic: true, ..EngineConfig::default() });
    let dev = json!({ "device": "synthetic/mix" });
    run(&mut e, &Actor::User, "device.connect", dev.clone());
    let config = |channels: Value| json!({ "device": "synthetic/mix", "config": { "channels": channels, "sampleRateHz": 1e8, "samples": 300_000, "mode": "stream" } });
    let edges = |e: &mut Engine| {
        let c = run(e, &Actor::User, "capture.start", dev.clone())["id"].as_str().unwrap().to_string();
        [0, 6].map(|channel| {
            let input = json!({ "capture": c, "channels": [channel], "limit": 64 });
            run(e, &Actor::User, "measure.edges", input)["edges"].clone()
        })
    };
    run(&mut e, &Actor::User, "device.configure", config(json!([0, 6])));
    let ascending = edges(&mut e);
    assert!(ascending.iter().all(|c| !c.as_array().unwrap().is_empty()), "{ascending:?}");

    let (code, msg) = fail(&mut e, &Actor::User, "device.configure", config(json!([6, 6])));
    assert_eq!(code, ErrorCode::InvalidInput);
    assert_eq!(msg, "Channel 6 is listed twice; name each channel once.");
    assert_eq!(edges(&mut e), ascending, "the configuration from before still holds");

    run(&mut e, &Actor::User, "device.configure", config(json!([6, 0])));
    assert_eq!(edges(&mut e), ascending);
}

#[test]
fn leases_busy_errors_take_over_and_release() {
    let mut e = Engine::new(EngineConfig { synthetic: true, ..EngineConfig::default() });
    let dev = json!({ "device": "synthetic/mix" });
    run(&mut e, &agent(), "device.connect", dev.clone());
    let (code, msg) = fail(
        &mut e,
        &Actor::User,
        "device.configure",
        json!({ "device": "synthetic/mix", "config": { "channels": [0], "sampleRateHz": 1e8, "samples": 1000, "mode": "stream" } }),
    );
    assert_eq!(code, ErrorCode::Busy);
    assert!(msg.contains("in use by agent Claude Code; take it over with lease.take"), "{msg}");
    let other = Actor::Agent("Other".into());
    let (code, msg) = fail(&mut e, &other, "lease.take", dev.clone());
    assert_eq!(code, ErrorCode::Busy);
    assert!(msg.contains("only the person can take it over"), "{msg}");
    // the person takes it over
    let rx = e.subscribe();
    run(&mut e, &Actor::User, "lease.take", dev.clone());
    assert!(rx.try_iter().any(|ev| matches!(ev, Event::LeaseChanged { holder: Some(Actor::User), .. })));
    let (code, msg) = fail(
        &mut e,
        &agent(),
        "device.configure",
        json!({ "device": "synthetic/mix", "config": { "channels": [0], "sampleRateHz": 1e8, "samples": 1000, "mode": "stream" } }),
    );
    assert_eq!(code, ErrorCode::Busy);
    assert!(msg.contains("in use by the person"), "{msg}");
    // leases end when the holding client goes away
    e.release_actor(&Actor::User);
    let s = session(&mut e);
    let d = s["devices"].as_array().unwrap().iter().find(|d| d["info"]["id"] == "synthetic/mix").unwrap();
    assert!(d["holder"].is_null());
}

#[test]
fn a_synthetic_capture_appears_and_decodes() {
    let mut e = Engine::new(EngineConfig { synthetic: true, ..EngineConfig::default() });
    let rx = e.subscribe();
    let dev = "synthetic/mix";
    run(&mut e, &agent(), "device.connect", json!({ "device": dev }));
    let (code, msg) = fail(
        &mut e,
        &agent(),
        "device.configure",
        json!({ "device": dev, "config": { "channels": [0, 1, 2], "sampleRateHz": 1e6, "samples": 1000, "mode": "stream" } }),
    );
    assert_eq!(code, ErrorCode::InvalidInput);
    assert!(msg.contains("runs at 100 MS/s"), "{msg}");
    run(
        &mut e,
        &agent(),
        "device.configure",
        json!({ "device": dev, "config": { "channels": [0, 1, 2, 6], "sampleRateHz": 1e8, "samples": 3_000_000, "mode": "stream" } }),
    );
    let o = run(&mut e, &agent(), "capture.start", json!({ "device": dev, "title": "mix" }));
    let c = o["id"].as_str().unwrap().to_string();
    assert_eq!(o["capture"]["sampleCount"], 3_000_000);
    assert!(rx.try_iter().any(|ev| matches!(ev, Event::CaptureDone { samples: 3_000_000, .. })));
    let a = run(&mut e, &agent(), "analysis.detect", json!({ "capture": c }));
    let found: Vec<String> = a["buses"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|b| b["chosen"].as_array().unwrap())
        .map(|d| d["protocolId"].as_str().unwrap().to_string())
        .collect();
    assert!(
        found.contains(&"uart".to_string())
            && found.contains(&"i2c".to_string())
            && found.contains(&"pwm".to_string()),
        "{found:?}"
    );
    // a capture without waiting, then stopped: so long that it cannot be done before (50 billion samples of
    // one channel are, in 50 ms)
    run(
        &mut e,
        &agent(),
        "device.configure",
        json!({ "device": dev, "config": { "channels": [0], "sampleRateHz": 1e8, "samples": 1u64 << 52, "mode": "stream" } }),
    );
    let o = run(&mut e, &agent(), "capture.start", json!({ "device": dev, "wait": false }));
    assert_eq!(o["running"], true);
    let (code, _) = fail(
        &mut e,
        &agent(),
        "device.configure",
        json!({ "device": dev, "config": { "channels": [0], "sampleRateHz": 1e8, "samples": 10, "mode": "stream" } }),
    );
    assert_eq!(code, ErrorCode::Busy);
    run(&mut e, &agent(), "capture.stop", json!({ "device": dev }));
    let s = session(&mut e);
    let c2 = capture(&s, o["id"].as_str().unwrap());
    assert_eq!(c2["state"], "aborted");
}

/// Decodes the standard base64 of `render` (test helper).
fn unbase64(s: &str) -> Vec<u8> {
    const A: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = Vec::new();
    for q in s.as_bytes().chunks(4) {
        let v: Vec<u32> = q.iter().filter_map(|&c| A.find(c as char).map(|i| i as u32)).collect();
        let n = v.iter().enumerate().fold(0u32, |n, (i, x)| n | x << (18 - 6 * i));
        for i in 0..v.len().saturating_sub(1) {
            out.push((n >> (16 - 8 * i)) as u8);
        }
    }
    out
}

#[test]
fn render_draws_the_view_or_a_range_as_png() {
    let mut e = Engine::new(EngineConfig::default());
    let c = open(&mut e, "mystery_C.demo");
    run(
        &mut e,
        &agent(),
        "decoder.add",
        json!({ "capture": c, "protocol": "i2c", "roles": { "scl": 5, "sda": 4 } }),
    );
    run(&mut e, &agent(), "marker.add", json!({ "capture": c, "at": 6_600_000, "label": "EEPROM read" }));
    // without a range: the person's view (here the whole capture)
    let o = run(&mut e, &agent(), "render", json!({ "capture": c }));
    assert_eq!(
        (o["from"].as_u64(), o["to"].as_u64(), o["width"].as_u64()),
        (Some(0), Some(10_000_008), Some(1200))
    );
    let png = unbase64(o["pngBase64"].as_str().unwrap());
    assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
    assert_eq!(
        u32::from_be_bytes([png[20], png[21], png[22], png[23]]),
        o["height"].as_u64().unwrap() as u32
    );
    let rows: Vec<&str> = o["rows"].as_array().unwrap().iter().map(|r| r.as_str().unwrap()).collect();
    assert!(rows[0].starts_with("time axis, samples 0 to 10000008"), "{rows:?}");
    assert!(rows.contains(&"channel CH4") && rows.contains(&"channel CH5"), "{rows:?}");
    assert!(
        rows.iter().any(|r| r.starts_with("decoder i2c")) && rows.iter().any(|r| r.contains("EEPROM read")),
        "{rows:?}"
    );

    // a range, and widths kept within limits
    run(&mut e, &Actor::User, "view.set", json!({ "capture": c, "from": 6_600_000, "to": 6_600_400 }));
    let o = run(&mut e, &agent(), "render", json!({ "capture": c, "width": 10 }));
    assert_eq!(
        (o["from"].as_u64(), o["to"].as_u64(), o["width"].as_u64()),
        (Some(6_600_000), Some(6_600_400), Some(320))
    );
    assert!(o["rows"][0].as_str().unwrap().contains("660.00 ms to 660.04 ms"), "{}", o["rows"][0]);
    let o = run(
        &mut e,
        &agent(),
        "render",
        json!({ "capture": c, "from": 0, "to": 99_000_000, "width": 100_000 }),
    );
    assert_eq!((o["to"].as_u64(), o["width"].as_u64()), (Some(10_000_008), Some(4000)));

    // a render is a query: nothing in the history
    let before = run(&mut e, &agent(), "history.list", json!({}))["entries"].as_array().unwrap().len();
    run(&mut e, &agent(), "render", json!({ "capture": c, "from": 5, "to": 6 }));
    assert_eq!(run(&mut e, &agent(), "history.list", json!({}))["entries"].as_array().unwrap().len(), before);

    let (code, msg) = fail(&mut e, &agent(), "render", json!({ "capture": c, "from": 500, "to": 500 }));
    assert_eq!(code, ErrorCode::InvalidInput);
    assert!(msg.contains("The range is empty"), "{msg}");
    let (code, _) = fail(&mut e, &agent(), "render", json!({ "capture": "c99" }));
    assert_eq!(code, ErrorCode::NotFound);
}

#[test]
fn measurements_edges_search_and_bytes() {
    let mut e = Engine::new(EngineConfig::default());
    let c = open(&mut e, "mystery_D.demo");
    let st = run(&mut e, &agent(), "measure.stats", json!({ "capture": c, "channel": 0 }));
    assert!((st["frequencyHz"].as_f64().unwrap() - 1000.0).abs() < 1.0, "{st}");
    assert!((st["dutyCycle"].as_f64().unwrap() - 0.3).abs() < 1e-6);
    // paged edges never repeat or skip one
    let mut all = Vec::new();
    let mut cursor: Option<u64> = None;
    loop {
        let p = run(
            &mut e,
            &agent(),
            "measure.edges",
            json!({ "capture": c, "channels": [0, 4], "limit": 64, "cursor": cursor }),
        );
        all.extend(
            p["edges"]
                .as_array()
                .unwrap()
                .iter()
                .map(|x| (x["channel"].as_u64().unwrap(), x["sample"].as_u64().unwrap())),
        );
        match p["nextCursor"].as_u64() {
            Some(n) => cursor = Some(n),
            None => break,
        }
    }
    assert_eq!(all.len(), 2000 + 152);
    // search: rising edges of the PWM while the UART line is low
    let d = run(
        &mut e,
        &agent(),
        "decoder.add",
        json!({ "capture": c, "protocol": "uart", "roles": { "data": 4 }, "id": "log" }),
    );
    assert_eq!(d["decoder"]["packets"], 2);
    let h = run(
        &mut e,
        &agent(),
        "search.run",
        json!({ "capture": c, "query": { "decoded": { "decoder": "log", "label": "7A" } } }),
    );
    assert!(h["hits"].as_array().unwrap().is_empty(), "no 'z' in the log");
    let h = run(
        &mut e,
        &agent(),
        "search.run",
        json!({ "capture": c, "query": { "all": [ { "decoded": { "decoder": "log", "text": "'m'" } }, { "within": { "from": 0.5, "to": 1.0 } } ] } }),
    );
    assert_eq!(h["hits"].as_array().unwrap().len(), 1, "the m of Z=1000mg: {h}");
    let h = run(
        &mut e,
        &agent(),
        "search.run",
        json!({ "capture": c, "query": { "all": [ { "edge": { "channel": 0, "direction": "rising" } }, { "level": { "channel": 4, "level": "low" } } ] } }),
    );
    assert!(!h["hits"].as_array().unwrap().is_empty(), "the PWM rises while a UART bit is low");
    let h = run(
        &mut e,
        &agent(),
        "search.run",
        json!({ "capture": c, "query": { "pulse": { "channel": 0, "level": "high", "shorterThan": 0.0002 } } }),
    );
    assert!(h["hits"].as_array().unwrap().is_empty(), "every high pulse is 300 µs");
    let (code, _) = fail(
        &mut e,
        &agent(),
        "search.run",
        json!({ "capture": c, "query": { "within": { "from": 0, "to": 1 } } }),
    );
    assert_eq!(code, ErrorCode::InvalidInput);
    let b = run(&mut e, &agent(), "analysis.bytes", json!({ "hex": "01 03 00 00 00 02 C4 0B" }));
    assert!(b["findings"].as_array().unwrap().iter().any(|f| f["id"] == "modbus"));
    let between = run(&mut e, &agent(), "measure.between", json!({ "capture": c, "from": 0, "to": 50_000 }));
    assert_eq!(between["seconds"], 0.001);
}

#[test]
fn a_page_without_a_filter_is_the_page_of_the_whole_range() {
    let mut e = Engine::new(EngineConfig::default());
    let c = open(&mut e, "2_UART_mystery_baud.demo");
    let uart = json!({ "capture": c, "protocol": "uart", "roles": { "data": 0 }, "settings": { "baud": 57600 }, "id": "u" });
    run(&mut e, &agent(), "decoder.add", uart);
    for packets in [false, true] {
        let mut page = |cursor: u64, from: Option<u64>| {
            let ask = json!({ "capture": c, "decoder": "u", "packets": packets, "limit": 3, "cursor": cursor, "from": from });
            run(&mut e, &agent(), "decoder.frames", ask)
        };
        let total = page(0, None)["total"].as_u64().unwrap();
        assert!(total > 0);
        for cursor in [0, 1, total.saturating_sub(3), total - 1, total, u64::MAX] {
            assert_eq!(page(cursor, None), page(cursor, Some(0)), "{packets}, from {cursor} on");
        }
    }
}

#[test]
fn decoded_output_is_paged_and_explained() {
    let mut e = Engine::new(EngineConfig::default());
    let c = open(&mut e, "2_UART_mystery_baud.demo");
    run(
        &mut e,
        &agent(),
        "decoder.add",
        json!({ "capture": c, "protocol": "uart", "roles": { "data": 0 }, "settings": { "baud": 115200 }, "id": "wrong" }),
    );
    let p = run(
        &mut e,
        &agent(),
        "decoder.frames",
        json!({ "capture": c, "decoder": "wrong", "problems": true, "limit": 5, "explain": true }),
    );
    assert!(p["total"].as_u64().unwrap() > 5);
    assert_eq!(p["frames"].as_array().unwrap().len(), 5);
    assert_eq!(p["nextCursor"], 5);
    let ex = &p["explanation"];
    assert_eq!(ex["problems"][0]["code"], "frame-error");
    assert!(ex["causes"].as_array().unwrap().iter().any(|s| s["cause"] == "Wrong baud rate"));
    // fixing the setting reports how the problems changed
    let u = run(
        &mut e,
        &agent(),
        "decoder.update",
        json!({ "capture": c, "decoder": "wrong", "settings": { "baud": 57600 } }),
    );
    assert_eq!(u["problemChanges"][0]["code"], "frame-error");
    assert_eq!(u["problemChanges"][0]["after"], 0);
}

#[test]
fn protocols_knowledge_and_custom_ones() {
    let mut e = Engine::new(EngineConfig::default());
    let l = run(&mut e, &agent(), "protocol.list", json!({}));
    assert!(l["protocols"].as_array().unwrap().len() >= 14);
    let i = run(&mut e, &agent(), "protocol.info", json!({ "protocol": "i2c" }));
    assert!(i["info"]["confirm"].as_str().unwrap().contains("start"));
    let template: Value = serde_json::from_str(logica_protocols::custom::TEMPLATE_JSON).unwrap();
    let p = run(&mut e, &agent(), "protocol.addCustom", json!({ "config": template }));
    assert_eq!(p["origin"], "custom");
    let (code, _) = fail(&mut e, &agent(), "protocol.addCustom", json!({ "config": template }));
    assert_eq!(code, ErrorCode::InvalidInput);
    let (_, msg) =
        fail(&mut e, &agent(), "protocol.addCustom", json!({ "config": { "family": "pulse-code" } }));
    assert!(msg.contains("config.id must be a non-empty text"), "{msg}");
    run(&mut e, &agent(), "protocol.removeCustom", json!({ "protocol": "my-sensor" }));
}

#[test]
fn events_reach_every_subscriber() {
    let mut e = Engine::new(EngineConfig::default());
    let a = e.subscribe();
    let b = e.subscribe();
    let c = open(&mut e, "1_UART_easy.demo");
    run(&mut e, &agent(), "decoder.add", json!({ "capture": c, "protocol": "uart", "roles": { "data": 0 } }));
    for rx in [a, b] {
        let evs: Vec<Event> = rx.try_iter().collect();
        assert!(evs.iter().any(|x| matches!(x, Event::DecoderUpdated { .. })));
        assert!(evs.iter().any(|x| matches!(x, Event::StateChanged { .. })));
        assert!(evs.iter().any(|x| matches!(x, Event::CommandExecuted { actor: Actor::Agent(_), summary, .. } if summary.contains("UART decoder on CH0"))));
    }
}

#[test]
fn waveform_gives_edges_zoomed_in_and_buckets_zoomed_out() {
    let mut e = Engine::new(EngineConfig::default());
    let c = open(&mut e, "mystery_C.demo");
    run(
        &mut e,
        &agent(),
        "decoder.add",
        json!({ "capture": c, "protocol": "i2c", "roles": { "scl": 5, "sda": 4 } }),
    );
    // zoomed in on the EEPROM read: every edge, and frames one by one
    let w = run(
        &mut e,
        &Actor::User,
        "waveform.get",
        json!({ "capture": c, "from": 6_600_000, "to": 6_601_000, "buckets": 800 }),
    );
    assert_eq!(
        (w["from"].as_u64(), w["to"].as_u64(), w["bucket"].as_u64()),
        (Some(6_600_000), Some(6_601_000), Some(2))
    );
    let traces = w["traces"].as_array().unwrap();
    assert_eq!(traces.iter().map(|t| t["channel"].as_u64().unwrap()).collect::<Vec<_>>(), [4, 5]);
    let scl = &traces[1];
    assert!(scl["counts"].is_null());
    let edges: Vec<u64> = scl["edges"].as_array().unwrap().iter().map(|x| x.as_u64().unwrap()).collect();
    assert!(
        !edges.is_empty()
            && edges.windows(2).all(|p| p[0] < p[1])
            && edges.iter().all(|x| (6_600_000..6_601_000).contains(x))
    );
    let frames = w["decoders"][0]["frames"].as_array().unwrap();
    assert!(frames.iter().any(|f| f["label"] == "57 W"), "{frames:?}");

    // a view that starts exactly on an edge: the start level is the one before it, so the listed
    // edge switches it to the level the capture has there (it was drawn inverted)
    let edge = edges[0];
    let level_at = |e: &mut Engine, s: u64| {
        let w = run(
            e,
            &Actor::User,
            "waveform.get",
            json!({ "capture": c, "from": s, "to": s + 1, "buckets": 1, "channels": [5] }),
        );
        let t = &w["traces"][0];
        let start = t["startLevel"] == "high";
        // the level after applying the edges listed at s
        start ^ (t["edges"].as_array().unwrap().len() % 2 == 1)
    };
    let on = run(
        &mut e,
        &Actor::User,
        "waveform.get",
        json!({ "capture": c, "from": edge, "to": edge + 1000, "buckets": 800, "channels": [5] }),
    );
    let t = &on["traces"][0];
    assert_eq!(t["edges"][0].as_u64(), Some(edge), "the edge at from is listed");
    let before = level_at(&mut e, edge - 1);
    assert_eq!(t["startLevel"] == "high", before, "the start level is the level before the edge");
    assert_ne!(level_at(&mut e, edge), before, "and the edge switches it");

    // the whole capture in 50 columns (624 edges are more than two a column, 77 frames more than
    // one): buckets with their levels, and frames merged into spans
    let w = run(
        &mut e,
        &Actor::User,
        "waveform.get",
        json!({ "capture": c, "from": 0, "to": 10_000_008, "buckets": 50, "channels": [5] }),
    );
    // 200,001 samples a column, lengthened to line up with the fine level of detail
    assert_eq!(w["bucket"], 200_192);
    let t = &w["traces"][0];
    assert!(t["edges"].is_null());
    let counts = t["counts"].as_array().unwrap();
    let levels = t["levels"].as_str().unwrap();
    assert_eq!((counts.len(), levels.len()), (50, 50));
    assert!(levels.chars().all(|x| x == '0' || x == '1'));
    let total: u64 = counts.iter().map(|x| x.as_u64().unwrap()).sum();
    assert_eq!(total, 624, "the bucket counts add up to CH5's edges");
    let spans = w["decoders"][0]["spans"].as_array().unwrap();
    assert_eq!(spans.len(), 3, "three transactions at this zoom: {spans:?}");
    assert!(w["decoders"][0]["frames"].is_null());

    // without decoders, a range past the end, and refusals
    let w = run(
        &mut e,
        &Actor::User,
        "waveform.get",
        json!({ "capture": c, "from": 10_000_000, "to": 99_000_000, "buckets": 10, "decoders": false }),
    );
    assert_eq!((w["to"].as_u64(), w["decoders"].as_array().unwrap().len()), (Some(10_000_008), 0));
    for (input, says) in [
        (json!({ "capture": c, "from": 5, "to": 5, "buckets": 10 }), "The range is empty"),
        (json!({ "capture": c, "from": 0, "to": 50, "buckets": 0 }), "buckets must be 1 to 8192"),
        (json!({ "capture": c, "from": 0, "to": 50, "buckets": 9000 }), "buckets must be 1 to 8192"),
        (
            json!({ "capture": c, "from": 0, "to": 50, "buckets": 10, "channels": [9] }),
            "Channel 9 is not in capture",
        ),
    ] {
        let (_, msg) = fail(&mut e, &Actor::User, "waveform.get", input);
        assert!(msg.contains(says), "{msg}");
    }
    // hidden channels are left out unless asked for
    run(&mut e, &Actor::User, "channel.hide", json!({ "capture": c, "channel": 4, "hidden": true }));
    let w = run(
        &mut e,
        &Actor::User,
        "waveform.get",
        json!({ "capture": c, "from": 0, "to": 100, "buckets": 10 }),
    );
    assert_eq!(w["traces"].as_array().unwrap().len(), 1);
}

#[test]
fn the_person_can_stop_and_resume_agent_actions() {
    let mut e = Engine::new(EngineConfig { synthetic: true, ..EngineConfig::default() });
    let dev = "synthetic/mix";
    run(&mut e, &agent(), "device.connect", json!({ "device": dev }));
    let (code, msg) = fail(&mut e, &agent(), "session.pauseAgents", json!({ "paused": true }));
    assert_eq!(code, ErrorCode::NotAllowed);
    assert!(msg.contains("Only the person"), "{msg}");

    let o = run(&mut e, &Actor::User, "session.pauseAgents", json!({ "paused": true }));
    assert_eq!(o["agentsPaused"], true);
    assert_eq!(session(&mut e)["agentsPaused"], true);
    let (code, msg) = fail(
        &mut e,
        &agent(),
        "device.configure",
        json!({ "device": dev, "config": { "channels": [0], "sampleRateHz": 1e8, "samples": 1000, "mode": "stream" } }),
    );
    assert_eq!(code, ErrorCode::NotAllowed);
    assert!(msg.contains("stopped agent actions") && msg.contains("device.configure"), "{msg}");
    // reading and editing the view stay possible
    let c = open(&mut e, "1_UART_easy.demo");
    run(&mut e, &agent(), "analysis.detect", json!({ "capture": c }));
    run(&mut e, &agent(), "marker.add", json!({ "capture": c, "at": 10, "label": "still allowed" }));

    run(&mut e, &Actor::User, "session.pauseAgents", json!({ "paused": false }));
    run(
        &mut e,
        &agent(),
        "device.configure",
        json!({ "device": dev, "config": { "channels": [0], "sampleRateHz": 1e8, "samples": 1000, "mode": "stream" } }),
    );
    let entries = run(&mut e, &Actor::User, "history.list", json!({}))["entries"].clone();
    let says: Vec<&str> =
        entries.as_array().unwrap().iter().map(|h| h["summary"].as_str().unwrap()).collect();
    assert!(says.contains(&"stopped agent actions") && says.contains(&"let agents act again"), "{says:?}");
}

#[test]
fn a_working_folder_that_does_not_exist_yet_is_made() {
    let dir =
        std::env::temp_dir().join(format!("logica-engine-work-{}", std::process::id())).join("captures");
    assert!(!dir.exists());
    let mut e =
        Engine::new(EngineConfig { data_dir: Some(dir.clone()), synthetic: true, ..EngineConfig::default() });
    let c = open(&mut e, "1_UART_easy.demo");
    assert!(dir.join(format!("{c}.lacap")).is_file());
    let dev = "synthetic/nec";
    run(&mut e, &agent(), "device.connect", json!({ "device": dev }));
    let caps = run(&mut e, &agent(), "device.list", json!({}))["devices"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["info"]["id"] == dev)
        .unwrap()["capabilities"]
        .clone();
    let rate = caps["ratesHz"][0].as_f64().unwrap();
    run(
        &mut e,
        &agent(),
        "device.configure",
        json!({ "device": dev, "config": { "channels": [0], "sampleRateHz": rate, "samples": 1000, "mode": caps["modes"][0] } }),
    );
    let o = run(&mut e, &agent(), "capture.start", json!({ "device": dev }));
    assert!(dir.join(format!("{}.lacap", o["id"].as_str().unwrap())).is_file());
    drop(e);
    for f in std::fs::read_dir(&dir).unwrap().flatten() {
        std::fs::remove_file(f.path()).unwrap();
    }
    std::fs::remove_dir(&dir).unwrap();
    std::fs::remove_dir(dir.parent().unwrap()).unwrap();
}

#[test]
fn captures_know_when_they_have_unsaved_changes() {
    let mut e = Engine::new(EngineConfig { synthetic: true, ..EngineConfig::default() });
    let c = open(&mut e, "1_UART_easy.demo");
    let unsaved = |e: &mut Engine| capture(&session(e), &c)["unsaved"].as_bool().unwrap();
    assert!(!unsaved(&mut e), "an opened file is on disk");
    // views are not stored in files
    run(&mut e, &agent(), "view.set", json!({ "capture": c, "from": 0, "to": 100 }));
    run(&mut e, &Actor::User, "view.set", json!({ "capture": c, "from": 0, "to": 200 }));
    assert!(!unsaved(&mut e));
    run(&mut e, &Actor::User, "channel.rename", json!({ "capture": c, "channel": 0, "name": "RX" }));
    assert!(unsaved(&mut e));

    let dir = std::env::temp_dir().join(format!("logica-unsaved-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("saved.lacap");
    run(&mut e, &Actor::User, "file.save", json!({ "capture": c, "path": path }));
    assert!(!unsaved(&mut e), "saving clears it");
    // undo and redo change the capture again
    run(&mut e, &Actor::User, "channel.colour", json!({ "capture": c, "channel": 0, "colour": "#26ad34" }));
    run(&mut e, &Actor::User, "file.save", json!({ "capture": c }));
    assert!(!unsaved(&mut e), "a plain save goes to the file saved as before");
    let entries = run(&mut e, &Actor::User, "history.list", json!({}))["entries"].clone();
    let colour =
        entries.as_array().unwrap().iter().find(|h| h["done"]["command"] == "channel.colour").unwrap()["id"]
            .clone();
    run(&mut e, &Actor::User, "history.undo", json!({ "entry": colour }));
    assert!(unsaved(&mut e));
    run(&mut e, &Actor::User, "history.redo", json!({ "entry": colour }));
    assert!(unsaved(&mut e));

    // a capture from a device exists nowhere else
    let dev = "synthetic/nec";
    run(&mut e, &agent(), "device.connect", json!({ "device": dev }));
    run(
        &mut e,
        &agent(),
        "device.configure",
        json!({ "device": dev, "config": { "channels": [0], "sampleRateHz": 1e6, "samples": 1000, "mode": "stream" } }),
    );
    let o = run(&mut e, &agent(), "capture.start", json!({ "device": dev }));
    assert_eq!(o["capture"]["unsaved"], true);
    drop(e);
    std::fs::remove_file(&path).unwrap();
    std::fs::remove_dir(&dir).unwrap();
}

/// The texts of the data frames `waveform.get` gives for a decoder in a range of seconds.
fn wave_texts(e: &mut Engine, c: &str, dec: &str, from_s: f64, to_s: f64) -> Vec<Value> {
    let rate = capture(&session(e), c)["sampleRateHz"].as_f64().unwrap();
    let w = run(
        e,
        &Actor::User,
        "waveform.get",
        json!({ "capture": c, "from": (from_s * rate) as u64, "to": (to_s * rate) as u64, "buckets": 4000 }),
    );
    let d = w["decoders"].as_array().unwrap().iter().find(|d| d["id"] == dec).unwrap();
    d["frames"].as_array().unwrap().iter().map(|f| f["text"].clone()).collect()
}

#[test]
fn a_decoder_shows_whole_packets_on_a_second_line_when_asked() {
    let mut e = Engine::new(EngineConfig::default());
    let c = open(&mut e, "1_UART_easy.demo");
    let added = run(
        &mut e,
        &Actor::User,
        "decoder.add",
        json!({ "capture": c, "protocol": "uart", "roles": { "data": 0 }, "settings": { "baud": 115200 }, "id": "u" }),
    );
    let rate = capture(&session(&mut e), &c)["sampleRateHz"].as_f64().unwrap();
    let wave = |e: &mut Engine, buckets: u32| {
        let count = capture(&session(e), &c)["sampleCount"].as_u64().unwrap();
        let w = run(
            e,
            &Actor::User,
            "waveform.get",
            json!({ "capture": c, "from": 0, "to": count, "buckets": buckets }),
        );
        w["decoders"].as_array().unwrap().iter().find(|d| d["id"] == "u").unwrap().clone()
    };
    // off unless asked for
    assert_eq!(added["decoder"]["config"]["packetLine"], false);
    assert!(wave(&mut e, 4000)["packets"].is_null());

    let frames = added["decoder"]["frames"].clone();
    let u = run(
        &mut e,
        &Actor::User,
        "decoder.update",
        json!({ "capture": c, "decoder": "u", "packetLine": true }),
    );
    assert_eq!(u["decoder"]["config"]["packetLine"], true);
    // only what is shown changed: nothing is decoded again
    assert_eq!(u["decoder"]["frames"], frames);
    let d = wave(&mut e, 4000);
    let packets = d["packets"].as_array().unwrap();
    // "OK\r\n" at 0.100 s is one packet, written as the data is
    let ok = packets.iter().find(|p| p["text"] == "OK\\r\\n").unwrap_or_else(|| panic!("{packets:?}"));
    let at = (0.1 * rate) as u64;
    assert!(ok["start"].as_u64().unwrap() <= at + (0.001 * rate) as u64 && ok["end"].as_u64().unwrap() > at);
    assert_eq!(ok["problem"], false);
    // in hex the packet follows the format
    run(&mut e, &Actor::User, "decoder.update", json!({ "capture": c, "decoder": "u", "dataFormat": "hex" }));
    let d = wave(&mut e, 4000);
    assert!(d["packets"].as_array().unwrap().iter().any(|p| p["text"] == "4F 4B 0D 0A"));
    // too many to draw one by one: stretches instead
    if packets.len() > 1 {
        let d = wave(&mut e, 1);
        assert!(d["packets"].is_null());
        assert!(!d["packetSpans"].as_array().unwrap().is_empty());
    }
    // undone, the line is gone again
    run(&mut e, &Actor::User, "history.undo", json!({}));
    run(&mut e, &Actor::User, "history.undo", json!({}));
    assert!(wave(&mut e, 4000)["packets"].is_null());
    assert_eq!(capture(&session(&mut e), &c)["decoders"][0]["config"]["packetLine"], false);
}

#[test]
fn decoders_write_their_data_in_the_format_chosen() {
    let mut e = Engine::new(EngineConfig::default());
    let c = open(&mut e, "1_UART_easy.demo");
    let added = run(
        &mut e,
        &Actor::User,
        "decoder.add",
        json!({ "capture": c, "protocol": "uart", "roles": { "data": 0 }, "settings": { "baud": 115200 }, "id": "u" }),
    );
    // ASCII unless chosen; the data is drawn under its channel
    assert_eq!(added["decoder"]["config"]["dataFormat"], "ascii");
    assert_eq!(added["decoder"]["lanes"], json!([0]));
    // "OK\r\n" at 0.100 s
    assert_eq!(
        wave_texts(&mut e, &c, "u", 0.0995, 0.1012),
        json!(["O", "K", "\\r", "\\n"]).as_array().unwrap().clone()
    );

    let frames = added["decoder"]["frames"].clone();
    let u = run(
        &mut e,
        &Actor::User,
        "decoder.update",
        json!({ "capture": c, "decoder": "u", "dataFormat": "hex" }),
    );
    assert_eq!(u["decoder"]["config"]["dataFormat"], "hex");
    // only how it is written changed: the same frames, no problem changes
    assert_eq!(u["decoder"]["frames"], frames);
    assert_eq!(u["problemChanges"], json!([]));
    assert_eq!(
        wave_texts(&mut e, &c, "u", 0.0995, 0.1012),
        json!(["4F", "4B", "0D", "0A"]).as_array().unwrap().clone()
    );
    run(
        &mut e,
        &Actor::User,
        "decoder.update",
        json!({ "capture": c, "decoder": "u", "dataFormat": "binary" }),
    );
    assert_eq!(wave_texts(&mut e, &c, "u", 0.0995, 0.1012)[0], "01001111");
    // undo goes back one format at a time
    run(&mut e, &Actor::User, "history.undo", json!({}));
    run(&mut e, &Actor::User, "history.undo", json!({}));
    assert_eq!(wave_texts(&mut e, &c, "u", 0.0995, 0.1012)[1], "K");

    let (code, msg) = fail(
        &mut e,
        &Actor::User,
        "decoder.update",
        json!({ "capture": c, "decoder": "u", "dataFormat": "octal" }),
    );
    assert_eq!(code, ErrorCode::InvalidInput, "{msg}");
}

#[test]
fn only_data_frames_have_text_and_lanes_are_the_data_channels() {
    let mut e = Engine::new(EngineConfig::default());
    let c = open(&mut e, "3_I2C_bus.demo");
    let added = run(
        &mut e,
        &Actor::User,
        "decoder.add",
        json!({ "capture": c, "protocol": "i2c", "roles": { "scl": 1, "sda": 2 }, "dataFormat": "decimal", "id": "bus" }),
    );
    // I2C's bytes belong under SDA, not SCL
    assert_eq!(added["decoder"]["lanes"], json!([2]));
    assert_eq!(added["decoder"]["channels"], json!([1, 2]), "SCL, SDA");
    let rate = capture(&session(&mut e), &c)["sampleRateHz"].as_f64().unwrap();
    let count = capture(&session(&mut e), &c)["sampleCount"].as_u64().unwrap();
    let w = run(
        &mut e,
        &Actor::User,
        "waveform.get",
        json!({ "capture": c, "from": 0, "to": count, "buckets": 8192 }),
    );
    let frames = w["decoders"][0]["frames"].as_array().expect("few enough frames to list");
    assert!(rate > 0.0 && !frames.is_empty());
    for f in frames {
        let data = f["kind"] == "data";
        assert_eq!(f["text"].is_string(), data, "{f}");
        if data {
            let v: u64 = f["text"].as_str().unwrap().parse().expect("a decimal");
            assert_eq!(format!("{v:02X}"), f["label"].as_str().unwrap(), "{f}");
        }
        assert!(f["packet"].is_u64());
        // a start or stop on SCL is drawn under SDA, with the bytes
        assert_eq!(f["lane"], 2, "{f}");
    }
}

#[test]
fn spi_data_has_a_row_per_line_zoomed_in_and_out() {
    let mut e = Engine::new(EngineConfig::default());
    let c = open(&mut e, "4_SPI_wrong_mode.demo");
    let added = run(
        &mut e,
        &Actor::User,
        "decoder.add",
        json!({ "capture": c, "protocol": "spi", "roles": { "clk": 3, "miso": 4, "cs": 5, "mosi": 6 }, "settings": { "mode": "1" }, "id": "spi" }),
    );
    // MOSI and MISO each carry data; CLK and CS none
    assert_eq!(added["decoder"]["lanes"], json!([4, 6]));
    // the channels in SPI's role order, CLK, CS, MOSI, MISO, not in the file's (MISO is CH4)
    assert_eq!(added["decoder"]["channels"], json!([3, 5, 6, 4]));
    let count = capture(&session(&mut e), &c)["sampleCount"].as_u64().unwrap();
    // zoomed out: merged stretches, kept apart per line
    let w = run(
        &mut e,
        &Actor::User,
        "waveform.get",
        json!({ "capture": c, "from": 0, "to": count, "buckets": 8 }),
    );
    let spans = w["decoders"][0]["spans"].as_array().expect("too many frames to list at 8 columns");
    let lanes: std::collections::BTreeSet<u64> = spans.iter().map(|s| s[3].as_u64().unwrap()).collect();
    assert_eq!(lanes.into_iter().collect::<Vec<_>>(), vec![4, 6], "{spans:?}");
    // zoomed in: every frame is drawn under one of the two lines
    let w = run(
        &mut e,
        &Actor::User,
        "waveform.get",
        json!({ "capture": c, "from": 0, "to": count, "buckets": 8192 }),
    );
    let frames = w["decoders"][0]["frames"].as_array().expect("few enough frames to list");
    assert!(frames.iter().all(|f| f["lane"] == 4 || f["lane"] == 6), "{frames:?}");
    assert!(frames.iter().any(|f| f["lane"] == 4) && frames.iter().any(|f| f["lane"] == 6));
}

#[test]
fn detection_looks_at_the_named_channels_only() {
    let mut e = Engine::new(EngineConfig::default());
    // a PWM signal on 0, SPI on 2, 3, 5 and 6, UART on 4
    let c = open(&mut e, "mystery_D.demo");
    let found = |a: &serde_json::Value| -> Vec<(String, Vec<u64>)> {
        a["buses"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|b| b["chosen"].as_array().unwrap())
            .map(|d| {
                (
                    d["protocolId"].as_str().unwrap().to_string(),
                    d["channels"].as_array().unwrap().iter().map(|c| c.as_u64().unwrap()).collect(),
                )
            })
            .collect()
    };
    let all = run(&mut e, &agent(), "analysis.detect", json!({ "capture": c }));
    assert!(found(&all).iter().any(|(p, _)| p == "spi"), "{:?}", found(&all));
    assert!(all["measurements"].as_array().unwrap().len() > 1);

    // one channel: only it is measured, grouped and explained
    let one = run(&mut e, &agent(), "analysis.detect", json!({ "capture": c, "channels": [4] }));
    assert_eq!(found(&one), vec![("uart".to_string(), vec![4])]);
    assert_eq!(one["measurements"].as_array().unwrap().len(), 1);
    assert_eq!(one["buses"].as_array().unwrap().len(), 1);

    // the SPI lines without the others
    let spi = run(&mut e, &agent(), "analysis.detect", json!({ "capture": c, "channels": [2, 3, 5, 6] }));
    assert_eq!(found(&spi), vec![("spi".to_string(), vec![2, 3, 5, 6])]);

    // no channel, or one the capture does not have, is said
    let (code, message) = fail(&mut e, &agent(), "analysis.detect", json!({ "capture": c, "channels": [] }));
    assert_eq!(code, ErrorCode::InvalidInput);
    assert!(message.contains("at least one channel"), "{message}");
    let (code, _) = fail(&mut e, &agent(), "analysis.detect", json!({ "capture": c, "channels": [99] }));
    assert_eq!(code, ErrorCode::NotFound);
}

mod firmware {
    use std::time::Duration;

    use logica_device::VirtualDriver as _;
    use logica_engine::waiting_device::{FAILS, FIRMWARE_MARK, NEVER_RAN, WAITING_ID, WaitingDriver};

    use super::*;

    fn engine() -> Engine {
        let mut e = Engine::new(EngineConfig { synthetic: true, ..EngineConfig::default() });
        e.add_driver(Box::new(WaitingDriver::new(Duration::ZERO)));
        e
    }

    /// A folder of this test's own.
    fn folder(test: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("logica-engine-firmware-{}-{test}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn file(dir: &std::path::Path, name: &str, tail: &[u8]) -> String {
        let path = dir.join(name);
        std::fs::write(&path, [FIRMWARE_MARK, tail].concat()).unwrap();
        path.to_string_lossy().into_owned()
    }

    fn listed(e: &mut Engine) -> Option<Value> {
        let list = run(e, &Actor::User, "device.list", json!({}));
        list["devices"].as_array().unwrap().iter().find(|d| d["info"]["id"] == WAITING_ID).cloned()
    }

    #[test]
    fn a_device_that_waits_for_firmware_is_listed_with_the_reason_and_cannot_be_connected() {
        let mut e = engine();
        let device = listed(&mut e).expect("listed");
        assert!(device["info"]["waiting"].as_str().unwrap().contains("waits in its bootloader"));
        assert_eq!(device["capabilities"]["channels"], json!([]));
        // the others say nothing
        let list = run(&mut e, &Actor::User, "device.list", json!({}));
        assert!(list["devices"].as_array().unwrap().iter().any(|d| d["info"]["waiting"].is_null()));
        let (code, message) = fail(&mut e, &Actor::User, "device.connect", json!({ "device": WAITING_ID }));
        assert_eq!(code, ErrorCode::InvalidInput);
        assert!(
            message.contains("cannot be connected") && message.contains("Update its firmware"),
            "{message}"
        );
    }

    #[test]
    fn only_the_person_reads_or_writes_firmware() {
        let dir = folder("1");
        let path = file(&dir, "fw.bin", b" 1");
        let mut e = engine();
        for command in ["firmware.inspect", "firmware.update"] {
            let (code, message) =
                fail(&mut e, &agent(), command, json!({ "device": WAITING_ID, "path": path }));
            assert_eq!(code, ErrorCode::NotAllowed, "{command}");
            assert!(message.contains("Only the person in the app"), "{message}");
        }
        assert!(listed(&mut e).is_some(), "nothing was written");
    }

    #[test]
    fn inspecting_says_what_would_be_written_and_changes_nothing() {
        let dir = folder("2");
        let path = file(&dir, "fw.bin", b" 1");
        let mut e = engine();
        let plan =
            run(&mut e, &Actor::User, "firmware.inspect", json!({ "device": WAITING_ID, "path": path }));
        assert_eq!(plan["parts"][0]["name"], "MCU application");
        assert_eq!(plan["parts"][0]["installed"], false);
        assert_eq!(plan["parts"][1]["installed"], true);
        assert!(plan["state"].as_str().unwrap().contains("bootloader"));
        assert!(listed(&mut e).is_some());
    }

    #[test]
    fn an_update_reports_its_progress_and_the_device_leaves_the_list() {
        let dir = folder("3");
        let path = file(&dir, "fw.bin", b" 1");
        let mut e = engine();
        let events = e.subscribe();
        let out = run(&mut e, &Actor::User, "firmware.update", json!({ "device": WAITING_ID, "path": path }));
        assert_eq!(out["summary"], "wrote the MCU application (APP_TEST.bin), started the firmware");
        let progress: Vec<(String, u64, u64)> = events
            .try_iter()
            .filter_map(|event| match event {
                Event::FirmwareProgress { device, step, done, total } => {
                    assert_eq!(device, WAITING_ID);
                    Some((step, done, total))
                }
                _ => None,
            })
            .collect();
        assert!(progress.len() >= 100 && progress.len() <= 110, "{}", progress.len());
        assert!(progress.windows(2).all(|pair| pair[0].1 <= pair[1].1));
        assert_eq!(progress.last().unwrap(), &("Starting the firmware".to_string(), 1000, 1000));
        assert!(listed(&mut e).is_none(), "it restarts with its firmware");
        // it is in the history, and cannot be undone
        let history = run(&mut e, &Actor::User, "history.list", json!({}));
        let last = history["entries"].as_array().unwrap().last().unwrap().clone();
        assert!(
            last["summary"].as_str().unwrap().starts_with("updated the firmware of Pretend analyser"),
            "{last}"
        );
    }

    #[test]
    fn firmware_that_never_ran_on_the_model_is_written_only_when_the_person_confirmed_it() {
        let dir = folder("8");
        let (path, usual) = (file(&dir, "fw.bin", NEVER_RAN), file(&dir, "usual.bin", b" 1"));
        let mut e = engine();
        let input = |path: &str| json!({ "device": WAITING_ID, "path": path });
        let plan = run(&mut e, &Actor::User, "firmware.inspect", input(&usual));
        assert!(plan["confirm"].is_null(), "{plan}");
        let plan = run(&mut e, &Actor::User, "firmware.inspect", input(&path));
        assert!(plan["confirm"]["warning"].as_str().unwrap().contains("has never run on"), "{plan}");
        assert!(plan["confirm"]["tick"].as_str().unwrap().starts_with("I understand"), "{plan}");

        let events = e.subscribe();
        let mut confirmed = input(&path);
        for said in [None, Some(false)] {
            if let Some(said) = said {
                confirmed["confirmed"] = json!(said);
            }
            let (code, message) = fail(&mut e, &Actor::User, "firmware.update", confirmed.clone());
            assert_eq!(code, ErrorCode::NotAllowed);
            assert!(
                message.contains("has never run on") && message.contains("Nothing was written"),
                "{message}"
            );
        }
        confirmed["confirmed"] = json!(true);
        // an agent cannot confirm it for the person
        let (code, message) = fail(&mut e, &agent(), "firmware.update", confirmed.clone());
        assert_eq!(code, ErrorCode::NotAllowed);
        assert!(message.contains("Only the person in the app"), "{message}");
        assert!(events.try_iter().all(|event| !matches!(event, Event::FirmwareProgress { .. })));
        assert!(listed(&mut e).is_some(), "nothing was written");

        run(&mut e, &Actor::User, "firmware.update", confirmed);
        assert!(listed(&mut e).is_none(), "it restarts with its firmware");
    }

    #[test]
    fn a_failed_update_says_why_and_the_device_stays_listed() {
        let dir = folder("4");
        let path = file(&dir, "fw.bin", FAILS);
        let mut e = engine();
        let (code, message) =
            fail(&mut e, &Actor::User, "firmware.update", json!({ "device": WAITING_ID, "path": path }));
        assert_eq!(code, ErrorCode::Failed);
        assert!(message.contains("did not answer"), "{message}");
        assert!(listed(&mut e).is_some());
    }

    #[test]
    fn files_that_are_not_firmware_and_devices_that_cannot_be_updated_are_refused() {
        let dir = folder("5");
        let mut e = engine();
        let other = dir.join("notes.txt");
        std::fs::write(&other, "hello").unwrap();
        let (code, message) =
            fail(&mut e, &Actor::User, "firmware.inspect", json!({ "device": WAITING_ID, "path": other }));
        assert_eq!(code, ErrorCode::Failed);
        assert!(message.starts_with("This is not a firmware file"), "{message}");
        let missing = dir.join("missing.bin");
        let (_, message) =
            fail(&mut e, &Actor::User, "firmware.update", json!({ "device": WAITING_ID, "path": missing }));
        assert!(message.contains("could not be read"), "{message}");
        let path = file(&dir, "fw.bin", b" 1");
        let (_, message) =
            fail(&mut e, &Actor::User, "firmware.update", json!({ "device": "synthetic/mix", "path": path }));
        assert_eq!(message, "Logica cannot update the firmware of this device.");
        let (code, _) =
            fail(&mut e, &Actor::User, "firmware.update", json!({ "device": "nothing", "path": path }));
        assert_eq!(code, ErrorCode::NotFound);
    }

    #[test]
    fn a_file_larger_than_the_drivers_firmware_is_not_read() {
        let dir = folder("7");
        let path = file(&dir, "large.bin", b" 1");
        let most = WaitingDriver::new(Duration::ZERO).most_firmware_bytes();
        // the mark is right, so only the size can refuse it; the rest is a hole in the file
        let large = std::fs::File::options().write(true).open(&path).unwrap();
        large.set_len(most + 1).unwrap();
        let mut e = engine();
        let input = json!({ "device": WAITING_ID, "path": path });
        let (code, message) = fail(&mut e, &Actor::User, "firmware.inspect", input.clone());
        assert_eq!(code, ErrorCode::InvalidInput);
        assert!(message.contains("more than any firmware file"), "{message}");
        large.set_len(most).unwrap();
        run(&mut e, &Actor::User, "firmware.inspect", input);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_device_an_agent_holds_is_not_updated() {
        let dir = folder("6");
        let path = file(&dir, "fw.bin", b" 1");
        let mut e = engine();
        run(&mut e, &agent(), "lease.take", json!({ "device": WAITING_ID }));
        let (code, _) =
            fail(&mut e, &Actor::User, "firmware.update", json!({ "device": WAITING_ID, "path": path }));
        assert_eq!(code, ErrorCode::Busy);
        assert!(listed(&mut e).is_some());
    }
}

mod unopened {
    use logica_device::{Device, DeviceError, DeviceInfo, VirtualDriver};

    use super::*;

    /// A device that is there but cannot be opened, as a DLA with another driver bound to it.
    struct Unopened;

    impl VirtualDriver for Unopened {
        fn id(&self) -> &str {
            "unopened"
        }
        fn name(&self) -> &str {
            "Unopened"
        }
        fn enumerate(&self) -> Vec<DeviceInfo> {
            vec![DeviceInfo {
                id: "usb/unopened".into(),
                driver: "unopened".into(),
                model: "Shut analyser".into(),
                serial: None,
                firmware: None,
                port: None,
                link_speed: None,
                channels: 0,
                updatable: false,
                problem: Some(
                    "It is connected, but Logica cannot open it: give it the WinUSB driver.".into(),
                ),
                waiting: None,
                needs_firmware: false,
            }]
        }
        fn open(&self, _: &str) -> Result<Box<dyn Device>, DeviceError> {
            Err(DeviceError::new("shut"))
        }
    }

    #[test]
    fn a_device_that_cannot_be_opened_is_listed_with_the_reason_and_refused_with_it() {
        let mut e = Engine::new(EngineConfig::default());
        e.add_driver(Box::new(Unopened));
        let list = run(&mut e, &Actor::User, "device.list", json!({}));
        let device = &list["devices"][0];
        assert!(device["info"]["problem"].as_str().unwrap().contains("cannot open it"));
        assert_eq!(device["capabilities"]["ratesHz"], json!([]));
        let (code, message) =
            fail(&mut e, &Actor::User, "device.connect", json!({ "device": "usb/unopened" }));
        assert_eq!(code, ErrorCode::InvalidInput);
        assert!(message.starts_with("Shut analyser cannot be connected. It is connected, but"), "{message}");
        let (code, message) = fail(
            &mut e,
            &Actor::User,
            "firmware.update",
            json!({ "device": "usb/unopened", "path": "x.bin" }),
        );
        assert_eq!(code, ErrorCode::InvalidInput);
        assert!(message.starts_with("Shut analyser cannot be updated."), "{message}");
    }
}

// Defects found by the model test of the undo history (tests/undo_model.rs), one test each.

#[test]
fn redo_after_several_undos_goes_forward_in_order() {
    let mut e = Engine::new(EngineConfig::default());
    let c = open(&mut e, "1_UART_easy.demo");
    let name = |e: &mut Engine| capture(&session(e), &c)["channels"][0]["name"].clone();
    let first = name(&mut e);
    for n in ["A", "B", "C"] {
        run(&mut e, &agent(), "channel.rename", json!({ "capture": c, "channel": 0, "name": n }));
    }
    for _ in 0..3 {
        run(&mut e, &agent(), "history.undo", json!({}));
    }
    assert_eq!(name(&mut e), first);
    // the most recently undone first: A, then B, then C
    for n in ["A", "B", "C"] {
        run(&mut e, &agent(), "history.redo", json!({}));
        assert_eq!(name(&mut e), n);
    }
    let (code, _) = fail(&mut e, &agent(), "history.redo", json!({}));
    assert_eq!(code, ErrorCode::NotFound);
    // undone out of order by entry id, redo takes the one undone last
    let ids: Vec<Value> =
        session(&mut e)["recent"].as_array().unwrap().iter().take(3).map(|h| h["id"].clone()).collect();
    run(&mut e, &agent(), "history.undo", json!({}));
    run(&mut e, &agent(), "history.undo", json!({ "entry": ids[1] }));
    let o = run(&mut e, &agent(), "history.redo", json!({}));
    assert_eq!(o["entry"]["id"], ids[1]);
}

/// A capture of the synthetic device, whose view starts empty while it streams.
fn synthetic_capture(e: &mut Engine) -> String {
    let dev = json!({ "device": "synthetic/mix" });
    run(e, &agent(), "device.connect", dev);
    run(
        e,
        &agent(),
        "device.configure",
        json!({ "device": "synthetic/mix", "config": { "channels": [0, 1, 2], "sampleRateHz": 1e8, "samples": 200_000, "mode": "stream" } }),
    );
    let o = run(e, &agent(), "capture.start", json!({ "device": "synthetic/mix", "title": "mix" }));
    o["id"].as_str().unwrap().to_string()
}

#[test]
fn moving_the_view_of_a_capture_from_a_device_is_undone() {
    let mut e = Engine::new(EngineConfig { synthetic: true, ..EngineConfig::default() });
    let c = synthetic_capture(&mut e);
    let view = |e: &mut Engine| capture(&session(e), &c)["view"].clone();
    let empty = view(&mut e);
    assert_eq!((&empty["from"], &empty["to"]), (&json!(0), &json!(0)));
    run(&mut e, &agent(), "view.set", json!({ "capture": c, "from": 100, "to": 900 }));
    run(&mut e, &agent(), "history.undo", json!({}));
    assert_eq!(view(&mut e), empty);
    run(&mut e, &agent(), "history.redo", json!({}));
    assert_eq!(view(&mut e)["to"], 900);
    run(&mut e, &agent(), "history.undo", json!({}));
    // a marker that moves the empty view shows the whole capture around it, not one sample
    run(
        &mut e,
        &agent(),
        "marker.add",
        json!({ "capture": c, "at": 150_000, "label": "here", "moveView": true }),
    );
    let moved = view(&mut e);
    assert_eq!((&moved["from"], &moved["to"]), (&json!(0), &json!(200_000)));
}

#[test]
fn undoing_a_marker_that_moved_the_view_moves_it_back() {
    let mut e = Engine::new(EngineConfig::default());
    let c = open(&mut e, "3_I2C_bus.demo");
    run(&mut e, &agent(), "view.set", json!({ "capture": c, "from": 100, "to": 5000 }));
    let before = capture(&session(&mut e), &c).clone();
    run(
        &mut e,
        &agent(),
        "marker.add",
        json!({ "capture": c, "at": 1_000_000, "label": "x", "moveView": true }),
    );
    let after = capture(&session(&mut e), &c).clone();
    assert_ne!(after["view"], before["view"]);
    run(&mut e, &agent(), "history.undo", json!({}));
    assert_eq!(capture(&session(&mut e), &c)["view"], before["view"]);
    assert!(capture(&session(&mut e), &c)["markers"].as_array().unwrap().is_empty());
    run(&mut e, &agent(), "history.redo", json!({}));
    assert_eq!(capture(&session(&mut e), &c)["view"], after["view"]);
    // a view to go back to must fit the capture
    let m = after["markers"][0]["id"].clone();
    let (code, _) = fail(
        &mut e,
        &agent(),
        "marker.remove",
        json!({ "capture": c, "marker": m, "view": { "from": 5, "to": 1 } }),
    );
    assert_eq!(code, ErrorCode::InvalidInput);
}

#[test]
fn undo_brings_the_tab_that_was_in_front_back() {
    let mut e = Engine::new(EngineConfig::default());
    let a = open(&mut e, "1_UART_easy.demo");
    let b = open(&mut e, "3_I2C_bus.demo");
    let front = |e: &mut Engine| session(e)["active"].clone();
    assert_eq!(front(&mut e), b);
    // opening a third file and undoing it: the second is in front again, not the first
    run(&mut e, &agent(), "file.open", json!({ "path": fixtures().join("captures/mystery_C.demo") }));
    run(&mut e, &agent(), "history.undo", json!({}));
    assert_eq!(front(&mut e), b);
    run(&mut e, &agent(), "history.redo", json!({}));
    let c = front(&mut e);
    assert_ne!(c, b);
    // an agent bringing a tab to the front, undone
    run(&mut e, &agent(), "view.set", json!({ "capture": a, "activate": true }));
    assert_eq!(front(&mut e), a);
    run(&mut e, &agent(), "history.undo", json!({}));
    assert_eq!(front(&mut e), c);
    // the tab that was in front was closed since: the undo works, and the tab stays
    run(&mut e, &agent(), "view.set", json!({ "capture": a, "activate": true }));
    run(&mut e, &agent(), "capture.close", json!({ "capture": c }));
    run(&mut e, &agent(), "history.undo", json!({}));
    assert_eq!(front(&mut e), a);
}

#[test]
fn a_device_command_that_fails_takes_no_lease() {
    let mut e = Engine::new(EngineConfig { synthetic: true, ..EngineConfig::default() });
    let rx = e.subscribe();
    let (code, _) = fail(&mut e, &agent(), "capture.stop", json!({ "device": "synthetic/mix" }));
    assert_eq!(code, ErrorCode::InvalidInput);
    let (code, _) = fail(
        &mut e,
        &agent(),
        "device.configure",
        json!({ "device": "synthetic/mix", "config": { "channels": [0], "sampleRateHz": 1e8, "samples": 10, "mode": "stream" } }),
    );
    assert_eq!(code, ErrorCode::InvalidInput, "not connected");
    let s = session(&mut e);
    let d = s["devices"].as_array().unwrap().iter().find(|d| d["info"]["id"] == "synthetic/mix").unwrap();
    assert!(d["holder"].is_null(), "{d}");
    // subscribers hear that the lease went back
    let last = rx.try_iter().filter(|x| matches!(x, Event::LeaseChanged { .. })).last();
    assert!(matches!(last, Some(Event::LeaseChanged { holder: None, .. })), "{last:?}");
    // the person can still use the device
    run(&mut e, &Actor::User, "device.connect", json!({ "device": "synthetic/mix" }));
}

#[test]
fn a_blank_title_is_no_title() {
    let mut e = Engine::new(EngineConfig::default());
    let o = run(
        &mut e,
        &agent(),
        "file.open",
        json!({ "path": fixtures().join("captures/1_UART_easy.demo"), "title": "  " }),
    );
    assert_eq!(o["capture"]["title"], "1_UART_easy.demo");
    let c = o["capture"]["id"].clone();
    // so renaming it can be undone
    run(&mut e, &agent(), "capture.rename", json!({ "capture": c, "title": "Mine" }));
    run(&mut e, &agent(), "history.undo", json!({}));
    assert_eq!(capture(&session(&mut e), c.as_str().unwrap())["title"], "1_UART_easy.demo");
}

#[test]
fn renaming_a_channel_renames_it_in_what_its_decoders_decoded() {
    let mut e = Engine::new(EngineConfig::default());
    let c = open(&mut e, "1_UART_easy.demo");
    run(
        &mut e,
        &agent(),
        "decoder.add",
        json!({ "capture": c, "protocol": "uart", "roles": { "data": 0 }, "id": "u" }),
    );
    let label = |e: &mut Engine| {
        run(e, &agent(), "decoder.frames", json!({ "capture": c, "decoder": "u", "packets": true }))["packets"][0]
            ["packet"]["streams"][0]["label"]
            .clone()
    };
    let before = label(&mut e);
    run(&mut e, &agent(), "channel.rename", json!({ "capture": c, "channel": 0, "name": "MODEM" }));
    assert_eq!(label(&mut e), "MODEM");
    // removed and brought back, it decodes as it did
    run(&mut e, &agent(), "decoder.remove", json!({ "capture": c, "decoder": "u" }));
    run(&mut e, &agent(), "history.undo", json!({}));
    assert_eq!(label(&mut e), "MODEM");
    run(&mut e, &agent(), "history.undo", json!({}));
    assert_eq!(label(&mut e), before);
}

#[test]
fn closing_a_capture_does_not_stop_undo_at_what_was_done_to_it() {
    let mut e = Engine::new(EngineConfig::default());
    let a = open(&mut e, "1_UART_easy.demo");
    let b = open(&mut e, "3_I2C_bus.demo");
    let name = |e: &mut Engine| capture(&session(e), &a)["channels"][0]["name"].clone();
    let first = name(&mut e);
    run(&mut e, &agent(), "channel.rename", json!({ "capture": a, "channel": 0, "name": "X" }));
    run(&mut e, &agent(), "channel.rename", json!({ "capture": b, "channel": 1, "name": "Y" }));
    run(&mut e, &agent(), "channel.rename", json!({ "capture": b, "channel": 1, "name": "Z" }));
    run(&mut e, &agent(), "history.undo", json!({}));
    run(&mut e, &agent(), "capture.close", json!({ "capture": b }));
    // what was done to the closed capture is skipped; the change before it is undone
    run(&mut e, &agent(), "history.undo", json!({}));
    assert_eq!(name(&mut e), first);
    let (code, msg) = fail(&mut e, &agent(), "history.undo", json!({}));
    assert_eq!(code, ErrorCode::NotFound, "{msg}");
    let s = session(&mut e);
    let on_b: Vec<&Value> =
        s["recent"].as_array().unwrap().iter().filter(|h| h["done"]["input"]["capture"] == b).collect();
    assert_eq!(on_b.len(), 3, "the two renames and the close");
    for h in on_b {
        assert!(h["inverse"].is_null(), "{h}");
    }
    let renamed = s["recent"].as_array().unwrap().iter().find(|h| h["done"]["input"]["name"] == "Y").unwrap();
    assert!(renamed["neverBecause"].as_str().unwrap().contains("was closed"), "{renamed}");
}
