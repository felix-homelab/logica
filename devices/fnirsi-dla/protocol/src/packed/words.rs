//! The reference for the gateware's packer at a word a clock (`gateware/packer/rtl/
//! word_packer.v`): samples go in as whole 32-bit words of K = 32 / bits samples, the first in
//! the lowest bits, as a plain block holds them, and each word costs at most two run tokens. The
//! design's simulation is checked against it block for block.
//!
//! It decides as [`Encoder`] does, a word at a time: for every block it fills the plain buffer
//! (the words as they come) and the runs at once, and when the plain buffer is full with the runs
//! beside it, the block goes on as runs. What differs, so that a clock of 8 ns decides one word:
//!
//! - **At most two tokens a word.** A word that would close three runs or more (three changes
//!   in its K samples, or two and a run that has grown too long) does not go into the runs. While
//!   the plain buffer counts, the block becomes plain, as when the runs do not fit; once it is
//!   runs only, the block goes out and the word starts the next one.
//! - **Whole words.** A block holds whole words: when the runs are full the whole word goes into
//!   the next block, even if its first run would have fitted.
//! - **A run that has grown too long** is cut at the start of a word: when a run holds more than
//!   the longest run less K samples, its token is written as it is, and the run goes on as a new
//!   one (cut only where no change cuts it anyway).
//! - **A flush by time.** A block whose first word came `flush` word clocks ago or more goes out
//!   before the next word, which starts a new block: a signal that stands still otherwise keeps a
//!   block from ending for seconds. The clock of each word is given with it.
//!
//! - **A cut** ([`WordEncoder::cut`], for a trigger): the block in work goes out, and the next
//!   word begins a block that says its first sample is the one the trigger fired on.
//!
//! So a block never holds fewer samples than a plain one, and costs at most the six words of a
//! block that are not samples. Dropped words (no room in the design) come between whole blocks:
//! the next block carries the mark and starts their samples later.

use super::{
    BLOCK_WORDS, Block, CRC, FIRST_HIGH, FIRST_LOW, FLAG_DROPPED, FLAG_LAST, FLAG_RUNS, FLAG_TRIGGER, MAGIC,
    PAYLOAD, PAYLOAD_WORDS, SEQUENCE, USED, VERSION, Width, crc32,
};

/// The most run tokens one word may close.
pub const MOST_TOKENS_A_WORD: usize = 2;

/// The packer at a word a clock. See the module's text.
pub struct WordEncoder {
    width: Width,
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
    plain: [u32; PAYLOAD_WORDS],
    /// The plain buffer still counts: it is not full, or the runs did not fit.
    plain_live: bool,
    runs: [u32; PAYLOAD_WORDS],
    run_words: usize,
    /// The run that is still growing: its value and length.
    run: Option<(u32, u64)>,
    /// The runs did not fit (or a word had too many tokens) before the plain buffer was full.
    overflowed: bool,
}

/// What one word does to the runs: the tokens it closes and the run it leaves growing.
struct Step {
    tokens: [(u32, u64); 3],
    count: usize,
    run: (u32, u64),
}

impl WordEncoder {
    /// A packer of `width` whose blocks go out at the latest `flush` word clocks after their
    /// first word (`u64::MAX`: never by time).
    pub const fn new(width: Width, flush: u64) -> Self {
        Self {
            width,
            flush,
            sequence: 0,
            first: 0,
            words: 0,
            began: 0,
            dropped: false,
            trigger: false,
            plain: [0; PAYLOAD_WORDS],
            plain_live: true,
            runs: [0; PAYLOAD_WORDS],
            run_words: 0,
            run: None,
            overflowed: false,
        }
    }

    /// Samples in a word.
    pub const fn samples_a_word(&self) -> usize {
        32 / self.width.bits() as usize
    }

