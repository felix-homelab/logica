//! The engine: one session with its captures, devices, leases and history. Every client (the
//! window, MCP, the CLI, tests) calls [`Engine::execute`] with an actor and an invocation; events go
//! to every subscriber.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use serde_json::Value;

use logica_core::Sample;
use logica_core::capture::{
    CaptureMeta, CaptureState, ChannelInfo, LimitReached, LimitResource, Note, NoteLevel, Source, whole,
};
use logica_core::store::{CHUNK_SAMPLES, CaptureStore, DEFAULT_CACHE_BUDGET};
use logica_device::{CaptureConfig, Device, Output, OutputQueue, RunOutcome, StopSignal, VirtualDriver};
use logica_protocols::Registry;
use logica_protocols::protocol::Protocol;

use crate::commands::spec;
use crate::contract::{Actor, CommandError, ErrorCode, Event, HistoryEntry, Invocation, LimitStage, Undo};
use crate::gaps::Gaps;
use crate::guard::{Allowance, GuardConfig, Meter, Stage, Watch};
use crate::intake::News;
use crate::state::Capture;

/// How long a poll takes in device data at least, if there is any. It takes in for as long again
/// as commands have run since ([`Away`]), so that what the device brings catches up.
pub(crate) const POLL_BUDGET: Duration = Duration::from_millis(25);

/// The longest a poll takes in device data, so that a device faster than this computer does not
/// keep commands waiting for good (the stop among them).
const POLL_MOST: Duration = Duration::from_secs(1);

/// How long commands have run that polls have not made up for: while one runs, nothing takes in
/// what the devices bring.
#[derive(Debug, Default)]
struct Away(Duration);

impl Away {
    fn ran(&mut self, command: Duration) {
        self.0 += command;
    }

    /// How long the next poll may take in data.
    fn budget(&self) -> Duration {
        (POLL_BUDGET + self.0).min(POLL_MOST)
    }

    /// A poll took `spent` of its `budget`. With time left, nothing was waiting any more.
    fn polled(&mut self, spent: Duration, budget: Duration) {
        self.0 = if spent < budget { Duration::ZERO } else { self.0.saturating_sub(spent) };
    }
}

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
    /// Whether a running capture's data is taken in on a thread of its own (ADR 0024). `false`:
    /// between commands, as up to Logica 0.2. The default is yes unless `LOGICA_INTAKE` is `poll`,
    /// which stays for one release in case the thread causes trouble.
    pub intake_thread: bool,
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
            intake_thread: std::env::var("LOGICA_INTAKE").map_or(true, |v| v.trim() != "poll"),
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
    /// The last configuration it took, without a trigger that Logica looks for. Each start gives it
    /// to the device again.
    pub config: Option<CaptureConfig>,
    /// The outputs as last set (all off when connected; the driver switches them off).
    pub outputs: Vec<Output>,
    /// Where output settings go while a capture holds the device.
    pub output_queue: Option<OutputQueue>,
    /// The inputs the analyser holds HIGH (`cmd::held`); `None` when the device cannot tell.
    pub held: Option<Vec<u32>>,
    /// The trigger that Logica looks for in the next capture (#508).
    pub(crate) wanted: Option<crate::search::Wanted>,
}

impl OpenDevice {
    /// The channels it captures, in the order of the capture's.
    pub(crate) fn channels(&self) -> &[u32] {
        self.config.as_ref().map_or(&[], |c| &c.channels)
    }
}

/// How long the end of a capture waits for its decoders. Those that need longer go on with every
/// poll, while the capture is there already.
pub(crate) const END_WAIT: Duration = Duration::from_millis(100);

/// How much to take in at once after `slice` took `took`, so that a part takes about a poll.
pub(crate) fn next_slice(slice: Sample, took: Duration) -> Sample {
    if took < POLL_BUDGET / 4 {
        slice.saturating_mul(2)
    } else if took > POLL_BUDGET {
        (slice / 2).max(1)
    } else {
        slice
    }
}

/// What the decoders of an ended capture have yet to read.
struct Rest {
    capture: String,
    /// How much they take in at once ([`DECODE_SLICE`]).
    slice: Sample,
}

/// How much of a running capture its decoders take in at once, to begin with: 4 M samples. It
/// follows how long that takes.
pub(crate) const DECODE_SLICE: Sample = 1 << 22;

