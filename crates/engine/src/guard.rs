//! The capture guard (ADR 0018, issue #186): while a capture runs, the engine watches the memory it
//! holds for capture data and the free space on the disk with the working folder. Past the first
//! threshold it warns, once per capture and resource; past the second it ends the capture, keeping
//! what arrived, with the limit and the reason in the capture's `limit`. Never an abort.
//!
//! What decoders and virtual analog channels hold has a limit of its own below those ([`Allowance`],
//! issue #403): one that reaches it stops with its reason, and the capture goes on.
//!
//! Memory is what the engine counts it holds (the store's summaries and open chunks, the chunk
//! cache, decoded frames and value series), not what the system reports for the process: a count
//! is the same on every machine and in tests. The thresholds are constants below, set per engine in
//! [`GuardConfig`]; `LOGICA_GUARD` overrides them for a host ([`GuardConfig::from_env`]).

use std::collections::{BTreeMap, VecDeque};
use std::io;
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use logica_core::capture::LimitResource;
use logica_core::store::CaptureStore;
use logica_protocols::analyse::{Halt, Room};
use logica_protocols::format::time;

use crate::state::Capture;

/// Warn when the disk with the working folder has less than this free (10 GB).
pub const DISK_WARN_FREE: u64 = 10_000_000_000;
/// End the capture when the disk has less than this free (5 GB), so it can still be saved.
pub const DISK_END_FREE: u64 = 5_000_000_000;
/// Warn when capture data takes this share of the machine's memory (a half).
pub const MEMORY_WARN_SHARE: (u64, u64) = (1, 2);
/// End the capture when capture data takes this share of the machine's memory (three quarters).
pub const MEMORY_END_SHARE: (u64, u64) = (3, 4);
/// Everything decoded takes at most this share of the machine's memory (a quarter), so that decoders
/// alone never get a capture ended.
pub const DECODED_SHARE: (u64, u64) = (1, 4);
/// And at most this much (6 GB), however much memory there is: about 34 million bytes of a bus.
pub const DECODED_MOST: u64 = 6_000_000_000;
/// What the guard assumes when the machine's memory cannot be read.
const ASSUMED_MEMORY: u64 = 8 << 30;
/// How often the guard looks while a capture runs.
pub const CHECK_EVERY: Duration = Duration::from_secs(1);
/// The rate behind "at this rate" is taken over this long.
const RATE_WINDOW: Duration = Duration::from_secs(10);
/// Bytes a value of a virtual analog channel takes.
pub(crate) const VALUE: usize = 16;

/// Reads the bytes free on the disk that holds a folder.
pub type FreeSpace = Arc<dyn Fn(&Path) -> io::Result<u64> + Send + Sync>;

/// The guard's thresholds and the way it reads free space.
#[derive(Clone)]
pub struct GuardConfig {
    /// Bytes of capture data in memory at which the guard warns.
    pub memory_warn: u64,
    /// Bytes of capture data in memory at which it ends running captures.
    pub memory_end: u64,
    /// Bytes everything decoded may take; a decoder that reaches it stops.
    pub decoded_end: u64,
    /// Free bytes on the working folder's disk below which it warns.
    pub disk_warn: u64,
    /// Free bytes below which it ends running captures.
    pub disk_end: u64,
    pub every: Duration,
    pub free_space: FreeSpace,
}

impl Default for GuardConfig {
    /// The thresholds above for this machine.
    fn default() -> Self {
        let total = logica_formats::system::total_memory().unwrap_or(ASSUMED_MEMORY);
        let share = |(n, d): (u64, u64)| total / d * n;
        GuardConfig {
            memory_warn: share(MEMORY_WARN_SHARE),
            memory_end: share(MEMORY_END_SHARE),
            decoded_end: share(DECODED_SHARE).min(DECODED_MOST),
            disk_warn: DISK_WARN_FREE,
            disk_end: DISK_END_FREE,
            every: CHECK_EVERY,
            free_space: Arc::new(logica_formats::system::free_space),
        }
    }
}

impl GuardConfig {
    /// The defaults, with `LOGICA_GUARD` applied ([`GuardConfig::apply`]).
    pub fn from_env() -> Self {
        let mut g = Self::default();
        if let Ok(spec) = std::env::var("LOGICA_GUARD") {
            g.apply(&spec);
        }
        g
    }

