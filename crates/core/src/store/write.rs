//! Writing into the store: transition lists, per-channel bit blocks and packed samples (`docs/architecture.md`,
//! "Ingest"), and completing chunks (summary, coarse LOD, fine LOD for dense chunks).

use std::sync::Arc;

use super::bits::{self, idx, off32};
use super::chunk::{ChunkKind, ChunkSummary, Payload, Summaries};
use super::error::{StoreError, StoreResult};
use super::lod::{CoarseLod, FineLod};
use super::{
    CHUNK_SAMPLES, CHUNK_WORDS, COARSE_BUCKETS, COARSE_SHIFT, FINE_BUCKETS, FINE_LOD_MIN_TRANSITIONS,
    FINE_SHIFT, Level, MAX_OFFSETS, Sample, chunk_base, chunk_of,
};

/// The data of the chunk being written.
#[derive(Clone, Debug)]
pub(crate) enum OpenData {
    /// Chunk-relative transition positions so far.
    Offsets(Vec<u32>),
    /// Raw bits; valid up to the channel's `written_to`.
    Bits(Box<[u64]>),
}

#[derive(Clone, Debug)]
pub(crate) struct OpenChunk {
    pub entry: Level,
    pub data: Arc<OpenData>,
    pub transitions: u32,
}

/// A chunk just completed: its payload and fine LOD go into the cache.
pub(crate) struct Completed {
    pub chunk: u64,
    pub payload: Option<Payload>,
    pub fine: Option<FineLod>,
    pub coarse: Option<Box<CoarseLod>>,
}

/// One channel's chunks and its write position.
#[derive(Clone, Debug)]
pub(crate) struct ChannelState {
    /// Level at sample 0.
    pub initial: Level,
    /// Completed chunks; chunk k covers samples [k * 2^24, (k + 1) * 2^24). A run of quiet chunks
    /// is one summary.
    pub chunks: Summaries,
    /// The chunk being written, always chunk `chunks.chunk_count()`. `None` means `written_to` is
    /// at the start of that chunk and nothing of it has been written.
    pub open: Option<OpenChunk>,
    /// Level of the last written sample (the initial level before anything is written).
    pub level: Level,
    /// Every sample before this is known.
    pub written_to: Sample,
}

impl ChannelState {
    pub fn new(initial: Level) -> Self {
        ChannelState { initial, chunks: Summaries::default(), open: None, level: initial, written_to: 0 }
    }

    /// This channel from chunk `k` on (at most the completed ones), for a store that goes on with it.
    /// The chunk being written is shared until one of the two adds to it.
    pub fn continued(&self, k: u64) -> Self {
        let chunks = self.chunks.continued(k);
        let initial = chunks.first().map_or(self.initial, |s| s.entry);
        ChannelState {
            initial,
            chunks,
            open: self.open.clone(),
            level: self.level,
            written_to: self.written_to,
        }
    }

    /// Bytes this channel keeps in memory outside the cache: its summaries with their coarse
    /// LODs, and the chunk being written.
    pub fn heap_bytes(&self) -> usize {
        self.chunks.heap_bytes() + self.open_bytes()
    }

    /// The part of them in the chunk being written.
    pub fn open_bytes(&self) -> usize {
        match self.open.as_ref().map(|o| &*o.data) {
            Some(OpenData::Offsets(v)) => v.capacity() * 4,
            Some(OpenData::Bits(w)) => w.len() * 8,
            None => 0,
        }
    }

    fn open_chunk(&mut self) -> &mut OpenChunk {
        let entry = self.level;
        self.open.get_or_insert_with(|| OpenChunk {
            entry,
            data: Arc::new(OpenData::Offsets(Vec::new())),
            transitions: 0,
        })
    }

    /// Completes the open chunk with `len` samples (2^24 except at the end of a capture).
    fn complete_open(&mut self, len: u64, done: &mut Vec<Completed>) {
        let chunk = self.chunks.chunk_count();
        let (mut summary, payload, fine) = match self.open.take() {
            Some(open) => finalise(open, chunk, len, self.level),
            None => (ChunkSummary::quiet(chunk, 1, self.level), None, None),
        };
        // the coarse LOD goes into the cache with the payload; it comes back through it
        let coarse = summary.coarse.take().and_then(|c| Arc::try_unwrap(c).ok()).map(Box::new);
        self.chunks.push(summary);
        if payload.is_some() || fine.is_some() {
            done.push(Completed { chunk, payload, fine, coarse });
        }
    }

