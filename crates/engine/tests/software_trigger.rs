//! A capture with a trigger through the command API (#508, ADR 0026): who looks for it on which
//! device, every refusal, and what a capture keeps whose trigger Logica looks for. How the search and
//! the intake do it is tested in `src/search/tests.rs`.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use logica_core::Level;
use logica_core::capture::ChannelInfo;
use logica_device::{
    Block, BlockSink, Capabilities, CaptureConfig, CaptureMode, Device, DeviceError, DeviceInfo, OwnTrigger,
    RunOutcome, StopSignal, VirtualDriver,
};
use logica_engine::guard::GuardConfig;
use logica_engine::{Actor, Engine, EngineConfig, ErrorCode, Invocation};
use logica_protocols::synth::{Lane, UartOptions, text_bytes, uart_send};

/// A chunk of the store: what is dropped is whole ones.
const C: u64 = 1 << 24;
const RATE: f64 = 1e6;
/// The most samples a capture can have.
const MOST: u64 = (1 << 53) - 1;
const SOON: Duration = Duration::from_secs(60);

/// A device whose channels have known edges. It sends what `allowed` lets it.
#[derive(Clone)]
struct Script {
    id: &'static str,
    capabilities: Capabilities,
    /// The level a channel begins with, and its edges; the others stay LOW.
    signal: BTreeMap<u32, (Level, Vec<u64>)>,
    allowed: Arc<AtomicU64>,
    /// Why it refuses every trigger, if it does.
    refuses: Option<&'static str>,
    /// Every configuration it took.
    told: Arc<Mutex<Vec<CaptureConfig>>>,
}

impl Script {
    fn last(&self) -> CaptureConfig {
        self.told.lock().unwrap().last().unwrap().clone()
    }
}

struct Opened(Script, DeviceInfo, Option<CaptureConfig>);

impl Device for Opened {
    fn gone(&mut self) -> bool {
        false
    }
    fn info(&self) -> &DeviceInfo {
        &self.1
    }
    fn capabilities(&self) -> &Capabilities {
        &self.0.capabilities
    }
    fn configure(&mut self, config: &CaptureConfig) -> Result<(), DeviceError> {
        self.0.capabilities.check(config)?;
        if let (Some(why), Some(_)) = (self.0.refuses, &config.trigger) {
            return Err(DeviceError::new(why));
        }
        self.0.told.lock().unwrap().push(config.clone());
        self.2 = Some(config.clone());
        Ok(())
    }
    fn run(&mut self, sink: &mut dyn BlockSink, stop: &StopSignal) -> Result<RunOutcome, DeviceError> {
        let (script, config) = (&self.0, self.2.as_ref().unwrap());
        let signal = |ch: &u32| script.signal.get(ch).cloned().unwrap_or((Level::Low, Vec::new()));
        let channels: Vec<ChannelInfo> = config
            .channels
            .iter()
            .map(|&index| ChannelInfo {
                index,
                name: format!("CH{index}"),
                colour: None,
                enabled: true,
                threshold_volts: None,
            })
            .collect();
        let signals: Vec<(Level, Vec<u64>)> = config.channels.iter().map(signal).collect();
        sink.begin(&channels, &signals.iter().map(|s| s.0).collect::<Vec<_>>(), RATE)?;
        if config.trigger.is_some() {
            sink.trigger(script.capabilities.own_trigger.before.min(config.samples - 1));
        }
        let mut at = 0;
        while at < config.samples && !stop.is_stopped() {
            let end = (at + C / 4).min(config.samples).min(script.allowed.load(Ordering::SeqCst));
            if end <= at {
                std::thread::sleep(Duration::from_millis(1));
                continue;
            }
            for (slot, (_, edges)) in signals.iter().enumerate() {
                let part = edges.partition_point(|&e| e < at)..edges.partition_point(|&e| e < end);
                sink.block(Block::Transitions { slot, edges: &edges[part] })?;
            }
            sink.block(Block::Advance { end })?;
            at = end;
        }
        Ok(RunOutcome { samples: at, stopped: at < config.samples })
    }
    fn close(&mut self) {}
}

