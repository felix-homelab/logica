//! Bringing an analyser with our firmware back that is still on USB and answers no command (#300),
//! one step at a time. After each step it is asked again, so the step that helps says what was
//! stuck: an endpoint, what the firmware or the computer keeps of the link, or the firmware
//! itself. Used by the bench tool (`dla_fw recover`), not by the driver, which starts its
//! endpoints again by itself after an error ([`crate::boot::UsbLink`]).
//!
//! It asks through the transport and not through `UsbLink`, whose own restart of the endpoints
//! would hide which step helped.

use std::time::Duration;

use logica_device::{ControlRequest, DeviceError, Transport};

use crate::boot_wire::{COMMAND_ENDPOINT, REPLY_ENDPOINT};
use crate::ours_wire::{STREAM_ENDPOINT, STREAM_PACKET, describe, parse_describe};

/// How long one transfer may take. An analyser that works answers within a millisecond.
const WAIT: Duration = Duration::from_secs(1);
/// How long a read of the stream waits: a halted endpoint fails it at once.
const STREAM_WAIT: Duration = Duration::from_millis(100);
/// So many commands in a row have to be answered.
const TIMES: u32 = 3;

/// What an analyser said when it was asked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Asked {
    /// Endpoint 0: the firmware's own code answers there, so it runs when this is right.
    pub control: Result<(), DeviceError>,
    /// The command and the reply endpoint, with `0xD0`, which changes nothing.
    pub command: Result<(), DeviceError>,
    /// The stream's endpoint: a read of it waits, as nothing is sent, or fails when the endpoint
    /// is halted. The firmware halts it when nobody takes a stream for two seconds (#353).
    pub stream: Result<(), DeviceError>,
}

impl Asked {
    #[must_use]
    pub fn answers(&self) -> bool {
        self.control.is_ok() && self.command.is_ok() && self.stream.is_ok()
    }
}

/// Asks the analyser on endpoint 0, with a command, and with a read of its stream. Nothing waits
/// on it afterwards.
pub fn ask(usb: &mut impl Transport) -> Asked {
    let status = ControlRequest { request_type: 0x80, request: 0, value: 0, index: 0 };
    let control = usb.control_in(status, 2, WAIT).and_then(|got| match got.len() {
        2 => Ok(()),
        length => Err(DeviceError::new(format!("The status request brought {length} bytes, not 2."))),
    });
    let command = (0..TIMES).try_for_each(|_| described(usb));
    usb.cancel_all();
    let stream =
        usb.submit_bulk_in(STREAM_ENDPOINT, STREAM_PACKET).and_then(|_| usb.reap(STREAM_WAIT)).map(drop);
    usb.cancel_all();
    Asked { control, command, stream }
}

fn described(usb: &mut impl Transport) -> Result<(), DeviceError> {
    let sent = usb.submit_bulk_out(COMMAND_ENDPOINT, describe().to_vec())?;
    if usb.reap(WAIT)?.is_none_or(|done| done.id != sent) {
        return Err(DeviceError::new("The command was not taken within a second (endpoint 0x02)."));
    }
    let read = usb.submit_bulk_in(REPLY_ENDPOINT, 1024)?;
    let Some(done) = usb.reap(WAIT)?.filter(|done| done.id == read) else {
        return Err(DeviceError::new("The command was taken, but no reply came (endpoint 0x82)."));
    };
    parse_describe(&done.data).map(|_| ()).map_err(|error| {
        DeviceError::new(format!("The reply is not one to the command: {error:?}, {:02x?}.", done.data))
    })
}

/// What a step did, and what the analyser said after it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    pub endpoints: &'static [u8],
    pub cleared: Result<(), DeviceError>,
    pub asked: Asked,
}