    /// Sets thresholds from `memory-warn=…,memory-end=…,decoded-end=…,disk-warn=…,disk-end=…`
    /// (bytes; any of them, in any order). Unknown keys and values that are not numbers are left out.
    pub fn apply(&mut self, spec: &str) {
        for (key, value) in spec.split(',').filter_map(|kv| kv.split_once('=')) {
            let Ok(n) = value.trim().parse::<u64>() else { continue };
            match key.trim() {
                "memory-warn" => self.memory_warn = n,
                "memory-end" => self.memory_end = n,
                "decoded-end" => self.decoded_end = n,
                "disk-warn" => self.disk_warn = n,
                "disk-end" => self.disk_end = n,
                _ => {}
            }
        }
    }
}

/// How close a reading is to a limit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    Warning,
    Ended,
}

/// What the guard counted last, for the intakes: they end a capture that reaches a limit while the
/// engine is busy with a command and does not look itself (ADR 0024).
#[derive(Default)]
pub(crate) struct Meter {
    counts: Mutex<Counts>,
}

#[derive(Default)]
struct Counts {
    /// When the engine looked last.
    looked: Option<Instant>,
    /// Memory of everything but the stores of running captures.
    rest: u64,
    /// The stores of running captures, by capture, as their intakes count them.
    stores: BTreeMap<String, u64>,
}

impl Meter {
    fn lock(&self) -> MutexGuard<'_, Counts> {
        self.counts.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The engine looked: `rest` is what it counts besides running captures' stores.
    pub fn looked(&self, now: Instant, rest: u64) {
        let mut c = self.lock();
        (c.looked, c.rest) = (Some(now), rest);
    }

    /// An intake's store takes `bytes`. Returns all memory counted when the engine has not looked
    /// for `late`.
    pub fn count(&self, capture: &str, bytes: u64, now: Instant, late: Duration) -> Option<u64> {
        let mut c = self.lock();
        c.stores.insert(capture.into(), bytes);
        let looked = c.looked.is_some_and(|t| now.saturating_duration_since(t) < late);
        (!looked).then(|| c.rest + c.stores.values().sum::<u64>())
    }

    pub fn forget(&self, capture: &str) {
        self.lock().stores.remove(capture);
    }
}

/// The memory a capture's store takes, in its cache and outside. A running one has up to two older
/// copies of the chunks being written, in the views of it.
pub(crate) fn store_bytes(store: &CaptureStore) -> u64 {
    let copies = if store.is_finished() { 0 } else { 2 * store.open_bytes() };
    store.resident_bytes() + store.cache_stats().used as u64 + copies
}

/// The stage `amount` has reached: memory in use rises towards its limits, free space falls.
pub fn stage(resource: LimitResource, amount: u64, warn: u64, end: u64) -> Option<Stage> {
    let past = |limit: u64| match resource {
        LimitResource::Memory => amount >= limit,
        LimitResource::Disk => amount <= limit,
    };
    if past(end) {
        Some(Stage::Ended)
    } else if past(warn) {
        Some(Stage::Warning)
    } else {
        None
    }
}

/// When the guard last looked, and recent readings for the rate.
#[derive(Default)]
pub struct Watch {
    last: Option<Instant>,
    memory: VecDeque<(Instant, u64)>,
    disk: VecDeque<(Instant, u64)>,
}

impl Watch {
    /// Whether it is time to look again; records that it looks now.
    pub fn due(&mut self, now: Instant, every: Duration) -> bool {
        if self.last.is_some_and(|t| now.saturating_duration_since(t) < every) {
            return false;
        }
        self.last = Some(now);
        true
    }

    /// Records a reading and returns the seconds until it reaches `end` at the rate of the last
    /// ten seconds, when it moves towards it.
    pub fn record(&mut self, resource: LimitResource, now: Instant, amount: u64, end: u64) -> Option<f64> {
        let readings = match resource {
            LimitResource::Memory => &mut self.memory,
            LimitResource::Disk => &mut self.disk,
        };
        readings.push_back((now, amount));
        while readings.len() > 2
            && readings.front().is_some_and(|(t, _)| now.duration_since(*t) > RATE_WINDOW)
        {
            readings.pop_front();
        }
        let &(then, before) = readings.front()?;
        let secs = now.duration_since(then).as_secs_f64();
        let (moved, left) = match resource {
            LimitResource::Memory => (amount as f64 - before as f64, end.saturating_sub(amount)),
            LimitResource::Disk => (before as f64 - amount as f64, amount.saturating_sub(end)),
        };
        (secs >= 1.0 && moved > 0.0).then(|| left as f64 / (moved / secs))
    }
}

/// The memory everything decoded of a capture takes: its decoders' results with the edges they
/// keep, and its virtual analog channels.
pub fn decoded_bytes(c: &Capture) -> u64 {
    let decoders: usize = c.decoders.values().map(|d| d.bytes()).sum();
    let analog: usize = c.analog.values().map(|a| a.bytes()).sum();
    (decoders + analog) as u64
}

