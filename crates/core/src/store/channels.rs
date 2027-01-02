//! The store of one capture: per-channel chunks, the cache and the backing.
//!
//! Writing takes `&mut self` (one writer); reading takes `&self` (any number of readers). Readers
//! see every sample below [`CaptureStore::sample_count`], including the chunk being written, so a
//! live view is never a whole chunk behind.
//!
//! Views: [`CaptureStore::reader`] gives another thread the store as it is now, to read while the
//! writer goes on (ADR 0024). A view takes no data and never writes to the backing.
//!
//! Eviction: inserting into the cache can push out items not yet in the backing. The cache sets them
//! aside, where readers still find them, until they are appended to the backing and the summary's
//! `OnceLock` says where. While data is being added the writer does that, whoever pushed them out;
//! in a finished store the reader that did, unless it reads a view. The cache is never locked while the backing is read or
//! written, so a slow disk holds up only whoever needs it (issue #396).
//!
//! A write to the backing that fails (a full disk) loses nothing: the items that could not be
//! written go back into the cache, which from then on holds every unwritten item ([`ChunkCache::hold_dirty`]).
//! Reads keep working, the next write of data is refused with the reason, and the capture can be
//! finished ([`CaptureStore::finish_cut`]) and saved elsewhere.

use std::io;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

use super::bits::idx;
use super::blob::{self, BLOB_HEADER};
use super::cache::{CacheKey, CacheStats, Cached, ChunkCache, Part};
use super::chunk::{BlobLoc, ChunkSummary, Payload, Summaries};
use super::error::{StoreError, StoreResult};
use super::lod::{CoarseLod, FineLod};
use super::write::{ChannelState, Completed, check_slot};
use super::{Level, MAX_SAMPLES, Sample};
use crate::io::RandomAccess;

/// The transitions of every channel of one capture.
pub struct CaptureStore {
    pub(crate) channels: Vec<ChannelState>,
    /// Samples readable on every channel.
    sample_count: Sample,
    /// The first sample kept: samples before it were dropped (a ring capture, ADR 0018). A
    /// chunk start; 0 for every other capture.
    first: Sample,
    finished: bool,
    /// Whether this is a view of another store.
    view: bool,
    /// Of the cache when this store last completed chunks anew ([`ChunkCache::generation`]).
    generation: u32,
    shared: Arc<Shared>,
}

/// What a store has in common with its views.
struct Shared {
    cache: Mutex<ChunkCache>,
    /// Held by whoever appends blobs to the backing. Taken before the cache's lock, never after.
    writing: Mutex<()>,
    backing: Arc<dyn RandomAccess>,
    /// Where the next blob goes in the backing.
    append_at: AtomicU64,
    /// Why the backing could not be written, once that happened.
    write_failure: OnceLock<String>,
}

impl Shared {
    fn new(backing: Arc<dyn RandomAccess>, append_at: u64, cache_budget: usize) -> Arc<Self> {
        Arc::new(Shared {
            cache: Mutex::new(ChunkCache::new(cache_budget)),
            writing: Mutex::new(()),
            backing,
            append_at: AtomicU64::new(append_at),
            write_failure: OnceLock::new(),
        })
    }
}

impl std::fmt::Debug for CaptureStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CaptureStore")
            .field("channels", &self.channels.len())
            .field("sample_count", &self.sample_count)
            .field("finished", &self.finished)
            .finish_non_exhaustive()
    }
}

/// Refuses a capture longer than [`MAX_SAMPLES`].
fn check_length(end: Sample) -> StoreResult<()> {
    if end > MAX_SAMPLES { Err(StoreError::TooLong { end }) } else { Ok(()) }
}

fn io_err(context: impl Into<String>) -> impl FnOnce(io::Error) -> StoreError {
    let context = context.into();
    move |source| StoreError::Io { context, source }
}

impl CaptureStore {
    /// An empty store with one channel per entry of `initial` (its level at sample 0, until data
    /// at sample 0 says otherwise). Blobs are appended to `backing` from `append_at` on (after the
    /// `.lacap` header of a working file).
    pub fn new(
        initial: &[Level],
        backing: Arc<dyn RandomAccess>,
        append_at: u64,
        cache_budget: usize,
    ) -> Self {
        CaptureStore {
            channels: initial.iter().map(|&l| ChannelState::new(l)).collect(),
            sample_count: 0,
            first: 0,
            finished: false,
            view: false,
            generation: 0,
            shared: Shared::new(backing, append_at, cache_budget),
        }
    }

    /// A finished store from saved summaries (opening a `.lacap`): every chunk is in `backing`.
    pub(crate) fn from_parts(
        channels: Vec<(Level, Summaries)>,
        sample_count: Sample,
        backing: Arc<dyn RandomAccess>,
        append_at: u64,
        cache_budget: usize,
    ) -> Self {
        let channels = channels
            .into_iter()
            .map(|(initial, chunks)| {
                let level = chunks.last().map_or(initial, |c| c.exit);
                ChannelState { initial, chunks, open: None, level, written_to: sample_count }
            })
            .collect();
        CaptureStore {
            channels,
            sample_count,
            first: 0,
            finished: true,
            view: false,
            generation: 0,
            shared: Shared::new(backing, append_at, cache_budget),
        }
    }