/// Starts the stream's endpoint again, then the command's and the reply's, and asks after each,
/// up to the first step after which the analyser answers, or both with `all`.
pub fn clear_halts(usb: &mut impl Transport, all: bool) -> Vec<Step> {
    const STEPS: [&[u8]; 2] = [&[STREAM_ENDPOINT], &[COMMAND_ENDPOINT, REPLY_ENDPOINT]];
    let mut steps = Vec::new();
    for endpoints in STEPS {
        usb.cancel_all();
        let cleared = endpoints.iter().try_for_each(|&endpoint| usb.clear_halt(endpoint));
        let asked = ask(usb);
        let done = asked.answers() && !all;
        steps.push(Step { endpoints, cleared, asked });
        if done {
            break;
        }
    }
    steps
}

#[cfg(test)]
pub(crate) mod tests {
    use std::collections::VecDeque;

    use logica_device::TransferDone;
    use logica_dla_firmware::identity::MODEL_DLA32;

    use super::*;
    use crate::boot::Link;
    use crate::ours::tests::Fake;

    /// The firmware's command code behind a transport whose endpoints stay stopped after a
    /// transfer on them failed, as on macOS, until their halt is cleared. The stream's endpoint
    /// always has data.
    pub(crate) struct Stuck {
        pub(crate) firmware: Fake,
        /// Endpoints whose next transfer fails, once each.
        pub(crate) fails: Vec<u8>,
        /// So many pieces of the stream come before one of `fails` counts.
        pub(crate) after: u32,
        /// The endpoints that are stopped.
        pub(crate) stopped: Vec<u8>,
        /// Clearing a halt does not help, or is itself not answered.
        pub(crate) for_good: bool,
        pub(crate) deaf: bool,
        pub(crate) cleared: Vec<u8>,
        pub(crate) failed: Option<u8>,
        pub(crate) next: u64,
        pub(crate) waiting: VecDeque<(u64, u8, Vec<u8>)>,
    }

    impl Stuck {
        pub(crate) fn new(stopped: &[u8]) -> Self {
            Self {
                firmware: Fake::new(MODEL_DLA32),
                fails: Vec::new(),
                after: 0,
                stopped: stopped.to_vec(),
                for_good: false,
                deaf: false,
                cleared: Vec::new(),
                failed: None,
                next: 0,
                waiting: VecDeque::new(),
            }
        }

        fn wait(&mut self, endpoint: u8, data: Vec<u8>) -> u64 {
            self.next += 1;
            self.waiting.push_back((self.next, endpoint, data));
            self.next
        }
    }

    impl Transport for Stuck {
        fn control_in(&mut self, _: ControlRequest, len: usize, _: Duration) -> Result<Vec<u8>, DeviceError> {
            if self.deaf { Err(DeviceError::new("No answer.")) } else { Ok(vec![0; len]) }
        }
        fn control_out(&mut self, _: ControlRequest, _: &[u8], _: Duration) -> Result<(), DeviceError> {
            Err(DeviceError::new("Nothing is written on endpoint 0."))
        }
        fn submit_bulk_in(&mut self, endpoint: u8, len: usize) -> Result<u64, DeviceError> {
            let data = if endpoint == STREAM_ENDPOINT { vec![0; len] } else { Vec::new() };
            Ok(self.wait(endpoint, data))
        }
        fn submit_bulk_out(&mut self, endpoint: u8, data: Vec<u8>) -> Result<u64, DeviceError> {
            Ok(self.wait(endpoint, data))
        }
        fn reap(&mut self, _: Duration) -> Result<Option<TransferDone>, DeviceError> {
            self.failed = None;
            // a command and its reply come between the reads of a stream that wait
            let aside = self.waiting.iter().position(|(_, endpoint, _)| *endpoint != STREAM_ENDPOINT);
            let at = if self.after == 0 { aside.unwrap_or(0) } else { 0 };
            let Some((id, endpoint, data)) = self.waiting.remove(at) else {
                return Err(DeviceError::new("No USB transfer is pending."));
            };
            if self.after > 0 {
                self.after -= 1;
            } else if let Some(at) = self.fails.iter().position(|&fails| fails == endpoint) {
                self.fails.remove(at);
                self.stopped.push(endpoint);
            }
            if self.stopped.contains(&endpoint) {
                self.failed = Some(endpoint);
                return Err(DeviceError::new(format!("Endpoint 0x{endpoint:02x} stalled.")));
            }
            let data = match endpoint {
                COMMAND_ENDPOINT => {
                    (&mut self.firmware).send(&data)?;
                    Vec::new()
                }
                REPLY_ENDPOINT => match (&mut self.firmware).receive(Duration::ZERO)? {
                    Some(reply) => reply,
                    None => return Ok(None),
                },
                _ => data,
            };
            Ok(Some(TransferDone { id, data }))
        }
        fn failed_endpoint(&self) -> Option<u8> {
            self.failed
        }
        fn cancel_all(&mut self) {
            self.waiting.clear();
        }
        fn clear_halt(&mut self, endpoint: u8) -> Result<(), DeviceError> {
            assert!(self.waiting.is_empty(), "nothing may wait on an endpoint that is started again");
            self.cleared.push(endpoint);
            if self.deaf {
                return Err(DeviceError::new("No answer."));
            }
            if !self.for_good {
                self.stopped.retain(|&stopped| stopped != endpoint);
            }
            Ok(())
        }
    }

