//! The keyed command stream: the token command, the key advance and the frame packing.
//!
//! The protocol facts live in `logica-saleae-logic-pro16-protocol`; this module turns them into the
//! state a capture needs. Nothing here talks to a device, so it is unit-tested.

use logica_saleae_logic_pro16_protocol as protocol;

/// One session's key state.
#[derive(Debug, Clone, Copy)]
pub struct KeyStream {
    key: u32,
}

impl KeyStream {
    /// Starts from a token and returns the five-byte token command to send first.
    #[must_use]
    pub fn begin(token: u32, checksum: u8) -> (Self, [u8; 5]) {
        (Self { key: token }, protocol::token_command(token, checksum))
    }

    /// The current key.
    #[must_use]
    pub const fn key(self) -> u32 {
        self.key
    }

    /// Advances the key one step (after a transfer).
    pub fn advance(&mut self) {
        self.key = protocol::key_update(self.key);
    }

    /// Encrypts one command (plaintext in place) and advances the key.
    pub fn command(&mut self, plaintext: &mut [u8]) {
        protocol::apply_key(plaintext, self.key);
        self.key = protocol::key_update(self.key);
    }

    /// Builds and encrypts one bitstream frame, advancing the key.
    #[must_use]
    pub fn frame(&mut self, piece: (&[u8], &[u8]), prefix: u8) -> Vec<u8> {
        let mut frame = protocol::frame(piece, prefix);
        protocol::apply_key(&mut frame, self.key);
        self.key = protocol::key_update(self.key);
        frame
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_session_starts_with_the_token_command_and_the_first_key() {
        let (mut stream, token_command) = KeyStream::begin(0x1122_3344, 0x82);
        assert_eq!(token_command, [0xe2, 0x60, 0x78, 0x17, 0x9f]);
        assert_eq!(stream.key(), 0x1122_3344);
        let mut command = [0x55, 0x7d, 0x55];
        stream.command(&mut command);
        assert_eq!(command, [0x55 ^ 0x44, 0x7d ^ 0x33, 0x55 ^ 0x22]);
        assert_eq!(stream.key(), protocol::key_update(0x1122_3344));
    }

    #[test]
    fn a_frame_is_encrypted_and_the_key_advances() {
        let (mut stream, _) = KeyStream::begin(0, 0x82);
        let header = [0x3c, 0xff];
        let payload = [0u8; 4];
        let frame = stream.frame((&header, &payload), 0x7f);
        assert_eq!(frame[0], 0x7f);
        assert_eq!(frame[1], 0x7f);
        assert_eq!(&frame[2..6], &[0xfc, 0x03, 0x3c, 0xff]);
        assert_eq!(stream.key(), protocol::key_update(0));
    }
}
