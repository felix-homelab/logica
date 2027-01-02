//! Reading the stream from bytes, wherever the pieces were cut. [`Reader`] joins what is left of
//! one piece to the next, and when a block cannot be read it looks forward for the next place
//! where a block's mark, version and checksum agree, instead of ending the capture. Uses `core`
//! only. What it does and why is in `devices/fnirsi-dla/docs/packed-stream.md`.

use core::fmt;

use super::{
    About, Ahead, BLOCK_BYTES, Decoder, Hold, MAGIC, PackedError, Run, StartRule, Taken, VERSION, Width,
    block_from_bytes, crc32_of, is_about,
};

/// The most bytes in a row that may be unreadable (skipped, or in blocks that were refused)
/// before reading ends: 1 MiB, a thousand blocks. A design that sends nothing else is not worth
/// reading on, and so no input can keep the reader scanning for ever.
pub const MOST_UNREAD_IN_A_ROW: u64 = 1 << 20;
/// The most stretches of unreadable bytes (each between two good blocks) before reading ends.
pub const MOST_STRETCHES: u32 = 1024;

/// What the reader found, in the order of the stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Item {
    /// A run of a block that was taken; the block's [`Item::Block`] follows its runs.
    Run(Run),
    /// A block that was taken.
    Block(Taken),
    /// A block about the capture, for a reader that was told of them ([`Reader::reading_about`]).
    About(About),
    /// A block that the decoder refused although it was whole and its checksum agreed.
    Refused(PackedError),
    /// Bytes that were not a block and were passed over to find the next one. Comes before the
    /// next block that is found.
    Skipped { bytes: u64 },
}

/// Why reading ended: too much of the stream was unreadable.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReadError {
    /// More than [`MOST_UNREAD_IN_A_ROW`] bytes in a row.
    NoBlockFor { bytes: u64 },
    /// More than [`MOST_STRETCHES`] separate stretches.
    TooManyStretches { stretches: u32 },
}

impl fmt::Display for ReadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoBlockFor { bytes } => write!(
                f,
                "No block of the stream could be read in {bytes} bytes in a row (reading goes on for {MOST_UNREAD_IN_A_ROW} at most)."
            ),
            Self::TooManyStretches { stretches } => write!(
                f,
                "The stream had {stretches} separate stretches that could not be read (reading goes on for {MOST_STRETCHES} at most)."
            ),
        }
    }
}

/// What the bytes of the stream are, found by [`Framer`] before anything is decoded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(clippy::large_enum_variant)] // a block is what almost every frame is
pub enum Frame {
    /// A block whose mark, version and checksum agree.
    Block(super::Block),
    /// Bytes that are not a block, passed over to find the next place that could begin one.
    Garbage { bytes: u64 },
    /// What was held back when the stream ended (`Framer::finish`): never became a block.
    Tail { bytes: u64 },
}

/// The first half of reading: cuts the bytes of the stream, in pieces of any length, into
/// blocks and what is between them, and checks each block's checksum. It does no decoding, so
/// it can run on a thread of its own in front of a [`Sequencer`].
pub struct Framer {
    /// The start of a block that did not come whole yet: what is left of the pieces before.
    held: [u8; BLOCK_BYTES],
    len: usize,
    checksum: Checksum,
}

/// A CRC-32 of bytes, the one of [`super::crc32`].
pub type Checksum = fn(&[u8]) -> u32;

impl Default for Framer {
    fn default() -> Self {
        Self::new()
    }
}

impl Framer {
    pub const fn new() -> Self {
        Self::with_checksum(crc32_of_bytes)
    }

    /// A framer that computes the blocks' CRC-32 with `checksum`: a host has processor
    /// instructions for it, which this crate (`core` only) cannot use.
    pub const fn with_checksum(checksum: Checksum) -> Self {
        Self { held: [0; BLOCK_BYTES], len: 0, checksum }
    }

