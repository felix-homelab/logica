//! Chunk summaries and payloads (`docs/architecture.md`, "Transitions, chunked").

use std::sync::{Arc, OnceLock};

use super::lod::CoarseLod;
use super::{CHUNK_BITS_BYTES, CHUNK_WORDS, Level, MAX_OFFSETS};

/// How a chunk's transitions are stored. The values are the `kind` byte of `.lacap` (`docs/formats/README.md`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum ChunkKind {
    /// No transitions; no payload.
    Quiet = 0,
    /// Ascending chunk-relative transition positions.
    Offsets = 1,
    /// Raw samples, least significant bit first.
    Bits = 2,
}

impl ChunkKind {
    /// The cheapest representation for a chunk with `transitions` transitions.
    pub const fn for_transitions(transitions: u32) -> Self {
        if transitions == 0 {
            ChunkKind::Quiet
        } else if transitions <= MAX_OFFSETS {
            ChunkKind::Offsets
        } else {
            ChunkKind::Bits
        }
    }

    pub const fn from_byte(b: u8) -> Option<Self> {
        match b {
            0 => Some(ChunkKind::Quiet),
            1 => Some(ChunkKind::Offsets),
            2 => Some(ChunkKind::Bits),
            _ => None,
        }
    }
}

/// Where a blob lives in the backing file: the offset of its blob header and the length of the
/// whole blob (header, payload and CRC).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct BlobLoc {
    pub offset: u64,
    pub len: u64,
}

/// What is always resident about one chunk of one channel, or about a run of quiet chunks: about
/// 80 bytes, plus 544 bytes of coarse LOD when the chunk is not quiet. 5e9 samples on 8 channels
/// are at most 2,400 summaries; a quiet line is one summary however long it is.
#[derive(Clone, Debug)]
pub struct ChunkSummary {
    /// The first chunk this summary covers.
    pub first: u64,
    /// How many chunks it covers: 1, or any number for a run of quiet chunks.
    pub count: u64,
    pub kind: ChunkKind,
    /// Level of the sample before the chunk (for chunk 0, the level at sample 0).
    pub entry: Level,
    /// Level of the chunk's last sample.
    pub exit: Level,
    pub transitions: u32,
    /// Whether the chunk has a fine LOD (more than `FINE_LOD_MIN_TRANSITIONS` transitions).
    pub has_fine: bool,
    /// Where the payload is in the backing, once it has been written there (on eviction or
    /// save). Set once from `&self`, so readers that evict can record it without a write lock.
    pub payload_at: OnceLock<BlobLoc>,
    /// Where the fine LOD is in the backing, once written.
    pub fine_at: OnceLock<BlobLoc>,
    /// Coarse LOD, when it is held here: in a capture read from a file. A capture being written
    /// keeps the coarse LODs of its completed chunks in the cache, as it does payloads, so its
    /// resident memory does not grow by them (ADR 0018). `None` for quiet chunks.
    pub coarse: Option<Arc<CoarseLod>>,
    /// Where the coarse LOD is in the working file, once the cache pushed it out.
    pub coarse_at: OnceLock<BlobLoc>,
}

impl ChunkSummary {
    /// `count` chunks without transitions at `level` from chunk `first` on.
    pub fn quiet(first: u64, count: u64, level: Level) -> Self {
        ChunkSummary {
            first,
            count,
            kind: ChunkKind::Quiet,
            entry: level,
            exit: level,
            transitions: 0,
            has_fine: false,
            payload_at: OnceLock::new(),
            fine_at: OnceLock::new(),
            coarse: None,
            coarse_at: OnceLock::new(),
        }
    }

    /// The chunk after the last one this summary covers.
    pub fn end(&self) -> u64 {
        self.first + self.count
    }

    /// Bytes of the chunk's payload and fine LOD, wherever they are (the cache counts the same).
    pub fn data_bytes(&self) -> u64 {
        let payload = match self.kind {
            ChunkKind::Quiet => 0,
            ChunkKind::Offsets => u64::from(self.transitions) * 4,
            ChunkKind::Bits => CHUNK_BITS_BYTES as u64,
        };
        let fine = if self.has_fine { (super::FINE_BUCKETS * 2 + super::FINE_BUCKETS / 8) as u64 } else { 0 };
        payload + fine
    }
}

