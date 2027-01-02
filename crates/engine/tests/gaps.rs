//! Samples a device lost are known while the capture runs (issue #508): the engine has each gap when
//! the device says it, of a ring capture those in the part it keeps, and of several devices in one
//! capture all of them.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use logica_core::Level;
use logica_core::capture::ChannelInfo;
use logica_device::{
    Block, BlockSink, Capabilities, CaptureConfig, CaptureMode, Device, DeviceError, DeviceInfo, RunOutcome,
    StopSignal, VirtualDriver,
};
use logica_engine::gaps::Lost;
use logica_engine::{Actor, Engine, EngineConfig, Invocation};

/// A chunk of the store: a ring capture drops whole ones.
const C: u64 = 1 << 24;
const RATE: f64 = 1e8;
/// Only a test that fails waits this long.
const SOON: Duration = Duration::from_secs(60);

/// Loses samples at known places. It sends its first chunk and waits until it may go on.
#[derive(Clone)]
struct Loses {
    id: &'static str,
    gaps: Vec<(u64, u64)>,
    go_on: Arc<AtomicBool>,
}

struct Opened {
    plan: Loses,
    info: DeviceInfo,
    capabilities: Capabilities,
    samples: u64,
}

impl Device for Opened {
    fn gone(&mut self) -> bool {
        false
    }
    fn info(&self) -> &DeviceInfo {
        &self.info
    }
    fn capabilities(&self) -> &Capabilities {
        &self.capabilities
    }
    fn configure(&mut self, config: &CaptureConfig) -> Result<(), DeviceError> {
        self.samples = config.samples;
        Ok(())
    }
    fn run(&mut self, sink: &mut dyn BlockSink, stop: &StopSignal) -> Result<RunOutcome, DeviceError> {
        let channel =
            ChannelInfo { index: 0, name: "CH0".into(), colour: None, enabled: true, threshold_volts: None };
        sink.begin(&[channel], &[Level::Low], RATE)?;
        let mut at = 0;
        while at < self.samples {
            let end = (at + C).min(self.samples);
            for &(from, samples) in self.plan.gaps.iter().filter(|gap| (at..end).contains(&gap.0)) {
                sink.gap(from, samples);
            }
            sink.block(Block::Transitions { slot: 0, edges: &[at + 7] })?;
            sink.block(Block::Advance { end })?;
            at = end;
            while !self.plan.go_on.load(Ordering::Acquire) && !stop.is_stopped() {
                std::thread::sleep(Duration::from_millis(1));
            }
        }
        Ok(RunOutcome { samples: self.samples, stopped: false })
    }
    fn close(&mut self) {}
}

impl VirtualDriver for Loses {
    fn id(&self) -> &str {
        self.id
    }
    fn name(&self) -> &str {
        "Loses samples"
    }
    fn enumerate(&self) -> Vec<DeviceInfo> {
        let mut info = logica_synthetic::SyntheticDriver.enumerate().remove(0);
        (info.id, info.driver) = (self.id.into(), self.id.into());
        vec![info]
    }
    fn open(&self, _: &str) -> Result<Box<dyn Device>, DeviceError> {
        let capabilities = Capabilities {
            channels: vec![0],
            rates_hz: vec![RATE],
            modes: vec![CaptureMode::Stream],
            ..Capabilities::none()
        };
        let info = self.enumerate().remove(0);
        Ok(Box::new(Opened { plan: self.clone(), info, capabilities, samples: 0 }))
    }
}

fn run(e: &mut Engine, command: &str, input: Value) -> Value {
    e.execute(&Actor::User, &Invocation { command: command.into(), input })
        .unwrap_or_else(|x| panic!("{command}: {}", x.message))
}

/// Starts a capture of `samples` from devices that lose `gaps`, the others `with` the first. Returns
/// its id and what lets the devices go on.
fn start(
    e: &mut Engine,
    gaps: &[&[(u64, u64)]],
    samples: u64,
    mut input: Value,
) -> (String, Arc<AtomicBool>) {
    let go_on = Arc::new(AtomicBool::new(false));
    let ids = &["loses/a", "loses/b"][..gaps.len()];
    for (&id, gaps) in ids.iter().zip(gaps) {
        e.add_driver(Box::new(Loses { id, gaps: gaps.to_vec(), go_on: go_on.clone() }));
    }
    run(e, "device.list", json!({}));
    for id in ids {
        run(e, "device.connect", json!({ "device": id }));
        let config = json!({ "channels": [0], "sampleRateHz": RATE, "samples": samples, "mode": "stream" });
        run(e, "device.configure", json!({ "device": id, "config": config }));
    }
    input["device"] = json!(ids[0]);
    input["wait"] = json!(false);
    if ids.len() > 1 {
        input["with"] = json!(ids[1..]);
    }
    let started = run(e, "capture.start", input);
    (started["id"].as_str().unwrap().to_string(), go_on)
}

