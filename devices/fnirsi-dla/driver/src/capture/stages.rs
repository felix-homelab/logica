//! The intake of the stream as stages on threads of their own, so that a host core is not the
//! limit of the analyser's rate (#203):
//!
//! 1. the thread that reads the link copies each piece it gets into the first queue;
//! 2. `framing`: cuts the bytes into blocks and checks each block's checksum ([`Framer`]);
//! 3. `decoding`: decodes the blocks into runs, in order ([`Sequencer`]);
//! 4. `feeding`: turns the runs into each channel's edges and hands them to the engine's sink
//!    ([`Feeder`]).
//!
//! The queues between them are bounded in bytes, so a stage that is slow holds the one before
//! it back, and the reads of the link are held back last, when every queue is full. Nothing
//! changes order: a piece goes through the stages whole and in turn, so what the sink is given is
//! what [`Intake`](super::Intake) gives it on one thread, edge for edge. A failure of any stage
//! (the sink, a stream that cannot be read on, a panic) closes every queue, ends every thread
//! and is reported once, by the first stage that had it.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Condvar, Mutex, MutexGuard};

use logica_device::{BlockSink, DeviceError};
use logica_fnirsi_dla_protocol::packed::{
    Frame, Framer, Item, PackedError, ReadError, Sequencer, StartRule, Taken, Width,
};

use super::{Feeder, take};

/// Bytes each queue holds, about 16 ms of the stream at the planned 512 MB/s for the first two
/// and as much decoded for the third (a decoded run is more bytes than the sample it came from
/// when the signal is busy).
const PIECES_BYTES: usize = 8 << 20;
const FRAMES_BYTES: usize = 8 << 20;
const DECODED_BYTES: usize = 32 << 20;

/// A queue between two stages: bounded in bytes, in order, closed by the one that fills it and
/// aborted by whoever fails.
struct Queue<T> {
    state: Mutex<QueueState<T>>,
    /// Space was made, or the queue was aborted.
    space: Condvar,
    /// Something was put in, or the queue was closed or aborted.
    items: Condvar,
    capacity: usize,
}

struct QueueState<T> {
    items: VecDeque<(T, usize)>,
    bytes: usize,
    closed: bool,
    aborted: bool,
}

impl<T> Queue<T> {
    fn new(capacity: usize) -> Self {
        Self {
            state: Mutex::new(QueueState { items: VecDeque::new(), bytes: 0, closed: false, aborted: false }),
            space: Condvar::new(),
            items: Condvar::new(),
            capacity,
        }
    }

    fn lock(&self) -> MutexGuard<'_, QueueState<T>> {
        // a stage that panicked is reported by its join; the queue's data is still whole
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Puts `item` of `size` bytes in, waiting while the queue is full (an item larger than the
    /// whole queue goes in when it is empty). False when the queue was aborted: the item is
    /// dropped.
    fn push(&self, item: T, size: usize) -> bool {
        let mut state = self.lock();
        while !state.aborted && state.bytes > 0 && state.bytes + size > self.capacity {
            state = self.space.wait(state).unwrap_or_else(std::sync::PoisonError::into_inner);
        }
        if state.aborted {
            return false;
        }
        state.bytes += size;
        state.items.push_back((item, size));
        self.items.notify_one();
        true
    }

    /// The next item, waiting for one. `None` once the queue is closed and empty, or aborted.
    fn pop(&self) -> Option<T> {
        let mut state = self.lock();
        loop {
            if state.aborted {
                return None;
            }
            if let Some((item, size)) = state.items.pop_front() {
                state.bytes -= size;
                self.space.notify_one();
                return Some(item);
            }
            if state.closed {
                return None;
            }
            state = self.items.wait(state).unwrap_or_else(std::sync::PoisonError::into_inner);
        }
    }

    /// No more items will come: the reader takes what is in the queue and then ends.
    fn close(&self) {
        self.lock().closed = true;
        self.items.notify_all();
    }

    /// Drops what is in the queue and ends both sides.
    fn abort(&self) {
        let mut state = self.lock();
        state.aborted = true;
        state.items.clear();
        state.bytes = 0;
        drop(state);
        self.space.notify_all();
        self.items.notify_all();
    }
}

/// Buffers that go back for the next piece, so that a busy stream does not allocate.
struct Pool<T>(Mutex<Vec<T>>);

impl<T> Pool<T> {
    const fn new() -> Self {
        Self(Mutex::new(Vec::new()))
    }
    fn take(&self) -> Option<T> {
        self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner).pop()
    }
    fn give(&self, item: T) {
        let mut pool = self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if pool.len() < 16 {
            pool.push(item);
        }
    }
}

