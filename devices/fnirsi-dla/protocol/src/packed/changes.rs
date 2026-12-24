//! The reference for blocks of changes, a denser kind of block than runs (issue #250, ADR 0021,
//! `devices/fnirsi-dla/docs/packed-stream.md`, "Blocks of changes"). **For testing only: no design
//! that is released sends them**, and the [`super::Decoder`] refuses them (flag bit 6) unless it is
//! told that the design sends them ([`super::Decoder::reading_changes`]). This encoder is what the
//! trial encoder on the chip is simulated against and what the reader (`changes/read.rs`) is tested
//! with.
//!
//! It takes whole words of K = 32 / bits samples, the first in the lowest bits, as
//! [`super::WordEncoder`] does. A word is compared with the samples one before each of its own;
//! what differs is its *change*, 0 when nothing changed in it. A block of changes holds its first
//! word as it is and then, for each word with a change, in groups of 4 bits:
//!
//! 1. the gap, how many words without a change came before it: 1, 2, 3 or 5 groups;
//! 2. what changed: 1 group that names the only group of the word's 32 bits that changed, or says
//!    that the change is the last one or the one before that again, or announces a mask of 2;
//! 3. the changed groups themselves.
//!
//! How it decides, so that a clock of 8 ns takes a word:
//!
//! - **Plain beside it.** The first 250 words are kept as they are too. If their changes take
//!   [`SAVES_LITTLE`] groups or more of the 2,000 a block has, the block goes out plain: under 4 %
//!   would be saved, and a plain block is the easier one to read.
//! - **Full by what is there, not by what comes.** After 250 words, a word with a change goes in
//!   while fewer than [`FULL`] groups are used; the most one word can take always fits then. A
//!   word without a change always goes in.
//! - **By time**, as [`super::WordEncoder`]'s flush, and at the latest at [`MOST_WORDS`].
//! - **A block goes out when the next word does not go into it**, never before: a block that is
//!   full waits for the word after it, for a cut or for the capture's end.

use super::{
    BLOCK_WORDS, Block, CRC, FIRST_HIGH, FIRST_LOW, FLAG_DROPPED, FLAG_LAST, FLAG_TRIGGER, MAGIC, PAYLOAD,
    PAYLOAD_WORDS, SEQUENCE, USED, VERSION, Width, crc32,
};

/// The flag bit of a block of changes. Not in `FLAGS_KNOWN`: only a reader that is told of them
/// takes such a block.
pub const FLAG_CHANGES: u32 = 1 << 6;
/// Groups of 4 bits used, the first word's 8 among them, from which a block takes no more changes.
/// The most a word takes is 16: a gap of 5, the mask's 3 and 8 changed groups.
pub const FULL: usize = 1984;
/// Groups that the changes of a block's first 250 words may not reach, or it goes out plain.
pub const SAVES_LITTLE: usize = 1920;
/// The most words a block of changes holds, whatever its flush: the longest gap there is a code for
/// is 131,355 words.
pub const MOST_WORDS: usize = 1 << 17;

/// What changed, as a group of 4 bits after the gap. 0 is no change: the rest of the block is
/// empty. 8 to 15 name the only group that changed, 0 to 7, which follows.
const AS_LAST: u32 = 1;
const AS_BEFORE: u32 = 2;
const MASK: u32 = 3;
const ONLY: u32 = 8;

/// The packer that sends blocks of changes. See the module's text.
pub struct ChangesEncoder {
    width: Width,
    /// The bits between a sample and the one it is compared with: the width, or less for a folded
    /// capture.
    apart: u32,
    /// Word clocks after a block's first word at which the block goes out before the next word.
    flush: u64,
    sequence: u32,
    /// The index of the block's first sample.
    first: u64,
    /// Words in the block so far.
    words: usize,
    /// The word clock of the block's first word.
    began: u64,
    dropped: bool,
    /// The word that begins the block is the trigger's.
    trigger: bool,
    /// The block's first 250 words.
    plain: [u32; PAYLOAD_WORDS],
    /// The first word and the changes after it, `used` groups of 4 bits, the first lowest.
    changes: [u32; PAYLOAD_WORDS],
    used: usize,
    /// The word before.
    before: u32,
    /// Words without a change since the last one with a change, or since the first word.
    gap: usize,
    /// The block's last change and the one before it; 0 for none, which no change is.
    last: [u32; 2],
}