impl VirtualDriver for Script {
    fn id(&self) -> &str {
        self.id
    }
    fn name(&self) -> &str {
        "Scripted"
    }
    fn enumerate(&self) -> Vec<DeviceInfo> {
        let mut info = logica_synthetic::SyntheticDriver.enumerate().remove(0);
        (info.id, info.driver) = (self.id.into(), self.id.into());
        vec![info]
    }
    fn open(&self, _: &str) -> Result<Box<dyn Device>, DeviceError> {
        Ok(Box::new(Opened(self.clone(), self.enumerate().remove(0), None)))
    }
}

/// A device that streams eight channels and has no trigger of its own, with edges on channel 0.
fn plain(id: &'static str, edges: &[u64]) -> Script {
    Script {
        id,
        capabilities: Capabilities {
            channels: (0..8).collect(),
            rates_hz: vec![RATE],
            modes: vec![CaptureMode::Stream],
            ..Capabilities::none()
        },
        signal: BTreeMap::from([(0, (Level::Low, edges.to_vec()))]),
        allowed: Arc::new(AtomicU64::new(u64::MAX)),
        refuses: None,
        told: Arc::default(),
    }
}

/// One with a trigger too, which keeps 32 samples before it in a stream.
fn with_trigger(id: &'static str) -> Script {
    let mut s = plain(id, &[5_000]);
    s.capabilities.modes.push(CaptureMode::Buffer);
    s.capabilities.trigger_levels = 2;
    s.capabilities.max_samples = Some(1 << 40);
    s.capabilities.own_trigger = OwnTrigger { most_count: 255, any_input: true, before: 32 };
    s
}

fn ask(e: &mut Engine, actor: &Actor, command: &str, input: Value) -> Result<Value, (ErrorCode, String)> {
    e.execute(actor, &Invocation { command: command.into(), input }).map_err(|x| (x.code, x.message))
}

fn run(e: &mut Engine, command: &str, input: Value) -> Value {
    ask(e, &Actor::User, command, input).unwrap_or_else(|(_, x)| panic!("{command}: {x}"))
}

/// Why the command is refused, as invalid input.
fn refused(e: &mut Engine, command: &str, input: Value) -> String {
    let (code, message) = ask(e, &Actor::User, command, input).expect_err(command);
    assert_eq!(code, ErrorCode::InvalidInput, "{message}");
    message
}

fn engine(scripts: &[&Script], config: EngineConfig) -> Engine {
    let mut e = Engine::new(config);
    for &s in scripts {
        e.add_driver(Box::new(s.clone()));
    }
    run(&mut e, "device.list", json!({}));
    for s in scripts {
        run(&mut e, "device.connect", json!({ "device": s.id }));
    }
    e
}

/// An engine with the devices connected, its intake on a thread or polled.
fn on(thread: bool, scripts: &[&Script]) -> Engine {
    engine(scripts, EngineConfig { intake_thread: thread, ..EngineConfig::default() })
}

fn level(channel: u32, kind: &str, count: u32) -> Value {
    json!({ "conditions": [{ "channel": channel, "kind": kind }], "count": count })
}

/// What `device.configure` takes: channels 0 and 2 for `samples`, with a trigger.
fn config(s: &Script, samples: u64, trigger: Value) -> Value {
    json!({ "device": s.id, "config": {
        "channels": [0, 2], "sampleRateHz": RATE, "samples": samples, "mode": "stream", "trigger": trigger
    }})
}

/// An edge on channel 0 that Logica looks for, with `before` samples before it.
fn edge(before: u64) -> Value {
    json!({ "levels": [level(0, "change", 1)], "by": "software", "beforeSeconds": before as f64 / RATE })
}

fn start(e: &mut Engine, s: &Script) -> String {
    let o = run(e, "capture.start", json!({ "device": s.id, "wait": false }));
    o["id"].as_str().unwrap().to_string()
}

fn summary(e: &mut Engine, id: &str) -> Value {
    let s = run(e, "session.get", json!({}));
    s["captures"].as_array().unwrap().iter().find(|c| c["id"] == id).cloned().unwrap_or_default()
}

fn wait_for(e: &mut Engine, what: &str, done: impl Fn(&mut Engine) -> bool) {
    let began = Instant::now();
    while !done(e) {
        assert!(began.elapsed() < SOON, "{what}");
        std::thread::sleep(Duration::from_millis(2));
        e.poll();
    }
}

