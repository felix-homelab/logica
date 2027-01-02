//! The intake of a running capture ([ADR 0024](../../../docs/adr/0024-the-intake-owns-a-running-captures-store.md)):
//! it owns the capture's store, writes into it what the device delivers, and shows the engine a
//! view of it. The engine learns of everything else as [`News`], in order, and gets the store back
//! when the capture is done. The intake never needs the engine, so no command can hold it up.

use std::io;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, TryRecvError, channel};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use logica_core::Sample;
use logica_core::capture::{ChannelInfo, LimitReached, LimitResource, Note};
use logica_core::io::RandomAccess;
use logica_core::lacap::StoreTarget;
use logica_core::store::CaptureStore;
use logica_device::StopSignal;
use logica_device::realtime::step_aside;

use crate::guard::{GuardConfig, Meter, Stage, message, stage, store_bytes};
use crate::live::{Delivery, Feed};
use crate::search::{Fired, Seeker, Wanted};

/// How often the engine gets a newer view. A view makes the store copy the chunk each busy channel
/// is writing (2 MiB at most), once.
const VIEW_EVERY: Duration = Duration::from_millis(20);

/// What the engine has to know, in the order it happened.
pub enum News {
    Begin {
        channels: Vec<ChannelInfo>,
        view: Box<CaptureStore>,
        sample_rate_hz: f64,
    },
    Note(Note),
    /// The analyser's trigger fired, or the one Logica looks for, which alone can say what was lost
    /// there.
    Trigger(Fired),
    /// Samples the device lost. A view that reaches past `at` comes later.
    Gap {
        at: Sample,
        samples: u64,
    },
    /// Data could not be taken in; the device is stopped and the rest of its data is left out.
    Failed(String),
    /// A limit of the capture guard was reached while the engine did not look; the device is stopped.
    Limit {
        reached: LimitReached,
        amount: u64,
        threshold: u64,
    },
    /// The capture is done and everything that is in it is in the store, which the engine owns from
    /// now on. No view follows; notes of the device still can. It never comes when the device never
    /// began.
    Captured {
        store: Box<CaptureStore>,
        /// Where the capture ends, if the store has more than that.
        cut: Option<Sample>,
    },
    /// The device is done, and so is the intake.
    End,
    /// The intake is gone without its store. The last view has what arrived until then.
    Lost,
}

/// What both sides look at.
#[derive(Default)]
struct Slot {
    /// The newest view, until the engine takes it.
    view: Mutex<Option<CaptureStore>>,
    /// The first sample a ring capture still needs.
    keep_from: AtomicU64,
    /// The first sample that the search for a trigger still needs ([`Seeker::free_to`]).
    free_to: AtomicU64,
    /// The engine let go of the capture.
    gone: AtomicBool,
}

