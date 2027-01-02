//! The packed sample stream of our own gateware: samples in counted, checked blocks, compressed
//! where the signal stands still. The layout and the reasons are in
//! `devices/fnirsi-dla/docs/packed-stream.md`.
//!
//! [`Decoder`] is what the host reads the stream with. [`Encoder`] is the reference the
//! gateware's simulation is checked against: it decides as the hardware is meant to, block by
//! block, with two fixed buffers and no look ahead beyond them. Both use `core` only.
//!
//! Our stream design (`gateware/stream`) produces it on a DLA-32 Plus, from a test pattern;
//! until the capture path is finished, the layout may still change.

use core::fmt;

mod about;
pub use about::{ABOUT_WORDS, About, FLAGS_ABOUT, Hold, is_about, trigger_sample};
mod changes;
use changes::Changes;
pub use changes::{ChangesEncoder, FLAG_CHANGES, FULL, MOST_WORDS, PLAIN_FROM, SAVES_LITTLE};
mod reader;
pub use reader::{
    Checksum, Frame, Framer, Item, MOST_STRETCHES, MOST_UNREAD_IN_A_ROW, ReadError, Reader, Sequencer,
};
mod ring;
pub use ring::Ring;
mod words;
pub use words::{MOST_TOKENS_A_WORD, WordEncoder};

/// A block is 256 words of 32 bits: one USB 3 packet.
pub const BLOCK_WORDS: usize = 256;
/// The words of a block that hold samples.
pub const PAYLOAD_WORDS: usize = 250;
/// A block in bytes, little-endian words.
pub const BLOCK_BYTES: usize = BLOCK_WORDS * 4;

/// The upper half of a block's first word: "LP".
pub const MAGIC: u32 = 0x4C50;
/// The layout's version, in bits 15:8 of the first word.
pub const VERSION: u32 = 1;

const FLAG_WIDTH: u32 = 0b11;
/// The payload is runs, not plain samples.
const FLAG_RUNS: u32 = 1 << 2;
/// The capture's last block.
const FLAG_LAST: u32 = 1 << 3;
/// Samples were dropped before this block: the analyser could not keep up.
const FLAG_DROPPED: u32 = 1 << 4;
/// The block's first sample is the one the trigger fired on.
const FLAG_TRIGGER: u32 = 1 << 5;
const FLAGS_KNOWN: u32 = FLAG_WIDTH | FLAG_RUNS | FLAG_LAST | FLAG_DROPPED | FLAG_TRIGGER;

const SEQUENCE: usize = 1;
const FIRST_LOW: usize = 2;
const FIRST_HIGH: usize = 3;
const PAYLOAD: usize = 4;
const USED: usize = 254;
const CRC: usize = 255;

/// One block of the stream.
pub type Block = [u32; BLOCK_WORDS];

/// How many channels a sample has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Width {
    /// Four channels in a sample: 2,000 to a plain block, a token of one word with the value in
    /// bits 3:0 and the count less one in bits 31:4. The top mode's width, 1 GS/s on four inputs.
    W4,
    W8,
    W16,
    W32,
}

impl Width {
    /// Bits of one sample.
    pub const fn bits(self) -> u32 {
        match self {
            Self::W4 => 4,
            Self::W8 => 8,
            Self::W16 => 16,
            Self::W32 => 32,
        }
    }

    /// The width's code in bits 1:0 of a block's flags: 0 for 8 channels, 1 for 16, 2 for 32
    /// and 3 for 4. All four codes of the two bits mean something, so a block's width is never
    /// unknown; a block of a later layout says so with a flag bit instead (`PackedError::Unknown`).
    pub const fn code(self) -> u32 {
        match self {
            Self::W8 => 0,
            Self::W16 => 1,
            Self::W32 => 2,
            Self::W4 => 3,
        }
    }

    /// The width with this code (bits 1:0 of the flags; higher bits are ignored).
    pub const fn from_code(code: u32) -> Self {
        match code & FLAG_WIDTH {
            0 => Self::W8,
            1 => Self::W16,
            2 => Self::W32,
            _ => Self::W4,
        }
    }

    /// The width that holds `channels` lanes: the narrowest of 4, 8, 16 and 32 that does, or
    /// `None` for none or more than 32.
    pub const fn for_lanes(channels: u32) -> Option<Self> {
        match channels {
            1..=4 => Some(Self::W4),
            5..=8 => Some(Self::W8),
            9..=16 => Some(Self::W16),
            17..=32 => Some(Self::W32),
            _ => None,
        }
    }

    /// The bits of a sample that are used.
    pub const fn mask(self) -> u32 {
        match self {
            Self::W4 => 0xF,
            Self::W8 => 0xFF,
            Self::W16 => 0xFFFF,
            Self::W32 => u32::MAX,
        }
    }

    /// The samples a block holds when they are not compressed.
    pub const fn plain_samples(self) -> usize {
        PAYLOAD_WORDS * 32 / self.bits() as usize
    }

    /// The longest run one token holds.
    pub const fn longest_run(self) -> u64 {
        match self {
            Self::W4 => 1 << 28,
            Self::W8 => 1 << 24,
            Self::W16 => 1 << 16,
            Self::W32 => 1 << 32,
        }
    }

