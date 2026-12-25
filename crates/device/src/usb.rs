//! USB transports for drivers (ADR 0003, ADR 0011).
//!
//! Drivers never use nusb directly. The real transport opens the analyser, sets the
//! configuration when the device enumerates unconfigured, and exposes the core
//! [`Transport`] calls. The replay transport answers driver tests from a fixed script; the
//! record transport follows.

pub mod replay;

use std::collections::{HashMap, VecDeque};
use std::fmt::Display;
use std::task::{Context, Poll, Waker};
use std::time::{Duration, Instant};

use crate::{ControlRequest, DeviceError, TransferDone, Transport};
use nusb::MaybeFuture;
use nusb::transfer::{Buffer, Bulk, ControlIn, ControlOut, ControlType, In, Out, Recipient};

/// A bulk transfer that has been submitted and is waiting for its completion.
#[derive(Clone, Copy, Debug)]
struct Pending {
    id: u64,
    kind: Kind,
    endpoint: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    In,
    Out,
}

/// The real USB transport, through nusb, opened with [`UsbDevice::open`].
///
/// Opening the device also performs the S3 finding that it enumerates unconfigured: the
/// transport sends `SET_CONFIGURATION(1)` before claiming interface 0. Completions are
/// returned in submission order; the driver may keep several transfers outstanding on an
/// endpoint.
pub struct NusbTransport {
    device: nusb::Device,
    interface: nusb::Interface,
    ins: HashMap<u8, nusb::Endpoint<Bulk, In>>,
    outs: HashMap<u8, nusb::Endpoint<Bulk, Out>>,
    pending: VecDeque<Pending>,
    next_id: u64,
    port: String,
    location: String,
    speed: Option<&'static str>,
    /// The endpoint of the last transfer that failed.
    failed: Option<u8>,
}

/// Where a device is: its bus and the hub ports, "1/2.3". The port path alone is the same on
/// two buses.
fn location(bus: &str, port: &str) -> String {
    format!("{bus}/{port}")
}

fn port_of(info: &nusb::DeviceInfo) -> String {
    let chain: Vec<String> = info.port_chain().iter().map(|p| p.to_string()).collect();
    chain.join(".")
}

/// A connected device as the computer's own list has it. It is not opened, and nothing is sent to
/// it, before [`UsbDevice::open`].
#[derive(Clone, Debug)]
pub struct UsbDevice(nusb::DeviceInfo);

impl UsbDevice {
    /// Every connected device with this vendor and product id. Chip makers' ids are shared by
    /// products of several makers, so the caller looks at the names before it opens one.
    pub fn list(vendor_id: u16, product_id: u16) -> Result<Vec<Self>, DeviceError> {
        let devices = nusb::list_devices()
            .wait()
            .map_err(|error| failed("The USB devices could not be listed", error))?;
        Ok(devices
            .filter(|device| device.vendor_id() == vendor_id && device.product_id() == product_id)
            .map(Self)
            .collect())
    }

    /// The manufacturer's name, where the computer knows it without asking the device: not on
    /// Windows.
    pub fn manufacturer(&self) -> Option<&str> {
        self.0.manufacturer_string()
    }

    /// The product's name, where the computer knows it without asking the device.
    pub fn product(&self) -> Option<&str> {
        self.0.product_string()
    }

    /// Where it is: its bus and the hub ports, "1/2.3".
    pub fn location(&self) -> String {
        location(self.0.bus_id(), &port_of(&self.0))
    }

    /// Opens it and claims its interface.
    pub fn open(&self) -> Result<NusbTransport, DeviceError> {
        NusbTransport::claim(&self.0)
    }
}

fn failed(context: &str, error: impl Display) -> DeviceError {
    DeviceError::new(format!("{context}: {error}."))
}

impl NusbTransport {
    /// Where this device is ([`UsbDevice::location`]).
    pub fn location(&self) -> &str {
        &self.location
    }

