//! The bootloader for the WCH CH569 in the FNIRSI DLA-16/32 Plus (`firmware/bootloader/DESIGN.md`).
//! **It has never run on a device and is not for installing.**
//!
//! This library is everything that does not touch a register: the commit records ([`record`]),
//! when the application is started ([`boot`]), the commands ([`commands`]) and what is answered
//! on the control endpoint ([`usb`]). The chip is behind [`Hardware`], so all of it is tested on
//! the computer against a simulated flash, with the power cut at every write. The program next
//! to it (`main.rs` and its modules) is the start-up code, the registers and the USB 2 device,
//! and is only built for the chip.
#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

pub mod boot;
pub mod commands;
pub mod flash;
pub mod layout;
pub mod record;
pub mod usb;

#[cfg(test)]
mod sim;

/// A flash operation did not work. The chip gives no more than that: it was busy for too long,
/// or the flash cannot be reached at the moment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FlashError;

/// Why the chip started, from the two low bits of `R8_RST_BOOT_STAT`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResetCause {
    Software,
    PowerOn,
    Watchdog,
    ResetPin,
}

/// What the bootloader needs from the chip. Addresses are code flash addresses as the running
/// code sees them, from 0. The flash is read and written in whole 32-bit words: addresses and
/// lengths are multiples of 4.
pub trait Hardware {
    /// Reads `bytes.len()` bytes from `address`.
    fn flash_read(&mut self, address: u32, bytes: &mut [u8]) -> Result<(), FlashError>;
    /// Erases the 4 KiB sector that holds `address`.
    fn flash_erase_sector(&mut self, address: u32) -> Result<(), FlashError>;
    /// Programs `bytes` from `address`. Flash only goes from 1 to 0 until it is erased.
    fn flash_write(&mut self, address: u32, bytes: &[u8]) -> Result<(), FlashError>;
    /// Why the chip started this time.
    fn reset_cause(&mut self) -> ResetCause;
    /// The byte that only a power-on reset clears (`R8_GLOB_RESET_KEEP`).
    fn reset_keep(&mut self) -> u8;
    /// Sets that byte.
    fn set_reset_keep(&mut self, value: u8);
    /// Starts the watchdog: the chip resets unless the application feeds it.
    fn start_watchdog(&mut self);
    /// Restarts the chip. On the chip this does not return.
    fn reset(&mut self);
}