    /// Words of one run token: the value and its count share a word, except at 32 channels.
    const fn token_words(self) -> usize {
        match self {
            Self::W4 | Self::W8 | Self::W16 => 1,
            Self::W32 => 2,
        }
    }
}

/// The CRC's tables for a word at a time ("slicing by 4"): `CRC_TABLES[0]` is the usual
/// table of a byte, and table k gives what a byte does k bytes further back.
const CRC_TABLES: [[u32; 256]; 4] = {
    let mut tables = [[0u32; 256]; 4];
    let mut byte = 0;
    while byte < 256 {
        #[allow(clippy::cast_possible_truncation)]
        let mut value = byte as u32;
        let mut bit = 0;
        while bit < 8 {
            value = if value & 1 != 0 { (value >> 1) ^ 0xEDB8_8320 } else { value >> 1 };
            bit += 1;
        }
        tables[0][byte] = value;
        byte += 1;
    }
    let mut k = 1;
    while k < 4 {
        let mut byte = 0;
        while byte < 256 {
            let before = tables[k - 1][byte];
            tables[k][byte] = (before >> 8) ^ tables[0][(before & 0xFF) as usize];
            byte += 1;
        }
        k += 1;
    }
    tables
};

/// The CRC-32 (the one of Ethernet and zip) of `words` as little-endian bytes, a word at a
/// time: the decoder checks every block, and a byte at a time was a third of its work.
pub fn crc32(words: &[u32]) -> u32 {
    crc32_of(words.iter().copied())
}

fn crc32_of(words: impl Iterator<Item = u32>) -> u32 {
    let [t0, t1, t2, t3] = &CRC_TABLES;
    let mut crc = u32::MAX;
    for word in words {
        let [a, b, c, d] = (crc ^ word).to_le_bytes();
        crc = t3[usize::from(a)] ^ t2[usize::from(b)] ^ t1[usize::from(c)] ^ t0[usize::from(d)];
    }
    !crc
}

/// Sample `index` of the test pattern that the stream design (`gateware/stream`) packs, 32
/// channels wide: 1,024 samples that change at every sample, then 1,024 that do not, in turn.
pub const fn stream_pattern(index: u64) -> u32 {
    // the low 32 bits of the index, as the design has them
    let low = (index & 0xFFFF_FFFF) as u32;
    if low & (1 << 10) != 0 { low } else { low & !0x3FF }
}

/// Block sample `index` of the test pattern on the lines of `mask` when each sample holds
/// `times` of the pattern's samples ([`StreamCheck::folded`]): sample time t of it, of
/// `bits / times` lines, in the bits from `t * bits / times` up. `times` other than 2 or 4 is 1.
pub const fn folded_pattern(index: u64, mask: u32, times: u32) -> u32 {
    if times != 2 && times != 4 {
        return stream_pattern(index) & mask;
    }
    let lines = mask.count_ones() / times;
    let lane_mask = (1u32 << lines) - 1;
    let mut value = 0;
    let mut time = 0;
    while time < times {
        let sample = stream_pattern(index * times as u64 + time as u64) & lane_mask;
        value |= sample << (time * lines);
        time += 1;
    }
    value
}

/// Sample `index` of the fast design's test pattern that changes every `period` samples
/// (`gateware/fast/rtl/fast_divide.v`, a start's word 9): the number of whole periods before it,
/// its low 32 bits; a block's width keeps the low bits, so every period's value differs from the
/// one before. Period 1 changes at every sample; a long one stands still. A period of 0 is 1.
pub const fn period_pattern(index: u64, period: u32) -> u32 {
    let period = if period == 0 { 1 } else { period as u64 };
    #[allow(clippy::cast_possible_truncation)]
    let value = (index / period) as u32;
    value
}

/// The block sample whose first sample time is the pattern's sample `sample`: `times` of them side
/// by side as in [`folded_pattern`], but from any sample on, of the pattern of `period` if given.
fn pattern_from(sample: u64, mask: u32, times: u32, period: Option<u32>) -> u32 {
    let lines = mask.count_ones() / times;
    (0..times).fold(0, |value, time| {
        let at = sample.wrapping_add(u64::from(time));
        let lanes = period.map_or_else(|| stream_pattern(at), |period| period_pattern(at, period));
        value | (lanes & (u32::MAX >> (32 - lines))) << (time * lines)
    })
}

/// Whether a block holds its samples as runs.
pub const fn holds_runs(block: &Block) -> bool {
    block[0] & FLAG_RUNS != 0
}

/// Whether a block holds its samples as changes (`changes.rs`). One [about the capture](is_about) does
/// not.
pub const fn holds_changes(block: &Block) -> bool {
    block[0] & FLAGS_ABOUT == FLAG_CHANGES
}

/// The words of a block that holds its samples as they are, `None` for one of runs or changes: what
/// to do with a plain block that a decoder took.
pub fn plain_words(block: &Block) -> Option<&[u32]> {
    if block[0] & 0xFF & (FLAG_RUNS | !FLAGS_KNOWN) != 0 {
        return None;
    }
    block.get(PAYLOAD..PAYLOAD + (block[USED] & 0xFFFF) as usize)
}

