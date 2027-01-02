//! Reads a block of changes (`devices/fnirsi-dla/docs/packed-stream.md`, "Blocks of changes") for
//! [`Decoder`](crate::packed::Decoder), which takes one only when it is told that the design sends
//! them. A block is read and checked whole before any of its samples goes on, so that a block that
//! is refused has given nothing.

use super::{AS_BEFORE, AS_LAST, MASK, MOST_WORDS, ONLY};
use crate::packed::{Block, PAYLOAD, PAYLOAD_WORDS, Run, USED, Width};

/// The most changes a block holds: one takes two groups of 4 bits at least, and the first word of
/// samples takes 8.
const MOST_CHANGES: usize = (PAYLOAD_WORDS * 8 - 8) / 2;

/// What a mask of changed groups says: how the groups that follow it, side by side, come to their
/// places in the word.
#[derive(Clone, Copy)]
struct Spread {
    /// The lowest bit of each group the mask names.
    lowest: u32,
    /// The groups that come to their place by a step of 4, of 2 and of 1 group, where the step
    /// brings them. The steps are in this order, so that no group lands on another.
    by: [u32; 3],
    /// How many groups the mask names.
    count: u32,
}

impl Spread {
    const fn groups(self, side_by_side: u32) -> u32 {
        let [four, two, one] = self.by;
        let groups = side_by_side & !four | side_by_side << 16 & four;
        let groups = groups & !two | groups << 8 & two;
        let groups = groups & !one | groups << 4 & one;
        groups & (self.lowest * 0xF)
    }
}

/// [`Spread`] of every mask, so that a change is put together without a branch that no processor
/// can guess: a dense block is hundreds of changes, each of other groups than the last.
const SPREAD: [Spread; 256] = {
    let mut table = [Spread { lowest: 0, by: [0; 3], count: 0 }; 256];
    let mut mask = 0;
    while mask < 256 {
        let mut spread = Spread { lowest: 0, by: [0; 3], count: 0 };
        let mut group = 0;
        while group < 8 {
            if mask >> group & 1 != 0 {
                spread.lowest |= 1 << (4 * group);
                // it is group number `count` of those that follow the mask
                let steps = group - spread.count;
                let mut at = spread.count;
                let mut step = 0;
                while step < 3 {
                    let groups = 4 >> step;
                    if steps & groups != 0 {
                        at += groups;
                        spread.by[step] |= 0xF << (4 * at);
                    }
                    step += 1;
                }
                spread.count += 1;
            }
            group += 1;
        }
        table[mask] = spread;
        mask += 1;
    }
    table
};

/// How many groups follow a gap: by the group that says what changed and the two after it, which
/// are a mask of groups or not. Where the next change begins depends on it, so this one look-up is
/// most of what a dense block waits for.
#[allow(clippy::cast_possible_truncation)] // a mask names 8 groups at most
const FOLLOW: [u8; 1 << 12] = {
    let mut table = [0; 1 << 12];
    let mut groups = 0u32;
    while groups < 1 << 12 {
        table[groups as usize] = match groups & 0xF {
            AS_LAST | AS_BEFORE => 1,
            MASK => 3 + (groups >> 4).count_ones() as u8,
            ONLY.. => 2,
            // no change begins so
            _ => 1,
        };
        groups += 1;
    }
    table
};

/// The groups of a payload in order, the next one lowest. Past the payload they are 0.
struct Groups<'a> {
    bytes: &'a [u8; PAYLOAD_WORDS * 4 + 8],
    /// The byte that comes after those that are whole in `next`.
    at: usize,
    next: u64,
    /// The bits of `next` that are filled.
    filled: u32,
}

impl Groups<'_> {
    /// Fills `next` up to 14 groups at least.
    #[inline]
    fn fill(&mut self) {
        let more = self.bytes.get(self.at..).and_then(|from| from.first_chunk());
        self.next |= more.map_or(0, |more| u64::from_le_bytes(*more)) << self.filled;
        self.at += ((63 - self.filled) / 8) as usize;
        self.filled |= 56;
    }

    /// Goes on by `groups`, fewer than 15 and no more than are filled.
    #[inline]
    const fn skip(&mut self, groups: u32) {
        self.next >>= 4 * groups;
        self.filled -= 4 * groups;
    }
}