/// What the decoding stage found in a piece, in the order of the stream. The runs of a block
/// are kept as a value and a count less one and start at the block's first sample, so a decoded
/// sample costs eight bytes.
enum Event {
    /// A block that was taken, with the next `runs` runs of the piece.
    Block {
        taken: Taken,
        runs: usize,
    },
    Skipped {
        bytes: u64,
    },
    Refused(PackedError),
    /// The stream cannot be read on.
    Failed(ReadError),
}

#[derive(Default)]
struct Decoded {
    runs: Vec<(u32, u32)>,
    events: Vec<Event>,
}

impl Decoded {
    fn size(&self) -> usize {
        self.runs.len() * size_of::<(u32, u32)>() + self.events.len() * size_of::<Event>()
    }
}

/// What the stages share.
struct Shared {
    pieces: Queue<Vec<u8>>,
    frames: Queue<Vec<Frame>>,
    decoded: Queue<Decoded>,
    spare_pieces: Pool<Vec<u8>>,
    spare_frames: Pool<Vec<Frame>>,
    spare_decoded: Pool<Decoded>,
    /// The first failure of any stage.
    error: Mutex<Option<DeviceError>>,
    /// Every sample asked for came.
    done: AtomicBool,
    /// The capture has begun: a first sample came.
    started: AtomicBool,
    /// Pieces given to the stages, and pieces the feeder has finished.
    given: AtomicU64,
    finished: AtomicU64,
}

impl Shared {
    fn new() -> Self {
        Self {
            pieces: Queue::new(PIECES_BYTES),
            frames: Queue::new(FRAMES_BYTES),
            decoded: Queue::new(DECODED_BYTES),
            spare_pieces: Pool::new(),
            spare_frames: Pool::new(),
            spare_decoded: Pool::new(),
            error: Mutex::new(None),
            done: AtomicBool::new(false),
            started: AtomicBool::new(false),
            given: AtomicU64::new(0),
            finished: AtomicU64::new(0),
        }
    }

    /// Ends every stage at once, dropping what is queued.
    fn abort(&self) {
        self.pieces.abort();
        self.frames.abort();
        self.decoded.abort();
    }

    fn fail(&self, error: DeviceError) {
        self.error.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get_or_insert(error);
        self.abort();
    }

    fn aborted(&self) -> bool {
        self.pieces.lock().aborted
    }
}

/// Ends the stages when its thread does, even by a panic, so that no other thread waits for it
/// for ever.
struct Ends<'a>(&'a Shared);

impl Drop for Ends<'_> {
    fn drop(&mut self) {
        if std::thread::panicking() {
            self.0.abort();
        }
    }
}

/// What the thread that reads the link works with: gives pieces of the stream to the stages and
/// asks how they are doing.
pub struct Feed<'a>(&'a Shared);