impl Slot {
    fn view(&self) -> MutexGuard<'_, Option<CaptureStore>> {
        self.view.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// How often there is a newer view when the engine does not take them: after an error of ours the
/// last one is all that is left of the capture.
const VIEW_ANYWAY: Duration = Duration::from_millis(500);
/// How long the intake waits for the device before it looks at anything else.
const TICK: Duration = Duration::from_millis(5);
/// How much later than usual the engine may look at the capture guard's limits before the intake
/// does it.
const GUARD_LATE: Duration = Duration::from_secs(1);

/// The capture guard (ADR 0018) as the intake keeps it while the engine is busy.
pub struct Guard {
    pub config: GuardConfig,
    /// The folder whose disk it watches.
    pub folder: Option<PathBuf>,
    pub meter: Arc<Meter>,
    pub capture: String,
}

impl Guard {
    /// The limit `store` has reached, if it has and the engine did not look: with the amount and
    /// the threshold.
    fn reached(&self, store: &CaptureStore, rate: f64, now: Instant) -> Option<(LimitReached, u64, u64)> {
        let g = &self.config;
        let used = self.meter.count(&self.capture, store_bytes(store), now, g.every + GUARD_LATE)?;
        let free = self.folder.as_deref().and_then(|d| (g.free_space)(d).ok());
        let mut readings = vec![(LimitResource::Memory, used, g.memory_warn, g.memory_end)];
        readings.extend(free.map(|f| (LimitResource::Disk, f, g.disk_warn, g.disk_end)));
        let (resource, amount, _, end) = readings
            .into_iter()
            .find(|&(r, amount, warn, end)| stage(r, amount, warn, end) == Some(Stage::Ended))?;
        let ran = store.sample_count() as f64 / rate;
        let message = message(resource, Stage::Ended, amount, end, None, ran);
        Some((LimitReached { resource, message }, amount, end))
    }
}

impl Drop for Guard {
    fn drop(&mut self) {
        self.meter.forget(&self.capture);
    }
}

#[derive(PartialEq)]
enum Step {
    Took,
    Nothing,
    Done,
}

/// The capture file of an intake in real time, which waits for the disk with the standard policy.
struct Aside(Arc<dyn RandomAccess>);

impl RandomAccess for Aside {
    fn size(&self) -> io::Result<u64> {
        step_aside(|| self.0.size())
    }
    fn read_exact_at(&self, offset: u64, buf: &mut [u8]) -> io::Result<()> {
        step_aside(|| self.0.read_exact_at(offset, buf))
    }
    fn write_all_at(&self, offset: u64, data: &[u8]) -> io::Result<()> {
        step_aside(|| self.0.write_all_at(offset, data))
    }
    fn set_len(&self, len: u64) -> io::Result<()> {
        step_aside(|| self.0.set_len(len))
    }
    fn sync(&self) -> io::Result<()> {
        step_aside(|| self.0.sync())
    }
    fn release(&self, offset: u64, len: u64) {
        step_aside(|| self.0.release(offset, len));
    }
}

/// What belongs to one capture.
struct Current {
    /// Where the store goes, until the device begins.
    target: Option<StoreTarget>,
    store: Option<CaptureStore>,
    /// The search for its trigger, if Logica looks for it.
    seeker: Option<Seeker>,
    rate: f64,
    failed: bool,
    /// Where the last view ends, and when it was made.
    shown_to: Sample,
    shown: Option<Instant>,
}

/// The side that takes in data.
pub struct Intake {
    feed: Feed,
    /// The capture that takes the data, until it is done. Data after that is left out.
    current: Option<Current>,
    stop: StopSignal,
    news: Sender<News>,
    slot: Arc<Slot>,
    guard: Guard,
    /// When it looked at the limits last, and whether one was reached.
    looked: Instant,
    limit: bool,
}

impl Intake {
    fn tell(&self, n: News) {
        // an engine that is gone needs no news
        let _ = self.news.send(n);
    }

    fn fail(&mut self, why: String) {
        if let Some(current) = &mut self.current {
            current.failed = true;
        }
        self.stop.stop();
        self.tell(News::Failed(why));
    }

    /// Takes in one delivery, waiting up to `wait` for it.
    fn step(&mut self, wait: Duration) -> Step {
        if self.slot.gone.load(Ordering::Acquire) {
            return Step::Done;
        }
        let step = match self.feed.recv_timeout(wait) {
            Ok(d) => {
                self.take(d);
                self.seek();
                Step::Took
            }
            Err(RecvTimeoutError::Timeout) => Step::Nothing,
            Err(RecvTimeoutError::Disconnected) => Step::Done,
        };
        self.show();
        self.look();
        step
    }

    /// Looks for the trigger in what has come, and says what may be dropped.
    fn seek(&mut self) {
        let Some(c) = self.current.as_mut().filter(|c| !c.failed) else { return };
        let (Some(seeker), Some(store)) = (&mut c.seeker, &c.store) else { return };
        let looked = seeker.look(store);
        self.slot.free_to.store(seeker.free_to(), Ordering::Release);
        let whole = seeker.end().is_some_and(|end| store.sample_count() >= end);
        match looked {
            Ok(Some(fired)) => self.tell(News::Trigger(fired)),
            Ok(None) => {}
            Err(e) => return self.fail(format!("Logica could not go on looking for the trigger: {e}")),
        }
        if whole {
            self.finished();
        }
    }

