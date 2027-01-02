//! Reading a channel 64 samples at a time (`docs/architecture.md`, "Reading"): for a search that
//! compares many samples at once and wants to pass over stretches where nothing changes.

use super::bits::idx;
use super::channels::CaptureStore;
use super::error::StoreResult;
use super::read::ChunkView;
use super::write::check_slot;
use super::{Level, Sample, chunk_base, chunk_of};

/// 64 samples of one channel. The first is a multiple of 64.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Word {
    /// The level of each sample, the first in bit 0. Bits of samples that are not written yet
    /// mean nothing.
    pub levels: u64,
    /// The level just before the first sample.
    pub before: Level,
    /// No sample from the first one up to this one, which is not included, has another level than
    /// `before`. It can lie far beyond the word; there may be more of the same after it.
    pub steady: Sample,
}

impl Word {
    /// The samples whose level differs from the sample before them.
    pub const fn edges(&self) -> u64 {
        self.levels ^ ((self.levels << 1) | self.before as u64)
    }
}

/// Words of one channel, fastest for increasing positions.
pub struct WordReader<'a> {
    store: &'a CaptureStore,
    slot: usize,
    view: Option<ChunkView<'a>>,
    /// Chunks of offsets: how many of them lie before the chunk offset `seen` (`u64::MAX` when none
    /// were counted yet).
    passed: usize,
    seen: u64,
    /// The stretch without a transition found last, so that it is looked through once.
    still: Option<(Sample, Sample, Level)>,
}

impl CaptureStore {
    /// A reader of `slot` that gives 64 samples at a time.
    pub fn words(&self, slot: usize) -> StoreResult<WordReader<'_>> {
        check_slot(slot, self.slots())?;
        Ok(WordReader { store: self, slot, view: None, passed: 0, seen: 0, still: None })
    }
}

impl WordReader<'_> {
    /// The word that holds sample `s`.
    #[inline]
    pub fn word(&mut self, s: Sample) -> StoreResult<Word> {
        self.store.check_sample(s)?;
        let start = s & !63;
        if let Some((from, to, level)) = self.still
            && from <= start
            && start + 64 <= to
        {
            return Ok(Word { levels: level.fill_word(), before: level, steady: to });
        }
        let k = chunk_of(start);
        let view = match &mut self.view {
            Some(view) if view.chunk == k => view,
            view => {
                // a quiet chunk, or a run of them
                if let Some(run) = self.store.channels[self.slot].chunks.of(k)
                    && run.transitions == 0
                {
                    let to = chunk_base(run.end());
                    self.still = Some((start, to, run.entry));
                    return Ok(Word { levels: run.entry.fill_word(), before: run.entry, steady: to });
                }
                self.seen = u64::MAX;
                view.insert(self.store.view(self.slot, k)?)
            }
        };
        let off = start - chunk_base(k);
        let (levels, before, steady) = if let Some(words) = view.words() {
            in_bits(words, off, view.entry)
        } else {
            let offsets = view.offsets().unwrap_or(&[]);
            if off < self.seen {
                self.passed = offsets.partition_point(|&x| u64::from(x) < off);
            }
            while offsets.get(self.passed).is_some_and(|&x| u64::from(x) < off) {
                self.passed += 1;
            }
            self.seen = off;
            in_offsets(offsets, self.passed, off, view.entry)
        };
        let steady = chunk_base(k) + steady.min(view.len);
        if start + 64 <= steady {
            self.still = Some((start, steady, before));
        }
        Ok(Word { levels, before, steady })
    }
}

/// The word at `off` of a chunk of raw bits, the level before it, and where that level ends.
#[inline]
fn in_bits(words: &[u64], off: u64, entry: Level) -> (u64, Level, u64) {
    let at = idx(off / 64);
    let before = if at == 0 { entry } else { Level::from_bit(words[at - 1] >> 63) };
    let fill = before.fill_word();
    let same = words[at..].iter().take_while(|&&w| w == fill).count();
    let rest = words.get(at + same).map_or(0, |w| u64::from((w ^ fill).trailing_zeros()));
    (words[at], before, off + same as u64 * 64 + rest)
}

/// The same in a chunk of transition offsets, `passed` of which lie before `off`.
#[inline]
fn in_offsets(offsets: &[u32], passed: usize, off: u64, entry: Level) -> (u64, Level, u64) {
    let before = if passed % 2 == 1 { !entry } else { entry };
    let next = offsets[passed..].iter().map(|&x| u64::from(x));
    // each transition turns every sample from it on
    let levels = next
        .clone()
        .take_while(|&x| x < off + 64)
        .fold(before.fill_word(), |w, x| w ^ (u64::MAX << (x - off)));
    (levels, before, next.clone().next().unwrap_or(u64::MAX))
}
