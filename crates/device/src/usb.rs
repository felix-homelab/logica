//! USB transports for drivers (ADR 0003, ADR 0011).
//!
//! Drivers never use nusb directly. The real transport opens the analyser, sets the
//! configuration when the device enumerates unconfigured, and exposes the core
//! [`Transport`] calls. The replay transport answers driver tests from a fixed script; the
//! record transport follows.

mod held;
pub mod replay;

use std::collections::{HashMap, VecDeque};
use std::fmt::Display;
use std::task::{Context, Poll, Waker};
use std::time::{Duration, Instant};

use crate::{ControlRequest, DeviceError, TransferDone, Transport};
use nusb::MaybeFuture;
use nusb::transfer::{Buffer, Bulk, ControlIn, ControlOut, ControlType, In, Out, Recipient, TransferError};

use held::{Held, Hold};

/// The devices this process has open, by any transport.
static HELD: Held<nusb::DeviceId> = Held::new();

/// How often claiming the interface is tried again, 100 ms apart.
const CLAIM_AGAIN: u32 = 10;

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
    /// What the computer called it when it was opened. It gets a new one when it is plugged in again.
    id: nusb::DeviceId,
    /// It is known to have left.
    gone: bool,
    /// A transfer failed, and since then nobody looked whether the device is still there.
    doubt: bool,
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
    /// What that transfer had brought, when it was a read.
    brought: Vec<u8>,
    /// Last, so that the device counts as closed only when the fields above have let go of it.
    _hold: Hold<'static, nusb::DeviceId>,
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

    /// The serial number, where the computer knows it without asking the device. Some devices
    /// have none, and two can share one, so [`Self::location`] tells them apart.
    pub fn serial(&self) -> Option<&str> {
        self.0.serial_number()
    }

    /// Where it is: its bus and the hub ports, "1/2.3".
    pub fn location(&self) -> String {
        location(self.0.bus_id(), &port_of(&self.0))
    }

    /// Whether this process has it open. Opening it again would be refused, so a driver leaves it
    /// out when it lists its devices.
    pub fn is_open_here(&self) -> bool {
        HELD.has(self.0.id())
    }

    /// Opens it and claims its interface, trying for about a second while it is in use.
    pub fn open(&self) -> Result<NusbTransport, DeviceError> {
        NusbTransport::claim(&self.0, CLAIM_AGAIN)
    }

    /// [`Self::open`] for a list, which others wait for: what another program holds is refused at
    /// once. Only what this process closed a moment ago is tried for longer.
    pub fn open_to_list(&self) -> Result<NusbTransport, DeviceError> {
        NusbTransport::claim(&self.0, if HELD.settles(self.0.id()) { CLAIM_AGAIN } else { 0 })
    }
}

/// Windows: a maker's installer can bind its own driver in place of WinUSB.
const OTHER_DRIVER: &str = "Another driver is installed for the analyser; Logica needs WinUSB. The maker's app may have installed its own: switch the device back to WinUSB (for example with Zadig) to capture with Logica.";

fn failed(context: &str, error: impl Display) -> DeviceError {
    DeviceError::new(format!("{context}: {error}."))
}

impl NusbTransport {
    /// Where this device is ([`UsbDevice::location`]).
    pub fn location(&self) -> &str {
        &self.location
    }

