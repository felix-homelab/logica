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
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};

use logica_dla_bootloader::layout::FACTORY;
use logica_dla_bootloader::usb::BULK_BYTES;
use logica_dla_firmware::Hardware;
use logica_dla_firmware::bus::{self, DEEP_POWER_DOWN, Heard, READ_ID, RELEASE};
use logica_dla_firmware::failure::{self, PLACE_RESTART, Recorder};
use logica_dla_firmware::fpga::OFF_MS;
use logica_dla_firmware::hspi::{
    Burst, Config, FLAG_RECEIVED, FLAG_SENT, Frame, Register, Registers, SC_TOGGLE, SEND_WAIT_MS, Sent,
};
use logica_dla_firmware::identity::FACTORY_MODEL_OFFSET;
use logica_dla_firmware::lines::{Mode, Port, Setting};
use logica_dla_firmware::load::{self, Outcome, Request, Ring};

use crate::usb2::Usb2;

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
/// As a slave the same register holds the first byte the block answers with.
const SPI0_SLAVE_PRE: Reg<u8> = Reg::at(0x4000_4003);
const SPI0_BUFFER: Reg<u8> = Reg::at(0x4000_4004);
const SPI0_RUN_FLAG: Reg<u8> = Reg::at(0x4000_4005);
const SPI0_INT_FLAG: Reg<u8> = Reg::at(0x4000_4006);
const SPI0_FIFO_COUNT: Reg<u8> = Reg::at(0x4000_4007);
const SPI0_TOTAL_CNT: Reg<u16> = Reg::at(0x4000_400C);
const SPI0_DMA_NOW: Reg<u32> = Reg::at(0x4000_4014);
const SPI0_DMA_BEG: Reg<u32> = Reg::at(0x4000_4018);
const SPI0_DMA_END: Reg<u32> = Reg::at(0x4000_401C);
/// The USB 3 block. WCH documents only where it is; the registers' names and places are as
/// `firmware/usb3-research.md` has them.
const USBSS: usize = 0x4000_8000;
const USBSS_READ: [usize; 8] = [0x00, 0x04, 0x08, 0x0C, 0x10, 0x20, 0x24, 0x70];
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
pub const TICKS_PER_MS: u32 = 120_000 / 8;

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
#[inline(never)]
pub fn wait_ms(milliseconds: u32) {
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
    // First let go of what the MCU drives into the FPGA, then take the supply away. The
    // HSPI block drives the same pins, so it goes off before them.
    hspi_stop();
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

/// The system timer's count; it counts down ([`ticks_since`]).
pub fn now() -> u32 {
    STK_CNTL.read()
}

pub fn ticks_since(start: u32) -> u32 {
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

/// The ring the image passes through: RAMX behind the USB buffers, up to its end. The block's
/// DMA walks round it and the FPGA's clock sets the pace.
const RING: *mut u8 = 0x2002_1000 as *mut u8;
const RING_BYTES: u32 = 0xF000;
/// The DMA address registers hold the low 18 bits of an address.
const DMA_ADDRESS: u32 = 0x3_FFFF;
/// What a fast read sends before the flash answers: the command, three address bytes and one
/// more. The MCU answers these too, with bytes that mean nothing.
const LEAD_BYTES: u32 = 5;
const FILLER: u8 = 0xFF;
/// What is answered while the FPGA sends its command: bytes that can be told apart at the
/// pins, to find out where the block's first byte comes from.
const LEAD: [u8; LEAD_BYTES as usize] = [0xA1, 0xA2, 0xA3, 0xA4, 0xA5];
const FIRST_BYTE: u8 = 0x5A;
/// While the FPGA's first read is shorter than this, nothing new is put into the ring, so
/// that the read can be answered again from the image's start.
const HOLD_BYTES: u32 = 4_096;
/// After the FPGA let go of the flash it is given this long to select it again.
const RESELECT_WITHIN_MS: u32 = 100;
/// The host is given this long to fill the ring before the FPGA is started, the FPGA this long
/// to select the flash, and the whole load this long.
const FILL_WITHIN_MS: u32 = 3_000;
const LOAD_MS: u32 = 8_000;
/// After a load that ended early, what is left of the image is taken from the host and
/// dropped, until nothing has come for this long.
const DROP_IDLE_MS: u32 = 500;
/// The most the block's byte counter takes.
const COUNTER_MOST: u16 = 4_095;

fn ring_put(ring: &mut Ring, bytes: impl Iterator<Item = u8>) {
    let mut at = ring.write_offset();
    let mut count = 0;
    for byte in bytes {
        // SAFETY: `at` is below the ring's size, and the ring is RAMX nothing else uses.
        unsafe { write_volatile(RING.add(at as usize), byte) };
        at += 1;
        if at == RING_BYTES {
            at = 0;
        }
        count += 1;
    }
    ring.wrote(count);
}

/// Takes the next packet of the image from the host into the ring, when one is there and fits.
fn take_image(usb: &mut Usb2, ring: &mut Ring, received: &mut u32, bytes: u32) {
    let ready = ring.space() as usize >= BULK_BYTES;
    usb.poll_data(ready, |packet| {
        let left = (bytes - *received) as usize;
        let packet = &packet[..packet.len().min(left)];
        ring_put(ring, packet.iter().copied());
        *received += u32::try_from(packet.len()).unwrap_or(0);
    });
}

fn ring_follow(ring: &mut Ring) {
    let now = SPI0_DMA_NOW.read() & DMA_ADDRESS;
    ring.reader_at(now.wrapping_sub(RING as u32 & DMA_ADDRESS) % RING_BYTES);
}

/// Loads an FPGA image that the host sends: the flash is sent to sleep, the MCU answers on
/// the flash's bus in its place, and the FPGA is started (`load.rs`). The flash stays asleep
/// afterwards, until it is woken or loses its supply.
#[inline(never)]
pub fn load_fpga(usb: &mut Usb2, request: Request) -> Outcome {
    let mut outcome = Outcome::default();
    let mut ring = Ring::new(RING_BYTES);
    let mut received = 0;

    fpga_supply_off();
    wait_ms(OFF_MS);
    flash_exchange(&[DEEP_POWER_DOWN], &mut []);
    let mut id = [0; 3];
    flash_exchange(&[READ_ID], &mut id);
    if id != [0xFF; 3] && id != [0; 3] {
        outcome.ended = load::ENDED_FLASH_AWAKE;
    }

    // The ring is filled before the FPGA starts: from then on the FPGA does not wait.
    ring_put(&mut ring, LEAD.into_iter());
    let filling = STK_CNTL.read();
    while outcome.ended == 0 && received < request.bytes && ring.space() as usize >= BULK_BYTES {
        feed_watchdog();
        take_image(usb, &mut ring, &mut received, request.bytes);
        if ticks_since(filling) > FILL_WITHIN_MS * TICKS_PER_MS {
            outcome.ended = load::ENDED_TIMED_OUT;
        }
    }

    if outcome.ended != 0 {
        // Nothing was started: the FPGA loads from its flash as before.
        flash_exchange(&[RELEASE], &mut []);
        fpga_supply_on();
    } else {
        // SPI0 as a slave whose DMA sends the ring round and round: the bus pins are inputs,
        // and the block drives PA15 by itself while the FPGA selects.
        PA_DIR.write(PA_DIR.read() & !(FLASH_SELECT | FLASH_CLOCK | FLASH_IN | (1 << 15)));
        SPI0_CTRL_MOD.write(0x03);
        SPI0_SLAVE_PRE.write(FIRST_BYTE);
        SPI0_DMA_BEG.write(RING as u32);
        SPI0_DMA_END.write(RING as u32 + RING_BYTES);
        SPI0_CTRL_MOD.write(0x81);
        if request.flags & load::SET_COUNTER != 0 {
            SPI0_TOTAL_CNT.write(COUNTER_MOST);
        }
        SPI0_CTRL_CFG.write(0x04 | 0x01);

        fpga_supply_raise();
        let started = STK_CNTL.read();
        let mut least_ahead = u32::MAX;
        let mut samples = [0; 64];
        if wait_for_select(started, SELECT_WITHIN_MS) {
            let count = capture(&mut samples);
            outcome.first_from = bus::bytes(&samples, count, bus::SAMPLE_FROM_FLASH);
            outcome.selects = 1;
            // An image may tell the FPGA how to read the flash; the FPGA then lets go after
            // a few hundred bytes and reads again from address 0, a few microseconds later
            // (seen on a device). The block has to start again at the ring's first byte by
            // then, so nothing else is done here until the release or until the read is long.
            let mut polls: u32 = 0;
            loop {
                if PA_PIN.read() & FLASH_SELECT != 0 {
                    let now = SPI0_DMA_NOW.read();
                    outcome.waiting = SPI0_FIFO_COUNT.read();
                    SPI0_CTRL_CFG.write(0);
                    SPI0_CTRL_MOD.write(0x03);
                    SPI0_DMA_BEG.write(RING as u32);
                    SPI0_DMA_NOW.write(RING as u32);
                    SPI0_CTRL_MOD.write(0x81);
                    SPI0_CTRL_CFG.write(0x04 | 0x01);
                    outcome.sent_first = (now & DMA_ADDRESS).wrapping_sub(RING as u32 & DMA_ADDRESS);
                    ring.reader_restarts();
                    let released = STK_CNTL.read();
                    if wait_for_select(released, RESELECT_WITHIN_MS) {
                        outcome.selects = 2;
                        outcome.gap_ticks = ticks_since(released);
                        let count = capture(&mut samples);
                        outcome.second_to = bus::bytes(&samples, count, bus::SAMPLE_TO_FLASH);
                        outcome.second_from = bus::bytes(&samples, count, bus::SAMPLE_FROM_FLASH);
                    } else {
                        outcome.ended = load::ENDED_RELEASED;
                    }
                    break;
                }
                polls += 1;
                if polls & 0xFF == 0 {
                    feed_watchdog();
                    ring_follow(&mut ring);
                    if ring.read() > HOLD_BYTES {
                        break;
                    }
                    // an FPGA that selects and then gives no clock
                    if ticks_since(started) > LOAD_MS * TICKS_PER_MS {
                        outcome.ended = load::ENDED_TIMED_OUT;
                        break;
                    }
                }
            }
        } else {
            outcome.ended = load::ENDED_NOT_SELECTED;
        }
        while outcome.ended == 0 {
            feed_watchdog();
            if request.flags & load::KEEP_COUNTER != 0 {
                SPI0_TOTAL_CNT.write(COUNTER_MOST);
            }
            ring_follow(&mut ring);
            if ring.underrun() {
                outcome.ended = load::ENDED_UNDERRUN;
                break;
            }
            if received < request.bytes {
                least_ahead = least_ahead.min(ring.ahead());
                take_image(usb, &mut ring, &mut received, request.bytes);
            } else {
                // behind the image the FPGA gets filler for as long as it clocks
                let count = ring.space().min(64) as usize;
                ring_put(&mut ring, core::iter::repeat_n(FILLER, count));
            }
            if PA_PIN.read() & FLASH_SELECT != 0 {
                // The FPGA let go: it has the image, unless it selects again.
                let released = STK_CNTL.read();
                if !wait_for_select(released, RESELECT_WITHIN_MS) {
                    outcome.ended = load::ENDED_RELEASED;
                    break;
                }
                outcome.selects = outcome.selects.saturating_add(1);
            }
            if ticks_since(started) > LOAD_MS * TICKS_PER_MS {
                outcome.ended = load::ENDED_TIMED_OUT;
            }
        }
        outcome.ticks = ticks_since(started);
        ring_follow(&mut ring);
        outcome.sent = ring.read();
        outcome.least_ahead = if least_ahead == u32::MAX { 0 } else { least_ahead };
        outcome.counter = SPI0_TOTAL_CNT.read();
        outcome.spi_flags = SPI0_INT_FLAG.read();
        outcome.spi_state = SPI0_RUN_FLAG.read();
        SPI0_CTRL_CFG.write(0);
        SPI0_CTRL_MOD.write(0x02);
        fpga_lines_drive();
    }
    outcome.received = received;

    // What the host still sends of the image must not be taken for commands.
    let mut idle = STK_CNTL.read();
    while received < request.bytes && ticks_since(idle) < DROP_IDLE_MS * TICKS_PER_MS {
        feed_watchdog();
        let before = received;
        usb.poll_data(true, |packet| received += u32::try_from(packet.len()).unwrap_or(0));
        if received != before {
            idle = STK_CNTL.read();
        }
    }
    outcome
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

/// Where the chip's eight-byte ID lies, as `read_word` takes it. A fact from the HydraUSB3 code
/// (`PROVENANCE.md`); it has not been read on a device yet.
const UNIQUE_ID: u32 = 0x0007_7FE4;

/// The chip's own ID, for the serial number. It only reads. `None` when the flash cannot be
/// reached.
pub fn unique_id() -> Option<[u8; 8]> {
    let mut id = [0; 8];
    id[..4].copy_from_slice(&read_word(UNIQUE_ID)?);
    id[4..].copy_from_slice(&read_word(UNIQUE_ID + 4)?);
    Some(id)
}

/// The two model bytes of the factory block. A block that cannot be read counts as never
/// written, which the host is told as a model the firmware does not know.
pub fn factory_model_bytes() -> [u8; 2] {
    match read_word(FACTORY.start + FACTORY_MODEL_OFFSET) {
        Some([first, second, _, _]) => [first, second],
        None => [0xFF, 0xFF],
    }
}

/// The HSPI block (`firmware/hspi-research.md`, "The register map"). Nothing here has run on
/// a device yet.
const HSPI: usize = 0x4000_6000;
const HSPI_CFG: Reg<u8> = Reg::at(HSPI);
const HSPI_CTRL: Reg<u8> = Reg::at(HSPI + 0x01);
const HSPI_INT_EN: Reg<u8> = Reg::at(HSPI + 0x02);
const HSPI_AUX: Reg<u8> = Reg::at(HSPI + 0x03);
const HSPI_RX_ADDR: [Reg<u32>; 2] = [Reg::at(HSPI + 0x0C), Reg::at(HSPI + 0x10)];
const HSPI_RX_LEN: [Reg<u16>; 2] = [Reg::at(HSPI + 0x16), Reg::at(HSPI + 0x1A)];
const HSPI_BURST_CFG: Reg<u16> = Reg::at(HSPI + 0x1C);
const HSPI_UDF: [Reg<u32>; 2] = [Reg::at(HSPI + 0x20), Reg::at(HSPI + 0x24)];
const HSPI_INT_FLAG: Reg<u8> = Reg::at(HSPI + 0x28);
const HSPI_RTX_STATUS: Reg<u8> = Reg::at(HSPI + 0x29);
/// The receive sequence register after a damaged frame whose flag was cleared before the relay looked
/// ([`relay::trouble`]), with [`UNSEEN`]; 0 for none.
static DAMAGED_UNSEEN: AtomicU32 = AtomicU32::new(0);
const UNSEEN: u32 = 1 << 8;
const HSPI_TX_SC: Reg<u8> = Reg::at(HSPI + 0x2A);
const HSPI_RX_SC: Reg<u8> = Reg::at(HSPI + 0x2B);
/// `R8_HSPI_CTRL`: the block on, and its DMA.
const HSPI_ENABLE: u8 = 0x01;
const HSPI_DMA: u8 = 0x02;
/// `R8_HSPI_CTRL` as a reset leaves it: off, with its logic and its flags held in reset.
const HSPI_HELD: u8 = 0x18;
/// The two receive buffers: RAMX the image loader's ring also passes through, which is
/// never in use at the same time, well behind the stream's buffer. Each takes the largest
/// payload and 16 bytes more, and starts at a multiple of 16.
const HSPI_BUFFERS: [u32; 2] = [0x2002_8000, 0x2002_9040];
/// The data lines, `HD0` to `HD31`, at the chip's pins (`pinout.md`, "The MCU's pins").
const PA_HSPI_DATA: u32 = 0x3F | (1 << 16) | (1 << 17) | (1 << 20) | (1 << 22);
const PB_HSPI_DATA: u32 = 0x003F_FFFF;
/// `HRVLD` and `HRACT`: the FPGA sends, or asks to.
const PA_HSPI_INCOMING: u32 = (1 << 6) | (1 << 18);
/// The credit line: a change of its level asks the send design for one frame.
const PB_CREDIT: u32 = 1 << 23;

/// Switches the block on to receive, in the order of the datasheet's procedure and the
/// examples (`hspi-research.md`, "Start").
fn hspi_start(config: Config) {
    hspi_stop();
    // The data lines are inputs without a resistor; the block drives them only if it sends,
    // which this firmware never asks of it. The four lines from the FPGA stay inputs pulled
    // down and the four to it outputs, as the firmware has them since the supply came on.
    PA_DIR.write(PA_DIR.read() & !PA_HSPI_DATA);
    PA_PU.write(PA_PU.read() & !PA_HSPI_DATA);
    PA_PD.write(PA_PD.read() & !PA_HSPI_DATA);
    PB_DIR.write(PB_DIR.read() & !PB_HSPI_DATA);
    PB_PU.write(PB_PU.read() & !PB_HSPI_DATA);
    PB_PD.write(PB_PD.read() & !PB_HSPI_DATA);
    // The examples wait a microsecond between the pins and the block.
    wait_ms(1);
    HSPI_CFG.write(config.cfg);
    HSPI_AUX.write(config.aux);
    HSPI_INT_EN.write(0);
    HSPI_CTRL.write(0); // the logic and the flags out of reset, the block still off
    for (register, address) in HSPI_RX_ADDR.iter().zip(HSPI_BUFFERS) {
        register.write(address);
    }
    HSPI_BURST_CFG.write(0);
    HSPI_UDF[0].write(0);
    HSPI_UDF[1].write(0);
    // Number 0 and buffer 0 in both directions: writing 1 to a toggle bit flips it.
    for register in [HSPI_TX_SC, HSPI_RX_SC] {
        if register.read() & SC_TOGGLE != 0 {
            register.write(SC_TOGGLE);
        }
        register.write(0);
    }
    HSPI_INT_FLAG.write(0x0F);
    HSPI_CTRL.write(HSPI_ENABLE | HSPI_DMA);
}

fn hspi_stop() {
    HSPI_INT_EN.write(0);
    HSPI_CTRL.write(HSPI_HELD);
}

fn hspi_registers() -> Registers {
    Registers {
        cfg: HSPI_CFG.read(),
        ctrl: HSPI_CTRL.read(),
        int_en: HSPI_INT_EN.read(),
        aux: HSPI_AUX.read(),
        rx_addr: HSPI_RX_ADDR.map(Reg::read),
        rx_len: HSPI_RX_LEN.map(Reg::read),
        udf: HSPI_UDF.map(Reg::read),
        int_flag: HSPI_INT_FLAG.read(),
        status: HSPI_RTX_STATUS.read(),
        tx_sc: HSPI_TX_SC.read(),
        rx_sc: HSPI_RX_SC.read(),
    }
}

// The casts keep the bits the register has; the caller has cleaned the value to those.
#[allow(clippy::cast_possible_truncation)]
fn hspi_write(register: Register, value: u32) {
    // a frame to the FPGA clears the flags beside a relay, which has to hear of a damaged frame
    if register == Register::IntFlag
        && let Some(sequence) = relay::damaged(HSPI_INT_FLAG.read() & value as u8)
    {
        DAMAGED_UNSEEN.store(UNSEEN | u32::from(sequence), Relaxed);
    }
    let at = HSPI + usize::from(register.offset());
    match register {
        Register::RxLen0 | Register::RxLen1 => Reg::<u16>::at(at).write(value as u16),
        Register::Udf0 | Register::Udf1 => Reg::<u32>::at(at).write(value),
        Register::Cfg | Register::Ctrl | Register::Aux | Register::IntFlag | Register::RxSc => {
            Reg::<u8>::at(at).write(value as u8);
        }
    }
}

/// One credit, and the frame it brings or the time running out.
fn hspi_credit(within_ms: u32) -> Frame {
    let sc_before = HSPI_RX_SC.read();
    let start = now();
    PB_OUT.write(PB_OUT.read() ^ PB_CREDIT);
    let mut flags;
    let mut ticks;
    loop {
        flags = HSPI_INT_FLAG.read();
        ticks = ticks_since(start);
        if flags & FLAG_RECEIVED != 0 || ticks >= within_ms * TICKS_PER_MS {
            break;
        }
        feed_watchdog();
    }
    let frame = Frame {
        arrived: flags & FLAG_RECEIVED != 0,
        flags,
        status: HSPI_RTX_STATUS.read(),
        sc_before,
        sc_after: HSPI_RX_SC.read(),
        udf: HSPI_UDF.map(Reg::read),
        rx_len: HSPI_RX_LEN.map(Reg::read),
        ticks,
    };
    // a flag is cleared by writing 1 to it
    HSPI_INT_FLAG.write(flags & 0x0F);
    frame
}

/// All credits at once, then the frames as the block reports them.
fn hspi_burst(credits: u8, within_ms: u32) -> Burst {
    let mut burst = Burst::new(credits, HSPI_RX_SC.read());
    let start = now();
    for _ in 0..credits {
        PB_OUT.write(PB_OUT.read() ^ PB_CREDIT);
        // The FPGA looks at the line every 20 ns. Two more reads of the port keep the level
        // there for longer than that, however short the loop compiles.
        let _ = PB_PIN.read();
        let _ = PB_PIN.read();
    }
    let mut last = start;
    while !burst.full() {
        let flags = HSPI_INT_FLAG.read();
        if flags & FLAG_RECEIVED != 0 {
            let status = HSPI_RTX_STATUS.read();
            let (sc, udf) = (HSPI_RX_SC.read(), HSPI_UDF.map(Reg::read));
            // a flag is cleared by writing 1 to it
            HSPI_INT_FLAG.write(flags & 0x0F);
            last = now();
            burst.frame(flags, status, sc, udf, start.wrapping_sub(last));
        } else if ticks_since(last) >= within_ms * TICKS_PER_MS {
            burst.gave_up(flags, HSPI_RTX_STATUS.read());
            break;
        }
        feed_watchdog();
    }
    burst
}

/// Where a frame to the FPGA is put for the block to send: RAMX behind the relay's ring, 1 KiB.
const HSPI_SEND_BUFFER: u32 = 0x2002_D100;

fn hspi_put(at: u16, words: &[u32]) {
    for (offset, &word) in words.iter().enumerate() {
        // SAFETY: within the send buffer (the caller keeps within its 256 words), in RAMX
        // that nothing else uses.
        unsafe { write_volatile((HSPI_SEND_BUFFER as *mut u32).add(usize::from(at) + offset), word) };
    }
}
const HSPI_TX_ADDR: [Reg<u32>; 2] = [Reg::at(HSPI + 0x04), Reg::at(HSPI + 0x08)];
const HSPI_DMA_LEN: [Reg<u16>; 2] = [Reg::at(HSPI + 0x14), Reg::at(HSPI + 0x18)];
/// `R8_HSPI_CTRL`: send one frame; the block clears it.
const HSPI_SEND_NOW: u8 = 0x04;

/// Both have to be low for so long before a frame goes out. The block writes the user field of a
/// frame that came only after they went low (`hspi-research.md`, section 3.1).
const QUIET_TICKS: u32 = TICKS_PER_MS / 2_000;
/// The frame goes out all the same after this long. Two frames of a relay take some 10 us.
const QUIET_WAIT_TICKS: u32 = TICKS_PER_MS;

/// One frame to the FPGA, as the datasheet's procedure has it (`hspi-research.md`, "Sending"):
/// the payload in RAMX, both address and length registers, both user fields, the flag
/// cleared, then the block told to send; then its flag, or the time running out.
///
/// The user fields are those of frames that come in too, so they are written while none does.
fn hspi_send(user: u32, words: u16) -> Sent {
    let length = words * 4 - 1;
    for (address, size) in HSPI_TX_ADDR.iter().zip(HSPI_DMA_LEN.iter()) {
        address.write(HSPI_SEND_BUFFER);
        size.write(length);
    }
    let sc_before = HSPI_TX_SC.read();
    HSPI_INT_FLAG.write(FLAG_SENT);
    let begun = now();
    let mut quiet_since = begun;
    let (mut number, mut before);
    loop {
        let quiet = ticks_since(quiet_since) >= QUIET_TICKS;
        (number, before) = (HSPI_RX_SC.read(), HSPI_INT_FLAG.read());
        // the last look before the user fields are written
        if PA_PIN.read() & PA_HSPI_INCOMING != 0 {
            quiet_since = now();
        } else if quiet {
            break;
        }
        if ticks_since(begun) >= QUIET_WAIT_TICKS {
            break;
        }
        feed_watchdog();
    }
    HSPI_UDF[0].write(user);
    HSPI_UDF[1].write(user);
    HSPI_CTRL.write(HSPI_CTRL.read() | HSPI_SEND_NOW);
    let start = now();
    let mut flags;
    let mut ticks;
    loop {
        flags = HSPI_INT_FLAG.read();
        ticks = ticks_since(start);
        if flags & FLAG_SENT != 0 || ticks >= SEND_WAIT_MS * TICKS_PER_MS {
            break;
        }
        feed_watchdog();
    }
    let sent = Sent {
        done: flags & FLAG_SENT != 0,
        flags,
        status: HSPI_RTX_STATUS.read(),
        sc_before,
        sc_after: HSPI_TX_SC.read(),
        ticks,
        reset: false,
        crossed: HSPI_RX_SC.read() != number || flags & !before & FLAG_RECEIVED != 0,
    };
    HSPI_INT_FLAG.write(FLAG_SENT);
    sent
}

fn hspi_buffer(buffer: u8, offset: u16, into: &mut [u8]) {
    let from = (HSPI_BUFFERS[usize::from(buffer & 1)] + u32::from(offset)) as *const u8;
    for (at, byte) in into.iter_mut().enumerate() {
        // SAFETY: the caller keeps within the buffer, which is RAMX set aside for it.
        *byte = unsafe { read_volatile(from.add(at)) };
    }
}

/// What the stream endpoint's relay (`usb3_block`) does with the HSPI block. The block has
/// been switched on by a command, with the two buffers in turn.
pub mod relay {
    use logica_dla_firmware::doubt::Rest;
    use logica_dla_firmware::hspi::{FLAG_OVERFLOW, FLAG_RECEIVED, STATUS_CRC, STATUS_NUMBER};

    use super::{
        DAMAGED_UNSEEN, HSPI_BUFFERS, HSPI_INT_FLAG, HSPI_RTX_STATUS, HSPI_RX_ADDR, HSPI_RX_SC,
        PA_HSPI_INCOMING, PA_PIN, PB_CREDIT, PB_OUT, PB_PIN, Relaxed,
    };

    /// What the block reported since the last look.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum Trouble {
        None,
        /// A FIFO overflowed. A frame that suffered from it is damaged as well.
        Overflow,
        /// The block reported a frame with a wrong CRC or number, which it does not count. Whether
        /// the frame is lost is still to be seen ([`logica_dla_firmware::doubt`]).
        /// Holds the receive sequence register after it.
        Damaged(u8),
    }

    /// The receive sequence register: the number of the next good frame (low 4 bits) and the
    /// buffer it goes to (`SC_TOGGLE`).
    #[inline(always)]
    pub fn sequence() -> u8 {
        HSPI_RX_SC.read()
    }

    /// Points the block's buffer `which` (0 or 1) at `address`, a multiple of 16 in RAMX.
    #[inline(always)]
    pub fn point(which: u32, address: u32) {
        HSPI_RX_ADDR[(which & 1) as usize].write(address);
    }

    /// Whether a frame came with a wrong CRC or number, or a FIFO overflowed, since the last
    /// look; the flags are cleared. Frames that come close together share one flag, so this
    /// can miss a bad frame; the one after it has a wrong number then.
    #[inline(always)]
    pub fn trouble() -> Trouble {
        let unseen = DAMAGED_UNSEEN.load(Relaxed);
        if unseen != 0 {
            DAMAGED_UNSEEN.store(0, Relaxed);
            return Trouble::Damaged(unseen.to_le_bytes()[0]);
        }
        let flags = HSPI_INT_FLAG.read();
        if flags == 0 {
            return Trouble::None;
        }
        let damaged = damaged(flags);
        // a flag is cleared by writing 1 to it
        HSPI_INT_FLAG.write(flags & 0x0F);
        if let Some(sequence) = damaged {
            Trouble::Damaged(sequence)
        } else if flags & FLAG_OVERFLOW != 0 {
            Trouble::Overflow
        } else {
            Trouble::None
        }
    }

    /// The receive sequence register when these flags stand for a frame with a wrong CRC or number. It is
    /// read last, so that every good frame it counts later came after this one.
    #[inline(always)]
    pub fn damaged(flags: u8) -> Option<u8> {
        if flags & FLAG_RECEIVED == 0 {
            return None;
        }
        let status = HSPI_RTX_STATUS.read();
        (status & (STATUS_CRC | STATUS_NUMBER) != 0).then(sequence)
    }

    /// What the link shows now, beside the receive sequence register.
    pub fn rest() -> Rest {
        let status = HSPI_RTX_STATUS.read();
        Rest { quiet: PA_PIN.read() & PA_HSPI_INCOMING == 0, status }
    }

    /// One credit: the FPGA may send one more frame.
    #[inline(always)]
    pub fn credit() {
        PB_OUT.write(PB_OUT.read() ^ PB_CREDIT);
        // The FPGA samples the line every few nanoseconds; two reads of the port keep the
        // level for longer than that, however short the loop compiles.
        let _ = PB_PIN.read();
        let _ = PB_PIN.read();
    }

    /// Points the two buffers back where the commands that take frames read them.
    pub fn done() {
        for (register, address) in HSPI_RX_ADDR.iter().zip(HSPI_BUFFERS) {
            register.write(address);
        }
    }
}

/// The record of a failure and what it is made of: RAMX between the try that is kept
/// (`main.rs`) and the loader's ring, which neither the bootloader nor anything else here uses and
/// no start-up code clears.
const FAILURES: usize = 0x2002_0C40;
const _: () = assert!(FAILURES + failure::BYTES <= 0x2002_1000, "it ends where RING begins");

/// The record. Whoever calls this lets go of it before anyone else does.
#[inline(always)]
pub fn failures() -> &'static mut Recorder {
    // SAFETY: aligned RAMX that nothing else uses, whole numbers for which every content is a
    // value; there is one thread and no interrupt, and no reference is held across a call.
    unsafe { &mut *(FAILURES as *mut Recorder) }
}

/// The chip, as the firmware's commands see it.
pub struct Chip;

impl Hardware for Chip {
    fn set_reset_keep(&mut self, value: u8) {
        GLOB_RESET_KEEP.write(value);
    }

    fn failures(&mut self) -> &mut Recorder {
        failures()
    }

    fn reset(&mut self) {
        failures().place(PLACE_RESTART);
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

    #[inline(never)]
    fn wait_ms(&mut self, milliseconds: u32) {
        wait_ms(milliseconds);
    }

    fn read_ports(&mut self) -> [u32; 4] {
        [PA_PIN.read(), PB_PIN.read(), PA_DIR.read(), PB_DIR.read()]
    }

    fn read_usb3(&mut self) -> [u32; 8] {
        USBSS_READ.map(|offset| Reg::<u32>::at(USBSS + offset).read())
    }

    fn flash_exchange(&mut self, out: &[u8], into: &mut [u8]) {
        flash_exchange(out, into);
    }

    fn listen_while_fpga_starts(&mut self, heard: &mut Heard) {
        listen_while_fpga_starts(heard);
    }

    fn hspi_start(&mut self, config: Config) {
        hspi_start(config);
    }

    fn hspi_stop(&mut self) {
        hspi_stop();
    }

    fn hspi_registers(&mut self) -> Registers {
        hspi_registers()
    }

    fn hspi_write(&mut self, register: Register, value: u32) {
        hspi_write(register, value);
    }

    fn hspi_credit(&mut self, within_ms: u32) -> Frame {
        hspi_credit(within_ms)
    }

    fn hspi_burst(&mut self, credits: u8, within_ms: u32) -> Burst {
        hspi_burst(credits, within_ms)
    }

    fn hspi_put(&mut self, at: u16, words: &[u32]) {
        hspi_put(at, words);
    }

    fn hspi_send(&mut self, user: u32, words: u16) -> Sent {
        hspi_send(user, words)
    }

    fn hspi_buffer(&mut self, buffer: u8, offset: u16, into: &mut [u8]) {
        hspi_buffer(buffer, offset, into);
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
