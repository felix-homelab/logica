//! Identification, commands and replies.

use std::time::Duration;

use logica_device::{ControlRequest, DeviceError, DeviceInfo, TransferDone, Transport};
use logica_weact_la_protocol::{
    COMMAND_OUT, Command, Link, PRODUCT_ID, REPLY_IN, ReplyError, VENDOR_ID, version,
};

/// Longest wait for a command to be taken or answered.
pub(crate) const ANSWER: Duration = Duration::from_secs(1);
/// How long an endpoint must be quiet to count as empty.
const QUIET: Duration = Duration::from_millis(20);
/// The most transfers thrown away before the device counts as not stopping.
const MOST_STALE: usize = 64;
/// A buffer of whole packets on either link.
pub(crate) const REPLY_BUFFER: usize = 1024;

/// What the device says it is, asked with standard requests until its names are known to be
/// right; `None` for any other device, which gets nothing else from us.
pub(crate) fn identify(transport: &mut dyn Transport) -> Result<Option<(DeviceInfo, Link)>, DeviceError> {
    let descriptor = get_descriptor(transport, 0x0100, 0, 18)?;
    let &[18, 1, bcd_low, bcd_high, _, _, _, _, v0, v1, p0, p1, _, _, maker, product, serial, _] =
        descriptor.as_slice()
    else {
        return Err(DeviceError::new("The USB device's descriptor is cut short or damaged."));
    };
    if u16::from_le_bytes([v0, v1]) != VENDOR_ID || u16::from_le_bytes([p0, p1]) != PRODUCT_ID {
        return Ok(None);
    }
    let maker = text(transport, maker)?;
    let product = text(transport, product)?;
    if !super::is_this_analyser(maker.as_deref(), product.as_deref()) {
        return Ok(None);
    }
    let link = Link::from_bcd_usb(u16::from_le_bytes([bcd_low, bcd_high])).ok_or_else(|| {
        DeviceError::new(
            "The analyser reports a USB version that is neither 2 nor 3, so its rates are unknown.",
        )
    })?;
    let serial = text(transport, serial)?;

    drain(transport, REPLY_IN)?;
    let reply = ask(transport, Command::Version)?;
    let firmware = version(&reply).map_err(|e| refused(Command::Version, e))?;
    let port = transport.port_path();
    let id = serial.clone().or_else(|| port.clone()).unwrap_or_default();
    let speed = match link {
        Link::HighSpeed => "480 Mbit/s",
        Link::SuperSpeed => "5 Gbit/s",
    };
    let info = DeviceInfo {
        id: format!("{}/{id}", super::ID),
        driver: super::ID.into(),
        model: super::NAME.into(),
        serial,
        firmware: Some(firmware.software.to_string()),
        port,
        link_speed: transport.link_speed().or_else(|| Some(speed.into())),
        channels: super::CHANNELS,
        updatable: false,
        problem: None,
        waiting: None,
        needs_firmware: false,
    };
    Ok(Some((info, link)))
}

fn get_descriptor(
    transport: &mut dyn Transport,
    value: u16,
    index: u16,
    len: usize,
) -> Result<Vec<u8>, DeviceError> {
    let request = ControlRequest { request_type: 0x80, request: 0x06, value, index };
    transport.control_in(request, len, ANSWER)
}

/// The string descriptor `index` in US English; `None` when the device has none.
fn text(transport: &mut dyn Transport, index: u8) -> Result<Option<String>, DeviceError> {
    if index == 0 {
        return Ok(None);
    }
    let data = get_descriptor(transport, 0x0300 | u16::from(index), 0x0409, 255)?;
    let [length, 3, rest @ ..] = data.as_slice() else {
        return Err(DeviceError::new("The USB device's name is cut short or damaged."));
    };
    let units = rest
        .get(..usize::from(*length).saturating_sub(2))
        .ok_or_else(|| DeviceError::new("The USB device's name is cut short or damaged."))?;
    let units: Vec<u16> = units.as_chunks::<2>().0.iter().map(|&c| u16::from_le_bytes(c)).collect();
    Ok(Some(String::from_utf16_lossy(&units)))
}

/// Waits for the transfer `id`, the only one that is submitted.
fn finish(transport: &mut dyn Transport, id: u64) -> Result<Option<TransferDone>, DeviceError> {
    match transport.reap(ANSWER)? {
        Some(done) if done.id == id => Ok(Some(done)),
        _ => {
            transport.cancel_all();
            Ok(None)
        }
    }
}

/// Writes a command. This is the only way the driver writes to the device, and [`Command`]
/// cannot express the restart into the bootloader.
pub(crate) fn send(transport: &mut dyn Transport, command: Command) -> Result<(), DeviceError> {
    let id = transport.submit_bulk_out(COMMAND_OUT, command.encode().to_vec())?;
    finish(transport, id)?.ok_or_else(|| {
        DeviceError::new("The analyser did not take a command. Unplug it and plug it in again.")
    })?;
    Ok(())
}

/// Writes a command and reads its reply.
pub(crate) fn ask(transport: &mut dyn Transport, command: Command) -> Result<Vec<u8>, DeviceError> {
    send(transport, command)?;
    let id = transport.submit_bulk_in(REPLY_IN, REPLY_BUFFER)?;
    let done = finish(transport, id)?
        .ok_or_else(|| DeviceError::new("The analyser did not answer. Unplug it and plug it in again."))?;
    Ok(done.data)
}

pub(crate) fn refused(command: Command, error: ReplyError) -> DeviceError {
    DeviceError::new(format!(
        "The analyser's answer to command 0x{:02x} cannot be used: {error}. Unplug it and plug it in again.",
        command.code()
    ))
}

/// Throws away what is left on an IN endpoint.
pub(crate) fn drain(transport: &mut dyn Transport, endpoint: u8) -> Result<(), DeviceError> {
    for _ in 0..MOST_STALE {
        transport.submit_bulk_in(endpoint, REPLY_BUFFER)?;
        if transport.reap(QUIET)?.is_none() {
            transport.cancel_all();
            return Ok(());
        }
    }
    Err(DeviceError::new("The analyser keeps sending. Unplug it and plug it in again."))
}
