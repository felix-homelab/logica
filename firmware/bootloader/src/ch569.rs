//! The CH569 registers the bootloader uses, and the clock, the reset and the code flash built
//! on them.
//!
//! Addresses and bits are from the Apache-2.0 register header of the HydraUSB3 support package
//! (`wch-ch56x-bsp`, `drv/CH56xSFR.h`) and the datasheet; the order of the steps for the clock,
//! the reset and the flash is what the open firmware project's MIT source does on this board
//! (`PROVENANCE.md`). The code is written new.

use core::ptr::{read_volatile, write_volatile};

use logica_dla_bootloader::layout::SECTOR_BYTES;
use logica_dla_bootloader::{FlashError, Hardware, ResetCause};

/// A register of the chip, by address.
#[derive(Clone, Copy)]
pub struct Reg<T>(*mut T);

impl<T: Copy> Reg<T> {
    pub const fn at(address: usize) -> Self {
        Self(address as *mut T)
    }

    #[inline(always)]
    pub fn read(self) -> T {
        // SAFETY: every `Reg` in this program is the address of a register of the CH569.
        unsafe { read_volatile(self.0) }
    }

    #[inline(always)]
    pub fn write(self, value: T) {
        // SAFETY: as above.
        unsafe { write_volatile(self.0, value) }
    }
}

const SAFE_ACCESS_SIG: Reg<u8> = Reg::at(0x4000_1000);
const WDOG_COUNT: Reg<u8> = Reg::at(0x4000_1003);
const GLOB_ROM_CFG: Reg<u8> = Reg::at(0x4000_1004);
const GLOB_RESET_KEEP: Reg<u8> = Reg::at(0x4000_1007);
const RST_BOOT_STAT: Reg<u8> = Reg::at(0x4000_1005);
const RST_WDOG_CTRL: Reg<u8> = Reg::at(0x4000_1006);
const CLK_PLL_DIV: Reg<u8> = Reg::at(0x4000_1008);
const CLK_CFG_CTRL: Reg<u8> = Reg::at(0x4000_100A);
const SPI_ROM_DATA32: Reg<u32> = Reg::at(0x4000_1014);
const SPI_ROM_DATA: Reg<u8> = Reg::at(0x4000_1018);
const SPI_ROM_CR: Reg<u8> = Reg::at(0x4000_101A);

/// Opens the protected registers for the next few clock cycles.
#[inline(always)]
fn safe_access() {
    SAFE_ACCESS_SIG.write(0x57);
    SAFE_ACCESS_SIG.write(0xA8);
}

/// 120 MHz: the 480 MHz PLL divided by 4.
pub fn clock_120mhz() {
    safe_access();
    CLK_PLL_DIV.write(0x40 | 4);
    CLK_CFG_CTRL.write(0x80 | 0x02); // clock from the PLL
    SAFE_ACCESS_SIG.write(0);
}

const ROM_CODE_OFFSET: u8 = 0x10;
const ROM_WRITE_ENABLE: u8 = 0x80 | 0x08 | 0x04; // the fixed bit, code and data area writable
const ROM_WRITE_KEEP: u8 = 0x73;
const ROM_FIXED: u8 = 0x80;

// The flash behind the SPI-ROM registers takes the usual serial flash commands.
const PAGE_PROGRAM: u8 = 0x02;
const READ_STATUS: u8 = 0x05;
const WRITE_ENABLE: u8 = 0x06;
const FAST_READ: u8 = 0x0B;
const SECTOR_ERASE: u8 = 0x20;
const STATUS_BUSY: u8 = 0x01;

const CR_SELECTED: u8 = 0x07;
const CR_SHIFT: u8 = 0x10;
const CR_BUSY: u8 = 0x80;
/// The code flash lies this far into the chip's flash.
const PHYSICAL_OFFSET: u32 = 0x8000;
const PAGE_MASK: u32 = 0xFF;
const BUSY_POLLS: u32 = 0x28_0000;

fn wait_idle() {
    while SPI_ROM_CR.read() & CR_BUSY != 0 {}
}

fn begin(command: u8) {
    SPI_ROM_CR.write(0);
    SPI_ROM_CR.write(CR_SELECTED);
    SPI_ROM_DATA.write(command);
}

fn end() {
    wait_idle();
    SPI_ROM_CR.write(0);
}

fn send(value: u8) {
    wait_idle();
    SPI_ROM_DATA.write(value);
}

