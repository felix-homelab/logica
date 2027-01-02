//! The Node-API module that loads the engine into Electron's engine process (`docs/architecture.md`, ADR 0002).
//! Commands run on libuv's worker threads and resolve a Promise, so the host's event loop never
//! waits on the engine. Answers and events cross as JSON text; the host passes them on unchanged.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use napi::bindgen_prelude::AsyncTask;
use napi::{Env, Task};
use napi_derive::napi;
use serde_json::{Value, json};
use tokio::sync::broadcast::{self, error::TryRecvError};

use logica_engine::{Actor, Engine, EngineConfig, Event};
use logica_mcp::http::HttpServer;
use logica_mcp::{Shared, lock};

/// The app's MCP endpoint (`docs/user/mcp.md`, ADR 0007): served on 127.0.0.1 and announced in the lock
/// file. Plain Rust, so it is tested without Node.
pub struct McpEndpoint {
    runtime: tokio::runtime::Runtime,
    running: Mutex<Option<(HttpServer, std::path::PathBuf, lock::Lock)>>,
}

impl McpEndpoint {
    pub fn new() -> Self {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("the engine's async runtime starts");
        McpEndpoint { runtime, running: Mutex::new(None) }
    }

    /// Starts serving and writes the lock file in `dir`; returns the port. Starting again keeps the
    /// first endpoint. Fails when another engine already serves this desktop.
    pub fn start(&self, shared: &Arc<Shared>, dir: &std::path::Path) -> Result<u16, String> {
        let mut slot = self.running.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some((s, _, _)) = slot.as_ref() {
            return Ok(s.addr.port());
        }
        let token = lock::new_token().map_err(|e| e.to_string())?;
        let server = self
            .runtime
            .block_on(logica_mcp::http::serve(shared.clone(), token))
            .map_err(|e| format!("MCP could not start: {e}"))?;
        let me = lock::Lock {
            pid: std::process::id(),
            port: server.addr.port(),
            token: server.token.clone(),
            api_version: logica_engine::contract::api_version(),
            headless: false,
        };
        if let Err(e) = lock::write(dir, &me) {
            self.runtime.block_on(server.stop());
            let why = if e.kind() == std::io::ErrorKind::AlreadyExists {
                "another Logica engine already serves agents on this desktop".to_string()
            } else {
                e.to_string()
            };
            return Err(format!("MCP was not started: {why}."));
        }
        let port = me.port;
        *slot = Some((server, dir.to_path_buf(), me));
        Ok(port)
    }

    /// Stops serving and removes the lock file.
    pub fn stop(&self) {
        let taken = self.running.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
        if let Some((server, dir, me)) = taken {
            lock::remove_if_ours(&dir, &me);
            self.runtime.block_on(server.stop());
        }
    }
}

impl Default for McpEndpoint {
    fn default() -> Self {
        Self::new()
    }
}

/// The engine of the app.
#[napi]
pub struct LogicaEngine {
    shared: Arc<Shared>,
    events: Arc<Mutex<broadcast::Receiver<Event>>>,
    mcp: McpEndpoint,
    work_dir: std::path::PathBuf,
}

#[napi]
impl LogicaEngine {
    /// `workDir`: where working captures go (the data folder, `docs/architecture.md`); `cacheMb`: the chunk cache
    /// (`docs/architecture.md`; the settings' memory for capture data), the engine's default when absent.
    #[napi(constructor)]
    pub fn new(work_dir: String, cache_mb: Option<u32>) -> Self {
        let work_dir = std::path::PathBuf::from(work_dir);
        let mut cfg = EngineConfig {
            data_dir: Some(work_dir.clone()),
            vla_addresses: EngineConfig::vla_from_env(),
            usb: EngineConfig::usb_from_env(),
            guard: logica_engine::guard::GuardConfig::from_env(),
            ..EngineConfig::default()
        };
        if let Some(mb) = cache_mb.filter(|mb| *mb >= 16) {
            cfg.cache_budget = usize::try_from(mb).unwrap_or(usize::MAX).saturating_mul(1 << 20);
        }
        let mut engine = Engine::new(cfg);
        // the window's tests of the firmware update run against a pretend device; the value is
        // how many milliseconds each hundredth of its update takes
        let pretend =
            std::env::var("LOGICA_TEST_FIRMWARE_DEVICE").ok().and_then(|v| v.trim().parse::<u64>().ok());
        if let Some(ms) = pretend {
            engine.add_driver(Box::new(logica_engine::waiting_device::WaitingDriver::new(
                std::time::Duration::from_millis(ms.min(1000)),
            )));
        }
        // the window's tests of what it says about a DLA's firmware run against a pretend one
        if let Ok(state) = std::env::var("LOGICA_TEST_DLA") {
            engine.add_driver(Box::new(logica_engine::waiting_device::PretendDla::new(&state)));
        }
        // the window confirms every output with the person; the engine refuses agents' output
        // commands and MCP does not offer them (ADR 0008)
        let shared = Shared::new(engine, true);
        // the window's test of a quit while a file is saved
        if let Some(ms) =
            std::env::var("LOGICA_TEST_SLOW_SAVE").ok().and_then(|v| v.trim().parse::<u64>().ok())
        {
            shared.slow_writes(Duration::from_millis(ms.min(10_000)));
        }
        let events = Arc::new(Mutex::new(shared.events()));
        LogicaEngine { shared, events, mcp: McpEndpoint::new(), work_dir }
    }