/// Devices that capture on a worker thread. Their data goes to `intake`, which fills one capture with it.
pub struct Running {
    /// The devices it captures from: one, or several into one capture ([`crate::group`]).
    pub devices: Vec<String>,
    pub stop: StopSignal,
    pub handle: JoinHandle<HandedBack>,
    pub(crate) intake: crate::intake::Handle,
    /// Whether the intake is done, and with it the device.
    pub ended: bool,
    pub capture: Filling,
    /// Counts the run in [`Engine::underway`] until this is dropped, which keeps the computer awake.
    pub(crate) _underway: crate::end::Counted,
}

/// The capture that a run fills. It joins the session when the device begins, in the state
/// `capturing`, with a view of its store.
pub struct Filling {
    pub id: String,
    pub title: String,
    pub source: Source,
    /// Samples asked for, for the progress fraction.
    pub samples: Sample,
    /// Whether the device began, so the capture is in the session.
    pub begun: bool,
    /// Whether the capture has its store back: it is done, though the device may not be yet.
    pub stored: bool,
    /// How many samples its decoders take in next, those that are behind.
    pub slice: Sample,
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
    /// The trigger its intake looks for, which then says what is kept.
    pub(crate) wanted: Option<crate::search::Wanted>,
    /// The view the capture was given when it began, or by an undo back to it, as `(from, to)`.
    /// If it still has it when it ends, nobody has set one, and it then shows all that is kept.
    pub(crate) opened: Option<(Sample, Sample)>,
}

/// The devices back, by id, and how the capture went.
pub type RunResult = (Vec<(String, Box<dyn Device>)>, Result<RunOutcome, String>);
/// What a capture's thread ends with: the devices it has set aside for the engine to take back,
/// by id, and how the capture went.
pub type HandedBack = (Vec<String>, Result<RunOutcome, String>);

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
    /// Captures that ended before their decoders had read them; every poll goes on with them.
    rests: Vec<Rest>,
    away: Away,
    /// Devices disconnected because they were unplugged or their driver panicked, with why; until
    /// connected again.
    pub(crate) lost: BTreeMap<String, String>,
    /// The person's "stop agent actions" switch (`docs/development/ui.md`): agents' capture and output commands
    /// are refused while it is on.
    pub(crate) agents_paused: bool,
    /// Every device the drivers offer: driver index, info, capabilities (filled on first use).
    pub(crate) catalogue: Vec<(usize, logica_device::DeviceInfo, logica_device::Capabilities)>,
    subscribers: Vec<mpsc::Sender<Event>>,
    /// What the capture guard saw last.
    watch: Watch,
    /// What it counted, for the intakes.
    pub(crate) meter: Arc<Meter>,
    revision: u64,
    next_id: u64,
    /// Set once the program quits ([`Engine::shut_down`]).
    pub(crate) ending: crate::end::Ending,
    pub(crate) underway: crate::end::Underway,
    /// Captures to keep because it quits.
    pub(crate) quit_ended: Vec<String>,
    /// The ring captures, whose working file is several files.
    pub(crate) rings: BTreeSet<String>,
    /// The captures whose working file this engine made and removes when they close.
    pub(crate) working: BTreeSet<String>,
}

/// What begins the technical part of why a capture failed, which comes last, for reports.
const DETAIL: &str = " Detail: ";

/// `why` a capture ended after its device was unplugged, with what the driver said as the detail.
fn unplugged_during(why: &str) -> String {
    let detail = why.split_once(DETAIL).map_or(why, |(_, detail)| detail).trim_end().trim_end_matches('.');
    // in the middle of a line now, so an article loses its capital
    let lower = detail.starts_with("The ") || detail.starts_with("A ");
    let (first, rest) = detail.split_at(usize::from(lower));
    format!("The analyser was unplugged.{DETAIL}{}{rest}.", first.to_ascii_lowercase())
}

