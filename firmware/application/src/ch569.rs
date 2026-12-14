//! The CH569 registers the firmware uses, and the clock, the reset, the watchdog, reading the
//! code flash, a timer and the FPGA's supply built on them.
//!
//! This is the bootloader's register code (`firmware/bootloader/src/ch569.rs`, which runs on a
//! device) without what writes the flash; where the addresses, bits and the order of the steps
//! come from is in its `PROVENANCE.md` and ours. Two copies are a debt: a crate for the chip
//! that both use is the way out, once the bootloader's image can change with it.
//!
//! The timer and the FPGA's supply are not in the bootloader. Which pins they are, the order
//! of the steps and the timer's rate are what the open firmware project's MIT source does on
//! this board (`PROVENANCE.md`); the code is written new. It runs on a DLA-32 Plus since 2026-12-14 (`README.md`, "On a
//! device").

use core::ptr::{read_volatile, write_volatile};

use logica_dla_bootloader::layout::FACTORY;
use logica_dla_firmware::Hardware;
use logica_dla_firmware::bus::Heard;
use logica_dla_firmware::identity::FACTORY_MODEL_OFFSET;
use logica_dla_firmware::lines::{Mode, Port, Setting};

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
const RST_WDOG_CTRL: Reg<u8> = Reg::at(0x4000_1006);
const GLOB_RESET_KEEP: Reg<u8> = Reg::at(0x4000_1007);
const CLK_PLL_DIV: Reg<u8> = Reg::at(0x4000_1008);
const CLK_CFG_CTRL: Reg<u8> = Reg::at(0x4000_100A);
const SPI_ROM_DATA32: Reg<u32> = Reg::at(0x4000_1014);
const SPI_ROM_DATA: Reg<u8> = Reg::at(0x4000_1018);
const SPI_ROM_CR: Reg<u8> = Reg::at(0x4000_101A);
const PA_DIR: Reg<u32> = Reg::at(0x4000_1040);
const PA_PIN: Reg<u32> = Reg::at(0x4000_1044);
const PA_OUT: Reg<u32> = Reg::at(0x4000_1048);
const PA_CLR: Reg<u32> = Reg::at(0x4000_104C);
const PA_PU: Reg<u32> = Reg::at(0x4000_1050);
const PA_PD: Reg<u32> = Reg::at(0x4000_1054);
const PB_DIR: Reg<u32> = Reg::at(0x4000_1060);
const PB_PIN: Reg<u32> = Reg::at(0x4000_1064);
const PB_OUT: Reg<u32> = Reg::at(0x4000_1068);
const PB_CLR: Reg<u32> = Reg::at(0x4000_106C);
const PB_PU: Reg<u32> = Reg::at(0x4000_1070);
const PB_PD: Reg<u32> = Reg::at(0x4000_1074);
const PB_DRV: Reg<u32> = Reg::at(0x4000_1078);
const PB_SMT: Reg<u32> = Reg::at(0x4000_107C);
const SPI0_CTRL_MOD: Reg<u8> = Reg::at(0x4000_4000);
const SPI0_CTRL_CFG: Reg<u8> = Reg::at(0x4000_4001);
const SPI0_CLOCK_DIV: Reg<u8> = Reg::at(0x4000_4003);
const SPI0_BUFFER: Reg<u8> = Reg::at(0x4000_4004);
const SPI0_INT_FLAG: Reg<u8> = Reg::at(0x4000_4006);
const STK_CTLR: Reg<u32> = Reg::at(0xE000_F000);
const STK_CNTL: Reg<u32> = Reg::at(0xE000_F004);
const STK_CMPLR: Reg<u32> = Reg::at(0xE000_F00C);
const STK_CMPHR: Reg<u32> = Reg::at(0xE000_F010);

/// Opens the protected registers for the next few clock cycles.
#[inline(always)]
fn safe_access() {
    SAFE_ACCESS_SIG.write(0x57);
    SAFE_ACCESS_SIG.write(0xA8);
}

/// 120 MHz: the 480 MHz PLL divided by 4. The bootloader has set this already; the firmware
/// does not rely on it.
pub fn clock_120mhz() {
    safe_access();
    CLK_PLL_DIV.write(0x40 | 4);
    CLK_CFG_CTRL.write(0x80 | 0x02); // clock from the PLL
    SAFE_ACCESS_SIG.write(0);
}

/// Starts the watchdog's count again. The bootloader starts the watchdog before the firmware
/// when the commit record asks for it; without that this does nothing.
#[inline(always)]
pub fn feed_watchdog() {
    WDOG_COUNT.write(0);
}