    /// The store as it is now, for readers beside the writer: it stays as it is while this store
    /// goes on. The chunks are shared, and so is the one being written until the writer adds to it.
    /// A view refuses data, and drops samples for itself only ([`CaptureStore::drop_before`]). It
    /// reads no further than this store allows: a chunk dropped or cut back here since is an error
    /// there, unless it is still in the file, and never other data.
    pub fn reader(&self) -> CaptureStore {
        CaptureStore {
            channels: self.channels.clone(),
            sample_count: self.sample_count,
            first: self.first,
            finished: self.finished,
            view: true,
            generation: self.generation,
            shared: self.shared.clone(),
        }
    }

    /// [`CaptureStore::reader`] that ends at `end`, for a reader that takes a long capture in parts.
    pub fn reader_to(&self, end: Sample) -> CaptureStore {
        let mut view = self.reader();
        view.sample_count = end.min(self.sample_count);
        view
    }

    /// Makes a view the store itself, when that is gone (its thread ended in the middle of a
    /// delivery): with everything the view has, and nothing that came after it.
    pub fn take_over(mut self) -> CaptureStore {
        self.view = false;
        let done: Vec<u64> = self.channels.iter().map(|c| c.chunks.chunk_count()).collect();
        let mut cache = self.lock();
        cache.remove_where(|k| done.get(k.slot as usize).is_none_or(|&n| k.chunk >= n));
        let generation = cache.next_generation();
        drop(cache);
        self.generation = generation;
        self
    }

    /// A store that goes on where this one is, for the next capture of the same stream (#508). It has
    /// everything this one has from the chunk of `from` on, with the same sample numbers, and the
    /// next data goes into it. Blobs are appended to `backing` from `append_at` on.
    ///
    /// This store is only read. What becomes of it afterwards (more data, a cut, its file deleted)
    /// does not reach the new one, nor the other way round. It begins at a chunk start
    /// ([`CaptureStore::first_sample`]), as a ring capture does: later than asked for where an older
    /// chunk is no longer in memory, because nothing is read back from the file for it.
    ///
    /// Completed chunks are shared, not copied, and each of the two caches counts them in full: the
    /// memory is free only once both let go. Each store writes them to its own file.
    pub fn continue_from(
        &self,
        from: Sample,
        backing: Arc<dyn RandomAccess>,
        append_at: u64,
        cache_budget: usize,
    ) -> StoreResult<CaptureStore> {
        if self.view {
            return Err(StoreError::Invalid(
                "Only the store being written can be continued: a view can be behind it.".into(),
            ));
        }
        if self.finished {
            return Err(StoreError::Finished);
        }
        let (k, items) = self.shareable_from(super::chunk_of(from.max(self.first)))?;
        let mut next = CaptureStore::new(&[], backing, append_at, cache_budget);
        next.channels = self.channels.iter().map(|c| c.continued(k)).collect();
        next.first = super::chunk_base(k);
        next.update_sample_count();
        let mut cache = next.lock();
        for (key, item) in items {
            cache.insert(key, item, true);
        }
        drop(cache);
        Ok(next)
    }

    /// The data of the completed chunks from `k` on, oldest first, and the chunk it begins with: a
    /// later one than `k` if a chunk in between is not in memory, or not completed on every channel.
    fn shareable_from(&self, k: u64) -> StoreResult<(u64, Vec<(CacheKey, Cached)>)> {
        let done = self.channels.iter().map(|c| c.chunks.chunk_count()).min().unwrap_or(0);
        let mut k = k.min(done);
        let mut items = Vec::new();
        for (slot, ch) in self.channels.iter().enumerate() {
            for s in ch.chunks.reaching(k).rev().filter(|s| s.kind != super::chunk::ChunkKind::Quiet) {
                if s.first < done {
                    let Some(held) = self.in_memory(slot, s) else {
                        k = k.max(s.end());
                        break;
                    };
                    items.extend(held);
                    continue;
                }
                // a channel ahead of the others: the new store cannot begin after this chunk
                let mut add = |part, item| items.push((Self::key(slot, s.first, part), item));
                add(Part::Payload, Cached::Payload(self.payload(slot, s.first)?));
                if s.has_fine {
                    add(Part::FineLod, Cached::FineLod(self.fine_lod(slot, s.first)?));
                }
                if s.coarse.is_none() {
                    add(Part::CoarseLod, Cached::CoarseLod(self.coarse(slot, s.first)?));
                }
            }
        }
        items.retain(|(key, _)| key.chunk >= k);
        items.sort_unstable_by_key(|(key, _)| (key.chunk, *key));
        Ok((k, items))
    }