/// Lets the device send up to `samples`, and waits for them.
fn up_to(e: &mut Engine, s: &Script, id: &str, samples: u64) {
    s.allowed.store(samples, Ordering::SeqCst);
    wait_for(e, "the samples do not come", |e| summary(e, id)["sampleCount"].as_u64() == Some(samples));
}

fn to_the_end(e: &mut Engine, id: &str) -> Value {
    wait_for(e, "the capture does not end", |e| !e.is_busy());
    summary(e, id)
}

/// The trigger, the first sample kept, the end, and how the capture ended.
fn kept(c: &Value) -> (Option<u64>, u64, u64, &str) {
    let first = c["firstSample"].as_u64().unwrap_or(0);
    (c["trigger"].as_u64(), first, c["sampleCount"].as_u64().unwrap(), c["state"].as_str().unwrap())
}

#[test]
fn every_device_says_who_can_look_for_its_trigger() {
    let mut buffer = plain("t/buffer", &[]);
    buffer.capabilities.modes = vec![CaptureMode::Buffer];
    let (both, streams) = (with_trigger("t/both"), plain("t/streams", &[]));
    let mut e = on(true, &[&both, &streams, &buffer]);
    let software = json!({ "levels": 16, "mostCount": 255, "steps": ["inputs"] });
    let hardware = json!({
        "levels": 2, "mostCount": 255, "steps": ["inputs"], "anyInput": true, "minBeforeSamples": 32
    });
    for (id, kinds) in [
        (both.id, json!({ "hardware": hardware, "software": software })),
        (streams.id, json!({ "software": software })),
        (buffer.id, json!({})),
    ] {
        for list in [run(&mut e, "device.list", json!({})), run(&mut e, "session.get", json!({}))] {
            let d = list["devices"].as_array().unwrap().iter().find(|d| d["info"]["id"] == id).unwrap();
            assert_eq!(d["triggerKinds"], kinds, "{id}");
        }
        assert_eq!(run(&mut e, "device.connect", json!({ "device": id }))["triggerKinds"], kinds);
    }
}

#[test]
fn the_analyser_looks_unless_it_has_no_trigger_or_logica_is_asked_to() {
    let (both, streams) = (with_trigger("t/both"), plain("t/streams", &[]));
    let mut e = on(true, &[&both, &streams]);
    let rising = |more: Value| {
        let mut t = json!({ "levels": [level(0, "rising", 1)] });
        t.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        t
    };
    for (s, trigger, hardware, samples) in [
        (&both, rising(json!({})), true, 1_000),
        (&both, rising(json!({ "by": "hardware", "beforeSeconds": 0 })), true, 1_000),
        // the length counts from the trigger, so what is before it is asked for besides
        (&both, rising(json!({ "beforeSeconds": 20e-6 })), true, 1_032),
        (&both, rising(json!({ "by": "software" })), false, 1 << 40),
        (&streams, rising(json!({})), false, MOST),
        (&streams, rising(json!({ "by": "software", "beforeSeconds": 2 })), false, MOST),
        (&streams, Value::Null, false, 1_000),
    ] {
        run(&mut e, "device.configure", config(s, 1_000, trigger.clone()));
        let told = s.last();
        assert_eq!((told.trigger.is_some(), told.samples), (hardware, samples), "{} {trigger}", s.id);
    }
    // the last configuration had no trigger: nothing of the one before is left
    let c = run(&mut e, "capture.start", json!({ "device": streams.id }));
    assert_eq!(kept(&c["capture"]), (None, 0, 1_000, "complete"));
    // the analyser's own trigger is where it says
    run(&mut e, "device.configure", config(&both, 1_000, rising(json!({ "beforeSeconds": 32e-6 }))));
    let c = run(&mut e, "capture.start", json!({ "device": both.id }));
    assert_eq!(kept(&c["capture"]), (Some(32), 0, 1_032, "complete"));
}

