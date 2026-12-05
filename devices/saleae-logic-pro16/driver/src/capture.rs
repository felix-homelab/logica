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
const REPLY: Duration = Duration::from_secs(2);
/// The pace between transfers; the application's bitstream download averages about this.
const PACE: Duration = Duration::from_millis(5);

/// One session on a transport.
pub struct Session<'a> {
    transport: &'a mut dyn Transport,
    keys: KeyStream,
    spare: Vec<TransferDone>,
    standing: Option<u64>,
}

impl<'a> Session<'a> {
    /// Starts a session with a token, sending the token command unkeyed.
    pub fn begin(transport: &'a mut dyn Transport, token: u32, checksum: u8) -> Result<Self, DeviceError> {
        let (keys, token_command) = KeyStream::begin(token, checksum);
        // One read stands on the response endpoint before the token; the device answers it with
        // the first command's reply. The token command itself has no reply.
        // A read stands on the response endpoint before the token: the device's first reply
        // (the token's acknowledgement) is delivered once the first command follows.
        let standing = transport.submit_bulk_in(ENDPOINT_IN, 1024)?;
        trace(format_args!("standing read {standing}"));
        let session = Self { transport, keys, spare: Vec::new(), standing: Some(standing) };
        let _token = session.transport.submit_bulk_out(ENDPOINT_OUT, token_command.to_vec())?;
        trace(format_args!("token write {_token}"));
        std::thread::sleep(Duration::from_millis(80));
        Ok(session)
    }

    /// The current key.
    #[must_use]
    pub const fn key(&self) -> u32 {
        self.keys.key()
    }

    fn next_done(&mut self) -> Result<TransferDone, DeviceError> {
        let done = self.transport.reap(REPLY)?;
        match &done {
            Some(d) => trace(format_args!("reaped {} len {}", d.id, d.data.len())),
            None => trace(format_args!("reap timed out")),
        }
        done.ok_or_else(|| DeviceError::new("The device did not answer the session command."))
    }

    fn exchange(&mut self, mut buf: Vec<u8>, frame: bool, read_len: usize) -> Result<Vec<u8>, DeviceError> {
        std::thread::sleep(PACE);
        protocol::encode_command(&mut buf, self.keys.key(), frame);
        self.keys.advance();
        let out = self.transport.submit_bulk_out(ENDPOINT_OUT, buf)?;
        trace(format_args!("write {out} standing {}", self.standing.unwrap_or(0)));
        if read_len == 0 {
            // A command without a reply keeps the standing read and only waits for its write.
            let mut out_done = false;
            while !out_done {
                let done = self.next_done()?;
                if done.id == out {
                    out_done = true;
                } else {
                    self.spare.push(done);
                }
            }
            // The device answers a fresh read; replace the standing one for the next command.
            self.standing = Some(self.transport.submit_bulk_in(ENDPOINT_IN, 1024)?);
            return Ok(Vec::new());
        }
        // The application requests each read with a one-byte write on the request pipe.
        let _request = self.transport.submit_bulk_out(ENDPOINT_OUT, vec![0x00])?;
        let next = self.transport.submit_bulk_in(ENDPOINT_IN, 1024)?;
        let old = self
            .standing
            .replace(next)
            .ok_or_else(|| DeviceError::new("No read is standing on the response endpoint."))?;
        // One reap loop classifies the completions: the write's own, and the reply delivered to
        // the read that was standing when the command was written.
        let mut out_done = false;
        let mut reply = self.spare.iter().position(|t| t.id == old).map(|i| self.spare.remove(i).data);
        while !(out_done && reply.is_some()) {
            let done = self.next_done()?;
            if done.id == out {
                out_done = true;
            } else if done.id == old {
                reply = Some(done.data);
            } else {
                self.spare.push(done);
            }
        }
        self.keys.advance();
        Ok(reply.unwrap_or_default())
    }

    /// Sends one command split across two writes and reads its single reply.
    pub fn pair(&mut self, first: &[u8], second: &[u8]) -> Result<Vec<u8>, DeviceError> {
        std::thread::sleep(PACE);
        let split = first.len();
        let mut buffer = first.to_vec();
        buffer.extend_from_slice(second);
        protocol::encode_command(&mut buffer, self.keys.key(), false);
        self.keys.advance();
        let out_a = self.transport.submit_bulk_out(ENDPOINT_OUT, buffer[..split].to_vec())?;
        std::thread::sleep(PACE);
        let out_b = self.transport.submit_bulk_out(ENDPOINT_OUT, buffer[split..].to_vec())?;
        let next = self.transport.submit_bulk_in(ENDPOINT_IN, 1024)?;
        let old = self
            .standing
            .replace(next)
            .ok_or_else(|| DeviceError::new("No read is standing on the response endpoint."))?;
        let mut done_a = false;
        let mut done_b = false;
        let mut reply = self.spare.iter().position(|t| t.id == old).map(|i| self.spare.remove(i).data);
        while !(done_a && done_b && reply.is_some()) {
            let done = self.next_done()?;
            if done.id == out_a {
                done_a = true;
            } else if done.id == out_b {
                done_b = true;
            } else if done.id == old {
                reply = Some(done.data);
            } else {
                self.spare.push(done);
            }
        }
        self.keys.advance();
        Ok(reply.unwrap_or_default())
    }

    /// Sends one handshake or configuration command and reads its reply.
    pub fn command(&mut self, plaintext: &[u8], read_len: usize) -> Result<Vec<u8>, DeviceError> {
        self.exchange(plaintext.to_vec(), false, read_len)
    }

    /// Sends one bitstream frame and reads its one-byte ack.
    pub fn frame(&mut self, piece: (&[u8], &[u8])) -> Result<(), DeviceError> {
        std::thread::sleep(PACE);
        let mut frame = protocol::frame(piece, 0x7f);
        protocol::encode_command(&mut frame, self.keys.key(), true);
        self.keys.advance();
        let out = self.transport.submit_bulk_out(ENDPOINT_OUT, frame)?;
        let _request = self.transport.submit_bulk_out(ENDPOINT_OUT, vec![0x00])?;
        let next = self.transport.submit_bulk_in(ENDPOINT_IN, 1024)?;
        let old = self
            .standing
            .replace(next)
            .ok_or_else(|| DeviceError::new("No read is standing on the response endpoint."))?;
        let mut out_done = false;
        let mut got = false;
        while !(out_done && got) {
            let done = self.next_done()?;
            if done.id == out {
                out_done = true;
            } else if done.id == old {
                got = true;
            } else {
                self.spare.push(done);
            }
        }
        self.keys.advance();
        Ok(())
    }

    /// Queues the stream read, sends the start and returns the stream transfer id.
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
        // The unkeyed token, the five encoded handshake commands, three frames and the start;
        // each read is requested with a one-byte write.
        let commands: Vec<_> = mock.writes.iter().filter(|w| w.len() != 1).collect();
        assert_eq!(commands.len(), 1 + 5 + 3 + 1);
        assert_eq!(commands[0], &[0xe2, 0x60, 0x78, 0x17, 0x9f]);
        assert_eq!(commands[1], &[0x11, 0x4e, 0x77]);
        // A frame's first byte carries the frame flag and the key bits 0xd7.
        let frame = commands[6];
        assert_eq!(frame.len(), 1024);
        assert_eq!(mock.writes.iter().filter(|w| w.as_slice() == [0x00]).count(), 5 + 3 + 1);
    }
}
