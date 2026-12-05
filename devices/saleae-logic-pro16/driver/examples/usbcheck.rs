//! Checks the engine's USB transport bulk endpoints against the device.

use std::time::Duration;

use logica_device::Transport;
use logica_device::usb::NusbTransport;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let Some(mut t) = NusbTransport::open(0x21a9, 0x1006)? else {
        println!("no device");
        return Ok(());
    };
    let out = t.submit_bulk_out(0x01, vec![0xaa, 0xbb, 0xcc, 0xdd, 0xee]);
    println!("out submit: {out:?}");
    let inp = t.submit_bulk_in(0x81, 5);
    println!("in submit: {inp:?}");
    for _ in 0..2 {
        match t.reap(Duration::from_secs(2)) {
            Ok(Some(done)) => println!("reap: id {} len {}", done.id, done.data.len()),
            Ok(None) => println!("reap: none"),
            Err(e) => println!("reap error: {e}"),
        }
    }
    Ok(())
}
