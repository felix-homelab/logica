//! Live capture (`docs/architecture.md` "Ingest", `docs/development/ui.md` "live view while capturing"). A device runs on its own
//! thread and hands its blocks to a [`RelaySink`], which passes owned copies over a bounded
//! channel. The capture's intake ([`crate::intake`]) applies them to its store, so the capture is
//! in the session, readable and decodable from its first block, and the store keeps one owner.
//! The bound holds memory steady: a device faster than the engine waits. It is a bound on the
//! bytes in flight, not on the number of deliveries: a count of deliveries holds a few
//! milliseconds of a fast stream, and the engine takes in what waits only every few
//! milliseconds, so the device would wait for it most of the time (issue #203).

use std::collections::VecDeque;
use std::ops::Range;
use std::sync::mpsc::{RecvTimeoutError, TryRecvError};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use logica_core::capture::{ChannelInfo, Note};
use logica_core::store::{CaptureStore, StoreResult};
use logica_core::{Level, Sample};
use logica_device::{Block, BlockSink, DeviceError};

use crate::group::JoinedSink;

/// The most bytes of data in flight between a device and the engine: about 80 ms of the packed
/// test pattern at 100 MS/s on 32 channels (8 bytes an edge), so that an engine that is away for
/// tens of milliseconds does not stall the device's reads. One delivery larger than this is
/// still taken, alone.
pub const QUEUE_BYTES: usize = 64 << 20;

/// What a device delivered, owned so it can cross threads.
pub enum Delivery {
    Begin {
        channels: Vec<ChannelInfo>,
        initial: Vec<Level>,
        sample_rate_hz: f64,
    },
    Packed {
        start: Sample,
        unit_size: usize,
        data: Vec<u8>,
        bits: Vec<u32>,
    },
    Bits {
        slot: usize,
        start: Sample,
        words: Vec<u64>,
        count: u64,
    },
    Transitions {
        slot: usize,
        edges: Vec<Sample>,
    },
    Advance {
        end: Sample,
    },
    Note(Note),
    /// The sample the hardware trigger fired at (time 0).
    Trigger(Sample),
    /// Samples the device lost, before the data that reaches past them.
    Gap {
        at: Sample,
        samples: u64,
        /// The slots of the device that lost them, when several devices go into the capture.
        slots: Option<Range<usize>>,
    },
}

impl Delivery {
    /// The bytes of data it holds, for the queue's bound; a message has a floor of 64.
    fn weight(&self) -> usize {
        64 + match self {
            Delivery::Packed { data, bits, .. } => data.len() + 4 * bits.len(),
            Delivery::Bits { words, .. } => 8 * words.len(),
            Delivery::Transitions { edges, .. } => 8 * edges.len(),
            Delivery::Begin { .. }
            | Delivery::Advance { .. }
            | Delivery::Note(_)
            | Delivery::Trigger(_)
            | Delivery::Gap { .. } => 0,
        }
    }

    /// Writes a data delivery into `store` (the others are not for it).
    pub fn apply(self, store: &mut CaptureStore) -> StoreResult<()> {
        match self {
            Delivery::Packed { start, unit_size, data, bits } => {
                store.push_packed(start, unit_size, &data, &bits)
            }
            Delivery::Bits { slot, start, words, count } => store.push_bits(slot, start, &words, count),
            Delivery::Transitions { slot, edges } => store.push_edges(slot, &edges),
            Delivery::Advance { end } => store.advance_to(end),
            Delivery::Begin { .. } | Delivery::Note(_) | Delivery::Trigger(_) | Delivery::Gap { .. } => {
                Ok(())
            }
        }
    }
}

struct Queue {
    items: VecDeque<(Delivery, usize)>,
    bytes: usize,
    /// The device side was dropped: what is queued is the last.
    sender_gone: bool,
    /// The engine side was dropped: the capture is gone.
    receiver_gone: bool,
}

