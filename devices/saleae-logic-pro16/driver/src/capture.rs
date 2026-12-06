//! The keyed session runner: token, handshake, frames, configuration, start and the stream read.

use std::time::Duration;

use logica_device::{DeviceError, TransferDone, Transport};
use logica_saleae_logic_pro16_protocol as protocol;

use crate::session::KeyStream;

fn trace(args: std::fmt::Arguments<'_>) {
    if std::env::var_os("SALEAE_TRACE").is_some() {
        eprintln!("saleae: {args}");
    }
}

/// The response endpoint.
pub const ENDPOINT_IN: u8 = 0x81;
/// The command endpoint.
pub const ENDPOINT_OUT: u8 = 0x01;
/// The stream endpoint.
pub const ENDPOINT_STREAM: u8 = 0x82;
/// The stream read length.
pub const STREAM_READ: usize = protocol::STREAM_READ;
/// How long a reply may take.
const REPLY: Duration = Duration::from_secs(5);
/// The pace between transfers; the application's bitstream download averages about this.
const PACE: Duration = Duration::from_millis(15);

/// One session on a transport.
pub struct Session<'a> {
    transport: &'a mut dyn Transport,
    keys: KeyStream,
    spare: Vec<TransferDone>,
    reads: std::collections::VecDeque<u64>,
}

impl<'a> Session<'a> {
    /// Starts a session with a token, sending the token command unkeyed.
    pub fn begin(transport: &'a mut dyn Transport, token: u32, checksum: u8) -> Result<Self, DeviceError> {
        let (keys, token_command) = KeyStream::begin(token, checksum);
        let mut session =
            Self { transport, keys, spare: Vec::new(), reads: std::collections::VecDeque::new() };
        // The application keeps several reads pending ahead of its commands.
        for _ in 0..2 {
            let id = session.transport.submit_bulk_in(ENDPOINT_IN, 1024)?;
            session.reads.push_back(id);
        }
        let token_out = session.transport.submit_bulk_out(ENDPOINT_OUT, token_command.to_vec())?;
        trace(format_args!("token write {token_out}"));
        session.await_id(token_out)?;
        std::thread::sleep(Duration::from_millis(80));
        Ok(session)
    }

    /// The key currently held by the session.
    pub fn key(&self) -> u32 {
        self.keys.key()
    }

    fn next_done(&mut self) -> Result<TransferDone, DeviceError> {
        self.transport
            .reap(REPLY)?
            .ok_or_else(|| DeviceError::new("The device did not answer the session command."))
    }

    fn await_id_timeout(&mut self, wanted: u64, timeout: Duration) -> Result<Vec<u8>, DeviceError> {
        if let Some(index) = self.spare.iter().position(|t| t.id == wanted) {
            return Ok(self.spare.remove(index).data);
        }
        loop {
            let done = self
                .transport
                .reap(timeout)?
                .ok_or_else(|| DeviceError::new("The device did not answer the session command."))?;
            if done.id == wanted {
                return Ok(done.data);
            }
            self.spare.push(done);
        }
    }

    fn await_any_read(&mut self) -> Result<Vec<u8>, DeviceError> {
        loop {
            if let Some(index) = self.spare.iter().position(|t| self.reads.contains(&t.id)) {
                let done = self.spare.remove(index);
                self.reads.retain(|&id| id != done.id);
                return Ok(done.data);
            }
            let done = self.next_done()?;
            if self.reads.contains(&done.id) {
                self.reads.retain(|&id| id != done.id);
                return Ok(done.data);
            }
            self.spare.push(done);
        }
    }

    fn rearm(&mut self) -> Result<(), DeviceError> {
        let id = self.transport.submit_bulk_in(ENDPOINT_IN, 1024)?;
        self.reads.push_back(id);
        Ok(())
    }

    fn await_id(&mut self, wanted: u64) -> Result<Vec<u8>, DeviceError> {
        if let Some(index) = self.spare.iter().position(|t| t.id == wanted) {
            return Ok(self.spare.remove(index).data);
        }
        loop {
            let done = self.next_done()?;
            if done.id == wanted {
                return Ok(done.data);
            }
            self.spare.push(done);
        }
    }

    fn exchange(&mut self, mut buf: Vec<u8>, frame: bool, _read_len: usize) -> Result<Vec<u8>, DeviceError> {
        std::thread::sleep(PACE);
        protocol::encode_command(&mut buf, self.keys.key(), frame);
        self.keys.advance();
        let out = self.transport.submit_bulk_out(ENDPOINT_OUT, buf)?;
        self.await_id(out)?;
        if _read_len == 0 {
            return Ok(Vec::new());
        }
        self.rearm()?;
        let data = self.await_any_read()?;
        trace(format_args!("in len {}", data.len()));
        self.keys.advance();
        Ok(data)
    }

    pub fn command(&mut self, plaintext: &[u8], read_len: usize) -> Result<Vec<u8>, DeviceError> {
        self.exchange(plaintext.to_vec(), false, read_len)
    }

    pub fn pair(&mut self, first: &[u8], second: &[u8], _read_len: usize) -> Result<Vec<u8>, DeviceError> {
        for attempt in 0..2 {
            std::thread::sleep(Duration::from_millis(200));
            let mut a = first.to_vec();
            protocol::encode_plain(&mut a, self.keys.key());
            self.keys.advance();
            let out_a = self.transport.submit_bulk_out(ENDPOINT_OUT, a)?;
            self.await_id(out_a)?;
            trace(format_args!("pair a done {out_a} attempt {attempt}"));
            std::thread::sleep(PACE);
            let mut b = second.to_vec();
            protocol::encode_command(&mut b, self.keys.key(), false);
            self.keys.advance();
            let out_b = self.transport.submit_bulk_out(ENDPOINT_OUT, b)?;
            self.await_id(out_b)?;
            trace(format_args!("pair b done {out_b} attempt {attempt}"));
            let input = self.transport.submit_bulk_in(ENDPOINT_IN, 1024)?;
            match self.await_id_timeout(input, Duration::from_secs(15)) {
                Ok(data) => {
                    trace(format_args!("pair reply {input} len {}", data.len()));
                    self.keys.advance();
                    return Ok(data);
                }
                Err(_) if attempt == 0 => continue,
                Err(error) => return Err(error),
            }
        }
        unreachable!()
    }