impl Feed<'_> {
    /// Copies `piece` into the first queue, waiting while the stages are behind. False when the
    /// stages ended (a failure): reading should stop and the failure is in the outcome.
    pub fn push(&self, piece: &[u8]) -> bool {
        let mut bytes = self.0.spare_pieces.take().unwrap_or_default();
        bytes.clear();
        bytes.extend_from_slice(piece);
        let size = bytes.len();
        let taken = self.0.pieces.push(bytes, size);
        if taken {
            self.0.given.fetch_add(1, Ordering::AcqRel);
        }
        taken
    }

    /// Waits until the stages have finished every piece given so far (or ended), so that
    /// [`Feed::done`] and [`Feed::started`] say how things are: for a read that found the link
    /// quiet, which is when it matters.
    pub fn settle(&self) {
        while !self.aborted()
            && self.0.finished.load(Ordering::Acquire) < self.0.given.load(Ordering::Acquire)
        {
            std::thread::sleep(std::time::Duration::from_micros(200));
        }
    }

    /// Whether every sample asked for has been taken by the feeder (as of the last piece it
    /// finished).
    pub fn done(&self) -> bool {
        self.0.done.load(Ordering::Acquire)
    }

    /// Whether the capture's first sample has come.
    pub fn started(&self) -> bool {
        self.0.started.load(Ordering::Acquire)
    }

    /// Whether a stage failed or ended: nothing given to [`Feed::push`] is taken any more.
    pub fn aborted(&self) -> bool {
        self.0.aborted()
    }
}

/// What is left when the stages have ended.
pub struct Outcome {
    pub feeder: Feeder,
    /// Whether the trigger's block came.
    pub fired: bool,
    /// The first stage failure: the sink's, or a stream that could not be read on.
    pub error: Option<DeviceError>,
}

fn spawn<'scope, 'env>(
    scope: &'scope std::thread::Scope<'scope, 'env>,
    name: &str,
    work: impl FnOnce() + Send + 'scope,
) -> Result<(), DeviceError> {
    std::thread::Builder::new()
        .name(name.to_string())
        .spawn_scoped(scope, work)
        .map(drop)
        .map_err(|e| DeviceError::new(format!("The intake could not start a thread: {e}")))
}

/// Runs the stages on threads of their own while `drive` (on this thread) reads the link and
/// gives pieces to the [`Feed`]; then lets the stages take what is queued and ends them.
/// What `feeder` gathers goes to `sink` from the feeding stage's thread.
pub fn run<R>(
    width: Width,
    rule: StartRule,
    feeder: Feeder,
    sink: &mut dyn BlockSink,
    drive: impl FnOnce(&Feed<'_>) -> R,
) -> (R, Outcome) {
    run_with(Sequencer::with_start(width, rule), feeder, sink, drive)
}

/// [`run`] with the sequencer that decodes the blocks: for a design whose blocks need one that is
/// told of them ([`Sequencer::reading_changes`]).
pub fn run_with<R>(
    sequencer: Sequencer,
    feeder: Feeder,
    sink: &mut dyn BlockSink,
    drive: impl FnOnce(&Feed<'_>) -> R,
) -> (R, Outcome) {
    let shared = Shared::new();
    let shared = &shared;
    let mut feeder = feeder.awaiting_start();
    let mut fired = false;
    let result = std::thread::scope(|scope| {
        let (feeder, fired) = (&mut feeder, &mut fired);
        let started = spawn(scope, "dla-framing", move || framing(shared))
            .and_then(|()| spawn(scope, "dla-decoding", move || decoding(shared, sequencer)))
            .and_then(|()| spawn(scope, "dla-feeding", move || feeding(shared, feeder, fired, sink)));
        if let Err(error) = started {
            // the stages that did start end at once; the failure is the outcome's
            shared.fail(error);
        }
        // however `drive` ends, the stages are told that no more comes
        struct Closes<'a>(&'a Shared);
        impl Drop for Closes<'_> {
            fn drop(&mut self) {
                if std::thread::panicking() {
                    self.0.abort();
                }
                self.0.pieces.close();
            }
        }
        let _closes = Closes(shared);
        drive(&Feed(shared))
    });
    let error = shared.error.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
    (result, Outcome { feeder, fired, error })
}