/// `samples` samples of `width` in `words`, handed to `sink` as runs, the first at `index`: equal
/// samples in a row are one run. More samples than the words hold are not there.
pub fn runs_of_words<F: FnMut(Run) + ?Sized>(
    width: Width,
    words: &[u32],
    samples: usize,
    mut index: u64,
    sink: &mut F,
) {
    let Some(&first) = words.first().filter(|_| samples != 0) else { return };
    // read a word at a time
    let bits = width.bits();
    let per_word = (32 / bits) as usize;
    let mask = width.mask();
    let mut value = first & mask;
    let mut count = 0u64;
    for (place, &word) in words.iter().enumerate() {
        let in_word = per_word.min(samples.saturating_sub(place * per_word));
        let mut rest = word;
        for _ in 0..in_word {
            let sample = rest & mask;
            rest = rest.checked_shr(bits).unwrap_or(0);
            if sample != value {
                sink(Run { index, value, count });
                index += count;
                value = sample;
                count = 0;
            }
            count += 1;
        }
    }
    sink(Run { index, value, count });
}

/// Checks the blocks of the stream design one after the other: that each is a good block,
/// and that every sample in it is [`stream_pattern`] of its index. Blocks may be missing
/// between two that are checked; the decoder says so and the check goes on.
pub struct StreamCheck {
    decoder: Decoder,
    /// The lines the blocks carry: the pattern's low 8, 16 or 32 bits.
    mask: u32,
    /// The sample times in each of the blocks' samples (1, 2 or 4; [`StreamCheck::folded`]).
    times: u32,
    /// Folded: the sample for bit 10 of its first time (clear, set) and its index's low 2 bits.
    table: [[u32; 4]; 2],
    /// The pattern that changes every this many samples ([`period_pattern`]) instead of
    /// [`stream_pattern`].
    period: Option<u32>,
    /// The pattern's sample that index 0 is ([`StreamCheck::from_sample`]).
    from: u64,
    /// Counted in 64 bits: a soak of hours takes more than 2^32 blocks.
    pub blocks: u64,
    /// Of those, the ones that held runs.
    pub run_blocks: u64,
    /// And the ones that held changes ([`StreamCheck::reading_changes`]).
    pub change_blocks: u64,
    pub samples: u64,
    /// Samples the analyser says it dropped, and blocks that did not come here.
    pub dropped: u64,
    pub lost_blocks: u64,
    /// The index of the capture's first sample, once a block came.
    pub first: Option<u64>,
    /// The index of the sample the trigger fired on, once its block came.
    pub trigger: Option<u64>,
}

/// What is wrong with a block of the stream design.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StreamWrong {
    Block(PackedError),
    /// A sample is not the pattern's.
    Sample {
        index: u64,
        found: u32,
        expected: u32,
    },
    /// A second block says that it starts at the trigger.
    SecondTrigger {
        first: u64,
        again: u64,
    },
}

impl fmt::Display for StreamWrong {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Block(error) => error.fmt(f),
            Self::Sample { index, found, expected } => {
                write!(f, "Sample {index} is {found:#010x}; the pattern has {expected:#010x} there.")
            }
            Self::SecondTrigger { first, again } => {
                write!(f, "The trigger fired at sample {first} and again at {again}; a capture has one.")
            }
        }
    }
}

impl Default for StreamCheck {
    fn default() -> Self {
        Self::new()
    }
}

impl StreamCheck {
    pub const fn new() -> Self {
        Self::with_width(Width::W32)
    }

    /// For a stream of 8 or 16 channels: the pattern's low bits.
    pub const fn with_width(width: Width) -> Self {
        Self::folded(width, 1)
    }

    /// For the fast design's pattern that changes every `period` samples ([`period_pattern`]),
    /// its low bits. A run is checked as a whole (it must lie within one period and hold that
    /// period's value), so a signal that stands still costs the check nothing a sample. A
    /// period of 0 is 1.
    pub const fn with_period(width: Width, period: u32) -> Self {
        let mut check = Self::folded(width, 1);
        check.period = Some(if period == 0 { 1 } else { period });
        check
    }

    /// For the fast design's folded modes (`fpga::fast_fold`): each sample of the blocks holds
    /// `times` sample times of `width / times` channels, the earliest in the lowest bits, and
    /// the pattern counts sample times, so block sample m holds the pattern's samples
    /// `m * times` to `m * times + times - 1`. `samples`, `dropped` and the indices still count
    /// the blocks' samples. `times` other than 2 or 4 is 1.
    pub const fn folded(width: Width, times: u32) -> Self {
        let times = if times == 2 || times == 4 { times } else { 1 };
        // Folded, the lanes are the pattern's low 1 or 2 bits, so a sample is fixed by whether
        // its first time has bit 10 set (all its times have: `times` divides 1,024) and by its
        // index's low 2 bits; worked out once here, it costs a look-up a sample, which a host
        // needs at 1 GS/s.
        let mut table = [[0u32; 4]; 2];
        if times > 1 {
            let mut changing = 0usize;
            while changing < 2 {
                let mut low = 0usize;
                while low < 4 {
                    let index = (low + changing * (1_024 / times as usize)) as u64;
                    table[changing][low] = folded_pattern(index, width.mask(), times);
                    low += 1;
                }
                changing += 1;
            }
        }
        Self {
            decoder: Decoder::new(width),
            mask: width.mask(),
            times,
            table,
            blocks: 0,
            run_blocks: 0,
            change_blocks: 0,
            samples: 0,
            dropped: 0,
            lost_blocks: 0,
            first: None,
            trigger: None,
            period: None,
            from: 0,
        }
    }

