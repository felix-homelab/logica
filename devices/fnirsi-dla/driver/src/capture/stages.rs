//! The intake of the stream as stages on threads of their own, so that a host core is not the
//! limit of the analyser's rate (#203):
//!
//! 1. the thread that reads the link copies each piece it gets into the first queue;
//! 2. `framing`: cuts the bytes into blocks and checks each block's checksum ([`Framer`]);
//! 3. `decoding`: decodes the blocks into runs, in order ([`Sequencer`]); the samples of a busy
//!    block (plain, or dense changes) become words instead ([`Sequencer::frame_words`]);
//! 4. `feeding`: turns runs and samples into each channel's edges or bits and hands them to the
//!    engine's sink ([`Feeder`]).
//!
//! The queues between them are bounded in bytes, so a stage that is slow holds the one before
//! it back, and the reads of the link are held back last, when every queue is full. Nothing
//! changes order: a piece goes through the stages whole and in turn, so what the sink is given is
//! what [`Intake`](super::Intake) gives it on one thread, edge for edge. A failure of any stage
//! (the sink, a stream that cannot be read on, a panic) closes every queue, ends every thread
//! and is reported once, by the first stage that had it.

use std::cell::Cell;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use logica_device::{BlockSink, DeviceError};
use logica_fnirsi_dla_protocol::packed::{
    Ahead, Frame, Framer, Item, PackedError, ReadError, Sequencer, StartRule, Taken, Width, holds_changes,
};

use super::flow::{Flow, Kinds, LinkFlow, QueueFlow};
use super::{Feeder, take};

/// Bytes each queue holds, about 16 ms of the stream at the planned 512 MB/s for the first two
/// and as much decoded for the third (a decoded run is more bytes than the sample it came from
/// when the signal is busy).
const PIECES_BYTES: usize = 8 << 20;
const FRAMES_BYTES: usize = 8 << 20;
const DECODED_BYTES: usize = 32 << 20;
/// What the first stage takes at once: it wakes when this much came, or after [`GATHER`] with
/// less. On macOS a read of the link is 4 KiB, 60,000 a second at 250 MB/s, and a wake for each in
/// every stage was a third to a half of the intake's processor time.
const ENOUGH_BYTES: usize = 256 << 10;
/// The longest a piece waits for others: at the rates where the time counts and not
/// [`ENOUGH_BYTES`], the first queue holds much more than comes in it.
const GATHER: Duration = Duration::from_millis(4);

/// A queue between two stages: bounded in bytes, in order, closed by the one that fills it and
/// aborted by whoever fails.
struct Queue<T> {
    state: Mutex<QueueState<T>>,
    /// Space was made, or the queue was aborted.
    space: Condvar,
    /// Something was put in, or the queue was closed or aborted.
    items: Condvar,
}

struct QueueState<T> {
    items: VecDeque<(T, usize)>,
    bytes: usize,
    closed: bool,
    aborted: bool,
    /// Something was put in: what is waited for before that is the capture's start.
    begun: bool,
    /// How many bytes must be in the queue for an item put in to wake the one that empties it.
    wakes_at: usize,
    /// How the queue did, with its capacity.
    flow: QueueFlow,
}