    fn claim(info: &nusb::DeviceInfo) -> Result<Self, DeviceError> {
        let port = port_of(info);
        let location = location(info.bus_id(), &port);
        let speed = info.speed().map(|s| match s {
            nusb::Speed::Low => "1.5 Mbit/s",
            nusb::Speed::Full => "12 Mbit/s",
            nusb::Speed::High => "480 Mbit/s",
            nusb::Speed::Super => "5 Gbit/s",
            _ => "10 Gbit/s",
        });
        let device = info.open().wait().map_err(|error| {
            if error.kind() == nusb::ErrorKind::Unsupported {
                // Windows: the vendor app's installer binds its own (CH375) driver in place of WinUSB
                DeviceError::new(
                    "Another driver is installed for the analyser; Logica needs WinUSB. The FNIRSI app installs its own driver: switch the device back to WinUSB (for example with Zadig) to capture with Logica.",
                )
            } else {
                failed("The analyser could not be opened", error)
            }
        })?;
        if device.active_configuration().is_err() {
            device
                .set_configuration(1)
                .wait()
                .map_err(|error| failed("The analyser could not be configured", error))?;
        }
        // macOS keeps the interface claimed for a moment after the previous owner closes it:
        // a program that reopens the DLA straight away is refused. Retry for about a second.
        let mut last = None;
        let mut claimed = None;
        for attempt in 0..=10 {
            match device.claim_interface(0).wait() {
                Ok(interface) => {
                    claimed = Some(interface);
                    break;
                }
                Err(error) => {
                    last = Some(error);
                    if attempt < 10 {
                        std::thread::sleep(Duration::from_millis(100));
                    }
                }
            }
        }
        let interface = claimed.ok_or_else(|| {
            failed("The analyser interface could not be claimed", last.expect("the claim was tried"))
        })?;
        Ok(Self {
            device,
            interface,
            ins: HashMap::new(),
            outs: HashMap::new(),
            pending: VecDeque::new(),
            next_id: 1,
            port,
            location,
            speed,
            failed: None,
        })
    }

    /// Resets the device over USB, as unplugging it for a moment does without taking its power
    /// away: the computer lets it go and sets it up anew. It has to be found and opened again
    /// afterwards, also when this fails. Not possible on Windows.
    pub fn reset(self) -> Result<(), DeviceError> {
        // it is refused while the interface is claimed, which the endpoints keep it
        let Self { device, interface, ins, outs, .. } = self;
        drop((ins, outs, interface));
        device.reset().wait().map_err(|error| failed("The analyser could not be reset over USB", error))
    }

    fn endpoint_in(&mut self, endpoint: u8) -> Result<&mut nusb::Endpoint<Bulk, In>, DeviceError> {
        if !self.ins.contains_key(&endpoint) {
            let opened = self.interface.endpoint::<Bulk, In>(endpoint).map_err(|error| {
                failed(&format!("The analyser input endpoint 0x{endpoint:02x} could not be opened"), error)
            })?;
            self.ins.insert(endpoint, opened);
        }
        Ok(self.ins.get_mut(&endpoint).expect("inserted just above"))
    }

    fn endpoint_out(&mut self, endpoint: u8) -> Result<&mut nusb::Endpoint<Bulk, Out>, DeviceError> {
        if !self.outs.contains_key(&endpoint) {
            let opened = self.interface.endpoint::<Bulk, Out>(endpoint).map_err(|error| {
                failed(&format!("The analyser output endpoint 0x{endpoint:02x} could not be opened"), error)
            })?;
            self.outs.insert(endpoint, opened);
        }
        Ok(self.outs.get_mut(&endpoint).expect("inserted just above"))
    }

    /// The next completion of `p`'s endpoint within `wait`; a zero wait only looks.
    fn poll(&mut self, p: Pending, wait: Duration) -> Option<nusb::transfer::Completion> {
        if wait.is_zero() {
            let mut cx = Context::from_waker(Waker::noop());
            let ready = match p.kind {
                Kind::In => self.ins.get_mut(&p.endpoint)?.poll_next_complete(&mut cx),
                Kind::Out => self.outs.get_mut(&p.endpoint)?.poll_next_complete(&mut cx),
            };
            return match ready {
                Poll::Ready(completion) => Some(completion),
                Poll::Pending => None,
            };
        }
        match p.kind {
            Kind::In => self.ins.get_mut(&p.endpoint)?.wait_next_complete(wait),
            Kind::Out => self.outs.get_mut(&p.endpoint)?.wait_next_complete(wait),
        }
    }