    fn claim(info: &nusb::DeviceInfo, again: u32) -> Result<Self, DeviceError> {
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
                DeviceError::new(OTHER_DRIVER)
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
        // a program that reopens the DLA straight away is refused. So it can be tried `again`.
        let mut last = None;
        let mut claimed = None;
        for attempt in 0..=again {
            match device.claim_interface(0).wait() {
                Ok(interface) => {
                    claimed = Some(interface);
                    break;
                }
                Err(error) => {
                    last = Some(error);
                    if attempt < again {
                        std::thread::sleep(Duration::from_millis(100));
                    }
                }
            }
        }
        let interface = claimed.ok_or_else(|| {
            failed("The analyser interface could not be claimed", last.expect("the claim was tried"))
        })?;
        Ok(Self {
            id: info.id(),
            gone: false,
            doubt: false,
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
            brought: Vec::new(),
            _hold: HELD.hold(info.id()),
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
            return self.look(p, Waker::noop());
        }
        if let Some(waker) = crate::realtime::waker() {
            return self.wait_woken_by(p, wait, &waker);
        }
        match p.kind {
            Kind::In => self.ins.get_mut(&p.endpoint)?.wait_next_complete(wait),
            Kind::Out => self.outs.get_mut(&p.endpoint)?.wait_next_complete(wait),
        }
    }

    fn look(&mut self, p: Pending, waker: &Waker) -> Option<nusb::transfer::Completion> {
        let mut cx = Context::from_waker(waker);
        let ready = match p.kind {
            Kind::In => self.ins.get_mut(&p.endpoint)?.poll_next_complete(&mut cx),
            Kind::Out => self.outs.get_mut(&p.endpoint)?.poll_next_complete(&mut cx),
        };
        match ready {
            Poll::Ready(completion) => Some(completion),
            Poll::Pending => None,
        }
    }

    /// [`Self::poll`] with a waker that unparks this thread.
    fn wait_woken_by(
        &mut self,
        p: Pending,
        wait: Duration,
        waker: &Waker,
    ) -> Option<nusb::transfer::Completion> {
        let until = Instant::now() + wait;
        loop {
            if let Some(completion) = self.look(p, waker) {
                return Some(completion);
            }
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return None;
            }
            std::thread::park_timeout(left);
        }
    }

    fn doubted(&mut self, error: &TransferError) {
        self.gone |= *error == TransferError::Disconnected;
        self.doubt = true;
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
        if let Err(error) = completion.status {
            self.failed = Some(p.endpoint);
            self.brought = brought(p, completion);
            self.doubted(&error);
            return Err(transfer_failed(p, error));
        }
        Ok(Some(TransferDone { id: p.id, data: completion.buffer.into_vec() }))
    }
}

/// How long a device that was pulled can still be in the computer's list after a transfer failed.
const LEAVES_WITHIN: Duration = Duration::from_secs(1);

