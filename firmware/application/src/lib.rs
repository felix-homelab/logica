//! Logica's own firmware for the WCH CH569 in the FNIRSI DLA-16/32 Plus (`README.md`).
//! **A skeleton; it runs on one DLA-32 Plus since 2026-12-14.** It starts under our bootloader, answers on
//! USB 3 or USB 2, says what it is, switches the FPGA's supply and goes back to the bootloader when
//! asked. It cannot capture.
//!
//! This library is everything that does not touch a register: what the firmware says about
//! itself ([`identity`]), the FPGA's supply ([`fpga`]), the lines to the FPGA ([`lines`]), which USB link it is on ([`link`]), frames from the FPGA ([`hspi`]), the counts of a relay ([`ring`]) and the commands
//! ([`commands`]). The chip is behind [`Hardware`], so
//! all of it is tested on the computer. The program next to it (`main.rs` and its modules) is
//! the start-up code, the registers and the USB 2 device, and is only built for the chip.
#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

#[cfg(feature = "bench-hang")]
pub mod bench;
pub mod bus;
pub mod commands;
pub mod design;
pub mod events;
pub mod failure;
pub mod fpga;
pub mod hspi;
pub mod identity;
pub mod lines;
pub mod link;
pub mod load;
pub mod names;
pub mod ring;
pub mod serial;
pub mod stall;
pub mod usb2_events;
pub mod usb3;
pub mod usb3_control;

/// What the commands need from the chip.
pub trait Hardware {
    /// Sets the byte that only a power-on reset clears (`R8_GLOB_RESET_KEEP`). The bootloader
    /// reads it at the next start.
    fn set_reset_keep(&mut self, value: u8);
    /// Restarts the chip. On the chip this does not return.
    fn reset(&mut self);
    /// Switches the FPGA's supply. On: the supply, then the lines the MCU drives towards the
    /// FPGA. Off: those lines let go first, so that nothing feeds an FPGA without supply.
    fn set_fpga_supply(&mut self, on: bool);
    /// Waits at least this long. The watchdog is fed meanwhile.
    fn wait_ms(&mut self, milliseconds: u32);
    /// The levels at the pins of ports A and B, then which of them the MCU drives.
    fn read_ports(&mut self) -> [u32; 4];
    /// Eight registers of the USB 3 block as they read: link configuration, link control,
    /// link interrupt enables, link interrupt flags, link status, USB control, USB status and
    /// the endpoint enables. Reading changes nothing.
    /// Fifteen counts of a traced stream (#356); a stand-in has none.
    fn read_trace(&mut self, _page: u8) -> [u32; 15] {
        [0; 15]
    }
    fn read_usb3(&mut self) -> [u32; 8];
    /// Sets one line to the FPGA. The caller has checked that it may ([`lines::Setting::check`]).
    fn set_line(&mut self, setting: lines::Setting);
    /// One exchange with the flash U38 as its master: selects it, sends `out`, fills `into`,
    /// releases it and lets go of the bus. Only while the FPGA has no supply.
    fn flash_exchange(&mut self, out: &[u8], into: &mut [u8]);
    /// Switches the FPGA's supply on and listens on the flash's bus while the FPGA starts,
    /// driving nothing on it. Ends with the supply on as [`Hardware::set_fpga_supply`] leaves it.
    fn listen_while_fpga_starts(&mut self, heard: &mut bus::Heard);
    /// Switches the HSPI block on to receive: the pins, the two configuration bytes, the two
    /// receive buffers, numbers and flags cleared, no interrupt. From then on the chip
    /// drives its clock towards the FPGA. Only while the FPGA has its supply.
    fn hspi_start(&mut self, config: hspi::Config);
    /// Switches the HSPI block off; the lines to the FPGA are plain port pins again.
    fn hspi_stop(&mut self);
    /// The HSPI block's registers as they read. Reading changes nothing.
    fn hspi_registers(&mut self) -> hspi::Registers;
    /// Writes one register of the HSPI block. The caller has cleaned the value
    /// ([`hspi::Register::clean`]).
    fn hspi_write(&mut self, register: hspi::Register, value: u32);
    /// Changes the level of the credit line, which asks the FPGA for one frame, and waits
    /// until the block says that a frame was received, at most this long. Clears the
    /// block's flags afterwards. The watchdog is fed meanwhile.
    fn hspi_credit(&mut self, within_ms: u32) -> hspi::Frame;
    /// Changes the level of the credit line this many times, which asks the FPGA for as
    /// many frames back to back, and counts the frames the block reports
    /// ([`hspi::Burst::frame`]) until all came or none came for this long. The watchdog is
    /// fed meanwhile.
    fn hspi_burst(&mut self, credits: u8, within_ms: u32) -> hspi::Burst;
    /// Copies from a receive buffer (0 or 1). The caller keeps within [`hspi::BUFFER_BYTES`].
    fn hspi_buffer(&mut self, buffer: u8, offset: u16, into: &mut [u8]);
    /// Writes words into the send buffer from word `at`. The caller keeps within
    /// [`hspi::SEND_BUFFER_WORDS`].
    fn hspi_put(&mut self, at: u16, words: &[u32]);
    /// Sends one frame to the FPGA with these free bits (the low 26) and the first `words`
    /// words of the send buffer (1 to [`hspi::SEND_BUFFER_WORDS`]), and waits until the block
    /// says it went, at most [`hspi::SEND_WAIT_MS`]. The block is on.
    fn hspi_send(&mut self, user: u32, words: u16) -> hspi::Sent;
    /// The record of a failure of the USB 3 link and what it is made of ([`failure`]).
    fn failures(&mut self) -> &mut failure::Recorder;
    /// Never goes on and never feeds the watchdog ([`bench`], a bench build only).
    #[cfg(feature = "bench-hang")]
    fn hang(&mut self) {
        loop {
            core::hint::spin_loop();
        }
    }
}