    /// The capture has all it is to have, while the device still sends. What follows it is decided
    /// here and nowhere else: nothing, so the device stops.
    fn finished(&mut self) {
        self.hand_over();
        self.stop.stop();
    }

    /// Drops what the engine does not need any more, and gives it a newer view when it is time.
    fn show(&mut self) {
        let Some(c) = &mut self.current else { return };
        let Some(store) = &mut c.store else { return };
        store.drop_before(self.slot.keep_from.load(Ordering::Acquire));
        let count = store.sample_count();
        if count > c.shown_to && c.shown.is_none_or(|t| t.elapsed() >= VIEW_EVERY) {
            let mut view = self.slot.view();
            if view.is_none() || c.shown.is_none_or(|t| t.elapsed() >= VIEW_ANYWAY) {
                *view = Some(store.reader());
                (c.shown_to, c.shown) = (count, Some(Instant::now()));
            }
        }
    }

    /// Ends the capture at a limit when the engine is too busy to do it.
    fn look(&mut self) {
        let (Some(c), false) = (&self.current, self.limit) else { return };
        let Some(store) = &c.store else { return };
        let now = Instant::now();
        if now.duration_since(self.looked) < self.guard.config.every.max(TICK) {
            return;
        }
        self.looked = now;
        if let Some((reached, amount, threshold)) = self.guard.reached(store, c.rate, now) {
            self.limit = true;
            self.stop.stop();
            self.tell(News::Limit { reached, amount, threshold });
        }
    }

    fn take(&mut self, d: Delivery) {
        let d = match d {
            Delivery::Note(n) => return self.tell(News::Note(n)),
            Delivery::Trigger(at) => return self.tell(News::Trigger(Fired { at, lost: None })),
            d => d,
        };
        // what comes after a failure would leave a gap
        let Some(c) = self.current.as_mut().filter(|c| !c.failed) else { return };
        match d {
            Delivery::Gap { at, samples, slots } => {
                if let Some(seeker) = &mut c.seeker {
                    seeker.gap(at, samples, slots.as_ref());
                }
                self.tell(News::Gap { at, samples });
            }
            Delivery::Begin { channels, initial, sample_rate_hz } => {
                let Some(target) = c.target.take() else {
                    return self.fail("The device began the capture twice.".into());
                };
                match target.create(&initial) {
                    Ok(store) => {
                        let view = Box::new(store.reader());
                        (c.store, c.rate) = (Some(store), sample_rate_hz);
                        self.tell(News::Begin { channels, view, sample_rate_hz });
                    }
                    Err(e) => self.fail(e.to_string()),
                }
            }
            data => {
                let Some(store) = &mut c.store else {
                    return self.fail("The device sent data before it began the capture.".into());
                };
                if let Err(e) = data.apply(store) {
                    let why = match store.write_failure() {
                        // a full disk: nothing that arrived is lost (`CaptureStore::write_failure`)
                        Some(_) => format!("{e}. Save the capture to another disk."),
                        None => e.to_string(),
                    };
                    self.fail(why);
                }
            }
        }
    }

    /// The capture is done: the engine gets its store, and cuts it. A cut here would take the chunks
    /// that are not in the file yet from the view a command may be reading (`CaptureStore::reader`).
    fn hand_over(&mut self) {
        let Some(Current { store: Some(store), seeker, .. }) = self.current.take() else { return };
        let cut = seeker.and_then(|s| s.end()).filter(|&end| store.sample_count() >= end);
        // a view that the engine has not taken is older than the store
        self.slot.view().take();
        self.tell(News::Captured { store: Box::new(store), cut });
    }