/// Summaries per page of [`Summaries`].
const PAGE: usize = 256;

/// The summaries of one channel's completed chunks, in chunk order and without gaps; two quiet
/// summaries are never next to each other (`docs/architecture.md`, "Transitions, chunked").
///
/// They are kept in pages that a clone shares, and a page is copied when it changes while a clone
/// has it (ADR 0024). A clone costs a reference per 256 summaries, and a chunk's summary is the
/// same one in all of them, so a place recorded later is known to each.
#[derive(Clone, Debug, Default)]
pub struct Summaries {
    /// Every page but the last is full.
    pages: Vec<Arc<Vec<Arc<ChunkSummary>>>>,
    /// Entries at the front of the first page that were dropped.
    skip: usize,
    /// How many summaries have a coarse LOD, for [`Summaries::heap_bytes`].
    coarse: usize,
}

impl Summaries {
    /// How many summaries there are.
    pub fn len(&self) -> usize {
        let last = self.pages.last().map_or(0, |p| p.len());
        self.pages.len().saturating_sub(1) * PAGE + last - self.skip
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn get(&self, i: usize) -> Option<&ChunkSummary> {
        let i = i + self.skip;
        self.pages.get(i / PAGE)?.get(i % PAGE).map(|s| &**s)
    }

    pub fn first(&self) -> Option<&ChunkSummary> {
        self.get(0)
    }

    pub fn last(&self) -> Option<&ChunkSummary> {
        self.get(self.len().checked_sub(1)?)
    }

    pub fn iter(&self) -> impl Iterator<Item = &ChunkSummary> {
        self.pages.iter().flat_map(|p| p.iter()).skip(self.skip).map(|s| &**s)
    }

    /// The place in the list of the first summary for which `before` is false.
    fn partition_point(&self, before: impl Fn(&ChunkSummary) -> bool) -> usize {
        let (mut low, mut high) = (0, self.len());
        while low < high {
            let middle = low + (high - low) / 2;
            if before(&self[middle]) { low = middle + 1 } else { high = middle }
        }
        low
    }

    /// The summary at `i`, to change it: its page and itself are copied if a clone has them.
    fn entry(&mut self, i: usize) -> &mut Arc<ChunkSummary> {
        let i = i + self.skip;
        &mut Arc::make_mut(&mut self.pages[i / PAGE])[i % PAGE]
    }

    fn append(&mut self, s: ChunkSummary) {
        if self.pages.last().is_none_or(|p| p.len() == PAGE) {
            self.pages.push(Arc::default());
        }
        let page = self.pages.last_mut().expect("just pushed");
        Arc::make_mut(page).push(Arc::new(s));
    }

    /// Where in the list the summary of chunk `k` is, if `k` is completed. Without a run before
    /// `k` that is position `k` itself; otherwise a binary search.
    pub fn position(&self, k: u64) -> Option<usize> {
        let at = usize::try_from(k).ok();
        if let Some(s) = at.filter(|&i| i < self.len()).and_then(|i| self.get(i))
            && s.first == k
        {
            return at;
        }
        let i = self.partition_point(|s| s.first <= k).checked_sub(1)?;
        (k < self[i].end()).then_some(i)
    }

    /// The summary covering chunk `k`, if it is completed.
    pub fn of(&self, k: u64) -> Option<&ChunkSummary> {
        self.position(k).map(|i| &self[i])
    }

    /// The summaries that reach chunk `k` or come after it.
    pub(crate) fn reaching(&self, k: u64) -> impl DoubleEndedIterator<Item = &ChunkSummary> {
        (self.partition_point(|s| s.end() <= k)..self.len()).map(|i| &self[i])
    }

    /// Chunks completed: every chunk before this one.
    pub fn chunk_count(&self) -> u64 {
        self.last().map_or(0, ChunkSummary::end)
    }

    /// Appends the summary of the next chunk(s); a quiet one joins a quiet run before it.
    pub fn push(&mut self, s: ChunkSummary) {
        debug_assert_eq!(s.first, self.chunk_count());
        if s.kind == ChunkKind::Quiet
            && let Some(last) = self.last()
            && last.kind == ChunkKind::Quiet
        {
            debug_assert_eq!(last.exit, s.entry);
            Arc::make_mut(self.entry(self.len() - 1)).count += s.count;
            return;
        }
        self.coarse += usize::from(s.coarse.is_some());
        self.append(s);
    }

    /// Bytes these summaries take in memory: the lists with their spare room, the summaries with
    /// their reference counts, and the coarse LODs.
    pub fn heap_bytes(&self) -> usize {
        let one = std::mem::size_of::<ChunkSummary>() + 2 * std::mem::size_of::<usize>();
        let lists: usize = self.pages.iter().map(|p| p.capacity() * std::mem::size_of::<usize>()).sum();
        let pages = self.pages.capacity() * std::mem::size_of::<usize>();
        pages + lists + (self.len() + self.skip) * one + self.coarse * std::mem::size_of::<CoarseLod>()
    }

    /// Drops every chunk before `k` (at most the completed ones): they become one quiet run from chunk 0 at
    /// the level chunk `k` begins with, which readers never read past the store's first sample.
    /// Returns the summaries dropped that had transitions, whose blobs are no longer needed.
    pub(crate) fn drop_head(&mut self, k: u64) -> Vec<Arc<ChunkSummary>> {
        if k == 0 || k > self.chunk_count() {
            return Vec::new();
        }
        let i = self.partition_point(|s| s.end() <= k);
        let entry = self.get(i).map(|s| s.entry).or(self.last().map(|s| s.exit)).unwrap_or_default();
        let all = self.pages.iter().flat_map(|p| p.iter()).skip(self.skip);
        let dropped: Vec<_> = all.take(i).filter(|s| s.kind != ChunkKind::Quiet).cloned().collect();
        self.coarse -= dropped.iter().filter(|s| s.coarse.is_some()).count();
        if let Some(s) = self.get(i)
            && s.kind == ChunkKind::Quiet
        {
            // a quiet run across `k` reaches back to chunk 0
            let s = Arc::make_mut(self.entry(i));
            s.count += s.first;
            s.first = 0;
            self.skip += i;
        } else {
            // the run takes the place of the last one dropped: `k` is a chunk's end, so there is one
            *self.entry(i - 1) = Arc::new(ChunkSummary::quiet(0, k, entry));
            self.skip += i - 1;
        }
        self.pages.drain(..self.skip / PAGE);
        self.skip %= PAGE;
        dropped
    }

    /// The chunks from `k` on (at most the completed ones) for a store with a file of its own, where
    /// nothing of them is yet. The chunks before are one quiet run, as [`Summaries::drop_head`] leaves it.
    pub(crate) fn continued(&self, k: u64) -> Summaries {
        let mut next = Summaries::default();
        if k > 0 {
            let entry = self.of(k).map(|s| s.entry).or(self.last().map(|s| s.exit)).unwrap_or_default();
            next.push(ChunkSummary::quiet(0, k, entry));
        }
        for s in self.reaching(k) {
            let mut s = s.clone();
            (s.payload_at, s.fine_at, s.coarse_at) = Default::default();
            if s.first < k {
                s.count = s.end() - k;
                s.first = k;
            }
            next.push(s);
        }
        next
    }

    /// Forgets every chunk from `k` on (a channel cut back to where the others end). Returns the
    /// level chunk `k` began with and, when chunk `k` had transitions, its summary, so its data can
    /// be taken up again; `None` when chunk `k` was not completed.
    pub(crate) fn cut_from(&mut self, k: u64) -> Option<(Level, Option<ChunkSummary>)> {
        let i = self.partition_point(|s| s.end() <= k);
        let mut s = self.get(i)?.clone();
        self.coarse -= self.iter().skip(i).filter(|s| s.coarse.is_some()).count();
        let at = i + self.skip;
        self.pages.truncate(at.div_ceil(PAGE));
        if !at.is_multiple_of(PAGE)
            && let Some(page) = self.pages.last_mut()
        {
            Arc::make_mut(page).truncate(at % PAGE);
        }
        let entry = s.entry;
        if s.kind == ChunkKind::Quiet {
            if s.first < k {
                s.count = k - s.first;
                self.append(s);
            }
            return Some((entry, None));
        }
        Some((entry, Some(s)))
    }
}

impl std::ops::Index<usize> for Summaries {
    type Output = ChunkSummary;
    fn index(&self, i: usize) -> &ChunkSummary {
        self.get(i).expect("a summary within the list")
    }
}

/// A chunk's transitions, as held in the cache. Immutable once the chunk is complete; readers
/// hold it through an `Arc`, so eviction never pulls data from under a reader.
#[derive(Debug, PartialEq, Eq)]
pub enum Payload {
    /// Ascending chunk-relative positions, each below 2^24; at most `MAX_OFFSETS` of them.
    Offsets(Box<[u32]>),
    /// `CHUNK_WORDS` words, sample k of the chunk in bit k % 64 of word k / 64. In a chunk that
    /// ends before 2^24 samples (the last one), bits past the end repeat the last level, so they
    /// never look like transitions.
    Bits(Box<[u64]>),
}

impl Payload {
    /// Bytes this payload occupies in memory, for the cache budget.
    pub fn heap_bytes(&self) -> usize {
        match self {
            Payload::Offsets(o) => o.len() * 4,
            Payload::Bits(_) => CHUNK_BITS_BYTES,
        }
    }

