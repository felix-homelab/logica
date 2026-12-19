//! The capture guard (ADR 0018, issue #186): while a capture runs, the engine watches the memory it
//! holds for capture data and the free space on the disk with the working folder. Past the first
//! threshold it warns, once per capture and resource; past the second it ends the capture, keeping
//! what arrived, with the limit and the reason in the capture's `limit`. Never an abort.
//!
//! Memory is what the engine counts it holds (the store's summaries and open chunks, the chunk
//! cache, decoded frames and value series), not what the system reports for the process: a count
//! is the same on every machine and in tests. The thresholds are constants below, set per engine in
//! [`GuardConfig`]; `LOGICA_GUARD` overrides them for a host ([`GuardConfig::from_env`]).

use std::collections::VecDeque;
use std::io;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use logica_core::capture::LimitResource;
use logica_protocols::types::{DecodeResult, Frame, Packet};

use crate::state::Capture;

/// Warn when the disk with the working folder has less than this free (10 GB).
pub const DISK_WARN_FREE: u64 = 10_000_000_000;
/// End the capture when the disk has less than this free (5 GB), so it can still be saved.
pub const DISK_END_FREE: u64 = 5_000_000_000;
/// Warn when capture data takes this share of the machine's memory (a half).
pub const MEMORY_WARN_SHARE: (u64, u64) = (1, 2);
/// End the capture when capture data takes this share of the machine's memory (three quarters).
pub const MEMORY_END_SHARE: (u64, u64) = (3, 4);
/// What the guard assumes when the machine's memory cannot be read.
const ASSUMED_MEMORY: u64 = 8 << 30;
/// How often the guard looks while a capture runs.
pub const CHECK_EVERY: Duration = Duration::from_secs(1);
/// The rate behind "at this rate" is taken over this long.
const RATE_WINDOW: Duration = Duration::from_secs(10);
/// Bytes of text (label, detail) a decoded frame holds besides itself, as an estimate.
const FRAME_TEXT: usize = 64;

/// Reads the bytes free on the disk that holds a folder.
pub type FreeSpace = Arc<dyn Fn(&Path) -> io::Result<u64> + Send + Sync>;

/// The guard's thresholds and the way it reads free space.
#[derive(Clone)]
pub struct GuardConfig {
    /// Bytes of capture data in memory at which the guard warns.
    pub memory_warn: u64,
    /// Bytes of capture data in memory at which it ends running captures.
    pub memory_end: u64,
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

    /// Sets thresholds from `memory-warn=…,memory-end=…,disk-warn=…,disk-end=…` (bytes; any of
    /// them, in any order). Unknown keys and values that are not numbers are left out.
    pub fn apply(&mut self, spec: &str) {
        for (key, value) in spec.split(',').filter_map(|kv| kv.split_once('=')) {
            let Ok(n) = value.trim().parse::<u64>() else { continue };
            match key.trim() {
                "memory-warn" => self.memory_warn = n,
                "memory-end" => self.memory_end = n,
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

/// Bytes a decode result holds, estimated from its lengths.
fn result_bytes(r: &DecodeResult) -> usize {
    r.frames.capacity() * std::mem::size_of::<Frame>()
        + r.frames.len() * FRAME_TEXT
        + r.packets.capacity() * std::mem::size_of::<Packet>()
        + r.points.capacity() * std::mem::size_of::<logica_core::analog::Point>()
}

/// The memory the engine counts for one capture: its store outside and inside the cache, its
/// decoders' results and its virtual analog channels (16 bytes a value).
pub fn accounted_bytes(c: &Capture) -> u64 {
    let decoders: usize = c.decoders.values().map(|d| result_bytes(&d.result)).sum();
    let analog: usize = c.analog.values().map(|a| a.series.len() * 16 + result_bytes(&a.result)).sum();
    c.store.resident_bytes() + c.store.cache_stats().used as u64 + (decoders + analog) as u64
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
        g.apply("disk-warn=7, memory-end=9,bogus=1,disk-end=x");
        assert_eq!((g.disk_warn, g.memory_end, g.disk_end), (7, 9, DISK_END_FREE));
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