    /// All of chunk `s` that its summary does not hold, if it is in memory.
    fn in_memory(&self, slot: usize, s: &ChunkSummary) -> Option<Vec<(CacheKey, Cached)>> {
        let cache = self.lock();
        let parts =
            [(Part::Payload, true), (Part::FineLod, s.has_fine), (Part::CoarseLod, s.coarse.is_none())];
        let keys = parts.into_iter().filter(|(_, needed)| *needed).map(|(p, _)| Self::key(slot, s.first, p));
        keys.map(|key| Some((key, cache.peek(&key)?))).collect()
    }

    fn key(slot: usize, chunk: u64, part: Part) -> CacheKey {
        CacheKey { slot: u32::try_from(slot).unwrap_or(u32::MAX), chunk, part }
    }

    // ------------------------------------------------------------------ accessors

    pub fn slots(&self) -> usize {
        self.channels.len()
    }

    pub fn sample_count(&self) -> Sample {
        self.sample_count
    }

    pub fn is_finished(&self) -> bool {
        self.finished
    }

    /// The first sample kept: samples before it were dropped to keep the newest part of a
    /// capture (ADR 0018). 0 unless [`CaptureStore::drop_before`] dropped some.
    pub fn first_sample(&self) -> Sample {
        self.first
    }

    /// Drops the chunks that end at or before `sample` on every channel, as far as they are
    /// completed on all of them, and returns the new first sample (a chunk start). Their data is
    /// forgotten: out of the cache, their blobs released to the backing. Sample indices stay as
    /// they were; what was dropped reads as nothing (no edges) and its levels are refused. A view
    /// forgets them for itself; the cache and the backing keep them.
    pub fn drop_before(&mut self, sample: Sample) -> Sample {
        let done = self.channels.iter().map(|c| c.chunks.chunk_count()).min().unwrap_or(0);
        let k = super::chunk_of(sample).min(done);
        if super::chunk_base(k) <= self.first {
            return self.first;
        }
        let mut released = Vec::new();
        for ch in &mut self.channels {
            for s in ch.chunks.drop_head(k) {
                released.extend(s.payload_at.get().copied());
                released.extend(s.fine_at.get().copied());
            }
            // the dropped run starts at the level the kept part begins with, as a saved one does
            ch.initial = ch.chunks.first().map_or(ch.level, |s| s.entry);
        }
        if !self.view {
            self.lock().remove_where(|key| key.chunk < k);
            for loc in released {
                self.shared.backing.release(loc.offset, loc.len);
            }
        }
        self.first = super::chunk_base(k);
        self.first
    }

    /// Marks the samples before `first` as dropped in a store read from a file (a saved ring
    /// capture keeps its sample numbers and says where its kept part begins). Refused unless it
    /// is a chunk start within the capture with no transitions before it.
    pub fn set_first_sample(&mut self, first: Sample) -> StoreResult<()> {
        let k = super::chunk_of(first);
        let quiet_head = self.channels.iter().all(|c| {
            c.chunks.first().is_some_and(|s| s.kind == super::chunk::ChunkKind::Quiet && s.end() >= k)
        });
        if first > self.sample_count || super::offset_in_chunk(first) != 0 || !(quiet_head || first == 0) {
            return Err(StoreError::Invalid(format!(
                "The capture says its data begins at sample {first}, which does not fit what it holds."
            )));
        }
        self.first = first;
        Ok(())
    }

    /// Where a ring capture that keeps `bytes` of chunk data begins: the first chunk start from
    /// which the completed chunks' payloads and fine LODs of every channel (in the cache or the
    /// file) take at most `bytes`. The chunks being written are not counted.
    pub fn keep_bytes_from(&self, bytes: u64) -> Sample {
        let mut sizes: Vec<(u64, u64)> = self
            .channels
            .iter()
            .flat_map(|c| c.chunks.iter())
            .filter(|s| s.kind != super::chunk::ChunkKind::Quiet)
            .map(|s| (s.first, s.data_bytes()))
            .collect();
        sizes.sort_unstable();
        let mut total: u64 = sizes.iter().map(|(_, b)| b).sum();
        let mut from = self.first;
        for (chunk, b) in sizes {
            if total <= bytes {
                break;
            }
            total -= b;
            from = super::chunk_base(chunk + 1);
        }
        from
    }

    /// Level of channel `slot` at sample 0.
    pub fn initial_level(&self, slot: usize) -> StoreResult<Level> {
        check_slot(slot, self.channels.len())?;
        Ok(self.channels[slot].initial)
    }

    /// Summaries of the completed chunks of `slot` (all of them once the store is finished), in
    /// chunk order; a run of quiet chunks is one summary ([`ChunkSummary::count`]).
    pub fn chunks(&self, slot: usize) -> StoreResult<&Summaries> {
        check_slot(slot, self.channels.len())?;
        Ok(&self.channels[slot].chunks)
    }