#[test]
fn what_cannot_be_had_is_refused_with_the_reason_and_what_can() {
    let (both, streams) = (with_trigger("t/both"), plain("t/streams", &[]));
    let mut buffer = plain("t/buffer", &[]);
    buffer.capabilities.modes = vec![CaptureMode::Buffer];
    let mut either = plain("t/either", &[]);
    either.capabilities.modes.push(CaptureMode::Buffer);
    let mut bare = with_trigger("t/bare");
    bare.capabilities.own_trigger = OwnTrigger::default();
    bare.capabilities.channel_names = (0..8).map(|k| format!("D{k}")).collect();
    let mut picky = with_trigger("t/picky");
    picky.refuses = Some("It cannot wait while it samples folded.");
    let mut e = on(true, &[&both, &streams, &buffer, &either, &bare, &picky]);

    let one = |k: &str| json!([level(0, k, 1)]);
    let trigger =
        |levels: Value, by: &str, before: f64| json!({ "levels": levels, "by": by, "beforeSeconds": before });
    let continuous = json!([{ "conditions": [{ "channel": 0, "kind": "high" }], "continuous": true }]);
    let two = json!([level(0, "low", 1), { "conditions": [
        { "channel": 2, "kind": "high" }, { "channel": 2, "kind": "falling" }
    ]}]);
    for (s, mode, trigger, why) in [
        (
            &both,
            "stream",
            trigger(one("low"), "hardware", -1.0),
            "trigger.beforeSeconds must be 0 or more: the time to keep before the trigger.",
        ),
        (
            &both,
            "stream",
            trigger(one("low"), "hardware", 2.0),
            "With this firmware the analyser keeps 32 samples before the trigger. Let Logica look for it (by: \"software\") to keep 2 s.",
        ),
        (
            &bare,
            "stream",
            trigger(one("low"), "hardware", 0.5),
            "This device keeps nothing from before its trigger in a stream. Let Logica look for it (by: \"software\") to keep 500 ms.",
        ),
        (
            &both,
            "buffer",
            trigger(one("low"), "hardware", 2.0),
            "In Buffer mode the trigger's position says how much is kept before it: set positionPercent, and leave beforeSeconds out.",
        ),
        (
            &both,
            "stream",
            trigger(json!([level(0, "low", 1), level(0, "high", 1), level(0, "low", 1)]), "hardware", 0.0),
            "This device's trigger has at most 2 levels; this one has 3. Logica can look for this trigger instead (by: \"software\").",
        ),
        (
            &picky,
            "stream",
            trigger(one("low"), "hardware", 0.0),
            "It cannot wait while it samples folded. Logica can look for this trigger instead (by: \"software\").",
        ),
        // Logica could not look for these either
        (&picky, "buffer", trigger(one("low"), "hardware", 0.0), "It cannot wait while it samples folded."),
        (
            &picky,
            "stream",
            trigger(continuous.clone(), "hardware", 0.0),
            "It cannot wait while it samples folded.",
        ),
        (
            &streams,
            "stream",
            trigger(one("low"), "hardware", 0.0),
            "This device has no trigger of its own. Logica can look for this trigger instead (by: \"software\").",
        ),
        (
            &buffer,
            "buffer",
            trigger(one("low"), "hardware", 0.0),
            "This device has no trigger of its own, and it does not stream, so Logica cannot look for one either. Capture without a trigger.",
        ),
        (
            &buffer,
            "buffer",
            json!({ "levels": one("low") }),
            "This device has no trigger of its own, and it does not stream, so Logica cannot look for one either. Capture without a trigger.",
        ),
        (
            &either,
            "buffer",
            json!({ "levels": one("low") }),
            "This device has no trigger of its own, and in Buffer mode nothing arrives until the end, so Logica cannot look for one either. Choose Stream, or capture without a trigger.",
        ),
        (
            &both,
            "buffer",
            trigger(one("low"), "software", 0.0),
            "In Buffer mode nothing arrives until the end, so only the analyser can look for the trigger.",
        ),
        (
            &both,
            "stream",
            trigger(json!([level(5, "low", 1)]), "software", 0.0),
            "The trigger waits on CH5, which this capture does not record. Enable CH5, or let the analyser look for the trigger (by: \"hardware\").",
        ),
        (
            &bare,
            "stream",
            trigger(json!([level(5, "low", 1)]), "software", 0.0),
            "The trigger waits on D5, which this capture does not record. Enable D5.",
        ),
        (
            &both,
            "stream",
            trigger(json!([level(40, "low", 1)]), "software", 0.0),
            "The trigger names channel 40, which this device does not have.",
        ),
        (
            &streams,
            "stream",
            trigger(continuous, "software", 0.0),
            "Logica goes on to the next level once one has matched; turn off continuous on level 1.",
        ),
        (
            &streams,
            "stream",
            trigger(json!([{ "conditions": [] }]), "software", 0.0),
            "Give every trigger level at least one condition.",
        ),
        (&streams, "stream", trigger(json!([]), "software", 0.0), "A trigger needs at least one step."),
        (
            &streams,
            "stream",
            trigger(json!([level(0, "low", 0)]), "software", 0.0),
            "Step 1 of the trigger counts to 0, so it would never complete; count to 1 or more.",
        ),
        (
            &streams,
            "stream",
            trigger(two, "software", 0.0),
            "A trigger level asks one thing of each channel; level 2 asks two of CH2.",
        ),
        (
            &streams,
            "stream",
            trigger(json!(vec![level(0, "low", 1); 17]), "software", 0.0),
            "A trigger has at most 16 steps; this one has 17.",
        ),
        (
            &streams,
            "stream",
            trigger(one("low"), "software", 1e10),
            "The time before the trigger and the length are together more than a capture can hold (2^53 samples, 104 days at 1 GS/s). Choose less.",
        ),
    ] {
        let mut input = config(s, 1_000, trigger);
        input["config"]["mode"] = json!(mode);
        assert_eq!(refused(&mut e, "device.configure", input), why);
    }
    // what is wrong without a trigger is said as it is without one
    let mut input = config(&streams, 1_000, edge(0));
    input["config"]["sampleRateHz"] = json!(3e6);
    assert!(refused(&mut e, "device.configure", input).contains("not a rate this device offers"));
    let mut input = config(&both, (1 << 40) + 1, edge(0));
    assert!(refused(&mut e, "device.configure", input.clone()).contains("at most 1099511627776 samples"));
    input["config"]["trigger"] = json!({ "levels": [level(0, "low", 1)], "beforeSeconds": 1e-6 });
    assert!(refused(&mut e, "device.configure", input.clone()).contains("at most 1099511627776 samples"));
    input["config"]["trigger"]["by"] = json!("somebody");
    assert!(refused(&mut e, "device.configure", input).contains("`config.trigger.by` is wrong"));
}

