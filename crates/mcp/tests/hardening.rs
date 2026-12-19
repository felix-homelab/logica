//! The MCP server against bad input (`docs/user/mcp.md`, "Testing"): every tool it lists is called
//! with missing, mistyped, out-of-range, oversized, unknown and nested arguments; malformed
//! protocol frames are sent; a long mixed loop checks that nothing the server keeps grows.
//!
//! What every rejected call must do: answer (never hang, never panic), say what was wrong and why in a
//! plain sentence, leave the engine as it was, and leave the server able to answer a valid call.
//!
//! The loop's length is `LOGICA_MCP_SOAK_ITERATIONS` (default 300); the fuzz is as wide as the
//! tools. Soak: `LOGICA_MCP_SOAK_ITERATIONS=2000000 cargo test -p logica-mcp --release --test
//! hardening -- soak --nocapture`.

#![allow(deprecated)] // the legacy subscribe request is part of what is tested

use std::collections::BTreeSet;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use rmcp::model::{CallToolRequestParams, CallToolResult};
use rmcp::service::RunningService;
use rmcp::{ClientHandler, RoleClient, ServiceExt};
use serde_json::{Map, Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

use logica_engine::contract::Safety;
use logica_engine::{Actor, Engine, EngineConfig, Invocation};
use logica_mcp::Shared;

const CALL_TIMEOUT: Duration = Duration::from_secs(15);

#[derive(Clone, Default)]
struct Quiet;
impl ClientHandler for Quiet {}

type Client = RunningService<RoleClient, Quiet>;

fn fixture(name: &str) -> String {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/captures").join(name).display().to_string()
}

fn new_shared(allow_outputs: bool) -> Arc<Shared> {
    Shared::new(Engine::new(EngineConfig { synthetic: true, ..EngineConfig::default() }), allow_outputs)
}

async fn connect(shared: Arc<Shared>) -> Client {
    let (server_side, client_side) = tokio::io::duplex(1 << 22);
    tokio::spawn(async move {
        let (r, w) = tokio::io::split(server_side);
        let _ = logica_mcp::guard::serve_lines(shared, r, w).await;
    });
    Quiet.serve(client_side).await.expect("the client connects")
}

fn text(r: &CallToolResult) -> String {
    r.content.iter().filter_map(|c| c.as_text().map(|t| t.text.clone())).collect::<Vec<_>>().join("\n")
}

/// What one call came to.
enum Outcome {
    Ok(String),
    /// A tool error or a protocol error, with its message.
    Rejected(String),
}

/// Calls a tool with arguments that may not even be an object; a call that does not answer in
/// time is a test failure, so is a closed connection.
async fn try_call(client: &Client, tool: &str, args: Value) -> Outcome {
    let mut request = CallToolRequestParams::new(tool.to_string());
    let shown: String = args.to_string().chars().take(300).collect();
    if let Value::Object(m) = args {
        request = request.with_arguments(m);
    }
    match tokio::time::timeout(CALL_TIMEOUT, client.call_tool(request)).await {
        Err(_) => panic!("{tool} did not answer within {CALL_TIMEOUT:?}: {shown}"),
        Ok(Ok(r)) if r.is_error == Some(true) => Outcome::Rejected(text(&r)),
        Ok(Ok(r)) => Outcome::Ok(text(&r)),
        Ok(Err(rmcp::ServiceError::McpError(e))) => Outcome::Rejected(e.message.to_string()),
        Ok(Err(e)) => panic!("{tool}: the connection failed: {e}"),
    }
}

async fn run_cmd(client: &Client, command: &str, input: Value) -> Outcome {
    try_call(client, "run_command", json!({ "command": command, "input": input })).await
}

async fn ok(client: &Client, tool: &str, args: Value) -> String {
    match try_call(client, tool, args).await {
        Outcome::Ok(t) => t,
        Outcome::Rejected(m) => panic!("{tool} should work: {m}"),
    }
}

/// Everything the person could see of the engine: captures, decoders, markers, devices, leases.
/// The activity feed is left out: it is a log of calls, which a rejected one may be in.
fn fingerprint(shared: &Shared) -> String {
    let mut s = shared
        .engine()
        .execute(&Actor::User, &Invocation { command: "session.get".into(), input: json!({}) })
        .expect("session.get");
    if let Some(m) = s.as_object_mut() {
        m.remove("activity");
        m.remove("recent");
    }
    s.to_string()
}

/// Where two fingerprints first differ, for the report.
fn first_difference(a: &str, b: &str) -> String {
    let n = a.bytes().zip(b.bytes()).take_while(|(x, y)| x == y).count();
    let cut = |s: &str| s.get(n.saturating_sub(60)..(n + 100).min(s.len())).unwrap_or("").to_string();
    format!("before …{}… after …{}…", cut(a), cut(b))
}

/// A call that worked may have closed the capture or removed the decoder the fuzz damages (that is
/// a valid thing to do); undoing it puts them back, so every later call meets the same ids.
fn restore(shared: &Shared, ids: &Ids) {
    for _ in 0..6 {
        let s = shared
            .engine()
            .execute(&Actor::User, &Invocation { command: "session.get".into(), input: json!({}) })
            .expect("session.get");
        let present = s["captures"].as_array().is_some_and(|a| {
            a.iter().any(|c| {
                c["id"] == ids.capture.as_str()
                    && c["decoders"]
                        .as_array()
                        .is_some_and(|d| d.iter().any(|d| d["id"] == ids.decoder.as_str()))
            })
        });
        if present {
            return;
        }
        let undone = shared
            .engine()
            .execute(&Actor::User, &Invocation { command: "history.undo".into(), input: json!({}) });
        assert!(
            undone.is_ok(),
            "the rig lost {} / {} and cannot be restored: {undone:?}",
            ids.capture,
            ids.decoder
        );
    }
    panic!("the rig could not be restored after 6 undos");
}

/// Whether a message is what the copy rule asks: a plain sentence that explains.
fn message_problem(m: &str) -> Option<String> {
    let first = m.chars().next();
    // a message may start with the name of a tool or command, which is written as it is
    let word = m.split([' ', ':']).next().unwrap_or("");
    let names_code = word.contains(['.', '_'])
        || logica_mcp::tools::TOOLS.iter().any(|t| t.name == word)
        || logica_engine::commands::spec(word).is_some();
    if m.trim().len() < 15 {
        return Some("too short to explain".into());
    }
    if m.len() > 4000 {
        return Some(format!("{} bytes long; an error that long hides its point", m.len()));
    }
    if first.is_some_and(|c| c.is_lowercase()) && !names_code {
        return Some("does not start in sentence case".into());
    }
    if !m.trim_end().ends_with(['.', '?', ')', '"', '!']) {
        return Some("does not end like a sentence".into());
    }
    for junk in ["panicked", "unwrap()", "RUST_BACKTRACE", "Some(", "Err(", "Error {", "Ok(", "{:?}", "src/"]
    {
        if m.contains(junk) {
            return Some(format!("shows program internals (\"{junk}\")"));
        }
    }
    None
}

// ---- argument pools ------------------------------------------------------------------------

fn nested_array(depth: usize) -> Value {
    (0..depth).fold(json!(0), |v, _| json!([v]))
}

fn nested_object(depth: usize) -> Value {
    (0..depth).fold(json!(0), |v, _| json!({ "a": v }))
}

/// Values that are wrong for almost every field, in every shape.
fn bad_values(path_like: bool) -> Vec<Value> {
    let mut v = vec![
        Value::Null,
        json!(true),
        json!(0),
        json!(-1),
        json!(1),
        json!(1.5),
        json!(u64::MAX),
        json!(i64::MIN),
        json!(1e308),
        json!(-0.0),
        json!(f64::MAX),
        json!([]),
        json!({}),
        json!([1, "a", null]),
        json!({ "x": 1 }),
        nested_array(40),
        nested_object(40),
        nested_array(300),
        nested_object(300),
    ];
    if path_like {
        // a relative name would be a file in the working directory when it works
        v.extend([
            json!(""),
            json!("   "),
            json!("/nonexistent/dir/capture.lacap"),
            json!("/nonexistent"),
            json!("/"),
            json!("/dev/null/x"),
            json!("\u{0}"),
            json!("/nonexistent/\u{0}/x"),
            json!(format!("/nonexistent/{}", "a".repeat(100_000))),
            json!("/nonexistent/ünïcode/日本語.lacap"),
        ]);
    } else {
        v.extend([
            json!(""),
            json!("   "),
            json!("NaN"),
            json!("Infinity"),
            json!("-1"),
            json!("0"),
            json!("18446744073709551616"),
            json!("c999"),
            json!("d999"),
            json!("m999"),
            json!("no-such-thing"),
            json!("\u{0}"),
            json!("日本語 ünïcode \u{1F600}"),
            json!("a".repeat(100_000)),
            json!("{\"a\":1}"),
        ]);
    }
    v
}

fn path_like(field: &str) -> bool {
    let f = field.to_ascii_lowercase();
    f.contains("path") || f.contains("file") || f.contains("dir") || f == "source"
}

/// Commands whose valid input does something that cannot be taken back or that changes what the
/// rest of the run sees; only structurally wrong input is sent to them.
fn structural_only(command: &str) -> bool {
    matches!(command, "session.pauseAgents" | "history.undo" | "history.redo")
}

/// Commands that take away what the fuzz damages: their field values never name the open rig.
fn takes_away(command: &str) -> bool {
    matches!(command, "capture.close")
}

// ---- the tool catalogue -------------------------------------------------------------------

struct Ids {
    capture: String,
    decoder: String,
}

/// Valid calls for each tool, with ids of what is open; the fuzz damages these one field at a time.
fn valid_bases(ids: &Ids) -> Vec<(&'static str, Value)> {
    let c = &ids.capture;
    let d = &ids.decoder;
    vec![
        ("session", json!({})),
        ("list_devices", json!({})),
        ("device", json!({ "action": "connect", "device": "synthetic/mix" })),
        ("device", json!({ "action": "disconnect", "device": "synthetic/mix" })),
        ("capture", json!({ "action": "start", "device": "synthetic/mix", "wait": false })),
        ("capture", json!({ "action": "stop", "device": "synthetic/mix" })),
        ("open_file", json!({ "path": fixture("1_UART_easy.demo") })),
        ("save_capture", json!({ "capture": c, "path": "/nonexistent/dir/x.lacap" })),
        ("summarize", json!({ "capture": c })),
        ("summarize", json!({ "capture": c, "from": 0, "to": 1000, "channels": [0, 1] })),
        ("measure", json!({ "action": "stats", "capture": c, "channel": 0 })),
        ("measure", json!({ "action": "edges", "capture": c, "channels": [0], "from": 0, "to": 5000 })),
        ("measure", json!({ "action": "between", "capture": c, "from": 0, "to": 10 })),
        ("measure", json!({ "action": "analog", "capture": c, "analog": "a1" })),
        ("decoder", json!({ "action": "add", "capture": c, "protocol": "uart", "roles": { "data": 0 } })),
        ("decoder", json!({ "action": "update", "capture": c, "decoder": d, "name": "x" })),
        ("decoder", json!({ "action": "remove", "capture": c, "decoder": "d999" })),
        ("get_decoded", json!({ "capture": c, "decoder": d, "packets": true })),
        ("get_decoded", json!({ "capture": c, "decoder": d, "frames": true, "limit": 5, "explain": true })),
        ("search", json!({ "capture": c, "query": { "edge": { "channel": 0 } } })),
        ("render", json!({ "capture": c, "from": 0, "to": 400 })),
        ("show_user", json!({ "capture": c, "at": 5, "label": "here" })),
        ("show_user", json!({ "capture": c, "at": 5, "end": 50, "label": "range", "note": "n" })),
    ]
}

async fn open_rig(allow_outputs: bool) -> (Arc<Shared>, Client, Ids) {
    let shared = new_shared(allow_outputs);
    let client = connect(shared.clone()).await;
    let opened = shared
        .engine()
        .execute(
            &Actor::User,
            &Invocation {
                command: "file.open".into(),
                input: json!({ "path": fixture("1_UART_easy.demo") }),
            },
        )
        .expect("the fixture opens");
    let capture = opened["capture"]["id"].as_str().unwrap().to_string();
    let added = shared
        .engine()
        .execute(
            &Actor::User,
            &Invocation {
                command: "decoder.add".into(),
                input: json!({ "capture": capture, "protocol": "uart", "roles": { "data": 0 } }),
            },
        )
        .expect("a decoder is added");
    let decoder = added["decoder"]["id"].as_str().unwrap().to_string();
    (shared, client, Ids { capture, decoder })
}

/// Records what went wrong instead of stopping at the first thing.
#[derive(Default)]
struct Findings {
    problems: BTreeSet<String>,
    /// The distinct rejections, for reading with LOGICA_MCP_FUZZ_MESSAGES=1.
    messages: BTreeSet<String>,
    calls: usize,
    rejected: usize,
    accepted: usize,
}

impl Findings {
    fn note(&mut self, what: String) {
        self.problems.insert(what);
    }

    fn finish(self, name: &str) {
        eprintln!("{name}: {} calls, {} rejected, {} accepted", self.calls, self.rejected, self.accepted);
        if std::env::var_os("LOGICA_MCP_FUZZ_MESSAGES").is_some() {
            for m in &self.messages {
                eprintln!("MSG {name}: {m}");
            }
        }
        assert!(
            self.problems.is_empty(),
            "{} problems in {name}:\n{}",
            self.problems.len(),
            self.problems.iter().take(60).cloned().collect::<Vec<_>>().join("\n")
        );
    }
}

/// One call: judges the answer, and the engine afterwards.
async fn judge(
    f: &mut Findings,
    shared: &Shared,
    ids: &Ids,
    client: &Client,
    label: &str,
    tool: &str,
    args: Value,
) {
    let before = fingerprint(shared);
    f.calls += 1;
    let shown = {
        let s = args.to_string();
        if s.len() > 200 { format!("{}…", s.chars().take(200).collect::<String>()) } else { s }
    };
    match try_call(client, tool, args).await {
        Outcome::Ok(_) => {
            f.accepted += 1;
            restore(shared, ids);
        }
        Outcome::Rejected(m) => {
            f.rejected += 1;
            f.messages.insert(m.chars().take(220).collect());
            if let Some(why) = message_problem(&m) {
                let short: String = m.chars().take(160).collect();
                f.note(format!("[{label}] {tool} {shown}: the message {why}: {short}"));
            }
            let after = fingerprint(shared);
            if after != before {
                f.note(format!(
                    "[{label}] {tool} {shown}: was rejected but changed the session: {}",
                    first_difference(&before, &after)
                ));
            }
        }
    }
}

/// Every damaged variant of one valid call.
fn variants(base: &Value) -> Vec<(String, Value)> {
    let mut out = vec![("no arguments".to_string(), json!({}))];
    let Some(obj) = base.as_object() else { return out };
    out.push(("an unknown field".into(), with(obj, "unknownField", json!(1))));
    out.push(("an unknown field with an object".into(), with(obj, "__proto__", json!({ "x": [1] }))));
    for key in obj.keys() {
        let mut without = obj.clone();
        without.remove(key);
        out.push((format!("without {key}"), Value::Object(without)));
        for bad in bad_values(path_like(key)) {
            // the action is checked on its own below; a wrong one is the same rejection
            out.push((format!("{key} set to a bad value"), with(obj, key, bad)));
        }
    }
    out
}

fn with(obj: &Map<String, Value>, key: &str, v: Value) -> Value {
    let mut o = obj.clone();
    o.insert(key.into(), v);
    Value::Object(o)
}

/// A valid call still works.
async fn still_serves(client: &Client, ids: &Ids) {
    ok(client, "session", json!({})).await;
    ok(client, "summarize", json!({ "capture": ids.capture })).await;
}

// ---- tests --------------------------------------------------------------------------------

/// The server's own tool list drives the test, so a new tool cannot escape it.
#[tokio::test]
async fn every_listed_tool_survives_bad_arguments() {
    let (shared, client, ids) = open_rig(false).await;
    let listed: Vec<String> =
        client.list_all_tools().await.unwrap().into_iter().map(|t| t.name.to_string()).collect();
    assert!(listed.len() >= 14, "{listed:?}");
    let bases = valid_bases(&ids);
    let covered: BTreeSet<&str> = bases.iter().map(|b| b.0).chain(["run_command"]).collect();
    for tool in &listed {
        assert!(
            covered.contains(tool.as_str()),
            "the tool {tool} has no valid base call in valid_bases(); add one so it is fuzzed"
        );
    }
    let mut f = Findings::default();
    for tool in &listed {
        // the wrong kind of arguments altogether
        for args in [Value::Null, json!("text"), json!([1, 2]), json!(7)] {
            judge(&mut f, &shared, &ids, &client, "not an object", tool, args).await;
        }
        judge(&mut f, &shared, &ids, &client, "empty", tool, json!({})).await;
        for (name, base) in bases.iter().filter(|b| b.0 == tool) {
            for (label, args) in variants(base) {
                judge(&mut f, &shared, &ids, &client, &label, name, args).await;
            }
            // whatever was accepted, the next valid call must still be answered
            still_serves(&client, &ids).await;
        }
    }
    // a tool that does not exist
    for name in ["", "nope", "SESSION", "session ", "session\u{0}", &"t".repeat(50_000)] {
        match try_call(&client, name, json!({})).await {
            Outcome::Ok(t) => panic!("an unknown tool {name:?} answered: {t}"),
            Outcome::Rejected(m) => {
                assert!(m.contains("There is no tool"), "{m}");
                assert_eq!(message_problem(&m), None, "{m}");
            }
        }
    }
    still_serves(&client, &ids).await;
    f.finish("tools");
}

#[tokio::test]
async fn run_command_survives_bad_input_for_every_command() {
    let (shared, client, ids) = open_rig(false).await;
    let contract = logica_engine::schema::contract();
    let mut f = Findings::default();
    for spec in logica_engine::commands::COMMANDS {
        let command = spec.name;
        let refused_always = matches!(spec.safety, Safety::Output | Safety::Firmware);
        // the shapes of the whole input
        for input in
            [json!({}), Value::Null, json!("text"), json!([]), json!(7), json!({ "unknownField": 1 })]
        {
            let before = fingerprint(&shared);
            f.calls += 1;
            match run_cmd(&client, command, input.clone()).await {
                Outcome::Ok(_) if refused_always => {
                    f.note(format!("{command} ({:?}) ran through run_command with {input}", spec.safety))
                }
                Outcome::Ok(_) => {
                    f.accepted += 1;
                    restore(&shared, &ids);
                }
                Outcome::Rejected(m) => {
                    f.rejected += 1;
                    f.messages.insert(m.chars().take(220).collect());
                    if let Some(why) = message_problem(&m) {
                        f.note(format!("{command} {input}: the message {why}: {m}"));
                    }
                    if fingerprint(&shared) != before {
                        f.note(format!("{command} {input}: rejected but changed the session"));
                    }
                }
            }
        }
        // every field of the command's input
        let schema = contract["commands"][command]["input"].clone();
        let resolved = match schema.get("$ref").and_then(Value::as_str) {
            Some(r) => contract["$defs"][r.trim_start_matches("#/$defs/")].clone(),
            None => schema,
        };
        let fields: Vec<String> =
            resolved["properties"].as_object().map(|p| p.keys().cloned().collect()).unwrap_or_default();
        if structural_only(command) {
            continue;
        }
        // a valid-looking base: ids of what is open in every field that names one
        let mut base = Map::new();
        for k in &fields {
            let v = match k.as_str() {
                "capture" | "target" if takes_away(command) => json!("c999"),
                "capture" | "target" => json!(ids.capture),
                "decoder" => json!(ids.decoder),
                "device" => json!("synthetic/mix"),
                "from" | "at" => json!(0),
                "to" | "end" => json!(100),
                "channel" => json!(0),
                _ => continue,
            };
            base.insert(k.clone(), v);
        }
        for k in &fields {
            for bad in bad_values(path_like(k)) {
                let args = json!({ "command": command, "input": with(&base, k, bad) });
                judge_command(&mut f, &shared, &ids, &client, command, refused_always, args).await;
            }
        }
        still_serves(&client, &ids).await;
    }
    f.finish("run_command");
}

async fn judge_command(
    f: &mut Findings,
    shared: &Shared,
    ids: &Ids,
    client: &Client,
    command: &str,
    refused_always: bool,
    args: Value,
) {
    let before = fingerprint(shared);
    f.calls += 1;
    match try_call(client, "run_command", args.clone()).await {
        Outcome::Ok(_) if refused_always => f.note(format!("{command} ran through run_command")),
        Outcome::Ok(_) => {
            f.accepted += 1;
            restore(shared, ids);
        }
        Outcome::Rejected(m) => {
            f.rejected += 1;
            f.messages.insert(m.chars().take(220).collect());
            let shown: String = args.to_string().chars().take(200).collect();
            if let Some(why) = message_problem(&m) {
                let m: String = m.chars().take(160).collect();
                f.note(format!("{command} {shown}: the message {why}: {m}"));
            }
            if fingerprint(shared) != before {
                f.note(format!("{command} {shown}: rejected but changed the session"));
            }
        }
    }
}

#[tokio::test]
async fn nothing_with_a_hardware_output_or_firmware_is_reachable() {
    // no curated tool maps to such a command
    for t in logica_mcp::tools::TOOLS {
        let commands: Vec<&str> = match &t.kind {
            logica_mcp::tools::Kind::Command(c) => vec![*c],
            logica_mcp::tools::Kind::Actions(a) => a.iter().map(|(_, c)| *c).collect(),
            logica_mcp::tools::Kind::Capture => vec!["capture.start", "capture.stop", "device.configure"],
            logica_mcp::tools::Kind::RunCommand => vec![],
        };
        for c in commands {
            let s =
                logica_engine::commands::spec(c).unwrap_or_else(|| panic!("{} maps to unknown {c}", t.name));
            assert!(
                matches!(s.safety, Safety::Read | Safety::Capture),
                "{} reaches {c} ({:?})",
                t.name,
                s.safety
            );
        }
    }
    // with and without --allow-outputs, an agent cannot run them through run_command
    for allow in [false, true] {
        let (shared, client, _) = open_rig(allow).await;
        let before = fingerprint(&shared);
        for spec in logica_engine::commands::COMMANDS
            .iter()
            .filter(|s| matches!(s.safety, Safety::Output | Safety::Firmware))
        {
            let inputs = [
                json!({}),
                json!({ "device": "synthetic/mix" }),
                json!({ "device": "synthetic/mix", "path": "x.bin" }),
                json!({ "device": "synthetic/mix", "output": { "index": 0, "enabled": true, "frequencyHz": 1000.0, "dutyPercent": 50.0 } }),
            ];
            for input in inputs {
                match run_cmd(&client, spec.name, input.clone()).await {
                    Outcome::Ok(t) => panic!("{} ran (allow_outputs {allow}) with {input}: {t}", spec.name),
                    Outcome::Rejected(m) => {
                        assert_eq!(message_problem(&m), None, "{}: {m}", spec.name);
                        assert!(m.contains("person"), "{} should say it is the person's: {m}", spec.name);
                    }
                }
            }
        }
        assert_eq!(fingerprint(&shared), before);
    }
}

/// docs/user/mcp.md lists the tools the server offers: all of them, and nothing else.
#[tokio::test]
async fn the_doc_lists_the_tools_the_server_offers() {
    let doc = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/user/mcp.md"))
        .unwrap();
    let section =
        doc.split("\n## Tools\n").nth(1).and_then(|s| s.split("\n## ").next()).expect("a Tools section");
    let documented: BTreeSet<String> = section
        .lines()
        .filter_map(|l| l.strip_prefix("| `"))
        .filter_map(|l| l.split('`').next())
        .map(String::from)
        .collect();
    let (_, client, _) = open_rig(false).await;
    let listed: BTreeSet<String> =
        client.list_all_tools().await.unwrap().into_iter().map(|t| t.name.to_string()).collect();
    assert_eq!(documented, listed, "docs/user/mcp.md and the server's tool list differ");
}

// ---- protocol frames -----------------------------------------------------------------------

/// A server on one end of a pipe and raw access to the other.
struct Raw {
    write: tokio::io::WriteHalf<tokio::io::DuplexStream>,
    lines: tokio::io::Lines<BufReader<tokio::io::ReadHalf<tokio::io::DuplexStream>>>,
}

impl Raw {
    fn start() -> Raw {
        let (server_side, client_side) = tokio::io::duplex(1 << 22);
        let shared = new_shared(false);
        tokio::spawn(async move {
            let (r, w) = tokio::io::split(server_side);
            let _ = logica_mcp::guard::serve_lines(shared, r, w).await;
        });
        let (r, write) = tokio::io::split(client_side);
        Raw { write, lines: BufReader::new(r).lines() }
    }

    async fn send(&mut self, frame: &str) {
        self.write.write_all(frame.as_bytes()).await.unwrap();
        self.write.write_all(b"\n").await.unwrap();
        self.write.flush().await.unwrap();
    }

    /// The next frame the server sent, or None when it stayed silent or closed.
    async fn next(&mut self, wait: Duration) -> Option<Value> {
        match tokio::time::timeout(wait, self.lines.next_line()).await {
            Ok(Ok(Some(l))) => {
                Some(serde_json::from_str(&l).unwrap_or_else(|e| panic!("not JSON: {l}: {e}")))
            }
            _ => None,
        }
    }

    /// Sends a request and returns the answer with this id (other frames are skipped).
    async fn ask(&mut self, id: u64, method: &str, params: Value) -> Value {
        self.send(&json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }).to_string())
            .await;
        loop {
            let v =
                self.next(Duration::from_secs(20)).await.unwrap_or_else(|| panic!("no answer to {method}"));
            if v["id"] == json!(id) {
                return v;
            }
        }
    }

    async fn initialize(&mut self) {
        let r = self
            .ask(
                1,
                "initialize",
                json!({ "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "t", "version": "1" } }),
            )
            .await;
        assert!(r["result"]["serverInfo"]["name"] == "logica", "{r}");
        self.send(&json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }).to_string()).await;
    }
}

