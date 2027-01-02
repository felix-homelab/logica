//! Captures whose trigger Logica looks for, from a scripted device through the engine, with the
//! intake on its thread and polled. The API cannot ask for one yet, so the tests set it themselves.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use logica_core::Level;
use logica_core::capture::{CaptureState, ChannelInfo};
use logica_core::trigger::{Condition, Kind};
use logica_device::{
    Block, BlockSink, Capabilities, CaptureConfig, CaptureMode, Device, DeviceError, DeviceInfo, RunOutcome,
    StopSignal, VirtualDriver,
};

use super::*;
use crate::state::Capture;
use crate::{Actor, Engine, EngineConfig, Invocation};

/// A chunk of the store: what is dropped is whole ones.
const C: u64 = 1 << 24;
const RATE: f64 = 1e8;
/// Samples in a delivery: none of the ends below falls between two.
const PIECE: u64 = C / 4;
/// Only a test that fails waits this long.
const SOON: Duration = Duration::from_secs(60);

/// One channel with known edges and losses. It waits at `hold` until it may go on.
#[derive(Clone, Default)]
struct Plan {
    id: &'static str,
    edges: Vec<u64>,
    gaps: Vec<(u64, u64)>,
    samples: u64,
    hold: Option<u64>,
    /// Once stopped, it does not end until it may go on.
    lingers: bool,
    go_on: Arc<AtomicBool>,
    /// It has sent everything, or was stopped.
    done: Arc<AtomicBool>,
}

struct Opened {
    plan: Plan,
    info: DeviceInfo,
    capabilities: Capabilities,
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
    fn configure(&mut self, _: &CaptureConfig) -> Result<(), DeviceError> {
        Ok(())
    }
    fn run(&mut self, sink: &mut dyn BlockSink, stop: &StopSignal) -> Result<RunOutcome, DeviceError> {
        let p = &self.plan;
        let channel =
            ChannelInfo { index: 0, name: "CH0".into(), colour: None, enabled: true, threshold_volts: None };
        sink.begin(&[channel], &[Level::Low], RATE)?;
        let mut at = 0;
        while at < p.samples && !stop.is_stopped() {
            if p.hold.is_some_and(|hold| hold <= at) && !p.go_on.load(Ordering::Acquire) {
                std::thread::sleep(Duration::from_millis(1));
                continue;
            }
            let end = (at + PIECE).min(p.samples);
            for &(from, samples) in p.gaps.iter().filter(|gap| (at..end).contains(&gap.0)) {
                sink.gap(from, samples);
            }
            let edges: Vec<u64> = p.edges.iter().copied().filter(|e| (at..end).contains(e)).collect();
            sink.block(Block::Transitions { slot: 0, edges: &edges })?;
            sink.block(Block::Advance { end })?;
            at = end;
        }
        while p.lingers && !p.go_on.load(Ordering::Acquire) {
            std::thread::sleep(Duration::from_millis(1));
        }
        p.done.store(true, Ordering::Release);
        Ok(RunOutcome { samples: at, stopped: at < p.samples })
    }
    fn close(&mut self) {}
}

impl VirtualDriver for Plan {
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
        let capabilities = Capabilities {
            channels: vec![0],
            rates_hz: vec![RATE],
            modes: vec![CaptureMode::Stream],
            ..Capabilities::none()
        };
        Ok(Box::new(Opened { plan: self.clone(), info: self.enumerate().remove(0), capabilities }))
    }
}

/// Edges at `edges`, and nothing else for `samples`.
fn plan(edges: &[u64], samples: u64) -> Plan {
    Plan { id: "scripted/a", edges: edges.to_vec(), samples, ..Plan::default() }
}

/// An edge on `slot`, with `before` samples before it and `samples` from it on.
fn edge(slot: usize, before: u64, samples: Option<u64>) -> Wanted {
    let conditions = vec![Condition { slot, kind: Kind::Change }];
    Wanted { rule: Rule::new(vec![Step::Inputs { conditions, count: 1 }]).unwrap(), before, samples }
}

fn run(e: &mut Engine, command: &str, input: Value) -> Value {
    e.execute(&Actor::User, &Invocation { command: command.into(), input })
        .unwrap_or_else(|x| panic!("{command}: {}", x.message))
}