struct Shared {
    queue: Mutex<Queue>,
    /// Signalled when something was queued or the sender went.
    arrived: Condvar,
    /// Signalled when something was taken or the receiver went.
    room: Condvar,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Queue> {
        self.queue.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

/// The device side of the relay.
pub struct RelaySink {
    shared: Arc<Shared>,
    limit: usize,
}

/// The engine side of the relay: what the device delivered, in order.
pub struct Feed {
    shared: Arc<Shared>,
}

pub fn relay() -> (RelaySink, Feed) {
    relay_with(QUEUE_BYTES)
}

/// A relay that holds at most `limit` bytes in flight.
pub fn relay_with(limit: usize) -> (RelaySink, Feed) {
    let shared = Arc::new(Shared {
        queue: Mutex::new(Queue {
            items: VecDeque::new(),
            bytes: 0,
            sender_gone: false,
            receiver_gone: false,
        }),
        arrived: Condvar::new(),
        room: Condvar::new(),
    });
    (RelaySink { shared: shared.clone(), limit }, Feed { shared })
}

impl RelaySink {
    fn send(&self, d: Delivery) -> Result<(), DeviceError> {
        let closed = || DeviceError::new("The capture was closed while the device was sending.");
        let weight = d.weight();
        let mut q = self.shared.lock();
        // a full queue waits for the engine; a closed one means the capture is gone
        while !q.receiver_gone && !q.items.is_empty() && q.bytes + weight > self.limit {
            q = self.shared.room.wait(q).unwrap_or_else(std::sync::PoisonError::into_inner);
        }
        if q.receiver_gone {
            return Err(closed());
        }
        q.bytes += weight;
        q.items.push_back((d, weight));
        drop(q);
        self.shared.arrived.notify_one();
        Ok(())
    }
}

impl Drop for RelaySink {
    fn drop(&mut self) {
        self.shared.lock().sender_gone = true;
        self.shared.arrived.notify_all();
    }
}

impl Feed {
    fn take(q: &mut Queue) -> Option<Delivery> {
        let (d, weight) = q.items.pop_front()?;
        q.bytes -= weight;
        Some(d)
    }

    /// The next delivery if one is waiting; `Disconnected` once the device is done and
    /// everything it delivered was taken.
    pub fn try_recv(&self) -> Result<Delivery, TryRecvError> {
        let mut q = self.shared.lock();
        match Self::take(&mut q) {
            Some(d) => {
                drop(q);
                self.shared.room.notify_one();
                Ok(d)
            }
            None if q.sender_gone => Err(TryRecvError::Disconnected),
            None => Err(TryRecvError::Empty),
        }
    }

    /// Waits up to `wait` for the next delivery.
    pub fn recv_timeout(&self, wait: Duration) -> Result<Delivery, RecvTimeoutError> {
        let until = Instant::now() + wait;
        let mut q = self.shared.lock();
        loop {
            if let Some(d) = Self::take(&mut q) {
                drop(q);
                self.shared.room.notify_one();
                return Ok(d);
            }
            if q.sender_gone {
                return Err(RecvTimeoutError::Disconnected);
            }
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(RecvTimeoutError::Timeout);
            }
            q = self
                .shared
                .arrived
                .wait_timeout(q, left)
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .0;
        }
    }
}

impl Drop for Feed {
    fn drop(&mut self) {
        self.shared.lock().receiver_gone = true;
        self.shared.room.notify_all();
    }
}

impl BlockSink for RelaySink {
    fn begin(
        &mut self,
        channels: &[ChannelInfo],
        initial: &[Level],
        sample_rate_hz: f64,
    ) -> Result<(), DeviceError> {
        self.send(Delivery::Begin { channels: channels.to_vec(), initial: initial.to_vec(), sample_rate_hz })
    }

    fn block(&mut self, b: Block<'_>) -> Result<(), DeviceError> {
        self.send(match b {
            Block::Packed { start, unit_size, data, bits } => {
                Delivery::Packed { start, unit_size, data: data.to_vec(), bits: bits.to_vec() }
            }
            Block::Bits { slot, start, words, count } => {
                Delivery::Bits { slot, start, words: words.to_vec(), count }
            }
            // a tile without edges on a channel needs no message: the next advance covers it
            Block::Transitions { edges: [], .. } => return Ok(()),
            Block::Transitions { slot, edges } => Delivery::Transitions { slot, edges: edges.to_vec() },
            Block::Advance { end } => Delivery::Advance { end },
        })
    }

    fn note(&mut self, note: Note) {
        let _ = self.send(Delivery::Note(note));
    }

    fn trigger(&mut self, at: Sample) {
        let _ = self.send(Delivery::Trigger(at));
    }