    pub fn kind(&self) -> ChunkKind {
        match self {
            Payload::Offsets(_) => ChunkKind::Offsets,
            Payload::Bits(_) => ChunkKind::Bits,
        }
    }

    /// A bits payload with every sample at `level`.
    pub fn bits_filled(level: Level) -> Self {
        Payload::Bits(vec![level.fill_word(); CHUNK_WORDS].into_boxed_slice())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn representation_follows_density() {
        assert_eq!(ChunkKind::for_transitions(0), ChunkKind::Quiet);
        assert_eq!(ChunkKind::for_transitions(1), ChunkKind::Offsets);
        assert_eq!(ChunkKind::for_transitions(MAX_OFFSETS), ChunkKind::Offsets);
        assert_eq!(ChunkKind::for_transitions(MAX_OFFSETS + 1), ChunkKind::Bits);
    }

    #[test]
    fn kind_bytes_round_trip() {
        for k in [ChunkKind::Quiet, ChunkKind::Offsets, ChunkKind::Bits] {
            assert_eq!(ChunkKind::from_byte(k as u8), Some(k));
        }
        assert_eq!(ChunkKind::from_byte(3), None);
    }

    fn active(first: u64) -> ChunkSummary {
        let mut s = ChunkSummary::quiet(first, 1, Level::Low);
        s.kind = ChunkKind::Offsets;
        s.transitions = 2;
        s
    }

    #[test]
    fn quiet_chunks_join_into_runs_and_every_chunk_is_found() {
        let mut s = Summaries::default();
        assert_eq!((s.chunk_count(), s.position(0)), (0, None));
        s.push(active(0));
        s.push(ChunkSummary::quiet(1, 1, Level::Low));
        s.push(ChunkSummary::quiet(2, 1 << 30, Level::Low));
        s.push(active((1 << 30) + 2));
        s.push(active((1 << 30) + 3));
        s.push(ChunkSummary::quiet((1 << 30) + 4, 1, Level::Low));
        assert_eq!(s.len(), 5, "the two quiet pushes became one run");
        assert_eq!(s.chunk_count(), (1 << 30) + 5);
        for (chunk, at) in [(0, 0), (1, 1), (2, 1), (1 << 29, 1), ((1 << 30) + 1, 1), ((1 << 30) + 2, 2)] {
            assert_eq!(s.position(chunk), Some(at), "chunk {chunk}");
        }
        assert_eq!(s.position((1 << 30) + 4), Some(4));
        assert_eq!(s.position((1 << 30) + 5), None, "not completed yet");
        assert_eq!(s.position(u64::MAX), None);
        assert_eq!(s.of((1 << 30) + 3).map(|c| c.first), Some((1 << 30) + 3));
    }

    /// Pages against a plain list: pushes, drops at the front and clones taken in between.
    #[test]
    fn pages_hold_what_a_list_would_and_clones_stay_as_they_were() {
        let mut s = Summaries::default();
        let mut plain: Vec<(u64, u64)> = Vec::new();
        let mut clones = Vec::new();
        let of = |s: &Summaries| s.iter().map(|c| (c.first, c.count)).collect::<Vec<_>>();
        let mut k = 0;
        for i in 0..1500u64 {
            if i % 7 == 3 {
                s.push(ChunkSummary::quiet(k, 5, Level::Low));
                plain.push((k, 5));
                k += 5;
            } else {
                s.push(active(k));
                plain.push((k, 1));
                k += 1;
            }
            if i % 90 == 0 {
                clones.push((s.clone(), plain.clone()));
            }
            if i % 170 == 169 {
                // sometimes at a chunk with transitions, sometimes inside a quiet run
                let to = k - 40 - i % 6;
                s.drop_head(to);
                let at = plain.iter().position(|(f, n)| f + n > to).unwrap();
                plain.drain(..at);
                if plain[0].1 > 1 {
                    plain[0] = (0, plain[0].0 + plain[0].1);
                } else {
                    plain.insert(0, (0, to));
                }
            }
            assert_eq!((s.len(), s.chunk_count()), (plain.len(), k));
        }
        clones.push((s.clone(), plain.clone()));
        s.cut_from(k - 300);
        assert_eq!(s.chunk_count(), k - 300);
        for (c, plain) in clones {
            assert_eq!(of(&c), plain);
            for (i, (first, count)) in plain.iter().enumerate() {
                assert_eq!(c.position(first + count - 1), Some(i));
            }
        }
    }

    #[test]
    fn cutting_keeps_the_chunks_before_and_trims_a_run() {
        let mut s = Summaries::default();
        s.push(active(0));
        s.push(ChunkSummary::quiet(1, 10, Level::Low));
        s.push(active(11));
        s.push(active(12));
        let (entry, active_k) = s.cut_from(12).unwrap();
        assert_eq!((entry, active_k.map(|c| c.first)), (Level::Low, Some(12)));
        assert_eq!(s.chunk_count(), 12);
        let (entry, active_k) = s.cut_from(5).unwrap();
        assert_eq!((entry, active_k.is_none()), (Level::Low, true));
        assert_eq!((s.len(), s.chunk_count()), (2, 5), "the run now ends at chunk 5");
        assert!(s.cut_from(1).is_some());
        assert_eq!(s.chunk_count(), 1, "a run cut at its first chunk is gone");
        assert!(s.cut_from(1).is_none(), "chunk 1 is not completed");
    }

    #[test]
    fn dropping_the_head_leaves_one_quiet_run_from_chunk_0() {
        let mut s = Summaries::default();
        s.push(active(0));
        s.push(ChunkSummary::quiet(1, 10, Level::Low));
        s.push(active(11));
        s.push(active(12));
        assert!(s.drop_head(14).is_empty(), "chunk 14 is not completed");
        // into the quiet run: it reaches back to chunk 0
        let dropped = s.drop_head(5);
        assert_eq!(dropped.iter().map(|c| c.first).collect::<Vec<_>>(), vec![0]);
        assert_eq!((s.len(), s[0].first, s[0].count), (3, 0, 11));
        assert_eq!(s.position(3), Some(0));
        assert_eq!(s.position(12), Some(2), "found by search once the list is shorter");
        let dropped = s.drop_head(12);
        assert_eq!(dropped.iter().map(|c| c.first).collect::<Vec<_>>(), vec![11]);
        assert_eq!((s.len(), s[0].count, s.chunk_count()), (2, 12, 13));
        assert_eq!(s.drop_head(13).len(), 1, "every completed chunk");
        assert_eq!((s.len(), s.chunk_count(), s.heap_bytes() > 0), (1, 13, true));
    }

    #[test]
    fn payload_memory_is_never_above_raw() {
        let o = Payload::Offsets(vec![0; MAX_OFFSETS as usize].into_boxed_slice());
        assert_eq!(o.heap_bytes(), CHUNK_BITS_BYTES);
        assert_eq!(Payload::bits_filled(Level::High).heap_bytes(), CHUNK_BITS_BYTES);
    }
}