    pub fn frame(&mut self, piece: (&[u8], &[u8])) -> Result<(), DeviceError> {
        std::thread::sleep(PACE);
        let mut frame = protocol::frame(piece, 0x7f);
        protocol::encode_command(&mut frame, self.keys.key(), true);
        self.keys.advance();
        let out = self.transport.submit_bulk_out(ENDPOINT_OUT, frame)?;
        self.await_id(out)?;
        let input = self.transport.submit_bulk_in(ENDPOINT_IN, 1024)?;
        self.await_id(input)?;
        self.keys.advance();
        Ok(())
    }

    pub fn start(&mut self, start: [u8; 2]) -> Result<u64, DeviceError> {
        let id = self.transport.submit_bulk_in(ENDPOINT_STREAM, STREAM_READ)?;
        self.exchange(start.to_vec(), false, 2)?;
        Ok(id)
    }

    /// Queues and reads the next stream buffer.
    pub fn next_stream(&mut self) -> Result<Vec<u8>, DeviceError> {
        let id = self.transport.submit_bulk_in(ENDPOINT_STREAM, STREAM_READ)?;
        self.stream(id)
    }

    /// Waits for the stream read to finish.
    pub fn stream(&mut self, id: u64) -> Result<Vec<u8>, DeviceError> {
        if let Some(pos) = self.spare.iter().position(|t| t.id == id) {
            return Ok(self.spare.remove(pos).data);
        }
        loop {
            if let Some(done) = self.transport.reap(Duration::from_secs(10))? {
                if done.id == id {
                    return Ok(done.data);
                }
                self.spare.push(done);
            } else {
                return Err(DeviceError::new("The device sent no stream data."));
            }
        }
    }
}

/// Decodes the digital stream: bit-packed samples, eight per byte, most significant bit first.
#[must_use]
pub fn digital_samples(data: &[u8]) -> Vec<u64> {
    let mut words = Vec::with_capacity((data.len() * 8).div_ceil(64));
    let mut word = 0u64;
    let mut bits = 0u32;
    for &byte in data {
        for k in (0..8).rev() {
            let sample = u64::from((byte >> k) & 1);
            word |= sample << bits;
            bits += 1;
            if bits == 64 {
                words.push(word);
                word = 0;
                bits = 0;
            }
        }
    }
    if bits > 0 {
        words.push(word);
    }
    words
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;

    struct Mock {
        pending: VecDeque<(u64, usize)>,
        next: u64,
        writes: Vec<Vec<u8>>,
    }

    impl Mock {
        fn new() -> Self {
            Self { pending: VecDeque::new(), next: 0, writes: Vec::new() }
        }
    }

    impl Transport for Mock {
        fn control_in(
            &mut self,
            _: logica_device::ControlRequest,
            _: usize,
            _: Duration,
        ) -> Result<Vec<u8>, DeviceError> {
            Ok(Vec::new())
        }
        fn control_out(
            &mut self,
            _: logica_device::ControlRequest,
            _: &[u8],
            _: Duration,
        ) -> Result<(), DeviceError> {
            Ok(())
        }
        fn submit_bulk_in(&mut self, _: u8, len: usize) -> Result<u64, DeviceError> {
            self.next += 1;
            self.pending.push_back((self.next, len));
            Ok(self.next)
        }
        fn submit_bulk_out(&mut self, _: u8, data: Vec<u8>) -> Result<u64, DeviceError> {
            self.writes.push(data);
            self.next += 1;
            self.pending.push_back((self.next, 0));
            Ok(self.next)
        }
        fn reap(&mut self, _: Duration) -> Result<Option<TransferDone>, DeviceError> {
            let Some((id, len)) = self.pending.pop_front() else {
                return Ok(None);
            };
            Ok(Some(TransferDone { id, data: vec![0; len] }))
        }
        fn cancel_all(&mut self) {
            self.pending.clear();
        }
    }

    #[test]
    fn a_session_sends_the_token_handshake_frames_configuration_and_start() {
        let mut mock = Mock::new();
        let image = vec![0u8; 1018 + 1020 + 1020];
        let pieces = protocol::image_pieces(&image);
        assert_eq!(pieces.len(), 3);
        {
            let mut session = Session::begin(&mut mock, 0x1122_3344, 0x82).unwrap();
            assert_eq!(session.key(), 0x1122_3344);
            for (command, read) in protocol::HANDSHAKE {
                session.command(command, read).unwrap();
            }
            for piece in &pieces {
                session.frame(*piece).unwrap();
            }
            let id = session.start([0x09, 0x1b]).unwrap();
            let _ = session.stream(id).unwrap();
        }
        // The unkeyed token, the five encoded handshake commands, three frames and the start.
        assert_eq!(mock.writes.len(), 1 + 5 + 3 + 1);
        assert_eq!(mock.writes[0], [0xe2, 0x60, 0x78, 0x17, 0x9f]);
        assert_eq!(mock.writes[1], [0x11, 0x4e, 0x77]);
        // A frame's first byte carries the frame flag and the key bits 0xd7.
        let frame = &mock.writes[6];
        assert_eq!(frame.len(), 1024);
    }
}