    /// Bytes held back: the start of a block that has not come whole.
    pub const fn held(&self) -> usize {
        self.len
    }

    /// Takes the next bytes and hands what they hold to `out` in order. A piece that ends
    /// inside a block is carried to the next.
    pub fn push<F: FnMut(Frame) + ?Sized>(&mut self, mut rest: &[u8], out: &mut F) {
        loop {
            if self.len == 0 {
                let Some((window, _)) = rest.split_first_chunk::<BLOCK_BYTES>() else {
                    self.held[..rest.len()].copy_from_slice(rest);
                    self.len = rest.len();
                    return;
                };
                rest = &rest[frame(window, self.checksum, out)..];
            } else {
                let take = (BLOCK_BYTES - self.len).min(rest.len());
                self.held[self.len..self.len + take].copy_from_slice(&rest[..take]);
                self.len += take;
                rest = &rest[take..];
                if self.len < BLOCK_BYTES {
                    return;
                }
                let window = self.held;
                let used = frame(&window, self.checksum, out);
                self.held.copy_within(used.., 0);
                self.len = BLOCK_BYTES - used;
            }
        }
    }

    /// Says what is left when the stream ends: bytes held back that never became a block.
    pub fn finish<F: FnMut(Frame) + ?Sized>(&mut self, out: &mut F) {
        if self.len > 0 {
            out(Frame::Tail { bytes: self.len as u64 });
            self.len = 0;
        }
    }
}

/// Looks at the bytes in front: a block (1,024 bytes used) or not one (some of the bytes passed
/// over; a place needs four bytes to be told, so the last three are kept for the next look).
/// Returns how many bytes it used.
fn frame<F: FnMut(Frame) + ?Sized>(window: &[u8; BLOCK_BYTES], checksum: Checksum, out: &mut F) -> usize {
    if let Some(block) = whole_block(window, checksum) {
        out(Frame::Block(block));
        return BLOCK_BYTES;
    }
    let used = next_mark(window, 1).unwrap_or(BLOCK_BYTES - 3);
    out(Frame::Garbage { bytes: used as u64 });
    used
}

/// The second half of reading: takes [`Frame`]s in order, decodes the blocks and keeps the
/// count of what could not be read, which ends reading when it is too much.
pub struct Sequencer {
    decoder: Decoder,
    /// The nonce of the start whose blocks about the capture are read.
    about: Option<u16>,
    /// Bytes passed over and not yet said so.
    skipped: u64,
    in_a_row: u64,
    stretches: u32,
    in_stretch: bool,
}

impl Sequencer {
    /// A sequencer whose decoder works out the capture's start by `rule` when block 0 is lost.
    pub const fn with_start(width: Width, rule: StartRule) -> Self {
        Self {
            decoder: Decoder::with_start(width, rule),
            about: None,
            skipped: 0,
            in_a_row: 0,
            stretches: 0,
            in_stretch: false,
        }
    }

    /// Whether blocks of changes are taken: [`Decoder::reading_changes`].
    #[must_use]
    pub fn reading_changes(mut self, reads: bool) -> Self {
        self.decoder = self.decoder.reading_changes(reads);
        self
    }

    /// Blocks about the capture are read, those of the start with this nonce: for a start that asked for
    /// them (`settings::Keep`). One that says that the trigger fired, or that the capture was stopped,
    /// also tells the decoder which block comes first ([`Decoder::begins_at`]). One of another start is
    /// refused. Without this each of them is refused, as by every reader from before.
    #[must_use]
    pub fn reading_about(mut self, nonce: u16) -> Self {
        self.about = Some(nonce);
        self
    }

    /// The width of the samples it reads.
    pub const fn width(&self) -> Width {
        self.decoder.width
    }

    /// The decoder behind it, for the numbers it keeps.
    pub const fn decoder(&self) -> &Decoder {
        &self.decoder
    }

