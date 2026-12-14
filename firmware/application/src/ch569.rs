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

fn fpga_supply_on() {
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
    wait_ms(SUPPLY_SETTLE_MS);
    // Only now the lines towards the FPGA are driven, low: nothing is sent on them yet.
    PA_CLR.write(PA_TO_FPGA);
    PA_DIR.write(PA_DIR.read() | PA_TO_FPGA);
}

fn fpga_supply_off() {
    // First let go of what the MCU drives into the FPGA, then take the supply away.
    PA_DIR.write(PA_DIR.read() & !PA_TO_FPGA);
    PB_CLR.write(PB_TO_FPGA);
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
