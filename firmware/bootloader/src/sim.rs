//! The board's two flash memories on the computer, for the tests: erased bytes are `0xFF`,
//! programming only clears bits, and a sector erase sets 4 KiB back to `0xFF`. Everything done
//! to them is logged, and the power can be cut in the middle of any erase or program.

use crate::layout::{FLASH_END, FPGA_FLASH, PAGE_BYTES, SECTOR_BYTES};
use crate::{FlashError, Hardware, Memory, ResetCause};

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
    fpga: Vec<u8>,
    /// What was done to the code flash.
    pub log: Vec<Op>,
    /// What was done to the FPGA flash.
    pub fpga_log: Vec<Op>,
    pub cause: ResetCause,
    /// The byte that survives a reset.
    pub keep: u8,
    pub watchdog: bool,
    pub resets: usize,
    pub fail_reads: bool,
    pub fail_writes: bool,
    /// The FPGA flash sleeps, as a load of a design over USB leaves it: it reads as all ones
    /// and seems busy for ever after an erase or a program, which it does not do.
    pub fpga_asleep: bool,
    /// A byte address of the code flash whose lowest bit programs to 0 whatever is written.
    pub stuck_bit: Option<u32>,
    /// How many erases and programs still complete. The one after that is cut off half way,
    /// and from then on the device is dead until [`Sim::restore_power`].
    pub power: Option<usize>,
    pub dead: bool,
}

impl Default for Sim {
    fn default() -> Self {
        Self::new()
    }
}

impl Sim {
    pub fn new() -> Self {
        Self {
            flash: vec![0xFF; usize::try_from(FLASH_END).unwrap()],
            fpga: vec![0xFF; usize::try_from(FPGA_FLASH.end).unwrap()],
            log: Vec::new(),
            fpga_log: Vec::new(),
            cause: ResetCause::PowerOn,
            keep: 0,
            watchdog: false,
            resets: 0,
            fail_reads: false,
            fail_writes: false,
            fpga_asleep: false,
            stuck_bit: None,
            power: None,
            dead: false,
        }
    }

    fn range(memory: &[u8], address: u32, bytes: usize) -> std::ops::Range<usize> {
        let start = usize::try_from(address).unwrap();
        assert!(start + bytes <= memory.len(), "{address:#x} + {bytes:#x} is outside the memory");
        start..start + bytes
    }

    /// Puts bytes into the code flash as a programmer would, without logging.
    pub fn put(&mut self, address: u32, bytes: &[u8]) {
        let range = Self::range(&self.flash, address, bytes.len());
        self.flash[range].copy_from_slice(bytes);
    }

    /// The same for the FPGA flash.
    pub fn put_fpga(&mut self, address: u32, bytes: &[u8]) {
        let range = Self::range(&self.fpga, address, bytes.len());
        self.fpga[range].copy_from_slice(bytes);
    }

    pub fn bytes(&self, address: u32, bytes: usize) -> &[u8] {
        &self.flash[Self::range(&self.flash, address, bytes)]
    }

    pub fn fpga_bytes(&self, address: u32, bytes: usize) -> &[u8] {
        &self.fpga[Self::range(&self.fpga, address, bytes)]
    }

    pub fn erased(&self) -> Vec<u32> {
        let erase = |op: &Op| if let Op::Erase(address) = *op { Some(address) } else { None };
        self.log.iter().filter_map(erase).collect()
    }

    pub fn writes(&self) -> Vec<(u32, u32)> {
        let write = |op: &Op| if let Op::Write(address, bytes) = *op { Some((address, bytes)) } else { None };
        self.log.iter().filter_map(write).collect()
    }

    /// The analyser is plugged in again.
    pub fn restore_power(&mut self) {
        self.power = None;
        self.dead = false;
        self.fpga_asleep = false;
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

    fn asleep(&self, memory: Memory) -> bool {
        self.fpga_asleep && memory == Memory::Fpga
    }

    fn memory(&mut self, memory: Memory) -> (&mut Vec<u8>, &mut Vec<Op>) {
        match memory {
            Memory::Code => (&mut self.flash, &mut self.log),
            Memory::Fpga => (&mut self.fpga, &mut self.fpga_log),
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
    fn read(&mut self, memory: Memory, address: u32, bytes: &mut [u8]) -> Result<(), FlashError> {
        whole_words(address, bytes.len());
        let failing = self.fail_reads || self.dead;
        let asleep = self.asleep(memory);
        let (flash, log) = self.memory(memory);
        log.push(Op::Read(address, byte_count(bytes.len())));
        if failing {
            return Err(FlashError);
        }
        bytes.copy_from_slice(&flash[Self::range(flash, address, bytes.len())]);
        if asleep {
            bytes.fill(0xFF);
        }
        Ok(())
    }

    fn erase_sector(&mut self, memory: Memory, address: u32) -> Result<(), FlashError> {
        let start = address & !(SECTOR_BYTES - 1);
        self.memory(memory).1.push(Op::Erase(start));
        if self.asleep(memory) {
            return Err(FlashError);
        }
        let whole = self.powered()?;
        // An erase that is cut off has cleared part of the sector and left the rest.
        let bytes = usize::try_from(SECTOR_BYTES).unwrap() / if whole { 1 } else { 2 };
        let flash = self.memory(memory).0;
        let range = Self::range(flash, start, bytes);
        flash[range].fill(0xFF);
        if whole { Ok(()) } else { Err(FlashError) }
    }

    fn program(&mut self, memory: Memory, address: u32, bytes: &[u8]) -> Result<(), FlashError> {
        whole_words(address, bytes.len());
        assert!(
            address % PAGE_BYTES + byte_count(bytes.len()) <= PAGE_BYTES,
            "a program stays inside one page: {address:#x} + {}",
            bytes.len()
        );
        self.memory(memory).1.push(Op::Write(address, byte_count(bytes.len())));
        if self.asleep(memory) {
            return Err(FlashError);
        }
        let whole = self.powered()?;
        // A program that is cut off has written the first bytes and not the rest.
        let done = if whole { bytes.len() } else { bytes.len() / 2 + 2 };
        let stuck = self.stuck_bit.filter(|_| memory == Memory::Code);
        let flash = self.memory(memory).0;
        let range = Self::range(flash, address, bytes.len());
        for (cell, byte) in flash[range].iter_mut().zip(bytes).take(done) {
            *cell &= byte;
        }
        if let Some(stuck) = stuck
            && stuck >= address
            && stuck < address + byte_count(bytes.len())
        {
            flash[usize::try_from(stuck).unwrap()] &= 0xFE;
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
