//! A scripted transport for driver tests (ADR 0003).
//!
//! The replay is a list of the calls the driver is expected to make, in order, each with its
//! result. It is deliberately strict: a wrong endpoint, length or payload fails the test at
//! the call that diverged.

use std::collections::VecDeque;
use std::time::Duration;

use crate::{ControlRequest, DeviceError, TransferDone, Transport};

/// One expected transport call and its result.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    ControlIn {
        request: ControlRequest,
        len: usize,
        data: Vec<u8>,
    },
    ControlOut {
        request: ControlRequest,
        data: Vec<u8>,
    },
    BulkOut {
        endpoint: u8,
        data: Vec<u8>,
    },
    BulkIn {
        endpoint: u8,
        len: usize,
        data: Vec<u8>,
    },
    /// A bulk read that never finishes (an armed trigger, a silent device) until cancelled.
    BulkInPending {
        endpoint: u8,
        len: usize,
    },
}

/// A transport that answers from a fixed script.
pub struct ReplayTransport {
    steps: VecDeque<Step>,
    /// Submitted transfers in order; `None` never finishes.
    completed: VecDeque<Option<TransferDone>>,
    next_id: u64,
    /// The endpoints that were started again, in order.
    cleared: Vec<u8>,
}

impl ReplayTransport {
    pub fn new(steps: Vec<Step>) -> Self {
        Self { steps: steps.into(), completed: VecDeque::new(), next_id: 1, cleared: Vec::new() }
    }

    fn next(&mut self, what: &str) -> Result<Step, DeviceError> {
        self.steps
            .pop_front()
            .ok_or_else(|| DeviceError::new(format!("The replay has no step left for {what}.")))
    }

    fn submit(&mut self, data: Vec<u8>) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        self.completed.push_back(Some(TransferDone { id, data }));
        id
    }

    /// The endpoints `clear_halt` was called for, in order.
    pub fn cleared(&self) -> &[u8] {
        &self.cleared
    }

    /// Whether every scripted step was used.
    pub fn finished(&self) -> bool {
        self.steps.is_empty()
    }
}

impl Transport for ReplayTransport {
    fn control_in(
        &mut self,
        request: ControlRequest,
        len: usize,
        _timeout: Duration,
    ) -> Result<Vec<u8>, DeviceError> {
        match self.next("a control read")? {
            Step::ControlIn { request: expected, len: expected_len, data }
                if expected == request && expected_len == len =>
            {
                Ok(data)
            }
            other => Err(DeviceError::new(format!(
                "The replay expected {other:?}, but the driver read {request:?} ({len} bytes)."
            ))),
        }
    }

    fn control_out(
        &mut self,
        request: ControlRequest,
        data: &[u8],
        _timeout: Duration,
    ) -> Result<(), DeviceError> {
        match self.next("a control write")? {
            Step::ControlOut { request: expected, data: expected_data }
                if expected == request && expected_data == data =>
            {
                Ok(())
            }
            other => Err(DeviceError::new(format!(
                "The replay expected {other:?}, but the driver wrote {request:?}."
            ))),
        }
    }

    fn submit_bulk_in(&mut self, endpoint: u8, len: usize) -> Result<u64, DeviceError> {
        match self.next("a bulk read")? {
            Step::BulkIn { endpoint: expected_endpoint, len: expected_len, data }
                if expected_endpoint == endpoint && expected_len == len =>
            {
                Ok(self.submit(data))
            }
            Step::BulkInPending { endpoint: expected_endpoint, len: expected_len }
                if expected_endpoint == endpoint && expected_len == len =>
            {
                let id = self.next_id;
                self.next_id += 1;
                self.completed.push_back(None);
                Ok(id)
            }
            other => Err(DeviceError::new(format!(
                "The replay expected {other:?}, but the driver read {len} bytes from 0x{endpoint:02x}."
            ))),
        }
    }

    fn submit_bulk_out(&mut self, endpoint: u8, data: Vec<u8>) -> Result<u64, DeviceError> {
        match self.next("a bulk write")? {
            Step::BulkOut { endpoint: expected_endpoint, data: expected_data }
                if expected_endpoint == endpoint && expected_data == data =>
            {
                let id = self.submit(data.clone());
                Ok(id)
            }
            other => Err(DeviceError::new(format!(
                "The replay expected {other:?}, but the driver wrote {} bytes to 0x{endpoint:02x}: {:02x?}.",
                data.len(),
                &data[..data.len().min(48)]
            ))),
        }
    }

    fn reap(&mut self, _timeout: Duration) -> Result<Option<TransferDone>, DeviceError> {
        match self.completed.front() {
            None => Err(DeviceError::new("The replay has no completion left.")),
            // a transfer that never finishes times out and stays pending
            Some(None) => Ok(None),
            Some(Some(_)) => Ok(self.completed.pop_front().flatten()),
        }
    }

    fn cancel_all(&mut self) {
        self.completed.clear();
    }

    fn clear_halt(&mut self, endpoint: u8) -> Result<(), DeviceError> {
        self.cleared.push(endpoint);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_replay_returns_the_scripted_calls() {
        let request = ControlRequest { request_type: 0x80, request: 0x06, value: 0x0100, index: 0 };
        let mut transport = ReplayTransport::new(vec![
            Step::ControlIn { request, len: 2, data: vec![1, 2] },
            Step::BulkOut { endpoint: 2, data: vec![3, 4] },
            Step::BulkIn { endpoint: 0x81, len: 1, data: vec![5] },
        ]);
        assert_eq!(transport.control_in(request, 2, Duration::from_secs(1)).unwrap(), vec![1, 2]);
        let out = transport.submit_bulk_out(2, vec![3, 4]).unwrap();
        assert_eq!(transport.reap(Duration::from_secs(1)).unwrap().unwrap().id, out);
        let input = transport.submit_bulk_in(0x81, 1).unwrap();
        assert_eq!(transport.reap(Duration::from_secs(1)).unwrap().unwrap().data, vec![5]);
        assert_eq!(
            transport.reap(Duration::from_secs(1)).unwrap_err().0,
            "The replay has no completion left."
        );
        assert_eq!(input, 2);
    }

    #[test]
    fn a_pending_read_times_out_until_cancelled() {
        let mut transport = ReplayTransport::new(vec![Step::BulkInPending { endpoint: 0x81, len: 1024 }]);
        transport.submit_bulk_in(0x81, 1024).unwrap();
        assert_eq!(transport.reap(Duration::from_millis(1)).unwrap(), None);
        assert_eq!(transport.reap(Duration::from_millis(1)).unwrap(), None, "it stays pending");
        transport.cancel_all();
        assert!(transport.reap(Duration::from_millis(1)).is_err(), "nothing is pending after a cancel");
        assert!(transport.finished());
    }

    #[test]
    fn a_wrong_call_says_what_was_expected() {
        let mut transport = ReplayTransport::new(vec![Step::BulkOut { endpoint: 2, data: vec![1] }]);
        let error = transport.submit_bulk_out(2, vec![2]).unwrap_err();
        assert!(error.0.contains("The replay expected"), "{error}");
    }
}