    fn gap(&mut self, at: Sample, samples: u64) {
        let _ = self.send(Delivery::Gap { at, samples, slots: None });
    }
}

impl JoinedSink for RelaySink {
    fn gap_of(&mut self, slots: Range<usize>, at: Sample, samples: u64) {
        let _ = self.send(Delivery::Gap { at, samples, slots: Some(slots) });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use logica_core::capture::NoteLevel;
    use std::sync::Arc;

    #[test]
    fn deliveries_rebuild_the_device_data() {
        let (mut sink, rx) = relay();
        let ch = |i| ChannelInfo {
            index: i,
            name: format!("CH{i}"),
            colour: None,
            enabled: true,
            threshold_volts: None,
        };
        sink.begin(&[ch(0), ch(2)], &[Level::Low, Level::High], 1e6).unwrap();
        sink.block(Block::Transitions { slot: 0, edges: &[3, 8] }).unwrap();
        sink.block(Block::Transitions { slot: 1, edges: &[] }).unwrap();
        sink.block(Block::Advance { end: 10 }).unwrap();
        sink.block(Block::Bits { slot: 1, start: 10, words: &[0], count: 6 }).unwrap();
        sink.block(Block::Packed { start: 10, unit_size: 1, data: &[1; 6], bits: &[0, 1] }).unwrap();
        sink.note(Note { level: NoteLevel::Info, message: "n".into() });
        sink.gap(20, 7);
        sink.gap_of(1..2, 30, 1);
        drop(sink);
        let all: Vec<Delivery> = std::iter::from_fn(|| rx.try_recv().ok()).collect();
        assert!(matches!(&all[0], Delivery::Begin { channels, .. } if channels.len() == 2));
        assert_eq!(all.len(), 8, "the empty edge list is not sent");
        assert!(matches!(all[6], Delivery::Gap { at: 20, samples: 7, slots: None }), "in its turn");
        assert!(matches!(&all[7], Delivery::Gap { slots: Some(of), .. } if *of == (1..2)));
        let mut store = CaptureStore::new(
            &[Level::Low, Level::High],
            Arc::new(logica_core::io::MemFile::new()),
            16,
            1 << 20,
        );
        let mut it = all.into_iter().skip(1);
        for d in it.by_ref().take(3) {
            d.apply(&mut store).unwrap();
        }
        store.advance_to(16).unwrap();
        assert_eq!(store.edges_in(0, 0, 16).unwrap(), vec![3, 8]);
        assert_eq!(store.edges_in(1, 0, 16).unwrap(), vec![10], "high, then six low samples");
    }

    fn edges(n: usize) -> Block<'static> {
        Block::Transitions { slot: 0, edges: Box::leak(vec![1; n].into_boxed_slice()) }
    }

    #[test]
    fn the_queue_holds_bytes_not_a_count_of_deliveries() {
        // 1,000 small deliveries fit where the old count of 256 held four times fewer
        let (mut sink, rx) = relay_with(1 << 20);
        for _ in 0..1_000 {
            sink.block(Block::Advance { end: 1 }).unwrap();
        }
        let mut n = 0;
        while rx.try_recv().is_ok() {
            n += 1;
        }
        assert_eq!(n, 1_000);
    }

    #[test]
    fn a_full_queue_makes_the_device_wait_until_the_engine_takes() {
        let (mut sink, rx) = relay_with(2_000);
        let sent = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let counted = sent.clone();
        // 100 edges are 800 bytes and a message: two fit, the third waits
        let device = std::thread::spawn(move || {
            for _ in 0..4 {
                sink.block(edges(100)).unwrap();
                counted.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            }
        });
        let waited = Instant::now();
        while sent.load(std::sync::atomic::Ordering::SeqCst) < 2 {
            assert!(waited.elapsed() < Duration::from_secs(5));
            std::thread::yield_now();
        }
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(sent.load(std::sync::atomic::Ordering::SeqCst), 2, "the bound holds the third back");
        let mut taken = 0;
        while taken < 4 {
            match rx.recv_timeout(Duration::from_secs(5)) {
                Ok(Delivery::Transitions { edges, .. }) => {
                    assert_eq!(edges.len(), 100);
                    taken += 1;
                }
                other => panic!("unexpected {:?}", other.map(|_| ())),
            }
        }
        device.join().unwrap();
        assert!(matches!(rx.try_recv(), Err(TryRecvError::Disconnected)), "done and drained");
    }

    #[test]
    fn a_delivery_over_the_bound_still_goes_through_alone() {
        let (mut sink, rx) = relay_with(100);
        sink.block(edges(1_000)).unwrap();
        assert!(matches!(rx.try_recv(), Ok(Delivery::Transitions { .. })));
        assert!(matches!(rx.try_recv(), Err(TryRecvError::Empty)), "the sender is still there");
    }

    #[test]
    fn a_device_waiting_on_a_full_queue_learns_the_capture_closed() {
        let (mut sink, rx) = relay_with(200);
        sink.block(edges(100)).unwrap();
        let device = std::thread::spawn(move || sink.block(edges(100)));
        std::thread::sleep(Duration::from_millis(50));
        drop(rx);
        let e = device.join().unwrap().unwrap_err();
        assert!(e.0.contains("closed"), "{e}");
    }

    #[test]
    fn the_engine_waits_for_a_delivery_and_times_out_without_one() {
        let (mut sink, rx) = relay();
        assert!(matches!(rx.recv_timeout(Duration::from_millis(10)), Err(RecvTimeoutError::Timeout)));
        let device = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(30));
            sink.block(Block::Advance { end: 5 }).unwrap();
        });
        assert!(matches!(rx.recv_timeout(Duration::from_secs(5)), Ok(Delivery::Advance { end: 5 })));
        device.join().unwrap();
        assert!(matches!(rx.recv_timeout(Duration::from_secs(5)), Err(RecvTimeoutError::Disconnected)));
    }

    #[test]
    fn a_closed_capture_stops_the_device() {
        let (mut sink, rx) = relay();
        drop(rx);
        let e = sink.block(Block::Advance { end: 1 }).unwrap_err();
        assert!(e.0.contains("closed"), "{e}");
    }
}