fn summary(e: &mut Engine, id: &str) -> Value {
    let s = run(e, "session.get", json!({}));
    s["captures"].as_array().unwrap().iter().find(|c| c["id"] == id).cloned().unwrap_or_default()
}

fn poll_until(e: &mut Engine, what: &str, mut done: impl FnMut(&mut Engine) -> bool) {
    let began = Instant::now();
    while !done(e) {
        assert!(began.elapsed() < SOON, "{what}");
        std::thread::sleep(Duration::from_millis(2));
        e.poll();
    }
}

/// Waits for the first chunk, which the capture shows while the devices hold the rest back.
fn first_chunk(e: &mut Engine, id: &str) {
    poll_until(e, "the first chunk does not come", |e| summary(e, id)["sampleCount"] == C);
    assert_eq!(summary(e, id)["state"], "capturing");
}

fn to_the_end(e: &mut Engine) {
    poll_until(e, "the capture does not end", |e| !e.is_busy());
}

fn engine(intake_thread: bool) -> Engine {
    Engine::new(EngineConfig { synthetic: true, intake_thread, ..EngineConfig::default() })
}

fn lost(samples: u64, places: u64) -> Lost {
    Lost { samples, places }
}

#[test]
fn a_gap_is_known_while_the_capture_runs_with_either_intake() {
    for thread in [true, false] {
        let mut e = engine(thread);
        let (id, go_on) = start(&mut e, &[&[(0, 30), (1_000, 500), (C + 5, 70)]], 3 * C, json!({}));
        first_chunk(&mut e, &id);
        let gaps = e.gaps(&id).unwrap();
        assert_eq!((gaps.all(), gaps.from(0)), (lost(530, 2), lost(530, 2)), "before the second chunk");
        assert_eq!(gaps.from(1_100), lost(400, 1));
        go_on.store(true, Ordering::Release);
        to_the_end(&mut e);
        assert_eq!(e.gaps(&id).unwrap().all(), lost(600, 3), "and after the end");
        assert!(e.gaps("no such capture").is_none());
    }
}

#[test]
fn a_ring_capture_knows_what_is_missing_in_the_part_it_keeps() {
    for thread in [true, false] {
        let samples = 20 * C;
        // 0.4 s are kept, so the cut falls on chunk 17
        let cut = 17 * C;
        let gaps = [(1_000, 500), (9 * C - 10, 20), (cut - 100, 150), (18 * C, 7), (samples - 3, 3)];
        let mut e = engine(thread);
        let (id, go_on) = start(&mut e, &[&gaps], samples, json!({ "keep": { "seconds": 0.4 } }));
        first_chunk(&mut e, &id);
        assert_eq!(e.gaps(&id).unwrap().from(0), lost(500, 1), "nothing is dropped yet");
        go_on.store(true, Ordering::Release);
        to_the_end(&mut e);
        assert_eq!(summary(&mut e, &id)["firstSample"], cut);
        let gaps = e.gaps(&id).unwrap();
        assert_eq!(gaps.all(), lost(680, 5), "before, across and after the cut");
        assert_eq!(gaps.from(cut), lost(50 + 7 + 3, 3), "across it only what is behind it");
    }
}

#[test]
fn a_ring_capture_that_lost_samples_only_in_what_it_dropped_has_none_left() {
    let mut e = engine(true);
    let (id, go_on) =
        start(&mut e, &[&[(5, 5), (17 * C - 1, 1)]], 20 * C, json!({ "keep": { "seconds": 0.4 } }));
    go_on.store(true, Ordering::Release);
    to_the_end(&mut e);
    let gaps = e.gaps(&id).unwrap();
    assert_eq!((gaps.all(), gaps.from(17 * C)), (lost(6, 2), lost(0, 0)));
}

#[test]
fn a_capture_of_two_devices_has_the_gaps_of_both() {
    let mut e = engine(true);
    let (a, b): (&[_], &[_]) = (&[(2_000, 100), (C + 50, 10)], &[(500, 20), (2_050, 100), (2 * C, 1)]);
    let (id, go_on) = start(&mut e, &[a, b], 3 * C, json!({}));
    first_chunk(&mut e, &id);
    assert_eq!(e.gaps(&id).unwrap().all(), lost(170, 2), "what both lost counts once");
    go_on.store(true, Ordering::Release);
    to_the_end(&mut e);
    assert_eq!(e.gaps(&id).unwrap().all(), lost(181, 4));
}

#[test]
fn a_capture_that_lost_nothing_says_so() {
    let mut e = engine(true);
    let (id, go_on) = start(&mut e, &[&[]], 2 * C, json!({}));
    first_chunk(&mut e, &id);
    assert_eq!(e.gaps(&id).unwrap().all(), lost(0, 0));
    go_on.store(true, Ordering::Release);
    to_the_end(&mut e);
    assert_eq!(e.gaps(&id).unwrap().all(), lost(0, 0));
}
