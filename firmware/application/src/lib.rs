//! Logica's own firmware for the WCH CH569 in the FNIRSI DLA-16/32 Plus (`README.md`).
//! **A skeleton that has not run on a device.** It starts under our bootloader, answers on
//! USB 2, says what it is and goes back to the bootloader when asked. It cannot capture.
//!
//! This library is everything that does not touch a register: what the firmware says about
//! itself ([`identity`]) and the commands ([`commands`]). The chip is behind [`Hardware`], so
//! all of it is tested on the computer. The program next to it (`main.rs` and its modules) is
//! the start-up code, the registers and the USB 2 device, and is only built for the chip.
#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

pub mod commands;
pub mod identity;

/// What the commands need from the chip.
pub trait Hardware {
    /// Sets the byte that only a power-on reset clears (`R8_GLOB_RESET_KEEP`). The bootloader
    /// reads it at the next start.
    fn set_reset_keep(&mut self, value: u8);
    /// Restarts the chip. On the chip this does not return.
    fn reset(&mut self);
}