#[test]
fn a_refused_configuration_leaves_the_one_before() {
    let mut s = with_trigger("t/picky");
    s.refuses = Some("No.");
    let mut e = on(true, &[&s]);
    // none yet: what the offer was tried with is none
    assert!(
        refused(&mut e, "device.configure", config(&s, 9, json!({ "levels": [level(0, "low", 1)] })))
            .contains("Logica can")
    );
    assert!(refused(&mut e, "capture.start", json!({ "device": s.id })).contains("Configure t/picky first"));
    run(&mut e, "device.configure", config(&s, 700, Value::Null));
    refused(&mut e, "device.configure", config(&s, 9, json!({ "levels": [level(0, "low", 1)] })));
    let c = run(&mut e, "capture.start", json!({ "device": s.id }));
    assert_eq!(kept(&c["capture"]), (None, 0, 700, "complete"));
}

#[test]
fn the_time_before_the_trigger_is_kept_and_the_length_counts_from_it() {
    for thread in [true, false] {
        // the third change is the trigger, of a configuration with its channels in any order
        let s = plain("t/a", &[10, 4 * C + 3, 6 * C + 5, 6 * C + 9]);
        let mut e = on(thread, &[&s]);
        let mut input = config(&s, 2 * C, edge(C + 6));
        input["config"]["channels"] = json!([2, 0]);
        input["config"]["trigger"]["levels"] = json!([level(0, "rising", 1), level(0, "change", 2)]);
        run(&mut e, "device.configure", input);
        let c = run(&mut e, "capture.start", json!({ "device": s.id }));
        // from C + 6 before it on, and the rest of the chunk that lies in
        assert_eq!(kept(&c["capture"]), (Some(6 * C + 5), 4 * C, 8 * C + 5, "complete"));
        let id = c["id"].clone();
        let stats = run(&mut e, "measure.stats", json!({ "capture": id, "channel": 0 }));
        assert_eq!(stats["edges"], 3, "{stats}");

        // it can be started again as it is; a trigger that comes early keeps what there is
        run(&mut e, "device.configure", config(&s, 500, edge(3 * C)));
        for _ in 0..2 {
            let c = run(&mut e, "capture.start", json!({ "device": s.id }));
            assert_eq!(kept(&c["capture"]), (Some(10), 0, 510, "complete"));
        }
    }
}