    /// Takes the next frame and hands what it holds to `out`. Fails once too much of the stream
    /// was unreadable; the caller stops there.
    pub fn frame<F: FnMut(Item) + ?Sized>(&mut self, frame: &Frame, out: &mut F) -> Result<(), ReadError> {
        self.sequence(frame, None, None, out)
    }

    /// [`Sequencer::frame`], but the samples of a busy block are appended to `words` as whole words
    /// (the first sample in the lowest bits, as a plain block holds them) and no run is made of them:
    /// a plain block, and a block of changes in which at least a quarter of the words change. Such a
    /// signal is a run for nearly every sample, which costs more than the samples do. Nothing is
    /// appended for a block that is refused.
    pub fn frame_words<F: FnMut(Item) + ?Sized>(
        &mut self,
        frame: &Frame,
        words: &mut Vec<u32>,
        out: &mut F,
    ) -> Result<(), ReadError> {
        self.sequence(frame, None, Some(words), out)
    }

    /// [`Sequencer::frame_words`] for a block of changes that `ahead` has read already, which
    /// must be this frame's block, read with this sequencer's width. Nothing of it is read again.
    pub fn frame_ahead<F: FnMut(Item) + ?Sized>(
        &mut self,
        frame: &Frame,
        ahead: Option<&Ahead>,
        words: &mut Vec<u32>,
        out: &mut F,
    ) -> Result<(), ReadError> {
        self.sequence(frame, ahead, Some(words), out)
    }

    fn sequence<F: FnMut(Item) + ?Sized>(
        &mut self,
        frame: &Frame,
        ahead: Option<&Ahead>,
        words: Option<&mut Vec<u32>>,
        out: &mut F,
    ) -> Result<(), ReadError> {
        match frame {
            Frame::Block(block) => {
                if self.skipped > 0 {
                    out(Item::Skipped { bytes: self.skipped });
                    self.skipped = 0;
                }
                if let Some(nonce) = self.about.filter(|_| is_about(block)) {
                    return self.about(block, nonce, out);
                }
                match self.decoder.take_into(block, ahead, words, &mut |run| out(Item::Run(run))) {
                    Ok(taken) => {
                        self.in_a_row = 0;
                        self.in_stretch = false;
                        out(Item::Block(taken));
                    }
                    Err(error) => {
                        self.unread(BLOCK_BYTES as u64)?;
                        out(Item::Refused(error));
                    }
                }
                Ok(())
            }
            Frame::Garbage { bytes } => {
                self.skipped += bytes;
                self.unread(*bytes)
            }
            Frame::Tail { bytes } => {
                self.skipped += bytes;
                Ok(())
            }
        }
    }

    fn about<F: FnMut(Item) + ?Sized>(
        &mut self,
        block: &super::Block,
        nonce: u16,
        out: &mut F,
    ) -> Result<(), ReadError> {
        let read = About::read(block).and_then(|about| {
            let found = about.nonce;
            if found == nonce { Ok(about) } else { Err(PackedError::OtherStart { expected: nonce, found }) }
        });
        match read {
            Ok(about) => {
                if about.hold != Hold::Waiting {
                    self.decoder.begins_at(about.first_block);
                }
                self.in_a_row = 0;
                self.in_stretch = false;
                out(Item::About(about));
            }
            Err(error) => {
                self.unread(BLOCK_BYTES as u64)?;
                out(Item::Refused(error));
            }
        }
        Ok(())
    }

    /// Says what was passed over and not yet said, when the stream ends.
    pub fn finish<F: FnMut(Item) + ?Sized>(&mut self, out: &mut F) {
        if self.skipped > 0 {
            out(Item::Skipped { bytes: self.skipped });
            self.skipped = 0;
        }
    }