/// Starts one capture of all `plans`, which waits for what is `wanted`.
fn start(thread: bool, plans: &[&Plan], wanted: Wanted) -> (Engine, String) {
    let mut e = Engine::new(EngineConfig { intake_thread: thread, ..EngineConfig::default() });
    for &p in plans {
        e.add_driver(Box::new(p.clone()));
    }
    run(&mut e, "device.list", json!({}));
    for p in plans {
        run(&mut e, "device.connect", json!({ "device": p.id }));
        let config = json!({ "channels": [0], "sampleRateHz": RATE, "samples": p.samples, "mode": "stream" });
        run(&mut e, "device.configure", json!({ "device": p.id, "config": config }));
    }
    e.devices.get_mut(plans[0].id).unwrap().wanted = Some(wanted);
    let with: Vec<&str> = plans[1..].iter().map(|p| p.id).collect();
    let started = run(&mut e, "capture.start", json!({ "device": plans[0].id, "with": with, "wait": false }));
    (e, started["id"].as_str().unwrap().to_string())
}

fn wait_for(what: &str, mut done: impl FnMut() -> bool) {
    let began = Instant::now();
    while !done() {
        assert!(began.elapsed() < SOON, "{what}");
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// Polls until the capture has `samples`, which its device holds at.
fn reaches(e: &mut Engine, id: &str, samples: u64) {
    wait_for("the capture does not get there", || {
        e.poll();
        e.captures.get(id).is_some_and(|c| c.store.sample_count() >= samples)
    });
}

fn to_the_end<'a>(e: &'a mut Engine, id: &str) -> &'a Capture {
    wait_for("the capture does not end", || {
        e.poll();
        !e.is_busy()
    });
    &e.captures[id]
}

/// The trigger, the first sample kept, the end, and how the capture ended.
fn kept(c: &Capture) -> (Option<u64>, u64, u64, CaptureState) {
    (c.meta.trigger, c.store.first_sample(), c.store.sample_count(), c.meta.state)
}

#[test]
fn a_trigger_before_the_time_asked_for_has_passed_keeps_what_there_is() {
    for thread in [true, false] {
        let p = plan(&[1_000, C + 77, 2 * C], 40 * C);
        let (mut e, id) = start(thread, &[&p], edge(0, 3 * C, Some(C + 78 - 1_000)));
        let c = to_the_end(&mut e, &id);
        // the length counts from the trigger, and the end is inside a delivery
        assert_eq!(kept(c), (Some(1_000), 0, C + 78, CaptureState::Complete));
        assert_eq!(c.store.edges_in(0, 0, C + 78).unwrap(), [1_000, C + 77], "up to the last sample");
        assert_eq!(c.meta.notes, [], "it did not fail and was not stopped early");
    }
}

#[test]
fn nothing_past_the_end_is_shown_while_the_device_still_stops() {
    for thread in [true, false] {
        let p = Plan { lingers: true, ..plan(&[C + 1, 2 * C + 5], 40 * C) };
        let (mut e, id) = start(thread, &[&p], edge(0, 0, Some(C)));
        reaches(&mut e, &id, 2 * C + 1);
        assert_eq!(kept(&e.captures[&id]), (Some(C + 1), C, 2 * C + 1, CaptureState::Capturing));
        p.go_on.store(true, Ordering::Release);
        let c = to_the_end(&mut e, &id);
        assert_eq!(kept(c), (Some(C + 1), C, 2 * C + 1, CaptureState::Complete));
    }
}

#[test]
fn a_trigger_while_the_newest_part_is_kept_has_the_time_before_it() {
    for thread in [true, false] {
        let at = 10 * C + 5;
        // the sample before the trigger's chunk is the first one asked for
        let p = plan(&[at, at + 9], 40 * C);
        let (mut e, id) = start(thread, &[&p], edge(0, 6, Some(2 * C)));
        let c = to_the_end(&mut e, &id);
        assert_eq!(kept(c), (Some(at), 9 * C, at + 2 * C, CaptureState::Complete));
        assert_eq!(c.store.edges_in(0, 9 * C, at + 2 * C).unwrap(), [at, at + 9]);
        assert_eq!((c.view.from, c.view.to), (9 * C, at + 2 * C));
    }
}

#[test]
fn an_engine_held_up_for_longer_than_the_time_kept_loses_nothing_of_it() {
    for thread in [true, false] {
        let at = 8 * C + 5;
        // a polled intake cannot stop the device while nobody polls
        let samples = if thread { 1 << 45 } else { 30 * C };
        let p = Plan { hold: Some(5 * C), ..plan(&[4 * C + 3, 4 * C + 4, at], samples) };
        let conditions = vec![Condition { slot: 0, kind: Kind::Change }];
        let rule = Rule::new(vec![Step::Inputs { conditions, count: 3 }]).unwrap();
        let (mut e, id) = start(thread, &[&p], Wanted { rule, before: C, samples: Some(15 * C) });
        reaches(&mut e, &id, 5 * C);
        let c = &e.captures[&id];
        assert_eq!((c.meta.trigger, c.store.first_sample()), (None, 4 * C), "armed: the newest is kept");
        // the trigger and 15 times what is kept come while nobody polls
        p.go_on.store(true, Ordering::Release);
        wait_for("the device does not end", || p.done.load(Ordering::Acquire));
        // a command that runs meanwhile goes on reading what it began with
        let seen = e.captures[&id].store.edges_in(0, 4 * C, 5 * C);
        assert_eq!(seen.unwrap(), [4 * C + 3, 4 * C + 4]);
        let c = to_the_end(&mut e, &id);
        assert_eq!(kept(c), (Some(at), 7 * C, at + 15 * C, CaptureState::Complete));
    }
}

