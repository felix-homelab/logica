//! How the intake's stages did in one capture (#255): how full each queue got, how long a stage
//! waited for work or was held back by the next one, and how far apart the reads of the link
//! came. The stage that neither waited nor was held back is the one that sets the pace.
//!
//! It costs one look at the clock a piece and two a wait, so it is always on. A bench program
//! gets it through [`Bench`]; the engine asks for nothing.

use std::fmt;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use super::stages::PIECES_BYTES;
use crate::boot::{READS_WAITING, Reaped, Reaps};

/// The times something waited.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Waits {
    pub times: u64,
    pub together: Duration,
    pub longest: Duration,
}

impl Waits {
    pub(super) fn add(&mut self, waited: Duration) {
        self.times += 1;
        self.together += waited;
        self.longest = self.longest.max(waited);
    }
}

impl fmt::Display for Waits {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            out,
            "{} times, {:.3} s together, longest {:.2} ms",
            self.times,
            self.together.as_secs_f64(),
            self.longest.as_secs_f64() * 1e3
        )
    }
}

/// One queue between two stages.
#[derive(Clone, Copy, Debug, Default)]
pub struct QueueFlow {
    /// Bytes it may hold, and the most it held.
    pub capacity: usize,
    pub most: usize,
    /// The one that fills it found it full.
    pub full: Waits,
    /// The one that empties it found it empty, between its first item and its last.
    pub empty: Waits,
}

/// The thread that reads the link.
#[derive(Clone, Copy, Debug, Default)]
pub struct LinkFlow {
    pub reads: u64,
    pub bytes: u64,
    /// The longest time between two completed reads as the reading thread got them, and how
    /// long after the first read it ended.
    pub longest: Duration,
    pub longest_at: Duration,
    first: Option<Instant>,
    last: Option<Instant>,
}

impl LinkFlow {
    pub(super) fn arrived(&mut self, now: Instant, bytes: usize) {
        self.reads += 1;
        self.bytes += bytes as u64;
        let first = *self.first.get_or_insert(now);
        if let Some(last) = self.last.replace(now) {
            let between = now.saturating_duration_since(last);
            if between > self.longest {
                (self.longest, self.longest_at) = (between, now.saturating_duration_since(first));
            }
        }
    }

    /// From the first read to the last.
    pub fn seconds(&self) -> f64 {
        self.first.zip(self.last).map_or(0.0, |(first, last)| (last - first).as_secs_f64())
    }
}

/// One capture's stages.
#[derive(Clone, Copy, Debug, Default)]
pub struct Flow {
    pub link: LinkFlow,
    /// Before the framing, the decoding and the feeding stage.
    pub queues: [QueueFlow; 3],
    /// From the first read of the link to the end of the last stage.
    pub took: Duration,
    /// How the reads were got, when the link counts it.
    pub reaped: Reaped,
}

impl Flow {
    pub(super) fn new(link: LinkFlow, queues: [QueueFlow; 3], ended: Instant) -> Self {
        let took = link.first.map_or(Duration::ZERO, |first| ended.saturating_duration_since(first));
        Self { link, queues, took, reaped: Reaped::default() }
    }
}

/// One line a stage.
impl fmt::Display for Flow {
    #[allow(clippy::cast_precision_loss)]
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        let LinkFlow { reads, bytes, longest, longest_at, .. } = self.link;
        let rate = if self.link.seconds() > 0.0 { bytes as f64 / self.link.seconds() / 1e6 } else { 0.0 };
        write!(
            out,
            "Reading: {reads} reads, {rate:.1} MB/s; longest between two {:.2} ms, at {:.1} s; held back {}",
            longest.as_secs_f64() * 1e3,
            longest_at.as_secs_f64(),
            self.queues[0].full
        )?;
        let Reaped { ready, waited, waiting, asking } = self.reaped;
        if ready + waited > 0 {
            write!(
                out,
                "\nThe link: {ready} reads were there already, {waited} were waited for, {:.3} s together; asking for new ones took {:.3} s",
                waiting.as_secs_f64(),
                asking.as_secs_f64()
            )?;
        }
        for (at, name) in ["Framing", "Decoding", "Feeding"].into_iter().enumerate() {
            let queue = &self.queues[at];
            // the last stage hands to the sink, whose time is its own
            let held = self.queues.get(at + 1).map(|next| next.full);
            let idle = queue.empty.together + held.unwrap_or_default().together;
            let busy = if self.took.is_zero() {
                0.0
            } else {
                100.0 * (1.0 - idle.as_secs_f64() / self.took.as_secs_f64()).max(0.0)
            };
            write!(
                out,
                "\n{name}: working {busy:.0} %; its queue at most {:.1} of {:.0} MB; waited for work {}",
                queue.most as f64 / f64::from(1 << 20),
                queue.capacity as f64 / f64::from(1 << 20),
                queue.empty
            )?;
            if let Some(held) = held {
                write!(out, "; held back {held}")?;
            }
        }
        Ok(())
    }
}

