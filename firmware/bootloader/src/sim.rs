//! A CH569 code flash on the computer, for the tests: erased bytes are `0xFF`, programming only
//! clears bits, and a sector erase sets 4 KiB back to `0xFF`. Everything done to it is logged,
//! and the power can be cut in the middle of any erase or program.

use crate::layout::{FLASH_END, SECTOR_BYTES};
use crate::{FlashError, Hardware, ResetCause};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Op {
    /// Address and length in bytes.
    Read(u32, u32),
    /// The start of the erased sector.
    Erase(u32),
    /// Address and length in bytes.
    Write(u32, u32),
}

#[derive(Clone)]
pub struct Sim {
    flash: Vec<u8>,
    pub log: Vec<Op>,
    pub cause: ResetCause,
    /// The byte that survives a reset.
    pub keep: u8,
    pub watchdog: bool,
    pub resets: usize,
    pub fail_reads: bool,
    pub fail_writes: bool,
    /// A byte address whose lowest bit programs to 0 whatever is written.
    pub stuck_bit: Option<u32>,
    /// How many erases and programs still complete. The one after that is cut off half way,
    /// and from then on the device is dead until [`Sim::restore_power`].
    pub power: Option<usize>,
    pub dead: bool,
}

impl Sim {
    pub fn new() -> Self {
        Self {
            flash: vec![0xFF; usize::try_from(FLASH_END).unwrap()],
            log: Vec::new(),
            cause: ResetCause::PowerOn,
            keep: 0,
            watchdog: false,
            resets: 0,
            fail_reads: false,
            fail_writes: false,
            stuck_bit: None,
            power: None,
            dead: false,
        }
    }

    fn range(&self, address: u32, bytes: usize) -> std::ops::Range<usize> {
        let start = usize::try_from(address).unwrap();
        assert!(start + bytes <= self.flash.len(), "{address:#x} + {bytes:#x} is outside the code flash");
        start..start + bytes
    }

    /// Puts bytes into the flash as a programmer would, without logging.
    pub fn put(&mut self, address: u32, bytes: &[u8]) {
        let range = self.range(address, bytes.len());
        self.flash[range].copy_from_slice(bytes);
    }

    pub fn bytes(&self, address: u32, bytes: usize) -> &[u8] {
        &self.flash[self.range(address, bytes)]
    }

    pub fn erased(&self) -> Vec<u32> {
        self.log
            .iter()
            .filter_map(|op| if let Op::Erase(address) = *op { Some(address) } else { None })
            .collect()
    }

    pub fn writes(&self) -> Vec<(u32, u32)> {
        let write = |op: &Op| if let Op::Write(address, bytes) = *op { Some((address, bytes)) } else { None };
        self.log.iter().filter_map(write).collect()
    }

    /// The analyser is plugged in again.
    pub fn restore_power(&mut self) {
        self.power = None;
        self.dead = false;
        self.cause = ResetCause::PowerOn;
        self.keep = 0;
    }

    /// Counts one erase or program. `Ok(true)` means it completes, `Ok(false)` that the power
    /// goes in the middle of it.
    fn powered(&mut self) -> Result<bool, FlashError> {
        if self.dead || self.fail_writes {
            return Err(FlashError);
        }
        match &mut self.power {
            Some(0) => {
                self.dead = true;
                Ok(false)
            }
            Some(left) => {
                *left -= 1;
                Ok(true)
            }
            None => Ok(true),
        }
    }
}

fn byte_count(bytes: usize) -> u32 {
    u32::try_from(bytes).unwrap()
}

fn whole_words(address: u32, bytes: usize) {
    assert!(
        address.is_multiple_of(4) && bytes.is_multiple_of(4),
        "the flash is read and written in whole words"
    );
}

impl Hardware for Sim {
    fn flash_read(&mut self, address: u32, bytes: &mut [u8]) -> Result<(), FlashError> {
        whole_words(address, bytes.len());
        self.log.push(Op::Read(address, byte_count(bytes.len())));
        if self.fail_reads || self.dead {
            return Err(FlashError);
        }
        bytes.copy_from_slice(&self.flash[self.range(address, bytes.len())]);
        Ok(())
    }

    fn flash_erase_sector(&mut self, address: u32) -> Result<(), FlashError> {
        let start = address & !(SECTOR_BYTES - 1);
        self.log.push(Op::Erase(start));
        let whole = self.powered()?;
        // An erase that is cut off has cleared part of the sector and left the rest.
        let bytes = usize::try_from(SECTOR_BYTES).unwrap() / if whole { 1 } else { 2 };
        let range = self.range(start, bytes);
        self.flash[range].fill(0xFF);
        if whole { Ok(()) } else { Err(FlashError) }
    }

    fn flash_write(&mut self, address: u32, bytes: &[u8]) -> Result<(), FlashError> {
        whole_words(address, bytes.len());
        self.log.push(Op::Write(address, byte_count(bytes.len())));
        let whole = self.powered()?;
        // A program that is cut off has written the first bytes and not the rest.
        let done = if whole { bytes.len() } else { bytes.len() / 2 + 2 };
        let range = self.range(address, bytes.len());
        for (cell, byte) in self.flash[range].iter_mut().zip(bytes).take(done) {
            *cell &= byte;
        }
        if let Some(stuck) = self.stuck_bit
            && stuck >= address
            && stuck < address + byte_count(bytes.len())
        {
            self.flash[usize::try_from(stuck).unwrap()] &= 0xFE;
        }
        if whole { Ok(()) } else { Err(FlashError) }
    }

    fn reset_cause(&mut self) -> ResetCause {
        self.cause
    }

    fn reset_keep(&mut self) -> u8 {
        self.keep
    }

    fn set_reset_keep(&mut self, value: u8) {
        self.keep = value;
    }

    fn start_watchdog(&mut self) {
        self.watchdog = true;
    }

    fn reset(&mut self) {
        self.resets += 1;
    }
}