    /// For a capture that waited for a trigger: index 0 is the pattern's sample `from`. Folded, it
    /// counts sample times, and may lie inside a block's sample.
    #[must_use]
    pub const fn from_sample(mut self, from: u64) -> Self {
        self.from = from;
        self
    }

    /// For a design that sends blocks of changes: [`Decoder::reading_changes`].
    #[must_use]
    pub const fn reading_changes(mut self, reads: bool) -> Self {
        self.decoder.reads_changes = reads;
        self
    }

    pub fn take(&mut self, block: &Block) -> Result<Taken, StreamWrong> {
        let mut wrong = None;
        let (mask, times, table, period) = (self.mask, self.times, self.table, self.period);
        let from = self.from;
        let taken = self
            .decoder
            .take(block, &mut |run| {
                if wrong.is_some() || run.count == 0 {
                    return;
                }
                if from != 0 {
                    for index in run.index..run.index + run.count {
                        let sample = index.wrapping_mul(u64::from(times)).wrapping_add(from);
                        let expected = pattern_from(sample, mask, times, period);
                        if run.value != expected {
                            wrong = Some(StreamWrong::Sample { index, found: run.value, expected });
                            return;
                        }
                    }
                    return;
                }
                if let Some(samples) = period {
                    let period = u64::from(samples);
                    let step = run.index / period;
                    let expected = period_pattern(run.index, samples) & mask;
                    if run.value != expected {
                        wrong = Some(StreamWrong::Sample { index: run.index, found: run.value, expected });
                    } else if (run.index + run.count - 1) / period != step {
                        let index = (step + 1) * period;
                        let expected = period_pattern(index, samples) & mask;
                        wrong = Some(StreamWrong::Sample { index, found: run.value, expected });
                    }
                    return;
                }
                for index in run.index..run.index + run.count {
                    let expected = if times == 1 {
                        stream_pattern(index) & mask
                    } else {
                        table[usize::from((index * u64::from(times)) & 1_024 != 0)][(index & 3) as usize]
                    };
                    if run.value != expected {
                        wrong = Some(StreamWrong::Sample { index, found: run.value, expected });
                        return;
                    }
                }
            })
            .map_err(StreamWrong::Block)?;
        if let Some(wrong) = wrong {
            return Err(wrong);
        }
        if taken.trigger {
            if let Some(first) = self.trigger {
                return Err(StreamWrong::SecondTrigger { first, again: taken.first });
            }
            self.trigger = Some(taken.first);
        }
        self.first.get_or_insert(taken.first);
        self.blocks += 1;
        self.run_blocks += u64::from(holds_runs(block));
        self.change_blocks += u64::from(holds_changes(block));
        self.samples += taken.samples;
        if let Some(gap) = taken.gap {
            self.lost_blocks += u64::from(gap.blocks);
            if gap.dropped {
                self.dropped += gap.samples;
            }
        }
        Ok(taken)
    }
}

/// A block from the bytes of one packet.
pub fn block_from_bytes(bytes: &[u8; BLOCK_BYTES]) -> Block {
    let mut block = [0; BLOCK_WORDS];
    let (words, _) = bytes.as_chunks::<4>();
    for (word, four) in block.iter_mut().zip(words) {
        *word = u32::from_le_bytes(*four);
    }
    block
}

/// A block as the bytes of one packet.
pub fn block_to_bytes(block: &Block) -> [u8; BLOCK_BYTES] {
    let mut bytes = [0; BLOCK_BYTES];
    let (words, _) = bytes.as_chunks_mut::<4>();
    for (four, word) in words.iter_mut().zip(block) {
        *four = word.to_le_bytes();
    }
    bytes
}

/// The reference encoder. Samples go in one at a time; whole blocks come out.
///
/// For each block it fills two buffers at once: the samples as they are, and the same samples
/// as runs. When the plain buffer is full and the runs did not fit beside it, the plain block
/// is sent. Otherwise the block goes on as runs until those are full. So a block never holds
/// fewer samples than a plain one, and a signal that changes at every sample costs only the
/// six words of a block that are not samples.
pub struct Encoder {
    width: Width,
    sequence: u32,
    /// The index of the block's first sample.
    first: u64,
    /// Samples in the block so far.
    samples: u64,
    dropped: bool,
    /// The block's first sample is the trigger's.
    trigger: bool,
    plain: [u32; PAYLOAD_WORDS],
    /// The plain buffer still counts: it is not full, or the runs did not fit.
    plain_live: bool,
    runs: [u32; PAYLOAD_WORDS],
    /// Words of finished run tokens.
    run_words: usize,
    /// The run that is still growing: its value and length.
    run: Option<(u32, u64)>,
    /// The runs did not fit into a block before the plain buffer was full.
    overflowed: bool,
}