    /// Extends the channel at its current level up to `target`. Whole quiet chunks join the quiet
    /// run at the end in one step, so this costs the same however far `target` is.
    pub fn fill_to(&mut self, target: Sample, done: &mut Vec<Completed>) {
        while self.written_to < target {
            let k = chunk_of(self.written_to);
            let base = chunk_base(k);
            let end = chunk_base(k + 1);
            if self.open.is_none() && target >= end {
                let n = chunk_of(target) - k;
                self.chunks.push(ChunkSummary::quiet(k, n, self.level));
                self.written_to = chunk_base(k + n);
                continue;
            }
            let to = target.min(end);
            let (from, level) = (self.written_to - base, self.level);
            if let OpenData::Bits(w) = Arc::make_mut(&mut self.open_chunk().data) {
                bits::fill(w, from, to - base, level);
            }
            self.written_to = to;
            if to == end {
                self.complete_open(CHUNK_SAMPLES, done);
            }
        }
    }

    /// Appends the edges at the start of `edges` that sit in the open chunk's list of offsets,
    /// in one go, and returns how many it took (0 when the first needs the general path: it is at
    /// sample 0, in another chunk than the write position, the chunk's last sample, or the
    /// chunk's list is full). The edges must be ascending and at or after `written_to`; the
    /// run ends before the first that is not, so the caller sees it. The same state as `toggle_at`
    /// for each of them, without its per-edge bookkeeping.
    pub fn push_edge_run(&mut self, edges: &[Sample]) -> usize {
        let Some(&first) = edges.first() else { return 0 };
        let chunk = chunk_of(first);
        if first == 0 || first < self.written_to || chunk_of(self.written_to) != chunk {
            return 0;
        }
        // the chunk's last sample completes it: that edge takes the general path
        let (base, limit) = (chunk_base(chunk), chunk_base(chunk + 1) - 1);
        let written_to = self.written_to;
        let level = self.level;
        let open = self.open_chunk();
        // an edge must be at or after this: the write position, then the one after the last taken
        let mut next = written_to;
        let mut taken = 0;
        match Arc::make_mut(&mut open.data) {
            OpenData::Offsets(offsets) => {
                let room = (MAX_OFFSETS as usize).saturating_sub(offsets.len());
                for &edge in edges.iter().take(room) {
                    if edge < next || edge >= limit {
                        break;
                    }
                    next = edge + 1;
                    taken += 1;
                }
                offsets.extend(edges[..taken].iter().map(|&edge| off32(edge - base)));
            }
            OpenData::Bits(words) => {
                // the chunk is raw bits: the stretch before an edge is filled with the level it
                // had, and the edge's own bit takes the new one
                let (mut level, mut from) = (level, written_to - base);
                for &edge in edges {
                    if edge < next || edge >= limit {
                        break;
                    }
                    let at = edge - base;
                    bits::fill(words, from, at, level);
                    let (word, bit) = (bits::idx(at / 64), 1u64 << (at % 64));
                    if level == Level::Low {
                        words[word] |= bit;
                    } else {
                        words[word] &= !bit;
                    }
                    level = !level;
                    from = at + 1;
                    next = edge + 1;
                    taken += 1;
                }
            }
        }
        if taken > 0 {
            open.transitions += u32::try_from(taken).unwrap_or(u32::MAX);
            if taken % 2 == 1 {
                self.level = !self.level;
            }
            self.written_to = next;
        }
        taken
    }

