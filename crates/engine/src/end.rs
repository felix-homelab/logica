//! The orderly end of an engine whose program quits (issue #504), in two steps. First, within a
//! time limit, running captures stop, outputs that were switched on go off and devices are closed;
//! devices are dealt with at the same time, so that one that does not answer holds up no other.
//! Then, with every device closed, the captures are kept, which takes as long as writing them
//! takes.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, mpsc};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use logica_core::capture::CaptureState;
use logica_device::{Device, Output, StopSignal};

use crate::engine::{Engine, POLL_BUDGET};

/// Says that the program is quitting. It is not behind the engine's lock: a command that waits
/// for a capture holds that lock, and ends once the capture is asked to stop.
#[derive(Clone, Default)]
pub struct Ending(Arc<State>);

#[derive(Default)]
struct State {
    began: AtomicBool,
    stops: Mutex<Vec<StopSignal>>,
    /// Devices the engine has set aside, by id, where they can be reached without its lock.
    aside: Mutex<Vec<(String, Aside)>>,
}

/// The captures that run or wait for their trigger, counted where they can be asked for without
/// the engine's lock, which a command that waits for a capture holds. The app keeps the computer
/// awake while there is one.
#[derive(Clone, Default)]
pub struct Underway(Arc<AtomicUsize>);

impl Underway {
    pub fn any(&self) -> bool {
        self.0.load(Ordering::SeqCst) > 0
    }

    /// Counts one capture until what this returns is dropped, so that no way of ending one can
    /// leave it counted.
    pub(crate) fn count(&self) -> Counted {
        self.0.fetch_add(1, Ordering::SeqCst);
        Counted(self.0.clone())
    }
}

pub(crate) struct Counted(Arc<AtomicUsize>);

impl Drop for Counted {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

enum Aside {
    Here(Box<dyn Device>),
    /// Its outputs are being switched off, or are off.
    Off(JoinHandle<Box<dyn Device>>),
}

/// Switches off every output that may be on, on a thread of its own.
fn switch_off(mut device: Box<dyn Device>) -> JoinHandle<Box<dyn Device>> {
    std::thread::spawn(move || {
        for index in 0..device.capabilities().outputs {
            if device.output_state(index).is_none_or(|o| o.enabled) {
                // one that cannot be confirmed off is reported when the device is closed
                let _ = device.set_output(Output {
                    index,
                    enabled: false,
                    frequency_hz: 1_000.0,
                    duty_percent: 50.0,
                });
            }
        }
        device
    })
}

impl Ending {
    fn stops(&self) -> MutexGuard<'_, Vec<StopSignal>> {
        self.0.stops.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn aside(&self) -> MutexGuard<'_, Vec<(String, Aside)>> {
        self.0.aside.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Asks every capture to stop and switches off the outputs of the devices set aside; from now
    /// on no capture starts and no device is connected. It does not wait for either.
    pub fn begin(&self) {
        {
            let stops = self.stops();
            self.0.began.store(true, Ordering::Release);
            stops.iter().for_each(StopSignal::stop);
        }
        let mut aside = self.aside();
        *aside = std::mem::take(&mut *aside)
            .into_iter()
            .map(|(id, a)| match a {
                Aside::Here(device) => (id, Aside::Off(switch_off(device))),
                off => (id, off),
            })
            .collect();
    }

    /// Keeps `device` until [`Self::take`]; once the program quits, its outputs go off at once.
    pub(crate) fn set_aside(&self, id: &str, device: Box<dyn Device>) {
        let mut aside = self.aside();
        // read under the lock, so that `begin` either sees the device or is seen here
        let a = if self.began() { Aside::Off(switch_off(device)) } else { Aside::Here(device) };
        aside.push((id.into(), a));
    }

    /// The device set aside under `id`, after its outputs went off if they were to. None if there
    /// is none, or its driver panicked.
    pub(crate) fn take(&self, id: &str) -> Option<Box<dyn Device>> {
        let found = {
            let mut aside = self.aside();
            let k = aside.iter().position(|(d, _)| d == id)?;
            aside.remove(k).1
        };
        match found {
            Aside::Here(device) => Some(device),
            Aside::Off(off) => off.join().ok(),
        }
    }

    pub fn began(&self) -> bool {
        self.0.began.load(Ordering::Acquire)
    }

    pub(crate) fn watch(&self, stop: &StopSignal) {
        let mut stops = self.stops();
        if self.began() {
            stop.stop();
        }
        stops.push(stop.clone());
    }
}

/// What closing down did.
#[derive(Debug, Default, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Ended {
    /// How many captures [`Engine::keep_captures`] has to keep.
    pub to_keep: usize,
    /// What could not be done, as sentences for the log.
    pub problems: Vec<String>,
}

/// The captures kept, and those that could not be.
#[derive(Debug, Default, serde::Serialize)]
pub struct Kept {
    /// Files that can be opened again.
    pub kept: Vec<PathBuf>,
    /// Why a capture is not kept, as sentences for the person.
    pub problems: Vec<String>,
}

/// A device's id once it is closed, and the outputs it could not confirm off.
type Closed = (String, Vec<u32>);