    /// Takes one word of K samples, which came at word clock `clock`.
    pub fn push(&mut self, word: u32, clock: u64, out: &mut dyn FnMut(&Block)) {
        if self.words != 0 && clock.saturating_sub(self.began) >= self.flush {
            self.send(false, out);
        }
        if self.words == 0 {
            self.began = clock;
        }
        if !self.plain_live {
            if let Some(step) = self.step(word) {
                self.apply(&step);
                self.words += 1;
                return;
            }
            // the runs are full, or the word has too many: the block goes, the word begins the next
            self.send(false, out);
            self.began = clock;
        }
        self.plain[self.words] = word;
        if !self.overflowed {
            match self.step(word) {
                Some(step) => self.apply(&step),
                None => self.overflowed = true,
            }
        }
        self.words += 1;
        if self.words == PAYLOAD_WORDS {
            if self.overflowed {
                self.send(false, out);
            } else {
                self.plain_live = false;
            }
        }
    }

    /// Says that the next word is the one whose first sample the trigger fired on: the block in
    /// work is sent, and that word begins a block that says so. If the word is then dropped
    /// ([`WordEncoder::drop_words`]), no block says it.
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

    /// The tokens `word` closes and the run it leaves, or `None` if it does not go into the runs:
    /// more than two tokens, or not room for them and the run after them.
    fn step(&self, word: u32) -> Option<Step> {
        let k = self.samples_a_word();
        let bits = self.width.bits();
        let mask = self.width.mask();
        let sample = |i: usize| (word >> (bits as usize * i)) & mask;
        let fresh = self.run.is_none();
        let (value, count) = self.run.unwrap_or((sample(0), 0));
        let starts_new = !fresh && sample(0) != value;
        let mut step = Step { tokens: [(0, 0); 3], count: 0, run: (value, count) };
        let push = |step: &mut Step, token: (u32, u64)| {
            if step.count < step.tokens.len() {
                step.tokens[step.count] = token;
            }
            step.count += 1;
        };
        let (mut current, mut held, mut from) = (value, count, 0usize);
        if !fresh && !starts_new && count > self.width.longest_run() - k as u64 {
            push(&mut step, (value, count));
            held = 0;
        }
        for place in 0..k {
            let change = if place == 0 { starts_new } else { sample(place) != sample(place - 1) };
            if change {
                push(&mut step, (current, held + (place - from) as u64));
                current = sample(place);
                held = 0;
                from = place;
            }
        }
        step.run = (current, held + (k - from) as u64);
        let token = self.width.token_words();
        if step.count > MOST_TOKENS_A_WORD || self.run_words + (step.count + 1) * token > PAYLOAD_WORDS {
            return None;
        }
        Some(step)
    }

    fn apply(&mut self, step: &Step) {
        for &token in &step.tokens[..step.count] {
            self.write(token);
        }
        self.run = Some(step.run);
    }

    /// Writes a token after the others.
    fn write(&mut self, (value, count): (u32, u64)) {
        #[allow(clippy::cast_possible_truncation)]
        let less_one = (count - 1) as u32;
        if self.width == Width::W32 {
            self.runs[self.run_words] = value;
            self.runs[self.run_words + 1] = less_one;
        } else {
            self.runs[self.run_words] = value | (less_one << self.width.bits());
        }
        self.run_words += self.width.token_words();
    }

    fn send(&mut self, last: bool, out: &mut dyn FnMut(&Block)) {
        let plain = self.plain_live && self.overflowed;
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
        if plain {
            block[PAYLOAD..PAYLOAD + self.words].copy_from_slice(&self.plain[..self.words]);
            block[USED] = self.words as u32 | ((samples as u32) << 16);
        } else {
            flags |= FLAG_RUNS;
            if let Some(run) = self.run.take() {
                self.write(run);
            }
            block[PAYLOAD..PAYLOAD + self.run_words].copy_from_slice(&self.runs[..self.run_words]);
            block[USED] = self.run_words as u32;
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
        self.plain = [0; PAYLOAD_WORDS];
        self.plain_live = true;
        self.run_words = 0;
        self.run = None;
        self.overflowed = false;
    }
}

#[cfg(test)]
mod tests;