    #[test]
    fn an_analyser_that_works_answers_and_nothing_is_changed() {
        let mut usb = Stuck::new(&[]);
        assert!(ask(&mut usb).answers());
        assert!(usb.cleared.is_empty() && usb.waiting.is_empty());
    }

    #[test]
    fn the_step_that_helps_is_the_last_one() {
        // a halted stream does not keep a command from its answer, and is noticed all the same
        let mut usb = Stuck::new(&[STREAM_ENDPOINT]);
        let asked = ask(&mut usb);
        assert!(asked.control.is_ok() && asked.command.is_ok() && !asked.answers());
        assert!(asked.stream.unwrap_err().0.contains("0x81"));
        assert!(usb.cleared.is_empty() && usb.waiting.is_empty(), "asking changes nothing");
        let steps = clear_halts(&mut usb, false);
        assert_eq!(steps.iter().map(|step| step.asked.answers()).collect::<Vec<_>>(), [true]);
        assert_eq!(usb.cleared, [0x81]);
        for stopped in [COMMAND_ENDPOINT, REPLY_ENDPOINT] {
            let mut usb = Stuck::new(&[stopped]);
            let asked = ask(&mut usb);
            assert!(asked.control.is_ok(), "the firmware runs");
            let said = asked.command.unwrap_err().0;
            assert!(said.contains(&format!("0x{stopped:02x}")), "{said}");
            let steps = clear_halts(&mut usb, false);
            assert_eq!(steps.iter().map(|step| step.asked.answers()).collect::<Vec<_>>(), [false, true]);
            assert_eq!(usb.cleared, [0x81, 0x02, 0x82]);
        }
    }

    #[test]
    fn an_analyser_that_nothing_helps_is_said_to_answer_nothing() {
        let mut usb = Stuck { for_good: true, ..Stuck::new(&[COMMAND_ENDPOINT]) };
        assert!(
            clear_halts(&mut usb, false).iter().all(|step| step.cleared.is_ok() && !step.asked.answers())
        );
        // its firmware does not run: endpoint 0 is silent too, and a step ends at its first failure
        let mut usb = Stuck { deaf: true, ..Stuck::new(&[COMMAND_ENDPOINT]) };
        let steps = clear_halts(&mut usb, false);
        assert!(steps.iter().all(|step| step.cleared.is_err() && step.asked.control.is_err()));
        assert_eq!(usb.cleared, [0x81, 0x02]);
    }

    #[test]
    fn every_step_is_taken_when_asked_for() {
        let mut usb = Stuck::new(&[]);
        let steps = clear_halts(&mut usb, true);
        assert_eq!(steps.len(), 2);
        assert!(steps.iter().all(|step| step.asked.answers()));
    }
}
