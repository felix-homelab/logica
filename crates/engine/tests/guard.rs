//! The capture guard (ADR 0018, issue #186): a running capture is warned of, then ended at, a
//! memory or disk limit, keeping its data; the limit is in the capture's `limit`, apart from a
//! stop by the person and a failure, and is saved with it.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use logica_engine::contract::LimitStage;
use logica_engine::guard::GuardConfig;
use logica_engine::{Actor, Engine, EngineConfig, Event, Invocation};

fn run(e: &mut Engine, command: &str, input: Value) -> Value {
    e.execute(&Actor::User, &Invocation { command: command.into(), input })
        .unwrap_or_else(|x| panic!("{command}: {}", x.message))
}

/// A guard that looks at every poll, with the given limits and a free space the test sets.
fn guard(memory: (u64, u64), disk: (u64, u64), free: &Arc<AtomicU64>) -> GuardConfig {
    let free = free.clone();
    GuardConfig {
        memory_warn: memory.0,
        memory_end: memory.1,
        disk_warn: disk.0,
        disk_end: disk.1,
        every: Duration::ZERO,
        free_space: Arc::new(move |_| Ok(free.load(Ordering::SeqCst))),
    }
}

fn start(e: &mut Engine) -> String {
    run(e, "device.list", json!({}));
    run(e, "device.connect", json!({ "device": "synthetic/mix" }));
    run(
        e,
        "device.configure",
        json!({ "device": "synthetic/mix", "config": { "channels": [0, 1, 2, 3], "sampleRateHz": 1e8, "samples": 1u64 << 52, "mode": "stream" } }),
    );
    let o = run(e, "capture.start", json!({ "device": "synthetic/mix", "wait": false }));
    o["id"].as_str().unwrap().to_string()
}

