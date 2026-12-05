//! Checks the transport's bulk endpoints step by step with the real session bytes.

use std::time::{Duration, Instant};

use logica_device::Transport;
use logica_device::usb::NusbTransport;
use logica_saleae_logic_pro16_protocol as protocol;

fn step(t: &mut NusbTransport, name: &str, out: u64, wait: bool) {
    let mut n = 0;
    while n < 2 {
        match t.reap(Duration::from_secs(2)) {
            Ok(Some(d)) => {
                println!("{name}: reaped id {} (wanted {out}) len {}", d.id, d.data.len());
                return;
            }
            Ok(None) => {
                println!("{name}: none");
                n += 1;
            }
            Err(e) => {
                println!("{name}: error {e}");
                return;
            }
        }
        if !wait {
            return;
        }
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let Some(mut t) = NusbTransport::open(0x21a9, 0x1006)? else {
        println!("no device");
        return Ok(());
    };
    let token = 0x1122_3344u32;
    let command = protocol::token_command(0x1122_3344, 0x82);
    println!("token {}", command.iter().map(|b| format!("{b:02x}")).collect::<Vec<_>>().join(" "));
    t.submit_bulk_out(0x01, command.to_vec())?;
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(10) {
        match t.reap(Duration::from_millis(500)) {
            Ok(Some(d)) => {
                println!("token out: reaped id {} len {}", d.id, d.data.len());
                break;
            }
            Ok(None) => {}
            Err(e) => {
                println!("token out: error {e}");
                break;
            }
        }
    }
    if start.elapsed() >= Duration::from_secs(10) {
        println!("token out: no completion in 10 s");
    }
    std::thread::sleep(Duration::from_millis(30));
    let mut first = protocol::HANDSHAKE[0].0.to_vec();
    protocol::encode_command(&mut first, token, false);
    let id = t.submit_bulk_out(0x01, first)?;
    step(&mut t, "cmd1 out", id, true);
    std::thread::sleep(Duration::from_millis(50));
    let id = t.submit_bulk_in(0x81, 1)?;
    step(&mut t, "cmd1 in", id, true);
    Ok(())
}
