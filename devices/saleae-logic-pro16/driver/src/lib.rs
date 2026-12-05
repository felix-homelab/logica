//! Logica's Saleae Logic Pro 16 driver: identification now, capture once the protocol is known.
//!
//! The device is recognised from the standard USB descriptors: vendor id, product id and the
//! product string, which are facts in `logica-saleae-logic-pro16-protocol`. The capabilities are
//! the figures Saleae publishes for the hardware (16 channels and the digital rate list); they
//! describe the device, not what this driver can do.
//!
//! `configure` refuses every capture, and says why: the driver does not implement the device's
//! session and stream yet, the bitstream decision (ADR 0014) allows reading the image from the
//! installed Logic 2, and the digital-only stream is decoded (see `../README.md` and
//! `../docs/PROTOCOL.md`). Refusing in `configure` means the refusal
//! comes before any hardware command is sent: the device is listed, and starting a capture says
//! exactly what is missing instead of doing something half-known.
//!
//! The crate is registered with the engine when it looks for USB analysers: the device appears
//! in `device.list`, `device.connect` succeeds, and `device.configure` returns the refusal.

#![forbid(unsafe_code)]

pub mod adapter;
pub mod capture;
pub mod driver;
pub mod loader;
pub mod session;

pub use adapter::SaleaeLogicPro16EngineDriver;
pub use driver::SaleaeLogicPro16;