    /// Serves MCP on 127.0.0.1 and announces it in the lock file in `dataDir`. Returns the port.
    #[napi]
    pub fn start_mcp(&self, data_dir: String) -> napi::Result<u32> {
        self.mcp
            .start(&self.shared, std::path::Path::new(&data_dir))
            .map(u32::from)
            .map_err(napi::Error::from_reason)
    }

    /// Stops serving MCP and removes the lock file.
    #[napi]
    pub fn stop_mcp(&self) {
        self.mcp.stop();
    }

    /// The first step of the app's quit; not part of the command API. Captures stop at once,
    /// also those a command waits for. Resolves within about `limitMs`, every device closed, to
    /// `{"toKeep":n,"problems":[…]}`. `promised`: captures the person was told are kept.
    #[napi]
    pub fn shutdown(&self, limit_ms: u32, promised: Vec<String>) -> AsyncTask<Shutdown> {
        self.shared.begin_ending();
        AsyncTask::new(Shutdown {
            shared: self.shared.clone(),
            limit: Duration::from_millis(limit_ms.into()),
            promised,
        })
    }

    /// Whether a capture runs or waits for its trigger, whoever started it. Never waits for the
    /// engine.
    #[napi]
    pub fn capturing(&self) -> bool {
        self.shared.is_capturing()
    }

    /// Whether a command is writing a file; [`Self::shutdown`] then takes as long as that does,
    /// and the app is to say so instead of ending the process.
    #[napi]
    pub fn writing_files(&self) -> bool {
        self.shared.is_writing_files()
    }

    /// The second step: saves those captures in `kept` in the working folder and resolves to
    /// `{"kept":[…],"problems":[…]}`, the problems being captures that are lost.
    #[napi]
    pub fn keep_captures(&self) -> AsyncTask<KeepCaptures> {
        AsyncTask::new(KeepCaptures { shared: self.shared.clone(), dir: self.work_dir.join("kept") })
    }

    /// The last step: removes the working files of the captures still open, which nobody can
    /// open once the process ends. Not those of captures that were to be kept and are not.
    #[napi]
    pub fn remove_working_files(&self) -> AsyncTask<RemoveWorkingFiles> {
        AsyncTask::new(RemoveWorkingFiles(self.shared.clone()))
    }

    /// Removes the working files an earlier run left and nobody can open. Only the one app with
    /// this data folder calls it, and before [`Self::start_mcp`]: a lock file in `dataDir` that
    /// somebody answers for is another engine's, and then every file stays. Resolves to a JSON
    /// array of what was done, as sentences for the log.
    #[napi]
    pub fn clear_leftovers(&self, data_dir: String) -> AsyncTask<ClearLeftovers> {
        AsyncTask::new(ClearLeftovers {
            shared: self.shared.clone(),
            other: another_runs(std::path::Path::new(&data_dir)),
        })
    }

    /// The command API version, "major.minor".
    #[napi]
    pub fn api_version(&self) -> String {
        logica_engine::contract::api_version()
    }

    /// Runs a command. Resolves to `{"ok":true,"output":…}` or `{"ok":false,"error":{code,message}}`
    /// as JSON text; it never rejects for a command error.
    #[napi]
    pub fn execute(&self, actor: String, command: String, input: String) -> AsyncTask<Execute> {
        AsyncTask::new(Execute { shared: self.shared.clone(), actor, command, input })
    }

    /// Waits up to `timeoutMs` for engine events and resolves to a JSON array of them (empty when
    /// none came).
    #[napi]
    pub fn next_events(&self, timeout_ms: u32) -> AsyncTask<NextEvents> {
        AsyncTask::new(NextEvents {
            events: self.events.clone(),
            timeout: Duration::from_millis(timeout_ms.into()),
        })
    }
}

pub struct Shutdown {
    shared: Arc<Shared>,
    limit: Duration,
    promised: Vec<String>,
}

fn failed(e: serde_json::Error) -> napi::Error {
    napi::Error::from_reason(e.to_string())
}

