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

/// Every command that takes a range: with none it covers the kept part, one that ends in the
/// dropped part is refused in plain words, one that starts in it is cut and says so.
fn ranges_follow_the_kept_part(e: &mut Engine, id: &str, first: u64, samples: u64, what: &str) {
    let dropped = format!("this capture keeps only its newest part, from sample {first} on.");
    let channel = |extra: Value| {
        let mut v = json!({ "capture": id, "channel": 0 });
        v.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        v
    };

    // the summary starts in the kept part: the edges are counted, not "never changes level"
    let a = run(e, "analysis.detect", json!({ "capture": id }));
    let edges = a["measurements"][0]["edgeCount"].as_u64().expect("an edge count");
    assert!(edges > 0 && edges < 100, "{what}: {a}");
    assert_eq!(a["window"][0], first, "{what}: {a}");
    let cut = run(e, "analysis.detect", json!({ "capture": id, "from": 0 }));
    assert_eq!(cut["measurements"][0]["edgeCount"], edges, "{what}");
    assert!(cut["notes"].to_string().contains("so the range was cut to start"), "{what}: {cut}");
    assert!(refused(e, "analysis.detect", json!({ "capture": id, "to": first })).contains(&dropped));
    // a range given inside the kept part is left as it is
    let inside = run(e, "analysis.detect", json!({ "capture": id, "from": first + C, "to": samples }));
    assert!(inside["notes"].as_array().unwrap().is_empty(), "{what}: {inside}");

    let stats = run(e, "measure.stats", channel(json!({})));
    assert_eq!((stats["from"].as_u64(), stats["edges"].as_u64()), (Some(first), Some(edges)), "{what}");
    let stats = run(e, "measure.stats", channel(json!({ "from": 0 })));
    assert_eq!(stats["from"], first);
    assert!(stats["note"].as_str().unwrap().contains("cut to start"), "{what}: {stats}");
    assert!(refused(e, "measure.stats", channel(json!({ "to": first }))).contains(&dropped));

    let all = run(e, "measure.edges", json!({ "capture": id, "channels": [0] }));
    assert_eq!(all["edges"].as_array().unwrap().len() as u64, edges, "{what}");
    let from0 = run(e, "measure.edges", json!({ "capture": id, "channels": [0], "from": 0 }));
    assert_eq!(from0["edges"], all["edges"], "{what}");
    assert!(
        refused(e, "measure.edges", json!({ "capture": id, "channels": [0], "to": 10 })).contains(&dropped)
    );

    // a search: no range and one that starts early find the kept edges, one inside the dropped part is refused
    let hits = run(
        e,
        "search.run",
        json!({ "capture": id, "query": { "edge": { "channel": 0, "direction": "any" } } }),
    );
    assert_eq!(hits["hits"].as_array().unwrap().len() as u64, edges, "{what}: {hits}");
    let within = json!({ "all": [ { "edge": { "channel": 0, "direction": "any" } }, { "within": { "from": 0.0, "to": 0.01, "unit": "s" } } ] });
    assert!(refused(e, "search.run", json!({ "capture": id, "query": within })).contains(&dropped));

    // an analog channel over the whole capture: its stats and CSV start where the kept part does
    let analog = run(
        e,
        "analog.add",
        json!({ "capture": id, "source": "pwm", "roles": { "signal": 0 },
                "scaling": { "kind": "range", "low": 0, "high": 100 } }),
    );
    let analog = analog["analog"]["id"].as_str().unwrap().to_string();
    let st = run(e, "analog.stats", json!({ "capture": id, "analog": analog }));
    assert_eq!(st["from"], first, "{what}: {st}");
    assert!(
        refused(e, "analog.stats", json!({ "capture": id, "analog": analog, "to": first }))
            .contains(&dropped)
    );
    let v = |from: u64, to: u64| json!({ "capture": id, "analog": analog, "from": from, "to": to, "buckets": 10 });
    assert!(refused(e, "analog.values", v(0, first)).contains(&dropped));
    assert_eq!(run(e, "analog.values", v(0, samples))["from"], first, "{what}");
    assert!(
        refused(e, "analog.at", json!({ "capture": id, "at": [first + 1, 3] }))
            .contains("Sample 3 was dropped")
    );
    let csv = std::env::temp_dir().join(format!("logica-ring-{what}-{}.csv", std::process::id()));
    assert!(
        refused(e, "analog.export", json!({ "capture": id, "path": csv, "to": first })).contains(&dropped)
    );
    run(e, "analog.export", json!({ "capture": id, "path": csv }));
    let text = std::fs::read_to_string(&csv).unwrap();
    std::fs::remove_file(&csv).ok();
    for row in text.lines().skip(1) {
        let sample: u64 = row.split(',').nth(1).unwrap().parse().unwrap();
        assert!(sample >= first, "{what}: the CSV has a row at {sample}, before the kept part");
    }

    // a UART decoder holds the kept part only, and a range in the dropped part is refused
    let d = run(e, "decoder.add", json!({ "capture": id, "protocol": "uart", "roles": { "data": 0 } }));
    let d = d["decoder"]["id"].as_str().unwrap().to_string();
    run(e, "decoder.frames", json!({ "capture": id, "decoder": d, "from": 0 }));
    assert!(
        refused(e, "decoder.frames", json!({ "capture": id, "decoder": d, "to": first })).contains(&dropped)
    );

    // the picture of an unset view shows the kept part, and a range in the dropped part has none
    let r = run(e, "render", json!({ "capture": id }));
    assert_eq!(r["from"], first, "{what}");
    assert!(refused(e, "render", json!({ "capture": id, "to": first })).contains(&dropped));
}

#[test]
fn every_command_with_a_range_follows_the_kept_part_live_and_reopened() {
    let dir = temp("ranges");
    let mut e = engine(Some(&dir));
    let rx = e.subscribe();
    let samples = 20 * C;
    configure(&mut e, TRIGGERED, &[0], samples);
    let o = run(
        &mut e,
        "capture.start",
        json!({ "device": TRIGGERED, "wait": false, "keep": { "seconds": 0.4 } }),
    );
    let id = o["id"].as_str().unwrap().to_string();
    wait_done(&mut e, &rx, &id);
    let first = summary(&mut e, &id)["firstSample"].as_u64().unwrap();
    assert!(first > 0);
    ranges_follow_the_kept_part(&mut e, &id, first, samples, "live");

    let path = dir.join("ranges.lacap");
    run(&mut e, "file.save", json!({ "capture": id, "path": path }));
    let opened = run(&mut e, "file.open", json!({ "path": path }));
    let reopened = opened["capture"]["id"].as_str().unwrap().to_string();
    assert_eq!(summary(&mut e, &reopened)["firstSample"], first);
    ranges_follow_the_kept_part(&mut e, &reopened, first, samples, "reopened");
    std::fs::remove_dir_all(&dir).ok();
}