    /// The level changes at sample `e` (at or after `written_to`). At sample 0 this sets the
    /// initial level instead: the first data defines it, and chunk 0 has no edge at offset 0.
    pub fn toggle_at(&mut self, e: Sample, done: &mut Vec<Completed>) {
        if e == 0 {
            self.initial = !self.initial;
            self.level = self.initial;
            self.fill_to(1, done);
            return;
        }
        self.fill_to(e, done);
        let base = chunk_base(chunk_of(e));
        let off = off32(e - base);
        let level = !self.level;
        // The open chunk must exist before the level flips: its entry is the level before the edge.
        let open = self.open_chunk();
        open.transitions += 1;
        match Arc::make_mut(&mut open.data) {
            OpenData::Offsets(v) => {
                v.push(off);
                if v.len() > MAX_OFFSETS as usize {
                    let bits = offsets_to_bits(open.entry, v, u64::from(off) + 1);
                    open.data = Arc::new(OpenData::Bits(bits));
                }
            }
            OpenData::Bits(w) => bits::fill(w, u64::from(off), u64::from(off) + 1, level),
        }
        self.level = level;
        self.written_to = e + 1;
        if self.written_to == chunk_base(chunk_of(e) + 1) {
            self.complete_open(CHUNK_SAMPLES, done);
        }
    }

    /// Appends `n` samples given as bits of `src` from bit `off`. Each piece is counted first;
    /// it is extracted to offsets while the chunk stays at or below `MAX_OFFSETS` transitions,
    /// otherwise the chunk becomes raw bits (`docs/architecture.md`).
    pub fn push_bits(&mut self, src: &[u64], off: u64, n: u64, done: &mut Vec<Completed>) {
        if n == 0 {
            return;
        }
        if self.written_to == 0 {
            self.initial = bits::get(src, off);
            self.level = self.initial;
        }
        let mut p = 0u64;
        while p < n {
            let k = chunk_of(self.written_to);
            let base = chunk_base(k);
            let end = chunk_base(k + 1);
            let m = (n - p).min(end - self.written_to);
            let at = self.written_to - base;
            let prev = self.level;
            let (t, last) = bits::count_transitions(src, off + p, m, prev);
            let t = u32::try_from(t).unwrap_or(u32::MAX);
            let open = self.open_chunk();
            let fits = matches!(*open.data, OpenData::Offsets(_)) && open.transitions + t <= MAX_OFFSETS;
            if fits {
                if let OpenData::Offsets(v) = Arc::make_mut(&mut open.data) {
                    bits::for_each_transition(src, off + p, m, prev, |r| v.push(off32(at + r)));
                }
            } else {
                if let OpenData::Offsets(v) = &*open.data {
                    let bits = offsets_to_bits(open.entry, v, at);
                    open.data = Arc::new(OpenData::Bits(bits));
                }
                if let OpenData::Bits(w) = Arc::make_mut(&mut open.data) {
                    bits::copy(w, at, src, off + p, m);
                }
            }
            open.transitions += t;
            self.level = last;
            self.written_to += m;
            p += m;
            if self.written_to == end {
                self.complete_open(CHUNK_SAMPLES, done);
            }
        }
    }

    /// Whether cutting this channel back to `end` reopens a completed chunk with transitions, whose
    /// payload [`ChannelState::cut_to`] then needs: that chunk's index.
    pub fn cut_reopens(&self, end: Sample) -> Option<u64> {
        let k = chunk_of(end);
        let reopens = self.written_to > end
            && end > chunk_base(k)
            && self.chunks.of(k).is_some_and(|s| s.kind != ChunkKind::Quiet);
        reopens.then_some(k)
    }

    /// Forgets what was written from `end` on (`end` below `written_to`), so the channel ends
    /// where the others do. `payload` is the payload of chunk [`ChannelState::cut_reopens`] names.
    pub fn cut_to(&mut self, end: Sample, payload: Option<&Payload>) {
        if self.written_to <= end {
            return;
        }
        let k = chunk_of(end);
        let within = end - chunk_base(k);
        if k < self.chunks.chunk_count() {
            let (entry, active) = self.chunks.cut_from(k).unwrap_or((self.level, None));
            let data = match (active.as_ref(), payload) {
                (Some(_), Some(Payload::Offsets(o))) => OpenData::Offsets(o.to_vec()),
                (Some(_), Some(Payload::Bits(w))) => OpenData::Bits(w.clone()),
                _ => OpenData::Offsets(Vec::new()),
            };
            self.open = Some(OpenChunk { entry, data: Arc::new(data), transitions: 0 });
        }
        self.level = match &mut self.open {
            Some(open) if within > 0 => match Arc::make_mut(&mut open.data) {
                OpenData::Offsets(v) => {
                    v.retain(|&o| u64::from(o) < within);
                    open.transitions = off32(v.len() as u64);
                    if v.len() % 2 == 1 { !open.entry } else { open.entry }
                }
                OpenData::Bits(w) => {
                    let (t, last) = bits::count_transitions(w, 0, within, open.entry);
                    open.transitions = u32::try_from(t).unwrap_or(u32::MAX);
                    last
                }
            },
            Some(open) => {
                let entry = open.entry;
                self.open = None;
                entry
            }
            None => self.level,
        };
        self.written_to = end;
    }