    fn unread(&mut self, bytes: u64) -> Result<(), ReadError> {
        if !self.in_stretch {
            self.in_stretch = true;
            self.stretches += 1;
            if self.stretches > MOST_STRETCHES {
                return Err(ReadError::TooManyStretches { stretches: self.stretches });
            }
        }
        self.in_a_row += bytes;
        if self.in_a_row > MOST_UNREAD_IN_A_ROW {
            return Err(ReadError::NoBlockFor { bytes: self.in_a_row });
        }
        Ok(())
    }
}

/// The decoder with the bytes of the stream in front of it: a [`Framer`] and a [`Sequencer`] on
/// one thread.
pub struct Reader {
    framer: Framer,
    sequencer: Sequencer,
    failed: Option<ReadError>,
}

impl Reader {
    pub const fn new(width: Width) -> Self {
        Self::with_start(width, StartRule::FromZero)
    }

    /// A reader whose decoder works out the capture's start by `rule` when block 0 is lost.
    pub const fn with_start(width: Width, rule: StartRule) -> Self {
        Self { framer: Framer::new(), sequencer: Sequencer::with_start(width, rule), failed: None }
    }

    /// Whether blocks of changes are taken: [`Decoder::reading_changes`].
    #[must_use]
    pub fn reading_changes(mut self, reads: bool) -> Self {
        self.sequencer = self.sequencer.reading_changes(reads);
        self
    }

    /// Blocks about the capture are read: [`Sequencer::reading_about`].
    #[must_use]
    pub fn reading_about(mut self, nonce: u16) -> Self {
        self.sequencer = self.sequencer.reading_about(nonce);
        self
    }

    /// The decoder behind it, for the numbers it keeps.
    pub const fn decoder(&self) -> &Decoder {
        self.sequencer.decoder()
    }

    /// Bytes held back: the start of a block that has not come whole.
    pub const fn held(&self) -> usize {
        self.framer.held()
    }

    /// Takes the next bytes of the stream, in pieces of any length, and hands what they hold to
    /// `out` in order. A piece that ends inside a block is carried to the next. Fails once too
    /// much of the stream was unreadable, and then for good.
    pub fn push<F: FnMut(Item) + ?Sized>(&mut self, rest: &[u8], out: &mut F) -> Result<(), ReadError> {
        if let Some(error) = self.failed {
            return Err(error);
        }
        let mut result = Ok(());
        let sequencer = &mut self.sequencer;
        self.framer.push(rest, &mut |frame| {
            if result.is_ok() {
                result = sequencer.frame(&frame, out);
            }
        });
        self.failed = result.err();
        result
    }

    /// Says what is left when the stream ends: bytes held back that never became a block.
    pub fn finish<F: FnMut(Item) + ?Sized>(&mut self, out: &mut F) {
        let sequencer = &mut self.sequencer;
        self.framer.finish(&mut |frame| {
            let _ = sequencer.frame(&frame, out);
        });
        self.sequencer.finish(out);
    }
}

/// The block that begins here, if its mark, version and checksum all agree: a place that only
/// looks like one needs the 24 bits and 32 bits to match by chance.
fn whole_block(window: &[u8; BLOCK_BYTES], checksum: Checksum) -> Option<super::Block> {
    if next_mark(window, 0) != Some(0) {
        return None;
    }
    let (content, sum) = window.split_last_chunk::<4>()?;
    (u32::from_le_bytes(*sum) == checksum(content)).then(|| block_from_bytes(window))
}

/// [`super::crc32`] of whole words as bytes.
fn crc32_of_bytes(bytes: &[u8]) -> u32 {
    crc32_of(bytes.as_chunks::<4>().0.iter().map(|word| u32::from_le_bytes(*word)))
}

/// The first place from `from` on where a block's mark and version are (they are bytes 1 to 3 of
/// its first word; byte 0 holds the flags).
fn next_mark(bytes: &[u8], from: usize) -> Option<usize> {
    let [_, version, low, high] = ((MAGIC << 16) | (VERSION << 8)).to_le_bytes();
    (from..bytes.len().saturating_sub(3)).find(|&at| bytes[at + 1..at + 4] == [version, low, high])
}