impl Task for Shutdown {
    type Output = String;
    type JsValue = String;

    fn compute(&mut self) -> napi::Result<String> {
        serde_json::to_string(&self.shared.shut_down(self.limit, &self.promised)).map_err(failed)
    }

    fn resolve(&mut self, _: Env, output: String) -> napi::Result<String> {
        Ok(output)
    }
}

pub struct KeepCaptures {
    shared: Arc<Shared>,
    dir: std::path::PathBuf,
}

impl Task for KeepCaptures {
    type Output = String;
    type JsValue = String;

    fn compute(&mut self) -> napi::Result<String> {
        // the window's test of what is shown while a long capture is saved
        let slow = std::env::var("LOGICA_TEST_SLOW_KEEP").ok().and_then(|v| v.trim().parse::<u64>().ok());
        if let Some(ms) = slow {
            std::thread::sleep(Duration::from_millis(ms.min(10_000)));
        }
        serde_json::to_string(&self.shared.keep_captures(&self.dir)).map_err(failed)
    }

    fn resolve(&mut self, _: Env, output: String) -> napi::Result<String> {
        Ok(output)
    }
}

pub struct RemoveWorkingFiles(Arc<Shared>);

impl Task for RemoveWorkingFiles {
    type Output = ();
    type JsValue = ();

    fn compute(&mut self) -> napi::Result<()> {
        self.0.remove_working_files();
        Ok(())
    }

    fn resolve(&mut self, _: Env, (): ()) -> napi::Result<()> {
        Ok(())
    }
}

pub struct ClearLeftovers {
    shared: Arc<Shared>,
    /// Whether another engine runs.
    other: bool,
}

/// Whether an engine answers for the lock file in `data_dir`.
fn another_runs(data_dir: &std::path::Path) -> bool {
    lock::running(data_dir).is_some()
}

/// What [`LogicaEngine::clear_leftovers`] did.
fn cleared(shared: &Shared, other: bool) -> Vec<String> {
    if other {
        return vec!["Working files of an earlier run stay, as another Logica engine is running.".into()];
    }
    shared.clear_leftovers()
}

impl Task for ClearLeftovers {
    type Output = String;
    type JsValue = String;

    fn compute(&mut self) -> napi::Result<String> {
        serde_json::to_string(&cleared(&self.shared, self.other)).map_err(failed)
    }

    fn resolve(&mut self, _: Env, output: String) -> napi::Result<String> {
        Ok(output)
    }
}

pub struct Execute {
    shared: Arc<Shared>,
    actor: String,
    command: String,
    input: String,
}

fn envelope(r: Result<Value, (String, String)>) -> String {
    match r {
        Ok(output) => json!({ "ok": true, "output": output }),
        Err((code, message)) => json!({ "ok": false, "error": { "code": code, "message": message } }),
    }
    .to_string()
}

/// Runs one command and wraps the answer (also used by the tests, without Node).
pub fn run(shared: &Shared, actor: &str, command: &str, input: &str) -> String {
    let actor: Actor = match serde_json::from_value(Value::String(actor.into())) {
        Ok(a) => a,
        Err(_) => {
            return envelope(Err((
                "invalid-input".into(),
                format!("\"{actor}\" is not an actor: user, cli or agent:<name>."),
            )));
        }
    };
    let input: Value = match serde_json::from_str(if input.trim().is_empty() { "{}" } else { input }) {
        Ok(v) => v,
        Err(e) => {
            return envelope(Err((
                "invalid-input".into(),
                format!("The input of {command} is not JSON: {e}."),
            )));
        }
    };
    envelope(shared.run(&actor, command, input).map_err(|e| {
        let code =
            serde_json::to_value(e.code).ok().and_then(|v| v.as_str().map(String::from)).unwrap_or_default();
        (code, e.message)
    }))
}

impl Task for Execute {
    type Output = String;
    type JsValue = String;

    fn compute(&mut self) -> napi::Result<String> {
        Ok(run(&self.shared, &self.actor, &self.command, &self.input))
    }

    fn resolve(&mut self, _: Env, output: String) -> napi::Result<String> {
        Ok(output)
    }
}

pub struct NextEvents {
    events: Arc<Mutex<broadcast::Receiver<Event>>>,
    timeout: Duration,
}