/// Stage 1: bytes to blocks.
fn framing(shared: &Shared) {
    let _ends = Ends(shared);
    let mut framer = Framer::new();
    while let Some(piece) = shared.pieces.pop() {
        let mut frames = shared.spare_frames.take().unwrap_or_default();
        frames.clear();
        framer.push(&piece, &mut |frame| frames.push(frame));
        shared.spare_pieces.give(piece);
        let size = frames.len() * size_of::<Frame>();
        if !shared.frames.push(frames, size) {
            return;
        }
    }
    shared.frames.close();
}

/// Stage 2: blocks to runs.
fn decoding(shared: &Shared, mut sequencer: Sequencer) {
    let _ends = Ends(shared);
    while let Some(mut frames) = shared.frames.pop() {
        let mut decoded = shared.spare_decoded.take().unwrap_or_default();
        decoded.runs.clear();
        decoded.events.clear();
        let mut taken_runs = 0;
        let mut failed = None;
        for frame in frames.drain(..) {
            let result = sequencer.frame(&frame, &mut |item| match item {
                Item::Run(run) => {
                    // a run's count is one more than the token says, at most 2^32
                    #[allow(clippy::cast_possible_truncation)]
                    decoded.runs.push((run.value, (run.count - 1) as u32));
                }
                Item::Block(taken) => {
                    let runs = decoded.runs.len() - taken_runs;
                    taken_runs = decoded.runs.len();
                    decoded.events.push(Event::Block { taken, runs });
                }
                Item::Skipped { bytes } => decoded.events.push(Event::Skipped { bytes }),
                Item::Refused(error) => decoded.events.push(Event::Refused(error)),
            });
            if let Err(error) = result {
                failed = Some(error);
                break;
            }
        }
        shared.spare_frames.give(frames);
        if let Some(error) = failed {
            decoded.events.push(Event::Failed(error));
        }
        let size = decoded.size();
        let pushed = shared.decoded.push(decoded, size);
        if failed.is_some() {
            // what was read before it goes on to the feeder; nothing more is read
            shared.decoded.close();
            shared.pieces.abort();
            shared.frames.abort();
            return;
        }
        if !pushed {
            return;
        }
    }
    shared.decoded.close();
}

/// Stage 3: runs to each channel's edges, handed to the sink.
fn feeding(shared: &Shared, feeder: &mut Feeder, fired: &mut bool, sink: &mut dyn BlockSink) {
    let _ends = Ends(shared);
    'pieces: while let Some(mut decoded) = shared.decoded.pop() {
        let mut failed: Option<DeviceError> = None;
        let mut next = 0;
        for event in decoded.events.drain(..) {
            match event {
                Event::Block { taken, runs } => {
                    if failed.is_none() && !feeder.done() {
                        failed = feeder.block(taken.first, &decoded.runs[next..next + runs], sink).err();
                    }
                    next += runs;
                    // a block that completed the capture says no more, but for the trigger it holds
                    if failed.is_none() && (!feeder.done() || (taken.trigger && !*fired)) {
                        failed = take(feeder, fired, &taken, sink).err();
                    }
                }
                Event::Skipped { bytes } => {
                    if failed.is_none() && !feeder.done() {
                        feeder.skipped(bytes);
                    }
                }
                Event::Refused(error) => {
                    if failed.is_none() && !feeder.done() {
                        feeder.refused(&error);
                    }
                }
                Event::Failed(error) => {
                    failed.get_or_insert_with(|| {
                        DeviceError::new(format!(
                            "The stream from the analyser could not be read on: {error}"
                        ))
                    });
                }
            }
        }
        decoded.runs.clear();
        shared.spare_decoded.give(decoded);
        let sent = match failed {
            Some(error) => {
                let _ = feeder.send(sink);
                Err(error)
            }
            None => feeder.send(sink),
        };
        shared.started.store(feeder.base().is_some(), Ordering::Release);
        shared.done.store(feeder.done(), Ordering::Release);
        shared.finished.fetch_add(1, Ordering::AcqRel);
        if let Err(error) = sent {
            shared.fail(error);
            break 'pieces;
        }
    }
}
