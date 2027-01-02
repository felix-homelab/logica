//! A model-based test of the undo history (ADR 0008; `docs/development/testing.md`, "Engine and
//! API"). Random sequences of commands run through the command API, as an agent, on a capture from
//! the synthetic device and on files opened along the way. The model is the list of session states
//! the history passes through:
//!
//! - undoing every command comes back to the first state, redoing every one to the last;
//! - undo and redo mixed with new commands keep the history consistent, and a new command after an
//!   undo discards the redo tail;
//! - a command that fails changes neither the session nor the history;
//! - the device's commands are refused to anyone but the holder of its lease, and the commands only
//!   the person may run are refused to an agent.
//!
//! `LOGICA_UNDO_CASES` cases (default 16) of `LOGICA_UNDO_STEPS` steps (default 40), or as many
//! cases as fit in `LOGICA_UNDO_SECONDS`; `LOGICA_UNDO_SEED` runs one case again, and
//! `LOGICA_UNDO_FIRST` is the seed of the first case. A failing case prints its seed and every
//! command it ran. A soak of an hour:
//!
//! ```text
//! LOGICA_UNDO_SECONDS=3600 LOGICA_UNDO_STEPS=200 \
//!     cargo test --release -p logica-engine --test undo_model -- --nocapture
//! ```

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use logica_engine::commands::COMMANDS;
use logica_engine::contract::Undo;
use logica_engine::{Actor, CommandError, Engine, EngineConfig, ErrorCode, Invocation};
use logica_protocols::synth::{Lane, UartOptions, make_capture, uart_send};

/// How the model treats a command that changes something.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    /// Recorded with its inverse: the model follows it through undo and redo.
    Undoable,
    /// Recorded, but cannot be undone: the redo tail is gone, and the model goes on from the state
    /// it leaves.
    Barrier,
    /// Only the person may run it: an agent is refused, and nothing changes.
    PersonOnly,
    /// The history itself.
    History,
}

/// Every command that is not a query, and how the model treats it. A command added to the engine
/// fails [`every_mutating_command_is_in_the_model`] until it is here and generated below.
const MUTATING: &[(&str, Kind)] = &[
    ("file.open", Kind::Undoable),
    ("capture.rename", Kind::Undoable),
    ("capture.wholePackets", Kind::Undoable),
    ("lease.take", Kind::Undoable),
    ("lease.release", Kind::Undoable),
    ("channel.rename", Kind::Undoable),
    ("channel.colour", Kind::Undoable),
    ("channel.group", Kind::Undoable),
    ("channel.hide", Kind::Undoable),
    ("view.set", Kind::Undoable),
    ("decoder.add", Kind::Undoable),
    ("decoder.update", Kind::Undoable),
    ("decoder.remove", Kind::Undoable),
    ("analog.add", Kind::Undoable),
    ("analog.update", Kind::Undoable),
    ("analog.remove", Kind::Undoable),
    ("marker.add", Kind::Undoable),
    ("marker.update", Kind::Undoable),
    ("marker.remove", Kind::Undoable),
    ("file.save", Kind::Barrier),
    ("capture.close", Kind::Barrier),
    ("device.connect", Kind::Barrier),
    ("device.disconnect", Kind::Barrier),
    ("device.configure", Kind::Barrier),
    ("device.checkInputs", Kind::Barrier),
    ("device.reload", Kind::Barrier),
    ("capture.start", Kind::Barrier),
    ("capture.stop", Kind::Barrier),
    ("protocol.addCustom", Kind::Barrier),
    ("protocol.removeCustom", Kind::Barrier),
    ("analog.export", Kind::Barrier),
    ("session.pauseAgents", Kind::PersonOnly),
    ("output.set", Kind::PersonOnly),
    ("firmware.update", Kind::PersonOnly),
    ("history.undo", Kind::History),
    ("history.redo", Kind::History),
];

fn kind(command: &str) -> Kind {
    MUTATING.iter().find(|(n, _)| *n == command).map(|(_, k)| *k).unwrap_or_else(|| panic!("{command}"))
}

const DEVICE: &str = "synthetic/mix";

fn agent() -> Actor {
    Actor::Agent("model".into())
}

fn other() -> Actor {
    Actor::Agent("other".into())
}

/// A ring capture that lost its first chunk in the middle of a UART line, with a decoder on it
/// that knows where the next one begins.
fn ring_file(dir: &Path) -> PathBuf {
    let rate = 1e7;
    let mut tx = Lane::high(rate);
    for k in 0..4 {
        uart_send(&mut tx, 0.9 + 0.7 * f64::from(k), &[0x55; 500], UartOptions::baud(1e4));
    }
    let g = make_capture("ring", rate, 4.0, vec![(0, "TX", tx)]);
    let mut store = g.store().unwrap();
    let first = store.drop_before(1 << 24);
    assert_eq!(first, 1 << 24);
    let (roles, settings) = (json!({ "data": 0 }), json!({ "baud": 1e4 }));
    let session = json!({
        "decoders": { "uart-1": { "protocol": "uart", "name": "UART", "roles": roles, "settings": settings } },
        "markers": [], "groups": {}, "hidden": [],
        "wholePackets": { "on": true, "starts": [
            { "protocol": "uart", "roles": roles, "settings": settings, "at": 23_000_000 - 1000, "whole": true },
        ] },
    });
    let path = dir.join("ring.lacap");
    let to = logica_formats::fs::StdFile::create(&path).unwrap();
    logica_core::lacap::save_as(&store, &g.meta(), &session, &to).unwrap();
    path
}

fn fixtures() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures")
}

fn env_u64(name: &str) -> Option<u64> {
    std::env::var(name).ok().and_then(|v| v.trim().parse().ok())
}

/// splitmix64: small, fast and the same everywhere.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    fn below(&mut self, n: u64) -> u64 {
        if n == 0 { 0 } else { self.next() % n }
    }
    fn chance(&mut self, percent: u64) -> bool {
        self.below(100) < percent
    }
    fn pick<'a, T>(&mut self, xs: &'a [T]) -> &'a T {
        &xs[usize::try_from(self.below(xs.len() as u64)).unwrap_or(0)]
    }
    fn some<T>(&mut self, percent: u64, v: impl FnOnce(&mut Self) -> T) -> Option<T> {
        if self.chance(percent) { Some(v(self)) } else { None }
    }
}

/// How often each command was run and how often it worked, over all cases.
type Coverage = BTreeMap<String, (u64, u64)>;