#[test]
fn a_device_that_ends_first_leaves_the_newest_part_or_what_followed_the_trigger() {
    for thread in [true, false] {
        let p = plan(&[], 7 * C + 9);
        let (mut e, id) = start(thread, &[&p], edge(0, C, Some(C)));
        let c = to_the_end(&mut e, &id);
        assert_eq!(kept(c), (None, 6 * C, 7 * C + 9, CaptureState::Complete), "it never fired");

        let p = plan(&[5 * C], 7 * C + 9);
        let (mut e, id) = start(thread, &[&p], edge(0, 1, Some(9 * C)));
        let c = to_the_end(&mut e, &id);
        assert_eq!(kept(c), (Some(5 * C), 4 * C, 7 * C + 9, CaptureState::Complete), "less than asked");
    }
}

#[test]
fn a_stop_keeps_the_newest_part_and_all_since_the_trigger() {
    for thread in [true, false] {
        for (edges, trigger, first) in [(&[][..], None, 5 * C), (&[2 * C + 1][..], Some(2 * C + 1), C)] {
            let p = Plan { hold: Some(6 * C), ..plan(edges, 40 * C) };
            let (mut e, id) = start(thread, &[&p], edge(0, 2, None));
            reaches(&mut e, &id, 6 * C);
            run(&mut e, "capture.stop", json!({ "device": p.id }));
            let c = to_the_end(&mut e, &id);
            assert_eq!(kept(c), (trigger, first, 6 * C, CaptureState::Aborted));
        }
    }
}

#[test]
fn lost_samples_right_before_the_trigger_are_said_with_it() {
    let gaps = vec![(100, 50), (2_000, 500), (C - 50, 9)];
    for (at, lost) in [(2_500, Some(2_000..2_500)), (2_501, None), (2_200, Some(2_000..2_500))] {
        let p = Plan { gaps: gaps.clone(), ..plan(&[at], 4 * C) };
        let (mut e, id) = start(true, &[&p], edge(0, 0, Some(C - 2_600)));
        let c = to_the_end(&mut e, &id);
        assert_eq!((c.meta.trigger, c.trigger_lost.clone()), (Some(at), lost), "{at}");
        assert_eq!(c.gaps.all().places, 2, "one said before the end but past it is not of the capture");
    }
}

#[test]
fn a_gap_of_a_device_without_a_channel_in_the_rule_makes_no_trigger_uncertain() {
    for thread in [true, false] {
        let gap = vec![(2_000, 500)];
        let lossy = |p: &Plan| Plan { gaps: gap.clone(), ..p.clone() };
        let a = plan(&[2_500], 4 * C);
        let b = Plan { id: "scripted/b", ..a.clone() };
        for (a, b, slot, lost) in [
            (a.clone(), lossy(&b), 0, None),
            (lossy(&a), b.clone(), 0, Some(2_000..2_500)),
            (a.clone(), lossy(&b), 1, Some(2_000..2_500)),
        ] {
            let (mut e, id) = start(thread, &[&a, &b], edge(slot, 0, Some(C)));
            let c = to_the_end(&mut e, &id);
            assert_eq!((c.meta.trigger, c.trigger_lost.clone()), (Some(2_500), lost));
            assert_eq!(c.gaps.all().samples, 500, "the capture has it either way");
        }
    }
}

#[test]
fn a_search_that_cannot_go_on_ends_the_capture_with_the_reason() {
    for thread in [true, false] {
        let (mut e, id) = start(thread, &[&plan(&[5], 40 * C)], edge(7, 0, Some(C)));
        let c = to_the_end(&mut e, &id);
        assert_eq!((c.meta.trigger, c.meta.state), (None, CaptureState::Aborted));
        let why = c.meta.failure.as_deref().unwrap();
        assert!(why.starts_with("Logica could not go on looking for the trigger: "), "{why}");
        assert!(c.store.sample_count() > 0, "what came is kept");
    }
}