#[test]
fn a_capture_until_stopped_goes_on_after_its_trigger() {
    let s = plain("t/a", &[2 * C + 1]);
    let mut e = on(true, &[&s]);
    run(&mut e, "device.configure", config(&s, MOST, edge(1)));
    s.allowed.store(0, Ordering::SeqCst);
    let id = start(&mut e, &s);
    up_to(&mut e, &s, &id, 5 * C);
    run(&mut e, "capture.stop", json!({ "device": s.id }));
    assert_eq!(kept(&to_the_end(&mut e, &id)), (Some(2 * C + 1), 2 * C, 5 * C, "aborted"));
}

#[test]
fn a_stop_while_it_waits_keeps_the_newest_part_without_a_trigger() {
    for thread in [true, false] {
        let s = plain("t/a", &[9 * C]);
        let mut e = on(thread, &[&s]);
        run(&mut e, "device.configure", config(&s, 100, edge(C)));
        s.allowed.store(0, Ordering::SeqCst);
        let id = start(&mut e, &s);
        up_to(&mut e, &s, &id, 5 * C);
        let c = summary(&mut e, &id);
        assert_eq!(kept(&c), (None, 4 * C, 5 * C, "capturing"));
        run(&mut e, "capture.stop", json!({ "device": s.id }));
        let c = to_the_end(&mut e, &id);
        assert_eq!(kept(&c), (None, 4 * C, 5 * C, "aborted"));
        assert!(c.get("failure").is_none() && c.get("limit").is_none(), "{c}");
        assert!(c["notes"].to_string().contains("was stopped"), "{c}");
    }
}