/// Switches off what is on and closes the device, on a thread of its own: a device that does not
/// answer is left behind.
fn release(id: String, mut device: Box<dyn Device>, on: Vec<Output>, done: mpsc::Sender<Closed>) {
    std::thread::spawn(move || {
        let failed: Vec<u32> = on
            .into_iter()
            .filter(|o| device.set_output(Output { enabled: false, ..*o }).is_err())
            .map(|o| o.index)
            .collect();
        device.close();
        // closing switches outputs off too: what the device says afterwards counts
        let still_on =
            failed.into_iter().filter(|&i| device.output_state(i).is_none_or(|o| o.enabled)).collect();
        let _ = done.send((id, still_on));
    });
}

impl Engine {
    /// The handle that says the program is quitting.
    pub fn ending(&self) -> Ending {
        self.ending.clone()
    }

    /// Whether any capture runs or waits for its trigger, for the host to keep beside the engine.
    pub fn underway(&self) -> Underway {
        self.underway.clone()
    }

    /// Sets aside the open devices with an output on, before a command that can hold the engine
    /// long, as a save does. Their outputs can then go off without waiting for it.
    pub fn set_outputs_aside(&mut self) -> Vec<String> {
        // what has ended is collected first: a device is back before it is set aside
        self.poll();
        let mut ids = Vec::new();
        for (id, d) in &mut self.devices {
            if d.outputs.iter().any(|o| o.enabled)
                && let Some(device) = d.device.take()
            {
                self.ending.set_aside(id, device);
                ids.push(id.clone());
            }
        }
        ids
    }

    /// Takes back what [`Self::set_outputs_aside`] set aside.
    pub fn take_back(&mut self, ids: Vec<String>) {
        for id in ids {
            if let Some(device) = self.ending.take(&id)
                && let Some(d) = self.devices.get_mut(&id)
            {
                d.device = Some(device);
                if self.ending.began() {
                    crate::cmd::devices::read_outputs(d);
                }
            }
        }
    }

    /// Stops the captures, switches outputs off and closes the devices, within `limit`.
    /// `promised` are captures the person was told are kept: they were running when asked, and
    /// are kept also when they have ended since. Calling it again does nothing more.
    pub fn shut_down(&mut self, limit: Duration, promised: &[String]) -> Ended {
        let until = Instant::now() + limit;
        self.ending.begin();
        let mut ended = Ended::default();
        let (done, closed) = mpsc::channel();
        let mut closing: Vec<String> = Vec::new();
        loop {
            // a device is closed as soon as no capture holds it
            for (id, d) in &mut self.devices {
                if let Some(device) = d.device.take() {
                    let on = d.outputs.iter().filter(|o| o.enabled).copied().collect();
                    release(id.clone(), device, on, done.clone());
                    closing.push(id.clone());
                }
            }
            while let Ok((id, still_on)) = closed.try_recv() {
                closing.retain(|c| *c != id);
                self.devices.remove(&id);
                if !still_on.is_empty() {
                    ended.problems.push(format!(
                        "{id} could not confirm that output {} is off.",
                        still_on.iter().map(ToString::to_string).collect::<Vec<_>>().join(", ")
                    ));
                }
            }
            let waiting = self.devices.values().any(|d| d.device.is_some());
            if self.running.is_empty() && closing.is_empty() && !waiting {
                break;
            }
            if Instant::now() >= until {
                break;
            }
            let mut i = 0;
            while i < self.running.len() {
                let mut r = self.running.remove(i);
                r.intake.work(POLL_BUDGET);
                self.pump(&mut r, Duration::ZERO);
                if r.ended && r.handle.is_finished() {
                    self.finish_running(r, Duration::ZERO);
                } else {
                    self.running.insert(i, r);
                    i += 1;
                }
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        for r in &self.running {
            ended.problems.push(format!(
                "The capture on {} did not stop in time; what it had is not kept.",
                r.devices.join(" and ")
            ));
        }
        for id in closing {
            ended.problems.push(format!("{id} did not answer while it was closed."));
        }
        for id in promised {
            let over =
                self.captures.get(id).is_some_and(|c| c.unsaved && c.meta.state != CaptureState::Capturing);
            if over && !self.quit_ended.contains(id) {
                self.quit_ended.push(id.clone());
            }
        }
        // a capture without a sample holds nothing worth a file
        let captures = &self.captures;
        self.quit_ended
            .retain(|id| captures.get(id).is_some_and(|c| c.store.sample_count() > c.store.first_sample()));
        ended.to_keep = self.quit_ended.len();
        ended
    }

    /// Saves in `dir` the captures that [`Engine::shut_down`] found to keep.
    pub fn keep_captures(&mut self, dir: &Path) -> Kept {
        let mut all = Kept::default();
        for capture in std::mem::take(&mut self.quit_ended) {
            match crate::cmd::files::keep(self, &capture, dir) {
                Ok(path) => all.kept.push(path),
                Err(why) => {
                    all.problems.push(why);
                    self.unkept.insert(capture);
                }
            }
        }
        all
    }
}
