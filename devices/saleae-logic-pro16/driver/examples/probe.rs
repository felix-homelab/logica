//! Reads a connected Logic Pro 16's descriptors through the engine's USB transport.
//!
//! `cargo run -p logica-saleae-logic-pro16 --example probe`
//!
//! It only reads standard descriptors; no device command is sent. That is why it also works
//! while the device's command channel is unresponsive.

use logica_device::UsbDriver;
use logica_device::usb::NusbTransport;
use logica_saleae_logic_pro16::SaleaeLogicPro16;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let filter = SaleaeLogicPro16.filters()[0];
    let Some(mut transport) = NusbTransport::open(filter.vendor_id, filter.product_id.unwrap_or_default())?
    else {
        println!("No Saleae Logic Pro 16 is connected.");
        return Ok(());
    };
    match SaleaeLogicPro16.probe(&mut transport)? {
        Some(info) => {
            println!("{} (driver {}, id {})", info.model, info.driver, info.id);
            println!("  serial {:?}, link {:?}, {} channels", info.serial, info.link_speed, info.channels);
            let capabilities = logica_saleae_logic_pro16::driver::capabilities();
            println!(
                "  {} channels, {} digital rates, modes {:?}",
                capabilities.channels.len(),
                capabilities.rates_hz.len(),
                capabilities.modes
            );
        }
        None => println!("A device answered but did not identify as a Logic Pro 16."),
    }
    Ok(())
}