/// What the last block of changes that was read holds.
pub(in crate::packed) struct Changes {
    /// Words of samples in the block.
    words: u32,
    /// The first of them.
    first: u32,
    /// The bits between a sample and the one it is compared with.
    apart: u32,
    /// The words with a change after it: which word of the block, and its change.
    changes: [(u32, u32); MOST_CHANGES],
    count: usize,
}

impl Changes {
    pub(in crate::packed) const fn new() -> Self {
        Self { words: 0, first: 0, apart: 32, changes: [(0, 0); MOST_CHANGES], count: 0 }
    }

    /// Reads the block's payload, or says what of it is not as the layout says. Nothing is read
    /// outside the block, whatever its words are.
    pub(in crate::packed) fn read(&mut self, block: &Block, width: Width) -> Result<(), &'static str> {
        let (used, words) = ((block[USED] & 0xFF) as usize, block[USED] >> 8 & 0xF_FFFF);
        let apart = 1u32.checked_shl(block[USED] >> 28).unwrap_or(0);
        // 4 lanes may be folded: 2 or 1 channels
        let fits = apart == width.bits() || width == Width::W4 && matches!(apart, 1 | 2);
        if !fits {
            return Err("the distance between the samples compared does not fit the channels");
        }
        if used > PAYLOAD_WORDS {
            return Err("more words are used than a block has");
        }
        if words as usize > MOST_WORDS {
            return Err("it holds more words of samples than a block of changes may");
        }
        if (used == 0) != (words == 0) {
            return Err("the words used do not fit the number of samples");
        }
        (self.words, self.first, self.apart, self.count) = (words, block[PAYLOAD], apart, 0);

