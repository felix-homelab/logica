//! Writes what a packer of blocks of changes is simulated against (issue #250): words with the
//! clocks they come at, and the blocks the reference (`packed::ChangesEncoder`) makes of them.
//!
//! ```text
//! cargo run -p logica-fnirsi-dla-protocol --example changes_vectors -- <4|8|16|32|2|1> <flush> <folder>
//! ```
//!
//! The first argument is the channels, 2 and 1 folded into 4 lanes; a block goes out 2^`<flush>`
//! clocks after its first word, 12 to 17. It writes `ops.hex` and `blocks.hex`, and prints how many
//! captures, words, blocks and plain blocks they hold.
//!
//! A line of `ops.hex` is 13 hexadecimal digits: a kind (1), clocks (4) and a word (8). Kinds: 0 a
//! word, that many clocks without one before it; 1 the same, and the word begins a block (a cut);
//! 2 a capture begins; 3 it ends; f the end of the file. A line of `blocks.hex` is a word.
//!
//! The words come so that a packer with two blocks of memory, which writes a block out in at most
//! [`BLOCK_CLOCKS`] clocks, never has to drop one.

use std::fmt::Write as _;
use std::process::ExitCode;

use logica_fnirsi_dla_protocol::packed::{Block, ChangesEncoder, FLAG_CHANGES, Width};

/// The clocks a packer may take from a block's end to its last word being out.
const BLOCK_CLOCKS: u64 = 280;

struct Vectors {
    lanes: u32,
    flush: u64,
    encoder: ChangesEncoder,
    ops: String,
    out: String,
    captures: usize,
    words: usize,
    blocks: usize,
    plain: usize,
    /// Of the capture: the clock of the next word at the earliest, and when all blocks are out.
    clock: u64,
    sent: u64,
    /// Words since a block went out last.
    since: usize,
    state: u32,
}

fn encoder(lanes: u32, flush: u64) -> ChangesEncoder {
    match Width::for_lanes(lanes) {
        Some(width) if lanes >= 4 => ChangesEncoder::new(width, flush),
        _ => ChangesEncoder::folded(4 / lanes, flush),
    }
}

impl Vectors {
    fn random(&mut self) -> u32 {
        self.state ^= self.state << 13;
        self.state ^= self.state >> 17;
        self.state ^= self.state << 5;
        self.state
    }

    fn op(&mut self, kind: u32, clocks: u64, word: u32) {
        let _ = writeln!(self.ops, "{kind:x}{clocks:04x}{word:08x}");
    }

    /// Hands what the encoder is told by `tell` on to the blocks.
    fn encode(&mut self, tell: impl FnOnce(&mut ChangesEncoder, &mut dyn FnMut(&Block))) {
        let before = self.blocks;
        let (out, blocks, plain) = (&mut self.out, &mut self.blocks, &mut self.plain);
        tell(&mut self.encoder, &mut |block| {
            for word in block {
                let _ = writeln!(out, "{word:08x}");
            }
            *blocks += 1;
            *plain += usize::from(block[0] & FLAG_CHANGES == 0);
        });
        if self.blocks != before {
            self.sent = self.sent.max(self.clock) + BLOCK_CLOCKS;
            self.since = 0;
        }
    }

    /// A word after `clocks` clocks without one, or more where a block has to go out first.
    fn word(&mut self, clocks: u64, word: u32, cut: bool) {
        let mut clocks = clocks;
        if cut || self.since >= 245 {
            clocks = clocks.max(self.sent.saturating_sub(self.clock));
        }
        self.clock += clocks;
        self.op(u32::from(cut), clocks, word);
        let clock = self.clock;
        self.encode(|encoder, out| {
            if cut {
                encoder.cut(out);
            }
            encoder.push(word, clock, out);
        });
        self.clock += 1;
        self.since += 1;
        self.words += 1;
    }

    fn capture(&mut self, words: impl FnOnce(&mut Self)) {
        self.op(2, 0, 0);
        self.encoder = encoder(self.lanes, self.flush);
        (self.clock, self.sent, self.since) = (0, 0, 0);
        words(self);
        self.op(3, 0, 0);
        self.encode(ChangesEncoder::finish);
        self.captures += 1;
    }

    /// The word after `before` whose change is `change`: each sample xor the one before it.
    fn changed(&self, before: u32, change: u32) -> u32 {
        let mut sample = before >> (32 - self.lanes);
        (0..32 / self.lanes).fold(0, |word, place| {
            sample ^= change >> (self.lanes * place) & (u32::MAX >> (32 - self.lanes));
            word | sample << (self.lanes * place)
        })
    }
}

fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let [lanes, flush, folder] = arguments.as_slice() else { return usage() };
    let (Ok(lanes @ (1 | 2 | 4 | 8 | 16 | 32)), Ok(flush @ 12..=17)) = (lanes.parse(), flush.parse::<u32>())
    else {
        return usage();
    };
    let mut vectors = Vectors {
        lanes,
        flush: 1 << flush,
        encoder: encoder(lanes, 1 << flush),
        ops: String::new(),
        out: String::new(),
        captures: 0,
        words: 0,
        blocks: 0,
        plain: 0,
        clock: 0,
        sent: 0,
        since: 0,
        state: 0x2026_1223 ^ lanes,
    };

    // nothing, one word, a block's 250 and one more, plain and changes, with and without a cut
    // after the first 250, in every clock
    vectors.capture(|_| ());
    for length in [1, 249, 250, 251, 600] {
        for (kind, cut) in [(0, false), (0, true), (1, false), (1, true), (2, true)] {
            vectors.capture(|vectors| {
                let mut word = 0;
                for place in 0..length {
                    word = match kind {
                        0 => vectors.random(),
                        1 => vectors.changed(word, u32::from(place % 5 == 4) << 9),
                        _ => word,
                    };
                    vectors.word(0, word, cut && place == 250);
                }
            });
        }
    }
    // every gap around the codes' limits, as far as the flush lets it grow
    vectors.capture(|vectors| {
        let mut word = 0x8000_0001;
        vectors.word(0, word, false);
        let near = |limit: u32| limit - 2..=limit + 1;
        let gaps = (0..=30).chain(near(284)).chain(near(256 + 284)).chain(near(4 * 256 + 284));
        for gap in gaps.chain([(1 << 16) + 283, (1 << 16) + 284, (1 << 17) - 2]) {
            if u64::from(gap) + 2 > vectors.flush {
                continue;
            }
            if gap > 1000 {
                // a block of its own, or the flush would come first
                vectors.word(0, word, true);
            }
            let still = vectors.changed(word, 0);
            for _ in 0..gap {
                vectors.word(0, still, false);
            }
            let change = vectors.random() | 1;
            word = vectors.changed(still, change);
            vectors.word(0, word, false);
        }
    });
    if flush <= 13 {
        signals(&mut vectors);
    }
    vectors.op(0xF, 0, 0);

    for (name, text) in [("ops.hex", &vectors.ops), ("blocks.hex", &vectors.out)] {
        let path = std::path::Path::new(folder).join(name);
        if let Err(error) = std::fs::write(&path, text) {
            eprintln!("{} could not be written: {error}", path.display());
            return ExitCode::FAILURE;
        }
    }
    let Vectors { captures, words, blocks, plain, .. } = vectors;
    println!("{captures} captures, {words} words, {blocks} blocks, {plain} of them plain");
    ExitCode::SUCCESS
}

fn signals(vectors: &mut Vectors) {
    // every mask of changed groups, some of them again
    vectors.capture(|vectors| {
        let mut word = 0;
        for mask in 1..256u32 {
            let random = vectors.random();
            let change = (0..8).filter(|group| mask >> group & 1 != 0).fold(0, |all, group| {
                let value = random >> (4 * group) & 0xF;
                all | value.max(1) << (4 * group)
            });
            for again in 0..=random >> 30 {
                word = vectors.changed(word, change);
                vectors.word(u64::from(again & 1), word, false);
                if random & 3 == 0 {
                    word = vectors.changed(word, 0);
                    vectors.word(0, word, false);
                }
            }
        }
    });
    // a cut after every number of words from 1 to 270, noise and few changes
    for noise in [true, false] {
        vectors.capture(|vectors| {
            let mut word = 0;
            for length in 1..=270 {
                for place in 0..length {
                    let random = vectors.random();
                    let change = if noise { random } else { u32::from(random >> 29 == 0) << (random & 31) };
                    word = vectors.changed(word, change);
                    vectors.word(0, word, place == 0);
                }
            }
        });
    }
    // stretches that stand still, change now and then, change in every word, are dense or noise,
    // with words in every clock or in some
    vectors.capture(|vectors| {
        let mut word = 0;
        let mut again = [1, 2];
        for _ in 0..90 {
            let (length, kind, pace) =
                (vectors.random() % 2500 + 1, vectors.random() % 8, vectors.random() % 3);
            // (some stretches near the density at which a block goes out plain)
            let dense = vectors.random() % 16;
            for _ in 0..length {
                let random = vectors.random();
                let change = match kind {
                    0 => 0,
                    1 => u32::from(random % 40 == 0) << (random >> 27),
                    2 => 1 << (random >> 27),
                    3 => again[usize::from(random % 9 == 0)],
                    4 => vectors.random() & vectors.random() & random,
                    5 | 6 if random % 16 < dense => vectors.random(),
                    5 | 6 => vectors.random() & vectors.random() & random & 0x0F0F_00FF,
                    _ => random,
                };
                if change != 0 {
                    again = [change, again[0]];
                }
                word = vectors.changed(word, change);
                let clocks = match pace {
                    0 => 0,
                    1 => u64::from(random >> 8 & 3),
                    _ => u64::from(random >> 8 & 0x3F == 0) * 90,
                };
                vectors.word(clocks, word, random >> 14 & 0x7FF == 0);
            }
        }
    });
}

fn usage() -> ExitCode {
    eprintln!("usage: changes_vectors <4|8|16|32|2|1> <flush, 12 to 17> <folder>");
    ExitCode::FAILURE
}