    fn next_id(&mut self) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    fn finished(
        &mut self,
        p: Pending,
        completion: nusb::transfer::Completion,
    ) -> Result<Option<TransferDone>, DeviceError> {
        let data = completion.into_result().map_err(|error| {
            self.failed = Some(p.endpoint);
            transfer_failed(p, error)
        })?;
        Ok(Some(TransferDone { id: p.id, data: data.into_vec() }))
    }
}

/// What is said of a transfer that failed: a read or a write, and on which endpoint.
fn transfer_failed(p: Pending, error: impl Display) -> DeviceError {
    let what = match p.kind {
        Kind::In => "read from",
        Kind::Out => "write to",
    };
    failed(&format!("The USB {what} endpoint 0x{:02x} failed", p.endpoint), error)
}

/// Maps the raw `bmRequestType` bits to nusb's type and recipient enums.
///
/// The direction bit is the transport method's (read or write), so it is ignored here.
fn control_kind(request_type: u8) -> Result<(ControlType, Recipient), DeviceError> {
    let control_type = match (request_type >> 5) & 0x03 {
        0 => ControlType::Standard,
        1 => ControlType::Class,
        2 => ControlType::Vendor,
        _ => {
            return Err(DeviceError::new(format!(
                "The USB control request type 0x{request_type:02x} is not supported."
            )));
        }
    };
    let recipient = match request_type & 0x1f {
        0 => Recipient::Device,
        1 => Recipient::Interface,
        2 => Recipient::Endpoint,
        3 => Recipient::Other,
        _ => {
            return Err(DeviceError::new(format!(
                "The USB control recipient 0x{request_type:02x} is not supported."
            )));
        }
    };
    Ok((control_type, recipient))
}

impl Transport for NusbTransport {
    fn port_path(&self) -> Option<String> {
        Some(self.port.clone())
    }
    fn link_speed(&self) -> Option<String> {
        self.speed.map(str::to_string)
    }

    fn control_in(
        &mut self,
        request: ControlRequest,
        len: usize,
        timeout: Duration,
    ) -> Result<Vec<u8>, DeviceError> {
        let (control_type, recipient) = control_kind(request.request_type)?;
        let length = u16::try_from(len)
            .map_err(|_| DeviceError::new("A control read can take at most 65535 bytes."))?;
        // The interface's control calls work on every backend; nusb has no device-level
        // control transfers on Windows (WinUSB only issues them through a claimed interface).
        self.interface
            .control_in(
                ControlIn {
                    control_type,
                    recipient,
                    request: request.request,
                    value: request.value,
                    index: request.index,
                    length,
                },
                timeout,
            )
            .wait()
            .map_err(|error| failed("The USB control read failed", error))
    }

    fn control_out(
        &mut self,
        request: ControlRequest,
        data: &[u8],
        timeout: Duration,
    ) -> Result<(), DeviceError> {
        let (control_type, recipient) = control_kind(request.request_type)?;
        if data.len() > usize::from(u16::MAX) {
            return Err(DeviceError::new("A control write can send at most 65535 bytes."));
        }
        self.interface
            .control_out(
                ControlOut {
                    control_type,
                    recipient,
                    request: request.request,
                    value: request.value,
                    index: request.index,
                    data,
                },
                timeout,
            )
            .wait()
            .map_err(|error| failed("The USB control write failed", error))
    }

    fn submit_bulk_in(&mut self, endpoint: u8, len: usize) -> Result<u64, DeviceError> {
        let id = self.next_id();
        self.endpoint_in(endpoint)?.submit(Buffer::new(len));
        self.pending.push_back(Pending { id, kind: Kind::In, endpoint });
        Ok(id)
    }