    /// The device is done.
    fn end(&mut self) {
        self.hand_over();
        self.tell(News::End);
    }
}

/// The engine's side of an intake. Dropping it ends the intake, and with it the device.
pub struct Handle {
    news: Receiver<News>,
    slot: Arc<Slot>,
    /// The intake itself when the engine runs it; otherwise it has a thread.
    intake: Option<Box<Intake>>,
}

impl Handle {
    /// An intake on a thread of its own, which takes in data whatever the engine does. When the
    /// thread panics, its store, its feed (so the device ends) and its news go in that order, and
    /// the engine reads [`News::Lost`].
    ///
    /// Given what is `wanted`, either intake looks for that trigger.
    pub fn on_a_thread(
        feed: Feed,
        target: StoreTarget,
        stop: StopSignal,
        guard: Guard,
        wanted: Option<Wanted>,
    ) -> Handle {
        let target = StoreTarget { backing: Arc::new(Aside(target.backing)), ..target };
        let (news, slot, mut intake) = intake(feed, target, stop, guard, wanted);
        std::thread::spawn(move || {
            // off again when the thread ends, however it does
            let _keep_up = logica_device::realtime::keep_up();
            while intake.step(TICK) != Step::Done {}
            intake.end();
        });
        Handle { news, slot, intake: None }
    }

    /// An intake that works when the engine lets it ([`Handle::work`]), as it did up to Logica
    /// 0.2 (`LOGICA_INTAKE=poll`, for one release).
    pub fn polled(
        feed: Feed,
        target: StoreTarget,
        stop: StopSignal,
        guard: Guard,
        wanted: Option<Wanted>,
    ) -> Handle {
        let (news, slot, intake) = intake(feed, target, stop, guard, wanted);
        Handle { news, slot, intake: Some(Box::new(intake)) }
    }

    /// Takes in what waits, for `most` at most.
    pub fn work(&mut self, most: Duration) {
        let until = Instant::now() + most;
        while Instant::now() < until && self.step(Duration::ZERO) {}
    }

    /// One delivery for an intake that the engine runs. Returns whether there was one.
    fn step(&mut self, wait: Duration) -> bool {
        let Some(i) = &mut self.intake else { return false };
        let step = i.step(wait);
        if step == Step::Done {
            i.end();
            self.intake = None;
        }
        step == Step::Took
    }

    /// The next piece of news, waiting up to `wait` for it. To be asked until [`News::End`] or
    /// [`News::Lost`].
    pub fn next(&mut self, wait: Duration) -> Option<News> {
        let next = if wait.is_zero() {
            self.news.try_recv()
        } else if self.intake.is_some() {
            // nobody else brings news: wait for the device
            if self.step(wait) {
                self.work(wait);
            }
            self.news.try_recv()
        } else {
            self.news.recv_timeout(wait).map_err(|e| match e {
                RecvTimeoutError::Timeout => TryRecvError::Empty,
                RecvTimeoutError::Disconnected => TryRecvError::Disconnected,
            })
        };
        match next {
            Ok(n) => Some(n),
            Err(TryRecvError::Disconnected) => Some(News::Lost),
            Err(TryRecvError::Empty) => None,
        }
    }

    /// The newest view, if there is a newer one than the last.
    pub fn view(&self) -> Option<CaptureStore> {
        self.slot.view().take()
    }

    /// The first sample that may still be needed while a trigger is looked for, and of what is kept
    /// once it fired. It can lie past the newest view.
    pub fn free_to(&self) -> Sample {
        self.slot.free_to.load(Ordering::Acquire)
    }

    /// Lets the store forget what is before `first`.
    pub fn keep_from(&self, first: Sample) {
        self.slot.keep_from.store(first, Ordering::Release);
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        self.slot.gone.store(true, Ordering::Release);
    }
}

fn intake(
    feed: Feed,
    target: StoreTarget,
    stop: StopSignal,
    guard: Guard,
    wanted: Option<Wanted>,
) -> (Receiver<News>, Arc<Slot>, Intake) {
    let (tx, news) = channel();
    let slot = Arc::new(Slot::default());
    let intake = Intake {
        feed,
        current: Some(Current {
            target: Some(target),
            store: None,
            seeker: wanted.map(Seeker::new),
            rate: 0.0,
            failed: false,
            shown_to: 0,
            shown: None,
        }),
        stop,
        news: tx,
        slot: slot.clone(),
        guard,
        looked: Instant::now(),
        limit: false,
    };
    (news, slot, intake)
}
