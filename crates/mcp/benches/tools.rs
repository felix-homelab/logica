//! How long the MCP tools take (`docs/development/benchmarks.md`), measured through a real MCP
//! client in-process, so each number is what an agent waits for: the command, its text and the
//! protocol's serialisation. Own harness; best of 5 for tools that only read, one run for those
//! that change the session. Run with `cargo bench -p logica-mcp`.
//!
//! Two captures: the `mystery_D.demo` fixture (50 M samples, 6 channels) and a capture of the
//! synthetic `mix-dense` program (5e9 samples, 8 channels, 23.7 M transitions, of which 22.5 M are
//! a 25 MHz stretch on channel 7). `LOGICA_BENCH_SAMPLES` changes the length of the second.

use std::path::Path;
use std::time::{Duration, Instant};

use rmcp::model::{CallToolRequestParams, ClientCapabilities, ClientConfig, Implementation};
use rmcp::service::RunningService;
use rmcp::{ClientHandler, RoleClient, ServiceExt};
use serde_json::{Value, json};

use logica_engine::{Engine, EngineConfig};
use logica_mcp::{Logica, Shared};

#[derive(Clone)]
struct BenchClient;

impl ClientHandler for BenchClient {
    fn get_info(&self) -> ClientConfig {
        ClientConfig::new(ClientCapabilities::default(), Implementation::new("bench", "1.0"))
    }
}

type Client = RunningService<RoleClient, BenchClient>;

async fn call(client: &Client, tool: &str, args: &Value) -> Value {
    let args = args.as_object().cloned().unwrap_or_default();
    let r = client
        .call_tool(CallToolRequestParams::new(tool.to_string()).with_arguments(args))
        .await
        .unwrap_or_else(|e| panic!("{tool}: {e}"));
    let text: Vec<String> = r.content.iter().filter_map(|c| c.as_text().map(|t| t.text.clone())).collect();
    assert_ne!(r.is_error, Some(true), "{tool} failed: {}", text.join("\n"));
    r.structured_content.clone().unwrap_or(Value::Null)
}

fn row(what: &str, t: Duration) {
    println!("| {what} | {:.3} ms |", t.as_secs_f64() * 1e3);
}

/// A tool that changes the session: one run.
async fn once(client: &Client, what: &str, tool: &str, args: Value) -> Value {
    let t = Instant::now();
    let out = call(client, tool, &args).await;
    row(what, t.elapsed());
    out
}

/// A tool that only reads: best of 5.
async fn read(client: &Client, what: &str, tool: &str, args: Value) -> Value {
    let mut best = Duration::MAX;
    let mut out = Value::Null;
    for _ in 0..5 {
        let t = Instant::now();
        out = call(client, tool, &args).await;
        best = best.min(t.elapsed());
    }
    row(what, best);
    out
}

/// Adds a decoder for every protocol the summary chose; returns (protocol, decoder id, frames).
async fn decode_all(client: &Client, c: &str, summary: &Value, tag: &str) -> Vec<(String, String, u64)> {
    let mut out = Vec::new();
    for bus in summary["buses"].as_array().into_iter().flatten() {
        for det in bus["chosen"].as_array().into_iter().flatten() {
            let protocol = det["protocolId"].as_str().unwrap_or("").to_string();
            let args = json!({ "action": "add", "capture": c, "protocol": protocol,
                "roles": det["roles"], "settings": det["settings"] });
            let t = Instant::now();
            let added = call(client, "decoder", &args).await;
            let frames = added["decoder"]["frames"].as_u64().unwrap_or(0);
            row(&format!("{tag}: decoder add, {protocol} ({frames} frames)"), t.elapsed());
            out.push((protocol, added["decoder"]["id"].as_str().unwrap_or("").to_string(), frames));
        }
    }
    out
}