    fn submit_bulk_out(&mut self, endpoint: u8, data: Vec<u8>) -> Result<u64, DeviceError> {
        let id = self.next_id();
        self.endpoint_out(endpoint)?.submit(data.into());
        self.pending.push_back(Pending { id, kind: Kind::Out, endpoint });
        Ok(id)
    }

    fn reap(&mut self, timeout: Duration) -> Result<Option<TransferDone>, DeviceError> {
        self.failed = None;
        if self.pending.is_empty() {
            return Err(DeviceError::new("No USB transfer is pending."));
        }
        let start = Instant::now();
        loop {
            // Each endpoint finishes its transfers in order, so only its oldest can be next; of
            // those, the first submitted that has finished is returned (a command written while
            // reads wait for a trigger still completes).
            for i in 0..self.pending.len() {
                let p = self.pending[i];
                if self.pending.iter().take(i).any(|q| q.endpoint == p.endpoint && q.kind == p.kind) {
                    continue;
                }
                if let Some(completion) = self.poll(p, Duration::ZERO) {
                    self.pending.remove(i);
                    return self.finished(p, completion);
                }
            }
            let left = timeout.saturating_sub(start.elapsed());
            if left.is_zero() {
                return Ok(None);
            }
            // wait briefly on the oldest; another endpoint is looked at again soon after
            let oldest = self.pending[0];
            if let Some(completion) = self.poll(oldest, left.min(Duration::from_millis(1))) {
                self.pending.pop_front();
                return self.finished(oldest, completion);
            }
        }
    }

    fn failed_endpoint(&self) -> Option<u8> {
        self.failed
    }

    fn cancel_all(&mut self) {
        for endpoint in self.ins.values_mut() {
            endpoint.cancel_all();
        }
        for endpoint in self.outs.values_mut() {
            endpoint.cancel_all();
        }
        // a cancelled transfer still completes; collect them so none is mistaken for a later one
        let deadline = Instant::now() + Duration::from_secs(1);
        for endpoint in self.ins.values_mut() {
            while endpoint.pending() > 0 && Instant::now() < deadline {
                let _ = endpoint.wait_next_complete(Duration::from_millis(50));
            }
        }
        for endpoint in self.outs.values_mut() {
            while endpoint.pending() > 0 && Instant::now() < deadline {
                let _ = endpoint.wait_next_complete(Duration::from_millis(50));
            }
        }
        self.pending.clear();
    }

    fn clear_halt(&mut self, endpoint: u8) -> Result<(), DeviceError> {
        let what = format!("The analyser's endpoint 0x{endpoint:02x} could not be started again");
        if endpoint & 0x80 != 0 {
            self.endpoint_in(endpoint)?.clear_halt().wait().map_err(|error| failed(&what, error))
        } else {
            self.endpoint_out(endpoint)?.clear_halt().wait().map_err(|error| failed(&what, error))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failed_transfer_names_its_endpoint_and_its_direction() {
        let said = |kind, endpoint| transfer_failed(Pending { id: 1, kind, endpoint }, "endpoint stalled").0;
        assert_eq!(said(Kind::In, 0x81), "The USB read from endpoint 0x81 failed: endpoint stalled.");
        assert_eq!(said(Kind::Out, 0x02), "The USB write to endpoint 0x02 failed: endpoint stalled.");
    }

    #[test]
    fn control_bits_map_to_nusb_kinds() {
        assert_eq!(control_kind(0x80).unwrap(), (ControlType::Standard, Recipient::Device));
        assert_eq!(control_kind(0xc0).unwrap(), (ControlType::Vendor, Recipient::Device));
        assert_eq!(control_kind(0x41).unwrap(), (ControlType::Vendor, Recipient::Interface));
        assert_eq!(control_kind(0x21).unwrap(), (ControlType::Class, Recipient::Interface));
        assert_eq!(control_kind(0x22).unwrap(), (ControlType::Class, Recipient::Endpoint));
        assert_eq!(control_kind(0x03).unwrap(), (ControlType::Standard, Recipient::Other));
        assert!(control_kind(0x60).is_err(), "reserved type 3");
        assert!(control_kind(0x9f).is_err(), "reserved recipient");
    }
}
