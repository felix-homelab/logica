//! Reading the stream from bytes, wherever the pieces were cut. [`Reader`] joins what is left of
//! one piece to the next, and when a block cannot be read it looks forward for the next place
//! where a block's mark, version and checksum agree, instead of ending the capture. Uses `core`
//! only. What it does and why is in `devices/fnirsi-dla/docs/packed-stream.md`.

use core::fmt;

use super::{
    BLOCK_BYTES, CRC, Decoder, MAGIC, PackedError, Run, StartRule, Taken, VERSION, Width, block_from_bytes,
    crc32,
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

/// The decoder with the bytes of the stream in front of it.
pub struct Reader {
    decoder: Decoder,
    /// The start of a block that did not come whole yet: what is left of the pieces before.
    held: [u8; BLOCK_BYTES],
    len: usize,
    /// Bytes passed over and not yet said so.
    skipped: u64,
    in_a_row: u64,
    stretches: u32,
    in_stretch: bool,
    failed: Option<ReadError>,
}

impl Reader {
    pub const fn new(width: Width) -> Self {
        Self::with_start(width, StartRule::FromZero)
    }

    /// A reader whose decoder works out the capture's start by `rule` when block 0 is lost.
    pub const fn with_start(width: Width, rule: StartRule) -> Self {
        Self {
            decoder: Decoder::with_start(width, rule),
            held: [0; BLOCK_BYTES],
            len: 0,
            skipped: 0,
            in_a_row: 0,
            stretches: 0,
            in_stretch: false,
            failed: None,
        }
    }

    /// The decoder behind it, for the numbers it keeps.
    pub const fn decoder(&self) -> &Decoder {
        &self.decoder
    }

    /// Bytes held back: the start of a block that has not come whole.
    pub const fn held(&self) -> usize {
        self.len
    }

    /// Takes the next bytes of the stream, in pieces of any length, and hands what they hold to
    /// `out` in order. A piece that ends inside a block is carried to the next. Fails once too
    /// much of the stream was unreadable, and then for good.
    pub fn push<F: FnMut(Item) + ?Sized>(&mut self, mut rest: &[u8], out: &mut F) -> Result<(), ReadError> {
        if let Some(error) = self.failed {
            return Err(error);
        }
        let result = loop {
            if self.len == 0 {
                let Some((window, _)) = rest.split_first_chunk::<BLOCK_BYTES>() else {
                    self.held[..rest.len()].copy_from_slice(rest);
                    self.len = rest.len();
                    break Ok(());
                };
                match self.examine(window, out) {
                    Ok(used) => rest = &rest[used..],
                    Err(error) => break Err(error),
                }
            } else {
                let take = (BLOCK_BYTES - self.len).min(rest.len());
                self.held[self.len..self.len + take].copy_from_slice(&rest[..take]);
                self.len += take;
                rest = &rest[take..];
                if self.len < BLOCK_BYTES {
                    break Ok(());
                }
                let window = self.held;
                match self.examine(&window, out) {
                    Ok(used) => {
                        self.held.copy_within(used.., 0);
                        self.len = BLOCK_BYTES - used;
                    }
                    Err(error) => break Err(error),
                }
            }
        };
        self.failed = result.err();
        result
    }

    /// Says what is left when the stream ends: bytes held back that never became a block.
    pub fn finish<F: FnMut(Item) + ?Sized>(&mut self, out: &mut F) {
        self.skipped += self.len as u64;
        self.len = 0;
        if self.skipped > 0 {
            out(Item::Skipped { bytes: self.skipped });
            self.skipped = 0;
        }
    }

    /// Looks at the bytes in front: a block (taken or refused, 1,024 bytes used) or not one (some
    /// of the bytes passed over). Returns how many bytes it used.
    fn examine<F: FnMut(Item) + ?Sized>(
        &mut self,
        window: &[u8; BLOCK_BYTES],
        out: &mut F,
    ) -> Result<usize, ReadError> {
        if let Some(block) = whole_block(window) {
            if self.skipped > 0 {
                out(Item::Skipped { bytes: self.skipped });
                self.skipped = 0;
            }
            match self.decoder.take_checked(&block, &mut |run| out(Item::Run(run))) {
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
            return Ok(BLOCK_BYTES);
        }
        // Not a block here: pass on to the next place that could begin one. A place needs four
        // bytes to be told, so the last three are kept for the next look.
        let used = next_mark(window, 1).unwrap_or(BLOCK_BYTES - 3);
        self.skipped += used as u64;
        self.unread(used as u64)?;
        Ok(used)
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

/// The block that begins here, if its mark, version and checksum all agree: a place that only
/// looks like one needs the 24 bits and 32 bits to match by chance.
fn whole_block(window: &[u8; BLOCK_BYTES]) -> Option<super::Block> {
    if next_mark(window, 0) != Some(0) {
        return None;
    }
    let block = block_from_bytes(window);
    (block[CRC] == crc32(&block[..CRC])).then_some(block)
}

/// The first place from `from` on where a block's mark and version are (they are bytes 1 to 3 of
/// its first word; byte 0 holds the flags).
fn next_mark(bytes: &[u8], from: usize) -> Option<usize> {
    let [_, version, low, high] = ((MAGIC << 16) | (VERSION << 8)).to_le_bytes();
    (from..bytes.len().saturating_sub(3)).find(|&at| bytes[at + 1..at + 4] == [version, low, high])
}