impl Encoder {
    pub const fn new(width: Width) -> Self {
        Self {
            width,
            sequence: 0,
            first: 0,
            samples: 0,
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

    /// Takes one sample. Bits above the width are ignored.
    pub fn push(&mut self, sample: u32, out: &mut dyn FnMut(&Block)) {
        let sample = sample & self.width.mask();
        if !self.plain_live {
            if self.add_to_runs(sample) {
                self.samples += 1;
                return;
            }
            // the runs are full: the block goes, and the sample starts the next one
            self.send(false, out);
        }
        #[allow(clippy::cast_possible_truncation)]
        let place = self.samples as usize;
        let bits = self.width.bits() as usize;
        self.plain[place * bits / 32] |= sample << (place * bits % 32);
        if !self.overflowed && !self.add_to_runs(sample) {
            self.overflowed = true;
        }
        self.samples += 1;
        if place + 1 == self.width.plain_samples() {
            if self.overflowed {
                self.send(false, out);
            } else {
                self.plain_live = false;
            }
        }
    }

    /// Says that `count` samples were not taken here, as when the memory is full. The block in
    /// work is sent, and the next one carries the mark and starts `count` samples later.
    pub fn drop_samples(&mut self, count: u64, out: &mut dyn FnMut(&Block)) {
        if count == 0 {
            return;
        }
        if self.samples != 0 {
            self.send(false, out);
        }
        self.first += count;
        self.dropped = true;
    }

    /// Sends the block in work now, as it is, if it holds a sample: for a signal that stands
    /// still, whose run would otherwise keep a block from ending for minutes. Nothing else
    /// changes; the next block goes on from the next sample.
    pub fn flush(&mut self, out: &mut dyn FnMut(&Block)) {
        if self.samples != 0 {
            self.send(false, out);
        }
    }

    /// Says that the capture's samples begin at index `count`: those before it are not part of
    /// it, as before a trigger's window. For the start of a capture, before its first sample;
    /// a block in work is sent first, and the reader would then see samples missing.
    pub fn skip(&mut self, count: u64, out: &mut dyn FnMut(&Block)) {
        if count == 0 {
            return;
        }
        if self.samples != 0 {
            self.send(false, out);
        }
        self.first += count;
    }

    /// Says that the next sample is the one the trigger fired on: the block in work is sent,
    /// if it holds a sample, and the next block starts with that sample and says so.
    pub fn trigger(&mut self, out: &mut dyn FnMut(&Block)) {
        if self.samples != 0 {
            self.send(false, out);
        }
        self.trigger = true;
    }

    /// Ends the capture: what is in work goes out as the last block, which may be empty.
    pub fn finish(&mut self, out: &mut dyn FnMut(&Block)) {
        self.send(true, out);
    }

    /// Adds a sample to the runs, or says that it does not fit.
    fn add_to_runs(&mut self, sample: u32) -> bool {
        let token = self.width.token_words();
        match &mut self.run {
            Some((value, count)) if *value == sample && *count < self.width.longest_run() => {
                *count += 1;
                return true;
            }
            Some(_) if self.run_words + 2 * token > PAYLOAD_WORDS => return false,
            Some(_) => self.close_run(),
            None => {}
        }
        self.run = Some((sample, 1));
        true
    }

    /// Writes the growing run as a token.
    fn close_run(&mut self) {
        let Some((value, count)) = self.run.take() else { return };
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
        if self.trigger {
            flags |= FLAG_TRIGGER;
        }
        #[allow(clippy::cast_possible_truncation)]
        if plain {
            let used = (self.samples as usize * self.width.bits() as usize).div_ceil(32);
            block[PAYLOAD..PAYLOAD + used].copy_from_slice(&self.plain[..used]);
            block[USED] = used as u32 | ((self.samples as u32) << 16);
        } else {
            flags |= FLAG_RUNS;
            self.close_run();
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
        self.first += self.samples;
        self.samples = 0;
        self.dropped = false;
        self.trigger = false;
        self.plain = [0; PAYLOAD_WORDS];
        self.plain_live = true;
        self.run_words = 0;
        self.run = None;
        self.overflowed = false;
    }
}

/// `count` samples of the same `value`, the first at `index`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Run {
    pub index: u64,
    pub value: u32,
    pub count: u64,
}

/// Samples that are missing before a block.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Gap {
    /// The first missing sample.
    pub at: u64,
    /// How many are missing.
    pub samples: u64,
    /// Blocks that did not arrive. 0 when the analyser itself dropped the samples. Blocks lost before
    /// the first one of a capture with [`StartRule::Held`] held samples that nothing counts: `samples`
    /// is 0 there and `at` the first sample that came.
    pub blocks: u32,
    /// The analyser says it dropped samples here.
    pub dropped: bool,
}

/// What a block held.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Taken {
    pub sequence: u32,
    /// The index of its first sample.
    pub first: u64,
    /// The samples in it.
    pub samples: u64,
    /// What is missing between the block before and this one.
    pub gap: Option<Gap>,
    /// It was the capture's last block.
    pub last: bool,
    /// Its first sample is the one the trigger fired on.
    pub trigger: bool,
    /// Where the capture begins, as far as it is known after this block.
    pub start: Start,
}