/// The system timer counts down at an eighth of the 120 MHz clock.
const TICKS_PER_MS: u32 = 120_000 / 8;

/// Starts the system timer. Nothing waits for it to reach a value: it only counts.
pub fn start_timer() {
    STK_CTLR.write(0);
    STK_CMPLR.write(u32::MAX);
    STK_CMPHR.write(u32::MAX);
    STK_CTLR.write(0x101); // counting, and the count cleared
}

/// More turns of the waiting loop than a millisecond can hold, whatever the loop compiles to.
const MOST_POLLS_PER_MS: u32 = 120_000;

/// Waits about this long and feeds the watchdog meanwhile. Needs [`start_timer`]. Whether
/// the timer counts has not been measured on a device: should it not count, each millisecond ends after
/// a fixed number of turns instead, so that the firmware waits too long and does not hang.
fn wait_ms(milliseconds: u32) {
    for _ in 0..milliseconds {
        let start = STK_CNTL.read();
        let mut polls = 0;
        while start.wrapping_sub(STK_CNTL.read()) < TICKS_PER_MS && polls < MOST_POLLS_PER_MS {
            polls += 1;
        }
        feed_watchdog();
    }
}

/// PB24 switches the FPGA's supply; PB22 and PB23 are two more lines to the FPGA.
const PB_SUPPLY: u32 = 1 << 24;
const PB_TO_FPGA: u32 = (1 << 22) | (1 << 23) | PB_SUPPLY;
/// The lines of port A that the MCU drives towards the FPGA.
const PA_TO_FPGA: u32 = (1 << 9) | (1 << 10) | (1 << 11) | (1 << 21);
/// Lines of port A that the FPGA drives. Pulled down, so that they read low while the FPGA
/// has no supply or no design.
const PA_FROM_FPGA: u32 = (1 << 6) | (1 << 18) | (1 << 19) | (1 << 23);
/// The supply is given this long before anything is driven into the FPGA.
const SUPPLY_SETTLE_MS: u32 = 5;

/// The FPGA's supply and the two other lines of port B, before anything else is driven.
fn fpga_supply_raise() {
    PA_DIR.write(PA_DIR.read() & !PA_FROM_FPGA);
    PA_PU.write(PA_PU.read() & !PA_FROM_FPGA);
    PA_PD.write(PA_PD.read() | PA_FROM_FPGA);
    // The three lines are plain strong outputs, PB22 and PB23 low.
    PB_SMT.write(PB_SMT.read() & !PB_TO_FPGA);
    PB_DRV.write(PB_DRV.read() | PB_TO_FPGA);
    PB_PD.write(PB_PD.read() & !PB_TO_FPGA);
    PB_CLR.write(PB_TO_FPGA & !PB_SUPPLY);
    PB_DIR.write(PB_DIR.read() | PB_TO_FPGA);
    PB_OUT.write(PB_OUT.read() | PB_SUPPLY);
}

fn fpga_supply_on() {
    fpga_supply_raise();
    wait_ms(SUPPLY_SETTLE_MS);
    fpga_lines_drive();
}

fn fpga_lines_drive() {
    // Only now the lines towards the FPGA are driven, low: nothing is sent on them yet.
    PA_CLR.write(PA_TO_FPGA);
    PA_DIR.write(PA_DIR.read() | PA_TO_FPGA);
}

fn fpga_supply_off() {
    // First let go of what the MCU drives into the FPGA, then take the supply away.
    PA_DIR.write(PA_DIR.read() & !PA_TO_FPGA);
    PB_CLR.write(PB_TO_FPGA);
}

/// The flash U38 on SPI0: chip select PA12, clock PA13, to the flash PA14, from it PA15. The
/// same registers and values as the bootloader's `u38.rs`, which has read the flash on a device.
const FLASH_SELECT: u32 = 1 << 12;
const FLASH_CLOCK: u32 = 1 << 13;
const FLASH_IN: u32 = 1 << 14;
const SPI_FREE: u8 = 0x40;
const SPI_POLLS: u32 = 100_000;

fn spi_byte(value: u8) -> u8 {
    SPI0_BUFFER.write(value);
    let mut polls = 0;
    while SPI0_INT_FLAG.read() & SPI_FREE == 0 && polls < SPI_POLLS {
        polls += 1;
    }
    SPI0_BUFFER.read()
}