        let mut bytes = [0; PAYLOAD_WORDS * 4 + 8];
        for (four, word) in bytes.as_chunks_mut::<4>().0.iter_mut().zip(&block[PAYLOAD..PAYLOAD + used]) {
            *four = word.to_le_bytes();
        }
        let mut groups = Groups { bytes: &bytes, at: 4, next: 0, filled: 0 };
        // in groups of 4 bits: where the next is, and where the words used end
        let (mut at, end) = (8, used * 8);
        // the word of samples the last change is of, that change and the one before it
        let (mut word, mut last, mut before) = (0u32, 0u32, 0u32);
        while at < end {
            groups.fill();
            let from = at;
            let code = number(groups.next, 1);
            let (gap, takes) = match code {
                0..12 => (code, 1),
                12 => (12 + number(groups.next >> 4, 1), 2),
                13 => (28 + number(groups.next >> 4, 2), 3),
                _ => {
                    let gap = 284 + ((code - 14) << 16) + number(groups.next >> 4, 4);
                    groups.skip(4);
                    groups.fill();
                    at += 4;
                    (gap, 1)
                }
            };
            let next = groups.next >> (4 * takes);
            let what = number(next, 1);
            // no pair of groups was left, or it is the pair of zeros that ends the changes
            if from + 1 == end || what == 0 && code == 0 {
                if from + 8 <= end {
                    return Err("its changes end before the words used do");
                }
                if block[PAYLOAD + used - 1] >> (4 * (from % 8)) != 0 {
                    return Err("something follows the end of its changes");
                }
                break;
            }
            // All three ways to say a change are worked out and one is taken, without a branch:
            // which one it is changes from one to the next.
            let repeats = matches!(what, AS_LAST | AS_BEFORE);
            let only = what >= ONLY;
            let mask = if only { 1 << (what & 7) } else { number(next >> 4, 2) };
            let spread = SPREAD[mask as usize & 0xFF];
            let changed = spread.groups(number(next >> (if only { 4 } else { 12 }), 8));
            let change = match (repeats, what == AS_LAST) {
                (false, _) => changed,
                (true, true) => last,
                (true, false) => before,
            };
            let goes_on = takes + u32::from(FOLLOW[number(next, 3) as usize & 0xFFF]);
            groups.skip(goes_on);
            at += goes_on as usize;
            word += gap + 1;
            let whole = (changed | changed >> 1 | changed >> 2 | changed >> 3) & 0x1111_1111 == spread.lowest;
            let said = repeats || whole && (only || what == MASK && spread.count >= 2);
            if !said || change == 0 || at > end || word >= words {
                return Err(match what {
                    AS_LAST | AS_BEFORE if change == 0 => {
                        "a change is said to be one that the block does not have"
                    }
                    0 | 4..ONLY => "what changed is said by a code that has no meaning",
                    MASK if spread.count < 2 => "a mask of changed groups names fewer than two",
                    _ if at > end => "its last change runs past the words used",
                    MASK | ONLY.. if !whole => "a group that is said to have changed has not",
                    _ => "its changes are of more words than it holds",
                });
            }
            self.changes[self.count] = (word, change);
            self.count += 1;
            (before, last) = (last, change);
        }
        Ok(())
    }

    /// The samples of the block.
    pub(in crate::packed) fn samples(&self, width: Width) -> u64 {
        u64::from(self.words) * u64::from(32 / width.bits())
    }

    /// Whether a quarter of the words or more change: such a block is less work as words than
    /// as runs.
    pub(in crate::packed) const fn dense(&self) -> bool {
        self.count > 0 && self.count * 4 >= self.words as usize
    }

    /// Appends the samples as whole words, as a plain block would hold them.
    pub(in crate::packed) fn words_into(&self, width: Width, out: &mut Vec<u32>) {
        if self.words == 0 {
            return;
        }
        let start = out.len();
        out.resize(start + self.words as usize, 0);
        let words = &mut out[start..];
        match (width, self.apart) {
            (Width::W4, 1) => self.undo::<1>(words),
            (Width::W4, 2) => self.undo::<2>(words),
            (Width::W4, _) => self.undo::<4>(words),
            (Width::W8, _) => self.undo::<8>(words),
            (Width::W16, _) => self.undo::<16>(words),
            (Width::W32, _) => self.undo::<32>(words),
        }
    }

    /// The block's words into `words`, which has one for each. `APART` are the bits between a
    /// sample and the one it is compared with.
    fn undo<const APART: u32>(&self, words: &mut [u32]) {
        let (mut last, mut next) = (self.first, 1);
        words[0] = last;
        for &(place, change) in &self.changes[..self.count] {
            let place = place as usize;
            if place > next {
                // the words without a change: every sample is the last one before
                last = repeated(last, APART);
                words[next..place].fill(last);
            }
            last = undone(change, last, APART);
            words[place] = last;
            next = place + 1;
        }
        words[next..].fill(repeated(last, APART));
    }

    /// Hands the samples on as runs, the first at `index`. Two runs that follow each other have
    /// different values.
    pub(in crate::packed) fn hand_out<F: FnMut(Run) + ?Sized>(&self, width: Width, index: u64, sink: &mut F) {
        match (width, self.apart) {
            (Width::W4, 1) => self.runs::<4, 1, F>(index, sink),
            (Width::W4, 2) => self.runs::<4, 2, F>(index, sink),
            (Width::W4, _) => self.runs::<4, 4, F>(index, sink),
            (Width::W8, _) => self.runs::<8, 8, F>(index, sink),
            (Width::W16, _) => self.runs::<16, 16, F>(index, sink),
            (Width::W32, _) => self.runs::<32, 32, F>(index, sink),
        }
    }

    fn runs<const BITS: u32, const APART: u32, F: FnMut(Run) + ?Sized>(&self, index: u64, sink: &mut F) {
        if self.words == 0 {
            return;
        }
        let samples = 32 / BITS;
        let mut runs = Runs::<BITS>::new(self.first);
        if BITS == 32 {
            // every change is a run, and there is nothing to guess
            let (mut value, mut began) = (self.first, 0);
            for &(place, change) in &self.changes[..self.count] {
                sink(Run { index: index + u64::from(began), value, count: u64::from(place - began) });
                (value, began) = (value ^ change, place);
            }
            sink(Run { index: index + u64::from(began), value, count: u64::from(self.words - began) });
            return;
        }
        runs.word(0, self.first, self.first ^ earlier(self.first, self.first << (32 - BITS), BITS));
        let mut last = self.first;
        // Folded, the word after one with a change is another value though no channel changes: every
        // one of its sample times is the last of the word before.
        let folded = APART < BITS;
        let mut next = 1;
        for &(place, change) in &self.changes[..self.count] {
            if runs.count > Runs::<BITS>::KEPT {
                runs.go_on(index, sink);
            }
            if folded && place != next {
                let still = repeated(last, APART);
                runs.word(next * samples, still, still ^ earlier(still, last, BITS));
                last = still;
            }
            let word = undone(change, last, APART);
            // (not folded, the change is what differs)
            let differs = if folded { word ^ earlier(word, last, BITS) } else { change };
            runs.word(place * samples, word, differs);
            last = word;
            next = place + 1;
        }
        runs.go_on(index, sink);
        if folded && next != self.words {
            let still = repeated(last, APART);
            runs.word(next * samples, still, still ^ earlier(still, last, BITS));
            runs.go_on(index, sink);
        }
        runs.end(index + u64::from(self.words * samples), index, sink);
    }
}