#[tokio::main]
async fn main() {
    let shared = Shared::new(Engine::new(EngineConfig { synthetic: true, ..EngineConfig::default() }), false);
    let (server_side, client_side) = tokio::io::duplex(1 << 20);
    tokio::spawn(async move {
        if let Ok(s) = Logica::new(shared).serve(server_side).await {
            let _ = s.waiting().await;
        }
    });
    let client = BenchClient.serve(client_side).await.expect("the client connects");
    let client = &client;
    println!("| What | Result |\n|---|---|");

    // ---------------------------------------------------------------- the fixture
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/captures/mystery_D.demo");
    let opened =
        once(client, "fixture: open_file `mystery_D.demo`", "open_file", json!({ "path": path })).await;
    let c = opened["capture"]["id"].as_str().expect("a capture id").to_string();
    let n = opened["capture"]["sampleCount"].as_u64().expect("a sample count");
    read(client, "fixture: session", "session", json!({})).await;
    let summary = read(client, "fixture: summarize", "summarize", json!({ "capture": c })).await;
    let ch = opened["capture"]["channels"][0]["index"].clone();
    read(
        client,
        "fixture: measure stats, one channel",
        "measure",
        json!({ "action": "stats", "capture": c, "channel": ch }),
    )
    .await;
    let decoders = decode_all(client, &c, &summary, "fixture").await;
    if let Some((protocol, d, _)) = decoders.first() {
        read(
            client,
            &format!("fixture: get_decoded, first page of {protocol} frames"),
            "get_decoded",
            json!({ "capture": c, "decoder": d }),
        )
        .await;
    }
    read(client, "fixture: render, whole capture", "render", json!({ "capture": c, "from": 0, "to": n }))
        .await;

    // ---------------------------------------------------------------- the large capture
    let samples: u64 =
        std::env::var("LOGICA_BENCH_SAMPLES").ok().and_then(|s| s.parse().ok()).unwrap_or(5_000_000_000);
    let device = "synthetic/mix-dense";
    call(client, "device", &json!({ "action": "connect", "device": device })).await;
    let config = json!({ "channels": [0, 1, 2, 3, 4, 5, 6, 7], "sampleRateHz": 1e8,
        "samples": samples, "mode": "stream" });
    let captured = once(
        client,
        &format!("large: capture {samples:.1e} samples of `mix-dense`"),
        "capture",
        json!({ "action": "start", "device": device, "config": config }),
    )
    .await;
    let c = captured["id"].as_str().expect("a capture id").to_string();
    let n = samples;
    read(client, "large: session", "session", json!({})).await;
    let summary = read(client, "large: summarize", "summarize", json!({ "capture": c })).await;
    read(
        client,
        "large: summarize a range in the dense stretch",
        "summarize",
        json!({ "capture": c, "from": 100_000_000, "to": 120_000_000 }),
    )
    .await;
    for (ch, what) in [(6, "PWM, 100 k edges"), (7, "dense, 22.5 M edges")] {
        read(
            client,
            &format!("large: measure stats, CH{ch} ({what})"),
            "measure",
            json!({ "action": "stats", "capture": c, "channel": ch }),
        )
        .await;
    }
    read(
        client,
        "large: measure edges, 8 channels, first page",
        "measure",
        json!({ "action": "edges", "capture": c, "channels": [0, 1, 2, 3, 4, 5, 6, 7] }),
    )
    .await;
    read(
        client,
        "large: measure edges, 8 channels, a page of 10,000 near the end",
        "measure",
        json!({ "action": "edges", "capture": c, "channels": [0, 1, 2, 3, 4, 5, 6, 7],
            "from": n - n / 100, "limit": 10_000 }),
    )
    .await;

    let decoders = decode_all(client, &c, &summary, "large").await;
    read(client, "large: session, with the decoders", "session", json!({})).await;
    // the decoder with the most frames stands for all of them
    let (protocol, d, frames) =
        decoders.iter().max_by_key(|x| x.2).cloned().expect("the mix has protocols to decode");
    let of = format!("{protocol}, {frames} frames");
    read(
        client,
        &format!("large: get_decoded, first page of frames ({of})"),
        "get_decoded",
        json!({ "capture": c, "decoder": d }),
    )
    .await;
    read(
        client,
        &format!("large: get_decoded, last page of 1,000 frames ({of})"),
        "get_decoded",
        json!({ "capture": c, "decoder": d, "limit": 1000, "cursor": frames.saturating_sub(1000) }),
    )
    .await;
    read(
        client,
        &format!("large: get_decoded, frames in the last hundredth ({of})"),
        "get_decoded",
        json!({ "capture": c, "decoder": d, "from": n - n / 100 }),
    )
    .await;
    read(
        client,
        &format!("large: get_decoded, frames with a text that never occurs ({of})"),
        "get_decoded",
        json!({ "capture": c, "decoder": d, "text": "no such text" }),
    )
    .await;
    read(
        client,
        &format!("large: get_decoded, first page of packets ({of})"),
        "get_decoded",
        json!({ "capture": c, "decoder": d, "packets": true }),
    )
    .await;
    read(
        client,
        &format!("large: get_decoded, packets with problems, explained ({of})"),
        "get_decoded",
        json!({ "capture": c, "decoder": d, "packets": true, "problems": true, "explain": true }),
    )
    .await;

    read(
        client,
        "large: search, first 100 rising edges on the dense channel",
        "search",
        json!({ "capture": c, "query": { "edge": { "channel": 7, "direction": "rising" } } }),
    )
    .await;
    read(
        client,
        "large: search, 1,000 PWM edges in the last second",
        "search",
        json!({ "capture": c, "limit": 1000, "query": { "all": [
            { "edge": { "channel": 6, "direction": "any" } },
            { "within": { "from": n - 100_000_000, "to": n, "unit": "samples" } } ] } }),
    )
    .await;
    read(
        client,
        "large: search, a pulse width that never occurs on the PWM (scans 100 k edges)",
        "search",
        json!({ "capture": c, "query": { "pulse": { "channel": 6, "level": "high", "longerThan": 1.0 } } }),
    )
    .await;
    read(
        client,
        "large: search, a pulse width that never occurs on the dense channel (scans 22.5 M edges)",
        "search",
        json!({ "capture": c, "query": { "pulse": { "channel": 7, "level": "high", "longerThan": 100.0 } } }),
    )
    .await;
    read(
        client,
        "large: search, PWM edges while another channel is low (a filter that rejects all)",
        "search",
        json!({ "capture": c, "query": { "all": [
            { "edge": { "channel": 6, "direction": "rising" } },
            { "level": { "channel": 4, "level": "low" } },
            { "level": { "channel": 7, "level": "high" } } ] } }),
    )
    .await;
    read(
        client,
        &format!("large: search, decoded frames by a text that never occurs ({of})"),
        "search",
        json!({ "capture": c, "query": { "decoded": { "decoder": d, "text": "no such text" } } }),
    )
    .await;

    read(client, "large: render, whole capture", "render", json!({ "capture": c, "from": 0, "to": n })).await;
    read(
        client,
        "large: render, 2 ms inside the dense stretch",
        "render",
        json!({ "capture": c, "from": 110_000_000, "to": 110_200_000 }),
    )
    .await;
    read(
        client,
        "large: render, 4,000 pixels wide, whole capture",
        "render",
        json!({ "capture": c, "from": 0, "to": n, "width": 4000 }),
    )
    .await;
    once(
        client,
        "large: show_user, a marker",
        "show_user",
        json!({ "capture": c, "at": n / 2, "label": "here" }),
    )
    .await;
    let out = std::env::temp_dir().join(format!("logica-bench-tools-{}.lacap", std::process::id()));
    once(client, "large: save_capture to a new file", "save_capture", json!({ "capture": c, "path": out }))
        .await;
    let _ = std::fs::remove_file(&out);
}
