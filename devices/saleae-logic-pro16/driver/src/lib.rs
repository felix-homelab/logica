//! Logica's Saleae Logic Pro 16 driver: identification and an in-progress D0 capture path.
//!
//! The device is recognised from the standard USB descriptors: vendor id, product id and the
//! product string, which are facts in `logica-saleae-logic-pro16-protocol`. The capabilities are
//! the figures Saleae publishes for the hardware (16 channels and the digital rate list); they
//! describe the device, not what this driver can do.
//!
//! `configure` accepts D0 at 6.25 MS/s in Stream mode; other settings return the reason before
//! any hardware command is sent. The driver reads the bitstream and firmware from the installed
//! Logic 2 (ADR 0014), runs the session, configuration and start, and decodes the digital stream.
//! The capture start and stream are not verified on hardware: the application's live-pair traffic
//! is the remaining unknown. The analyser list marks the device "In progress" (see
//! `../README.md` and `../docs/PROTOCOL.md`).
//!
//! The crate is registered with the engine when it looks for USB analysers: the device appears
//! in `device.list`, `device.connect` succeeds, and `device.configure` accepts D0 or returns
//! the reason for other settings.

#![forbid(unsafe_code)]

pub mod adapter;
pub mod capture;
pub mod driver;
pub mod loader;
pub mod session;

pub use adapter::SaleaeLogicPro16EngineDriver;
pub use driver::SaleaeLogicPro16;