fn receive() -> u8 {
    wait_idle();
    SPI_ROM_DATA.read()
}

fn begin_at(command: u8, address: u32) {
    begin(command);
    let [low, middle, high, _] = (address + PHYSICAL_OFFSET).to_le_bytes();
    send(high);
    send(middle);
    send(low);
}

fn begin_write_at(command: u8, address: u32) {
    begin(WRITE_ENABLE);
    end();
    begin_at(command, address);
}

/// Ends the command and waits until the flash has finished erasing or programming.
fn finish_write() -> Result<(), FlashError> {
    end();
    for _ in 0..BUSY_POLLS {
        begin(READ_STATUS);
        receive();
        let status = receive();
        end();
        if status & STATUS_BUSY == 0 {
            return Ok(());
        }
    }
    Err(FlashError)
}

fn set_rom_config(value: u8) {
    safe_access();
    GLOB_ROM_CFG.write(value);
}

/// Runs a flash operation with writing allowed, and forbids it again afterwards.
fn writing(operation: impl FnOnce() -> Result<(), FlashError>) -> Result<(), FlashError> {
    reachable()?;
    set_rom_config(GLOB_ROM_CFG.read() | ROM_WRITE_ENABLE);
    let result = operation();
    set_rom_config((GLOB_ROM_CFG.read() & ROM_WRITE_KEEP) | ROM_FIXED);
    result
}

/// The flash cannot be reached through these registers while the chip is in code offset mode.
fn reachable() -> Result<(), FlashError> {
    if GLOB_ROM_CFG.read() & ROM_CODE_OFFSET == 0 { Ok(()) } else { Err(FlashError) }
}

/// The chip, as the bootloader's logic sees it.
pub struct Chip;

impl Hardware for Chip {
    fn flash_read(&mut self, address: u32, bytes: &mut [u8]) -> Result<(), FlashError> {
        reachable()?;
        begin_at(FAST_READ, address);
        receive();
        receive();
        for word in bytes.as_chunks_mut::<4>().0 {
            for _ in 0..4 {
                receive();
            }
            *word = SPI_ROM_DATA32.read().to_le_bytes();
        }
        end();
        Ok(())
    }

    fn flash_erase_sector(&mut self, address: u32) -> Result<(), FlashError> {
        writing(|| {
            begin_write_at(SECTOR_ERASE, address & !(SECTOR_BYTES - 1));
            finish_write()
        })
    }

    fn flash_write(&mut self, address: u32, bytes: &[u8]) -> Result<(), FlashError> {
        writing(|| {
            let mut target = address & !3;
            let mut words = bytes.as_chunks::<4>().0.iter();
            let mut next = words.next();
            // One program command per 256-byte page.
            while next.is_some() {
                begin_write_at(PAGE_PROGRAM, target);
                while let Some(&word) = next {
                    SPI_ROM_DATA32.write(u32::from_le_bytes(word));
                    let shift = SPI_ROM_CR.read() | CR_SHIFT;
                    for _ in 0..4 {
                        wait_idle();
                        SPI_ROM_CR.write(shift);
                    }
                    target += 4;
                    next = words.next();
                    if target & PAGE_MASK == 0 {
                        break;
                    }
                }
                finish_write()?;
            }
            Ok(())
        })
    }

    fn reset_cause(&mut self) -> ResetCause {
        match RST_BOOT_STAT.read() & 0x03 {
            0 => ResetCause::Software,
            1 => ResetCause::PowerOn,
            2 => ResetCause::Watchdog,
            _ => ResetCause::ResetPin,
        }
    }

    fn reset_keep(&mut self) -> u8 {
        GLOB_RESET_KEEP.read()
    }

    fn set_reset_keep(&mut self, value: u8) {
        GLOB_RESET_KEEP.write(value);
    }

    fn start_watchdog(&mut self) {
        WDOG_COUNT.write(0);
        safe_access();
        RST_WDOG_CTRL.write(0x40 | 0x02); // the fixed bit and "reset when the watchdog runs out"
        SAFE_ACCESS_SIG.write(0);
    }

    fn reset(&mut self) {
        let control = RST_WDOG_CTRL.read() | 0x40 | 0x01; // the fixed bit and "software reset"
        safe_access();
        RST_WDOG_CTRL.write(control);
        loop {
            core::hint::spin_loop();
        }
    }
}