fn flash_exchange(out: &[u8], into: &mut [u8]) {
    PA_OUT.write(PA_OUT.read() | FLASH_SELECT);
    PA_DIR.write(PA_DIR.read() | FLASH_SELECT | FLASH_CLOCK | FLASH_IN);
    SPI0_CLOCK_DIV.write(8);
    SPI0_CTRL_MOD.write(0x02);
    SPI0_CTRL_MOD.write(0x60);
    SPI0_CTRL_CFG.write(0x10);
    PA_CLR.write(FLASH_SELECT);
    for &byte in out {
        spi_byte(byte);
    }
    for byte in into {
        *byte = spi_byte(0xFF);
    }
    PA_OUT.write(PA_OUT.read() | FLASH_SELECT);
    // Let go of the bus: it is the FPGA's once the FPGA has its supply.
    SPI0_CTRL_MOD.write(0x02);
    PA_DIR.write(PA_DIR.read() & !(FLASH_SELECT | FLASH_CLOCK | FLASH_IN));
}

/// Turns of a waiting loop before a clock edge counts as not coming: some tens of
/// microseconds, where a clock period is a third of one.
const EDGE_POLLS: u32 = 400;
/// The FPGA is given this long to select the flash, and the whole listening this long.
const SELECT_WITHIN_MS: u32 = 1_000;
const LISTEN_MS: u32 = 4_000;

/// The levels of port A at the next rising edge of the flash's clock, or `None` when none
/// comes. The two loops are as short as they can be: the clock has 320 ns.
#[inline(always)]
fn next_edge() -> Option<u32> {
    let mut polls = EDGE_POLLS;
    while PA_PIN.read() & FLASH_CLOCK != 0 {
        polls -= 1;
        if polls == 0 {
            return None;
        }
    }
    let mut polls = EDGE_POLLS;
    loop {
        let levels = PA_PIN.read();
        if levels & FLASH_CLOCK != 0 {
            return Some(levels);
        }
        polls -= 1;
        if polls == 0 {
            return None;
        }
    }
}

/// Records PA12 to PA15 (bits 0 to 3) at each of the next clock edges, until `into` is full
/// or the clock stops. Nothing else happens between two edges, so that none is missed.
fn capture(into: &mut [u8]) -> u8 {
    let mut count: u8 = 0;
    for slot in into.iter_mut() {
        let Some(levels) = next_edge() else { break };
        *slot = (levels >> 12).to_le_bytes()[0];
        count = count.wrapping_add(1);
    }
    count
}

fn ticks_since(start: u32) -> u32 {
    start.wrapping_sub(STK_CNTL.read())
}

/// Waits for the flash's chip select to fall. `false` when the time is up first.
fn wait_for_select(started: u32, within_ms: u32) -> bool {
    let mut polls: u32 = 0;
    while PA_PIN.read() & FLASH_SELECT != 0 {
        polls += 1;
        if polls & 0xFFF == 0 {
            feed_watchdog();
            // the second limit is for a timer that does not count
            if ticks_since(started) > within_ms * TICKS_PER_MS || polls > within_ms * 60_000 {
                return false;
            }
        }
    }
    true
}

fn listen_while_fpga_starts(heard: &mut Heard) {
    // The MCU's pins on the bus are inputs and SPI0 drives nothing.
    SPI0_CTRL_MOD.write(0x02);
    PA_DIR.write(PA_DIR.read() & !(FLASH_SELECT | FLASH_CLOCK | FLASH_IN | (1 << 15)));
    fpga_supply_raise();
    let started = STK_CNTL.read();
    if wait_for_select(started, SELECT_WITHIN_MS) {
        let selected = STK_CNTL.read();
        heard.ticks_to_select = started.wrapping_sub(selected);
        heard.selects = 1;
        let first = capture(&mut heard.first);
        let mut second = 0;
        heard.edges = u32::from(first);
        loop {
            match next_edge() {
                Some(_) => {
                    heard.edges += 1;
                    // A clock that never stops must not keep the firmware here: on a device
                    // the FPGA clocked on for as long as a sleeping flash gave it no image.
                    if heard.edges & 0xFFFF == 0 {
                        feed_watchdog();
                        if ticks_since(started) > LISTEN_MS * TICKS_PER_MS {
                            heard.ticks_selected = ticks_since(selected);
                            break;
                        }
                    }
                }
                // the clock stopped: the flash was released, or the FPGA pauses
                None => {
                    feed_watchdog();
                    if ticks_since(started) > LISTEN_MS * TICKS_PER_MS {
                        break;
                    }
                    if PA_PIN.read() & FLASH_SELECT == 0 {
                        heard.pauses = heard.pauses.saturating_add(1);
                        continue;
                    }
                    heard.ticks_selected = ticks_since(selected);
                    if !wait_for_select(started, LISTEN_MS) {
                        break;
                    }
                    heard.selects = heard.selects.saturating_add(1);
                    if heard.selects == 2 {
                        second = capture(&mut heard.second);
                        heard.edges += u32::from(second);
                    }
                }
            }
        }
        heard.first_count = first;
        heard.second_count = second;
    }
    fpga_lines_drive();
}