    /// The summary covering chunk `chunk` of `slot`, once that chunk is completed.
    pub fn chunk(&self, slot: usize, chunk: u64) -> StoreResult<Option<&ChunkSummary>> {
        check_slot(slot, self.channels.len())?;
        Ok(self.channels[slot].chunks.of(chunk))
    }

    /// How many chunks of `slot` are completed.
    pub fn chunk_count(&self, slot: usize) -> StoreResult<u64> {
        check_slot(slot, self.channels.len())?;
        Ok(self.channels[slot].chunks.chunk_count())
    }

    /// Bytes this capture keeps in memory however long it runs, outside the cache
    /// ([`CaptureStore::cache_stats`]): every channel's summaries and coarse LODs and the chunk it
    /// is writing. What the engine's capture guard counts (issue #186); a count, not a measurement
    /// of the heap.
    pub fn resident_bytes(&self) -> u64 {
        let channels = self.channels.capacity() * std::mem::size_of::<ChannelState>();
        let held = self.channels.iter().map(ChannelState::heap_bytes).sum::<usize>();
        (channels + held) as u64
    }

    /// The part of [`CaptureStore::resident_bytes`] in chunks being written.
    pub fn open_bytes(&self) -> u64 {
        self.channels.iter().map(ChannelState::open_bytes).sum::<usize>() as u64
    }

    pub fn cache_stats(&self) -> CacheStats {
        self.lock().stats()
    }

    pub fn backing(&self) -> &Arc<dyn RandomAccess> {
        &self.shared.backing
    }

    /// Where the next blob will be appended to the backing.
    pub fn append_position(&self) -> u64 {
        self.shared.append_at.load(Ordering::Acquire)
    }

    /// Why the backing could not be written, if that happened: every chunk is still readable, from
    /// memory, but no more data can be added.
    pub fn write_failure(&self) -> Option<&str> {
        self.shared.write_failure.get().map(String::as_str)
    }

    /// Changes the cache budget; items pushed out are written to the backing first.
    pub fn set_cache_budget(&self, budget: usize) -> StoreResult<()> {
        self.lock().set_budget(budget);
        self.write_leaving()
    }

    // ------------------------------------------------------------------ writing

    fn check_not_view(&self) -> StoreResult<()> {
        if self.view {
            return Err(StoreError::Invalid("A view of a capture being written takes no data.".into()));
        }
        Ok(())
    }

    fn check_writable(&self) -> StoreResult<()> {
        self.check_not_view()?;
        if self.finished {
            return Err(StoreError::Finished);
        }
        match self.write_failure() {
            Some(why) => Err(StoreError::Io {
                context: "No more data can be added, because the capture file could not be written earlier"
                    .into(),
                source: io::Error::other(why.to_owned()),
            }),
            None => Ok(()),
        }
    }

    /// Appends level changes of `slot`: ascending samples, each at or after the end of what was
    /// written before. An edge at sample 0 sets the initial level instead.
    pub fn push_edges(&mut self, slot: usize, edges: &[Sample]) -> StoreResult<()> {
        self.check_writable()?;
        check_slot(slot, self.channels.len())?;
        let mut done = Vec::new();
        let ch = &mut self.channels[slot];
        let mut result = Ok(());
        let mut rest = edges;
        while let Some(&e) = rest.first() {
            if e > MAX_SAMPLES {
                result = Err(StoreError::TooLong { end: e });
                break;
            }
            if e < ch.written_to {
                result = Err(StoreError::Order { slot, expected: ch.written_to, got: e });
                break;
            }
            // edges inside one chunk's list go in together; the others one at a time
            let taken = ch.push_edge_run(rest);
            if taken > 0 {
                rest = &rest[taken..];
            } else {
                ch.toggle_at(e, &mut done);
                rest = &rest[1..];
            }
        }
        self.after_write(slot, done)?;
        result
    }

    /// Appends `count` samples of `slot`, given as bits of `words` (sample k in bit k % 64 of word
    /// k / 64), starting at sample `start`, which must be where the channel's data ends.
    pub fn push_bits(&mut self, slot: usize, start: Sample, words: &[u64], count: u64) -> StoreResult<()> {
        self.check_writable()?;
        check_slot(slot, self.channels.len())?;
        if count > words.len() as u64 * 64 {
            return Err(StoreError::Invalid(format!(
                "{count} samples were announced but only {} were given.",
                words.len() as u64 * 64
            )));
        }
        let ch = &mut self.channels[slot];
        if start != ch.written_to {
            return Err(StoreError::Order { slot, expected: ch.written_to, got: start });
        }
        check_length(start.saturating_add(count))?;
        let mut done = Vec::new();
        ch.push_bits(words, 0, count, &mut done);
        self.after_write(slot, done)
    }