/// Collects the events that arrive within `timeout` (returns early once some arrived).
pub fn wait_events(rx: &Mutex<broadcast::Receiver<Event>>, timeout: Duration) -> String {
    let until = Instant::now() + timeout;
    let mut rx = rx.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut out = Vec::new();
    loop {
        match rx.try_recv() {
            Ok(e) => out.push(serde_json::to_value(&e).unwrap_or(Value::Null)),
            Err(TryRecvError::Lagged(n)) => out.push(json!({ "event": "lagged", "missed": n })),
            Err(TryRecvError::Empty) => {
                if !out.is_empty() || Instant::now() >= until {
                    break;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(TryRecvError::Closed) => break,
        }
    }
    Value::Array(out).to_string()
}

impl Task for NextEvents {
    type Output = String;
    type JsValue = String;

    fn compute(&mut self) -> napi::Result<String> {
        Ok(wait_events(&self.events, self.timeout))
    }

    fn resolve(&mut self, _: Env, output: String) -> napi::Result<String> {
        Ok(output)
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_app_serves_mcp_once_and_announces_it() {
        let dir = std::env::temp_dir().join(format!("logica-node-mcp-{}", std::process::id()));
        let _ = std::fs::remove_file(lock::path(&dir));
        let (s, mcp) = (shared(), McpEndpoint::new());
        let port = mcp.start(&s, &dir).unwrap();
        assert_eq!(mcp.start(&s, &dir).unwrap(), port, "a second start keeps the first");
        let l = lock::running(&dir).expect("the lock names a live endpoint");
        assert_eq!((l.port, l.headless), (port, false));
        // a second app on the same desktop is told why it does not serve
        let why = McpEndpoint::new().start(&shared(), &dir).unwrap_err();
        assert!(why.contains("another Logica engine already serves agents"), "{why}");
        mcp.stop();
        assert!(!lock::path(&dir).exists());
        mcp.stop();
        let _ = std::fs::remove_dir(&dir);
    }

    #[test]
    fn leftovers_stay_while_another_engine_answers_for_the_lock_file() {
        let dir = std::env::temp_dir().join(format!("logica-node-left-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let work = dir.join("captures");
        std::fs::create_dir_all(&work).unwrap();
        // the header of a .lacap and no save
        let file = work.join("c3.lacap");
        std::fs::write(&file, b"LACAP\0\r\n\x01\0\0\0\0\0\0\0").unwrap();
        let other = McpEndpoint::new();
        other.start(&shared(), &dir).unwrap();
        let ours =
            Shared::new(Engine::new(EngineConfig { data_dir: Some(work), ..Default::default() }), false);

        let said = cleared(&ours, another_runs(&dir)).join("\n");
        assert!(said.contains("another Logica engine is running") && file.exists(), "{said}");

        other.stop();
        let said = cleared(&ours, another_runs(&dir)).join("\n");
        assert!(said.contains("c3.lacap") && said.contains("was removed") && !file.exists(), "{said}");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    use super::*;

    fn shared() -> Arc<Shared> {
        Shared::new(Engine::new(EngineConfig::default()), false)
    }

    #[test]
    fn answers_are_envelopes_and_errors_never_throw() {
        let s = shared();
        let v: Value = serde_json::from_str(&run(&s, "user", "session.get", "")).unwrap();
        assert_eq!(v["ok"], true);
        assert_eq!(v["output"]["apiVersion"], "1.0");
        let v: Value =
            serde_json::from_str(&run(&s, "user", "capture.close", r#"{"capture":"c9"}"#)).unwrap();
        assert_eq!((v["ok"].as_bool(), v["error"]["code"].as_str()), (Some(false), Some("not-found")));
        let v: Value = serde_json::from_str(&run(&s, "robot", "session.get", "{}")).unwrap();
        assert!(v["error"]["message"].as_str().unwrap().contains("is not an actor"));
        let v: Value = serde_json::from_str(&run(&s, "user", "session.get", "{nope")).unwrap();
        assert!(v["error"]["message"].as_str().unwrap().contains("is not JSON"));
    }

    #[test]
    fn events_arrive_or_the_wait_ends_empty() {
        let s = shared();
        let rx = Mutex::new(s.events());
        let t = Instant::now();
        assert_eq!(wait_events(&rx, Duration::from_millis(30)), "[]");
        assert!(t.elapsed() >= Duration::from_millis(30));
        let path =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/captures/1_UART_easy.demo");
        run(&s, "user", "file.open", &json!({ "path": path }).to_string());
        // a wait returns with the first events, so what the command causes can take several
        let wanted = ["command.executed", "state.changed"];
        let mut kinds: Vec<String> = Vec::new();
        let until = Instant::now() + Duration::from_secs(5);
        while !wanted.iter().all(|w| kinds.iter().any(|k| k == w)) && Instant::now() < until {
            let v: Value = serde_json::from_str(&wait_events(&rx, Duration::from_millis(200))).unwrap();
            kinds.extend(v.as_array().unwrap().iter().filter_map(|e| e["event"].as_str()).map(String::from));
        }
        assert!(wanted.iter().all(|w| kinds.iter().any(|k| k == w)), "{kinds:?}");
    }
}
