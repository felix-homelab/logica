//! The MCP `capture` tool when a capture makes no data (issue #173): it must not report success.

use std::sync::Arc;

use rmcp::model::CallToolRequestParams;
use rmcp::service::RunningService;
use rmcp::{RoleClient, ServiceExt};
use serde_json::{Value, json};

use logica_device::{
    BlockSink, Capabilities, CaptureConfig, Device, DeviceError, DeviceInfo, RunOutcome, StopSignal,
    VirtualDriver,
};
use logica_engine::{Engine, EngineConfig};
use logica_mcp::{Logica, Shared};

/// Ends its capture without ever beginning it.
const SILENT: &str = "early/silent";
/// Refuses to start, as a busy analyser does.
const BUSY: &str = "early/busy";

struct Early {
    inner: Box<dyn Device>,
    info: DeviceInfo,
}

impl Device for Early {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }
    fn capabilities(&self) -> &Capabilities {
        self.inner.capabilities()
    }
    fn configure(&mut self, c: &CaptureConfig) -> Result<(), DeviceError> {
        self.inner.configure(c)
    }
    fn run(&mut self, _: &mut dyn BlockSink, _: &StopSignal) -> Result<RunOutcome, DeviceError> {
        if self.info.id == BUSY {
            return Err(DeviceError::new("The analyser is busy with another capture."));
        }
        Ok(RunOutcome { samples: 0, stopped: false })
    }
    fn close(&mut self) {}
}

struct Driver(&'static str);

impl VirtualDriver for Driver {
    fn id(&self) -> &str {
        self.0
    }
    fn name(&self) -> &str {
        "Early end"
    }
    fn enumerate(&self) -> Vec<DeviceInfo> {
        let mut info = logica_synthetic::SyntheticDriver.enumerate().remove(0);
        info.id = self.0.into();
        info.driver = self.0.into();
        vec![info]
    }
    fn open(&self, _: &str) -> Result<Box<dyn Device>, DeviceError> {
        let inner = logica_synthetic::SyntheticDriver.open("synthetic/mix")?;
        Ok(Box::new(Early { inner, info: self.enumerate().remove(0) }))
    }
}

async fn client() -> RunningService<RoleClient, ()> {
    let mut engine = Engine::new(EngineConfig { synthetic: true, ..EngineConfig::default() });
    for id in [SILENT, BUSY] {
        engine.add_driver(Box::new(Driver(id)));
    }
    let shared: Arc<Shared> = Shared::new(engine, false);
    let (server_side, client_side) = tokio::io::duplex(1 << 20);
    tokio::spawn(async move {
        if let Ok(s) = Logica::new(shared).serve(server_side).await {
            let _ = s.waiting().await;
        }
    });
    ().serve(client_side).await.expect("the client connects")
}

/// Whether the call failed, its text and its structured content.
async fn call(client: &RunningService<RoleClient, ()>, tool: &str, args: Value) -> (bool, String, Value) {
    let args = args.as_object().cloned().unwrap();
    let r =
        client.call_tool(CallToolRequestParams::new(tool.to_string()).with_arguments(args)).await.unwrap();
    let text = r.content.iter().filter_map(|c| c.as_text().map(|t| t.text.clone())).collect();
    (r.is_error == Some(true), text, r.structured_content.unwrap_or(Value::Null))
}

async fn capture(client: &RunningService<RoleClient, ()>, device: &str) -> (bool, String, Value) {
    let (failed, text, _) = call(client, "device", json!({ "action": "connect", "device": device })).await;
    assert!(!failed, "{text}");
    let config = json!({ "channels": [0], "sampleRateHz": 1e8, "samples": 1000, "mode": "stream" });
    call(client, "capture", json!({ "action": "start", "device": device, "config": config })).await
}

#[tokio::test]
async fn a_capture_that_makes_no_data_is_an_error_that_says_why() {
    let client = client().await;
    for (device, why) in [(SILENT, "delivered no data"), (BUSY, "busy with another capture")] {
        let (failed, text, _) = capture(&client, device).await;
        assert!(failed, "{device} reported success: {text}");
        assert!(text.contains("Nothing was recorded"), "{text}");
        assert!(text.contains(device) && text.contains(why), "{text}");
        assert!(!text.contains("Captured"), "{text}");
    }
    let (_, text, _) = call(&client, "session", json!({})).await;
    assert!(text.starts_with("No captures are open."), "{text}");
}

#[tokio::test]
async fn a_normal_capture_still_reports_what_was_captured() {
    let client = client().await;
    let (failed, text, _) = capture(&client, "synthetic/mix").await;
    assert!(!failed, "{text}");
    assert!(text.starts_with("Captured ") && text.ends_with("Next: summarize it."), "{text}");
}
