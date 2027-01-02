//! The engine shared by every MCP client: commands run one at a time behind a lock, and engine
//! events are fanned out to async listeners.

use std::path::Path;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use serde_json::Value;
use tokio::sync::broadcast;

use logica_engine::contract::Safety;
use logica_engine::{
    Actor, CommandError, Ended, Ending, Engine, ErrorCode, Event, Invocation, Kept, Underway,
};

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
    /// Reached without the lock, for the same reason.
    underway: Underway,
    /// The commands under way that write a file, which can take minutes.
    writing: AtomicUsize,
    /// Tests: how long such a command takes, in milliseconds, holding the engine.
    slow_writes: AtomicU64,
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
        let underway = engine.underway();
        let shared = Arc::new(Shared {
            engine: Mutex::new(engine),
            events,
            allow_outputs,
            ending,
            underway,
            writing: AtomicUsize::new(0),
            slow_writes: AtomicU64::new(0),
        });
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

    /// Whether a capture runs or waits for its trigger, whoever started it. Answers at once,
    /// also while a command waits for that capture.
    pub fn is_capturing(&self) -> bool {
        self.underway.any()
    }

    /// Whether a command is writing a file now. Closing down waits for it, as ending it would
    /// leave the file cut off.
    pub fn is_writing_files(&self) -> bool {
        self.writing.load(Ordering::SeqCst) > 0
    }

    /// For the tests of that wait: every command that writes a file takes `by` longer.
    pub fn slow_writes(&self, by: Duration) {
        self.slow_writes.store(u64::try_from(by.as_millis()).unwrap_or(u64::MAX), Ordering::SeqCst);
    }

    /// Closes the engine down ([`Engine::shut_down`]); the time a command that is under way
    /// takes counts towards `limit`.
    pub fn shut_down(&self, limit: Duration, promised: &[String]) -> Ended {
        let until = Instant::now() + limit;
        let waits_for_a_file = self.is_writing_files();
        self.begin_ending();
        let mut engine = self.engine();
        // also after a long wait for the engine, the devices get a moment
        let left = until.saturating_duration_since(Instant::now()).max(Duration::from_millis(500));
        // after a file, which the app waits for, they get all of it
        let left = if waits_for_a_file { limit } else { left };
        engine.shut_down(left, promised)
    }

    /// Saves what [`Self::shut_down`] found to keep ([`Engine::keep_captures`]).
    pub fn keep_captures(&self, dir: &Path) -> Kept {
        self.engine().keep_captures(dir)
    }

    /// The last step of quitting ([`Engine::remove_working_files`]).
    pub fn remove_working_files(&self) {
        self.engine().remove_working_files();
    }

    /// Removes what an earlier run left in the folder of working captures and nobody can open.
    /// Only for the one program that uses the folder. Takes as long as reading those files; the
    /// engine works on meanwhile. Returns what was done, as sentences for the log.
    pub fn clear_leftovers(&self) -> Vec<String> {
        let found = self.engine().leftovers();
        let each = found.into_iter().map(|l| {
            let name = l.name();
            let gone = l.check().and_then(|w| self.engine().remove_leftover(&w));
            match gone {
                Ok(()) => format!("{name}, which an earlier run left without a save in it, was removed."),
                Err(stays) => stays,
            }
        });
        each.collect()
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
        let invocation = Invocation { command: command.into(), input };
        // Commands that leave the devices alone can take long; while one does, the outputs that
        // are on are within reach of a quit, which does not wait for the engine to switch them off.
        let uses_devices = ["device.", "output.", "capture.", "lease.", "firmware.", "session.", "history."]
            .iter()
            .any(|p| command.starts_with(p));
        let writes = matches!(command, "file.save" | "analog.export");
        // counted before the wait for the engine, so that closing down knows of it
        if writes {
            self.writing.fetch_add(1, Ordering::SeqCst);
        }
        let result = {
            let mut engine = self.engine();
            let aside = if uses_devices { Vec::new() } else { engine.set_outputs_aside() };
            if writes {
                std::thread::sleep(Duration::from_millis(self.slow_writes.load(Ordering::SeqCst)));
            }
            let result = engine.execute(actor, &invocation);
            engine.take_back(aside);
            result
        };
        if writes {
            self.writing.fetch_sub(1, Ordering::SeqCst);
        }
        result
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

#[cfg(test)]
mod tests {
    use super::*;
    use logica_core::Level;
    use logica_core::capture::ChannelInfo;
    use logica_device::{
        Block, BlockSink, Capabilities, CaptureConfig, Device, DeviceError, DeviceInfo, Output, RunOutcome,
        StopSignal, VirtualDriver,
    };
    use logica_engine::EngineConfig;
    use serde_json::json;
    use std::sync::Arc;

    /// A device with one output. Its capture runs until stopped, or waits for a trigger that
    /// never comes, and like the DLA's it takes no output change meanwhile.
    struct Driver {
        on: Arc<std::sync::atomic::AtomicBool>,
        trigger_waits: bool,
        /// Set to fail the captures, as when the analyser is unplugged.
        lost: Arc<std::sync::atomic::AtomicBool>,
    }

    struct Made(
        Box<dyn Device>,
        Capabilities,
        Output,
        Arc<std::sync::atomic::AtomicBool>,
        bool,
        Arc<std::sync::atomic::AtomicBool>,
    );

    impl Device for Made {
        fn gone(&mut self) -> bool {
            false
        }
        fn info(&self) -> &DeviceInfo {
            self.0.info()
        }
        fn capabilities(&self) -> &Capabilities {
            &self.1
        }
        fn configure(&mut self, _: &CaptureConfig) -> Result<(), DeviceError> {
            Ok(())
        }
        fn run(&mut self, sink: &mut dyn BlockSink, stop: &StopSignal) -> Result<RunOutcome, DeviceError> {
            let channel = ChannelInfo {
                index: 0,
                name: "CH0".into(),
                colour: None,
                enabled: true,
                threshold_volts: None,
            };
            sink.begin(&[channel], &[Level::Low], 1e6)?;
            let mut end = 0;
            while !stop.is_stopped() {
                if self.5.load(Ordering::SeqCst) {
                    return Err(DeviceError::new("The analyser was unplugged."));
                }
                if !self.4 {
                    end += 100;
                    sink.block(Block::Advance { end })?;
                }
                std::thread::sleep(Duration::from_millis(1));
            }
            Ok(RunOutcome { samples: end, stopped: true })
        }
        fn set_output(&mut self, output: Output) -> Result<(), DeviceError> {
            self.2 = output;
            self.3.store(output.enabled, Ordering::SeqCst);
            Ok(())
        }
        fn output_state(&self, _: u32) -> Option<Output> {
            Some(self.2)
        }
        fn close(&mut self) {}
    }

    impl VirtualDriver for Driver {
        fn id(&self) -> &str {
            "made"
        }
        fn name(&self) -> &str {
            "Made-up device"
        }
        fn enumerate(&self) -> Vec<DeviceInfo> {
            let mut info = logica_synthetic::SyntheticDriver.enumerate().remove(0);
            info.id = "made/a".into();
            info.driver = "made".into();
            let mut other = info.clone();
            other.id = "made/b".into();
            vec![info, other]
        }
        fn open(&self, _: &str) -> Result<Box<dyn Device>, DeviceError> {
            let inner = logica_synthetic::SyntheticDriver.open("synthetic/mix")?;
            let capabilities = Capabilities { outputs: 1, ..inner.capabilities().clone() };
            let output = Output { index: 0, enabled: false, frequency_hz: 1e3, duty_percent: 50.0 };
            let (on, lost) = (self.on.clone(), self.lost.clone());
            Ok(Box::new(Made(inner, capabilities, output, on, self.trigger_waits, lost)))
        }
    }

    /// A save that takes five seconds holds the engine; quitting switches the output off at once.
    fn output_goes_off_during_a_save(capture: Option<bool>) {
        let on = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let mut engine = Engine::new(EngineConfig::default());
        let trigger_waits = capture == Some(true);
        engine.add_driver(Box::new(Driver { on: on.clone(), trigger_waits, lost: Default::default() }));
        let shared = Shared::new(engine, true);
        let run = |command: &str, input| shared.run(&Actor::User, command, input).unwrap();
        run("device.list", json!({}));
        run("device.connect", json!({ "device": "made/a" }));
        let output = json!({ "index": 0, "enabled": true, "frequencyHz": 1e3, "dutyPercent": 50.0 });
        run("output.set", json!({ "device": "made/a", "output": output }));
        if capture.is_some() {
            let config = json!({ "channels": [0], "sampleRateHz": 1e6, "samples": 1_000_000_000u64, "mode": "stream" });
            run("device.configure", json!({ "device": "made/a", "config": config }));
            run("capture.start", json!({ "device": "made/a", "wait": false }));
        }
        shared.slow_writes(Duration::from_secs(5));
        let saving = {
            let shared = shared.clone();
            let input = json!({ "capture": "c9", "path": "x.lacap" });
            std::thread::spawn(move || shared.run(&Actor::User, "file.save", input).is_err())
        };
        while !shared.is_writing_files() {
            std::thread::yield_now();
        }
        std::thread::sleep(Duration::from_millis(200));
        assert!(on.load(Ordering::SeqCst), "it is on while the save runs");

        let began = Instant::now();
        shared.begin_ending();
        while on.load(Ordering::SeqCst) {
            assert!(began.elapsed() < Duration::from_secs(1), "the output waited for the save");
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(!saving.is_finished(), "the save still held the engine");
        assert!(saving.join().unwrap());
        let ended = shared.shut_down(Duration::from_secs(2), &[]);
        assert!(ended.problems.is_empty(), "{:?}", ended.problems);
    }

    #[test]
    fn an_idle_output_goes_off_while_a_save_holds_the_engine() {
        output_goes_off_during_a_save(None);
    }

    #[test]
    fn an_output_goes_off_in_a_capture_while_a_save_holds_the_engine() {
        output_goes_off_during_a_save(Some(false));
    }

    #[test]
    fn an_output_goes_off_while_a_capture_waits_for_its_trigger_and_a_save_holds_the_engine() {
        output_goes_off_during_a_save(Some(true));
    }

    /// Two devices, connected and set to capture `samples`.
    fn two_devices(trigger_waits: bool, samples: u64) -> (Arc<Shared>, Arc<std::sync::atomic::AtomicBool>) {
        let lost = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let mut engine = Engine::new(EngineConfig::default());
        engine.add_driver(Box::new(Driver { on: Default::default(), trigger_waits, lost: lost.clone() }));
        let shared = Shared::new(engine, false);
        shared.run(&Actor::User, "device.list", json!({})).unwrap();
        for device in ["made/a", "made/b"] {
            let config =
                json!({ "channels": [0], "sampleRateHz": 1e6, "samples": samples, "mode": "stream" });
            shared.run(&Actor::User, "device.connect", json!({ "device": device })).unwrap();
            let input = json!({ "device": device, "config": config });
            shared.run(&Actor::User, "device.configure", input).unwrap();
        }
        (shared, lost)
    }

    fn start(shared: &Shared, device: &str, wait: bool) -> Value {
        shared.run(&Actor::User, "capture.start", json!({ "device": device, "wait": wait })).unwrap()
    }

    fn until(shared: &Shared, capturing: bool) {
        let began = Instant::now();
        while shared.is_capturing() != capturing {
            assert!(began.elapsed() < Duration::from_secs(10), "capturing stayed {}", !capturing);
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    #[test]
    fn capturing_lasts_until_the_last_capture_is_stopped_or_closed() {
        let (shared, _) = two_devices(true, 1_000);
        assert!(!shared.is_capturing());
        // both wait for a trigger that never comes
        start(&shared, "made/a", false);
        let second = start(&shared, "made/b", false);
        assert!(shared.is_capturing());
        shared.run(&Actor::User, "capture.stop", json!({ "device": "made/a" })).unwrap();
        assert!(shared.is_capturing(), "the other one still waits");
        // its tab appears once it has data, which this one never has
        shared.run(&Actor::User, "capture.stop", json!({ "device": "made/b" })).unwrap();
        assert!(!shared.is_capturing());
        assert!(second["id"].is_string());

        let (shared, _) = two_devices(false, 1_000_000_000);
        let id = start(&shared, "made/a", false)["id"].clone();
        // a capture can be closed once its first data has made its tab
        let began = Instant::now();
        while shared.run(&Actor::User, "capture.close", json!({ "capture": id })).is_err() {
            assert!(began.elapsed() < Duration::from_secs(10));
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(!shared.is_capturing());
    }

    #[test]
    fn a_capture_that_finishes_or_fails_is_no_longer_capturing() {
        // the made-up device never finishes; the synthetic one does at its number of samples
        let mut engine = Engine::new(EngineConfig::default());
        engine.add_driver(Box::new(logica_synthetic::SyntheticDriver));
        let shared = Shared::new(engine, false);
        let device = "synthetic/mix";
        shared.run(&Actor::User, "device.list", json!({})).unwrap();
        shared.run(&Actor::User, "device.connect", json!({ "device": device })).unwrap();
        let config = json!({ "channels": [0], "sampleRateHz": 100e6, "samples": 1_000, "mode": "buffer" });
        shared.run(&Actor::User, "device.configure", json!({ "device": device, "config": config })).unwrap();
        start(&shared, device, false);
        until(&shared, false);
        let s = shared.run(&Actor::User, "session.get", json!({})).unwrap();
        assert_eq!(s["captures"][0]["state"], "complete");

        let (shared, lost) = two_devices(true, 1_000);
        start(&shared, "made/a", false);
        assert!(shared.is_capturing());
        lost.store(true, Ordering::SeqCst);
        until(&shared, false);
    }

    #[test]
    fn a_command_waiting_for_its_capture_is_capturing_until_the_app_quits() {
        let (shared, _) = two_devices(true, 1_000);
        let waiting = {
            let shared = shared.clone();
            let input = json!({ "device": "made/a" });
            std::thread::spawn(move || shared.run(&Actor::User, "capture.start", input).is_ok())
        };
        // answered while that command holds the engine
        until(&shared, true);
        shared.shut_down(Duration::from_secs(5), &[]);
        waiting.join().unwrap();
        assert!(!shared.is_capturing());
    }

    #[test]
    fn closing_down_knows_of_a_file_being_written_and_waits_for_it() {
        let shared = Shared::new(Engine::new(EngineConfig::default()), false);
        shared.slow_writes(Duration::from_millis(600));
        assert!(!shared.is_writing_files());
        let saving = {
            let shared = shared.clone();
            let input = serde_json::json!({ "capture": "c1", "path": "x.lacap" });
            std::thread::spawn(move || shared.run(&Actor::User, "file.save", input).is_err())
        };
        let began = Instant::now();
        while !shared.is_writing_files() {
            assert!(began.elapsed() < Duration::from_secs(5));
            std::thread::yield_now();
        }
        shared.shut_down(Duration::from_millis(100), &[]);
        assert!(began.elapsed() >= Duration::from_millis(500), "it waited for the command");
        assert!(saving.join().unwrap(), "there is no such capture");
        assert!(!shared.is_writing_files());
    }
}
