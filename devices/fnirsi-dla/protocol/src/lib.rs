//! The FNIRSI DLA-16/32 Plus wire protocol: the FPGA frames ([`wire`]) and the MCU's application
//! packets ([`mcu`]). The facts are in `devices/fnirsi-dla/docs/PROTOCOL.md`.
//!
//! [`boot`] is the command set of our own bootloader (`firmware/bootloader`) and [`ours`] that of
//! our own MCU firmware (`firmware/application`); both use `core` only.
//!
//! [`design`] is what a capture design reports about itself over the link.
//!
//! [`packed`] is the sample stream our own gateware sends (`gateware/`), compressed and in
//! counted, checked blocks.
//!
//! [`package`] is the file that holds our MCU firmware and our FPGA design, for an update.
//!
//! [`trigger`] is the reference for the trigger of our own capture design.
//!
//! This crate is only data layout and checksums, with no USB and no engine types, so the host
//! driver and, later, the firmware in this repository can share one definition.

pub mod bench;
pub mod boot;
pub mod design;
pub mod failure;
pub mod fpga;
pub mod mcu;
pub mod ours;
pub mod package;
pub mod packed;
pub mod settings;
pub mod trigger;
pub mod wire;