/// Which threads of a capture are urgent ([`logica_device::urgent`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Urgent {
    #[default]
    None,
    /// The one that reads the link, and the one of the USB library's events.
    Link,
    /// Those and the stages.
    All,
}

/// What the bench can change about a capture, to see what helps on a busy computer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tuning {
    /// Bytes the first queue may hold, between the reading thread and the framing. A piece takes
    /// memory only while it is in the queue.
    pub first_queue: usize,
    /// How many reads of the stream wait at once.
    pub reads_waiting: usize,
    /// Bursts one read asks for; `None` is the driver's own choice, one on macOS.
    pub bursts_a_read: Option<usize>,
    pub urgent: Urgent,
}

impl Default for Tuning {
    fn default() -> Self {
        Self {
            first_queue: PIECES_BYTES,
            reads_waiting: READS_WAITING,
            bursts_a_read: None,
            urgent: Urgent::None,
        }
    }
}

/// What a bench program asks of the captures of an analyser it opens
/// ([`open_for_bench`](crate::adapter::FnirsiDlaEngineDriver::open_for_bench)). A clone is the
/// same one, so the program keeps one to read.
#[derive(Clone, Debug, Default)]
pub struct Bench {
    pub tuning: Tuning,
    flow: Arc<Mutex<Option<Flow>>>,
    pub(crate) reaps: Arc<Reaps>,
}

impl Bench {
    pub fn new(tuning: Tuning) -> Self {
        Self { tuning, ..Self::default() }
    }

    /// How the stages of the last capture did, also of one that failed. `None` before the first,
    /// and for FNIRSI's firmware, whose captures have no such stages.
    pub fn flow(&self) -> Option<Flow> {
        *self.flow.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(super) fn ran(&self, flow: Flow) {
        let flow = Flow { reaped: self.reaps.take(), ..flow };
        *self.flow.lock().unwrap_or_else(PoisonError::into_inner) = Some(flow);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_longest_time_between_reads_is_kept_with_its_place() {
        let start = Instant::now();
        let mut link = LinkFlow::default();
        // the first read is late after the start, which is no time between two
        for ms in [500, 501, 502, 540, 541] {
            link.arrived(start + Duration::from_millis(ms), 4_096);
        }
        assert_eq!((link.reads, link.bytes), (5, 5 * 4_096));
        assert_eq!((link.longest, link.longest_at), (Duration::from_millis(38), Duration::from_millis(40)));
        assert!((link.seconds() - 0.041).abs() < 1e-9);
    }

    #[test]
    fn a_line_a_stage_says_who_worked_and_who_waited() {
        let start = Instant::now();
        let mut link = LinkFlow::default();
        link.arrived(start, 1_000_000);
        link.arrived(start + Duration::from_secs(1), 1_000_000);
        let mut queues = [QueueFlow { capacity: 8 << 20, most: 4 << 20, ..QueueFlow::default() }; 3];
        queues[0].empty.add(Duration::from_millis(1_500));
        queues[2].full.add(Duration::from_millis(100));
        queues[2].full.add(Duration::from_millis(400));
        let text = Flow::new(link, queues, start + Duration::from_secs(2)).to_string();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 4);
        assert!(lines[0].starts_with("Reading: 2 reads, 2.0 MB/s; longest between two 1000.00 ms, at 1.0 s"));
        assert!(lines[1].starts_with("Framing: working 25 %; its queue at most 4.0 of 8 MB"));
        assert!(lines[2].starts_with("Decoding: working 75 %"));
        assert!(lines[2].ends_with("held back 2 times, 0.500 s together, longest 400.00 ms"));
        assert!(lines[3].starts_with("Feeding: working 100 %"));
        assert!(!lines[3].contains("held back"));
    }

    #[test]
    fn a_capture_that_read_nothing_still_prints() {
        let text = Flow::new(LinkFlow::default(), [QueueFlow::default(); 3], Instant::now()).to_string();
        assert!(text.contains("0 reads, 0.0 MB/s") && text.contains("working 0 %"));
    }

    #[test]
    fn a_clone_of_the_bench_sees_the_last_capture() {
        let bench = Bench::default();
        let kept = bench.clone();
        assert!(kept.flow().is_none());
        assert!(!Flow::default().to_string().contains("The link:"), "nothing was counted");
        bench.ran(Flow { took: Duration::from_secs(3), ..Flow::default() });
        assert_eq!(kept.flow().unwrap().took, Duration::from_secs(3));
    }
}
