//! The engine shared by every MCP client: commands run one at a time behind a lock, and engine
//! events are fanned out to async listeners.

use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use serde_json::Value;
use tokio::sync::broadcast;

use logica_engine::contract::Safety;
use logica_engine::{Actor, CommandError, Ended, Ending, Engine, ErrorCode, Event, Invocation, Kept};

/// How long the pump rests between two takes of a running capture's data. A device thread
/// waits once the engine's queue of deliveries is full, so the rest bounds the rate a capture
/// can arrive at: resting 50 ms after each take held a DLA at 100 MS/s to under 1 MS/s with the
/// engine nearly idle; 2 ms let it reach 15 MS/s (issue 183).
const PUMP_CAPTURING: Duration = Duration::from_millis(2);
/// How often the pump looks whether a capture runs.
const PUMP_IDLE: Duration = Duration::from_millis(50);

/// Engine plus the event fan-out. Cheap to clone through `Arc`.
pub struct Shared {
    engine: Mutex<Engine>,
    events: broadcast::Sender<Event>,
    /// A headless engine has no one to ask, so it refuses `output` commands unless allowed (`docs/user/mcp.md`).
    allow_outputs: bool,
    /// Reached without the engine's lock, which a command that waits for a capture holds.
    ending: Ending,
}

impl Shared {
    pub fn new(mut engine: Engine, allow_outputs: bool) -> Arc<Self> {
        let rx = engine.subscribe();
        let (events, _) = broadcast::channel(1024);
        let tx = events.clone();
        // ends when the engine (and with it the sending side) is dropped
        std::thread::spawn(move || {
            while let Ok(e) = rx.recv() {
                let _ = tx.send(e);
            }
        });
        let ending = engine.ending();
        let shared = Arc::new(Shared { engine: Mutex::new(engine), events, allow_outputs, ending });
        // while a capture runs, take in its data regularly so the live view and live decoders
        // keep up without any client asking; ends when the engine is dropped
        let weak = Arc::downgrade(&shared);
        std::thread::spawn(move || {
            let mut rest = PUMP_IDLE;
            loop {
                std::thread::sleep(rest);
                let Some(s) = weak.upgrade() else { break };
                let mut e = s.engine();
                rest = if e.is_busy() {
                    e.poll();
                    PUMP_CAPTURING
                } else {
                    PUMP_IDLE
                };
            }
        });
        shared
    }

    pub fn engine(&self) -> MutexGuard<'_, Engine> {
        // a panic inside a command leaves the engine usable; the history is append-only
        self.engine.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub fn events(&self) -> broadcast::Receiver<Event> {
        self.events.subscribe()
    }

    /// Says that the program quits, which stops the captures at once; [`Self::shut_down`]
    /// does the rest.
    pub fn begin_ending(&self) {
        self.ending.begin();
    }

    /// Closes the engine down ([`Engine::shut_down`]); the time a command that is under way
    /// takes counts towards `limit`.
    pub fn shut_down(&self, limit: Duration, promised: &[String]) -> Ended {
        let until = Instant::now() + limit;
        self.begin_ending();
        let mut engine = self.engine();
        // also after a long wait for the engine, the devices get a moment
        let left = until.saturating_duration_since(Instant::now()).max(Duration::from_millis(500));
        engine.shut_down(left, promised)
    }

    /// Saves what [`Self::shut_down`] found to keep ([`Engine::keep_captures`]).
    pub fn keep_captures(&self, dir: &Path) -> Kept {
        self.engine().keep_captures(dir)
    }

    /// Runs one command, applying the output rule of this engine.
    pub fn run(&self, actor: &Actor, command: &str, input: Value) -> Result<Value, CommandError> {
        if !self.allow_outputs
            && logica_engine::commands::spec(command).is_some_and(|s| s.safety == Safety::Output)
        {
            return Err(CommandError::new(
                ErrorCode::NotAllowed,
                format!(
                    "{command} drives a device output. This engine runs without a window, so no one can confirm it; start it with --allow-outputs to permit outputs."
                ),
            ));
        }
        self.engine().execute(actor, &Invocation { command: command.into(), input })
    }

    /// Runs one command off the async runtime.
    pub async fn run_async(
        self: &Arc<Self>,
        actor: Actor,
        command: String,
        input: Value,
    ) -> Result<Value, CommandError> {
        let me = self.clone();
        tokio::task::spawn_blocking(move || me.run(&actor, &command, input)).await.unwrap_or_else(|e| {
            Err(CommandError::new(ErrorCode::Failed, format!("The command stopped: {e}.")))
        })
    }
}