/// Polls until an event `want` accepts arrives; returns it and every event before it.
fn until(e: &mut Engine, rx: &Receiver<Event>, want: impl Fn(&Event) -> bool) -> (Event, Vec<Event>) {
    let began = Instant::now();
    let mut seen = Vec::new();
    loop {
        e.poll();
        for ev in rx.try_iter() {
            if want(&ev) {
                return (ev, seen);
            }
            seen.push(ev);
        }
        assert!(began.elapsed() < Duration::from_secs(30), "no such event; saw {seen:?}");
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn limits(events: &[Event]) -> Vec<(String, LimitStage)> {
    events
        .iter()
        .filter_map(|ev| match ev {
            Event::CaptureLimit { resource, stage, .. } => Some((format!("{resource:?}"), *stage)),
            _ => None,
        })
        .collect()
}

fn summary(e: &mut Engine, id: &str) -> Value {
    let s = run(e, "session.get", json!({}));
    s["captures"].as_array().unwrap().iter().find(|c| c["id"] == id).cloned().unwrap()
}

#[test]
fn a_memory_warning_comes_once_and_a_stop_by_the_person_names_no_limit() {
    let free = Arc::new(AtomicU64::new(u64::MAX));
    let mut e = Engine::new(EngineConfig {
        synthetic: true,
        guard: guard((1, u64::MAX), (0, 0), &free),
        ..EngineConfig::default()
    });
    let rx = e.subscribe();
    let id = start(&mut e);
    let (warning, _) = until(&mut e, &rx, |ev| matches!(ev, Event::CaptureLimit { .. }));
    let Event::CaptureLimit { capture, stage, message, threshold, .. } = warning else { unreachable!() };
    assert_eq!((capture.as_str(), stage, threshold), (id.as_str(), LimitStage::Warning, u64::MAX));
    assert!(message.starts_with("Capture data takes") && message.contains("Stop it"), "{message}");
    for _ in 0..50 {
        e.poll();
    }
    run(&mut e, "capture.stop", json!({ "device": "synthetic/mix" }));
    let (done, before) = until(&mut e, &rx, |ev| matches!(ev, Event::CaptureDone { .. }));
    assert!(limits(&before).is_empty(), "one warning only: {before:?}");
    let Event::CaptureDone { stopped, failure, limit, .. } = done else { unreachable!() };
    assert!(stopped && failure.is_none() && limit.is_none());
    let c = summary(&mut e, &id);
    assert!(c.get("limit").is_none(), "{c}");
    assert!(c["notes"].to_string().contains("Capture data takes"), "the warning is a note");
}

#[test]
fn past_the_memory_limit_the_capture_ends_kept_and_saveable_with_the_limit() {
    let dir = std::env::temp_dir().join(format!("logica-guard-memory-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("ended.lacap");
    let free = Arc::new(AtomicU64::new(u64::MAX));
    let mut e = Engine::new(EngineConfig {
        synthetic: true,
        guard: guard((1, 2), (0, 0), &free),
        ..EngineConfig::default()
    });
    let rx = e.subscribe();
    let id = start(&mut e);
    let (done, before) = until(&mut e, &rx, |ev| matches!(ev, Event::CaptureDone { .. }));
    assert_eq!(limits(&before), vec![("Memory".to_string(), LimitStage::Ended)], "the end, no warning first");
    let Event::CaptureDone { stopped, failure, limit, samples, .. } = done else { unreachable!() };
    let limit = limit.expect("the limit");
    assert!(stopped && failure.is_none());
    assert!(limit.message.starts_with("The capture was ended after"), "{}", limit.message);
    assert!(limit.message.ends_with("Everything until then is kept and can be saved."), "{}", limit.message);
    let c = summary(&mut e, &id);
    assert_eq!(c["state"], "aborted");
    assert_eq!(c["limit"]["resource"], "memory");
    assert!(c.get("failure").is_none(), "a limit is not a failure: {c}");
    assert_eq!(c["sampleCount"], samples);
    run(&mut e, "measure.stats", json!({ "capture": id, "channel": 0 }));
    run(&mut e, "file.save", json!({ "capture": id, "path": path }));
    run(&mut e, "capture.close", json!({ "capture": id }));
    let opened = run(&mut e, "file.open", json!({ "path": path }));
    assert_eq!(opened["capture"]["limit"]["resource"], "memory");
    assert_eq!(opened["capture"]["limit"]["message"], limit.message.as_str());
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn falling_free_space_warns_with_the_time_left_then_ends_the_capture() {
    let dir = std::env::temp_dir().join(format!("logica-guard-disk-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let free = Arc::new(AtomicU64::new(20_000_000_000));
    let guard = guard((u64::MAX - 1, u64::MAX), (10_000_000_000, 5_000_000_000), &free);
    let mut e = Engine::new(EngineConfig {
        synthetic: true,
        data_dir: Some(dir.clone()),
        guard,
        ..EngineConfig::default()
    });
    let rx = e.subscribe();
    let id = start(&mut e);
    for _ in 0..20 {
        e.poll();
    }
    assert!(limits(&rx.try_iter().collect::<Vec<_>>()).is_empty(), "20 GB free is fine");
    // the free space falls by 0.5 GB a second
    free.store(9_500_000_000, Ordering::SeqCst);
    let (first, _) = until(&mut e, &rx, |ev| matches!(ev, Event::CaptureLimit { .. }));
    std::thread::sleep(Duration::from_millis(1_100));
    free.store(9_000_000_000, Ordering::SeqCst);
    for _ in 0..20 {
        e.poll();
    }
    assert!(limits(&rx.try_iter().collect::<Vec<_>>()).is_empty(), "a warning comes once");
    free.store(4_900_000_000, Ordering::SeqCst);
    let (done, before) = until(&mut e, &rx, |ev| matches!(ev, Event::CaptureDone { .. }));
    let Event::CaptureLimit { resource, stage, amount, threshold, message, .. } = first else {
        unreachable!()
    };
    assert_eq!((format!("{resource:?}"), stage), ("Disk".to_string(), LimitStage::Warning));
    assert_eq!((amount, threshold), (9_500_000_000, 5_000_000_000));
    assert!(message.starts_with("The disk with the working folder has 9.5 GB free"), "{message}");
    assert_eq!(limits(&before), vec![("Disk".to_string(), LimitStage::Ended)]);
    let Event::CaptureDone { limit, failure, .. } = done else { unreachable!() };
    assert!(failure.is_none());
    let limit = limit.expect("the limit");
    assert!(limit.message.contains("had 4.9 GB free; Logica keeps 5.0 GB"), "{}", limit.message);
    let c = summary(&mut e, &id);
    assert_eq!((c["state"].as_str(), c["limit"]["resource"].as_str()), (Some("aborted"), Some("disk")));
    run(&mut e, "capture.close", json!({ "capture": id }));
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn the_rate_of_falling_free_space_gives_the_time_left() {
    let dir = std::env::temp_dir().join(format!("logica-guard-rate-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let free = Arc::new(AtomicU64::new(12_000_000_000));
    let guard = guard((u64::MAX - 1, u64::MAX), (10_000_000_000, 5_000_000_000), &free);
    let mut e = Engine::new(EngineConfig {
        synthetic: true,
        data_dir: Some(dir.clone()),
        guard,
        ..EngineConfig::default()
    });
    let rx = e.subscribe();
    start(&mut e);
    e.poll();
    std::thread::sleep(Duration::from_millis(2_000));
    // 3 GB fewer in about 2 s: 1.5 GB a second, 4.0 GB above the end are about 3 s
    free.store(9_000_000_000, Ordering::SeqCst);
    let (warning, _) = until(&mut e, &rx, |ev| matches!(ev, Event::CaptureLimit { .. }));
    let Event::CaptureLimit { seconds_left, message, .. } = warning else { unreachable!() };
    let left = seconds_left.expect("a rate");
    assert!((2.0..3.0).contains(&left), "{left}");
    assert!(message.contains("At this rate that is in about"), "{message}");
    run(&mut e, "capture.stop", json!({ "device": "synthetic/mix" }));
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn without_a_working_folder_the_disk_is_not_watched() {
    let free = Arc::new(AtomicU64::new(0));
    let mut e = Engine::new(EngineConfig {
        synthetic: true,
        guard: guard((u64::MAX - 1, u64::MAX), (10, 5), &free),
        ..EngineConfig::default()
    });
    let rx = e.subscribe();
    start(&mut e);
    for _ in 0..50 {
        e.poll();
    }
    run(&mut e, "capture.stop", json!({ "device": "synthetic/mix" }));
    let (done, before) = until(&mut e, &rx, |ev| matches!(ev, Event::CaptureDone { .. }));
    assert!(limits(&before).is_empty());
    assert!(matches!(done, Event::CaptureDone { limit: None, .. }));
}

#[test]
fn the_limit_is_a_field_of_every_summary_after_a_save_and_an_open() {
    let dir = std::env::temp_dir().join(format!("logica-guard-roundtrip-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let free = Arc::new(AtomicU64::new(u64::MAX));
    let mut e = Engine::new(EngineConfig {
        synthetic: true,
        data_dir: Some(dir.join("work")),
        guard: guard((1, 2), (0, 0), &free),
        ..EngineConfig::default()
    });
    let rx = e.subscribe();
    let id = start(&mut e);
    until(&mut e, &rx, |ev| matches!(ev, Event::CaptureDone { .. }));
    let want = summary(&mut e, &id)["limit"].clone();
    assert_eq!(want["resource"], "memory");

    // saved while still open, opened, saved again, opened again: the field stays on the summary
    let (first, second) = (dir.join("first.lacap"), dir.join("second.lacap"));
    run(&mut e, "file.save", json!({ "capture": id, "path": first }));
    let opened = run(&mut e, "file.open", json!({ "path": first }))["capture"].clone();
    assert_eq!(opened["limit"], want, "opened: {opened}");
    let reopened = opened["id"].as_str().unwrap().to_string();
    assert_eq!(summary(&mut e, &reopened)["limit"], want, "in the session");
    run(&mut e, "file.save", json!({ "capture": reopened, "path": second }));
    let again = run(&mut e, "file.open", json!({ "path": second }))["capture"].clone();
    assert_eq!(again["limit"], want, "saved from an opened file: {again}");
    std::fs::remove_dir_all(&dir).ok();
}