    /// Appends packed samples: `unit_size` bytes per sample, little-endian, one bit per channel;
    /// channel `slot` is bit `bit_of_slot[slot]`. Every channel's data must end at `start`.
    pub fn push_packed(
        &mut self,
        start: Sample,
        unit_size: usize,
        data: &[u8],
        bit_of_slot: &[u32],
    ) -> StoreResult<()> {
        self.check_writable()?;
        if !(1..=8).contains(&unit_size) || !data.len().is_multiple_of(unit_size) {
            return Err(StoreError::Invalid(format!(
                "Packed samples need 1 to 8 bytes per sample and whole samples; got {} bytes with {unit_size} per sample.",
                data.len()
            )));
        }
        if bit_of_slot.len() != self.channels.len() {
            return Err(StoreError::Invalid("Every channel needs a bit in the packed samples.".into()));
        }
        let unit_bits = u32::try_from(unit_size * 8).unwrap_or(u32::MAX);
        if let Some(&b) = bit_of_slot.iter().find(|&&b| b >= unit_bits) {
            return Err(StoreError::Invalid(format!(
                "Bit {b} does not exist in samples of {unit_size} byte(s)."
            )));
        }
        for (slot, ch) in self.channels.iter().enumerate() {
            if ch.written_to != start {
                return Err(StoreError::Order { slot, expected: ch.written_to, got: start });
            }
        }
        let n = (data.len() / unit_size) as u64;
        if n == 0 {
            return Ok(());
        }
        check_length(start.saturating_add(n))?;
        let done = match unit_size {
            1 => self.take_packed::<1>(start, data, bit_of_slot),
            2 => self.take_packed::<2>(start, data, bit_of_slot),
            3 => self.take_packed::<3>(start, data, bit_of_slot),
            4 => self.take_packed::<4>(start, data, bit_of_slot),
            5 => self.take_packed::<5>(start, data, bit_of_slot),
            6 => self.take_packed::<6>(start, data, bit_of_slot),
            7 => self.take_packed::<7>(start, data, bit_of_slot),
            _ => self.take_packed::<8>(start, data, bit_of_slot),
        };
        let stored = self.store_completed(done);
        self.update_sample_count();
        stored
    }

    /// Packed samples of `N` bytes (1 to 8), already checked, into the channels. The samples are
    /// taken a block at a time: one pass finds which channels change in the block at all, and only
    /// those have their bits gathered into words and pushed as a bit block. A channel that keeps
    /// its level costs nothing, and one that changes at every sample costs no more than one that
    /// changes once.
    fn take_packed<const N: usize>(
        &mut self,
        start: Sample,
        data: &[u8],
        bit_of_slot: &[u32],
    ) -> Vec<(usize, Completed)> {
        /// Samples per block: 64 words of bits per channel.
        const BLOCK: usize = 4096;
        fn sample<const N: usize>(bytes: &[u8; N]) -> u64 {
            let mut b = [0u8; 8];
            b[..N].copy_from_slice(bytes);
            u64::from_le_bytes(b)
        }
        let samples = data.as_chunks::<N>().0;
        let mask = bit_of_slot.iter().fold(0u64, |m, &b| m | (1 << b));
        let mut prev = 0u64;
        if start == 0 {
            // The first sample defines the initial levels.
            prev = sample(&samples[0]) & mask;
            for (ch, &b) in self.channels.iter_mut().zip(bit_of_slot) {
                ch.initial = Level::from_bit(prev >> b);
                ch.level = ch.initial;
            }
        } else {
            for (ch, &b) in self.channels.iter().zip(bit_of_slot) {
                prev |= (ch.level as u64) << b;
            }
        }
        let mut done: Vec<(usize, Completed)> = Vec::new();
        let mut local = Vec::new();
        let mut words = [0u64; BLOCK / 64];
        let mut at = start;
        for block in samples.chunks(BLOCK) {
            // the bits that differ, anywhere in the block, from the sample before it
            let mut changed = 0u64;
            for s in block {
                changed |= sample(s) ^ prev;
            }
            changed &= mask;
            if changed != 0 {
                for (slot, &bit) in bit_of_slot.iter().enumerate() {
                    if (changed >> bit) & 1 == 0 {
                        continue;
                    }
                    // the channel's bit sits in one byte of every sample: eight of those bytes
                    // in a word, and a multiplication moves their eight bits next to each other
                    let (byte, shift) = ((bit / 8) as usize, bit % 8);
                    words.fill(0);
                    let (eights, rest) = block.as_chunks::<8>();
                    for (k, eight) in eights.iter().enumerate() {
                        let bytes = u64::from_le_bytes(std::array::from_fn(|i| eight[i][byte]));
                        let ones = (bytes >> shift) & 0x0101_0101_0101_0101;
                        let bits = ones.wrapping_mul(0x0102_0408_1020_4080) >> 56;
                        words[k / 8] |= bits << (8 * (k % 8));
                    }
                    for (k, s) in (eights.len() * 8..).zip(rest) {
                        words[k / 64] |= u64::from((s[byte] >> shift) & 1) << (k % 64);
                    }
                    let ch = &mut self.channels[slot];
                    ch.fill_to(at, &mut local);
                    ch.push_bits(&words, 0, block.len() as u64, &mut local);
                    done.extend(local.drain(..).map(|c| (slot, c)));
                }
            }
            prev = block.last().map_or(prev, |s| sample(s) & mask);
            at += block.len() as u64;
        }
        for (slot, ch) in self.channels.iter_mut().enumerate() {
            ch.fill_to(at, &mut local);
            done.extend(local.drain(..).map(|c| (slot, c)));
        }
        done
    }

