//! Prints what a connected DLA reports, as the engine would list it, without opening a capture
//! or switching an output on.
//!
//! ```text
//! cargo run -p logica-fnirsi-dla --example dla_probe
//! ```
//!
//! It sends the identification packets and reads the USB serial. It does not start a capture,
//! touch the PWM outputs or write anything, so it is safe on a connected analyser. An analyser
//! that waits in our bootloader, or one that cannot be opened, is printed with the reason.

use std::process::ExitCode;

use logica_device::VirtualDriver;
use logica_fnirsi_dla::FnirsiDlaEngineDriver;

fn main() -> ExitCode {
    let found = FnirsiDlaEngineDriver.enumerate();
    if found.is_empty() {
        eprintln!("No FNIRSI DLA is connected.");
        return ExitCode::FAILURE;
    }
    for info in found {
        println!("{}", info.model);
        println!("  id:       {}", info.id);
        println!("  serial:   {:?}", info.serial);
        println!("  firmware: {:?}", info.firmware);
        println!("  port:     {:?}", info.port);
        println!("  link:     {:?}", info.link_speed);
        println!("  channels: {}", info.channels);
        if let Some(problem) = info.problem {
            println!("  problem:  {problem}");
        }
        if let Some(waiting) = info.waiting {
            println!("  waiting:  {waiting}");
        }
    }
    ExitCode::SUCCESS
}
