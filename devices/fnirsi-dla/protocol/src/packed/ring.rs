//! Which blocks the analyser's memory holds while a capture waits for its trigger: the reference the
//! gateware is checked against (ADR 0028, `devices/fnirsi-dla/docs/packed-stream.md`, "What is held
//! before the trigger"). It knows blocks by their numbers only. Uses `core` only.

/// The notes in the time asked for, and the one that began it.
const NOTED: usize = 17;

/// The blocks held. Two limits, and what either one says is too old is dropped, whole blocks, the
/// oldest first:
///
/// - **Room:** at most so many blocks.
/// - **Time:** after so many words of samples the ring notes the number of the block that is being
///   written. With a note it drops the blocks before the note 16 notes back. Each of them was whole
///   when that note was taken, so every sample in it is older than 16 notes.
///
/// So at least 16 times the words between two notes are held, if there is room, and at the most those
/// words once more and what the oldest block holds from before its note. Block numbers wrap after 2^32.
#[derive(Debug, Clone)]
pub struct Ring {
    most_blocks: u32,
    /// 0: no notes, by room only.
    words_a_note: u32,
    words: u32,
    /// The oldest block held, and the one being written.
    first: u32,
    writing: u32,
    /// The last notes, the oldest first. The start is one: nothing is older.
    notes: [u32; NOTED],
    noted: usize,
}

impl Ring {
    /// Empty, as after a start. `most_blocks` is at least 1.
    pub const fn new(most_blocks: u32, words_a_note: u32) -> Self {
        Self { most_blocks, words_a_note, words: 0, first: 0, writing: 0, notes: [0; NOTED], noted: 1 }
    }

    /// A word of samples was taken, after the blocks that its coming ended were whole
    /// ([`Ring::block`]).
    pub fn word(&mut self) {
        if self.words_a_note == 0 {
            return;
        }
        self.words += 1;
        if self.words < self.words_a_note {
            return;
        }
        self.words = 0;
        if self.noted == NOTED {
            self.notes.copy_within(1.., 0);
            self.noted -= 1;
        }
        self.notes[self.noted] = self.writing;
        self.noted += 1;
        if self.noted == NOTED && before(self.first, self.notes[0]) {
            self.first = self.notes[0];
        }
    }

    /// The block being written is whole.
    pub fn block(&mut self) {
        self.writing = self.writing.wrapping_add(1);
        if self.held() > self.most_blocks {
            self.first = self.first.wrapping_add(1);
        }
    }

    /// The whole blocks held.
    pub const fn held(&self) -> u32 {
        self.writing.wrapping_sub(self.first)
    }

    /// The number of the oldest block held, or of the one being written when none is.
    pub const fn first_block(&self) -> u32 {
        self.first
    }

    /// How much of the time asked for is held, in sixteenths, rounded down; 0 without notes.
    pub fn sixteenths(&self) -> u8 {
        let whole = self.notes[..self.noted].iter().filter(|&&note| !before(note, self.first)).count();
        u8::try_from(whole.saturating_sub(1)).unwrap_or(u8::MAX)
    }
}

/// Whether block `number` comes before block `other`.
const fn before(number: u32, other: u32) -> bool {
    number.wrapping_sub(other) > u32::MAX / 2
}

#[cfg(test)]
mod tests;