    /// Declares that `slot` keeps its level up to `end` (for example a block a file leaves out).
    pub fn extend(&mut self, slot: usize, end: Sample) -> StoreResult<()> {
        self.check_writable()?;
        check_slot(slot, self.channels.len())?;
        check_length(end)?;
        let mut done = Vec::new();
        self.channels[slot].fill_to(end, &mut done);
        self.after_write(slot, done)
    }

    /// Where the data of `slot` ends so far.
    pub fn written_to(&self, slot: usize) -> StoreResult<Sample> {
        check_slot(slot, self.channels.len())?;
        Ok(self.channels[slot].written_to)
    }

    /// Declares that every channel is known up to `end`: channels without data there keep their
    /// level.
    pub fn advance_to(&mut self, end: Sample) -> StoreResult<()> {
        self.check_writable()?;
        check_length(end)?;
        let mut done = Vec::new();
        let mut local = Vec::new();
        for (slot, ch) in self.channels.iter_mut().enumerate() {
            ch.fill_to(end, &mut local);
            done.extend(local.drain(..).map(|c| (slot, c)));
        }
        let stored = self.store_completed(done);
        self.update_sample_count();
        stored
    }

    /// Ends the capture at `end` samples: the last chunk is completed and nothing more can be
    /// added. Data already written past `end` is an error.
    pub fn finish(&mut self, end: Sample) -> StoreResult<()> {
        self.check_not_view()?;
        if self.finished {
            return Err(StoreError::Finished);
        }
        check_length(end)?;
        for (slot, ch) in self.channels.iter().enumerate() {
            if ch.written_to > end {
                return Err(StoreError::Invalid(format!(
                    "Channel {slot} has data up to sample {}, past the end at sample {end}.",
                    ch.written_to
                )));
            }
        }
        let mut done = Vec::new();
        let mut local = Vec::new();
        for (slot, ch) in self.channels.iter_mut().enumerate() {
            ch.finish(end, &mut local);
            done.extend(local.drain(..).map(|c| (slot, c)));
        }
        // a chunk that cannot be written stays in memory (see the module), so the capture is
        // finished and readable either way; `write_failure` says why its file is incomplete
        let _ = self.store_completed(done);
        let _ = self.write_leaving();
        self.sample_count = end;
        self.finished = true;
        Ok(())
    }

    /// Ends the capture at `end` samples, as [`CaptureStore::finish`] does, after cutting back the
    /// channels whose data runs past `end`: a capture that fails mid-delivery keeps every channel up
    /// to the same sample, the last one all of them have.
    pub fn finish_cut(&mut self, end: Sample) -> StoreResult<()> {
        self.check_not_view()?;
        if self.finished {
            return Err(StoreError::Finished);
        }
        check_length(end)?;
        let mut reopened = Vec::new();
        for (slot, ch) in self.channels.iter().enumerate() {
            if let Some(k) = ch.cut_reopens(end) {
                reopened.push((slot, Some(self.payload(slot, k)?)));
            } else if ch.written_to > end {
                reopened.push((slot, None));
            }
        }
        let first = super::chunk_of(end);
        let cut: Vec<u32> =
            reopened.iter().map(|(slot, _)| u32::try_from(*slot).unwrap_or(u32::MAX)).collect();
        // the chunks from `end` on are completed again or not at all
        if !cut.is_empty() {
            let mut cache = self.lock();
            cache.remove_where(|k| k.chunk >= first && cut.contains(&k.slot));
            let generation = cache.next_generation();
            drop(cache);
            self.generation = generation;
        }
        for (slot, payload) in reopened {
            self.channels[slot].cut_to(end, payload.as_deref());
        }
        self.finish(end)
    }

    fn after_write(&mut self, slot: usize, done: Vec<Completed>) -> StoreResult<()> {
        let stored = self.store_completed(done.into_iter().map(|c| (slot, c)).collect());
        self.update_sample_count();
        stored
    }

    fn update_sample_count(&mut self) {
        self.sample_count = self.channels.iter().map(|c| c.written_to).min().unwrap_or(0);
    }