fn is_error(v: &Value) -> Option<String> {
    v.get("error").map(|e| e["message"].as_str().unwrap_or("").to_string())
}

#[tokio::test]
async fn malformed_frames_do_not_stop_the_server() {
    let mut raw = Raw::start();
    raw.initialize().await;
    let frames = [
        "this is not json",
        "{",
        "}",
        "[]",
        "[1,2,3]",
        "null",
        "42",
        "\"text\"",
        "{}",
        r#"{"jsonrpc":"1.0","id":5,"method":"tools/list"}"#,
        r#"{"jsonrpc":"2.0","id":6,"method":"no/such/method"}"#,
        r#"{"jsonrpc":"2.0","id":7,"method":"tools/call"}"#,
        r#"{"jsonrpc":"2.0","id":8,"method":"tools/call","params":{}}"#,
        r#"{"jsonrpc":"2.0","id":9,"method":"tools/call","params":{"name":5}}"#,
        r#"{"jsonrpc":"2.0","id":10,"method":"tools/call","params":{"name":"session","arguments":[1]}}"#,
        r#"{"jsonrpc":"2.0","id":11,"method":"resources/read","params":{"uri":5}}"#,
        r#"{"jsonrpc":"2.0","id":12,"method":"prompts/get","params":{"name":"nope"}}"#,
        r#"{"jsonrpc":"2.0","id":{"a":1},"method":"tools/list"}"#,
        r#"{"jsonrpc":"2.0","id":null,"method":"tools/list"}"#,
        r#"{"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":999}}"#,
        r#"{"jsonrpc":"2.0","method":"notifications/progress","params":{}}"#,
        r#"{"jsonrpc":"2.0","method":"nonsense"}"#,
        "\u{0}\u{0}\u{0}",
        "\u{feff}{\"jsonrpc\":\"2.0\"}",
    ];
    for f in frames {
        raw.send(f).await;
    }
    raw.send(&format!("{{\"jsonrpc\":\"2.0\",\"id\":13,\"method\":\"tools/call\",\"params\":{{\"name\":\"session\",\"arguments\":{{\"x\":{}}}}}}}", "[".repeat(100_000))).await;
    raw.send(&format!(
        "{{\"jsonrpc\":\"2.0\",\"id\":14,\"method\":\"tools/call\",\"params\":{{\"name\":\"{}\"}}}}",
        "n".repeat(2_000_000)
    ))
    .await;
    // drain whatever answers came; each error must explain itself
    let mut answered = 0;
    while let Some(v) = raw.next(Duration::from_millis(1500)).await {
        answered += 1;
        if let Some(m) = is_error(&v) {
            let short: String = m.chars().take(200).collect();
            assert!(!m.is_empty(), "an error without a message: {v}");
            assert!(!short.contains("panicked"), "{short}");
        }
    }
    eprintln!("{answered} answers to {} malformed frames", frames.len() + 2);
    // and a valid call is still answered
    let r = raw.ask(100, "tools/list", json!({})).await;
    assert!(r["result"]["tools"].as_array().is_some_and(|t| t.len() >= 14), "{r}");
    let r = raw.ask(101, "tools/call", json!({ "name": "session", "arguments": {} })).await;
    assert!(r["result"]["isError"] != json!(true), "{r}");
}

