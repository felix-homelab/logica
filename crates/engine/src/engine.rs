//! The engine: one session with its captures, devices, leases and history. Every client (the
//! window, MCP, the CLI, tests) calls [`Engine::execute`] with an actor and an invocation; events go
//! to every subscriber.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use serde_json::Value;

use logica_core::capture::{
    CaptureMeta, CaptureState, ChannelInfo, LimitReached, LimitResource, Note, NoteLevel, Source, whole,
};
use logica_core::lacap::StoreTarget;
use logica_core::store::{CaptureStore, DEFAULT_CACHE_BUDGET};
use logica_core::{Level, Sample};
use logica_device::{Device, Output, OutputQueue, RunOutcome, StopSignal, VirtualDriver};
use logica_protocols::Registry;
use logica_protocols::protocol::Protocol;

use crate::commands::spec;
use crate::contract::{Actor, CommandError, ErrorCode, Event, HistoryEntry, Invocation, LimitStage, Undo};
use crate::guard::{GuardConfig, Stage, Watch};
use crate::live::Delivery;
use crate::state::Capture;

/// Longest a poll spends taking in device data, so commands stay responsive while capturing.
const POLL_BUDGET: Duration = Duration::from_millis(25);

pub struct EngineConfig {
    /// Where working `.lacap` files of new captures and imports go; memory when `None`.
    pub data_dir: Option<PathBuf>,
    pub cache_budget: usize,
    /// Where to look for virtual analysers (`logica-vla`); none unless given, so tests do not
    /// depend on what runs on the machine. The app passes [`EngineConfig::vla_from_env`].
    pub vla_addresses: Vec<String>,
    /// Offer the synthetic device (programs of known signals, in-process). Off in the app, where
    /// the virtual analyser is the way to capture without hardware; tests turn it on.
    pub synthetic: bool,
    /// Look for USB analysers (the FNIRSI DLA). Off by default so
    /// tests do not depend on what is plugged into the machine; the app and `logica mcp` turn it
    /// on.
    pub usb: bool,
    /// When the capture guard warns and ends a running capture (ADR 0018): this machine's
    /// defaults unless set; the hosts use [`GuardConfig::from_env`].
    pub guard: GuardConfig,
}

impl EngineConfig {
    /// `LOGICA_VLA` (comma-separated `host:port`), else the analyser's default address.
    pub fn vla_from_env() -> Vec<String> {
        logica_vla_driver::addresses_from_env()
    }

    /// Whether to look for USB analysers: yes unless `LOGICA_USB` is `0` (the app's tests set
    /// that so an attached analyser does not change what they see).
    pub fn usb_from_env() -> bool {
        usb_enabled(std::env::var("LOGICA_USB").ok().as_deref())
    }
}

/// The rule of [`EngineConfig::usb_from_env`]: on, unless the value is `0`.
fn usb_enabled(value: Option<&str>) -> bool {
    value.is_none_or(|v| v.trim() != "0")
}

impl Default for EngineConfig {
    fn default() -> Self {
        EngineConfig {
            data_dir: None,
            cache_budget: DEFAULT_CACHE_BUDGET,
            vla_addresses: Vec::new(),
            synthetic: false,
            usb: false,
            guard: GuardConfig::default(),
        }
    }
}

/// Who runs a command.
pub struct Ctx {
    pub actor: Actor,
    /// An undo or a redo: the command brings back what was, so it may refer to things that have
    /// gone since (a formula reading a channel that was removed), as the state it restores did.
    pub replay: bool,
}

/// What a command handler returns.
pub struct Done {
    pub output: Value,
    /// How to undo it (recorded for `Undo::Inverse` commands).
    pub inverse: Option<Invocation>,
    /// The command as done, with any ids it created filled in, so redo recreates the same ids.
    pub canonical: Option<Value>,
    /// The feed line, without the actor: "added an I2C decoder on CH4 and CH5".
    pub summary: String,
    /// Whether to record it in the history (agents' view changes are, the person's are not).
    pub record: bool,
    /// Why this particular call cannot be undone, when its command usually can.
    pub never_because: Option<String>,
}

impl Done {
    pub fn query(output: Value) -> Self {
        Done {
            output,
            inverse: None,
            canonical: None,
            summary: String::new(),
            record: false,
            never_because: None,
        }
    }
    pub fn edit(output: Value, inverse: Invocation, summary: impl Into<String>) -> Self {
        Done {
            output,
            inverse: Some(inverse),
            canonical: None,
            summary: summary.into(),
            record: true,
            never_because: None,
        }
    }
    pub fn never(output: Value, summary: impl Into<String>) -> Self {
        Done {
            output,
            inverse: None,
            canonical: None,
            summary: summary.into(),
            record: true,
            never_because: None,
        }
    }
    pub fn canonical(mut self, input: Value) -> Self {
        self.canonical = Some(input);
        self
    }
}