    /// Puts completed payloads and fine LODs into the cache as not yet written, and writes what
    /// they and readers pushed out. Every one of them goes in even when that fails; the first
    /// failure is returned.
    ///
    /// Most deliveries complete nothing. They come thousands of times a second, and readers may use
    /// the cache without a pause, so such a delivery does not wait for it: what readers pushed out
    /// is then for a later one.
    fn store_completed(&self, done: Vec<(usize, Completed)>) -> StoreResult<()> {
        if done.is_empty() && !self.shared.cache.try_lock().is_ok_and(|c| c.next_leaving().is_some()) {
            return Ok(());
        }
        let mut result = self.write_leaving();
        for (slot, c) in done {
            let slot32 = u32::try_from(slot).unwrap_or(u32::MAX);
            let items = [
                c.payload.map(|p| (Part::Payload, Cached::Payload(Arc::new(p)))),
                c.fine.map(|f| (Part::FineLod, Cached::FineLod(Arc::new(f)))),
                c.coarse.map(|l| (Part::CoarseLod, Cached::CoarseLod(Arc::from(l)))),
            ];
            for (part, item) in items.into_iter().flatten() {
                self.lock().insert(CacheKey { slot: slot32, chunk: c.chunk, part }, item, true);
                result = result.and(self.write_leaving());
            }
        }
        result
    }

    // ------------------------------------------------------------------ cache and backing

    pub(crate) fn lock(&self) -> MutexGuard<'_, ChunkCache> {
        self.shared.cache.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub(crate) fn summary(&self, slot: usize, chunk: u64) -> StoreResult<&ChunkSummary> {
        self.channels[slot].chunks.of(chunk).ok_or_else(|| StoreError::Damaged {
            slot,
            chunk,
            reason: "it is not in the channel table".into(),
        })
    }