/// What the host asked for, from which it works out where the capture begins when its first
/// block (number 0, which says so itself) is lost. The start of a capture without a trigger is
/// sample index 0 (`gateware/stream`: the first credit's sample has index 0, and the index
/// is cleared by every start). With a trigger the design keeps exactly the samples asked for
/// before the trigger's, so the start is the trigger block's first sample less that many.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StartRule {
    /// No trigger.
    FromZero,
    /// A trigger, with this many samples asked for before it.
    BeforeTrigger(u64),
    /// A trigger, with blocks held back until it fires (ADR 0028): the first block can have any number,
    /// which the block about the capture says ([`Decoder::begins_at`]), and that block says the
    /// trigger's sample too. The start is the first sample of that block: the oldest that was held.
    Held,
}

/// Where the capture's first sample is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Start {
    /// This index.
    Known(u64),
    /// Not yet: block 0 did not come and the trigger's block has not either. It may still.
    Pending,
    /// Not known and not to be known: block 0 and the trigger's block are both lost. The
    /// samples that did come have their indices; where the capture began is not said.
    Unknown,
}

/// Why a block was not taken. The decoder is as before the block; the samples of a refused
/// block show as a gap before the next good one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PackedError {
    /// The first word is not a block's: wrong mark or version.
    NotABlock { word: u32 },
    /// The checksum does not fit the block.
    Damaged { expected: u32, found: u32 },
    /// The block is for another number of channels than the capture.
    OtherWidth { bits: u32 },
    /// A flag is set that this version of the layout does not define: the block is from a later
    /// layout, or from a design that is wrong. `flags` holds the unknown bits.
    Unknown { flags: u32 },
    /// A field has a value the layout does not allow.
    Malformed(&'static str),
    /// The block is an earlier one, or the same again.
    OutOfOrder { expected: u32, found: u32 },
    /// The capture's last block has already been taken.
    Ended,
    /// A block about the capture is from another start: one from before.
    OtherStart { expected: u16, found: u16 },
}

impl fmt::Display for PackedError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotABlock { word } => {
                write!(f, "The data is not a block of the packed stream: it starts with {word:#010x}.")
            }
            Self::Damaged { expected, found } => write!(
                f,
                "A block of the stream is damaged: its checksum is {found:#010x}, its content gives {expected:#010x}."
            ),
            Self::OtherWidth { bits } => {
                write!(
                    f,
                    "A block of the stream has samples of {bits} channels, not what the capture was set to."
                )
            }
            Self::Unknown { flags } => write!(
                f,
                "A block of the stream sets flag bits {flags:#04x} that this version of Logica does not know, so it cannot be read. Update Logica to the version that matches the capture design in the analyser."
            ),
            Self::Malformed(what) => write!(f, "A block of the stream is not as the layout says: {what}."),
            Self::OutOfOrder { expected, found } => {
                write!(f, "Block {found} of the stream came where block {expected} or a later one was due.")
            }
            Self::Ended => write!(f, "A block came after the capture's last block."),
            Self::OtherStart { expected, found } => write!(
                f,
                "A block about the capture is from start {found} and not from this one, {expected}: it is from an earlier capture."
            ),
        }
    }
}

/// A block of changes read before its turn. Reading one needs nothing of the blocks before it,
/// and is most of the work of a busy stream, so blocks can be read on several threads and then
/// taken in order ([`Sequencer::frame_ahead`]).
pub struct Ahead {
    changes: Changes,
    result: Result<(), &'static str>,
}

impl Ahead {
    pub const fn new() -> Self {
        Self { changes: Changes::new(), result: Ok(()) }
    }

    /// Reads `block`, which says that it holds changes ([`holds_changes`]), of a stream of `width`.
    pub fn read(&mut self, block: &Block, width: Width) {
        self.result = self.changes.read(block, width);
    }
}

impl Default for Ahead {
    fn default() -> Self {
        Self::new()
    }
}

/// Reads the stream block by block.
pub struct Decoder {
    width: Width,
    sequence: u32,
    /// The index the next sample has when nothing is missing.
    next: u64,
    /// A block has been taken: until then the capture may begin at any index.
    begun: bool,
    ended: bool,
    rule: StartRule,
    /// With [`StartRule::Held`]: a block about the capture has said the first block's number.
    told: bool,
    start: Start,
    /// The first sample of the first block taken while the start was pending.
    held_from: Option<u64>,
    /// Blocks of changes are taken ([`Decoder::reading_changes`]).
    reads_changes: bool,
    /// Where one is read to.
    changes: Changes,
}

impl Decoder {
    pub const fn new(width: Width) -> Self {
        Self::with_start(width, StartRule::FromZero)
    }