/// The runs that begin in the last few words. Each sample of a word is written down and kept or
/// not, without a branch: which samples of a dense signal differ cannot be guessed.
struct Runs<const BITS: u32> {
    /// Where each begins in the block, in the high half, and its value. It ends where the next
    /// begins.
    from: [u64; 256],
    count: u8,
}

impl<const BITS: u32> Runs<BITS> {
    /// The most runs that are kept back; a word adds 8 at most, and two words come between two
    /// looks at the count.
    const KEPT: u8 = 200;

    const fn new(first: u32) -> Self {
        let mut from = [0; 256];
        from[0] = (first & (u32::MAX >> (32 - BITS))) as u64;
        Self { from, count: 1 }
    }

    /// Takes a word of samples that begins at `at` in the block. In `differs`, a sample that is
    /// not 0 differs from the one before it.
    #[inline]
    fn word(&mut self, at: u32, word: u32, differs: u32) {
        let mask = u32::MAX >> (32 - BITS);
        for sample in 0..32 / BITS {
            let bit = sample * BITS;
            self.from[usize::from(self.count)] = u64::from(at + sample) << 32 | u64::from(word >> bit & mask);
            self.count += u8::from(differs >> bit & mask != 0);
        }
    }

    /// Hands on the runs whose end is known, all but the last.
    #[inline]
    #[allow(clippy::cast_possible_truncation)] // the low half is the value
    fn go_on<F: FnMut(Run) + ?Sized>(&mut self, index: u64, sink: &mut F) {
        let mut from = self.from[0];
        for &next in &self.from[1..usize::from(self.count.max(1))] {
            sink(Run { index: index + (from >> 32), value: from as u32, count: (next >> 32) - (from >> 32) });
            from = next;
        }
        (self.from[0], self.count) = (from, 1);
    }

    /// Hands on the last run, which ends at `end`.
    #[allow(clippy::cast_possible_truncation)] // the low half is the value
    fn end<F: FnMut(Run) + ?Sized>(&self, end: u64, index: u64, sink: &mut F) {
        let begins = index + (self.from[0] >> 32);
        sink(Run { index: begins, value: self.from[0] as u32, count: end - begins });
    }
}

/// The lowest `count` groups of 4 bits, 8 at most.
#[allow(clippy::cast_possible_truncation)] // the low groups are what is meant
const fn number(groups: u64, count: u32) -> u32 {
    (groups & ((1 << (4 * count)) - 1)) as u32
}

/// The lowest bit of each sample of 1, 2, 4, 8, 16 and 32 bits in a word.
const LOWEST_OF: [u32; 6] = [u32::MAX, 0x5555_5555, 0x1111_1111, 0x0101_0101, 0x0001_0001, 1];

/// What each sample of `word` is compared with: the one `apart` bits before it, the first ones in
/// the word before.
const fn earlier(word: u32, before: u32, apart: u32) -> u32 {
    if apart == 32 { before } else { word << apart | before >> (32 - apart) }
}

/// A word whose samples of `apart` bits are all the last of `word`.
const fn repeated(word: u32, apart: u32) -> u32 {
    (word >> (32 - apart)) * LOWEST_OF[apart.trailing_zeros() as usize]
}

/// The word whose change against `before` is `change`: each sample is the xor of all changes up to
/// its own, and of the last sample before the word.
const fn undone(change: u32, before: u32, apart: u32) -> u32 {
    let mut word = change ^ before >> (32 - apart);
    let mut by = apart;
    while by < 32 {
        word ^= word << by;
        by *= 2;
    }
    word
}
