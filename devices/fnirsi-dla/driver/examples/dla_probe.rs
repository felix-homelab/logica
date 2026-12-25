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
//!
//! For an analyser that runs Logica's firmware it also says how the firmware relays: until it is
//! stopped, or with a count. Both firmwares of this kind say 0.2.0; the describe reply's
//! capability bit tells them apart.

use std::process::ExitCode;

use logica_device::VirtualDriver;
use logica_fnirsi_dla::FnirsiDlaEngineDriver;
use logica_fnirsi_dla::boot::UsbLink;
use logica_fnirsi_dla::find;
use logica_fnirsi_dla::ours::Firmware;

/// How our firmware relays, asked of it directly: the list does not say.
fn relay() -> Option<String> {
    let transport = find::open_only().ok()??;
    let firmware = Firmware::identify(UsbLink::new(transport)).ok()?;
    let count = if firmware.relays_until_stopped() {
        "until stopped"
    } else {
        "with a count, at most 4,294,967,295 packets in one run"
    };
    let path = if firmware.relays_on_short_path() { ", short path" } else { "" };
    let design = if firmware.asks_design() { "; asks the design for its report" } else { "" };
    Some(format!("{count}{path}{design}"))
}

fn main() -> ExitCode {
    if let Err(error) = find::only() {
        eprintln!("{}", error.0);
        return ExitCode::FAILURE;
    }
    let found = FnirsiDlaEngineDriver.enumerate();
    if found.is_empty() {
        eprintln!("No FNIRSI DLA is connected.");
        return ExitCode::FAILURE;
    }
    for info in found {
        println!("{}", info.model);
        println!("  id:       {}", info.id);
        // not the number itself: what this prints is meant to be shared
        println!("  serial:   {}", if info.serial.is_some() { "reported" } else { "none" });
        println!("  firmware: {:?}", info.firmware);
        println!("  port:     {:?}", info.port);
        println!("  link:     {:?}", info.link_speed);
        println!("  channels: {}", info.channels);
        if info.firmware.as_deref().is_some_and(|firmware| firmware.starts_with("Logica "))
            && let Some(relay) = relay()
        {
            println!("  relay:    {relay}");
        }
        if let Some(problem) = info.problem {
            println!("  problem:  {problem}");
        }
        if let Some(waiting) = info.waiting {
            println!("  waiting:  {waiting}");
        }
    }
    ExitCode::SUCCESS
}