    /// A decoder that works out where the capture begins by `rule` if block 0 does not come.
    pub const fn with_start(width: Width, rule: StartRule) -> Self {
        Self {
            width,
            sequence: 0,
            next: 0,
            begun: false,
            ended: false,
            rule,
            told: false,
            start: Start::Pending,
            held_from: None,
            reads_changes: false,
            changes: Changes::new(),
        }
    }

    /// Whether blocks of changes (flag bit 6, `changes.rs`) are taken: for a design that says it
    /// sends them (`design::Features::sends_changes`). Otherwise they are refused as blocks with a
    /// flag that is not known.
    #[must_use]
    pub const fn reading_changes(mut self, reads: bool) -> Self {
        self.reads_changes = reads;
        self
    }

    /// The number of the capture's first block, with [`StartRule::Held`]. Once a block has been taken
    /// it changes nothing: a later block about the capture says what would follow then.
    pub const fn begins_at(&mut self, number: u32) {
        if matches!(self.rule, StartRule::Held) && !self.begun {
            self.sequence = number;
            self.told = true;
        }
    }

    /// Where the capture begins, as far as the blocks taken say.
    pub const fn start(&self) -> Start {
        self.start
    }

    /// The index of the next sample that is due.
    pub const fn next_sample(&self) -> u64 {
        self.next
    }

    /// Where the capture begins, once a block says or the rule can: block 0 says so itself. With
    /// no trigger, a later first block means the capture began at 0. With a trigger, the block
    /// that holds the trigger's sample says it by the samples asked for before it. A block
    /// before that cannot be placed yet; once the samples that came run past what a window
    /// before the trigger can hold, the trigger's block is not coming (blocks never span the
    /// trigger's sample, so none that is before it holds more than the window).
    const fn resolve(&self, sequence: u32, first: u64, held: u64, trigger: bool) -> Start {
        if sequence == 0 {
            return Start::Known(first);
        }
        match self.rule {
            StartRule::FromZero => Start::Known(0),
            // the oldest block held, if it is the one that came first
            StartRule::Held if self.told && sequence == self.sequence => Start::Known(first),
            StartRule::Held => Start::Unknown,
            StartRule::BeforeTrigger(before) => {
                if trigger {
                    return Start::Known(first.saturating_sub(before));
                }
                let from = match self.held_from {
                    Some(from) => from,
                    None => first,
                };
                if first.saturating_sub(from).saturating_add(held) > before {
                    Start::Unknown
                } else {
                    Start::Pending
                }
            }
        }
    }

    /// Takes one block and hands its samples to `sink` as runs, in order. Equal samples that
    /// follow each other inside the block come as one run. Generic in the sink so that a run
    /// is not a call through a pointer: a busy stream is a run for every sample.
    pub fn take<F: FnMut(Run) + ?Sized>(
        &mut self,
        block: &Block,
        sink: &mut F,
    ) -> Result<Taken, PackedError> {
        if self.ended {
            return Err(PackedError::Ended);
        }
        let head = block[0];
        if head >> 16 != MAGIC || (head >> 8) & 0xFF != VERSION {
            return Err(PackedError::NotABlock { word: head });
        }
        let expected = crc32(&block[..CRC]);
        if block[CRC] != expected {
            return Err(PackedError::Damaged { expected, found: block[CRC] });
        }
        self.take_whole(block, None, None, sink)
    }

    /// [`Decoder::take`] for a block whose mark, version and checksum the caller has checked
    /// already (as [`Reader`] does to tell a block from bytes that only look like one): the
    /// checksum is a quarter of the work of a busy stream and is not done twice. A block that
    /// does not pass those checks may be read as nonsense or refused for another reason; it
    /// never reads out of bounds.
    pub fn take_checked<F: FnMut(Run) + ?Sized>(
        &mut self,
        block: &Block,
        sink: &mut F,
    ) -> Result<Taken, PackedError> {
        if self.ended {
            return Err(PackedError::Ended);
        }
        self.take_whole(block, None, None, sink)
    }

    /// [`Decoder::take_checked`] for [`Sequencer::frame_words`] and [`Sequencer::frame_ahead`].
    fn take_into<F: FnMut(Run) + ?Sized>(
        &mut self,
        block: &Block,
        ahead: Option<&Ahead>,
        words: Option<&mut Vec<u32>>,
        sink: &mut F,
    ) -> Result<Taken, PackedError> {
        if self.ended {
            return Err(PackedError::Ended);
        }
        self.take_whole(block, ahead, words, sink)
    }

