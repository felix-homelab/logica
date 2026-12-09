//! A CH569 code flash on the computer, for the tests: erased bytes are `0xFF`, programming only
//! clears bits, and a sector erase sets 4 KiB back to `0xFF`. Everything done to it is logged.

use crate::layout::SECTOR_BYTES;
use crate::{FlashError, Hardware, ResetCause};

const FLASH_BYTES: usize = 0x70000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Op {
    /// Address and length in bytes.
    Read(u32, u32),
    /// The start of the erased sector.
    Erase(u32),
    /// Address and length in bytes.
    Write(u32, u32),
}

pub struct Sim {
    flash: Vec<u8>,
    pub log: Vec<Op>,
    pub cause: ResetCause,
    pub resets: usize,
    pub fail_reads: bool,
    pub fail_writes: bool,
    /// A byte address whose lowest bit programs to 0 whatever is written.
    pub stuck_bit: Option<u32>,
}

impl Sim {
    pub fn new() -> Self {
        Self {
            flash: vec![0xFF; FLASH_BYTES],
            log: Vec::new(),
            cause: ResetCause::PowerOn,
            resets: 0,
            fail_reads: false,
            fail_writes: false,
            stuck_bit: None,
        }
    }

    fn range(address: u32, bytes: usize) -> std::ops::Range<usize> {
        let start = usize::try_from(address).unwrap();
        assert!(start + bytes <= FLASH_BYTES, "{address:#x} + {bytes:#x} is outside the code flash");
        start..start + bytes
    }

    /// Puts bytes into the flash as a programmer would, without logging.
    pub fn put(&mut self, address: u32, bytes: &[u8]) {
        self.flash[Self::range(address, bytes.len())].copy_from_slice(bytes);
    }

    pub fn bytes(&self, address: u32, bytes: usize) -> &[u8] {
        &self.flash[Self::range(address, bytes)]
    }

    pub fn erased(&self) -> Vec<u32> {
        self.log
            .iter()
            .filter_map(|op| if let Op::Erase(address) = *op { Some(address) } else { None })
            .collect()
    }

    pub fn writes(&self) -> Vec<(u32, u32)> {
        self.log
            .iter()
            .filter_map(|op| if let Op::Write(address, bytes) = *op { Some((address, bytes)) } else { None })
            .collect()
    }
}

fn byte_count(words: usize) -> u32 {
    u32::try_from(words * 4).unwrap()
}

impl Hardware for Sim {
    fn flash_read(&mut self, address: u32, words: &mut [u32]) -> Result<(), FlashError> {
        self.log.push(Op::Read(address, byte_count(words.len())));
        if self.fail_reads {
            return Err(FlashError);
        }
        let bytes = &self.flash[Self::range(address, words.len() * 4)];
        for (word, bytes) in words.iter_mut().zip(bytes.as_chunks::<4>().0) {
            *word = u32::from_le_bytes(*bytes);
        }
        Ok(())
    }

    fn flash_erase_sector(&mut self, address: u32) -> Result<(), FlashError> {
        let start = address & !(SECTOR_BYTES - 1);
        self.log.push(Op::Erase(start));
        if self.fail_writes {
            return Err(FlashError);
        }
        self.flash[Self::range(start, usize::try_from(SECTOR_BYTES).unwrap())].fill(0xFF);
        Ok(())
    }

    fn flash_write(&mut self, address: u32, words: &[u32]) -> Result<(), FlashError> {
        assert_eq!(address % 4, 0, "the flash is written in whole words");
        self.log.push(Op::Write(address, byte_count(words.len())));
        if self.fail_writes {
            return Err(FlashError);
        }
        let range = Self::range(address, words.len() * 4);
        for (cell, byte) in self.flash[range].iter_mut().zip(words.iter().flat_map(|word| word.to_le_bytes()))
        {
            *cell &= byte;
        }
        if let Some(stuck) = self.stuck_bit
            && stuck >= address
            && stuck < address + byte_count(words.len())
        {
            self.flash[usize::try_from(stuck).unwrap()] &= 0xFE;
        }
        Ok(())
    }

    fn reset_cause(&mut self) -> ResetCause {
        self.cause
    }

    fn reset(&mut self) {
        self.resets += 1;
    }
}