/// The memory the engine counts for one capture: its store outside and inside the cache,
/// everything decoded and the places where samples were lost.
pub fn accounted_bytes(c: &Capture) -> u64 {
    store_bytes(&c.store) + decoded_bytes(c) + c.gaps.bytes()
}

/// What a decode of a capture may take of the memory for everything decoded.
#[derive(Clone, Copy, Debug)]
pub struct Allowance {
    /// [`GuardConfig::decoded_end`].
    pub limit: u64,
    /// Taken by everything decoded of all captures.
    pub taken: u64,
    /// Of the capture, to say when a decode stopped.
    pub sample_rate_hz: f64,
}

impl Allowance {
    /// The same when `bytes` of what is taken are given back.
    pub fn without(self, bytes: usize) -> Self {
        Allowance { taken: self.taken.saturating_sub(bytes as u64), ..self }
    }

    /// Notes that a decode that held `before` bytes holds `now`.
    pub fn moved(&mut self, before: usize, now: usize) {
        self.taken = self.taken.saturating_sub(before as u64) + now as u64;
    }

    /// The room of a decode that holds `own` bytes of what is taken.
    pub fn room(&self, own: usize) -> Room {
        let left = self.limit.saturating_sub(self.without(own).taken);
        Room { bytes: usize::try_from(left).unwrap_or(usize::MAX), ..Room::default() }
    }

    /// Why a decode stopped: `what` is "Decoding" or "Computing".
    pub fn stopped(&self, what: &str, halt: &Halt) -> String {
        let at = |s: &u64| time(*s as f64 / self.sample_rate_hz);
        match halt {
            Halt::Full { at: s } => format!(
                "{what} stopped at {}: everything decoded together takes {} of memory, the most Logica lets \
                 it take. What came before that is kept. To go further, remove a decoder or close a capture \
                 you do not need, then add this one again.",
                at(s),
                size(self.limit)
            ),
            Halt::Endless { at: s } => format!(
                "{what} stopped at {}: one packet went on for more than {} million edges without an end. \
                 Check that each signal is on the right channel, chip select above all.",
                at(s),
                Room::default().edges / 1_000_000
            ),
            Halt::Failed(why) => format!("{what} stopped: {why}"),
        }
    }
}

/// Bytes as disks are sold (10^9 to the GB), in the unit that fits: "5.0 GB", "1.0 MB", "512 bytes".
/// A limit of a test or a small machine would read "0.0 GB" in gigabytes.
pub fn size(bytes: u64) -> String {
    let x = bytes as f64;
    match bytes {
        0..1_000 => format!("{bytes} bytes"),
        1_000..999_950 => format!("{:.1} kB", x / 1e3),
        999_950..999_950_000 => format!("{:.1} MB", x / 1e6),
        _ => format!("{:.1} GB", x / 1e9),
    }
}

/// A duration as a person says it: "40 s", "12 min", "1 h 12 min".
pub fn duration(seconds: f64) -> String {
    // a duration of more than 2^64 s is not one anybody waits for
    #[allow(clippy::cast_possible_truncation)]
    let s = seconds.max(0.0).round() as u64;
    match s {
        0..60 => format!("{s} s"),
        60..3600 => format!("{} min", s / 60),
        _ => format!("{} h {} min", s / 3600, s / 60 % 60),
    }
}

