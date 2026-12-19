//! A ring capture (ADR 0018, issue #186): `capture.start` with `keep` drops the oldest chunks
//! while capturing, with the decoded frames and packets that came from them; sample numbers stay
//! those since the capture's start; the trigger, markers and undo entries in the dropped part say
//! why they cannot be measured; saved and opened again it begins where it began.

use std::time::{Duration, Instant};

use serde_json::{Value, json};

use logica_core::Level;
use logica_core::capture::ChannelInfo;
use logica_device::{
    Block, BlockSink, Capabilities, CaptureConfig, Device, DeviceError, DeviceInfo, RunOutcome, StopSignal,
    VirtualDriver,
};
use logica_engine::{Actor, Engine, EngineConfig, Event, Invocation};

const C: u64 = 1 << 24;
const TRIGGERED: &str = "ring/triggered";

fn run(e: &mut Engine, command: &str, input: Value) -> Value {
    e.execute(&Actor::User, &Invocation { command: command.into(), input })
        .unwrap_or_else(|x| panic!("{command}: {}", x.message))
}

fn refused(e: &mut Engine, command: &str, input: Value) -> String {
    e.execute(&Actor::User, &Invocation { command: command.into(), input }).expect_err(command).message
}

fn summary(e: &mut Engine, id: &str) -> Value {
    let s = run(e, "session.get", json!({}));
    s["captures"].as_array().unwrap().iter().find(|c| c["id"] == id).cloned().unwrap()
}

/// A device with a trigger at sample 5 and an edge in every chunk of channel 0, for `samples`.
struct Triggered {
    inner: Box<dyn Device>,
    info: DeviceInfo,
    samples: u64,
}

impl Device for Triggered {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }
    fn capabilities(&self) -> &Capabilities {
        self.inner.capabilities()
    }
    fn configure(&mut self, c: &CaptureConfig) -> Result<(), DeviceError> {
        self.samples = c.samples;
        self.inner.configure(c)
    }
    fn run(&mut self, sink: &mut dyn BlockSink, _: &StopSignal) -> Result<RunOutcome, DeviceError> {
        let ch =
            ChannelInfo { index: 0, name: "CH0".into(), colour: None, enabled: true, threshold_volts: None };
        sink.begin(&[ch], &[Level::Low], 1e8)?;
        sink.trigger(5);
        let mut at = 0;
        while at < self.samples {
            let end = (at + C).min(self.samples);
            sink.block(Block::Transitions { slot: 0, edges: &[at + 7] })?;
            sink.block(Block::Advance { end })?;
            at = end;
        }
        Ok(RunOutcome { samples: self.samples, stopped: false })
    }
    fn close(&mut self) {}
}

struct TriggeredDriver;

impl VirtualDriver for TriggeredDriver {
    fn id(&self) -> &str {
        TRIGGERED
    }
    fn name(&self) -> &str {
        "Triggered device"
    }
    fn enumerate(&self) -> Vec<DeviceInfo> {
        let mut info = logica_synthetic::SyntheticDriver.enumerate().remove(0);
        info.id = TRIGGERED.into();
        info.driver = TRIGGERED.into();
        vec![info]
    }
    fn open(&self, _: &str) -> Result<Box<dyn Device>, DeviceError> {
        let inner = logica_synthetic::SyntheticDriver.open("synthetic/mix")?;
        Ok(Box::new(Triggered { inner, info: self.enumerate().remove(0), samples: 0 }))
    }
}

fn engine(dir: Option<&std::path::Path>) -> Engine {
    let mut e = Engine::new(EngineConfig {
        synthetic: true,
        data_dir: dir.map(std::path::Path::to_path_buf),
        ..EngineConfig::default()
    });
    e.add_driver(Box::new(TriggeredDriver));
    e
}