impl ChangesEncoder {
    /// A packer of `width` whose blocks go out at the latest `flush` word clocks after their
    /// first word (`u64::MAX`: never by time, only at [`MOST_WORDS`]).
    pub const fn new(width: Width, flush: u64) -> Self {
        Self {
            width,
            apart: width.bits(),
            flush,
            sequence: 0,
            first: 0,
            words: 0,
            began: 0,
            dropped: false,
            trigger: false,
            plain: [0; PAYLOAD_WORDS],
            changes: [0; PAYLOAD_WORDS],
            used: 0,
            before: 0,
            gap: 0,
            last: [0; 2],
        }
    }

    /// A packer for a folded capture (`fpga::fast_fold`): blocks of 4 lanes, each sample of which
    /// holds `times` sample times (2 or 4; anything else is 1, not folded). A sample time is
    /// compared with the one before it, not with the one in the same lanes.
    pub const fn folded(times: u32, flush: u64) -> Self {
        let mut encoder = Self::new(Width::W4, flush);
        if times == 2 || times == 4 {
            encoder.apart /= times;
        }
        encoder
    }

    /// Samples in a word, as the block's index counts them.
    pub const fn samples_a_word(&self) -> usize {
        32 / self.width.bits() as usize
    }

    /// Takes one word of K samples, which came at word clock `clock`.
    pub fn push(&mut self, word: u32, clock: u64, out: &mut dyn FnMut(&Block)) {
        let change = self.change(word);
        if self.words != 0 && !self.has_room(change, clock) {
            self.send(false, out);
        }
        if self.words == 0 {
            self.began = clock;
            self.changes[0] = word;
            self.used = 8;
        } else if change == 0 {
            self.gap += 1;
        } else {
            // (past this, a block of 250 words or fewer goes out plain whatever else changes)
            if self.words >= PAYLOAD_WORDS || self.used < SAVES_LITTLE {
                self.write(change);
            }
            self.gap = 0;
            self.last = [change, self.last[0]];
        }
        if self.words < PAYLOAD_WORDS {
            self.plain[self.words] = word;
        }
        self.words += 1;
        self.before = word;
    }

    /// Says that the next word is the one whose first sample the trigger fired on: the block in
    /// work is sent, and that word begins a block that says so. If the word is then dropped
    /// ([`ChangesEncoder::drop_words`]), no block says it.
    pub fn cut(&mut self, out: &mut dyn FnMut(&Block)) {
        if self.words != 0 {
            self.send(false, out);
        }
        self.trigger = true;
    }

    /// Says that `count` words were not taken (the design had no room for them). The block in
    /// work is sent, and the next one carries the mark and starts their samples later.
    pub fn drop_words(&mut self, count: u64, out: &mut dyn FnMut(&Block)) {
        if count == 0 {
            return;
        }
        if self.words != 0 {
            self.send(false, out);
        }
        self.first += count * self.samples_a_word() as u64;
        self.dropped = true;
        self.trigger = false;
    }

    /// Ends the capture: what is in work goes out as the last block, which may be empty.
    pub fn finish(&mut self, out: &mut dyn FnMut(&Block)) {
        self.send(true, out);
    }

    /// Each sample of `word` xor the one before it, the first with the last of the word before.
    const fn change(&self, word: u32) -> u32 {
        let earlier = if self.apart == 32 {
            self.before
        } else {
            word << self.apart | self.before >> (32 - self.apart)
        };
        word ^ earlier
    }

