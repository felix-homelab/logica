//! The skeleton of a bootloader for the WCH CH569 in the FNIRSI DLA-16/32 Plus, written to find
//! out whether one in Rust fits the 4 KiB the board's flash layout leaves for it
//! (`firmware/bootloader-research.md`). **It is a size trial. It has never run on a device and is
//! not for installing.**
//!
//! This library is everything that does not touch a register: when the application is started
//! ([`loader::should_start_application`]), the update commands ([`loader::Loader`]) and what is
//! answered on the control endpoint ([`usb::control`]). The chip is behind [`Hardware`], so all of
//! it is tested on the computer against a simulated flash. The program next to it (`main.rs` and
//! its modules) is the start-up code, the registers and the USB 2 device, and is only built for
//! the chip.
#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

pub mod layout;
pub mod loader;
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
/// code sees them, from 0; flash is read and written in 32-bit little-endian words.
pub trait Hardware {
    /// Reads `words.len()` words from `address`.
    fn flash_read(&mut self, address: u32, words: &mut [u32]) -> Result<(), FlashError>;
    /// Erases the 4 KiB sector that holds `address`.
    fn flash_erase_sector(&mut self, address: u32) -> Result<(), FlashError>;
    /// Programs `words` from `address`. Flash only goes from 1 to 0 until it is erased.
    fn flash_write(&mut self, address: u32, words: &[u32]) -> Result<(), FlashError>;
    /// Why the chip started this time.
    fn reset_cause(&mut self) -> ResetCause;
    /// Restarts the chip. On the chip this does not return.
    fn reset(&mut self);
}