fn configure(e: &mut Engine, device: &str, channels: &[u32], samples: u64) {
    run(e, "device.list", json!({}));
    run(e, "device.connect", json!({ "device": device }));
    run(
        e,
        "device.configure",
        json!({ "device": device, "config": { "channels": channels, "sampleRateHz": 1e8, "samples": samples, "mode": "stream" } }),
    );
}

fn wait_done(e: &mut Engine, rx: &std::sync::mpsc::Receiver<Event>, id: &str) {
    let began = Instant::now();
    loop {
        e.poll();
        if rx.try_iter().any(|ev| matches!(ev, Event::CaptureDone { capture, .. } if capture == id)) {
            return;
        }
        assert!(began.elapsed() < Duration::from_secs(60), "the capture did not end");
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn temp(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("logica-ring-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn keep_is_checked() {
    let mut e = engine(None);
    configure(&mut e, "synthetic/mix", &[0], 1000);
    let start = |keep: Value| json!({ "device": "synthetic/mix", "keep": keep });
    assert!(refused(&mut e, "capture.start", start(json!({}))).contains("seconds or megabytes"));
    assert!(refused(&mut e, "capture.start", start(json!({ "seconds": 0.0 }))).contains("positive"));
    assert!(refused(&mut e, "capture.start", start(json!({ "megabytes": 0 }))).contains("at least 1"));
    assert!(refused(&mut e, "capture.start", start(json!({ "minutes": 1 }))).contains("unknown field"));
}

#[test]
fn a_ring_keeps_the_newest_seconds_with_its_decoders_and_saves_its_sample_numbers() {
    let dir = temp("decoders");
    let mut e = engine(Some(&dir));
    let rx = e.subscribe();
    let samples = 12 * C + 999;
    configure(&mut e, "synthetic/mix", &[0, 3, 4, 5], samples);
    let o = run(
        &mut e,
        "capture.start",
        json!({ "device": "synthetic/mix", "wait": false, "keep": { "seconds": 0.5 } }),
    );
    let id = o["id"].as_str().unwrap().to_string();
    // decoders, a stacked one and a marker from the start, while it runs
    let began = Instant::now();
    while !run(&mut e, "session.get", json!({}))["captures"].as_array().unwrap().iter().any(|c| c["id"] == id)
    {
        assert!(began.elapsed() < Duration::from_secs(30));
        e.poll();
    }
    let uart =
        run(&mut e, "decoder.add", json!({ "capture": id, "protocol": "uart", "roles": { "data": 0 } }));
    let uart = uart["decoder"]["id"].as_str().unwrap().to_string();
    let spi = run(
        &mut e,
        "decoder.add",
        json!({ "capture": id, "protocol": "spi", "roles": { "clk": 3, "cs": 4, "mosi": 5 } }),
    );
    let spi = spi["decoder"]["id"].as_str().unwrap().to_string();
    let flash = run(&mut e, "decoder.add", json!({ "capture": id, "protocol": "spi-flash", "input": spi }));
    let flash = flash["decoder"]["id"].as_str().unwrap().to_string();
    let marker = run(&mut e, "marker.add", json!({ "capture": id, "at": 1000, "label": "early" }));
    let marker = marker["marker"]["id"].as_str().unwrap().to_string();
    wait_done(&mut e, &rx, &id);

    let c = summary(&mut e, &id);
    let first = c["firstSample"].as_u64().expect("a first sample");
    assert_eq!(c["sampleCount"], samples, "sample numbers count from the start");
    assert_eq!(first % C, 0);
    assert!(
        samples - first >= 50_000_000 && samples - first <= 50_000_000 + C,
        "half a second kept: {first}"
    );
    let notes = c["notes"].to_string();
    assert!(notes.contains("keeps only its newest 0.5 seconds"), "{notes}");
    assert!(notes.contains(&format!("The first {first} samples")), "{notes}");

    // every decoder holds frames of the kept part only, and as many as decoding that part gives
    for d in [&uart, &spi, &flash] {
        let f = run(&mut e, "decoder.frames", json!({ "capture": id, "decoder": d, "limit": 1 }));
        assert!(f["total"].as_u64().unwrap() > 0, "{d}: {f}");
        assert!(f["frames"][0]["end"].as_u64().unwrap() > first, "{d}: {f}");
    }
    let live =
        run(&mut e, "decoder.frames", json!({ "capture": id, "decoder": uart, "limit": 1 }))["total"].clone();
    let again =
        run(&mut e, "decoder.add", json!({ "capture": id, "protocol": "uart", "roles": { "data": 0 } }));
    let again = run(
        &mut e,
        "decoder.frames",
        json!({ "capture": id, "decoder": again["decoder"]["id"], "limit": 1 }),
    );
    let diff = live.as_u64().unwrap().abs_diff(again["total"].as_u64().unwrap());
    assert!(diff <= 12, "a decoder added after decodes the kept part alike: {live} and {again}");

    // measuring defaults to the kept part; a marker in the dropped part says why it cannot be
    let stats = run(&mut e, "measure.stats", json!({ "capture": id, "channel": 0 }));
    assert_eq!(stats["from"], first, "{stats}");
    let at =
        refused(&mut e, "measure.stats", json!({ "capture": id, "channel": 0, "from": 1000, "to": 2000 }));
    assert_eq!(
        at,
        format!("That range was dropped: this capture keeps only its newest part, from sample {first} on.")
    );
    // undo and redo of an edit that refers to the dropped part still work
    run(&mut e, "marker.remove", json!({ "capture": id, "marker": marker }));
    run(&mut e, "history.undo", json!({}));
    assert!(summary(&mut e, &id)["markers"].to_string().contains("early"));
    run(&mut e, "history.redo", json!({}));

    // saved and opened again: same numbers, same first sample
    let path = dir.join("ring.lacap");
    run(&mut e, "file.save", json!({ "capture": id, "path": path }));
    let opened = run(&mut e, "file.open", json!({ "path": path }));
    let reopened = opened["capture"]["id"].as_str().unwrap().to_string();
    let r = summary(&mut e, &reopened);
    assert_eq!((r["firstSample"].as_u64(), r["sampleCount"].as_u64()), (Some(first), Some(samples)));
    run(
        &mut e,
        "waveform.get",
        json!({ "capture": reopened, "channels": [0], "from": 0, "to": samples, "buckets": 100 }),
    );
    run(&mut e, "capture.close", json!({ "capture": id }));
    // the working file's segments are gone with the capture
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn the_trigger_in_the_dropped_part_is_noted_and_a_size_limit_keeps_whole_chunks() {
    let mut e = engine(None);
    let rx = e.subscribe();
    let samples = 20 * C;
    configure(&mut e, TRIGGERED, &[0], samples);
    // one offset per chunk is 4 bytes: 1 MB holds all of them, so the seconds decide
    let o = run(
        &mut e,
        "capture.start",
        json!({ "device": TRIGGERED, "wait": false, "keep": { "seconds": 0.4, "megabytes": 1 } }),
    );
    let id = o["id"].as_str().unwrap().to_string();
    wait_done(&mut e, &rx, &id);
    let c = summary(&mut e, &id);
    let first = c["firstSample"].as_u64().unwrap();
    assert!(first >= samples - 40_000_000 - C && first <= samples - 40_000_000, "{first}");
    assert_eq!(c["trigger"], 5, "the trigger keeps its sample number");
    assert!(c["notes"].to_string().contains("The trigger lies in the part that was dropped"), "{c}");
    let edges = run(&mut e, "measure.edges", json!({ "capture": id, "channels": [0] }));
    let all: Vec<u64> =
        edges["edges"].as_array().unwrap().iter().map(|x| x["sample"].as_u64().unwrap()).collect();
    assert_eq!(all.first().copied(), Some(first + 7), "the first kept edge: {edges}");
}