    /// Completes the last, partial chunk at `end` (the capture's sample count).
    pub fn finish(&mut self, end: Sample, done: &mut Vec<Completed>) {
        self.fill_to(end, done);
        if self.open.is_some() {
            let len = end - chunk_base(self.chunks.chunk_count());
            self.complete_open(len, done);
        }
    }
}

/// Raw bits from offsets, valid up to `upto`; the rest is filled with the last level.
fn offsets_to_bits(entry: Level, offs: &[u32], upto: u64) -> Box<[u64]> {
    let mut w = vec![0u64; CHUNK_WORDS].into_boxed_slice();
    let mut level = entry;
    let mut from = 0u64;
    for &o in offs {
        bits::fill(&mut w, from, u64::from(o), level);
        level = !level;
        from = u64::from(o);
    }
    bits::fill(&mut w, from, upto.max(from), level);
    bits::fill(&mut w, upto.max(from), CHUNK_SAMPLES, level);
    w
}

/// LOD buckets of `1 << shift` samples from strictly ascending offsets.
///
/// The level at a bucket's first sample is worked out from whether each bucket before it holds an
/// odd number of edges, not by walking the edges beside the buckets: a branch for each edge cannot
/// be guessed on a busy signal, and this is the store's largest cost there.
fn lod_from_offsets(offs: &[u32], entry: Level, shift: u32, buckets: usize) -> (Vec<u16>, Vec<u8>) {
    let mut counts = vec![0u16; buckets];
    let mut levels = vec![0u8; buckets / 8];
    // for each bucket: bit 0, it holds an odd number of edges; bit 1, one is on its first sample
    let mut marks = vec![0u8; buckets];
    let first = (1u32 << shift) - 1;
    for &o in offs {
        let bucket = (o >> shift) as usize;
        counts[bucket] = counts[bucket].saturating_add(1);
        marks[bucket] = (marks[bucket] ^ 1) | (u8::from(o & first == 0) << 1);
    }
    let mut level = entry as u8;
    for (j, mark) in marks.iter().enumerate() {
        levels[j / 8] |= (level ^ (mark >> 1)) << (j % 8);
        level ^= mark & 1;
    }
    (counts, levels)
}

fn coarse_from(counts: Vec<u16>, levels: Vec<u8>) -> Arc<CoarseLod> {
    let mut c = CoarseLod { counts: [0; COARSE_BUCKETS], start_levels: [0; COARSE_BUCKETS / 8] };
    c.counts.copy_from_slice(&counts);
    c.start_levels.copy_from_slice(&levels);
    Arc::new(c)
}

/// The coarse buckets of a chunk's fine ones.
fn coarse_of(fine: &FineLod) -> (Vec<u16>, Vec<u8>) {
    let mut counts = vec![0u16; COARSE_BUCKETS];
    let mut levels = vec![0u8; COARSE_BUCKETS / 8];
    let per = FINE_BUCKETS / COARSE_BUCKETS;
    for j in 0..COARSE_BUCKETS {
        let sum: u32 = fine.counts[j * per..(j + 1) * per].iter().map(|&c| u32::from(c)).sum();
        counts[j] = u16::try_from(sum).unwrap_or(u16::MAX);
        levels[j / 8] |= (fine.start_level(j * per) as u8) << (j % 8);
    }
    (counts, levels)
}