    /// With `words`, the samples of a block that is cheaper to take as words than as runs (a plain
    /// block, or a dense block of changes) are appended there and no run is made of them.
    fn take_whole<F: FnMut(Run) + ?Sized>(
        &mut self,
        block: &Block,
        ahead: Option<&Ahead>,
        words: Option<&mut Vec<u32>>,
        sink: &mut F,
    ) -> Result<Taken, PackedError> {
        let flags = block[0] & 0xFF;
        let known = if self.reads_changes { FLAGS_KNOWN | FLAG_CHANGES } else { FLAGS_KNOWN };
        if flags & !known != 0 {
            return Err(PackedError::Unknown { flags: flags & !known });
        }
        let width = Width::from_code(flags);
        if width != self.width {
            return Err(PackedError::OtherWidth { bits: width.bits() });
        }
        let runs = flags & FLAG_RUNS != 0;
        let changes = flags & FLAG_CHANGES != 0;
        if changes {
            if runs {
                return Err(PackedError::Malformed("it says that it holds runs and changes at once"));
            }
            match ahead {
                Some(ahead) => ahead.result,
                None => self.changes.read(block, width),
            }
            .map_err(PackedError::Malformed)?;
        }
        // what the block of changes holds: read ahead of its turn, or just now
        let read = ahead.map_or(&self.changes, |ahead| &ahead.changes);
        // (a block of changes has its own word 254, which was read with it)
        let count = if changes { 0 } else { block[USED] };
        let used = (count & 0xFFFF) as usize;
        let plain_samples = (count >> 16) as usize;
        if used > PAYLOAD_WORDS {
            return Err(PackedError::Malformed("more words are used than a block has"));
        }
        if runs && (plain_samples != 0 || !used.is_multiple_of(width.token_words())) {
            return Err(PackedError::Malformed("the runs do not end with a whole run"));
        }
        if !runs && used != (plain_samples * width.bits() as usize).div_ceil(32) {
            return Err(PackedError::Malformed("the words used do not fit the number of samples"));
        }
        let payload = &block[PAYLOAD..PAYLOAD + used];

        let sequence = block[SEQUENCE];
        // the first of blocks that were held back can have any number, also one past 2^31
        let held_first = self.rule == StartRule::Held && !self.begun;
        let lost = if held_first && !self.told { 0 } else { sequence.wrapping_sub(self.sequence) };
        if lost > u32::MAX / 2 {
            return Err(PackedError::OutOfOrder { expected: self.sequence, found: sequence });
        }
        let first = u64::from(block[FIRST_LOW]) | (u64::from(block[FIRST_HIGH]) << 32);
        let dropped = flags & FLAG_DROPPED != 0;
        let trigger = flags & FLAG_TRIGGER != 0;

        // what the block holds must end inside the 64 bits of an index
        let held: u64 = if runs {
            payload
                .chunks_exact(width.token_words())
                .map(|token| match *token {
                    [_, less_one] => u64::from(less_one) + 1,
                    [both] => u64::from(both >> width.bits()) + 1,
                    _ => unreachable!("a token is one or two words"),
                })
                .sum()
        } else if changes {
            read.samples(width)
        } else {
            plain_samples as u64
        };
        if first.checked_add(held).is_none() {
            return Err(PackedError::Malformed("its samples run past the last index there is"));
        }

        // Where the capture begins: block 0 says so; if it is lost, the host's rule does.
        let start = match self.start {
            Start::Pending => self.resolve(sequence, first, held, trigger),
            settled => settled,
        };
        // (only once the block is taken does the decoder change)
        let before = match start {
            Start::Known(at) if !self.begun => at,
            Start::Known(_) => self.next,
            // nothing says where the capture began: the first block that came is the first
            Start::Pending | Start::Unknown if !self.begun => first,
            Start::Pending | Start::Unknown => self.next,
        };
        if first < before {
            return Err(PackedError::Malformed("its first sample is one that has already come"));
        }
        if first != before && lost == 0 && !dropped {
            return Err(PackedError::Malformed("samples are missing and nothing says why"));
        }
        let gap = (lost != 0 || dropped || first != before).then_some(Gap {
            at: before,
            samples: first - before,
            blocks: lost,
            dropped,
        });
        // with no start known the blocks before the first one cannot be placed: no gap
        let gap = if self.begun || matches!(start, Start::Known(_)) { gap } else { None };
        // what was dropped before the first block held is from before the capture; a block lost there
        // is from it, and nothing says what it held
        let gap = if held_first {
            (lost != 0).then_some(Gap { at: first, samples: 0, blocks: lost, dropped })
        } else {
            gap
        };

        let mut index = first;
        if runs {
            for token in payload.chunks_exact(width.token_words()) {
                let (value, less_one) = match *token {
                    [value, less_one] => (value, less_one),
                    [both] => (both & width.mask(), both >> width.bits()),
                    _ => unreachable!("a token is one or two words"),
                };
                let count = u64::from(less_one) + 1;
                sink(Run { index, value, count });
                index += count;
            }
        } else if changes {
            match words {
                Some(words) if read.dense() => read.words_into(width, words),
                _ => read.hand_out(width, first, sink),
            }
            index += held;
        } else {
            match (words, plain_words(block)) {
                (Some(words), Some(plain)) => words.extend_from_slice(plain),
                _ => runs_of_words(width, payload, plain_samples, index, sink),
            }
            index += held;
        }

        let last = flags & FLAG_LAST != 0;
        self.sequence = sequence.wrapping_add(1);
        self.next = index;
        self.begun = true;
        self.ended = last;
        self.start = start;
        if start == Start::Pending {
            self.held_from.get_or_insert(first);
        }
        Ok(Taken { sequence, first, samples: index - first, gap, last, trigger, start })
    }
}

#[cfg(test)]
mod tests;
