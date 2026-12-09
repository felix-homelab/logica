//! The bootloader for the WCH CH569 in the FNIRSI DLA-16/32 Plus (`firmware/bootloader/DESIGN.md`).
//! **Experimental.** It runs on one DLA-32 Plus since 2026-12-09 (`README.md`, "On a device").
//!
//! This library is everything that does not touch a register: the commit records ([`record`]),
//! when the application is started ([`boot`]), the commands ([`commands`]) and what is answered
//! on the control endpoint ([`usb`]). The chip is behind [`Hardware`], so all of it is tested on
//! the computer against a simulated flash, with the power cut at every write. The program next
//! to it (`main.rs` and its modules) is the start-up code, the registers and the USB 2 device,
//! and is only built for the chip.
#![cfg_attr(not(any(test, feature = "sim")), no_std)]
#![forbid(unsafe_code)]

pub mod boot;
pub mod commands;
pub mod flash;
pub mod layout;
pub mod record;
pub mod usb;

/// The two flashes on the computer. Behind a feature so that the host's tests can run the
/// commands for real (`devices/fnirsi-dla`); the image for the chip never has it.
#[cfg(any(test, feature = "sim"))]
pub mod sim;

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

/// The two flash memories on the board.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Memory {
    /// The CH569's code flash. Addresses are those the running code sees, from 0.
    Code,
    /// U38, the SPI flash that holds the FPGA image.
    Fpga,
}

/// What the bootloader needs from the chip. Both memories are erased in 4 KiB sectors and
/// programmed inside 256-byte pages; the code flash is read and written in whole 32-bit words,
/// so every address and length here is a multiple of 4.
pub trait Hardware {
    /// Reads `bytes.len()` bytes from `address`.
    fn read(&mut self, memory: Memory, address: u32, bytes: &mut [u8]) -> Result<(), FlashError>;
    /// Erases the 4 KiB sector that holds `address`.
    fn erase_sector(&mut self, memory: Memory, address: u32) -> Result<(), FlashError>;
    /// Programs `bytes` from `address`, inside one page. Flash only goes from 1 to 0 until it
    /// is erased.
    fn program(&mut self, memory: Memory, address: u32, bytes: &[u8]) -> Result<(), FlashError>;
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