#[test]
fn the_guard_ends_a_capture_that_waits_and_keeps_its_newest_part() {
    for resource in ["memory", "disk"] {
        let dir = std::env::temp_dir().join(format!("logica-trigger-{resource}-{}", std::process::id()));
        let free = Arc::new(AtomicU64::new(u64::MAX));
        let now = free.clone();
        let guard = GuardConfig {
            memory_warn: u64::MAX,
            memory_end: if resource == "memory" { 1_000_000 } else { u64::MAX },
            decoded_end: u64::MAX,
            disk_warn: 0,
            disk_end: 1_000,
            every: Duration::ZERO,
            free_space: Arc::new(move |_| Ok(now.load(Ordering::SeqCst))),
        };
        // quiet, and then an edge every fourth sample: more than a chunk of them takes 1 MB
        let mut s = plain("t/a", &[]);
        s.signal.insert(2, (Level::Low, (5 * C..6 * C).step_by(4).collect()));
        let config_dir = EngineConfig { data_dir: Some(dir.clone()), guard, ..EngineConfig::default() };
        let mut e = engine(&[&s], config_dir);
        run(&mut e, "device.configure", config(&s, 100, edge(C)));
        s.allowed.store(0, Ordering::SeqCst);
        let id = start(&mut e, &s);
        up_to(&mut e, &s, &id, 4 * C);
        assert_eq!(kept(&summary(&mut e, &id)), (None, 3 * C, 4 * C, "capturing"), "nothing is full yet");
        if resource == "disk" {
            free.store(10, Ordering::SeqCst);
        } else {
            s.allowed.store(6 * C, Ordering::SeqCst);
        }
        let c = to_the_end(&mut e, &id);
        assert_eq!((c["state"].as_str(), c["limit"]["resource"].as_str()), (Some("aborted"), Some(resource)));
        assert!(c["trigger"].is_null() && c["firstSample"].as_u64() >= Some(3 * C), "{c}");
        let path = dir.join("kept").with_extension("lacap");
        run(&mut e, "file.save", json!({ "capture": id, "path": path }));
        drop(e);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

#[test]
fn a_capture_of_several_devices_waits_on_the_first_ones_channels() {
    let (a, b) = (plain("t/a", &[3 * C + 7]), plain("t/b", &[100, 3 * C + 8]));
    let own = with_trigger("t/own");
    for thread in [true, false] {
        let mut e = on(thread, &[&a, &b]);
        run(&mut e, "device.configure", config(&a, 1_000, edge(50)));
        // far shorter than the wait, and an edge that is not the trigger's
        run(&mut e, "device.configure", config(&b, 2_000, Value::Null));
        let together = json!({ "device": a.id, "with": [b.id] });
        for _ in 0..2 {
            // a configuration that is refused in between changes nothing
            refused(&mut e, "device.configure", config(&b, 0, Value::Null));
            let c = run(&mut e, "capture.start", together.clone());
            assert_eq!(kept(&c["capture"]), (Some(3 * C + 7), 2 * C, 3 * C + 1_007, "complete"));
            assert_eq!(c["capture"]["channels"].as_array().unwrap().len(), 4);
        }
        // on its own it captures what it was configured for
        let c = run(&mut e, "capture.start", json!({ "device": b.id }));
        assert_eq!(kept(&c["capture"]), (None, 0, 2_000, "complete"));
        // and so do both without the trigger
        run(&mut e, "device.configure", config(&a, 3_000, Value::Null));
        let c = run(&mut e, "capture.start", together);
        assert_eq!(kept(&c["capture"]), (None, 0, 2_000, "complete"));
    }

    let mut e = on(true, &[&a, &own]);
    let hardware = |before: f64| json!({ "levels": [level(0, "low", 1)], "beforeSeconds": before });
    for (first, second, mode, why) in [
        (
            edge(0),
            edge(0),
            "stream",
            "Logica looks for the trigger on t/a, and t/own has a trigger too. Configure t/own without one.",
        ),
        (
            edge(0),
            hardware(0.0),
            "stream",
            "Logica looks for the trigger on t/a, and t/own has a trigger too. Configure t/own without one.",
        ),
        (
            edge(0),
            Value::Null,
            "buffer",
            "t/own is set to Buffer mode, where nothing arrives until the end, so Logica could not look for a trigger while it captures. Configure t/own to stream.",
        ),
        (
            Value::Null,
            edge(0),
            "stream",
            "Logica looks for a trigger on the channels of the first device only. Name t/own as device, or configure it without a trigger.",
        ),
        (
            Value::Null,
            hardware(9e-6),
            "stream",
            "In a capture of several devices no analyser keeps a set time before its own trigger. Let Logica look for the trigger of t/a, or leave beforeSeconds out for t/own.",
        ),
    ] {
        run(&mut e, "device.configure", config(&a, 1_000, first));
        let mut input = config(&own, 1_000, second);
        input["config"]["mode"] = json!(mode);
        run(&mut e, "device.configure", input);
        assert_eq!(refused(&mut e, "capture.start", json!({ "device": a.id, "with": [own.id] })), why);
    }
    // a refused start has not touched the devices: each captures on its own
    run(&mut e, "device.configure", config(&own, 1_000, hardware(9e-6)));
    let c = run(&mut e, "capture.start", json!({ "device": own.id }));
    assert_eq!(kept(&c["capture"]), (Some(32), 0, 1_032, "complete"));
}

#[test]
fn keep_is_refused_as_the_trigger_says_what_is_kept() {
    let s = plain("t/a", &[100]);
    let mut e = on(true, &[&s]);
    run(&mut e, "device.configure", config(&s, 50, edge(0)));
    let keep = json!({ "device": s.id, "keep": { "seconds": 1 } });
    assert_eq!(
        refused(&mut e, "capture.start", keep.clone()),
        "With a trigger that Logica looks for, trigger.beforeSeconds and the length say what is kept. Leave keep out."
    );
    run(&mut e, "device.configure", config(&s, 50, Value::Null));
    run(&mut e, "capture.start", keep);
}

/// A UART line on channel 0 every 100,000 samples, as `(level, edges)`.
fn lines(samples: u64) -> (Level, Vec<u64>) {
    let mut lane = Lane::high(RATE);
    uart_send(&mut lane, 1e-3, &text_bytes("a line\n"), UartOptions::baud(1e4));
    let at = (0..samples / 100_000).map(|k| k * 100_000);
    (Level::High, at.flat_map(|from| lane.edges.iter().map(move |e| from + e).collect::<Vec<_>>()).collect())
}

/// The decoded packets of a capture's one decoder, and all else that a file has to hold.
fn said(e: &mut Engine, id: &str) -> (Value, Value) {
    wait_for(e, "the decoder does not end", |e| !e.is_busy());
    let c = summary(e, id);
    let decoder = c["decoders"][0]["id"].clone();
    let ask = json!({ "capture": id, "decoder": decoder, "packets": true, "limit": 1000 });
    let packets = run(e, "decoder.frames", ask)["packets"].clone();
    let fields = ["sampleCount", "firstSample", "trigger", "state", "notes"].map(|f| c[f].clone());
    (packets, json!(fields))
}

#[test]
fn a_decoder_follows_the_wait_and_the_file_holds_what_was_kept() {
    for thread in [true, false] {
        let dir = std::env::temp_dir().join(format!("logica-trigger-save-{thread}-{}", std::process::id()));
        let mut s = plain("t/a", &[]);
        s.signal = BTreeMap::from([(0, lines(6 * C)), (2, (Level::Low, vec![4 * C + 5]))]);
        let data_dir = Some(dir.clone());
        let mut e =
            engine(&[&s], EngineConfig { data_dir, intake_thread: thread, ..EngineConfig::default() });
        let rising = json!({ "levels": [level(2, "rising", 1)], "beforeSeconds": 5 });
        run(&mut e, "device.configure", config(&s, C, rising));
        s.allowed.store(0, Ordering::SeqCst);
        let id = start(&mut e, &s);
        up_to(&mut e, &s, &id, C / 2);
        let uart =
            json!({ "capture": id, "protocol": "uart", "roles": { "data": 0 }, "settings": { "baud": 1e4 } });
        run(&mut e, "decoder.add", uart);
        // it keeps up, piece by piece
        for k in 1..=8 {
            up_to(&mut e, &s, &id, k * C / 2);
        }
        s.allowed.store(u64::MAX, Ordering::SeqCst);
        let c = to_the_end(&mut e, &id);
        assert_eq!(kept(&c), (Some(4 * C + 5), 3 * C, 5 * C + 5, "complete"));
        let before = said(&mut e, &id);
        let packets = before.0.as_array().unwrap();
        // a line every 100,000 samples of two chunks, but for one that is cut
        assert!((334..=336).contains(&packets.len()), "{}", packets.len());
        assert!(packets[0]["packet"]["start"].as_u64() >= Some(3 * C), "{}", packets[0]);

        let path = dir.join("saved.lacap");
        run(&mut e, "file.save", json!({ "capture": id, "path": path }));
        run(&mut e, "capture.close", json!({ "capture": id }));
        let opened = run(&mut e, "file.open", json!({ "path": path }))["capture"]["id"].clone();
        assert_eq!(said(&mut e, opened.as_str().unwrap()), before);
        drop(e);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

#[test]
fn it_takes_the_lease_and_cannot_be_undone() {
    let s = plain("t/a", &[100]);
    let mut e = on(true, &[&s]);
    let agent = Actor::Agent("Claude Code".into());
    for (command, input) in
        [("device.configure", config(&s, 50, edge(0))), ("capture.start", json!({ "device": s.id }))]
    {
        let (code, why) = ask(&mut e, &agent, command, input.clone()).unwrap_err();
        assert_eq!(code, ErrorCode::Busy, "{why}");
        run(&mut e, command, input);
        let entry = run(&mut e, "session.get", json!({}))["recent"][0]["id"].clone();
        let (code, why) = ask(&mut e, &Actor::User, "history.undo", json!({ "entry": entry })).unwrap_err();
        assert_eq!(code, ErrorCode::NotUndoable, "{why}");
    }
    // while it waits nobody configures the device, and its capture is not touched by an undo
    s.allowed.store(0, Ordering::SeqCst);
    let id = start(&mut e, &s);
    up_to(&mut e, &s, &id, 60);
    let (code, why) = ask(&mut e, &Actor::User, "device.configure", config(&s, 50, Value::Null)).unwrap_err();
    assert_eq!(code, ErrorCode::Busy, "{why}");
    s.allowed.store(u64::MAX, Ordering::SeqCst);
    assert_eq!(kept(&to_the_end(&mut e, &id)), (Some(100), 0, 150, "complete"));
}
