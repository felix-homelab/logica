//! The block about the capture: what a design that holds its blocks back until the trigger says of the
//! capture itself, while it waits and when the trigger has fired (ADR 0028,
//! `devices/fnirsi-dla/docs/packed-stream.md`, "The block about the capture"). It holds no samples and
//! is not in the row of the blocks' numbers. Uses `core` only.

// the fields are bit fields of a word, cut to their width on purpose
#![allow(clippy::cast_possible_truncation)]

use super::{
    BLOCK_WORDS, Block, CRC, FIRST_HIGH, FIRST_LOW, FLAG_CHANGES, FLAG_RUNS, MAGIC, PAYLOAD, PAYLOAD_WORDS,
    PackedError, SEQUENCE, USED, VERSION, crc32,
};

/// The flags of a block about the capture: runs and changes at once, which no block of samples is.
/// Every reader from before it refuses a block with both.
pub const FLAGS_ABOUT: u32 = FLAG_RUNS | FLAG_CHANGES;
/// The words of a block about the capture that say something, from word 4 on.
pub const ABOUT_WORDS: usize = 6;
/// A trigger table has 16 levels at the most, and the time is said in sixteenths.
const MOST_OF_16: u8 = 16;

/// What the capture does when the block is made.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hold {
    /// It waits for the trigger. No block of samples comes.
    Waiting,
    /// The trigger fired on this sample, counted in sample times since the start. What was held
    /// follows, and everything after it.
    Fired { at: u64 },
    /// It was stopped before the trigger fired. What was held follows, and then nothing.
    Stopped,
}

/// A block about the capture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct About {
    /// How many of these blocks the start sent before this one.
    pub number: u32,
    /// The sample times since the start: how long it has looked.
    pub sampled: u64,
    pub hold: Hold,
    /// The trigger's levels that are complete, 0 to 16.
    pub steps: u8,
    /// The matches the level it waits at still needs.
    pub matches_left: u8,
    /// The nonce of the start it belongs to.
    pub nonce: u16,
    /// How much of the time asked for before the trigger is held, in sixteenths, rounded down. 0 when
    /// the start asked by room only.
    pub sixteenths: u8,
    /// The whole blocks held.
    pub held: u32,
    /// The number of the first block of samples that follows, or that would follow now.
    pub first_block: u32,
}

/// Whether a block is about the capture and holds no samples.
pub const fn is_about(block: &Block) -> bool {
    block[0] & FLAGS_ABOUT == FLAGS_ABOUT
}

impl About {
    /// The block a design makes of it. `steps` and `sixteenths` are cut to their 5 bits.
    pub fn block(&self) -> Block {
        let (state, at) = match self.hold {
            Hold::Waiting => (1, 0),
            Hold::Fired { at } => (2, at),
            Hold::Stopped => (3, 0),
        };
        let mut block = [0; BLOCK_WORDS];
        block[0] = (MAGIC << 16) | (VERSION << 8) | FLAGS_ABOUT;
        block[SEQUENCE] = self.number;
        block[FIRST_LOW] = self.sampled as u32;
        block[FIRST_HIGH] = (self.sampled >> 32) as u32;
        block[PAYLOAD] = state | u32::from(self.steps & 0x1F) << 8 | u32::from(self.matches_left) << 16;
        block[PAYLOAD + 1] = u32::from(self.nonce) | u32::from(self.sixteenths & 0x1F) << 16;
        block[PAYLOAD + 2] = self.held;
        block[PAYLOAD + 3] = self.first_block;
        block[PAYLOAD + 4] = at as u32;
        block[PAYLOAD + 5] = (at >> 32) as u32;
        block[USED] = ABOUT_WORDS as u32;
        block[CRC] = crc32(&block[..CRC]);
        block
    }

    /// Reads a block that [`is_about`] the capture and whose mark, version and checksum are checked.
    /// Bits that have no meaning yet and words past the six are for a later design and not looked at.
    pub fn read(block: &Block) -> Result<Self, PackedError> {
        let other = block[0] & 0xFF & !FLAGS_ABOUT;
        if other != 0 {
            return Err(PackedError::Unknown { flags: other });
        }
        let used = block[USED] as usize;
        if !(ABOUT_WORDS..=PAYLOAD_WORDS).contains(&used) {
            return Err(PackedError::Malformed("the words used are not those of a block about the capture"));
        }
        let [state, start, held, first_block, at_low, at_high] =
            [0, 1, 2, 3, 4, 5].map(|word| block[PAYLOAD + word]);
        let hold = match state & 3 {
            1 => Hold::Waiting,
            2 => Hold::Fired { at: u64::from(at_low) | u64::from(at_high) << 32 },
            3 => Hold::Stopped,
            _ => return Err(PackedError::Malformed("it does not say whether the capture waits")),
        };
        let (steps, sixteenths) = ((state >> 8) as u8 & 0x1F, (start >> 16) as u8 & 0x1F);
        if steps > MOST_OF_16 || sixteenths > MOST_OF_16 {
            return Err(PackedError::Malformed("it counts more than 16 steps or sixteenths"));
        }
        Ok(Self {
            number: block[SEQUENCE],
            sampled: u64::from(block[FIRST_LOW]) | u64::from(block[FIRST_HIGH]) << 32,
            hold,
            steps,
            matches_left: (state >> 16) as u8,
            nonce: start as u16,
            sixteenths,
            held,
            first_block,
        })
    }
}

/// The trigger's sample in 64 bits, as a design works it out: the trigger says the low 16 bits `low` of
/// its sample's number a little later, when `count` samples have been taken. The upper bits are the
/// count's, one less when the count has gone over a multiple of 65,536 in between. Right as long as the
/// sample is one of the last 65,536 before the one that is numbered `count`, or that one.
pub const fn trigger_sample(count: u64, low: u16) -> u64 {
    let upper = count >> 16;
    let upper = if low > count as u16 { upper.wrapping_sub(1) } else { upper };
    upper << 16 | low as u64
}

#[cfg(test)]
mod tests;