const ROM_CODE_OFFSET: u8 = 0x10;
// The flash behind the SPI-ROM registers takes the usual serial flash commands.
const FAST_READ: u8 = 0x0B;
const CR_SELECTED: u8 = 0x07;
const CR_BUSY: u8 = 0x80;
/// The code flash lies this far into the chip's flash.
const PHYSICAL_OFFSET: u32 = 0x8000;

fn wait_idle() {
    while SPI_ROM_CR.read() & CR_BUSY != 0 {}
}

fn send(value: u8) {
    wait_idle();
    SPI_ROM_DATA.write(value);
}

fn receive() -> u8 {
    wait_idle();
    SPI_ROM_DATA.read()
}

/// Reads one word of the code flash at `address`, a multiple of 4. `None` while the chip is in
/// code offset mode, in which the flash cannot be reached through these registers.
fn read_word(address: u32) -> Option<[u8; 4]> {
    if GLOB_ROM_CFG.read() & ROM_CODE_OFFSET != 0 {
        return None;
    }
    SPI_ROM_CR.write(0);
    SPI_ROM_CR.write(CR_SELECTED);
    SPI_ROM_DATA.write(FAST_READ);
    let [low, middle, high, _] = (address + PHYSICAL_OFFSET).to_le_bytes();
    send(high);
    send(middle);
    send(low);
    receive();
    receive();
    for _ in 0..4 {
        receive();
    }
    let word = SPI_ROM_DATA32.read().to_le_bytes();
    wait_idle();
    SPI_ROM_CR.write(0);
    Some(word)
}

/// The two model bytes of the factory block. A block that cannot be read counts as never
/// written, which the host is told as a model the firmware does not know.
pub fn factory_model_bytes() -> [u8; 2] {
    match read_word(FACTORY.start + FACTORY_MODEL_OFFSET) {
        Some([first, second, _, _]) => [first, second],
        None => [0xFF, 0xFF],
    }
}

/// The chip, as the firmware's commands see it.
pub struct Chip;

impl Hardware for Chip {
    fn set_reset_keep(&mut self, value: u8) {
        GLOB_RESET_KEEP.write(value);
    }

    fn reset(&mut self) {
        let control = RST_WDOG_CTRL.read() | 0x40 | 0x01; // the fixed bit and "software reset"
        safe_access();
        RST_WDOG_CTRL.write(control);
        loop {
            core::hint::spin_loop();
        }
    }

    fn set_fpga_supply(&mut self, on: bool) {
        if on { fpga_supply_on() } else { fpga_supply_off() }
    }

    fn wait_ms(&mut self, milliseconds: u32) {
        wait_ms(milliseconds);
    }

    fn read_ports(&mut self) -> [u32; 4] {
        [PA_PIN.read(), PB_PIN.read(), PA_DIR.read(), PB_DIR.read()]
    }

    fn flash_exchange(&mut self, out: &[u8], into: &mut [u8]) {
        flash_exchange(out, into);
    }

    fn listen_while_fpga_starts(&mut self, heard: &mut Heard) {
        listen_while_fpga_starts(heard);
    }

    fn set_line(&mut self, setting: Setting) {
        let (direction, out, clear, up, down) = match setting.port {
            Port::A => (PA_DIR, PA_OUT, PA_CLR, PA_PU, PA_PD),
            Port::B => (PB_DIR, PB_OUT, PB_CLR, PB_PU, PB_PD),
        };
        let bit = setting.bit();
        let (pull_up, pull_down) = (setting.mode == Mode::PullUp, setting.mode == Mode::PullDown);
        match setting.mode {
            Mode::DriveLow => clear.write(bit),
            Mode::DriveHigh => out.write(out.read() | bit),
            // an input first, then its resistor
            Mode::Float | Mode::PullDown | Mode::PullUp => direction.write(direction.read() & !bit),
        }
        up.write(if pull_up { up.read() | bit } else { up.read() & !bit });
        down.write(if pull_down { down.read() | bit } else { down.read() & !bit });
        if matches!(setting.mode, Mode::DriveLow | Mode::DriveHigh) {
            direction.write(direction.read() | bit);
        }
    }
}
