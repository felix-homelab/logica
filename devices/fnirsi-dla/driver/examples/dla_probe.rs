//! Prints what a connected DLA reports, without opening a capture or switching an output on.
//!
//! ```text
//! cargo run -p logica-fnirsi-dla --example dla_probe
//! ```
//!
//! It sends the three identification packets and reads the USB serial. It does not open the
//! device, start a capture or touch the PWM outputs, so it is safe on a connected analyser.

use std::process::ExitCode;

use logica_device::usb::NusbTransport;
use logica_device::{DeviceError, UsbDriver};
use logica_fnirsi_dla::FnirsiDla;

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{}", error.0);
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), DeviceError> {
    let mut transport = NusbTransport::open(0x1a86, 0x5537)?
        .ok_or_else(|| DeviceError::new("No FNIRSI DLA is connected."))?;
    let info = FnirsiDla
        .probe(&mut transport)?
        .ok_or_else(|| DeviceError::new("The device did not identify as a FNIRSI DLA."))?;
    println!("{}", info.model);
    println!("  id:       {}", info.id);
    println!("  serial:   {:?}", info.serial);
    println!("  firmware: {:?}", info.firmware);
    println!("  port:     {:?}", info.port);
    println!("  link:     {:?}", info.link_speed);
    println!("  channels: {}", info.channels);
    Ok(())
}