/// Whether the device is not `there` any more, looking again until `wait` is over.
fn left_within(wait: Duration, mut there: impl FnMut() -> bool) -> bool {
    let until = Instant::now() + wait;
    while there() {
        if Instant::now() >= until {
            return false;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    true
}

/// What is said of a transfer that failed: a read or a write, and on which endpoint.
fn transfer_failed(p: Pending, error: impl Display) -> DeviceError {
    let what = match p.kind {
        Kind::In => "read from",
        Kind::Out => "write to",
    };
    failed(&format!("The USB {what} endpoint 0x{:02x} failed", p.endpoint), error)
}

/// What a read that did not end well has brought; nothing for a write.
fn brought(p: Pending, completion: nusb::transfer::Completion) -> Vec<u8> {
    let read = matches!(p.kind, Kind::In);
    let mut data = completion.buffer.into_vec();
    data.truncate(if read { completion.actual_len } else { 0 });
    data
}

/// What a cancelled read had brought, `None` when that is nothing. One that finished before the
/// cancel reached it brought all it asked for, and one that was cut off a part of it.
fn taken_back(
    p: Pending,
    completion: nusb::transfer::Completion,
) -> Result<Option<TransferDone>, DeviceError> {
    match completion.status {
        Ok(()) | Err(TransferError::Cancelled) => {
            let data = brought(p, completion);
            Ok((!data.is_empty()).then_some(TransferDone { id: p.id, data }))
        }
        Err(error) => Err(transfer_failed(p, error)),
    }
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

    /// The error of a transfer does not always say it: for a device that was pulled macOS also gives
    /// "not responding" and "cancelled". So the computer's list is asked too. A transfer fails a
    /// moment before the device leaves the list, so after a failure it is asked again for a while.
    fn gone(&mut self) -> bool {
        if !self.gone {
            let wait = if std::mem::take(&mut self.doubt) { LEAVES_WITHIN } else { Duration::ZERO };
            let id = self.id;
            self.gone = left_within(wait, || {
                nusb::list_devices()
                    .wait()
                    .map_or(true, |mut devices| devices.any(|device| device.id() == id))
            });
        }
        self.gone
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
            .map_err(|error| {
                self.doubted(&error);
                failed("The USB control read failed", error)
            })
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
            .map_err(|error| {
                self.doubted(&error);
                failed("The USB control write failed", error)
            })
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

    fn take_failed(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.brought)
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

    fn take_back(&mut self, endpoint: u8) -> Result<Vec<TransferDone>, DeviceError> {
        self.failed = None;
        let Some(reads) = self.ins.get_mut(&endpoint) else { return Ok(Vec::new()) };
        reads.cancel_all();
        // each still completes, in order, and says how much it had brought
        let deadline = Instant::now() + Duration::from_secs(1);
        let mut brought = Vec::new();
        while let Some(at) = self.pending.iter().position(|p| p.kind == Kind::In && p.endpoint == endpoint) {
            let p = self.pending[at];
            let left = deadline.saturating_duration_since(Instant::now());
            let taken = match self.poll(p, left) {
                Some(completion) => {
                    self.pending.remove(at);
                    taken_back(p, completion)
                }
                None => Err(transfer_failed(p, "it did not come back within a second of its cancel")),
            };
            match taken {
                Ok(done) => brought.extend(done),
                Err(error) => {
                    self.failed = Some(endpoint);
                    return Err(error);
                }
            }
        }
        Ok(brought)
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
    fn the_wrong_driver_message_is_for_every_analyser() {
        assert!(OTHER_DRIVER.contains("WinUSB") && OTHER_DRIVER.contains("maker's app"));
        assert!(!OTHER_DRIVER.contains("FNIRSI"), "other drivers use this transport too");
    }

    #[test]
    fn a_failed_transfer_names_its_endpoint_and_its_direction() {
        let said = |kind, endpoint| transfer_failed(Pending { id: 1, kind, endpoint }, "endpoint stalled").0;
        assert_eq!(said(Kind::In, 0x81), "The USB read from endpoint 0x81 failed: endpoint stalled.");
        assert_eq!(said(Kind::Out, 0x02), "The USB write to endpoint 0x02 failed: endpoint stalled.");
    }

    #[test]
    fn a_device_that_leaves_the_list_a_moment_after_a_failure_is_found_gone() {
        let mut looks = 0;
        let mut twice = || {
            looks += 1;
            looks <= 2
        };
        assert!(!left_within(Duration::ZERO, &mut twice), "one look only");
        assert!(left_within(Duration::from_secs(20), &mut twice));
        assert!(!left_within(Duration::from_millis(60), || true), "one that stays is not gone");
    }

    #[test]
    fn a_read_taken_back_gives_what_it_had_brought() {
        let p = Pending { id: 7, kind: Kind::In, endpoint: 0x81 };
        let back = |data: Vec<u8>, status| {
            let completion =
                nusb::transfer::Completion { actual_len: data.len(), buffer: data.into(), status };
            taken_back(p, completion)
        };
        let some = |data| Ok(Some(TransferDone { id: 7, data }));
        assert_eq!(back(vec![1; 4096], Ok(())), some(vec![1; 4096]), "it finished before the cancel");
        assert_eq!(back(vec![2; 1024], Err(TransferError::Cancelled)), some(vec![2; 1024]), "a part");
        assert_eq!(back(Vec::new(), Err(TransferError::Cancelled)), Ok(None));
        let failed = back(vec![3; 1024], Err(TransferError::Stall)).unwrap_err();
        assert!(failed.0.starts_with("The USB read from endpoint 0x81 failed"), "{failed}");
    }

    #[test]
    fn a_read_that_failed_had_brought_what_came_before() {
        for (kind, kept) in [(Kind::In, vec![4; 2048]), (Kind::Out, Vec::new())] {
            let completion = nusb::transfer::Completion {
                actual_len: 2048,
                buffer: vec![4; 4096].into(),
                status: Err(TransferError::Stall),
            };
            assert_eq!(brought(Pending { id: 1, kind, endpoint: 0x81 }, completion), kept);
        }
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