struct Case<'a> {
    rng: Rng,
    e: Engine,
    log: &'a RefCell<Vec<String>>,
    cover: &'a RefCell<Coverage>,
    dir: PathBuf,
    /// The session states the model passes through; `states[pos]` is the session now.
    states: Vec<Value>,
    /// `entries[k]` is the history entry that leads from `states[k]` to `states[k + 1]`.
    entries: Vec<u64>,
    pos: usize,
    /// Entries whose redo a newer command discarded.
    dropped: Vec<u64>,
    /// Entries that cannot be undone.
    nevers: Vec<u64>,
    /// Whether entries before the last barrier can still be undone (the model's undo stops there).
    older: bool,
    /// Whether this case runs barriers at all; without them the history grows long.
    barriers: bool,
    /// `.lacap` files saved in this case, to open again.
    saved: Vec<PathBuf>,
    n: u64,
}

/// Where two values differ, as JSON paths: at most `max` lines.
fn diff(a: &Value, b: &Value, path: &str, out: &mut Vec<String>, max: usize) {
    if out.len() >= max || a == b {
        return;
    }
    match (a, b) {
        (Value::Object(x), Value::Object(y)) => {
            for k in x.keys().chain(y.keys().filter(|k| !x.contains_key(*k))) {
                let (p, q) = (x.get(k).unwrap_or(&Value::Null), y.get(k).unwrap_or(&Value::Null));
                diff(p, q, &format!("{path}.{k}"), out, max);
            }
        }
        (Value::Array(x), Value::Array(y)) if x.len() == y.len() => {
            for (i, (p, q)) in x.iter().zip(y).enumerate() {
                diff(p, q, &format!("{path}[{i}]"), out, max);
            }
        }
        _ => {
            let short = |v: &Value| {
                let s = v.to_string();
                if s.len() > 300 { format!("{}…", &s[..s.floor_char_boundary(300)]) } else { s }
            };
            out.push(format!("{path}: expected {} but is {}", short(a), short(b)));
        }
    }
}

fn short(v: &Value) -> String {
    let s = v.to_string();
    if s.len() > 400 { format!("{}…", &s[..s.floor_char_boundary(400)]) } else { s }
}