/// Builds the summary, payload and fine LOD of completed chunk `chunk` of `len` samples whose
/// last sample is at level `exit`.
fn finalise(
    open: OpenChunk,
    chunk: u64,
    len: u64,
    exit: Level,
) -> (ChunkSummary, Option<Payload>, Option<FineLod>) {
    let entry = open.entry;
    let mut summary = ChunkSummary::quiet(chunk, 1, entry);
    summary.exit = exit;
    match Arc::unwrap_or_clone(open.data) {
        OpenData::Offsets(offs) => {
            let t = off32(offs.len() as u64);
            if t == 0 {
                return (summary, None, None);
            }
            let fine = (t > FINE_LOD_MIN_TRANSITIONS).then(|| {
                let (fc, fl) = lod_from_offsets(&offs, entry, FINE_SHIFT, FINE_BUCKETS);
                FineLod { counts: fc.into_boxed_slice(), start_levels: fl.into_boxed_slice() }
            });
            // the coarse buckets are the fine ones summed, where those were made
            let (cc, cl) = match &fine {
                Some(fine) => coarse_of(fine),
                None => lod_from_offsets(&offs, entry, COARSE_SHIFT, COARSE_BUCKETS),
            };
            summary.coarse = Some(coarse_from(cc, cl));
            summary.kind = ChunkKind::Offsets;
            summary.transitions = t;
            summary.has_fine = fine.is_some();
            (summary, Some(Payload::Offsets(offs.into_boxed_slice())), fine)
        }
        OpenData::Bits(mut w) => {
            bits::fill(&mut w, len, CHUNK_SAMPLES, exit);
            // Fine counts from popcounts: a fine bucket is 4 words.
            let mut fine = FineLod::new();
            let mut prev = entry as u64;
            let mut total = 0u64;
            for (j, words) in w.as_chunks::<4>().0.iter().enumerate() {
                let mut c = 0u32;
                for &x in words {
                    c += (x ^ ((x << 1) | prev)).count_ones();
                    prev = x >> 63;
                }
                fine.counts[j] = u16::try_from(c).unwrap_or(u16::MAX);
                fine.start_levels[j / 8] |= u8::from(words[0] & 1 == 1) << (j % 8);
                total += u64::from(c);
            }
            let (cc, cl) = coarse_of(&fine);
            let t = u32::try_from(total).unwrap_or(u32::MAX);
            if t == 0 {
                return (summary, None, None);
            }
            summary.coarse = Some(coarse_from(cc, cl));
            summary.transitions = t;
            summary.has_fine = t > FINE_LOD_MIN_TRANSITIONS;
            let fine = summary.has_fine.then_some(fine);
            if t <= MAX_OFFSETS {
                let mut offs = Vec::with_capacity(idx(u64::from(t)));
                bits::for_each_transition(&w, 0, CHUNK_SAMPLES, entry, |r| offs.push(off32(r)));
                summary.kind = ChunkKind::Offsets;
                (summary, Some(Payload::Offsets(offs.into_boxed_slice())), fine)
            } else {
                summary.kind = ChunkKind::Bits;
                (summary, Some(Payload::Bits(w)), fine)
            }
        }
    }
}

