//! The FNIRSI DLA-16/32 Plus wire protocol: the FPGA frames ([`wire`]) and the MCU's application
//! packets ([`mcu`]). The facts are in `devices/fnirsi-dla/docs/PROTOCOL.md`.
//!
//! This crate is only data layout and checksums, with no USB and no engine types, so the host
//! driver and, later, the firmware in this repository can share one definition.

pub mod mcu;
pub mod wire;
