//! The FNIRSI DLA-16/32 Plus driver (`docs/development/drivers.md`).
//!
//! [`FnirsiDla`] drives the device through a `logica_device::Transport`: identification, setup,
//! trigger, buffer and stream capture, and the PWM outputs. [`FnirsiDlaEngineDriver`] offers it to
//! the engine. The wire format is in the `logica-fnirsi-dla-protocol` crate, re-exported here as
//! [`wire`] and [`mcu`]. Protocol facts are in `devices/fnirsi-dla/docs/PROTOCOL.md`, provenance in
//! `PROVENANCE.md` and the first USB findings in `usb-spike.md` next to it.
//!
//! [`boot`] is the host side of our own bootloader's update protocol, and [`firmware`] the update
//! of an analyser that waits in that bootloader, from FNIRSI's firmware file or a package of ours
//! (ADR 0016, ADR 0019). The standalone flasher (`examples/dla_boot.rs`) uses `boot` directly. [`ours`] is the host side of
//! our own MCU firmware; the bench tool `examples/dla_fw.rs` uses it, and [`capture`] captures
//! with it and a capture design of ours in the FPGA, on USB 3; [`outputs`] sets that design's PWM
//! outputs, and [`threshold`] its input threshold in volts once a design can say it. [`find`]
//! tells a DLA from other devices with its USB ID before one is opened.

pub mod adapter;
pub mod boot;
pub mod capture;
pub mod design;
pub mod driver;
pub mod failure;
pub mod find;
pub mod firmware;
pub mod gaps;
pub mod ours;
pub mod outputs;
pub mod recover;
pub mod sent;
pub mod setup;
pub mod tally;
pub mod tell;
pub mod threshold;
pub mod trigger;
pub mod why;

pub use logica_fnirsi_dla_protocol::bench as bench_wire;
pub use logica_fnirsi_dla_protocol::boot as boot_wire;
pub use logica_fnirsi_dla_protocol::failure as failure_wire;
pub use logica_fnirsi_dla_protocol::fpga as fpga_wire;
pub use logica_fnirsi_dla_protocol::ours as ours_wire;
pub use logica_fnirsi_dla_protocol::package as package_wire;
pub use logica_fnirsi_dla_protocol::{mcu, wire};

pub use adapter::FnirsiDlaEngineDriver;
pub use driver::FnirsiDla;