impl<T> Queue<T> {
    fn new(capacity: usize) -> Self {
        Self {
            state: Mutex::new(QueueState {
                items: VecDeque::new(),
                bytes: 0,
                closed: false,
                aborted: false,
                begun: false,
                wakes_at: 0,
                flow: QueueFlow { capacity, ..QueueFlow::default() },
            }),
            space: Condvar::new(),
            items: Condvar::new(),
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
        let mut since = None;
        while !state.aborted && state.bytes > 0 && state.bytes + size > state.flow.capacity {
            since.get_or_insert_with(Instant::now);
            state = self.space.wait(state).unwrap_or_else(std::sync::PoisonError::into_inner);
        }
        if let Some(since) = since {
            state.flow.full.add(since.elapsed());
        }
        if state.aborted {
            return false;
        }
        state.begun = true;
        state.bytes += size;
        state.flow.most = state.flow.most.max(state.bytes);
        state.items.push_back((item, size));
        if state.bytes >= state.wakes_at {
            self.items.notify_one();
        }
        true
    }

    /// Moves items into `taken` (which is empty) until they are `enough` bytes or the queue is
    /// empty. It waits for that many, but no longer than `within` when something is there, so
    /// that small items are not a wake each; on a quiet link the first item wakes it. False once
    /// the queue is closed and empty, or aborted.
    fn pop_many(&self, enough: usize, within: Duration, taken: &mut Vec<T>) -> bool {
        let began = Instant::now();
        let mut waited = false;
        let mut state = self.lock();
        while !state.aborted && !state.closed && state.bytes < enough {
            let left = within.saturating_sub(began.elapsed());
            if left.is_zero() && !state.items.is_empty() {
                break;
            }
            // the wait for the first item is the capture's start
            waited |= state.begun;
            state.wakes_at = if left.is_zero() { 0 } else { enough };
            state = if left.is_zero() {
                self.items.wait(state).unwrap_or_else(std::sync::PoisonError::into_inner)
            } else {
                self.items.wait_timeout(state, left).unwrap_or_else(std::sync::PoisonError::into_inner).0
            };
            state.wakes_at = 0;
        }
        let mut bytes = 0;
        while bytes < enough
            && let Some((item, size)) = state.items.pop_front()
        {
            bytes += size;
            taken.push(item);
        }
        state.bytes -= bytes;
        // (a wait for the end finds none, and an aborted queue holds none)
        if waited && !taken.is_empty() {
            state.flow.empty.add(began.elapsed());
        }
        self.space.notify_one();
        !taken.is_empty()
    }

    /// The next item, waiting for one. `None` once the queue is closed and empty, or aborted.
    fn pop(&self) -> Option<T> {
        let mut state = self.lock();
        // the wait for the first item is the capture's start, and one for the end finds none
        let mut since: Option<Instant> = None;
        loop {
            if state.aborted {
                return None;
            }
            if let Some((item, size)) = state.items.pop_front() {
                state.bytes -= size;
                if let Some(since) = since {
                    state.flow.empty.add(since.elapsed());
                }
                self.space.notify_one();
                return Some(item);
            }
            if state.closed {
                return None;
            }
            if state.begun {
                since.get_or_insert_with(Instant::now);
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

/// Buffers that go back for the next piece, so that a busy stream does not allocate: `most` at
/// most.
struct Pool<T> {
    spare: Mutex<Vec<T>>,
    most: usize,
}

impl<T> Pool<T> {
    const fn new(most: usize) -> Self {
        Self { spare: Mutex::new(Vec::new()), most }
    }
    fn take(&self) -> Option<T> {
        self.spare.lock().unwrap_or_else(std::sync::PoisonError::into_inner).pop()
    }
    fn give(&self, item: T) {
        let mut pool = self.spare.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if pool.len() < self.most {
            pool.push(item);
        }
    }
}

/// What the decoding stage found in a piece, in the order of the stream. The runs of a block
/// are kept as a value and a count less one and start at the block's first sample, so a decoded
/// sample costs eight bytes.
enum Event {
    /// A block that was taken.
    Block {
        taken: Taken,
        held: Held,
    },
    Skipped {
        bytes: u64,
    },
    Refused(PackedError),
    /// The stream cannot be read on.
    Failed(ReadError),
}

/// Where the samples of a block that was taken are.
enum Held {
    /// The next so many runs of the piece.
    Runs(usize),
    /// The next so many words of the piece: a plain block or a dense block of changes.
    Words(usize),
}

#[derive(Default)]
struct Decoded {
    runs: Vec<(u32, u32)>,
    /// The samples of busy blocks, as a plain block holds them.
    words: Vec<u32>,
    events: Vec<Event>,
    /// The pieces it came from.
    pieces: u64,
}

impl Decoded {
    fn size(&self) -> usize {
        self.runs.len() * size_of::<(u32, u32)>()
            + self.words.len() * size_of::<u32>()
            + self.events.len() * size_of::<Event>()
    }
}

/// What the stages share.
struct Shared {
    pieces: Queue<Vec<u8>>,
    /// With how many pieces they came from.
    frames: Queue<(Vec<Frame>, u64)>,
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
    /// The kinds of blocks the decoding stage was given.
    kinds: Mutex<Kinds>,
}

impl Shared {
    fn new() -> Self {
        Self {
            pieces: Queue::new(PIECES_BYTES),
            frames: Queue::new(FRAMES_BYTES),
            decoded: Queue::new(DECODED_BYTES),
            // several times what the first stage takes at once, in reads of 4 KiB
            spare_pieces: Pool::new(256),
            spare_frames: Pool::new(16),
            spare_decoded: Pool::new(16),
            error: Mutex::new(None),
            done: AtomicBool::new(false),
            started: AtomicBool::new(false),
            given: AtomicU64::new(0),
            finished: AtomicU64::new(0),
            kinds: Mutex::new(Kinds::default()),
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
pub struct Feed<'a>(&'a Shared, Cell<LinkFlow>);

impl Feed<'_> {
    /// Copies `piece` into the first queue, waiting while the stages are behind. False when the
    /// stages ended (a failure): reading should stop and the failure is in the outcome.
    pub fn push(&self, piece: &[u8]) -> bool {
        let mut link = self.1.get();
        link.arrived(Instant::now(), piece.len());
        self.1.set(link);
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
        #[cfg(test)]
        let mut moved = (0, Instant::now());
        while !self.aborted()
            && self.0.finished.load(Ordering::Acquire) < self.0.given.load(Ordering::Acquire)
        {
            // in the tests stages that stand still fail, and do not hang
            #[cfg(test)]
            {
                let finished = self.0.finished.load(Ordering::Acquire);
                if finished != moved.0 {
                    moved = (finished, Instant::now());
                }
                let given = self.0.given.load(Ordering::Acquire);
                assert!(
                    moved.1.elapsed() < tests::HUNG,
                    "the stages stand still: {finished} of {given} pieces are finished"
                );
            }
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
    /// How the stages did.
    pub flow: Flow,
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
    let width = sequencer.width();
    let shared = Shared::new();
    let shared = &shared;
    let mut feeder = feeder.awaiting_start();
    let mut fired = false;
    let (result, link) = std::thread::scope(|scope| {
        let (feeder, fired) = (&mut feeder, &mut fired);
        let started = spawn(scope, "dla-framing", move || framing(shared))
            .and_then(|()| spawn(scope, "dla-decoding", move || decoding(shared, sequencer)))
            .and_then(|()| spawn(scope, "dla-feeding", move || feeding(shared, width, feeder, fired, sink)));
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
        let feed = Feed(shared, Cell::default());
        // from here to the end of the reading, however it ends
        let _in_time = logica_device::realtime::stream();
        (drive(&feed), feed.1.get())
    });
    let queues = [shared.pieces.lock().flow, shared.frames.lock().flow, shared.decoded.lock().flow];
    let kinds = *shared.kinds.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let flow = Flow { kinds, ..Flow::new(link, queues, Instant::now()) };
    let error = shared.error.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
    (result, Outcome { feeder, fired, error, flow })
}

/// Stage 1: bytes to blocks.
fn framing(shared: &Shared) {
    let _ends = Ends(shared);
    let mut framer = Framer::with_checksum(crc32fast::hash);
    let mut pieces = Vec::new();
    while shared.pieces.pop_many(ENOUGH_BYTES, GATHER, &mut pieces) {
        let mut frames = shared.spare_frames.take().unwrap_or_default();
        frames.clear();
        let count = pieces.len() as u64;
        for piece in pieces.drain(..) {
            framer.push(&piece, &mut |frame| frames.push(frame));
            shared.spare_pieces.give(piece);
        }
        let size = frames.len() * size_of::<Frame>();
        if !shared.frames.push((frames, count), size) {
            return;
        }
    }
    shared.frames.close();
}

/// Blocks of changes in a batch from which half of them are read on a thread of their own: a busy
/// stream's, whose reading takes more of a core than it has. Fewer are not worth a thread.
const SPLIT_AT: usize = 64;
/// Blocks read ahead at once at most (each takes 8 KiB when read).
const AHEAD_AT_ONCE: usize = 512;

/// Reads the blocks of changes among `frames` into `ahead`, one place for each frame, in two
/// halves beside each other, or one after the other when no thread can be started. False when there
/// are too few to split, and nothing is read.
fn read_ahead(frames: &[Frame], width: Width, ahead: &mut Vec<Ahead>) -> bool {
    let thread = std::thread::Builder::new().name("dla-reading".to_string());
    read_ahead_on(thread, frames, width, ahead)
}

/// [`read_ahead`] with the thread that takes the second half.
fn read_ahead_on(
    thread: std::thread::Builder,
    frames: &[Frame],
    width: Width,
    ahead: &mut Vec<Ahead>,
) -> bool {
    let changes = |frame: &Frame| matches!(frame, Frame::Block(block) if holds_changes(block));
    if frames.iter().filter(|frame| changes(frame)).count() < SPLIT_AT {
        return false;
    }
    ahead.resize_with(ahead.len().max(frames.len()), Ahead::new);
    let read = |frames: &[Frame], ahead: &mut [Ahead]| {
        for (frame, ahead) in frames.iter().zip(ahead) {
            if let Frame::Block(block) = frame
                && holds_changes(block)
            {
                ahead.read(block, width);
            }
        }
    };
    let half = frames.len() / 2;
    let (first, second) = ahead.split_at_mut(half);
    let beside = std::thread::scope(|scope| {
        let beside = thread.spawn_scoped(scope, || read(&frames[half..], second)).is_ok();
        read(&frames[..half], first);
        beside
    });
    if !beside {
        read(&frames[half..], &mut ahead[half..]);
    }
    true
}

/// Stage 2: blocks to runs, but for busy blocks, whose samples go on as words.
fn decoding(shared: &Shared, mut sequencer: Sequencer) {
    let _ends = Ends(shared);
    let mut ahead = Vec::new();
    while let Some((mut frames, pieces)) = shared.frames.pop() {
        {
            let mut kinds = shared.kinds.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            for frame in &frames {
                if let Frame::Block(block) = frame {
                    kinds.count(block);
                }
            }
        }
        let mut decoded = shared.spare_decoded.take().unwrap_or_default();
        decoded.runs.clear();
        decoded.words.clear();
        decoded.events.clear();
        decoded.pieces = pieces;
        let mut taken_runs = 0;
        let mut failed = None;
        let mut read = false;
        for (number, frame) in frames.iter().enumerate() {
            let at = number % AHEAD_AT_ONCE;
            if at == 0 {
                let part = &frames[number..frames.len().min(number + AHEAD_AT_ONCE)];
                read = read_ahead(part, sequencer.width(), &mut ahead);
            }
            let read = match frame {
                Frame::Block(block) if read && holds_changes(block) => Some(&ahead[at]),
                _ => None,
            };
            let (words, mut block) = (decoded.words.len(), None);
            let result = sequencer.frame_ahead(frame, read, &mut decoded.words, &mut |item| match item {
                Item::Run(run) => {
                    // a run's count is one more than the token says, at most 2^32
                    #[allow(clippy::cast_possible_truncation)]
                    decoded.runs.push((run.value, (run.count - 1) as u32));
                }
                Item::Block(taken) => block = Some(taken),
                Item::Skipped { bytes } => decoded.events.push(Event::Skipped { bytes }),
                Item::Refused(error) => decoded.events.push(Event::Refused(error)),
                // no start asks for them yet (#509)
                Item::About(_) => {}
            });
            // the block comes after what was passed over before it
            if let Some(taken) = block {
                let held = if decoded.words.len() > words {
                    Held::Words(decoded.words.len() - words)
                } else {
                    let runs = decoded.runs.len() - taken_runs;
                    taken_runs = decoded.runs.len();
                    Held::Runs(runs)
                };
                decoded.events.push(Event::Block { taken, held });
            }
            if let Err(error) = result {
                failed = Some(error);
                break;
            }
        }
        frames.clear();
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
fn feeding(shared: &Shared, width: Width, feeder: &mut Feeder, fired: &mut bool, sink: &mut dyn BlockSink) {
    let _ends = Ends(shared);
    'pieces: while let Some(mut decoded) = shared.decoded.pop() {
        let mut failed: Option<DeviceError> = None;
        let (mut runs, mut words) = (&decoded.runs[..], &decoded.words[..]);
        for event in decoded.events.drain(..) {
            match event {
                Event::Block { taken, held } => {
                    let goes = failed.is_none() && !feeder.done();
                    if taken.trigger && !*fired {
                        feeder.trigger_block(taken.first);
                    }
                    if goes {
                        feeder.gap_before(&taken, sink);
                    }
                    let fed = match held {
                        Held::Runs(count) => {
                            let of_block;
                            (of_block, runs) = runs.split_at(count);
                            if goes { feeder.block(taken.first, of_block, sink) } else { Ok(()) }
                        }
                        Held::Words(count) => {
                            let of_block;
                            (of_block, words) = words.split_at(count);
                            if goes { feeder.words(width, &taken, of_block, sink) } else { Ok(()) }
                        }
                    };
                    failed = failed.or(fed.err());
                    // also of a block that completed the capture: samples dropped before it may be in it
                    if failed.is_none() && (goes || (taken.trigger && !*fired)) {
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
        let pieces = decoded.pieces;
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
        shared.finished.fetch_add(pieces, Ordering::AcqRel);
        if let Err(error) = sent {
            shared.fail(error);
            break 'pieces;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LATE: Duration = Duration::from_millis(100);
    /// Only a failure waits this long: no computer is so busy that a wake takes it.
    pub const HUNG: Duration = Duration::from_secs(10);
    /// A limit that is not what ends a wait here.
    const NEVER: Duration = Duration::from_secs(3_600);

    #[test]
    fn a_queue_that_is_full_or_empty_counts_who_waited_and_how_long() {
        let queue = Queue::new(10);
        std::thread::scope(|scope| {
            let reader = scope.spawn(|| {
                let mut got = Vec::new();
                std::thread::sleep(LATE);
                while let Some(item) = queue.pop() {
                    got.push(item);
                }
                got
            });
            assert!(queue.push(1, 6));
            // full until the reader comes
            assert!(queue.push(2, 6));
            // and empty until this comes
            std::thread::sleep(LATE);
            assert!(queue.push(3, 4));
            queue.close();
            assert_eq!(reader.join().unwrap(), [1, 2, 3]);
        });
        let flow = queue.lock().flow;
        assert_eq!((flow.capacity, flow.most), (10, 6));
        assert_eq!(flow.full.times, 1);
        assert!(flow.full.longest >= LATE / 2, "{flow:?}");
        assert!((1..=2).contains(&flow.empty.times), "{flow:?}");
        assert!(flow.empty.longest >= LATE / 2, "{flow:?}");
    }

    #[test]
    fn waiting_for_the_first_item_or_for_the_end_is_not_counted() {
        let queue: Queue<u8> = Queue::new(10);
        std::thread::scope(|scope| {
            let reader = scope.spawn(|| (queue.pop(), queue.pop()));
            std::thread::sleep(LATE);
            assert!(queue.push(1, 1));
            std::thread::sleep(LATE);
            queue.close();
            assert_eq!(reader.join().unwrap(), (Some(1), None));
        });
        assert_eq!(queue.lock().flow.empty.times, 0);
    }

    /// What one call takes on a thread of its own, and whether it says there may be more, while
    /// `meanwhile` runs on this one. A call that does not return fails.
    fn many(queue: &Queue<u8>, enough: usize, within: Duration, meanwhile: impl FnOnce()) -> (bool, Vec<u8>) {
        std::thread::scope(|scope| {
            let (tell, told) = std::sync::mpsc::channel();
            scope.spawn(move || {
                let mut taken = Vec::new();
                let more = queue.pop_many(enough, within, &mut taken);
                let _ = tell.send((more, taken));
            });
            meanwhile();
            told.recv_timeout(HUNG).unwrap_or_else(|_| {
                let held = queue.lock().bytes;
                queue.abort();
                panic!("the one that empties the queue was not woken: {held} bytes are in it")
            })
        })
    }

    #[test]
    fn many_items_are_taken_at_once_up_to_enough() {
        let queue: Queue<u8> = Queue::new(100);
        for item in 0..5 {
            assert!(queue.push(item, 4));
        }
        // whole items, so the last may reach over
        assert_eq!(many(&queue, 10, NEVER, || ()), (true, vec![0, 1, 2]));
        queue.close();
        assert_eq!(many(&queue, 10, NEVER, || ()), (true, vec![3, 4]));
        assert_eq!(many(&queue, 10, NEVER, || ()), (false, vec![]));
    }

    #[test]
    fn few_items_wait_for_more_but_not_for_long() {
        let queue: Queue<u8> = Queue::new(100);
        assert!(queue.push(1, 4));
        let since = Instant::now();
        assert_eq!(many(&queue, 10, LATE, || ()), (true, vec![1]));
        assert!(since.elapsed() >= LATE);
    }

    #[test]
    fn enough_items_the_end_and_a_failure_wake_at_once() {
        let later = |queue: &Queue<u8>, items: &[u8]| {
            for &item in items {
                std::thread::sleep(LATE / 10);
                assert!(queue.push(item, 4));
            }
        };
        let queue: Queue<u8> = Queue::new(100);
        assert_eq!(many(&queue, 10, NEVER, || later(&queue, &[1, 2, 3])), (true, vec![1, 2, 3]));
        let ends = || {
            later(&queue, &[4]);
            queue.close();
        };
        assert_eq!(many(&queue, 10, NEVER, ends), (true, vec![4]));
        let queue: Queue<u8> = Queue::new(100);
        let fails = || {
            later(&queue, &[1]);
            queue.abort();
        };
        assert_eq!(many(&queue, 10, NEVER, fails), (false, vec![]));
        assert!(!queue.push(2, 4));
    }

    #[test]
    fn on_a_quiet_queue_the_first_item_wakes() {
        let queue: Queue<u8> = Queue::new(100);
        let comes = || {
            // the time to wait for more is over by then
            std::thread::sleep(LATE);
            assert!(queue.push(1, 4));
        };
        assert_eq!(many(&queue, 10, Duration::ZERO, comes), (true, vec![1]));
    }

    #[test]
    fn a_thread_that_cannot_start_leaves_the_reading_to_this_one() {
        use logica_fnirsi_dla_protocol::packed::{ChangesEncoder, block_to_bytes};
        let mut encoder = ChangesEncoder::new(Width::W32, 1 << 17);
        let mut bytes = Vec::new();
        let mut out = |block: &_| bytes.extend_from_slice(&block_to_bytes(block));
        for word in 0..1_000_000u32 {
            encoder.push(word / 3, u64::from(word), &mut out);
        }
        encoder.finish(&mut out);
        let mut frames = Vec::new();
        Framer::with_checksum(crc32fast::hash).push(&bytes, &mut |frame| frames.push(frame));
        let changes = |frame: &&Frame| matches!(frame, Frame::Block(block) if holds_changes(block));
        assert_eq!(frames.iter().filter(changes).count(), frames.len(), "every block holds changes");
        assert!(frames.len() >= SPLIT_AT, "{} blocks are not split", frames.len());

        // a stack no computer has room for
        let none = || std::thread::Builder::new().stack_size(1 << (usize::BITS - 4));
        assert!(none().spawn(|| ()).is_err());
        let samples = |thread| {
            let mut ahead = Vec::new();
            assert!(read_ahead_on(thread, &frames, Width::W32, &mut ahead));
            let mut sequencer = Sequencer::with_start(Width::W32, StartRule::FromZero).reading_changes(true);
            let (mut words, mut runs) = (Vec::new(), Vec::new());
            for (frame, ahead) in frames.iter().zip(&ahead) {
                let mut keep = |item| {
                    if let Item::Run(run) = item {
                        runs.push((run.value, run.count));
                    }
                };
                sequencer.frame_ahead(frame, Some(ahead), &mut words, &mut keep).unwrap();
            }
            (words, runs)
        };
        let (beside, alone) = (samples(std::thread::Builder::new()), samples(none()));
        assert!(!beside.0.is_empty() || !beside.1.is_empty());
        assert_eq!(beside, alone);
    }

    struct Nowhere;

    impl BlockSink for Nowhere {
        fn begin(
            &mut self,
            _: &[logica_core::capture::ChannelInfo],
            _: &[logica_core::store::Level],
            _: f64,
        ) -> Result<(), DeviceError> {
            Ok(())
        }
        fn block(&mut self, _: logica_device::Block<'_>) -> Result<(), DeviceError> {
            Ok(())
        }
        fn note(&mut self, _: logica_core::capture::Note) {}
    }

    /// 5,000 samples of 8 lines, and a feeder for one of them.
    fn a_stream() -> (Vec<u8>, Feeder) {
        let mut encoder = logica_fnirsi_dla_protocol::packed::Encoder::new(Width::W8);
        let mut bytes = Vec::new();
        let mut out = |block: &_| {
            bytes.extend_from_slice(&logica_fnirsi_dla_protocol::packed::block_to_bytes(block));
        };
        for sample in 0..5_000 {
            encoder.push(sample & 0xFF, &mut out);
        }
        encoder.finish(&mut out);
        let info = logica_core::capture::ChannelInfo {
            index: 0,
            name: "CH0".into(),
            colour: None,
            enabled: true,
            threshold_volts: None,
        };
        (bytes, Feeder::new(vec![0], vec![info], 1e6, 1 << 40))
    }

    #[test]
    fn pieces_that_are_taken_together_are_all_counted_as_finished() {
        // one stage after the other on this thread: what is queued is taken at once
        let (bytes, feeder) = a_stream();
        let shared = Shared::new();
        let pieces = bytes.chunks(400);
        let given = pieces.len() as u64;
        assert!(given > 10 && bytes.len() < ENOUGH_BYTES);
        for piece in pieces {
            assert!(shared.pieces.push(piece.to_vec(), piece.len()));
        }
        shared.pieces.close();
        let mut feeder = feeder.awaiting_start();
        framing(&shared);
        assert_eq!(shared.frames.lock().items.len(), 1, "one step for all of them");
        decoding(&shared, Sequencer::with_start(Width::W8, StartRule::FromZero));
        feeding(&shared, Width::W8, &mut feeder, &mut false, &mut Nowhere);
        assert_eq!(feeder.samples(), 5_000);
        assert_eq!(shared.finished.load(Ordering::Acquire), given);
    }

    #[test]
    fn a_little_after_a_quiet_time_goes_through_though_no_more_comes() {
        let (bytes, feeder) = a_stream();
        let (first, rest) = bytes.split_at(1_024);
        let ((), outcome) = run(Width::W8, StartRule::FromZero, feeder, &mut Nowhere, |feed| {
            std::thread::sleep(GATHER * 10);
            assert!(feed.push(first));
            feed.settle();
            assert!(feed.started());
            assert!(feed.push(rest));
            feed.settle();
        });
        assert!(outcome.error.is_none());
        assert_eq!(outcome.feeder.samples(), 5_000);
    }

    #[test]
    fn the_link_is_read_in_real_time_on_macos_and_only_while_it_is_read() {
        use logica_device::realtime;
        let (_, feeder) = a_stream();
        let (within, _) = run(Width::W8, StartRule::FromZero, feeder, &mut Nowhere, |_| realtime::reads());
        assert_eq!(within, cfg!(target_os = "macos"));
        assert!(!realtime::reads());
    }

    #[test]
    fn the_fast_checksum_is_the_one_of_the_blocks() {
        let mut words = Vec::new();
        for len in 0..300_u32 {
            let bytes: Vec<u8> = words.iter().flat_map(|word: &u32| word.to_le_bytes()).collect();
            let own = logica_fnirsi_dla_protocol::packed::crc32(&words);
            assert_eq!(crc32fast::hash(&bytes), own, "{len} words");
            words.push(len.wrapping_mul(2_654_435_761));
        }
    }
}