    /// Appends the items pushed out of the cache to the backing. When one cannot be written, it and
    /// the ones after it go back into the cache, which holds unwritten items from then on, and the
    /// failure is recorded: no chunk is lost.
    fn write_leaving(&self) -> StoreResult<()> {
        if self.view {
            // the chunk pushed out can be newer than the view; the writer knows it
            return Ok(());
        }
        let _writing = self.shared.writing.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            let next = self.lock().next_leaving();
            let Some((key, item)) = next else { return Ok(()) };
            self.write_out(key, &item)?;
        }
    }

    /// Appends one item, which stays in the cache until the summary says where it went.
    fn write_out(&self, key: CacheKey, item: &Cached) -> StoreResult<()> {
        let written = self.write_item(key, item);
        let mut cache = self.lock();
        match &written {
            Ok(_) => cache.mark_clean(&key),
            Err(e) => {
                cache.hold_dirty();
                let _ = self.shared.write_failure.set(e.to_string());
            }
        }
        written.map(|_| ())
    }

    /// The item for `key`, if it is in memory. A view from before a cut finds nothing there.
    fn held(&self, key: &CacheKey) -> Option<Cached> {
        let mut cache = self.lock();
        if cache.generation() == self.generation { cache.get(key) } else { None }
    }

    /// Keeps what a reader read from the backing.
    fn keep_read(&self, key: CacheKey, item: Cached) {
        let mut cache = self.lock();
        if cache.generation() != self.generation {
            return;
        }
        cache.insert_read(key, item);
        drop(cache);
        if self.finished {
            // no writer comes by any more. A failed write keeps its items and is recorded; the
            // reader has what it needs
            let _ = self.write_leaving();
        }
    }

    /// Appends one cached item to the backing and records where it went. Called with
    /// `writing` held; a write that fails gives its place back, so the file has no hole where it was.
    fn write_item(&self, key: CacheKey, item: &Cached) -> StoreResult<BlobLoc> {
        let slot = key.slot as usize;
        let s = self.summary(slot, key.chunk)?;
        let (blob, cell) = match item {
            Cached::Payload(p) => {
                (blob::encode_chunk(key.slot, key.chunk, s.entry, s.transitions, p), &s.payload_at)
            }
            Cached::FineLod(f) => (blob::encode_fine(key.slot, key.chunk, f), &s.fine_at),
            Cached::CoarseLod(c) => (blob::encode_coarse(key.slot, key.chunk, c), &s.coarse_at),
        };
        let len = blob.len() as u64;
        let at = self.shared.append_at.fetch_add(len, Ordering::AcqRel);
        if let Err(e) = self.shared.backing.write_all_at(at, &blob) {
            // only if nothing was appended since, which `writing` makes the usual case
            let _ = self.shared.append_at.compare_exchange(at + len, at, Ordering::AcqRel, Ordering::Acquire);
            return Err(io_err(format!(
                "Could not write chunk {} of channel {slot} to the capture file",
                key.chunk
            ))(e));
        }
        let loc = BlobLoc { offset: at, len };
        let _ = cell.set(loc);
        Ok(loc)
    }

    /// Reserves `len` bytes at the end of the backing for a `.lacap` blob the caller writes there;
    /// returns where they start.
    pub(crate) fn reserve(&self, len: u64) -> u64 {
        self.shared.append_at.fetch_add(len, Ordering::AcqRel)
    }

    /// Moves the append position (after an index and footer were written behind the blobs).
    pub(crate) fn set_append_position(&self, at: u64) {
        self.shared.append_at.store(at, Ordering::Release);
    }

    /// Writes every cached item that is not in the backing yet (before saving).
    pub fn flush(&self) -> StoreResult<()> {
        self.check_not_view()?;
        let _writing = self.shared.writing.lock().unwrap_or_else(|e| e.into_inner());
        let keys = self.lock().dirty_keys();
        for key in keys {
            let item = self.lock().get(&key);
            if let Some(item) = item {
                self.write_out(key, &item)?;
            }
        }
        Ok(())
    }

    fn read_blob(&self, slot: usize, chunk: u64, loc: BlobLoc) -> StoreResult<Vec<u8>> {
        if loc.len < (BLOB_HEADER + blob::BLOB_TRAILER) as u64 || loc.len > (64 << 20) {
            return Err(StoreError::Damaged { slot, chunk, reason: "the blob length is impossible".into() });
        }
        let mut buf = vec![0u8; idx(loc.len)];
        self.shared.backing.read_exact_at(loc.offset, &mut buf).map_err(|e| {
            if e.kind() == io::ErrorKind::UnexpectedEof {
                StoreError::Damaged { slot, chunk, reason: "the file ends inside it".into() }
            } else {
                StoreError::Io {
                    context: format!("Could not read chunk {chunk} of channel {slot}"),
                    source: e,
                }
            }
        })?;
        Ok(buf)
    }

    /// The payload of a completed, non-quiet chunk, from the cache or the backing.
    pub(crate) fn payload(&self, slot: usize, chunk: u64) -> StoreResult<Arc<Payload>> {
        let key = CacheKey { slot: u32::try_from(slot).unwrap_or(u32::MAX), chunk, part: Part::Payload };
        let held = self.held(&key);
        if let Some(Cached::Payload(p)) = held {
            return Ok(p);
        }
        let s = self.summary(slot, chunk)?;
        let damaged = |reason: String| StoreError::Damaged { slot, chunk, reason };
        let loc =
            *s.payload_at.get().ok_or_else(|| damaged("it is neither in memory nor in the file".into()))?;
        let bytes = self.read_blob(slot, chunk, loc)?;
        let (p, entry, transitions) = blob::decode_chunk(&bytes, key.slot, chunk).map_err(damaged)?;
        if entry != s.entry || transitions != s.transitions || p.kind() != s.kind {
            return Err(damaged("it does not match the channel table".into()));
        }
        let p = Arc::new(p);
        self.keep_read(key, Cached::Payload(p.clone()));
        Ok(p)
    }

    /// The coarse LOD of a completed, non-quiet chunk: held in its summary (a capture read from a
    /// file), or from the cache or the backing (a capture being written).
    pub fn coarse(&self, slot: usize, chunk: u64) -> StoreResult<Arc<CoarseLod>> {
        let s = self.summary(slot, chunk)?;
        if let Some(c) = &s.coarse {
            return Ok(c.clone());
        }
        let key = CacheKey { slot: u32::try_from(slot).unwrap_or(u32::MAX), chunk, part: Part::CoarseLod };
        let held = self.held(&key);
        if let Some(Cached::CoarseLod(c)) = held {
            return Ok(c);
        }
        let damaged = |reason: String| StoreError::Damaged { slot, chunk, reason };
        let loc = *s
            .coarse_at
            .get()
            .ok_or_else(|| damaged("its coarse LOD is neither in memory nor in the file".into()))?;
        let bytes = self.read_blob(slot, chunk, loc)?;
        let c = Arc::new(blob::decode_coarse(&bytes, key.slot, chunk).map_err(damaged)?);
        self.keep_read(key, Cached::CoarseLod(c.clone()));
        Ok(c)
    }

    /// The fine LOD of a dense completed chunk, from the cache or the backing.
    pub(crate) fn fine_lod(&self, slot: usize, chunk: u64) -> StoreResult<Arc<FineLod>> {
        let key = CacheKey { slot: u32::try_from(slot).unwrap_or(u32::MAX), chunk, part: Part::FineLod };
        let held = self.held(&key);
        if let Some(Cached::FineLod(f)) = held {
            return Ok(f);
        }
        let s = self.summary(slot, chunk)?;
        let damaged = |reason: String| StoreError::Damaged { slot, chunk, reason };
        let loc = *s
            .fine_at
            .get()
            .ok_or_else(|| damaged("its fine LOD is neither in memory nor in the file".into()))?;
        let bytes = self.read_blob(slot, chunk, loc)?;
        let f = Arc::new(blob::decode_fine(&bytes, key.slot, chunk).map_err(damaged)?);
        self.keep_read(key, Cached::FineLod(f.clone()));
        Ok(f)
    }
}