/// A device opened by `device.connect`.
pub struct OpenDevice {
    pub device: Option<Box<dyn Device>>,
    pub configured: bool,
    /// Samples per channel of the last configuration.
    pub samples: Sample,
    /// Rate and channels of the last configuration (several devices in one capture must agree).
    pub rate_hz: f64,
    pub channels: Vec<u32>,
    /// The outputs as last set (all off when connected; the driver switches them off).
    pub outputs: Vec<Output>,
    /// Where output settings go while a capture holds the device.
    pub output_queue: Option<OutputQueue>,
}

/// A capture running on a worker thread. Its data arrives on `feed` (see [`crate::live`]); the
/// capture joins the session with the first block, in the state `capturing`.
pub struct Running {
    /// The devices it captures from: one, or several into one capture ([`crate::group`]).
    pub devices: Vec<String>,
    pub capture: String,
    pub title: String,
    pub source: Source,
    pub stop: StopSignal,
    pub handle: JoinHandle<RunResult>,
    pub feed: crate::live::Feed,
    /// Where the store goes, until the device begins.
    pub target: Option<StoreTarget>,
    /// Samples asked for, for the progress fraction.
    pub samples: Sample,
    /// Whether the device began, so the capture is in the session.
    pub begun: bool,
    /// Why the data could not be taken in; the capture is stopped and keeps what arrived.
    pub failed: Option<String>,
    /// Samples in the last progress event.
    pub reported: Sample,
    /// The limits the guard has warned of for this capture.
    pub warned: Vec<LimitResource>,
    /// The limit the guard ended it at; it is stopping.
    pub limit: Option<LimitReached>,
    /// A ring capture: how much of the newest part it keeps.
    pub(crate) keep: Option<crate::cmd::devices::CaptureKeep>,
}

/// The devices back, by id, and how the capture went.
pub type RunResult = (Vec<(String, Box<dyn Device>)>, Result<RunOutcome, String>);

/// How many history entries the engine keeps; older ones can no longer be undone.
pub const HISTORY_LIMIT: usize = 10_000;

pub struct Engine {
    pub(crate) cfg: EngineConfig,
    pub(crate) registry: Registry,
    pub(crate) custom: Vec<Arc<dyn Protocol>>,
    pub(crate) captures: BTreeMap<String, Capture>,
    pub(crate) active: Option<String>,
    pub(crate) history: Vec<HistoryEntry>,
    /// Ids of undone entries in the order they were undone: redo takes an actor's latest.
    pub(crate) undone_order: Vec<u64>,
    pub(crate) drivers: Vec<Box<dyn VirtualDriver>>,
    pub(crate) devices: BTreeMap<String, OpenDevice>,
    pub(crate) leases: BTreeMap<String, Actor>,
    pub(crate) running: Vec<Running>,
    /// Devices disconnected because their driver panicked, with why; until connected again.
    pub(crate) lost: BTreeMap<String, String>,
    /// The person's "stop agent actions" switch (`docs/development/ui.md`): agents' capture and output commands
    /// are refused while it is on.
    pub(crate) agents_paused: bool,
    /// Every device the drivers offer: driver index, info, capabilities (filled on first use).
    pub(crate) catalogue: Vec<(usize, logica_device::DeviceInfo, logica_device::Capabilities)>,
    subscribers: Vec<mpsc::Sender<Event>>,
    /// What the capture guard saw last.
    watch: Watch,
    revision: u64,
    next_id: u64,
}

/// Why a capture failed, and why its device is disconnected, after its driver panicked. With
/// `outputs`, nothing is known of them: no one is left to ask.
pub(crate) fn driver_lost(outputs: usize) -> String {
    let mut why = String::from(
        "The device driver stopped unexpectedly, so the device was disconnected. Connect it again to use it.",
    );
    if outputs > 0 {
        why.push_str(
            " Logica could not confirm that its outputs are off: check what is wired to them, or unplug the analyser.",
        );
    }
    why
}

pub(crate) fn err(code: ErrorCode, message: impl Into<String>) -> CommandError {
    CommandError::new(code, message)
}

impl Engine {
    pub fn new(cfg: EngineConfig) -> Self {
        let mut drivers: Vec<Box<dyn VirtualDriver>> = Vec::new();
        if cfg.synthetic {
            drivers.push(Box::new(logica_synthetic::SyntheticDriver));
        }
        if !cfg.vla_addresses.is_empty() {
            drivers.push(Box::new(logica_vla_driver::VlaDriver::new(cfg.vla_addresses.clone())));
        }
        if cfg.usb {
            drivers.push(Box::new(logica_fnirsi_dla::FnirsiDlaEngineDriver));
        }
        Engine {
            cfg,
            registry: logica_protocols::registry(),
            custom: Vec::new(),
            captures: BTreeMap::new(),
            active: None,
            history: Vec::new(),
            undone_order: Vec::new(),
            drivers,
            devices: BTreeMap::new(),
            leases: BTreeMap::new(),
            running: Vec::new(),
            lost: BTreeMap::new(),
            agents_paused: false,
            catalogue: Vec::new(),
            subscribers: Vec::new(),
            watch: Watch::default(),
            revision: 0,
            next_id: 1,
        }
    }