/// The sentence of a warning or an end, `ran` seconds into the capture.
pub fn message(
    resource: LimitResource,
    stage: Stage,
    amount: u64,
    end: u64,
    seconds_left: Option<f64>,
    ran: f64,
) -> String {
    let soon =
        seconds_left.map_or(String::new(), |s| format!(" At this rate that is in about {}.", duration(s)));
    match (resource, stage) {
        (LimitResource::Memory, Stage::Warning) => format!(
            "Capture data takes {} of memory; Logica ends the capture at {}, so the machine keeps enough.{soon} Stop it, or close captures you do not need.",
            size(amount),
            size(end)
        ),
        (LimitResource::Memory, Stage::Ended) => format!(
            "The capture was ended after {} because capture data took {} of memory, the most Logica lets it take ({}). Everything until then is kept and can be saved.",
            duration(ran),
            size(amount),
            size(end)
        ),
        (LimitResource::Disk, Stage::Warning) => format!(
            "The disk with the working folder has {} free; Logica ends the capture when {} are left, so it can still be saved.{soon} Stop it, or make room on the disk.",
            size(amount),
            size(end)
        ),
        (LimitResource::Disk, Stage::Ended) => format!(
            "The capture was ended after {} because the disk with the working folder had {} free; Logica keeps {} so the capture can be saved. Everything until then is kept and can be saved.",
            duration(ran),
            size(amount),
            size(end)
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stages_rise_for_memory_and_fall_for_disk() {
        use LimitResource::{Disk, Memory};
        assert_eq!(stage(Memory, 49, 50, 75), None);
        assert_eq!(stage(Memory, 50, 50, 75), Some(Stage::Warning));
        assert_eq!(stage(Memory, 80, 50, 75), Some(Stage::Ended));
        assert_eq!(stage(Disk, 11, 10, 5), None);
        assert_eq!(stage(Disk, 9, 10, 5), Some(Stage::Warning));
        assert_eq!(stage(Disk, 5, 10, 5), Some(Stage::Ended));
    }

    #[test]
    fn a_decode_gets_what_the_others_leave_and_says_why_it_stopped() {
        let a = Allowance { limit: 1_000, taken: 900, sample_rate_hz: 1e6 };
        assert_eq!((a.room(0).bytes, a.room(300).bytes, a.without(400).room(0).bytes), (100, 400, 500));
        assert_eq!(Allowance { taken: 2_000, ..a }.room(0).bytes, 0);
        let m = a.stopped("Decoding", &Halt::Full { at: 7_600_000 });
        assert!(m.starts_with("Decoding stopped at 7.6 s: ") && m.contains("1.0 kB"), "{m}");
        let m = a.stopped("Computing", &Halt::Endless { at: 1_000_000 });
        assert!(m.starts_with("Computing stopped at 1 s: ") && m.contains("134 million edges"), "{m}");
        assert_eq!(a.stopped("Decoding", &Halt::Failed("no file.".into())), "Decoding stopped: no file.");
    }

    #[test]
    fn the_rate_says_how_long_is_left() {
        let mut w = Watch::default();
        let t = Instant::now();
        assert!(w.due(t, CHECK_EVERY));
        assert!(!w.due(t + Duration::from_millis(500), CHECK_EVERY));
        assert!(w.due(t + CHECK_EVERY, CHECK_EVERY));
        assert_eq!(w.record(LimitResource::Disk, t, 9_000, 5_000), None, "one reading has no rate");
        // 100 bytes a second fewer: 3,000 bytes above the end are 30 s
        let left = w.record(LimitResource::Disk, t + Duration::from_secs(10), 8_000, 5_000).unwrap();
        assert!((left - 30.0).abs() < 1e-9, "{left}");
        // memory growing 1,000 a second towards 100,000
        w.record(LimitResource::Memory, t, 10_000, 100_000);
        let left = w.record(LimitResource::Memory, t + Duration::from_secs(2), 12_000, 100_000).unwrap();
        assert!((left - 88.0).abs() < 1e-9, "{left}");
        // free space that grows has no time left to tell
        assert_eq!(w.record(LimitResource::Disk, t + Duration::from_secs(12), 9_500, 5_000), None);
    }

    #[test]
    fn thresholds_from_a_setting_and_words_for_people() {
        let mut g = GuardConfig::default();
        assert!(g.memory_warn < g.memory_end && g.disk_warn > g.disk_end);
        assert!(g.decoded_end < g.memory_warn && g.decoded_end <= DECODED_MOST);
        g.apply("disk-warn=7, memory-end=9,bogus=1,disk-end=x,decoded-end=5");
        assert_eq!((g.disk_warn, g.memory_end, g.disk_end, g.decoded_end), (7, 9, DISK_END_FREE, 5));
        assert_eq!(duration(42.4), "42 s");
        assert_eq!(duration(4320.0), "1 h 12 min");
        assert_eq!(size(4_950_000_000), "5.0 GB");
        assert_eq!(size(1_000_000_000), "1.0 GB");
        assert_eq!(size(999_999_999), "1.0 GB", "never 1000.0 MB");
        assert_eq!(size(1_500_000), "1.5 MB");
        assert_eq!(size(2_000), "2.0 kB");
        assert_eq!(size(7), "7 bytes");
        assert_eq!(size(0), "0 bytes");
        let m = message(LimitResource::Memory, Stage::Ended, 3_000_000, 2_000_000, None, 5.0);
        assert!(m.contains("3.0 MB") && m.contains("2.0 MB") && !m.contains("0.0 GB"), "{m}");
        let m = message(LimitResource::Disk, Stage::Ended, 4_900_000_000, DISK_END_FREE, None, 4320.0);
        assert!(m.starts_with("The capture was ended after 1 h 12 min because the disk"), "{m}");
        let m =
            message(LimitResource::Memory, Stage::Warning, 8_000_000_000, 12_000_000_000, Some(3000.0), 0.0);
        assert!(m.contains("8.0 GB") && m.contains("in about 50 min"), "{m}");
    }
}