#[tokio::test]
async fn requests_before_initialize_are_answered_or_refused_with_a_reason() {
    let mut raw = Raw::start();
    raw.send(r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#).await;
    raw.send(r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"session","arguments":{}}}"#)
        .await;
    raw.send(r#"{"jsonrpc":"2.0","id":3,"method":"resources/read","params":{"uri":"logica://session"}}"#)
        .await;
    let mut seen = 0;
    while let Some(v) = raw.next(Duration::from_secs(2)).await {
        seen += 1;
        if let Some(m) = is_error(&v) {
            assert!(m.len() > 15, "{v}");
        }
    }
    eprintln!("{seen} answers before initialize");
    // the handshake is still possible afterwards, or the server closed the connection cleanly
    raw.initialize().await;
    let r = raw.ask(50, "tools/list", json!({})).await;
    assert!(r["result"]["tools"].is_array(), "{r}");
}

#[tokio::test]
async fn a_second_initialize_and_a_wrong_protocol_version_are_answered() {
    let mut raw = Raw::start();
    let r = raw
        .ask(1, "initialize", json!({ "protocolVersion": "1999-01-01", "capabilities": {}, "clientInfo": { "name": "t", "version": "1" } }))
        .await;
    assert!(r.get("result").is_some() || is_error(&r).is_some(), "{r}");
    raw.send(&json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }).to_string()).await;
    let r = raw
        .ask(2, "initialize", json!({ "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "t", "version": "1" } }))
        .await;
    assert!(r.get("result").is_some() || is_error(&r).is_some(), "{r}");
    let r = raw.ask(3, "tools/list", json!({})).await;
    assert!(r["result"]["tools"].is_array(), "{r}");
}

// ---- subscriptions and resources ------------------------------------------------------------

#[tokio::test]
async fn resource_and_prompt_requests_reject_bad_input_with_a_reason() {
    let (shared, client, _) = open_rig(false).await;
    let before = fingerprint(&shared);
    let long = format!("logica://{}", "a".repeat(100_000));
    for uri in [
        "",
        "x",
        "logica://",
        "logica://nothing",
        "logica://captures/",
        "logica://captures//summary",
        "logica://captures/c999/summary",
        "logica://captures/c1/decoders/d999/packets",
        "logica://captures/c1/decoders/d1/packets?from=NaN&to=-1",
        "logica://captures/c1/decoders/d1/packets?cursor=%00",
        "logica://protocols/nope",
        "logica://captures/\u{0}/summary",
        "file:///etc/passwd",
        long.as_str(),
    ] {
        let r = tokio::time::timeout(
            CALL_TIMEOUT,
            client.read_resource(rmcp::model::ReadResourceRequestParams::new(uri)),
        )
        .await
        .unwrap_or_else(|_| panic!("reading {uri:?} hung"));
        if let Err(rmcp::ServiceError::McpError(e)) = r {
            assert_eq!(message_problem(&e.message), None, "{uri:?}: {}", e.message);
        }
    }
    for name in ["", "nope", "diagnose-bus", "verify-expected"] {
        for args in [
            None,
            Some(json!({}).as_object().cloned().unwrap()),
            Some(json!({ "channels": 5, "protocol": [1] }).as_object().cloned().unwrap()),
        ] {
            let mut req = rmcp::model::GetPromptRequestParams::new(name);
            if let Some(a) = args {
                req = req.with_arguments(a);
            }
            let _ =
                tokio::time::timeout(CALL_TIMEOUT, client.get_prompt(req)).await.expect("get_prompt answers");
        }
    }
    for uri in ["", "nope", "logica://nothing"] {
        let e = client.subscribe(rmcp::model::SubscribeRequestParams::new(uri)).await;
        if let Err(rmcp::ServiceError::McpError(e)) = e {
            assert_eq!(message_problem(&e.message), None, "{}", e.message);
        }
    }
    assert_eq!(fingerprint(&shared), before);
}

// ---- the long loop -------------------------------------------------------------------------

/// An index below `len` from a random number.
fn pick(random: u64, len: usize) -> usize {
    usize::try_from(random % len as u64).unwrap_or(0)
}

fn iterations() -> u64 {
    std::env::var("LOGICA_MCP_SOAK_ITERATIONS").ok().and_then(|v| v.parse().ok()).unwrap_or(300)
}

/// How much the session holds: what could grow without bound if a call leaked.
fn census(shared: &Shared) -> (usize, usize, usize, usize, usize) {
    let s = shared
        .engine()
        .execute(&Actor::User, &Invocation { command: "session.get".into(), input: json!({}) })
        .unwrap();
    let len = |v: &Value| v.as_array().map_or(0, Vec::len);
    let captures = len(&s["captures"]);
    let decoders: usize = s["captures"].as_array().map_or(0, |a| a.iter().map(|c| len(&c["decoders"])).sum());
    let markers: usize = s["captures"].as_array().map_or(0, |a| a.iter().map(|c| len(&c["markers"])).sum());
    let devices = len(&s["devices"]);
    let activity = len(&s["activity"]).max(len(&s["recent"]));
    (captures, decoders, markers, devices, activity)
}

/// Thousands of mixed valid and invalid calls over one server. Valid ones open and close captures,
/// add and remove decoders and markers and undo them; invalid ones are the fuzz's. What the
/// session holds must stay bounded: it is counted through the API, not measured as memory.
#[tokio::test]
async fn a_long_mixed_run_does_not_grow_what_the_session_holds() {
    let shared = new_shared(false);
    let client = connect(shared.clone()).await;
    let n = iterations();
    let started = Instant::now();
    let mut rng = 0x9E3779B97F4A7C15u64;
    let mut next = move || {
        rng ^= rng << 13;
        rng ^= rng >> 7;
        rng ^= rng << 17;
        rng
    };
    let files = ["1_UART_easy.demo", "2_UART_mystery_baud.demo"];
    let pool = bad_values(false);
    let path_pool = bad_values(true);
    let tools = [
        "session",
        "list_devices",
        "device",
        "capture",
        "open_file",
        "save_capture",
        "summarize",
        "measure",
        "decoder",
        "get_decoded",
        "search",
        "render",
        "show_user",
        "run_command",
    ];
    let mut peak = (0, 0, 0, 0, 0);
    let mut at_checkpoint = None;
    let mut accepted = 0u64;
    let mut rejected = 0u64;
    for i in 0..n {
        // a valid round trip: open, decode, mark, read, undo, close
        let t = text_of(&client, "open_file", json!({ "path": fixture(files[pick(next(), 2)]) })).await;
        let capture = t.1["capture"]["id"].as_str().unwrap().to_string();
        let proto = text_of(
            &client,
            "decoder",
            json!({ "action": "add", "capture": capture, "protocol": "uart", "roles": { "data": 0 } }),
        )
        .await;
        let decoder = proto.1["decoder"]["id"].as_str().unwrap().to_string();
        text_of(&client, "show_user", json!({ "capture": capture, "at": 5, "label": "mark" })).await;
        text_of(
            &client,
            "get_decoded",
            json!({ "capture": capture, "decoder": decoder, "packets": true, "limit": 3 }),
        )
        .await;
        text_of(&client, "summarize", json!({ "capture": capture })).await;
        // some invalid calls of every tool, with the ids in play
        for _ in 0..6 {
            let tool = tools[pick(next(), tools.len())];
            let mut args = Map::new();
            for key in [
                "capture", "decoder", "device", "path", "action", "command", "channel", "from", "to", "at",
                "label", "protocol", "input",
            ] {
                if next() % 3 == 0 {
                    let v = if path_like(key) {
                        path_pool[pick(next(), path_pool.len())].clone()
                    } else if next() % 2 == 0 {
                        pool[pick(next(), pool.len())].clone()
                    } else {
                        match key {
                            "capture" => json!(capture),
                            "decoder" => json!(decoder),
                            "device" => json!("synthetic/mix"),
                            "action" => json!(
                                ["add", "remove", "update", "stats", "edges", "connect", "start", "stop"]
                                    [pick(next(), 8)]
                            ),
                            "command" => json!(
                                [
                                    "history.undo",
                                    "decoder.remove",
                                    "capture.close",
                                    "analysis.bytes",
                                    "output.set",
                                    "nope"
                                ][pick(next(), 6)]
                            ),
                            _ => json!(next() % 100),
                        }
                    };
                    args.insert(key.into(), v);
                }
            }
            // never undo or close what the valid half of the loop owns: the invalid half only damages
            if tool == "run_command" {
                let c = args.get("command").and_then(Value::as_str).unwrap_or("");
                if matches!(c, "history.undo" | "capture.close" | "decoder.remove") {
                    args.insert("command".into(), json!("analysis.bytes"));
                }
            }
            if tool == "decoder" && args.get("action") == Some(&json!("remove")) {
                args.remove("action");
            }
            match try_call(&client, tool, Value::Object(args)).await {
                Outcome::Ok(_) => accepted += 1,
                Outcome::Rejected(m) => {
                    rejected += 1;
                    assert_eq!(
                        message_problem(&m.chars().take(1000).collect::<String>()),
                        None,
                        "{tool}: {m}"
                    );
                }
            }
        }
        // the valid half takes everything back
        ok(&client, "run_command", json!({ "command": "capture.close", "input": { "capture": capture } }))
            .await;
        // clients that come and go, and subscriptions that are made and ended
        if i % 50 == 0 {
            let extra = connect(shared.clone()).await;
            ok(&extra, "session", json!({})).await;
            let _ = extra.subscribe(rmcp::model::SubscribeRequestParams::new("logica://session")).await;
            let _ = extra.cancel().await;
        }
        let c = census(&shared);
        peak = (peak.0.max(c.0), peak.1.max(c.1), peak.2.max(c.2), peak.3.max(c.3), peak.4.max(c.4));
        assert_eq!((c.0, c.1, c.2), (0, 0, 0), "iteration {i}: a closed capture left objects behind: {c:?}");
        if i == (n / 10).max(5) {
            at_checkpoint = Some(c);
        }
        if i % 500 == 499 {
            eprintln!(
                "soak {}/{n} after {:?}: {accepted} accepted, {rejected} rejected, census {c:?}",
                i + 1,
                started.elapsed()
            );
        }
    }
    let end = census(&shared);
    assert!(history_len(&shared) <= logica_engine::engine::HISTORY_LIMIT);
    if let Some(mid) = at_checkpoint {
        // devices and the activity feed are bounded by design; they must not keep growing
        assert!(end.3 <= mid.3.max(1) + 1, "devices grew from {mid:?} to {end:?}");
        assert!(end.4 <= mid.4.max(200) * 2, "the activity feed grew from {mid:?} to {end:?}");
    }
    assert!(peak.0 <= 2, "more than 2 captures were open at once: {peak:?}");
    ok(&client, "session", json!({})).await;
    eprintln!("soak finished: {n} iterations in {:?}; peak {peak:?}, end {end:?}", started.elapsed());
}

/// How many entries the undo history holds.
fn history_len(shared: &Shared) -> usize {
    let h = shared
        .engine()
        .execute(
            &Actor::User,
            &Invocation { command: "history.list".into(), input: json!({ "limit": u32::MAX }) },
        )
        .unwrap();
    h["entries"].as_array().map_or(0, Vec::len)
}

/// A session that runs for days must not keep every command it ever ran.
#[tokio::test]
async fn the_undo_history_is_bounded() {
    let shared = new_shared(false);
    let agent = Actor::Agent("soak".into());
    let opened = shared
        .engine()
        .execute(
            &agent,
            &Invocation {
                command: "file.open".into(),
                input: json!({ "path": fixture("1_UART_easy.demo") }),
            },
        )
        .unwrap();
    let c = opened["capture"]["id"].as_str().unwrap().to_string();
    for n in 0..(logica_engine::engine::HISTORY_LIMIT + 50) {
        let at = u64::try_from(n % 1000).unwrap();
        let r = shared.engine().execute(
            &agent,
            &Invocation {
                command: "marker.add".into(),
                input: json!({ "capture": c, "at": at, "label": "m" }),
            },
        );
        assert!(r.is_ok(), "{r:?}");
    }
    assert_eq!(history_len(&shared), logica_engine::engine::HISTORY_LIMIT);
    // the newest can still be undone; one that has gone says so
    let undo = |entry: Option<u64>| {
        let input = entry.map_or(json!({}), |e| json!({ "entry": e }));
        shared.engine().execute(&agent, &Invocation { command: "history.undo".into(), input })
    };
    assert!(undo(None).is_ok());
    let e = undo(Some(1)).unwrap_err();
    assert!(e.message.contains("There is no history entry 1"), "{}", e.message);
}

async fn text_of(client: &Client, tool: &str, args: Value) -> (String, Value) {
    let r = tokio::time::timeout(
        CALL_TIMEOUT,
        client.call_tool(
            CallToolRequestParams::new(tool.to_string()).with_arguments(args.as_object().cloned().unwrap()),
        ),
    )
    .await
    .unwrap_or_else(|_| panic!("{tool} hung"))
    .unwrap_or_else(|e| panic!("{tool}: {e}"));
    assert_ne!(r.is_error, Some(true), "{tool} failed: {}", text(&r));
    (text(&r), r.structured_content.clone().unwrap_or(Value::Null))
}

#[tokio::test]
async fn serving_ends_when_the_client_closes_its_input() {
    let (server_side, client_side) = tokio::io::duplex(1 << 20);
    let (r, w) = tokio::io::split(server_side);
    let server = tokio::spawn(logica_mcp::guard::serve_lines(new_shared(false), r, w));
    let (mut cr, mut cw) = tokio::io::split(client_side);
    cw.write_all(b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"initialize\",\"params\":{\"protocolVersion\":\"2025-06-18\",\"capabilities\":{},\"clientInfo\":{\"name\":\"t\",\"version\":\"1\"}}}\n").await.unwrap();
    cw.shutdown().await.unwrap();
    // the answer arrives, then the server ends by itself and closes its output
    let mut everything = String::new();
    let read = tokio::io::AsyncReadExt::read_to_string(&mut cr, &mut everything);
    tokio::time::timeout(Duration::from_secs(10), read)
        .await
        .expect("the server closes its output when the input ends")
        .unwrap();
    assert!(everything.contains("\"id\":1"), "{everything}");
    let ended =
        tokio::time::timeout(Duration::from_secs(10), server).await.expect("the server ends").unwrap();
    assert!(ended.is_ok(), "{ended:?}");
}

// ---- regressions: one test for each defect this file found (issue 139) -----------------------

#[tokio::test]
async fn a_frame_that_cannot_be_a_request_is_answered_and_says_why() {
    let mut raw = Raw::start();
    raw.initialize().await;
    let cases: [(String, Value, &str); 8] = [
        ("this is not json".into(), Value::Null, "not valid JSON"),
        (r#"{"jsonrpc":"1.0","id":5,"method":"tools/list"}"#.into(), json!(5), "JSON-RPC 2.0"),
        (
            r#"{"jsonrpc":"2.0","id":6,"method":"no/such/method"}"#.into(),
            json!(6),
            "does not know the method \"no/such/method\"",
        ),
        (r#"{"jsonrpc":"2.0","id":7,"method":"tools/call"}"#.into(), json!(7), "the tool's \"name\""),
        (
            r#"{"jsonrpc":"2.0","id":8,"method":"tools/call","params":{"name":"session","arguments":[1]}}"#
                .into(),
            json!(8),
            "an object",
        ),
        (
            r#"{"jsonrpc":"2.0","id":9,"method":"resources/read","params":{"uri":5}}"#.into(),
            json!(9),
            "\"uri\"",
        ),
        (
            r#"[{"jsonrpc":"2.0","id":10,"method":"tools/list"}]"#.into(),
            Value::Null,
            "Batches are not supported",
        ),
        (
            format!(
                "{{\"jsonrpc\":\"2.0\",\"id\":11,\"method\":\"tools/call\",\"params\":{{\"name\":\"session\",\"arguments\":{{\"x\":{}0{}}}}}}}",
                "[".repeat(300),
                "]".repeat(300)
            ),
            json!(11),
            "deeper than 128 levels",
        ),
    ];
    for (frame, id, says) in cases {
        raw.send(&frame).await;
        let v = raw
            .next(Duration::from_secs(10))
            .await
            .unwrap_or_else(|| panic!("no answer to {:?}", &frame[..frame.len().min(80)]));
        assert_eq!(v["id"], id, "{v}");
        let m = is_error(&v).unwrap_or_else(|| panic!("not an error: {v}"));
        assert!(m.contains(says), "wanted {says:?} in {m:?}");
        assert_eq!(message_problem(&m), None, "{m}");
    }
    // a bad notification has no one to answer; the next request still is
    raw.send(r#"{"jsonrpc":"2.0","method":"tools/call"}"#).await;
    let r = raw.ask(20, "tools/list", json!({})).await;
    assert!(r["result"]["tools"].is_array(), "{r}");
}

#[tokio::test]
async fn a_frame_over_the_size_limit_is_refused_and_the_next_one_answered() {
    let mut raw = Raw::start();
    raw.initialize().await;
    let big = format!(
        "{{\"jsonrpc\":\"2.0\",\"id\":3,\"method\":\"tools/call\",\"params\":{{\"name\":\"{}\"}}}}",
        "n".repeat(logica_mcp::guard::MAX_MESSAGE + 10)
    );
    raw.send(&big).await;
    let v = raw.next(Duration::from_secs(30)).await.expect("an answer");
    assert!(is_error(&v).unwrap().contains("at most"), "{v}");
    let r = raw.ask(4, "tools/list", json!({})).await;
    assert!(r["result"]["tools"].is_array(), "{r}");
}

#[tokio::test]
async fn deep_arguments_are_answered_for_a_client_that_waits_for_its_id() {
    let (_, client, _) = open_rig(false).await;
    for depth in [127usize, 129, 200, 1000] {
        match try_call(&client, "session", json!({ "x": nested_array(depth) })).await {
            Outcome::Rejected(m) => assert_eq!(message_problem(&m), None, "{m}"),
            Outcome::Ok(t) => panic!("accepted unknown field: {t}"),
        }
    }
}

#[tokio::test]
async fn an_error_does_not_repeat_a_huge_input() {
    let (_, client, _) = open_rig(false).await;
    let huge = "z".repeat(200_000);
    for (tool, args) in [
        ("summarize", json!({ "capture": huge })),
        ("get_decoded", json!({ "capture": "c1", "decoder": huge })),
        ("run_command", json!({ "command": huge })),
        ("measure", json!({ "action": huge })),
        ("open_file", json!({ "path": format!("/nonexistent/{huge}") })),
    ] {
        let Outcome::Rejected(m) = try_call(&client, tool, args).await else { panic!("{tool} accepted") };
        assert!(m.chars().count() < 1000, "{tool}: {} characters", m.chars().count());
        assert_eq!(message_problem(&m), None, "{tool}: {m}");
    }
    let e = client
        .read_resource(rmcp::model::ReadResourceRequestParams::new(format!("logica://{huge}")))
        .await
        .unwrap_err();
    assert!(e.to_string().len() < 1000, "{} bytes", e.to_string().len());
}

#[tokio::test]
async fn a_wrong_field_is_named_and_a_wrong_action_says_what_was_given() {
    let (_, client, ids) = open_rig(false).await;
    let Outcome::Rejected(m) =
        run_cmd(&client, "decoder.add", json!({ "capture": 1, "protocol": "uart" })).await
    else {
        panic!()
    };
    assert!(m.contains("`capture` is wrong") && m.contains("expected a string"), "{m}");
    let Outcome::Rejected(m) = run_cmd(
        &client,
        "decoder.add",
        json!({ "capture": ids.capture, "protocol": "uart", "roles": { "data": "x" } }),
    )
    .await
    else {
        panic!()
    };
    assert!(m.contains("`roles.data` is wrong"), "{m}");
    let Outcome::Rejected(m) = run_cmd(&client, "session.get", json!("text")).await else { panic!() };
    assert!(m.contains("must be a JSON object") && m.contains("not a string"), "{m}");
    let Outcome::Rejected(m) = try_call(&client, "measure", json!({ "action": "median" })).await else {
        panic!()
    };
    assert_eq!(m, "measure has no action \"median\"; it needs one of: stats, edges, between, analog.");
    let Outcome::Rejected(m) = try_call(&client, "measure", json!({ "action": 3 })).await else { panic!() };
    assert!(m.contains("must be a string, not a number"), "{m}");
    let Outcome::Rejected(m) = run_cmd(
        &client,
        "waveform.get",
        json!({ "capture": ids.capture, "from": 0, "to": 50, "buckets": 0 }),
    )
    .await
    else {
        panic!()
    };
    assert!(m.starts_with("The number of buckets must be 1 to 8192; 0 was asked for"), "{m}");
}

#[tokio::test]
async fn a_cursor_past_the_end_is_an_empty_page_not_an_overflow() {
    let (_, client, ids) = open_rig(false).await;
    for cursor in [u64::MAX, i64::MAX as u64, 1 << 40] {
        match run_cmd(
            &client,
            "decoder.frames",
            json!({ "capture": ids.capture, "decoder": ids.decoder, "cursor": cursor }),
        )
        .await
        {
            Outcome::Ok(_) => {}
            Outcome::Rejected(m) => assert!(!m.contains("stopped"), "the command panicked: {m}"),
        }
    }
    ok(&client, "get_decoded", json!({ "capture": ids.capture, "decoder": ids.decoder, "packets": true, "cursor": u64::MAX, "limit": u64::MAX })).await;
}

#[tokio::test]
async fn a_refused_device_command_does_not_take_the_lease() {
    let (shared, client, _) = open_rig(false).await;
    let before = fingerprint(&shared);
    for (tool, args) in [
        ("capture", json!({ "action": "start", "device": "synthetic/mix" })),
        ("capture", json!({ "action": "stop", "device": "synthetic/mix" })),
        (
            "run_command",
            json!({ "command": "device.configure", "input": { "device": "synthetic/mix", "config": { "channels": [0], "sampleRateHz": 1e6, "samples": 1000, "mode": "stream" } } }),
        ),
    ] {
        assert!(matches!(try_call(&client, tool, args).await, Outcome::Rejected(_)), "{tool}");
        assert_eq!(fingerprint(&shared), before, "{tool} left a lease or a state behind");
    }
}

#[tokio::test]
async fn subscriptions_do_not_pile_up() {
    let (_, client, _) = open_rig(false).await;
    // the same uri again changes nothing, however often
    for _ in 0..600 {
        client.subscribe(rmcp::model::SubscribeRequestParams::new("logica://session")).await.unwrap();
    }
    // distinct ones are capped, with the reason
    let mut refused = None;
    for n in 0..400 {
        let r = client
            .subscribe(rmcp::model::SubscribeRequestParams::new(format!("logica://captures/c{n}/summary")))
            .await;
        if let Err(rmcp::ServiceError::McpError(e)) = r {
            refused = Some((n, e.message.to_string()));
            break;
        }
    }
    let (n, m) = refused.expect("the 257th subscription is refused");
    assert_eq!(n, 255, "{m}");
    assert!(m.contains("unsubscribe from some first"), "{m}");
    // ending one makes room
    client.unsubscribe(rmcp::model::UnsubscribeRequestParams::new("logica://session")).await.unwrap();
    client
        .subscribe(rmcp::model::SubscribeRequestParams::new("logica://captures/c999/summary"))
        .await
        .unwrap();
}
