//! Checks the transport's bulk endpoints with the real token and first handshake command.

use std::time::Duration;

use logica_device::Transport;
use logica_device::usb::NusbTransport;
use logica_saleae_logic_pro16_protocol as protocol;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let Some(mut t) = NusbTransport::open(0x21a9, 0x1006)? else {
        println!("no device");
        return Ok(());
    };
    let token = 0x1122_3344u32;
    let command = protocol::token_command(token, 0x82);
    println!("token {}", command.iter().map(|b| format!("{b:02x}")).collect::<Vec<_>>().join(" "));
    t.submit_bulk_out(0x01, command.to_vec())?;
    std::thread::sleep(Duration::from_millis(80));
    let mut first = protocol::HANDSHAKE[0].0.to_vec();
    protocol::encode_command(&mut first, token, false);
    let out = t.submit_bulk_out(0x01, first)?;
    let mut got_out = false;
    while !got_out {
        match t.reap(Duration::from_secs(2)) {
            Ok(Some(d)) => {
                println!("out id {} len {}", d.id, d.data.len());
                if d.id == out {
                    got_out = true;
                }
            }
            Ok(None) => println!("out: none"),
            Err(e) => {
                println!("out: error {e}");
                break;
            }
        }
    }
    let inp = t.submit_bulk_in(0x81, 1024)?;
    loop {
        match t.reap(Duration::from_secs(2)) {
            Ok(Some(d)) => {
                println!(
                    "in id {} len {} data {}",
                    d.id,
                    d.data.len(),
                    d.data.iter().map(|b| format!("{b:02x}")).collect::<Vec<_>>().join(" ")
                );
                if d.id == inp {
                    break;
                }
            }
            Ok(None) => {
                println!("in: none");
                break;
            }
            Err(e) => {
                println!("in: error {e}");
                break;
            }
        }
    }
    Ok(())
}