    /// Whether a word with this change, at this clock, goes into the block in work.
    const fn has_room(&self, change: u32, clock: u64) -> bool {
        if clock.saturating_sub(self.began) >= self.flush || self.words >= MOST_WORDS {
            return false;
        }
        if self.words < PAYLOAD_WORDS {
            return true;
        }
        !self.goes_plain() && (change == 0 || self.used < FULL)
    }

    /// Whether the block in work goes out plain, if it goes now.
    const fn goes_plain(&self) -> bool {
        self.words <= PAYLOAD_WORDS && self.used >= SAVES_LITTLE
    }

    /// Writes a word's change after the others: the gap, what changed, the changed groups.
    #[allow(clippy::cast_possible_truncation)]
    fn write(&mut self, change: u32) {
        match self.gap {
            gap @ 0..=11 => self.put(gap as u32, 1),
            gap @ 12..=27 => self.put(12 | (gap as u32 - 12) << 4, 2),
            gap @ 28..=283 => self.put(13 | (gap as u32 - 28) << 4, 3),
            // 17 bits: the highest makes the code 15 instead of 14
            gap => {
                let over = gap as u32 - 284;
                self.put(14 | over >> 16, 1);
                self.put(over & 0xFFFF, 4);
            }
        }
        if change == self.last[0] {
            return self.put(AS_LAST, 1);
        }
        if change == self.last[1] {
            return self.put(AS_BEFORE, 1);
        }
        let changed = |group: &u32| change >> (4 * group) & 0xF != 0;
        let mask: u32 = (0..8).filter(changed).fold(0, |mask, group| mask | 1 << group);
        if mask & (mask - 1) == 0 {
            self.put(ONLY | mask.trailing_zeros(), 1);
        } else {
            self.put(MASK | mask << 4, 3);
        }
        for group in (0..8).filter(changed) {
            self.put(change >> (4 * group) & 0xF, 1);
        }
    }

    /// Writes the lowest `count` groups of 4 bits of `groups`, the lowest first.
    fn put(&mut self, groups: u32, count: usize) {
        for place in 0..count {
            self.changes[self.used / 8] |= (groups >> (4 * place) & 0xF) << (4 * (self.used % 8));
            self.used += 1;
        }
    }

    fn send(&mut self, last: bool, out: &mut dyn FnMut(&Block)) {
        let mut block = [0; BLOCK_WORDS];
        let mut flags = self.width.code();
        if last {
            flags |= FLAG_LAST;
        }
        if self.dropped {
            flags |= FLAG_DROPPED;
        }
        // a cut with no word after it marks nothing
        if self.trigger && self.words != 0 {
            flags |= FLAG_TRIGGER;
        }
        let samples = (self.words * self.samples_a_word()) as u64;
        #[allow(clippy::cast_possible_truncation)]
        if self.goes_plain() {
            block[PAYLOAD..PAYLOAD + self.words].copy_from_slice(&self.plain[..self.words]);
            block[USED] = self.words as u32 | ((samples as u32) << 16);
        } else {
            flags |= FLAG_CHANGES;
            let used = self.used.div_ceil(8);
            block[PAYLOAD..PAYLOAD + used].copy_from_slice(&self.changes[..used]);
            block[USED] = used as u32 | (self.words as u32) << 8 | self.apart.trailing_zeros() << 28;
        }
        block[0] = (MAGIC << 16) | (VERSION << 8) | flags;
        block[SEQUENCE] = self.sequence;
        #[allow(clippy::cast_possible_truncation)]
        {
            block[FIRST_LOW] = self.first as u32;
            block[FIRST_HIGH] = (self.first >> 32) as u32;
        }
        block[CRC] = crc32(&block[..CRC]);
        out(&block);

        self.sequence = self.sequence.wrapping_add(1);
        self.first += samples;
        self.words = 0;
        self.dropped = false;
        self.trigger = false;
        self.changes = [0; PAYLOAD_WORDS];
        self.used = 0;
        self.gap = 0;
        self.last = [0; 2];
    }
}

mod read;
pub(super) use read::Changes;

#[cfg(test)]
mod tests;