/// Checks that `slot` exists.
pub(crate) fn check_slot(slot: usize, channels: usize) -> StoreResult<()> {
    if slot < channels { Ok(()) } else { Err(StoreError::NoSuchChannel { slot, channels }) }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The general path, one edge at a time.
    fn one_by_one(edges: &[Sample]) -> (String, Vec<u64>) {
        let mut state = ChannelState::new(Level::Low);
        let mut done = Vec::new();
        for &e in edges {
            state.toggle_at(e, &mut done);
        }
        (format!("{state:?}"), done.iter().map(|c| c.chunk).collect())
    }

    /// What `push_edges` does: runs where the fast path takes them, the rest one at a time.
    fn in_runs(edges: &[Sample]) -> (String, Vec<u64>) {
        let mut state = ChannelState::new(Level::Low);
        let mut done = Vec::new();
        let mut rest = edges;
        while let Some(&e) = rest.first() {
            let taken = state.push_edge_run(rest);
            if taken > 0 {
                rest = &rest[taken..];
            } else {
                state.toggle_at(e, &mut done);
                rest = &rest[1..];
            }
        }
        (format!("{state:?}"), done.iter().map(|c| c.chunk).collect())
    }

    fn same(edges: &[Sample], what: &str) {
        assert_eq!(one_by_one(edges), in_runs(edges), "{what}");
    }

    /// A stream of ascending edges with strides from 1 to `most`.
    fn strided(count: usize, most: u64, seed: u64) -> Vec<Sample> {
        let mut state = seed;
        let mut at = 1;
        (0..count)
            .map(|_| {
                state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
                at += 1 + (state >> 33) % most;
                at
            })
            .collect()
    }

    #[test]
    fn edges_in_runs_leave_the_channel_as_one_by_one_does() {
        same(&[], "nothing");
        same(&[1], "one edge");
        same(&[0, 1, 2, 3], "an edge at sample 0 first");
        same(&strided(1_000, 40, 1), "a few edges");
        same(&strided(300_000, 90, 2), "across a chunk boundary");
        // quiet chunks between edges
        same(&[5, 9, CHUNK_SAMPLES * 3 + 4, CHUNK_SAMPLES * 3 + 5, CHUNK_SAMPLES * 7], "quiet chunks");
    }

    #[test]
    fn a_chunk_with_more_edges_than_a_list_holds_becomes_bits_the_same_way() {
        // 1.2 million edges at strides of 1 to 25: over MAX_OFFSETS in the first chunk, then more
        same(&strided(1_200_000, 25, 3), "dense");
    }

    #[test]
    fn the_last_sample_of_a_chunk_and_the_edges_around_it() {
        let last = CHUNK_SAMPLES - 1;
        same(&[7, last - 1, last], "an edge on the last sample");
        same(&[7, last, last + 1, last + 2], "and after it");
        same(&[last], "alone");
        same(&[CHUNK_SAMPLES, CHUNK_SAMPLES + 1], "the first of the next chunk");
        same(&[CHUNK_SAMPLES * 2 - 1, CHUNK_SAMPLES * 2], "across two chunks");
    }

    #[test]
    fn a_run_ends_before_an_edge_that_is_not_after_the_one_before() {
        let mut state = ChannelState::new(Level::Low);
        // 10, 20 go in; 20 again is not after 20: the run ends and the caller sees it
        assert_eq!(state.push_edge_run(&[10, 20, 20, 30]), 2);
        assert_eq!(state.written_to, 21);
        assert_eq!(state.push_edge_run(&[20, 30]), 0, "before the write position");
        assert_eq!(state.push_edge_run(&[25, 24]), 1);
        assert_eq!(state.push_edge_run(&[]), 0);
        assert_eq!(state.level, Level::High, "three edges");
    }

    #[test]
    fn lod_buckets_hold_what_walking_the_edges_gives() {
        for (shift, buckets) in [(COARSE_SHIFT, COARSE_BUCKETS), (FINE_SHIFT, FINE_BUCKETS)] {
            let size = 1u32 << shift;
            // edges on, before and after a bucket's first sample, several in one, none in most,
            // and a bucket with more than a count holds
            let mut offs = vec![1, size - 1, size, size + 1, 3 * size, 7 * size - 1, 9 * size];
            offs.extend((11 * size..12 * size).step_by(3));
            offs.extend(20 * size..21 * size);
            offs.push((buckets as u32) * size - 1);
            for entry in [Level::Low, Level::High] {
                let (counts, levels) = lod_from_offsets(&offs, entry, shift, buckets);
                for bucket in 0..buckets {
                    let start = bucket as u32 * size;
                    let inside = offs.iter().filter(|&&o| o >> shift == bucket as u32).count();
                    assert_eq!(counts[bucket], u16::try_from(inside).unwrap_or(u16::MAX), "{bucket}");
                    let before = offs.partition_point(|&o| o <= start);
                    let level = if before % 2 == 0 { entry } else { !entry };
                    assert_eq!(levels[bucket / 8] >> (bucket % 8) & 1, level as u8, "{shift} {bucket}");
                }
            }
        }
    }
}
