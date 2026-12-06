//! Traces every completion of a minimal saleae session: token, first two commands.

use std::time::Duration;

use logica_device::Transport;
use logica_device::usb::NusbTransport;
use logica_saleae_logic_pro16::SaleaeLogicPro16;
use logica_saleae_logic_pro16_protocol as protocol;

fn trace(t: &mut NusbTransport, n: usize, tag: &str) {
    for _ in 0..n {
        match t.reap(Duration::from_secs(5)) {
            Ok(Some(d)) => {
                println!("{tag}: id {} len {} {:02x?}", d.id, d.data.len(), &d.data[..d.data.len().min(8)])
            }
            Ok(None) => {
                println!("{tag}: none");
                return;
            }
            Err(e) => {
                println!("{tag}: error {e}");
                return;
            }
        }
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let Some(mut t) = NusbTransport::open(0x21a9, 0x1006)? else {
        println!("no device");
        return Ok(());
    };
    match logica_device::UsbDriver::probe(&SaleaeLogicPro16, &mut t) {
        Ok(info) => println!("probe: {}", info.map_or_else(|| "not ours".into(), |i| i.model)),
        Err(e) => println!("probe: {e}"),
    }
    let token = 0x1122_3344u32;
    let command = protocol::token_command(token, 0x82);
    let a = t.submit_bulk_in(0x81, 1024)?;
    println!("IN A id {a}");
    let tok = t.submit_bulk_out(0x01, command.to_vec())?;
    println!("token out id {tok}");
    std::thread::sleep(Duration::from_millis(80));
    let mut first = protocol::HANDSHAKE[0].0.to_vec();
    protocol::encode_command(&mut first, token, false);
    let c1 = t.submit_bulk_out(0x01, first)?;
    println!("cmd1 out id {c1}");
    let b = t.submit_bulk_in(0x81, 1024)?;
    println!("IN B id {b}");
    trace(&mut t, 4, "after cmd1");
    let key2 = protocol::key_update(protocol::key_update(token));
    let mut second = protocol::HANDSHAKE[1].0.to_vec();
    protocol::encode_command(&mut second, key2, false);
    let c2 = t.submit_bulk_out(0x01, second)?;
    println!("cmd2 out id {c2}");
    let c = t.submit_bulk_in(0x81, 1024)?;
    println!("IN C id {c}");
    trace(&mut t, 4, "after cmd2");
    Ok(())
}