/// Why a capture failed, as the person reads it: `why`, then that the data is kept when some is
/// (`kept`), then the detail.
fn failure_said(why: &str, kept: bool) -> String {
    let (said, detail) = match why.find(DETAIL) {
        Some(at) => why.split_at(at),
        None => (why, ""),
    };
    let mut said = said.trim().to_string();
    if !said.ends_with(['.', '!', '?']) {
        said.push('.');
    }
    if kept {
        said.push_str(" What was captured until then is kept.");
    }
    said + detail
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
        if let Some(dir) = &cfg.data_dir {
            crate::cmd::files::clear_unfinished(&dir.join("kept"));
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
            rests: Vec::new(),
            away: Away::default(),
            lost: BTreeMap::new(),
            agents_paused: false,
            catalogue: Vec::new(),
            subscribers: Vec::new(),
            watch: Watch::default(),
            meter: Arc::default(),
            revision: 0,
            next_id: 1,
            ending: Default::default(),
            underway: Default::default(),
            quit_ended: Vec::new(),
            rings: BTreeSet::new(),
            working: BTreeSet::new(),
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
        if self.running.iter().any(|r| r.capture.id == id && !r.capture.begun) {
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

    /// The view of a running capture that nobody has set (see [`Filling::opened`]).
    pub(crate) fn opened_view(&self, capture: &str) -> Option<(Sample, Sample)> {
        self.running.iter().find(|r| r.capture.id == capture)?.capture.opened
    }

    /// Makes `range` that view, if the capture is running.
    pub(crate) fn set_opened_view(&mut self, capture: &str, range: (Sample, Sample)) {
        if let Some(r) = self.running.iter_mut().find(|r| r.capture.id == capture) {
            r.capture.opened = Some(range);
        }
    }

    /// What decodes of `c` may take of the memory for everything decoded.
    pub(crate) fn allowance(&self, c: &Capture) -> Allowance {
        Allowance {
            limit: self.cfg.guard.decoded_end,
            taken: self.captures.values().map(crate::guard::decoded_bytes).sum(),
            sample_rate_hz: c.meta.sample_rate_hz,
        }
    }

    /// Computes the math channels of a capture again; returns their ids.
    pub(crate) fn refresh_math(&mut self, capture: &str) -> Vec<String> {
        let Some(mut allowance) = self.captures.get(capture).map(|c| self.allowance(c)) else {
            return Vec::new();
        };
        self.captures.get_mut(capture).map(|c| crate::math::refresh(c, &mut allowance)).unwrap_or_default()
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
                whole_packets: None,
                gaps: Default::default(),
                trigger_lost: None,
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
        let began = Instant::now();
        let result = self.perform(actor, inv);
        self.away.ran(began.elapsed());
        result
    }

    fn perform(&mut self, actor: &Actor, inv: &Invocation) -> Result<Value, CommandError> {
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
    /// command and, while capturing, regularly by the host. It gets as much time as the commands
    /// before it took, so that it catches up after them (issue #396).
    pub fn poll(&mut self) {
        let began = Instant::now();
        let budget = self.away.budget();
        let mut i = 0;
        while i < self.running.len() {
            let mut r = self.running.remove(i);
            let left = budget.saturating_sub(began.elapsed()).max(POLL_BUDGET);
            r.intake.work(left);
            self.pump(&mut r, Duration::ZERO);
            if r.ended && r.handle.is_finished() {
                self.finish_running(r, Duration::ZERO);
            } else {
                self.running.insert(i, r);
                i += 1;
            }
        }
        self.away.polled(began.elapsed(), budget);
        self.decode_rest(POLL_BUDGET.saturating_sub(began.elapsed()));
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
        let running = self.running.iter().filter_map(|r| self.captures.get(&r.capture.id));
        let stores: u64 = running.map(|c| crate::guard::store_bytes(&c.store)).sum();
        self.meter.looked(now, used.saturating_sub(stores));
        let left = self.watch.record(LimitResource::Memory, now, used, g.memory_end);
        let mut readings = vec![(LimitResource::Memory, used, g.memory_warn, g.memory_end, left)];
        if let Some(free) = self.cfg.data_dir.as_deref().and_then(|d| (g.free_space)(d).ok()) {
            let left = self.watch.record(LimitResource::Disk, now, free, g.disk_end);
            readings.push((LimitResource::Disk, free, g.disk_warn, g.disk_end, left));
        }
        let mut events = Vec::new();
        for r in self.running.iter_mut().filter(|r| r.capture.begun && r.capture.limit.is_none()) {
            let Some(c) = self.captures.get_mut(&r.capture.id) else { continue };
            for &(resource, amount, warn, end, left) in &readings {
                let Some(stage) = crate::guard::stage(resource, amount, warn, end) else { continue };
                if stage == Stage::Warning && r.capture.warned.contains(&resource) {
                    continue;
                }
                let ran = c.seconds(c.store.sample_count());
                let message = crate::guard::message(resource, stage, amount, end, left, ran);
                let stage = if stage == Stage::Ended {
                    r.capture.limit = Some(LimitReached { resource, message: message.clone() });
                    r.stop.stop();
                    LimitStage::Ended
                } else {
                    r.capture.warned.push(resource);
                    c.meta.notes.push(Note { level: NoteLevel::Warning, message: message.clone() });
                    LimitStage::Warning
                };
                events.push(Event::CaptureLimit {
                    capture: r.capture.id.clone(),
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

    /// What the device said it lost of `capture` so far, also while it runs. Not every device can
    /// tell, and a file does not hold it: a capture opened from one has none here, only its notes.
    pub fn gaps(&self, capture: &str) -> Option<&Gaps> {
        self.captures.get(capture).map(|c| &c.gaps)
    }

    /// Whether a capture is running.
    pub fn is_capturing(&self) -> bool {
        !self.running.is_empty()
    }

    /// Whether polls have something to do: a capture runs, or decoders still read one that ended.
    /// The host polls more often then.
    pub fn is_busy(&self) -> bool {
        self.is_capturing() || !self.rests.is_empty()
    }

    /// Brings `r`'s capture up to what its intake has: the news, waiting up to `wait` for some,
    /// then the newest view, the live decoders and the progress.
    pub(crate) fn pump(&mut self, r: &mut Running, wait: Duration) {
        let mut wait = wait;
        while !r.ended
            && let Some(n) = r.intake.next(wait)
        {
            self.told(r, n);
            wait = Duration::ZERO;
        }
        let Some(c) = self.captures.get_mut(&r.capture.id) else { return };
        if !r.ended
            && let Some(view) = r.intake.view()
        {
            c.show(view);
        }
        if c.store.sample_count() > r.capture.reported || c.decoded_to() < c.store.sample_count() {
            self.live_update(r);
        }
    }

    fn told(&mut self, r: &mut Running, n: News) {
        let c = self.captures.get_mut(&r.capture.id);
        match (n, c) {
            (News::Begin { channels, view, sample_rate_hz }, _) => {
                self.live_begin(r, channels, *view, sample_rate_hz)
            }
            (News::Note(n), Some(c)) => c.meta.notes.push(n),
            (News::Trigger(fired), Some(c)) => {
                (c.meta.trigger, c.trigger_lost) = (Some(fired.at), fired.lost)
            }
            (News::Gap { at, samples }, Some(c)) => c.gaps.add(at, samples),
            (News::Note(_) | News::Trigger(_) | News::Gap { .. }, None) => {}
            (News::Failed(why), _) => r.capture.failed = Some(why),
            (News::Limit { reached, amount, threshold }, _) if r.capture.limit.is_none() => {
                r.capture.limit = Some(reached.clone());
                self.emit(Event::CaptureLimit {
                    capture: r.capture.id.clone(),
                    resource: reached.resource,
                    stage: LimitStage::Ended,
                    amount,
                    threshold,
                    seconds_left: None,
                    message: reached.message,
                });
                self.changed();
            }
            (News::Limit { .. }, _) => {}
            (News::Captured { mut store, cut }, c) => {
                r.capture.stored = true;
                if let Some(c) = c {
                    // before a decoder reads on
                    if let Some(end) = cut {
                        if let Err(e) = store.finish_cut(end) {
                            let message = format!("The capture is longer than asked for: {e}");
                            c.meta.notes.push(Note { level: NoteLevel::Warning, message });
                        } else {
                            c.gaps.end_at(end);
                        }
                    }
                    c.show(*store);
                }
            }
            (News::End, _) => r.ended = true,
            // the capture was done before
            (News::Lost, _) if r.capture.stored => r.ended = true,
            (News::Lost, c) => {
                r.ended = true;
                r.stop.stop();
                r.capture.failed.get_or_insert_with(|| {
                    "Logica had an error of its own while it took in the data, and what came in the last \
                     second before it can be missing. Please report it."
                        .into()
                });
                if let Some(c) = c {
                    if let Some(view) = r.intake.view() {
                        c.show(view);
                    }
                    c.store = c.store.reader().take_over();
                }
            }
        }
    }

    /// The device began: the capture joins the session and becomes the active tab.
    fn live_begin(&mut self, r: &mut Running, channels: Vec<ChannelInfo>, store: CaptureStore, rate: f64) {
        let meta = CaptureMeta {
            id: r.capture.id.clone(),
            title: r.capture.title.clone(),
            source: r.capture.source.clone(),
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
        if let Some(k) = &r.capture.keep {
            meta.notes.push(Note { level: NoteLevel::Info, message: k.describe() });
        }
        self.add_capture(r.capture.id.clone(), meta, store, None, false);
        r.capture.opened = self.captures.get(&r.capture.id).map(|c| (c.view.from, c.view.to));
        if (r.capture.keep.is_some() || r.capture.wanted.is_some())
            && let Ok(c) = self.capture_mut(&r.capture.id)
        {
            let on = r.capture.keep.as_ref().and_then(|k| k.whole_packets).unwrap_or(false);
            c.whole_packets = Some(crate::starts::WholePackets { on, starts: Vec::new() });
        }
        r.capture.begun = true;
        self.changed();
    }

    /// A ring capture, or one whose trigger Logica looks for: drops the oldest chunks beyond what `r`
    /// keeps, with the decoded frames that began in them and analog points that came from them only.
    /// Called after the decoders took in everything.
    ///
    /// Decoders slower than the capture hold back what they have yet to read, up to as much again as
    /// is kept. Further behind they stop, so that the capture stays within bounds; the part kept is
    /// decoded anew when it ends. Once it `ended` nothing is held back.
    ///
    /// While a trigger is looked for, only its intake knows what is still needed, as the trigger can
    /// have fired in samples that this side has not seen.
    fn ring(&mut self, r: &Running, ended: bool) {
        let Some(c) = self.captures.get_mut(&r.capture.id) else { return };
        let count = c.store.sample_count();
        // at least what decoders may be behind by
        let mut spare = 0;
        let from = if r.capture.wanted.is_some() {
            // next to nothing may be asked for, but whole chunks are dropped
            spare = CHUNK_SAMPLES;
            r.intake.free_to().min(count)
        } else if let Some(keep) = &r.capture.keep {
            let from = keep.first_by_seconds(c.meta.sample_rate_hz, count);
            let bytes = keep.megabytes.map(|mb| c.store.keep_bytes_from(mb.saturating_mul(1_000_000)));
            from.max(bytes.unwrap_or(0))
        } else {
            return;
        };
        let before = c.store.first_sample();
        let mut stopped = Vec::new();
        let least = if ended { 0 } else { from.saturating_sub((count - from).max(spare)) };
        if c.decoded_to() < least {
            let rate = c.meta.sample_rate_hz;
            let note = |at: Sample| {
                format!(
                    "Stopped at {}: the capture is faster than its decoders, and it keeps only its newest \
                     part. What it kept is decoded when it ends.",
                    logica_protocols::format::time(at as f64 / rate)
                )
            };
            // where each one stopped; a stacked decoder stops with the one it reads
            let mut at: BTreeMap<String, Sample> = BTreeMap::new();
            for id in crate::stack::order(&c.decoders) {
                let Some(d) = c.decoders.get_mut(&id).filter(|d| d.live.is_some()) else { continue };
                let below = d.config.input.as_ref().and_then(|i| at.get(i)).copied();
                if let Some(p) = d.position().filter(|&p| p < least).or(below) {
                    d.live = None;
                    d.result.notes.push(note(p));
                    stopped
                        .push(Event::DecoderUpdated { capture: r.capture.id.clone(), decoder: id.clone() });
                    at.insert(id, p);
                }
            }
            for (id, a) in &mut c.analog {
                if let Some(p) = a.position().filter(|&p| p < least) {
                    a.live = None;
                    a.result.notes.push(note(p));
                    stopped.push(Event::AnalogUpdated { capture: r.capture.id.clone(), analog: id.clone() });
                }
            }
        }
        // from the engine's view first, then from the store; never what a decoder has yet to read
        let first = c.store.drop_before(if ended { from } else { from.min(c.decoded_to()) });
        if first == before {
            stopped.into_iter().for_each(|e| self.emit(e));
            return;
        }
        r.intake.keep_from(first);
        c.gaps.drop_before(first);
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
        stopped.into_iter().for_each(|e| self.emit(e));
    }

    /// Advances the live decoders of `r`'s capture and reports its progress.
    fn live_update(&mut self, r: &mut Running) {
        let Some(c) = self.captures.get(&r.capture.id) else { return };
        let samples = c.store.sample_count();
        let (updated, analog) = self.catch_up(&r.capture.id, &mut r.capture.slice, POLL_BUDGET);
        self.ring(r, false);
        if samples != r.capture.reported {
            r.capture.reported = samples;
            let fraction =
                (r.capture.samples > 0).then(|| (samples as f64 / r.capture.samples as f64).min(1.0));
            self.emit(Event::CaptureProgress { capture: r.capture.id.clone(), samples, fraction });
        }
        self.decoded_more(&r.capture.id, updated, analog);
    }

    /// Lets the decoders and channels that follow `capture` read on, for `budget` or one part more.
    /// Those slower than the capture, and those added later, are behind it: each takes in a part at
    /// a time from where it is, so that commands get their turn. Returns those that changed.
    fn catch_up(
        &mut self,
        capture: &str,
        slice: &mut Sample,
        budget: Duration,
    ) -> (BTreeSet<String>, BTreeSet<String>) {
        let (mut updated, mut analog) = (BTreeSet::new(), BTreeSet::new());
        let allowance = self.captures.get(capture).map(|c| self.allowance(c));
        let (Some(c), Some(mut allowance)) = (self.captures.get_mut(capture), allowance) else {
            return (updated, analog);
        };
        let samples = c.store.sample_count();
        let began = Instant::now();
        while c.decoded_to() < samples {
            let part = Instant::now();
            let mut whole = true;
            let mut upto = |store: &CaptureStore, at: Option<Sample>| {
                let to = at.map_or(samples, |p| p.saturating_add(*slice).min(samples));
                whole &= to == samples;
                store.reader_to(to)
            };
            // a stacked decoder after the one it reads
            for id in crate::stack::order(&c.decoders) {
                let Some(mut d) = c.decoders.remove(&id) else { continue };
                if d.live.is_some() {
                    let store = upto(&c.store, d.position());
                    let below = d.config.input.as_ref().and_then(|i| c.decoders.get(i)).map(|b| &b.result);
                    if d.advance_live(&store, below, &mut allowance) {
                        updated.insert(id.clone());
                    }
                }
                c.decoders.insert(id, d);
            }
            for (id, a) in c.analog.iter_mut().filter(|(_, a)| a.live.is_some()) {
                let store = upto(&c.store, a.position());
                if a.advance_live(&store, &mut allowance) {
                    analog.insert(id.clone());
                }
            }
            // a part that was all there is says nothing about how long a slice takes
            let next = next_slice(*slice, part.elapsed());
            *slice = if whole { next.min(*slice) } else { next };
            if began.elapsed() >= budget {
                break;
            }
        }
        // math channels follow their inputs
        if !analog.is_empty() {
            analog.extend(crate::math::refresh(c, &mut allowance));
        }
        (updated, analog)
    }

    fn decoded_more(&mut self, capture: &str, updated: BTreeSet<String>, analog: BTreeSet<String>) {
        for decoder in updated {
            self.emit(Event::DecoderUpdated { capture: capture.into(), decoder });
        }
        for analog in analog {
            self.emit(Event::AnalogUpdated { capture: capture.into(), analog });
        }
    }

    /// Goes on decoding the capture that ended last, for about `budget`. At its end the decoders emit
    /// what is pending and stop following.
    fn decode_rest(&mut self, budget: Duration) {
        self.rests.retain(|r| self.captures.contains_key(&r.capture));
        let Some(mut r) = self.rests.pop() else { return };
        let (mut updated, mut analog) = self.catch_up(&r.capture, &mut r.slice, budget);
        let allowance = self.captures.get(&r.capture).map(|c| self.allowance(c));
        let (Some(c), Some(mut allowance)) = (self.captures.get_mut(&r.capture), allowance) else { return };
        let end = c.store.sample_count();
        if c.decoded_to() < end {
            self.decoded_more(&r.capture, updated, analog);
            self.rests.push(r);
            return;
        }
        for id in crate::stack::order(&c.decoders) {
            let Some(mut d) = c.decoders.remove(&id) else { continue };
            let below = d.config.input.as_ref().and_then(|i| c.decoders.get(i)).map(|b| &b.result);
            if d.finish_live(&c.store, end, below, &mut allowance) {
                updated.insert(id.clone());
            }
            c.decoders.insert(id, d);
        }
        for (id, a) in &mut c.analog {
            if a.finish_live(&c.store, end, &mut allowance) {
                analog.insert(id.clone());
            }
        }
        analog.extend(crate::math::refresh(c, &mut allowance));
        self.decoded_more(&r.capture, updated, analog);
        self.changed();
    }

    /// Waits for a capture's device to finish, taking in everything it still delivers, and ends
    /// the capture: complete, or aborted with the reason, keeping what arrived.
    ///
    /// Its decoders get about `wait` to read what they have not yet, and go on with every poll after
    /// that. Returns the reason when the device never began, so no capture exists.
    pub(crate) fn finish_running(&mut self, mut r: Running, wait: Duration) -> Option<String> {
        while !r.ended {
            self.pump(&mut r, Duration::from_millis(5));
        }
        let began = Instant::now();
        while began.elapsed() < wait
            && self.captures.get(&r.capture.id).is_some_and(|c| c.decoded_to() < c.store.sample_count())
        {
            self.live_update(&mut r);
        }
        // a ring capture ends with what it keeps, whatever its decoders have yet to read
        self.ring(&r, true);
        let rest = Rest { capture: r.capture.id.clone(), slice: r.capture.slice };
        // a panic took the devices with it: their handles never come back
        let (back, result) = r.handle.join().unwrap_or_else(|_| {
            let outputs = r.devices.iter().filter_map(|id| self.devices.get(id));
            let outputs = outputs.map(|d| d.outputs.len()).sum();
            (Vec::new(), Err(driver_lost(outputs)))
        });
        let devices: Vec<(String, Box<dyn Device>)> =
            back.into_iter().filter_map(|id| self.ending.take(&id).map(|d| (id, d))).collect();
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
        let mut result = result;
        if let Err(why) = &mut result {
            let gone = r.devices.iter().filter(|id| crate::cmd::devices::drop_gone(self, id)).count();
            if gone > 0 {
                *why = if r.capture.begun {
                    unplugged_during(why)
                } else {
                    crate::cmd::devices::UNPLUGGED.into()
                };
            }
        }
        if !r.capture.begun {
            let why = r
                .capture
                .failed
                .clone()
                .or(result.err())
                .unwrap_or_else(|| "The device delivered no data.".into());
            crate::cmd::files::remove_working(self, &r.capture.id);
            self.capture_failed(&r.capture.id, &why);
            self.changed();
            return Some(why);
        }
        if self.ending.began() {
            self.quit_ended.push(r.capture.id.clone());
        }
        match result {
            Ok(outcome) => {
                let failed = r.capture.failed.clone();
                let c = self.captures.get(&r.capture.id);
                // the intake stopped the device once all was there that was to follow the trigger
                let stopped = outcome.stopped && !c.is_some_and(|c| c.store.is_finished());
                let end = r.capture.wanted.as_ref().and_then(|w| w.end(c?.meta.trigger?));
                let samples = outcome.samples.min(end.unwrap_or(Sample::MAX));
                self.end_live(rest, wait, Some(samples), stopped, failed, r.capture.limit.clone());
                self.show_whole(&r.capture.id, r.capture.opened);
                // after the capture is said to be done, as a look takes a moment
                crate::cmd::held::after_capture(self, &r.capture.id, &r.devices);
            }
            Err(e) => {
                let failed = Some(r.capture.failed.clone().unwrap_or(e));
                self.end_live(rest, wait, None, true, failed, r.capture.limit.clone());
                self.show_whole(&r.capture.id, r.capture.opened);
            }
        }
        None
    }

    /// Shows all that is kept of a capture that ended with the view it was `opened` with: it began
    /// before there was data to show, or with only the first of it.
    fn show_whole(&mut self, capture: &str, opened: Option<(Sample, Sample)>) {
        if let Some(c) = self.captures.get_mut(capture)
            && opened == Some((c.view.from, c.view.to))
        {
            c.view.from = c.store.first_sample();
            c.view.to = c.store.sample_count();
        }
    }

    /// Ends a capture that began: the store is finished at its end and the state says whether it is
    /// complete. The live decoders read on for about `wait` and then with every poll; at the end they
    /// emit what is pending. `limit`: the guard ended it.
    fn end_live(
        &mut self,
        rest: Rest,
        wait: Duration,
        samples: Option<Sample>,
        stopped: bool,
        failed: Option<String>,
        limit: Option<LimitReached>,
    ) {
        let capture = rest.capture.clone();
        let Some(c) = self.captures.get_mut(&capture) else {
            // closed while capturing
            self.emit(Event::CaptureDone { capture, samples: 0, stopped: true, failure: failed, limit });
            self.changed();
            return;
        };
        let have = c.store.sample_count();
        // one that had all that was to follow its trigger is finished there already
        let cut = c.store.is_finished();
        let end = if failed.is_some() || cut { have } else { samples.unwrap_or(have).max(have) };
        // said here and nowhere else, as only here it is known whether anything is kept
        let failed = failed.map(|why| failure_said(&why, end > 0));
        // a channel that ran ahead of the others when the capture failed is cut back to where
        // they all end, so the capture is finished, readable and saveable
        if !cut && let Err(e) = c.store.finish_cut(end) {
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
                message: format!("The capture failed after {end} samples: {why}"),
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
        if first > 0 {
            // decoded anew from the part kept
            crate::cmd::decoders::decode_kept(self, &capture);
        } else {
            // nothing was cut
            c.whole_packets = None;
        }
        self.rests.push(rest);
        self.decode_rest(wait);
        self.emit(Event::CaptureDone { capture, samples: end, stopped, failure: failed, limit });
        self.changed();
    }

    /// Stops the capture running into `capture`, if one is, and ends it.
    pub(crate) fn stop_capture_of(&mut self, capture: &str) {
        if let Some(k) = self.running.iter().position(|r| r.capture.id == capture) {
            let r = self.running.remove(k);
            r.stop.stop();
            self.finish_running(r, Duration::ZERO);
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
mod why_a_capture_failed {
    use super::{failure_said, unplugged_during};

    const STREAM: &str = "The stream failed after 2,367,488 bytes (the USB read failed).";

    #[test]
    fn an_unplugged_analyser_is_said_plainly_with_the_driver_last() {
        assert_eq!(
            failure_said(&unplugged_during(STREAM), true),
            "The analyser was unplugged. What was captured until then is kept. Detail: the stream failed \
             after 2,367,488 bytes (the USB read failed)."
        );
        assert_eq!(
            failure_said(&unplugged_during(STREAM), false),
            "The analyser was unplugged. Detail: the stream failed after 2,367,488 bytes (the USB read \
             failed)."
        );
        // only an article loses its capital, and a detail of the driver's own stays the one detail
        assert_eq!(unplugged_during("USB gone"), "The analyser was unplugged. Detail: USB gone.");
        assert_eq!(
            unplugged_during("The computer slept. Detail: A stall."),
            "The analyser was unplugged. Detail: a stall."
        );
    }

    #[test]
    fn kept_is_said_only_when_something_is_and_before_the_detail() {
        assert_eq!(failure_said("no end", false), "no end.");
        assert_eq!(failure_said("It ended.", true), "It ended. What was captured until then is kept.");
        assert_eq!(
            failure_said("It ended. Detail: a stall.", true),
            "It ended. What was captured until then is kept. Detail: a stall."
        );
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

#[cfg(test)]
mod away {
    use super::*;

    #[test]
    fn the_intake_gets_as_long_as_the_commands_took() {
        let ms = Duration::from_millis;
        let mut away = Away::default();
        assert_eq!(away.budget(), POLL_BUDGET);
        away.ran(ms(300));
        away.ran(ms(100));
        assert_eq!(away.budget(), POLL_BUDGET + ms(400));
        // not done yet: what is left is still owed
        away.polled(ms(425), ms(425));
        assert_eq!(away.budget(), POLL_BUDGET);
        // caught up before the time was over: nothing is owed
        away.ran(ms(400));
        away.polled(ms(30), ms(425));
        assert_eq!(away.budget(), POLL_BUDGET);
        // a long command is made up for in pieces, so that a stop gets its turn
        away.ran(ms(3_000));
        assert_eq!(away.budget(), POLL_MOST);
        away.polled(POLL_MOST, POLL_MOST);
        assert_eq!(away.budget(), POLL_MOST);
        away.polled(POLL_MOST, POLL_MOST);
        away.polled(POLL_MOST, POLL_MOST);
        assert_eq!(away.budget(), POLL_BUDGET);
    }
}