    /// Adds a driver to the ones the configuration chose (a host with a device of its own, and
    /// tests).
    pub fn add_driver(&mut self, driver: Box<dyn VirtualDriver>) {
        self.drivers.push(driver);
        self.catalogue.clear();
    }

    /// Events from now on; a dropped receiver unsubscribes.
    pub fn subscribe(&mut self) -> mpsc::Receiver<Event> {
        let (tx, rx) = mpsc::channel();
        self.subscribers.push(tx);
        rx
    }

    pub(crate) fn emit(&mut self, e: Event) {
        self.subscribers.retain(|s| s.send(e.clone()).is_ok());
    }

    pub(crate) fn changed(&mut self) {
        self.revision += 1;
        let revision = self.revision;
        self.emit(Event::StateChanged { revision });
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// A fresh id with a prefix: "c3", "uart-4", "m7".
    pub(crate) fn new_id(&mut self, prefix: &str) -> String {
        let id = format!("{prefix}{}", self.next_id);
        self.next_id += 1;
        id
    }

    /// Makes sure ids given back by redo or an undo are not handed out again.
    pub(crate) fn reserve_id(&mut self, id: &str) {
        let digits: String =
            id.chars().rev().take_while(char::is_ascii_digit).collect::<String>().chars().rev().collect();
        if let Ok(n) = digits.parse::<u64>() {
            self.next_id = self.next_id.max(n + 1);
        }
    }

    pub(crate) fn capture(&self, id: &str) -> Result<&Capture, CommandError> {
        self.captures.get(id).ok_or_else(|| self.missing(id))
    }

    /// Why there is no capture `id`: not begun yet (the device has delivered nothing, so its channels
    /// and sample rate are not known and the capture is not in the session), or never there.
    fn missing(&self, id: &str) -> CommandError {
        if self.running.iter().any(|r| r.capture == id && !r.begun) {
            return err(
                ErrorCode::NotFound,
                format!(
                    "Capture \"{id}\" has started but the device has not delivered its first data yet, so it is not open. It joins the session when the first data arrives: ask session.get, then try again."
                ),
            );
        }
        err(
            ErrorCode::NotFound,
            format!("There is no capture \"{id}\". session.get lists the open captures."),
        )
    }

    pub(crate) fn capture_mut(&mut self, id: &str) -> Result<&mut Capture, CommandError> {
        if !self.captures.contains_key(id) {
            return Err(self.missing(id));
        }
        Ok(self.captures.get_mut(id).expect("checked above"))
    }

    /// Marks the capture a command changed as unsaved. Views are not stored in files, and opening,
    /// saving and closing set the state themselves.
    fn touch(&mut self, inv: &Invocation) {
        if matches!(inv.command.as_str(), "view.set" | "file.open" | "file.save" | "capture.close") {
            return;
        }
        if let Some(c) =
            inv.input.get("capture").and_then(Value::as_str).and_then(|id| self.captures.get_mut(id))
        {
            c.unsaved = true;
        }
    }

    pub(crate) fn add_capture(
        &mut self,
        id: String,
        meta: CaptureMeta,
        store: CaptureStore,
        path: Option<PathBuf>,
        backed: bool,
    ) {
        let to = store.sample_count();
        // a ring capture opens on its kept part
        let store_first = store.first_sample();
        let unsaved = path.is_none();
        self.captures.insert(
            id.clone(),
            Capture {
                meta,
                store,
                path,
                backed_by_path: backed,
                decoders: BTreeMap::new(),
                analog: BTreeMap::new(),
                markers: BTreeMap::new(),
                view: crate::state::View { from: store_first, to, ..Default::default() },
                groups: BTreeMap::new(),
                hidden: Default::default(),
                // a capture from a device exists nowhere else; an opened file is on disk
                unsaved,
            },
        );
        self.active = Some(id);
    }

    /// Runs a command for `actor`: checks it exists, runs it, records it in the history (unless
    /// it only reads), and tells every subscriber.
    pub fn execute(&mut self, actor: &Actor, inv: &Invocation) -> Result<Value, CommandError> {
        self.poll();
        let s = spec(&inv.command).ok_or_else(|| {
            err(
                ErrorCode::NotFound,
                format!(
                    "There is no command \"{}\". The list is the resource logica://commands.",
                    inv.command
                ),
            )
        })?;
        match inv.command.as_str() {
            "history.undo" => return self.undo(actor, &inv.input),
            "history.redo" => return self.redo(actor, &inv.input),
            _ => {}
        }
        if self.agents_paused && matches!(actor, Actor::Agent(_)) && s.safety != crate::contract::Safety::Read
        {
            return Err(err(
                ErrorCode::NotAllowed,
                format!(
                    "The person has stopped agent actions in the window, so {} is not run. Ask them to resume agent actions.",
                    inv.command
                ),
            ));
        }
        let ctx = Ctx { actor: actor.clone(), replay: false };
        // a command that fails takes no lease: the device commands take it before they check
        // the rest
        let leases = self.leases.clone();
        let done = match crate::cmd::dispatch(self, &ctx, &inv.command, inv.input.clone()) {
            Ok(done) => done,
            Err(x) => {
                self.restore_leases(leases);
                return Err(x);
            }
        };
        if done.record {
            self.touch(inv);
        }
        if s.undo != Undo::Query && done.record {
            // a new action by an actor discards that actor's redo entries
            for e in self.history.iter_mut().filter(|e| e.actor == *actor && e.undone) {
                e.discarded = true;
            }
            if inv.command == "capture.close"
                && let Some(closed) = inv.input.get("capture").and_then(Value::as_str)
            {
                self.forget_capture(closed);
            }
            let history = &self.history;
            self.undone_order
                .retain(|id| history.binary_search_by_key(id, |e| e.id).is_ok_and(|k| !history[k].discarded));
            let id = self.history.last().map_or(1, |e| e.id + 1);
            let never_because = match s.undo {
                Undo::Never { reason } => Some(reason.to_string()),
                _ if done.inverse.is_none() => {
                    Some(done.never_because.clone().unwrap_or_else(|| "This change cannot be undone.".into()))
                }
                _ => None,
            };
            let entry = HistoryEntry {
                id,
                actor: actor.clone(),
                done: Invocation {
                    command: inv.command.clone(),
                    input: done.canonical.clone().unwrap_or_else(|| inv.input.clone()),
                },
                inverse: done.inverse.clone(),
                never_because,
                undone: false,
                discarded: false,
                summary: done.summary.clone(),
            };
            self.history.push(entry);
            // the oldest entries go: a session that runs for days must not keep every command
            // it ever ran (and every command scans the list for the actor's redo entries)
            if self.history.len() > HISTORY_LIMIT {
                self.history.drain(..self.history.len() - HISTORY_LIMIT);
            }
            self.emit(Event::CommandExecuted {
                entry: Some(id),
                actor: actor.clone(),
                command: inv.command.clone(),
                summary: done.summary.clone(),
            });
            self.changed();
        } else if s.undo != Undo::Query {
            // not recorded, but the session changed (the person's own view changes)
            self.changed();
        }
        Ok(done.output)
    }

    /// A capture was closed: what was done to it can no longer be undone or redone, so undo
    /// goes on to the entries before them instead of stopping at one that fails.
    fn forget_capture(&mut self, capture: &str) {
        let on = |i: &Invocation| {
            i.input.get("capture").and_then(Value::as_str) == Some(capture)
                || (i.command == "file.open" && i.input.get("id").and_then(Value::as_str) == Some(capture))
        };
        for e in &mut self.history {
            if e.inverse.is_some() && (on(&e.done) || e.inverse.as_ref().is_some_and(on)) {
                e.inverse = None;
                e.never_because = Some(format!("Its capture {capture} was closed."));
                e.discarded |= e.undone;
            }
        }
    }

    /// Puts the leases back as they were, telling subscribers about each that changed.
    fn restore_leases(&mut self, leases: BTreeMap<String, Actor>) {
        let devices: std::collections::BTreeSet<String> =
            self.leases.keys().chain(leases.keys()).cloned().collect();
        for d in devices {
            if self.leases.get(&d) != leases.get(&d) {
                self.emit(Event::LeaseChanged { device: d.clone(), holder: leases.get(&d).cloned() });
            }
        }
        self.leases = leases;
    }

    fn entry_arg(input: &Value) -> Result<Option<u64>, CommandError> {
        match input.get("entry") {
            None | Some(Value::Null) => Ok(None),
            Some(v) => v.as_u64().map(Some).ok_or_else(|| {
                err(
                    ErrorCode::InvalidInput,
                    "The entry must be a history entry id, a whole number from the history.",
                )
            }),
        }
    }

    fn undo(&mut self, actor: &Actor, input: &Value) -> Result<Value, CommandError> {
        let pick = Self::entry_arg(input)?;
        let idx = match pick {
            Some(id) => self.history.iter().position(|e| e.id == id).ok_or_else(|| {
                err(
                    ErrorCode::NotFound,
                    format!("There is no history entry {id}. history.list shows the recent ones."),
                )
            })?,
            None => self
                .history
                .iter()
                .rposition(|e| e.actor == *actor && !e.undone && e.inverse.is_some())
                .ok_or_else(|| err(ErrorCode::NotFound, "There is nothing of yours left to undo."))?,
        };
        let e = self.history[idx].clone();
        if e.undone {
            return Err(err(ErrorCode::InvalidInput, format!("Entry {} is already undone.", e.id)));
        }
        let Some(inv) = &e.inverse else {
            return Err(err(
                ErrorCode::NotUndoable,
                format!(
                    "\"{}\" cannot be undone: {}",
                    e.summary,
                    e.never_because.clone().unwrap_or_default()
                ),
            ));
        };
        let ctx = Ctx { actor: actor.clone(), replay: true };
        crate::cmd::dispatch(self, &ctx, &inv.command, inv.input.clone())?;
        self.touch(inv);
        self.history[idx].undone = true;
        self.undone_order.push(self.history[idx].id);
        let entry = self.history[idx].clone();
        self.emit(Event::CommandExecuted {
            entry: Some(entry.id),
            actor: actor.clone(),
            command: "history.undo".into(),
            summary: format!("undid: {}", entry.summary),
        });
        self.changed();
        Ok(serde_json::json!({ "entry": entry }))
    }

    fn redo(&mut self, actor: &Actor, input: &Value) -> Result<Value, CommandError> {
        let pick = Self::entry_arg(input)?;
        let idx = match pick {
            Some(id) => self.history.iter().position(|e| e.id == id).ok_or_else(|| {
                err(
                    ErrorCode::NotFound,
                    format!("There is no history entry {id}. history.list shows the recent ones."),
                )
            })?,
            // the actor's most recently undone entry: after several undos, redo goes forward
            // again in order
            None => self
                .undone_order
                .iter()
                .rev()
                .find_map(|id| {
                    self.history
                        .iter()
                        .position(|e| e.id == *id && e.actor == *actor && e.undone && !e.discarded)
                })
                .ok_or_else(|| err(ErrorCode::NotFound, "There is nothing of yours to redo."))?,
        };
        let e = self.history[idx].clone();
        if !e.undone {
            return Err(err(
                ErrorCode::InvalidInput,
                format!("Entry {} is not undone, so there is nothing to redo.", e.id),
            ));
        }
        if e.discarded {
            return Err(err(
                ErrorCode::NotUndoable,
                format!("Entry {} can no longer be redone: newer actions replaced it.", e.id),
            ));
        }
        let ctx = Ctx { actor: actor.clone(), replay: true };
        crate::cmd::dispatch(self, &ctx, &e.done.command, e.done.input.clone())?;
        self.touch(&e.done);
        self.history[idx].undone = false;
        let id = self.history[idx].id;
        self.undone_order.retain(|x| *x != id);
        let entry = self.history[idx].clone();
        self.emit(Event::CommandExecuted {
            entry: Some(entry.id),
            actor: actor.clone(),
            command: "history.redo".into(),
            summary: format!("redid: {}", entry.summary),
        });
        self.changed();
        Ok(serde_json::json!({ "entry": entry }))
    }

    /// Takes in what running captures delivered and collects finished ones; called before every
    /// command and, while capturing, regularly by the host.
    pub fn poll(&mut self) {
        let mut i = 0;
        while i < self.running.len() {
            let mut r = self.running.remove(i);
            self.pump(&mut r, Some(Instant::now() + POLL_BUDGET));
            if r.handle.is_finished() {
                self.finish_running(r);
            } else {
                self.running.insert(i, r);
                i += 1;
            }
        }
        if !self.running.is_empty() {
            self.guard();
        }
    }

    /// The capture guard (ADR 0018): compares the memory capture data takes and the free space
    /// on the working folder's disk with the limits, at most every `guard.every`; warns once per
    /// running capture and limit, and stops a capture past an end limit. It ends as a stopped
    /// capture does, with the limit in `limit` ([`Engine::end_live`]).
    fn guard(&mut self) {
        let now = Instant::now();
        let g = self.cfg.guard.clone();
        if !self.watch.due(now, g.every) {
            return;
        }
        let used: u64 = self.captures.values().map(crate::guard::accounted_bytes).sum();
        let left = self.watch.record(LimitResource::Memory, now, used, g.memory_end);
        let mut readings = vec![(LimitResource::Memory, used, g.memory_warn, g.memory_end, left)];
        if let Some(free) = self.cfg.data_dir.as_deref().and_then(|d| (g.free_space)(d).ok()) {
            let left = self.watch.record(LimitResource::Disk, now, free, g.disk_end);
            readings.push((LimitResource::Disk, free, g.disk_warn, g.disk_end, left));
        }
        let mut events = Vec::new();
        for r in self.running.iter_mut().filter(|r| r.begun && r.limit.is_none()) {
            let Some(c) = self.captures.get_mut(&r.capture) else { continue };
            for &(resource, amount, warn, end, left) in &readings {
                let Some(stage) = crate::guard::stage(resource, amount, warn, end) else { continue };
                if stage == Stage::Warning && r.warned.contains(&resource) {
                    continue;
                }
                let ran = c.seconds(c.store.sample_count());
                let message = crate::guard::message(resource, stage, amount, end, left, ran);
                let stage = if stage == Stage::Ended {
                    r.limit = Some(LimitReached { resource, message: message.clone() });
                    r.stop.stop();
                    LimitStage::Ended
                } else {
                    r.warned.push(resource);
                    c.meta.notes.push(Note { level: NoteLevel::Warning, message: message.clone() });
                    LimitStage::Warning
                };
                events.push(Event::CaptureLimit {
                    capture: r.capture.clone(),
                    resource,
                    stage,
                    amount,
                    threshold: end,
                    seconds_left: left.filter(|_| stage == LimitStage::Warning),
                    message,
                });
                if stage == LimitStage::Ended {
                    break;
                }
            }
        }
        if !events.is_empty() {
            for e in events {
                self.emit(e);
            }
            self.changed();
        }
    }

    /// Whether a capture is running (the host polls more often then).
    pub fn is_capturing(&self) -> bool {
        !self.running.is_empty()
    }

    /// Applies the deliveries waiting on `r`'s feed, until `until` if given, then brings its live
    /// decoders up to date and reports progress.
    fn pump(&mut self, r: &mut Running, until: Option<Instant>) {
        let mut any = false;
        while until.is_none_or(|t| Instant::now() < t) {
            let Ok(d) = r.feed.try_recv() else { break };
            self.deliver(r, d);
            any = true;
        }
        if any {
            self.live_update(r);
        }
    }

    fn deliver(&mut self, r: &mut Running, d: Delivery) {
        match d {
            Delivery::Begin { channels, initial, sample_rate_hz } => {
                self.live_begin(r, channels, &initial, sample_rate_hz)
            }
            Delivery::Note(n) => {
                if let Some(c) = self.captures.get_mut(&r.capture) {
                    c.meta.notes.push(n);
                }
            }
            Delivery::Trigger(at) => {
                if let Some(c) = self.captures.get_mut(&r.capture) {
                    c.meta.trigger = Some(at);
                }
            }
            data => {
                if r.failed.is_some() {
                    return;
                }
                let Some(c) = self.captures.get_mut(&r.capture) else {
                    r.failed = Some("The device sent data before it began the capture.".into());
                    r.stop.stop();
                    return;
                };
                if let Err(e) = data.apply(&mut c.store) {
                    r.failed = Some(match c.store.write_failure() {
                        // a full disk: nothing that arrived is lost (`CaptureStore::write_failure`)
                        Some(_) => format!(
                            "{e}. Everything until then is kept in memory and can be saved to another disk."
                        ),
                        None => e.to_string(),
                    });
                    r.stop.stop();
                }
            }
        }
    }

    /// The device began: the capture joins the session and becomes the active tab.
    fn live_begin(&mut self, r: &mut Running, channels: Vec<ChannelInfo>, initial: &[Level], rate: f64) {
        let Some(target) = r.target.take() else {
            r.failed = Some("The device began the capture twice.".into());
            r.stop.stop();
            return;
        };
        let store = match target.create(initial) {
            Ok(s) => s,
            Err(e) => {
                r.failed = Some(e.to_string());
                r.stop.stop();
                return;
            }
        };
        let meta = CaptureMeta {
            id: r.capture.clone(),
            title: r.title.clone(),
            source: r.source.clone(),
            sample_rate_hz: rate,
            trigger: None,
            channels,
            segments: whole(0),
            notes: Vec::new(),
            state: CaptureState::Capturing,
            failure: None,
            limit: None,
            artefact: None,
            saved_decoders: Vec::new(),
        };
        let mut meta = meta;
        if let Some(k) = &r.keep {
            meta.notes.push(Note { level: NoteLevel::Info, message: k.describe() });
        }
        self.add_capture(r.capture.clone(), meta, store, None, false);
        r.begun = true;
        self.changed();
    }

    /// A ring capture: drops the oldest chunks beyond what `r` keeps, with the decoded frames that
    /// began in them and analog points that came from them only. Called after the decoders took in
    /// everything.
    fn ring(&mut self, r: &Running) {
        let (Some(keep), Some(c)) = (&r.keep, self.captures.get_mut(&r.capture)) else { return };
        let count = c.store.sample_count();
        let mut from = keep.first_by_seconds(c.meta.sample_rate_hz, count);
        if let Some(mb) = keep.megabytes {
            from = from.max(c.store.keep_bytes_from(mb.saturating_mul(1_000_000)));
        }
        let before = c.store.first_sample();
        let first = c.store.drop_before(from);
        if first == before {
            return;
        }
        let mut shifted = Vec::new();
        for (id, d) in &mut c.decoders {
            shifted.push((id.clone(), d.drop_before(first)));
        }
        for (below, (frames, packets)) in shifted {
            for d in c.decoders.values_mut().filter(|d| d.config.input.as_deref() == Some(below.as_str())) {
                d.below_dropped(frames, packets);
            }
        }
        for a in c.analog.values_mut() {
            a.drop_before(first);
        }
    }

    /// Advances the live decoders of `r`'s capture and reports its progress.
    fn live_update(&mut self, r: &mut Running) {
        let Some(c) = self.captures.get_mut(&r.capture) else { return };
        let samples = c.store.sample_count();
        let mut updated = Vec::new();
        // a stacked decoder after the one it reads
        for id in crate::stack::order(&c.decoders) {
            let Some(mut d) = c.decoders.remove(&id) else { continue };
            let below = d.config.input.as_ref().and_then(|i| c.decoders.get(i)).map(|b| &b.result);
            if d.advance_live(&c.store, below) {
                updated.push(id.clone());
            }
            c.decoders.insert(id, d);
        }
        let mut analog: Vec<String> =
            c.analog.iter_mut().filter_map(|(id, a)| a.advance_live(&c.store).then(|| id.clone())).collect();
        // math channels follow their inputs
        if !analog.is_empty() {
            for id in crate::math::refresh(c) {
                if !analog.contains(&id) {
                    analog.push(id);
                }
            }
        }
        self.ring(r);
        if samples != r.reported {
            r.reported = samples;
            let fraction = (r.samples > 0).then(|| (samples as f64 / r.samples as f64).min(1.0));
            self.emit(Event::CaptureProgress { capture: r.capture.clone(), samples, fraction });
        }
        for decoder in updated {
            self.emit(Event::DecoderUpdated { capture: r.capture.clone(), decoder });
        }
        for analog in analog {
            self.emit(Event::AnalogUpdated { capture: r.capture.clone(), analog });
        }
    }

    /// Waits for a capture's device to finish, taking in everything it still delivers, and ends
    /// the capture: complete, or aborted with the reason, keeping what arrived.
    ///
    /// Returns the reason when the device never began, so no capture exists.
    pub(crate) fn finish_running(&mut self, mut r: Running) -> Option<String> {
        loop {
            self.pump(&mut r, None);
            match r.feed.recv_timeout(Duration::from_millis(5)) {
                Ok(d) => self.deliver(&mut r, d),
                // the device thread dropped its sink: it is done
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
                Err(mpsc::RecvTimeoutError::Timeout) => {}
            }
        }
        self.pump(&mut r, None);
        // a panic took the devices with it: their handles never come back
        let (devices, result) = r.handle.join().unwrap_or_else(|_| {
            let outputs = r.devices.iter().filter_map(|id| self.devices.get(id));
            let outputs = outputs.map(|d| d.outputs.len()).sum();
            (Vec::new(), Err(driver_lost(outputs)))
        });
        for id in &r.devices {
            if !devices.iter().any(|(d, _)| d == id)
                && let Some(d) = self.devices.remove(id)
            {
                self.lost.insert(id.clone(), driver_lost(d.outputs.len()));
            }
        }
        for (id, device) in devices {
            if let Some(d) = self.devices.get_mut(&id) {
                d.device = Some(device);
                // a capture that failed may have switched outputs off
                crate::cmd::devices::read_outputs(d);
            }
        }
        if !r.begun {
            let why =
                r.failed.clone().or(result.err()).unwrap_or_else(|| "The device delivered no data.".into());
            self.capture_failed(&r.capture, &why);
            self.changed();
            return Some(why);
        }
        match result {
            Ok(outcome) => {
                let failed = r.failed.clone();
                self.end_live(&r.capture, Some(outcome.samples), outcome.stopped, failed, r.limit.clone());
            }
            Err(e) => {
                self.end_live(&r.capture, None, true, Some(r.failed.clone().unwrap_or(e)), r.limit.clone())
            }
        }
        None
    }

    /// Ends a capture that began: the store is finished at its end, live decoders emit what is
    /// pending, and the state says whether it is complete. `limit`: the guard ended it.
    fn end_live(
        &mut self,
        capture: &str,
        samples: Option<Sample>,
        stopped: bool,
        failed: Option<String>,
        limit: Option<LimitReached>,
    ) {
        let Some(c) = self.captures.get_mut(capture) else {
            // closed while capturing
            self.emit(Event::CaptureDone {
                capture: capture.into(),
                samples: 0,
                stopped: true,
                failure: failed,
                limit,
            });
            self.changed();
            return;
        };
        let have = c.store.sample_count();
        let end = if failed.is_some() { have } else { samples.unwrap_or(have).max(have) };
        // a channel that ran ahead of the others when the capture failed is cut back to where
        // they all end, so the capture is finished, readable and saveable
        if let Err(e) = c.store.finish_cut(end) {
            c.meta.notes.push(Note {
                level: NoteLevel::Warning,
                message: format!("The capture could not be finished: {e}."),
            });
        }
        let first = c.store.first_sample();
        if first > 0 {
            let at = |s: Sample| logica_protocols::format::time(s as f64 / c.meta.sample_rate_hz);
            c.meta.notes.push(Note {
                level: NoteLevel::Info,
                message: format!(
                    "The first {first} samples ({}) were dropped to keep the newest part; what is kept \
                     begins at sample {first}.",
                    at(first)
                ),
            });
            if c.meta.trigger.is_some_and(|t| t < first) {
                c.meta.notes.push(Note {
                    level: NoteLevel::Warning,
                    message: "The trigger lies in the part that was dropped, so it is not shown.".into(),
                });
            }
        }
        if let Some(why) = &failed {
            c.meta.notes.push(Note {
                level: NoteLevel::Warning,
                message: format!(
                    "The capture failed after {end} samples: {why} What arrived until then is kept."
                ),
            });
        } else if let Some(l) = &limit {
            c.meta.notes.push(Note { level: NoteLevel::Warning, message: l.message.clone() });
        } else if stopped {
            c.meta.notes.push(Note {
                level: NoteLevel::Info,
                message: format!("The capture was stopped after {end} samples."),
            });
        }
        let stopped = stopped || failed.is_some() || limit.is_some();
        c.meta.state = if stopped { CaptureState::Aborted } else { CaptureState::Complete };
        c.meta.failure = failed.clone();
        c.meta.limit = limit.clone();
        c.meta.segments = whole(end);
        let (updated, analog) = if first > 0 {
            crate::cmd::decoders::decode_kept(self, capture)
        } else {
            let mut updated = Vec::new();
            for id in crate::stack::order(&c.decoders) {
                let Some(mut d) = c.decoders.remove(&id) else { continue };
                let below = d.config.input.as_ref().and_then(|i| c.decoders.get(i)).map(|b| &b.result);
                if d.finish_live(&c.store, end, below) {
                    updated.push(id.clone());
                }
                c.decoders.insert(id, d);
            }
            let mut analog: Vec<String> = c
                .analog
                .iter_mut()
                .filter_map(|(id, a)| a.finish_live(&c.store, end).then(|| id.clone()))
                .collect();
            for id in crate::math::refresh(c) {
                if !analog.contains(&id) {
                    analog.push(id);
                }
            }
            (updated, analog)
        };
        for decoder in updated {
            self.emit(Event::DecoderUpdated { capture: capture.into(), decoder });
        }
        for analog in analog {
            self.emit(Event::AnalogUpdated { capture: capture.into(), analog });
        }
        self.emit(Event::CaptureDone {
            capture: capture.into(),
            samples: end,
            stopped,
            failure: failed,
            limit,
        });
        self.changed();
    }

    /// Stops the capture running into `capture`, if one is, and ends it.
    pub(crate) fn stop_capture_of(&mut self, capture: &str) {
        if let Some(k) = self.running.iter().position(|r| r.capture == capture) {
            let r = self.running.remove(k);
            r.stop.stop();
            self.finish_running(r);
        }
    }

    fn capture_failed(&mut self, capture: &str, why: &str) {
        self.emit(Event::CommandExecuted {
            entry: None,
            actor: Actor::User,
            command: "capture.start".into(),
            summary: format!("the capture {capture} failed: {why}"),
        });
        self.emit(Event::CaptureDone {
            capture: capture.into(),
            samples: 0,
            stopped: true,
            failure: Some(why.into()),
            limit: None,
        });
    }

    /// The registry of built-in and custom protocols.
    pub fn registry(&self) -> &Registry {
        &self.registry
    }

    /// Releases every lease an actor holds (its client went away).
    pub fn release_actor(&mut self, actor: &Actor) {
        let held: Vec<String> =
            self.leases.iter().filter(|(_, a)| *a == actor).map(|(d, _)| d.clone()).collect();
        for d in held {
            self.leases.remove(&d);
            self.emit(Event::LeaseChanged { device: d, holder: None });
        }
        self.changed();
    }
}

#[cfg(test)]
mod usb_switch {
    use super::usb_enabled;

    #[test]
    fn only_a_zero_keeps_the_engine_from_looking_for_usb_analysers() {
        assert!(usb_enabled(None), "people get their analyser without setting anything");
        assert!(usb_enabled(Some("1")) && usb_enabled(Some("")) && usb_enabled(Some("yes")));
        assert!(!usb_enabled(Some("0")) && !usb_enabled(Some(" 0\n")), "tests set 0");
    }
}
