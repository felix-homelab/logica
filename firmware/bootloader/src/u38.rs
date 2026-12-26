//! U38, the SPI flash that holds the FPGA image, on the CH569's SPI0 block: chip select on
//! PA12, clock on PA13, data out on PA14.
//!
//! The pins, the SPI0 registers and their values, and the poll limits are what the open
//! firmware project's MIT source uses on this board (`PROVENANCE.md`); the flash commands are
//! the usual ones of a serial flash. The code is written new. Reading has run on a DLA-32 Plus (the
//! CRC-32 of the FPGA image it read matched the file); so have erasing and
//! programming a whole image. With 0.1.0 the flash missed both, see `release`.

use logica_dla_bootloader::FlashError;

use crate::ch569::Reg;

const PA_DIR: Reg<u32> = Reg::at(0x4000_1040);
const PA_OUT: Reg<u32> = Reg::at(0x4000_1048);
const PA_CLR: Reg<u32> = Reg::at(0x4000_104C);
const SPI0_CTRL_MOD: Reg<u8> = Reg::at(0x4000_4000);
const SPI0_CTRL_CFG: Reg<u8> = Reg::at(0x4000_4001);
const SPI0_CLOCK_DIV: Reg<u8> = Reg::at(0x4000_4003);
const SPI0_BUFFER: Reg<u8> = Reg::at(0x4000_4004);
const SPI0_INT_FLAG: Reg<u8> = Reg::at(0x4000_4006);

const CHIP_SELECT: u32 = 1 << 12;
const CLOCK: u32 = 1 << 13;
const DATA_OUT: u32 = 1 << 14;
const FLAG_FREE: u8 = 0x40;
/// How often `release` sets the chip select. Each turn is a read and a write of a port register and
/// takes at least four clocks of 8.3 ns, so this is more than 500 ns; the flash asks for tens.
const HIGH_WRITES: u32 = 16;

const PAGE_PROGRAM: u8 = 0x02;
const READ: u8 = 0x03;
const READ_STATUS: u8 = 0x05;
const WRITE_ENABLE: u8 = 0x06;
const SECTOR_ERASE: u8 = 0x20;
const STATUS_BUSY: u8 = 0x01;
const IDLE: u8 = 0xFF;
const ERASE_POLLS: u32 = 600_000;
const PROGRAM_POLLS: u32 = 6_000;

fn exchange(value: u8) -> u8 {
    SPI0_BUFFER.write(value);
    while SPI0_INT_FLAG.read() & FLAG_FREE == 0 {}
    SPI0_BUFFER.read()
}

fn select() {
    PA_CLR.write(CHIP_SELECT);
}

/// Ends a command and leaves the chip select high for some hundred nanoseconds. High again and
/// low in two stores is too short: the flash took the write enable but not the command after it,
/// 0 times of 24 on a DLA-32 Plus, and 24 of 24 with a longer gap (#240).
#[inline(never)]
fn release() {
    for _ in 0..HIGH_WRITES {
        PA_OUT.write(PA_OUT.read() | CHIP_SELECT);
    }
}

/// One operation on the flash: the command and its address, then `out` sent or `into` filled.
/// With `polls` it is an erase or a program: write-enabled first, and waited for afterwards.
fn run(command: u8, address: u32, out: &[u8], into: &mut [u8], polls: u32) -> Result<(), FlashError> {
    // The pins and the SPI block, set every time: the bootloader keeps no state for this.
    release();
    PA_DIR.write(PA_DIR.read() | CHIP_SELECT | CLOCK | DATA_OUT);
    SPI0_CLOCK_DIV.write(8);
    SPI0_CTRL_MOD.write(0x02);
    SPI0_CTRL_MOD.write(0x60);
    SPI0_CTRL_CFG.write(0x10);

    if polls != 0 {
        select();
        exchange(WRITE_ENABLE);
        release();
    }
    select();
    exchange(command);
    let [low, middle, high, _] = address.to_le_bytes();
    exchange(high);
    exchange(middle);
    exchange(low);
    for &byte in out {
        exchange(byte);
    }
    for byte in into {
        *byte = exchange(IDLE);
    }
    release();
    if polls == 0 {
        return Ok(());
    }

    let mut result = Err(FlashError);
    select();
    exchange(READ_STATUS);
    for _ in 0..polls {
        if exchange(IDLE) & STATUS_BUSY == 0 {
            result = Ok(());
            break;
        }
    }
    release();
    result
}

pub fn read(address: u32, bytes: &mut [u8]) -> Result<(), FlashError> {
    run(READ, address, &[], bytes, 0)
}

pub fn erase_sector(address: u32) -> Result<(), FlashError> {
    run(SECTOR_ERASE, address, &[], &mut [], ERASE_POLLS)
}

pub fn program(address: u32, bytes: &[u8]) -> Result<(), FlashError> {
    run(PAGE_PROGRAM, address, bytes, &mut [], PROGRAM_POLLS)
}