impl Case<'_> {
    fn fail(&self, why: &str) -> ! {
        panic!("{why}");
    }

    fn exec(&mut self, actor: &Actor, command: &str, input: Value) -> Result<Value, CommandError> {
        let line = format!("{} {command} {}", actor_name(actor), short(&input));
        let r = self.e.execute(actor, &Invocation { command: command.into(), input });
        let outcome = match &r {
            Ok(_) => "ok".to_string(),
            Err(x) => format!("{:?}: {}", x.code, x.message),
        };
        self.log.borrow_mut().push(format!("{line} -> {outcome}"));
        let mut cover = self.cover.borrow_mut();
        let c = cover.entry(command.to_string()).or_default();
        c.0 += 1;
        c.1 += u64::from(r.is_ok());
        r
    }

    /// A query the model relies on: it must work.
    fn read(&mut self, command: &str, input: Value) -> Value {
        self.e
            .execute(&Actor::User, &Invocation { command: command.into(), input })
            .unwrap_or_else(|x| self.fail(&format!("{command} failed: {}", x.message)))
    }

    /// The whole history, oldest first.
    fn history(&mut self) -> Vec<Value> {
        let h = self.read("history.list", json!({ "limit": 1_000_000 }));
        let mut v = h["entries"].as_array().cloned().unwrap_or_default();
        v.reverse();
        v
    }

    /// The session as its read commands show it: every capture with its channels, decoders (with
    /// what they decoded), virtual analog channels, markers and view; the devices and leases.
    /// The revision, the history and whether a capture is saved move on and are left out.
    fn snapshot(&mut self) -> Value {
        let mut s = self.read("session.get", json!({}));
        let o = s.as_object_mut().expect("an object");
        o.remove("revision");
        o.remove("recent");
        let ids: Vec<(String, Vec<String>)> = o["captures"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| {
                let ds = c["decoders"].as_array().unwrap();
                (
                    c["id"].as_str().unwrap().to_string(),
                    ds.iter().map(|d| d["id"].as_str().unwrap().into()).collect(),
                )
            })
            .collect();
        let mut decoded = BTreeMap::new();
        for (c, ds) in ids {
            for d in ds {
                let f = self.read("decoder.frames", json!({ "capture": c, "decoder": d, "limit": 40 }));
                let p = self.read(
                    "decoder.frames",
                    json!({ "capture": c, "decoder": d, "packets": true, "limit": 10 }),
                );
                decoded.insert(format!("{c}/{d}"), json!({ "frames": f, "packets": p }));
            }
        }
        for c in s["captures"].as_array_mut().unwrap() {
            c.as_object_mut().unwrap().remove("unsaved");
        }
        s["decoded"] = json!(decoded);
        s
    }

    fn expect_state(&mut self, expected: &Value, what: &str) {
        let now = self.snapshot();
        if &now != expected {
            let mut d = Vec::new();
            diff(expected, &now, "session", &mut d, 25);
            self.fail(&format!("{what}: the session is not as expected:\n  {}", d.join("\n  ")));
        }
    }

    /// The session and the history are as they were.
    fn expect_untouched(&mut self, history: &[Value], what: &str) {
        let expected = self.states[self.pos].clone();
        self.expect_state(&expected, what);
        let h = self.history();
        if h != history {
            let mut d = Vec::new();
            diff(&json!(history), &json!(h), "history", &mut d, 10);
            self.fail(&format!("{what}: the history changed:\n  {}", d.join("\n  ")));
        }
    }

    /// The flags of every entry the model knows.
    fn check_history(&mut self) {
        let h = self.history();
        for w in h.windows(2) {
            if w[0]["id"].as_u64() >= w[1]["id"].as_u64() {
                self.fail(&format!("history ids out of order: {} then {}", w[0]["id"], w[1]["id"]));
            }
        }
        let by_id: BTreeMap<u64, &Value> = h.iter().map(|x| (x["id"].as_u64().unwrap(), x)).collect();
        let get = |id: u64| by_id.get(&id).copied().unwrap_or_else(|| panic!("entry {id} is gone"));
        let mut bad = Vec::new();
        for (k, id) in self.entries.iter().enumerate() {
            let x = get(*id);
            let undone = k >= self.pos;
            if x["undone"] != undone || x["discarded"] != false || x["inverse"].is_null() {
                bad.push(format!(
                    "entry {id} should be undone={undone}, not discarded, with an inverse: {x}"
                ));
            }
            if x["actor"] != actor_name(&agent()) {
                bad.push(format!("entry {id} is not the agent's: {x}"));
            }
        }
        for id in &self.dropped {
            let x = get(*id);
            if x["undone"] != true || x["discarded"] != true {
                bad.push(format!("entry {id} should be undone and discarded: {x}"));
            }
        }
        for id in &self.nevers {
            let x = get(*id);
            if !x["inverse"].is_null() || !x["neverBecause"].is_string() || x["undone"] != false {
                bad.push(format!("entry {id} cannot be undone and should say why: {x}"));
            }
        }
        if !bad.is_empty() {
            self.fail(&bad.join("\n"));
        }
    }

    /// Runs a command as the model's agent and follows it.
    fn model(&mut self, command: &str, input: Value) {
        let k = kind(command);
        let before = self.history();
        let r = self.exec(&agent(), command, input);
        if k == Kind::PersonOnly {
            match &r {
                Err(x) if x.code == ErrorCode::NotAllowed => {}
                other => self.fail(&format!("{command} by an agent should be refused: {other:?}")),
            }
        }
        match r {
            Err(_) => self.expect_untouched(&before, &format!("{command} failed")),
            Ok(_) => {
                let after = self.history();
                if after.len() == before.len() {
                    // done without an entry: it must not have changed anything
                    self.expect_untouched(&before, &format!("{command} left no entry"));
                    return;
                }
                if after.len() != before.len() + 1 {
                    self.fail(&format!("{command} added {} entries", after.len() - before.len()));
                }
                let x = after.last().unwrap().clone();
                let id = x["id"].as_u64().unwrap();
                if x["actor"] != actor_name(&agent()) || x["done"]["command"] != command {
                    self.fail(&format!("the new entry is not {command} by the agent: {x}"));
                }
                // the agent's redo tail is gone
                self.dropped.extend(self.entries.drain(self.pos..));
                self.states.truncate(self.pos + 1);
                let now = self.snapshot();
                if x["inverse"].is_null() {
                    if !x["neverBecause"].is_string() {
                        self.fail(&format!("{command} cannot be undone but does not say why: {x}"));
                    }
                    if k == Kind::Undoable && command != "lease.take" {
                        self.fail(&format!("{command} should be undoable: {x}"));
                    }
                    self.nevers.push(id);
                    self.older |= self.pos > 0;
                    self.states = vec![now];
                    self.entries.clear();
                    self.pos = 0;
                } else {
                    if k != Kind::Undoable || !x["neverBecause"].is_null() {
                        self.fail(&format!("{command} has an inverse but should not: {x}"));
                    }
                    self.states.push(now);
                    self.entries.push(id);
                    self.pos += 1;
                }
            }
        }
        self.check_history();
    }

    /// A command that must be refused with `code`, changing nothing.
    fn refused(&mut self, actor: &Actor, command: &str, input: Value, code: ErrorCode) {
        let before = self.history();
        match self.exec(actor, command, input) {
            Err(x) if x.code == code => {}
            other => self.fail(&format!(
                "{command} by {} should be refused with {code:?}: {other:?}",
                actor_name(actor)
            )),
        }
        self.expect_untouched(&before, &format!("{command} was refused"));
    }

    fn undo(&mut self, by_id: bool) {
        if self.pos == 0 {
            if self.older {
                // it would undo an entry before the last barrier, which the model does not follow
                return;
            }
            self.refused(&agent(), "history.undo", json!({}), ErrorCode::NotFound);
            return;
        }
        let before = self.history();
        let input = if by_id { json!({ "entry": self.entries[self.pos - 1] }) } else { json!({}) };
        if let Err(x) = self.exec(&agent(), "history.undo", input) {
            let what = format!("undo of entry {} failed: {}", self.entries[self.pos - 1], x.message);
            self.fail(&what);
        }
        self.pos -= 1;
        let expected = self.states[self.pos].clone();
        self.expect_state(&expected, "after an undo");
        if self.history().len() != before.len() {
            self.fail("an undo added a history entry");
        }
        self.check_history();
    }

    fn redo(&mut self, by_id: bool) {
        if self.pos == self.entries.len() {
            self.refused(&agent(), "history.redo", json!({}), ErrorCode::NotFound);
            return;
        }
        let before = self.history();
        let input = if by_id { json!({ "entry": self.entries[self.pos] }) } else { json!({}) };
        if let Err(x) = self.exec(&agent(), "history.redo", input) {
            let what = format!("redo of entry {} failed: {}", self.entries[self.pos], x.message);
            self.fail(&what);
        }
        self.pos += 1;
        let expected = self.states[self.pos].clone();
        self.expect_state(&expected, "after a redo");
        if self.history().len() != before.len() {
            self.fail("a redo added a history entry");
        }
        self.check_history();
    }

    /// Undo and redo of entries that cannot be: each is refused and changes nothing.
    fn bad_history(&mut self) {
        let mut tries: Vec<(&str, Value, ErrorCode)> = vec![
            ("history.undo", json!({ "entry": 1_000_000_000u64 }), ErrorCode::NotFound),
            ("history.redo", json!({ "entry": 1_000_000_000u64 }), ErrorCode::NotFound),
            ("history.undo", json!({ "entry": "one" }), ErrorCode::InvalidInput),
        ];
        if let Some(&id) = self.dropped.last() {
            tries.push(("history.undo", json!({ "entry": id }), ErrorCode::InvalidInput));
            tries.push(("history.redo", json!({ "entry": id }), ErrorCode::NotUndoable));
        }
        if let Some(&id) = self.nevers.last() {
            tries.push(("history.undo", json!({ "entry": id }), ErrorCode::NotUndoable));
        }
        if self.pos > 0 {
            tries.push((
                "history.redo",
                json!({ "entry": self.entries[self.pos - 1] }),
                ErrorCode::InvalidInput,
            ));
        }
        if self.pos < self.entries.len() {
            tries.push(("history.undo", json!({ "entry": self.entries[self.pos] }), ErrorCode::InvalidInput));
        }
        let k = usize::try_from(self.rng.below(tries.len() as u64)).unwrap();
        let (command, input, code) = tries.swap_remove(k);
        self.refused(&agent(), command, input, code);
    }

    // ---------------------------------------------------------------- what the session holds now

    fn cur(&self) -> &Value {
        &self.states[self.pos]
    }

    fn captures(&self) -> Vec<Value> {
        self.cur()["captures"].as_array().cloned().unwrap_or_default()
    }

    fn holder(&self) -> Value {
        self.cur()["devices"]
            .as_array()
            .and_then(|d| d.iter().find(|d| d["info"]["id"] == DEVICE))
            .map_or(Value::Null, |d| d["holder"].clone())
    }

    fn ids(list: &Value) -> Vec<String> {
        list.as_array()
            .map(|l| l.iter().filter_map(|x| x["id"].as_str().map(String::from)).collect())
            .unwrap_or_default()
    }

    fn name(&mut self) -> String {
        self.n += 1;
        let base =
            *self.rng.pick(&["bus", "Clock", "Ω line", "", "  ", "A rather long name for a channel", "x"]);
        format!("{base}{}", if self.rng.chance(50) { self.n.to_string() } else { String::new() })
    }

    fn channel(&mut self, c: &Value) -> u32 {
        if self.rng.chance(6) {
            return 77;
        }
        let chans: Vec<u32> = c["channels"]
            .as_array()
            .unwrap()
            .iter()
            .map(|x| u32::try_from(x["index"].as_u64().unwrap()).unwrap())
            .collect();
        *self.rng.pick(&chans)
    }

    fn sample(&mut self, c: &Value) -> u64 {
        let n = c["sampleCount"].as_u64().unwrap_or(0);
        if self.rng.chance(4) { n + self.rng.below(10) } else { self.rng.below(n.max(1)) }
    }

    // ---------------------------------------------------------------- generating commands

    fn step(&mut self) {
        let caps = self.captures();
        if caps.is_empty() {
            return self.open_file();
        }
        let c = self.rng.pick(&caps).clone();
        let cid = c["id"].as_str().unwrap().to_string();
        let r = self.rng.below(if self.barriers { 112 } else { 100 });
        match r {
            0..=11 => {
                let by_id = self.rng.chance(25);
                self.undo(by_id);
            }
            12..=18 => {
                let by_id = self.rng.chance(25);
                self.redo(by_id);
            }
            19..=21 => self.bad_history(),
            22..=24 if self.rng.chance(50) => {
                // refused, with the reason, for a capture that is no ring
                let on = self.rng.chance(50);
                self.model("capture.wholePackets", json!({ "capture": cid, "on": on }));
            }
            22..=24 => {
                let title =
                    if self.rng.chance(10) { "   ".to_string() } else { format!("Capture {}", self.name()) };
                let cap = if self.rng.chance(5) { "c999".to_string() } else { cid };
                self.model("capture.rename", json!({ "capture": cap, "title": title }));
            }
            25..=28 => {
                let ch = self.channel(&c);
                let name = self.name();
                self.model("channel.rename", json!({ "capture": cid, "channel": ch, "name": name }));
            }
            29..=32 => {
                let ch = self.channel(&c);
                let colour = match self.rng.below(6) {
                    0 => Value::Null,
                    1 => json!("red"),
                    2 => json!("#12345"),
                    _ => json!(format!("#{:06x}", self.rng.below(0x100_0000))),
                };
                self.model("channel.colour", json!({ "capture": cid, "channel": ch, "colour": colour }));
            }
            33..=36 => self.group(&c),
            37..=40 => {
                let ch = self.channel(&c);
                let hidden = self.rng.chance(60);
                self.model("channel.hide", json!({ "capture": cid, "channel": ch, "hidden": hidden }));
            }
            41..=45 => self.view(&c),
            46..=50 => self.marker_add(&c),
            51..=54 => self.marker_update(&c),
            55..=57 => {
                let ms = Self::ids(&c["markers"]);
                let m = if ms.is_empty() || self.rng.chance(10) {
                    "m999".into()
                } else {
                    self.rng.pick(&ms).clone()
                };
                self.model("marker.remove", json!({ "capture": cid, "marker": m }));
            }
            58..=64 => self.decoder_add(&c),
            65..=69 => self.decoder_update(&c),
            70..=72 => {
                let ds = Self::ids(&c["decoders"]);
                let d = if ds.is_empty() || self.rng.chance(10) {
                    "nope".into()
                } else {
                    self.rng.pick(&ds).clone()
                };
                self.model("decoder.remove", json!({ "capture": cid, "decoder": d }));
            }
            73..=77 => self.analog_add(&c),
            78..=81 => self.analog_update(&c),
            82..=83 => {
                let ids = Self::ids(&c["analog"]);
                let a = if ids.is_empty() || self.rng.chance(10) {
                    "nope".into()
                } else {
                    self.rng.pick(&ids).clone()
                };
                self.model("analog.remove", json!({ "capture": cid, "analog": a }));
            }
            84..=85 => self.open_file(),
            86 => self.model("lease.take", json!({ "device": DEVICE })),
            87 => self.model("lease.release", json!({ "device": DEVICE })),
            88..=89 => self.person_only(),
            90..=93 => self.lease_probe(),
            94 => self.pause_probe(),
            95..=99 => self.query(&c),
            // barriers: recorded, but not undoable
            100 => {
                let path = if self.rng.chance(10) {
                    self.dir.join("not-a-capture.txt")
                } else {
                    self.n += 1;
                    self.dir.join(format!("saved-{}.lacap", self.n))
                };
                let before = self.history().len();
                self.model("file.save", json!({ "capture": cid, "path": path }));
                if self.history().len() > before {
                    self.saved.push(path);
                }
            }
            101 => self.model("capture.close", json!({ "capture": cid })),
            102 => {
                let config = self.config();
                self.model("device.configure", json!({ "device": DEVICE, "config": config }));
            }
            103..=104 => {
                let title = format!("Run {}", self.name());
                self.model("capture.start", json!({ "device": DEVICE, "title": title, "wait": true }));
            }
            105 => {
                let commands = ["capture.stop", "device.checkInputs", "device.reload"];
                let command = commands[usize::try_from(self.rng.below(3)).unwrap()];
                self.model(command, json!({ "device": DEVICE }));
            }
            106 => self.model("device.connect", json!({ "device": DEVICE })),
            107 => self.model("device.disconnect", json!({ "device": DEVICE })),
            108 => {
                let template: Value = serde_json::from_str(logica_protocols::custom::TEMPLATE_JSON).unwrap();
                self.model("protocol.addCustom", json!({ "config": template }));
            }
            109 => self.model("protocol.removeCustom", json!({ "protocol": "my-sensor" })),
            _ => {
                let ids = Self::ids(&c["analog"]);
                let a = if ids.is_empty() { "nope".into() } else { self.rng.pick(&ids).clone() };
                self.n += 1;
                let path = self.dir.join(format!("analog-{}.csv", self.n));
                self.model("analog.export", json!({ "capture": cid, "analogs": [a], "path": path }));
            }
        }
    }

    fn config(&mut self) -> Value {
        let rate = if self.rng.chance(15) { 1e6 } else { 1e8 };
        let samples = *self.rng.pick(&[200_000u64, 500_000, 1_000_000]);
        json!({ "channels": [0, 1, 2, 3, 4, 5, 6, 7], "sampleRateHz": rate, "samples": samples, "mode": "stream" })
    }

    fn open_file(&mut self) {
        let mut paths: Vec<PathBuf> = [
            "captures/1_UART_easy.demo",
            "captures/3_I2C_bus.demo",
            "captures/4_SPI_wrong_mode.demo",
            "captures/mystery_D.demo",
            "formats/sr/mixed-8ch-1mhz.sr",
            "formats/vcd/sigrok-mixed-8ch.vcd",
            "captures/no-such-file.demo",
            "README.md",
        ]
        .iter()
        .map(|p| fixtures().join(p))
        .collect();
        paths.extend(self.saved.iter().cloned());
        let path = self.rng.pick(&paths).clone();
        let mut input = json!({ "path": path });
        if self.rng.chance(30) {
            input["title"] = json!(self.name());
        }
        if self.rng.chance(10) {
            // an id that is taken
            if let Some(c) = self.captures().first() {
                input["id"] = c["id"].clone();
            }
        }
        self.model("file.open", input);
    }

    fn group(&mut self, c: &Value) {
        let cid = c["id"].as_str().unwrap();
        let name = self.rng.pick(&["I2C", "SPI", "bus", "Data"]).to_string();
        if self.rng.chance(15) {
            let mut all = serde_json::Map::new();
            for _ in 0..self.rng.below(3) {
                let g = self.rng.pick(&["A", "B", "C"]).to_string();
                let chans: Vec<u32> = (0..1 + self.rng.below(3)).map(|_| self.channel(c)).collect();
                all.insert(g, json!(chans));
            }
            self.model("channel.group", json!({ "capture": cid, "all": all }));
        } else if self.rng.chance(5) {
            self.model("channel.group", json!({ "capture": cid }));
        } else {
            let chans: Vec<u32> = (0..self.rng.below(4)).map(|_| self.channel(c)).collect();
            self.model("channel.group", json!({ "capture": cid, "group": name, "channels": chans }));
        }
    }

    fn view(&mut self, c: &Value) {
        let cid = c["id"].as_str().unwrap();
        let n = c["sampleCount"].as_u64().unwrap_or(1).max(2);
        let mut v = json!({ "capture": cid });
        if self.rng.chance(80) {
            let from = self.rng.below(n - 1);
            let to = if self.rng.chance(8) { from } else { from + 1 + self.rng.below(n - from) };
            v["from"] = json!(from);
            v["to"] = json!(if self.rng.chance(5) { n + 1 } else { to });
        }
        if let Some(a) = self.rng.some(40, |r| r.below(n)) {
            v["cursorA"] = json!(a);
        }
        if let Some(b) = self.rng.some(30, |r| r.below(n)) {
            v["cursorB"] = json!(b);
        }
        if let Some(s) = self.rng.some(30, |r| r.below(n)) {
            v["selection"] = json!([s, s + self.rng.below(n - s)]);
        }
        v["clearCursors"] = json!(self.rng.chance(15));
        v["clearSelection"] = json!(self.rng.chance(15));
        v["activate"] = json!(self.rng.chance(30));
        self.model("view.set", v);
    }

    fn marker_add(&mut self, c: &Value) {
        let cid = c["id"].as_str().unwrap();
        let n = c["sampleCount"].as_u64().unwrap_or(0);
        let at = self.sample(c);
        let label = self.name();
        let mut m = json!({ "capture": cid, "at": at, "label": label });
        if self.rng.chance(30) {
            m["end"] = json!(if self.rng.chance(10) {
                at.saturating_sub(1)
            } else {
                at + self.rng.below(n.saturating_sub(at) + 1)
            });
        }
        if self.rng.chance(30) {
            m["note"] = json!(self.name());
        }
        m["moveView"] = json!(self.rng.chance(30));
        if self.rng.chance(10) {
            let ms = Self::ids(&c["markers"]);
            self.n += 1;
            m["id"] = json!(if ms.is_empty() || self.rng.chance(50) {
                format!("pin{}", self.n)
            } else {
                self.rng.pick(&ms).clone()
            });
        }
        if self.rng.chance(10) {
            // honoured for the person only
            m["by"] = json!("user");
        }
        self.model("marker.add", m);
    }

    fn marker_update(&mut self, c: &Value) {
        let cid = c["id"].as_str().unwrap();
        let ms = Self::ids(&c["markers"]);
        let mk = if ms.is_empty() || self.rng.chance(8) { "m999".into() } else { self.rng.pick(&ms).clone() };
        let mut m = json!({ "capture": cid, "marker": mk });
        if self.rng.chance(40) {
            m["at"] = json!(self.sample(c));
        }
        if self.rng.chance(30) {
            m["end"] = json!(self.sample(c));
        }
        if self.rng.chance(40) {
            m["label"] = json!(self.name());
        }
        if self.rng.chance(30) {
            m["note"] = json!(self.name());
        }
        m["clearEnd"] = json!(self.rng.chance(20));
        m["clearNote"] = json!(self.rng.chance(20));
        self.model("marker.update", m);
    }

    /// Roles for a protocol: the synthetic mix's own channels mostly, else any of the capture's.
    fn roles(&mut self, c: &Value, protocol: &str) -> Value {
        let mix = c["channels"].as_array().is_some_and(|l| l.len() == 8) && self.rng.chance(70);
        let keys: &[(&str, u32)] = match protocol {
            "uart" => &[("data", 0)],
            "i2c" => &[("scl", 1), ("sda", 2)],
            "spi" => &[("clk", 3), ("cs", 4), ("mosi", 5)],
            _ => &[("signal", 6)],
        };
        let mut r = serde_json::Map::new();
        for (k, ch) in keys {
            let ch = if mix { *ch } else { self.channel(c) };
            r.insert((*k).into(), json!(ch));
        }
        Value::Object(r)
    }

    fn settings(&mut self, protocol: &str) -> Value {
        match protocol {
            "uart" => json!({ "baud": self.rng.pick(&[115_200, 9600, 1_000_000]) }),
            "i2c" => json!({ "addressFormat": self.rng.pick(&["7bit", "8bit"]) }),
            "spi" => match self.rng.below(3) {
                0 => json!({ "mode": self.rng.pick(&["0", "1", "2", "3"]) }),
                1 => json!({ "wordSize": self.rng.pick(&[8, 16]) }),
                _ => json!({ "bitOrder": self.rng.pick(&["msb", "lsb"]) }),
            },
            "pwm" => json!({ "activeLevel": self.rng.pick(&["high", "low"]) }),
            "spi-flash" => json!({ "addressBytes": self.rng.pick(&["3", "4"]) }),
            "i2c-eeprom" => json!({ "memory": self.rng.pick(&["24c02", "24c32"]) }),
            _ => json!({}),
        }
    }

    fn decoder_add(&mut self, c: &Value) {
        let cid = c["id"].as_str().unwrap();
        let decoders = c["decoders"].as_array().cloned().unwrap_or_default();
        let below: Vec<(String, String)> = decoders
            .iter()
            .map(|d| {
                (d["id"].as_str().unwrap().to_string(), d["config"]["protocol"].as_str().unwrap().to_string())
            })
            .collect();
        let mut d = if self.rng.chance(25) && !below.is_empty() {
            let (id, p) = self.rng.pick(&below).clone();
            let stacked = match p.as_str() {
                "spi" => "spi-flash",
                "i2c" => "i2c-eeprom",
                _ => *self.rng.pick(&["spi-flash", "i2c-eeprom"]),
            };
            let mut d = json!({ "capture": cid, "protocol": stacked, "input": id });
            if self.rng.chance(40) {
                d["settings"] = self.settings(stacked);
            }
            d
        } else {
            let p = *self.rng.pick(&["uart", "i2c", "spi", "pwm"]);
            let roles = self.roles(c, p);
            let mut d = json!({ "capture": cid, "protocol": p, "roles": roles });
            if self.rng.chance(50) {
                d["settings"] = self.settings(p);
            }
            d
        };
        match self.rng.below(20) {
            0 => d["protocol"] = json!("nope"),
            1 => d["input"] = json!("nope"),
            2 if !below.is_empty() => d["id"] = json!(self.rng.pick(&below).0.clone()),
            3 => {
                self.n += 1;
                d["id"] = json!(format!("dec{}", self.n));
            }
            _ => {}
        }
        if self.rng.chance(30) {
            d["name"] = json!(self.name());
        }
        if self.rng.chance(30) {
            d["dataFormat"] = json!(self.rng.pick(&["ascii", "hex", "decimal", "binary"]));
        }
        if self.rng.chance(20) {
            d["packetLine"] = json!(self.rng.chance(50));
        }
        self.model("decoder.add", d);
    }

    fn decoder_update(&mut self, c: &Value) {
        let cid = c["id"].as_str().unwrap();
        let decoders = c["decoders"].as_array().cloned().unwrap_or_default();
        if decoders.is_empty() || self.rng.chance(5) {
            return self.model("decoder.update", json!({ "capture": cid, "decoder": "nope", "name": "x" }));
        }
        let d = self.rng.pick(&decoders).clone();
        let p = d["config"]["protocol"].as_str().unwrap().to_string();
        let mut u = json!({ "capture": cid, "decoder": d["id"] });
        if self.rng.chance(50) {
            u["settings"] = self.settings(&p);
            u["replaceSettings"] = json!(self.rng.chance(20));
        }
        if self.rng.chance(15) {
            u["roles"] = self.roles(c, &p);
        }
        if self.rng.chance(30) {
            u["name"] = json!(self.name());
        }
        if self.rng.chance(30) {
            u["dataFormat"] = json!(self.rng.pick(&["ascii", "hex", "decimal", "binary"]));
        }
        if self.rng.chance(20) {
            u["packetLine"] = json!(self.rng.chance(50));
        }
        self.model("decoder.update", u);
    }

    fn scaling(&mut self, measure: bool) -> Value {
        match (measure, self.rng.below(10)) {
            (_, 0) => json!({ "kind": "range", "low": 2, "high": 2 }),
            (true, _) => json!({ "kind": "linear", "gain": self.rng.pick(&[1.0, 0.001, 2.5]), "offset": 0 }),
            (false, _) => json!({ "kind": "range", "low": 0, "high": self.rng.pick(&[100.0, 3.3, 5.0]) }),
        }
    }

    fn analog_add(&mut self, c: &Value) {
        let cid = c["id"].as_str().unwrap();
        let analog = Self::ids(&c["analog"]);
        let decoders = c["decoders"].as_array().cloned().unwrap_or_default();
        let mut a = match self.rng.below(5) {
            0 if !analog.is_empty() => {
                let x = self.rng.pick(&analog).clone();
                let y = if self.rng.chance(10) {
                    "analog-999".to_string()
                } else {
                    self.rng.pick(&analog).clone()
                };
                let expr = match self.rng.below(3) {
                    0 => json!({ "sub": [{ "channel": x }, { "channel": y }] }),
                    1 => json!({ "abs": { "channel": x } }),
                    _ => json!({ "mul": [{ "channel": x }, { "constant": 2.0 }] }),
                };
                json!({ "capture": cid, "source": "math", "roles": {}, "expression": expr,
                        "scaling": { "kind": "linear", "gain": 1 } })
            }
            1 if !decoders.is_empty() => {
                let d = self.rng.pick(&decoders).clone();
                let source = match d["config"]["protocol"].as_str() {
                    Some("spi") => "spi-adc",
                    Some("i2c") => "i2c-adc",
                    _ => "pwm",
                };
                let mut a = json!({ "capture": cid, "source": source, "roles": {}, "decoder": d["id"],
                                    "scaling": { "kind": "range", "low": 0, "high": 3.3 } });
                if source == "spi-adc" {
                    a["settings"] = json!({ "bits": 8 });
                }
                a
            }
            _ => {
                let ch = self.channel(c);
                let measure = self.rng.chance(30);
                let scaling = self.scaling(measure);
                let mut a =
                    json!({ "capture": cid, "source": "pwm", "roles": { "signal": ch }, "scaling": scaling });
                if measure {
                    a["settings"] = json!({ "measure": "frequency" });
                } else if self.rng.chance(30) {
                    a["settings"] = json!({ "activeLevel": "low" });
                }
                a
            }
        };
        if self.rng.chance(30) {
            a["name"] = json!(self.name());
        }
        if self.rng.chance(20) {
            a["style"] = json!(self.rng.pick(&["step", "line"]));
        }
        if self.rng.chance(15) {
            a["height"] = json!(self.rng.pick(&[40, 200, 800, 5]));
        }
        if self.rng.chance(5) {
            a["source"] = json!("theremin");
        }
        self.model("analog.add", a);
    }

    fn analog_update(&mut self, c: &Value) {
        let cid = c["id"].as_str().unwrap();
        let analog = c["analog"].as_array().cloned().unwrap_or_default();
        if analog.is_empty() || self.rng.chance(5) {
            return self.model("analog.update", json!({ "capture": cid, "analog": "nope", "name": "x" }));
        }
        let a = self.rng.pick(&analog).clone();
        let id = a["id"].as_str().unwrap().to_string();
        let mut u = json!({ "capture": cid, "analog": id });
        if self.rng.chance(30) {
            u["name"] = json!(self.name());
        }
        if self.rng.chance(20) {
            u["unit"] = json!(self.rng.pick(&["V", "%", "mA"]));
        }
        if self.rng.chance(20) {
            u["style"] = json!(self.rng.pick(&["step", "line"]));
        }
        if self.rng.chance(15) {
            u["height"] = json!(self.rng.pick(&[40, 300, 800, 1000]));
        }
        if self.rng.chance(25) {
            let measure = a["config"]["settings"]["measure"] == "frequency";
            u["scaling"] = self.scaling(measure);
        }
        if a["config"]["source"] == "pwm" && self.rng.chance(30) {
            u["settings"] = json!({ "activeLevel": self.rng.pick(&["high", "low"]) });
            u["replaceSettings"] = json!(self.rng.chance(20));
        }
        if a["config"]["source"] == "math" && self.rng.chance(40) {
            let ids = Self::ids(&c["analog"]);
            let x = self.rng.pick(&ids).clone();
            u["expression"] = json!({ "neg": { "channel": x } });
        }
        if self.rng.chance(5) {
            u["source"] = json!("theremin");
        }
        self.model("analog.update", u);
    }

    /// Commands only the person may run, tried by the agent.
    fn person_only(&mut self) {
        match self.rng.below(3) {
            0 => self.model(
                "output.set",
                json!({ "device": DEVICE, "output": { "index": 0, "enabled": true, "frequencyHz": 1000.0, "dutyPercent": 50.0 } }),
            ),
            1 => self.model("session.pauseAgents", json!({ "paused": true })),
            _ => self.model("firmware.update", json!({ "device": DEVICE, "path": self.dir.join("no.bin") })),
        }
    }

    /// While the agent holds the device, another agent and the person are refused its commands.
    fn lease_probe(&mut self) {
        if self.holder() != actor_name(&agent()) {
            return;
        }
        let device = json!({ "device": DEVICE });
        let config = json!({ "device": DEVICE, "config": { "channels": [0], "sampleRateHz": 1e8, "samples": 1000, "mode": "stream" } });
        let start = json!({ "device": DEVICE, "wait": true });
        let output = json!({ "device": DEVICE, "output": { "index": 0, "enabled": false, "frequencyHz": 1000.0, "dutyPercent": 50.0 } });
        let tries: Vec<(Actor, &str, Value, ErrorCode)> = vec![
            (other(), "device.configure", config.clone(), ErrorCode::Busy),
            (other(), "capture.start", start.clone(), ErrorCode::Busy),
            (other(), "device.checkInputs", device.clone(), ErrorCode::Busy),
            (Actor::User, "device.reload", device.clone(), ErrorCode::Busy),
            (other(), "capture.stop", device.clone(), ErrorCode::Busy),
            (other(), "device.connect", device.clone(), ErrorCode::Busy),
            (other(), "device.disconnect", device.clone(), ErrorCode::Busy),
            (other(), "lease.take", device.clone(), ErrorCode::Busy),
            (other(), "lease.release", device.clone(), ErrorCode::Busy),
            (other(), "output.set", output.clone(), ErrorCode::NotAllowed),
            (Actor::User, "device.configure", config, ErrorCode::Busy),
            (Actor::User, "capture.start", start, ErrorCode::Busy),
            (Actor::User, "capture.stop", device.clone(), ErrorCode::Busy),
            (Actor::User, "device.disconnect", device, ErrorCode::Busy),
            (Actor::User, "output.set", output, ErrorCode::Busy),
        ];
        let k = usize::try_from(self.rng.below(tries.len() as u64)).unwrap();
        let (actor, command, input, code) = tries[k].clone();
        self.refused(&actor, command, input, code);
    }

    /// The person stops agents' actions: the agent's device commands are refused until they let
    /// agents act again. The person's two entries change nothing the model follows.
    fn pause_probe(&mut self) {
        let before = self.history();
        if let Err(x) = self.exec(&Actor::User, "session.pauseAgents", json!({ "paused": true })) {
            self.fail(&format!("the person could not pause agents: {}", x.message));
        }
        let paused = self.history();
        if paused.len() != before.len() + 1 {
            self.fail("pausing agents should be one entry");
        }
        let config = self.config();
        for (command, input) in [
            ("device.configure", json!({ "device": DEVICE, "config": config })),
            ("capture.start", json!({ "device": DEVICE, "wait": true })),
            ("device.disconnect", json!({ "device": DEVICE })),
        ] {
            match self.exec(&agent(), command, input) {
                Err(x) if x.code == ErrorCode::NotAllowed => {}
                other => self.fail(&format!("{command} while agents are paused: {other:?}")),
            }
            if self.history() != paused {
                self.fail(&format!("{command} while agents are paused changed the history"));
            }
        }
        if let Err(x) = self.exec(&Actor::User, "session.pauseAgents", json!({ "paused": false })) {
            self.fail(&format!("the person could not resume agents: {}", x.message));
        }
        let after = self.history();
        if after.len() != before.len() + 2 || after[..before.len()] != before[..] {
            self.fail("pausing and resuming agents should add two entries of the person and change no other");
        }
        let expected = self.states[self.pos].clone();
        self.expect_state(&expected, "after pausing and resuming agents");
        self.check_history();
    }

    /// A query changes neither the session nor the history, whether it works or not.
    fn query(&mut self, c: &Value) {
        let cid = c["id"].as_str().unwrap();
        let n = c["sampleCount"].as_u64().unwrap_or(1).max(1);
        let ds = Self::ids(&c["decoders"]);
        let an = Self::ids(&c["analog"]);
        let d = ds.first().cloned().unwrap_or_else(|| "nope".into());
        let a = an.first().cloned().unwrap_or_else(|| "nope".into());
        let ch = self.channel(c);
        let (command, input) = match self.rng.below(12) {
            0 => ("session.get", json!({})),
            1 => ("device.list", json!({})),
            2 => ("waveform.get", json!({ "capture": cid, "from": 0, "to": n, "buckets": 500 })),
            3 => ("decoder.frames", json!({ "capture": cid, "decoder": d, "explain": true, "limit": 5 })),
            4 => ("decoder.stacks", json!({ "capture": cid, "decoder": d })),
            5 => ("analog.stats", json!({ "capture": cid, "analog": a })),
            6 => {
                ("analog.values", json!({ "capture": cid, "analog": a, "from": 0, "to": n, "buckets": 100 }))
            }
            7 => ("measure.stats", json!({ "capture": cid, "channel": ch })),
            8 => ("search.run", json!({ "capture": cid, "query": "rising CH0" })),
            9 => ("render", json!({ "capture": cid, "width": 320 })),
            10 => ("analog.at", json!({ "capture": cid, "at": [0, n / 2] })),
            _ => ("analysis.detect", json!({ "capture": cid })),
        };
        let before = self.history();
        let _ = self.exec(&agent(), command, input);
        self.expect_untouched(&before, &format!("the query {command}"));
    }
}

fn actor_name(a: &Actor) -> Value {
    serde_json::to_value(a).unwrap()
}

/// One case: a fresh engine with a capture from the synthetic device, `steps` random commands,
/// then every command of the last stretch undone, redone, and undone again by entry id.
fn run_case(seed: u64, steps: u64, log: &RefCell<Vec<String>>, cover: &RefCell<Coverage>) {
    let dir = std::env::temp_dir().join(format!("logica-undo-model-{}-{seed}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut rng = Rng(seed);
    let barriers = rng.chance(50);
    let mut case = Case {
        rng,
        e: Engine::new(EngineConfig { synthetic: true, ..EngineConfig::default() }),
        log,
        cover,
        dir: dir.clone(),
        states: Vec::new(),
        entries: Vec::new(),
        pos: 0,
        dropped: Vec::new(),
        nevers: Vec::new(),
        older: false,
        barriers,
        saved: Vec::new(),
        n: 0,
    };
    let samples = *case.rng.pick(&[200_000u64, 1_000_000]);
    for (command, input) in [
        ("device.connect", json!({ "device": DEVICE })),
        (
            "device.configure",
            json!({ "device": DEVICE, "config": { "channels": [0, 1, 2, 3, 4, 5, 6, 7], "sampleRateHz": 1e8, "samples": samples, "mode": "stream" } }),
        ),
        ("capture.start", json!({ "device": DEVICE, "title": "mix", "wait": true })),
    ] {
        if let Err(x) = case.exec(&agent(), command, input) {
            case.fail(&format!("setting up: {command}: {}", x.message));
        }
    }
    let start = case.snapshot();
    case.nevers = case.history().iter().filter_map(|x| x["id"].as_u64()).collect();
    case.states = vec![start];
    case.check_history();
    if case.rng.chance(50) {
        let path = ring_file(&case.dir);
        case.model("file.open", json!({ "path": path, "title": "ring" }));
        let ring = case.captures().into_iter().find(|c| c["title"] == "ring").unwrap();
        assert_eq!(ring["wholePackets"], true, "{ring}");
    }
    for _ in 0..steps {
        case.step();
    }
    log.borrow_mut().push("-- undo everything, redo everything, undo everything by entry id".into());
    while case.pos > 0 {
        case.undo(false);
    }
    case.undo(false);
    while case.pos < case.entries.len() {
        case.redo(false);
    }
    case.redo(false);
    while case.pos > 0 {
        case.undo(true);
    }
    // before the last barrier: undo goes on until nothing of the agent's is left, and the undo
    // that finds nothing changes nothing
    log.borrow_mut().push("-- undo past the last barrier".into());
    let limit = case.history().len() + 1;
    let mut ended = false;
    for _ in 0..limit {
        let before = (case.snapshot(), case.history());
        if let Err(x) = case.exec(&agent(), "history.undo", json!({})) {
            if (case.snapshot(), case.history()) != before {
                case.fail(&format!("a refused undo changed something: {}", x.message));
            }
            if x.code != ErrorCode::NotFound {
                case.fail(&format!("undo got stuck before the start of the history: {}", x.message));
            }
            ended = true;
            break;
        }
    }
    if !ended {
        case.fail("undo did not run out of entries");
    }
    drop(case);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn every_mutating_command_is_in_the_model() {
    let mut missing = Vec::new();
    for c in COMMANDS {
        let expected = MUTATING.iter().find(|(n, _)| *n == c.name).map(|(_, k)| *k);
        match (c.undo, expected) {
            (Undo::Query, None) => {}
            (Undo::Query, Some(_)) => {
                missing.push(format!("{} is a query now; take it out of MUTATING", c.name))
            }
            (_, None) => {
                missing.push(format!("{} changes the session; add it to MUTATING and generate it", c.name))
            }
            (Undo::Inverse, Some(k)) if k != Kind::Undoable => {
                missing.push(format!("{} can be undone, but the model treats it as {k:?}", c.name));
            }
            (Undo::Never { .. }, Some(Kind::Undoable)) => {
                missing.push(format!("{} cannot be undone, but the model treats it as undoable", c.name));
            }
            _ => {}
        }
    }
    for (n, _) in MUTATING {
        if !COMMANDS.iter().any(|c| c.name == *n) {
            missing.push(format!("{n} is no command any more"));
        }
    }
    assert!(missing.is_empty(), "{}", missing.join("\n"));
}

#[test]
fn random_histories_undo_and_redo_exactly() {
    let steps = env_u64("LOGICA_UNDO_STEPS").unwrap_or(40);
    let one = env_u64("LOGICA_UNDO_SEED");
    let cases = if one.is_some() { 1 } else { env_u64("LOGICA_UNDO_CASES").unwrap_or(16) };
    let budget = env_u64("LOGICA_UNDO_SECONDS").map(Duration::from_secs);
    let first = one.or_else(|| env_u64("LOGICA_UNDO_FIRST")).unwrap_or(1);
    let cover = RefCell::new(Coverage::new());
    let began = Instant::now();
    let mut done = 0u64;
    loop {
        let more = match budget {
            Some(b) => began.elapsed() < b,
            None => done < cases,
        };
        if !more {
            break;
        }
        let seed = first + done;
        let log = RefCell::new(Vec::new());
        let r = catch_unwind(AssertUnwindSafe(|| run_case(seed, steps, &log, &cover)));
        if let Err(p) = r {
            let why = p
                .downcast_ref::<String>()
                .cloned()
                .or_else(|| p.downcast_ref::<&str>().map(|s| (*s).to_string()))
                .unwrap_or_default();
            let lines: Vec<String> =
                log.borrow().iter().enumerate().map(|(i, l)| format!("{i:4} {l}")).collect();
            panic!(
                "case {seed} failed: {why}\n\nrun it again with LOGICA_UNDO_SEED={seed} LOGICA_UNDO_STEPS={steps}\n\ncommands:\n{}",
                lines.join("\n")
            );
        }
        done += 1;
        if budget.is_some() && done.is_multiple_of(50) {
            eprintln!("{done} cases in {:.0} s", began.elapsed().as_secs_f64());
        }
    }
    eprintln!("{done} cases of {steps} steps in {:.1} s", began.elapsed().as_secs_f64());
    if one.is_some() {
        return;
    }
    // every command was run, and every undoable one worked at least once
    let cover = cover.into_inner();
    let mut missing = Vec::new();
    for (n, k) in MUTATING {
        let (tried, worked) = cover.get(*n).copied().unwrap_or_default();
        if tried == 0 || (matches!(k, Kind::Undoable | Kind::History) && worked == 0) {
            missing.push(format!("{n}: run {tried} times, worked {worked}"));
        }
    }
    assert!(missing.is_empty(), "not covered:\n{}", missing.join("\n"));
}
