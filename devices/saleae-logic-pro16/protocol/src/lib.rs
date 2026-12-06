//! What is known about the Saleae Logic Pro 16's USB interface, as data.
//!
//! This crate is deliberately small. It holds the facts that came from probing our own device
//! and from Saleae's published datasheet, with the sources named in ../docs/PROTOCOL.md and
//! ../docs/PROVENANCE.md. The configuration write's word chain is here too (see `config`): its
//! rate bytes are readable, but the message framing and the rest of the host protocol are not
//! known. The driver crate next to it identifies the device and refuses capture for that reason.
//!
//! Nothing here is guessed. A field that was not observed is absent rather than filled in.

#![forbid(unsafe_code)]

pub mod config;

/// Saleae's USB vendor id.
pub const VENDOR_ID: u16 = 0x21a9;
/// The Logic Pro 16 as this device enumerates. The vendor app reports the model as
/// "Logic Pro 16"; the USB product string is the shorter "Logic Pro".
pub const PRODUCT_ID: u16 = 0x1006;
/// The model the vendor software calls the device.
pub const MODEL: &str = "Logic Pro 16";
/// The iProduct string.
pub const USB_PRODUCT_STRING: &str = "Logic Pro";
/// The iManufacturer string.
pub const USB_MANUFACTURER_STRING: &str = "Saleae";

/// The one interface of the active configuration: vendor specific, alternate setting 0.
pub const INTERFACE_NUMBER: u8 = 0;
/// bInterfaceClass: vendor specific.
pub const INTERFACE_CLASS: u8 = 0xff;

/// Which way a bulk endpoint carries data.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    In,
    Out,
}

/// bmAttributes of the endpoints observed (2 is bulk in a USB endpoint descriptor).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransferType {
    Bulk,
}

/// One endpoint of the interface, as the device describes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Endpoint {
    /// bEndpointAddress, direction bit included.
    pub address: u8,
    pub direction: Direction,
    pub transfer: TransferType,
    /// wMaxPacketSize.
    pub max_packet_size: u16,
    /// bMaxBurst from the USB 3 endpoint companion descriptor, for the endpoint that has one.
    pub max_burst: Option<u8>,
}

impl Endpoint {
    /// The bytes the endpoint takes per USB 3 service interval: max_packet_size times
    /// (max_burst + 1), which is 16 KiB for the data endpoint.
    pub fn service_bytes(&self) -> u32 {
        u32::from(self.max_packet_size) * (u32::from(self.max_burst.unwrap_or(0)) + 1)
    }

    /// Whether address names this endpoint.
    pub fn is(&self, address: u8) -> bool {
        self.address == address
    }
}

/// Endpoint 1 OUT: the command channel the vendor software writes short requests to.
pub const COMMAND_OUT: Endpoint = Endpoint {
    address: 0x01,
    direction: Direction::Out,
    transfer: TransferType::Bulk,
    max_packet_size: 1024,
    max_burst: Some(0),
};
/// Endpoint 1 IN: the channel the vendor software reads responses from.
pub const RESPONSE_IN: Endpoint = Endpoint {
    address: 0x81,
    direction: Direction::In,
    transfer: TransferType::Bulk,
    max_packet_size: 1024,
    max_burst: Some(0),
};
/// Endpoint 2 IN: the sample stream, 16 KiB per service interval.
pub const DATA_IN: Endpoint = Endpoint {
    address: 0x82,
    direction: Direction::In,
    transfer: TransferType::Bulk,
    max_packet_size: 1024,
    max_burst: Some(15),
};
/// The three endpoints of the interface, in descriptor order.
pub const ENDPOINTS: [Endpoint; 3] = [COMMAND_OUT, RESPONSE_IN, DATA_IN];

/// The hardware figures Saleae publishes for the Logic Pro 16 (datasheet DOC_620-00013).
///
/// These are facts about the device, not a statement that Logica can use them: the driver refuses
/// capture because the host protocol is not known, so Logica cannot capture from this device.
pub struct Hardware {
    /// Digital channels.
    pub digital_channels: u32,
    /// Channels that can also record analog data; the datasheet gives analog and digital on all
    /// sixteen.
    pub analog_channels: u32,
    /// Digital sample rates in hertz, fastest first, as the data sheet lists them. 500 MS/s is
    /// for up to four channels and needs USB 3; the data sheet's bandwidth examples allow other
    /// combinations (400 MS/s with four channels is one) that are not separate listed rates.
    pub digital_rates_hz: &'static [f64],
    /// Analog sample rates in hertz, fastest first. The data sheet writes 1.562 MS/s; its
    /// footnote and the vendor app's preset both give 1.5625 MS/s, which is what is kept here.
    pub analog_rates_hz: &'static [f64],
    /// The full-scale analog input range in volts, both directions.
    pub analog_range_volts: f64,
    /// Analog-to-digital bits.
    pub adc_bits: u32,
    /// The selectable digital thresholds in volts. The data sheet lists 0.6, 0.9 and 1.65 V;
    /// 1.2 V is in the vendor app's saved device setting for this device (see docs/PROTOCOL.md).
    pub thresholds_volts: &'static [f64],
    /// The maximum digital input bandwidth in hertz.
    pub digital_bandwidth_hz: f64,
    /// The analog bandwidth in hertz at 50 MS/s.
    pub analog_bandwidth_hz: f64,
}

/// What Saleae's data sheet states for the Logic Pro 16.
/// One byte of the digital stream holds eight samples, the most significant bit first.
///
/// With only D0 enabled and a 1 kHz / 50 % signal, the stream is runs of `0xff` and `0x00` about 1,562
/// bytes long and the rising edges are 3,123 to 3,131 bytes apart, so eight samples per byte
/// give about 25 MS/s for the app's 6.25 MS/s digital setting. The bit order follows from the
/// transition bytes: `0xe0` is three high samples and five low ones.
pub fn digital_samples(byte: u8) -> [bool; 8] {
    let mut out = [false; 8];
    for (k, sample) in out.iter_mut().enumerate() {
        *sample = (byte >> (7 - k)) & 1 == 1;
    }
    out
}

/// One step of the command key schedule: a 32-bit xorshift-like mix with a rotate.
///
/// The state is the four-byte key the command payload is XORed with; after every command the
/// encoder runs `(state & 0x1f) + 0x23` of these steps and stores the result. The step is the
/// instruction sequence at library offset 0x118C3FC, and it is verified against the transitions
/// measured by calling the encoder's transform directly.
pub fn key_step(state: u32) -> u32 {
    let low = state;
    let mixed = (state ^ (state >> 1)) ^ (low >> 21);
    let top = (low & 0x8000_0000) ^ ((mixed & 1) << 31);
    top | (low >> 1)
}

/// The key after one command: `(state & 0x1f) + 0x23` steps of `key_step`.
pub fn key_update(state: u32) -> u32 {
    let mut state = state;
    let steps = (state & 0x1f) + 0x23;
    for _ in 0..steps {
        state = key_step(state);
    }
    state
}

/// XORs a command buffer with the four-byte key, little-endian repeated.
///
/// The key starts as the token from the five-byte token command and advances with `key_update`
/// after every transfer. The same call encrypts and decrypts.
pub fn apply_key(buffer: &mut [u8], key: u32) {
    let bytes = key.to_le_bytes();
    for (i, byte) in buffer.iter_mut().enumerate() {
        *byte ^= bytes[i % 4];
    }
}

/// The payload of one bitstream frame.
pub const FRAME_PAYLOAD: usize = 1018;

/// Splits the configuration image into the pieces the frames carry.
///
/// The first piece is 1018 bytes with no header; every later piece is two header bytes followed by
/// 1018 payload bytes (1020 bytes per frame). Verified by rebuilding the 418,198-byte image from a
/// captured session: the rebuild matches the image byte for byte.
pub fn image_pieces(image: &[u8]) -> Vec<(&[u8], &[u8])> {
    let mut pieces = Vec::new();
    if image.len() < FRAME_PAYLOAD {
        return pieces;
    }
    // The first frame carries the fixed header bytes ff 00; the image starts with its payload.
    pieces.push((&[0xff, 0x00][..], &image[..FRAME_PAYLOAD]));
    let mut offset = FRAME_PAYLOAD;
    while offset + 2 + FRAME_PAYLOAD <= image.len() {
        pieces.push((&image[offset..offset + 2], &image[offset + 2..offset + 2 + FRAME_PAYLOAD]));
        offset += 2 + FRAME_PAYLOAD;
    }
    pieces
}

/// The vendor control requests the application uses to load the FX3 firmware in the bootloader.
///
/// Each entry is `(wIndex, wValue, length)` for a bRequest 0xA0 control transfer; the destination
/// address is `(wIndex << 16) | wValue`. The captured order is: three low-address chunks, thirteen
/// 4096-byte chunks at 0x40003000 and up, thirteen at 0x40010000 and up, two at 0x40030000/0x40031000.
/// The data total is 123,252 bytes; the firmware image extracted from the library is 119,824, so the
/// blob the application loads is a different layout (ADR 0014: read the application's own blob).
pub const FIRMWARE_REQUESTS: [(u16, u16, usize); 31] = [
    (0x0000, 0x0100, 4096),
    (0x0000, 0x1100, 4096),
    (0x0000, 0x2100, 896),
    (0x4000, 0x3000, 4096),
    (0x4000, 0x4000, 4096),
    (0x4000, 0x5000, 4096),
    (0x4000, 0x6000, 4096),
    (0x4000, 0x7000, 4096),
    (0x4000, 0x8000, 4096),
    (0x4000, 0x9000, 4096),
    (0x4000, 0xa000, 4096),
    (0x4000, 0xb000, 4096),
    (0x4000, 0xc000, 4096),
    (0x4000, 0xd000, 4096),
    (0x4000, 0xe000, 4096),
    (0x4000, 0xf000, 4096),
    (0x4001, 0x0000, 4096),
    (0x4001, 0x1000, 4096),
    (0x4001, 0x2000, 4096),
    (0x4001, 0x3000, 4096),
    (0x4001, 0x4000, 4096),
    (0x4001, 0x5000, 4096),
    (0x4001, 0x6000, 4096),
    (0x4001, 0x7000, 4096),
    (0x4001, 0x8000, 4096),
    (0x4001, 0x9000, 4096),
    (0x4001, 0xa000, 4096),
    (0x4001, 0xb000, 4096),
    (0x4001, 0xc000, 4096),
    (0x4003, 0x0000, 4096),
    (0x4003, 0x1000, 3572),
];

/// The zero-length 0xA0 request that starts the loaded firmware (address 0x4000E020).
pub const FIRMWARE_JUMP: (u16, u16) = (0x4000, 0xE020);

/// Builds the five-byte token command: `[payload[0] XOR checksum][payload]` with
/// `payload = 0x8E354B24 XOR token` little-endian.
///
/// The checksum is C: 0xAA for a freshly loaded firmware (the constructor value 0x354B248E) and 0x82
/// once the application's field is 0x354B0C8E.
pub fn token_command(token: u32, checksum: u8) -> [u8; 5] {
    let payload = 0x8E35_4B24u32 ^ token;
    let bytes = payload.to_le_bytes();
    [bytes[0] ^ checksum, bytes[0], bytes[1], bytes[2], bytes[3]]
}

/// Builds one wire frame from an image piece: `[prefix][7f][fc][03][two header bytes][payload]`.
///
/// The first piece has no header bytes.
pub fn frame(piece: (&[u8], &[u8]), prefix: u8) -> Vec<u8> {
    let mut frame = Vec::with_capacity(6 + piece.1.len());
    frame.push(prefix);
    frame.extend_from_slice(&[0x7f, 0xfc, 0x03]);
    frame.extend_from_slice(piece.0);
    frame.extend_from_slice(piece.1);
    frame
}

/// Encodes one command for the wire: the sender's first-byte normalisation, then the key XOR.
///
/// The first byte is masked with 0xd7, bit 3 is set for bitstream frames, and only the key's
/// bits 0xd7 are XORed into it; every other byte is XORed with the key's bytes in turn.
/// Encodes a live-pair transfer, whose first byte is a plain key XOR (unlike a command).
pub fn encode_plain(plaintext: &mut [u8], key: u32) {
    let key = key.to_le_bytes();
    for (index, byte) in plaintext.iter_mut().enumerate() {
        *byte ^= key[index % 4];
    }
}

pub fn encode_command(plaintext: &mut [u8], key: u32, frame: bool) {
    let key_bytes = key.to_le_bytes();
    if let Some(first) = plaintext.first_mut() {
        let flags = if frame { 0x08 } else { 0 };
        *first = ((*first & 0xd7) | flags) ^ (key_bytes[0] & 0xd7);
    }
    let bytes = key.to_le_bytes();
    for (i, byte) in plaintext.iter_mut().enumerate().skip(1) {
        *byte ^= bytes[i % 4];
    }
}

/// The configuration commands every supported capture sends, in order.
///
/// Captured from our own session with the same bytes for three channel sets; the start command
/// is the only configuration-dependent piece.
pub const CONFIG_COMMANDS: [&[u8]; 77] = [
    &[
        0x77, 0x7f, 0x3e, 0x03, 0x1a, 0x78, 0xd3, 0xa5, 0x9e, 0x34, 0xf1, 0xb8, 0x28, 0xdc, 0x14, 0x72, 0xf0,
        0x51, 0xcb, 0x39, 0x2c, 0x30, 0x4b, 0x0c, 0x12, 0xe2, 0x50, 0x59, 0x8d, 0x41, 0x66, 0x35, 0x04, 0xb8,
        0x94, 0x16, 0x42, 0xb2, 0x14, 0xb0, 0xc1, 0x64, 0x29, 0x61, 0x82, 0x53, 0x48, 0x8a, 0x7d, 0x22, 0x26,
        0x91, 0x13, 0x48, 0x8a, 0x79, 0xa2, 0x4c, 0x4c, 0x00, 0x00, 0xa5, 0x75, 0xff, 0x00, 0x02, 0x20, 0x00,
        0x00, 0x00, 0x42, 0x96, 0x14, 0xb0, 0xa5, 0x85, 0x2e, 0x06, 0x96, 0x19, 0xd0, 0xcf, 0x94, 0x43, 0x3e,
        0x51, 0x0c, 0xf9, 0x44, 0x33, 0xe5, 0x10, 0xcf, 0x94, 0x43, 0x39, 0x2c, 0x29, 0x61, 0x64, 0x50, 0xa5,
        0x85, 0x28, 0x25, 0x00, 0x00, 0xe7, 0x2d, 0xff, 0x00, 0x88, 0x00, 0x00, 0x85, 0x2c, 0x29, 0x61, 0x4b,
        0x0a, 0x58, 0x52, 0x91, 0xa7, 0x10, 0xa5, 0x84, 0x08, 0xd3, 0xc7, 0x0c, 0xf1, 0xcb, 0x3c, 0x72, 0xcf,
        0x1c, 0xbc, 0x14, 0x69, 0xf2, 0x83, 0x82, 0x4b, 0x0a, 0x5c, 0x89, 0x2c, 0x29, 0x61, 0x04, 0x20, 0x00,
        0x4d, 0xca, 0xff, 0x00, 0x21, 0x23, 0x4f, 0x1a, 0x78, 0xd3, 0xc6, 0x9c, 0xb3, 0x0a, 0x59, 0x1a, 0xce,
        0x2a, 0x3b, 0x38, 0xa8, 0xec, 0xe2, 0xa3, 0xb0, 0xca, 0x32, 0xae, 0x0b, 0xa8, 0xc2, 0xa7, 0xea, 0x30,
        0xa9, 0xfa, 0x8c, 0x29, 0xd4, 0x61, 0x4b, 0x21, 0x9f, 0xa8, 0xc2, 0xa7, 0xb3, 0x0a, 0x9f, 0xa8, 0xc2,
        0xa7, 0xea, 0x30, 0xa5, 0x98, 0x52, 0xc3, 0x28, 0x86, 0x78, 0xd3, 0xe9, 0x09, 0xf4, 0x88, 0xa7, 0x8d,
        0x3c, 0x64, 0x60, 0x00, 0x09, 0xb3, 0xff, 0x00, 0x00, 0x8d, 0x3c, 0x69, 0xc0, 0x27, 0x8d, 0x3c, 0x69,
        0xe3, 0x4f, 0x1a, 0x72, 0x5c, 0x29, 0x66, 0x14, 0xb3, 0x0a, 0x59, 0x85, 0x2c, 0xc2, 0x96, 0x42, 0xb3,
        0x0a, 0x59, 0x85, 0x2c, 0xc2, 0x96, 0x61, 0x4b, 0x30, 0xa5, 0x84, 0xb0, 0x80, 0x00, 0x01, 0x08, 0x00,
        0xc5, 0xae, 0xff, 0x00, 0x09, 0xe3, 0x4f, 0x1a, 0x78, 0xd3, 0xc6, 0x00, 0x00, 0x10, 0x90, 0x88, 0x65,
        0x96, 0x14, 0x30, 0xa5, 0x10, 0x90, 0xa1, 0x84, 0x85, 0x2c, 0x32, 0xca, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x69, 0x78, 0xff, 0x00, 0x01, 0x3c, 0x69, 0xe3, 0x4f, 0x1a, 0x70, 0x00, 0x08, 0xc8, 0x52, 0xc2, 0x96,
        0x14, 0xb0, 0xa5, 0x85, 0x2c, 0x24, 0x29, 0x61, 0x4b, 0x0a, 0x58, 0x48, 0x52, 0x84, 0xf1, 0x80, 0x00,
        0x00, 0x00, 0x62, 0x85, 0xff, 0x00, 0x01, 0x3c, 0x69, 0xe3, 0x4f, 0x1a, 0x72, 0x78, 0xd3, 0xc6, 0x9e,
        0x34, 0xf1, 0xc2, 0xca, 0x21, 0x9c, 0x97, 0x0a, 0x4b, 0x85, 0x2c, 0xc2, 0x96, 0x61, 0x4b, 0x30, 0xa5,
        0x90, 0xac, 0xc2, 0x96, 0x61, 0x53, 0xd9, 0x85, 0x2c, 0xc2, 0xa7, 0xb3, 0x0a, 0x4a, 0x46, 0x9e, 0x30,
        0x00, 0x00, 0x00, 0x03, 0x64, 0xff, 0x00, 0x90, 0x87, 0xc1, 0x86, 0x1a, 0xf2, 0xc9, 0x25, 0xcb, 0x21,
        0xf0, 0x40, 0x00, 0x01, 0x85, 0xc5, 0x1e, 0x16, 0x27, 0xec, 0x11, 0x47, 0x85, 0x93, 0x4e, 0x61, 0x91,
        0x84, 0xe0, 0x2b, 0x9c, 0x02, 0x51, 0x08, 0x4a, 0x01, 0x04, 0xd9, 0x14, 0xa0, 0x00, 0x96, 0xff, 0x00,
        0x0f, 0x82, 0x67, 0xc1, 0x87, 0x44, 0xc3, 0x9f, 0x04, 0xc0, 0x00, 0x01, 0x81, 0xde, 0xc0, 0xe7, 0x19,
        0xc0, 0xc0, 0xe7, 0x48, 0x12, 0x0c, 0x24, 0x03, 0x09, 0x00, 0x86, 0x61, 0x10, 0x86, 0x60, 0x08, 0x00,
        0x00, 0x34, 0xab, 0xff, 0x00, 0x88, 0x4b, 0xa1, 0x25, 0x86, 0x29, 0x61, 0x4b, 0x30, 0x00, 0x00, 0x2f,
        0x8d, 0x39, 0x3c, 0x68, 0x23, 0x4e, 0x92, 0x72, 0x0a, 0x45, 0xb3, 0x80, 0xb6, 0x70, 0x0a, 0x05, 0x41,
        0x40, 0x04, 0x0a, 0x00, 0x11, 0xdd, 0xff, 0x00, 0x4e, 0x4d, 0x1a, 0x68, 0x93, 0xc4, 0x9a, 0x30, 0x9c,
        0x46, 0x13, 0x88, 0xc8, 0x12, 0xc0, 0x42, 0x90, 0x96, 0x02, 0x11, 0x89, 0x4a, 0x21, 0x01, 0x06, 0x44,
        0x11, 0x84, 0xe2, 0x30, 0x9c, 0x98, 0x04, 0x20, 0x3b, 0xf9, 0xff, 0x02, 0x24, 0x41, 0xa1, 0x08, 0xa5,
        0x13, 0x00, 0x00, 0x02, 0x08, 0xc2, 0x72, 0x08, 0xc4, 0x93, 0xc0, 0xc0, 0xc2, 0x40, 0x24, 0x66, 0x00,
        0x00, 0x00, 0x01, 0x28, 0x00, 0xb4, 0x42, 0xff, 0x02, 0x24, 0x83, 0xc1, 0x91, 0x5e, 0x19, 0x6b, 0x0c,
        0x78, 0x21, 0x20, 0x80, 0x24, 0x10, 0x0c, 0x0e, 0x29, 0xb0, 0x33, 0x44, 0x66, 0x03, 0x03, 0x34, 0x44,
        0x08, 0xb2, 0x11, 0xa1, 0x48, 0x44, 0x48, 0xd0, 0xa4, 0x20, 0x09, 0x38, 0x42, 0x08, 0xc4, 0x9c, 0x20,
        0x03, 0xd0, 0x90, 0x00, 0xe3, 0xf8, 0xff, 0x00, 0x04, 0xc2, 0x20, 0x98, 0x00, 0x00, 0x10, 0x00, 0x02,
        0x40, 0xd0, 0x44, 0x52, 0x09, 0x84, 0x52, 0x00, 0x82, 0x20, 0x10, 0x44, 0x4a, 0x07, 0x61, 0x89, 0x00,
        0x7d, 0x9c, 0xff, 0x01, 0x2a, 0x54, 0x1a, 0x14, 0x30, 0x4d, 0x8a, 0x4b, 0x2e, 0x29, 0x06, 0x85, 0x08,
        0x4a, 0x21, 0x09, 0x44, 0x25, 0xd1, 0xc7, 0x70, 0x9f, 0x50, 0x8d, 0x1d, 0xc4, 0xf3, 0xa3, 0x8a, 0x38,
        0xd3, 0xc7, 0x3c, 0xe4, 0x64, 0xfa, 0x44, 0xf3, 0x90, 0x88, 0x65, 0x94, 0x86, 0x12, 0x19, 0x65, 0x00,
        0xe4, 0x23, 0xa0, 0x00, 0x0c, 0xd8, 0xff, 0x01, 0x2c, 0xa2, 0x79, 0x13, 0xc7, 0x02, 0x34, 0xe0, 0x00,
        0x00, 0x85, 0x34, 0x24, 0x49, 0x63, 0x8e, 0x68, 0x48, 0x88, 0xe3, 0x9a, 0x34, 0xf8, 0x62, 0x70, 0x4f,
        0xc6, 0x27, 0x03, 0x03, 0x4a, 0x21, 0x30, 0x34, 0xa0, 0x0e, 0x26, 0x60, 0x9f, 0x15, 0xff, 0x00, 0x88,
        0x89, 0xa2, 0x44, 0x9a, 0x29, 0xa6, 0x89, 0x30, 0x88, 0x26, 0x11, 0x04, 0xc4, 0x90, 0x49, 0x21, 0x6c,
        0x04, 0x09, 0x0b, 0x45, 0xa1, 0x20, 0x80, 0x41, 0x20, 0x4c, 0x22, 0x09, 0x84, 0x40, 0x07, 0xa1, 0x85,
        0x50, 0x00, 0xbc, 0x15, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff,
        0xc2, 0x80, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x88, 0x88, 0x5e, 0x00, 0x00, 0x00, 0xff, 0xff, 0xff,
        0xff,
    ],
    &[0x80, 0x80, 0x01, 0x7f, 0xaa],
    &[0x88, 0x80, 0x01, 0x7f, 0xaa],
    &[0xa9, 0x81, 0x01, 0x7f],
    &[0x81, 0x81, 0x04, 0x6e, 0x6f, 0x70, 0x71],
    &[0x88, 0x80, 0x03, 0x03, 0x00, 0x04, 0x01, 0x05, 0x00],
    &[0xa0, 0x80, 0x03, 0x03, 0x0f, 0x04, 0x00, 0x05, 0x00],
    &[0x88, 0x80, 0x03, 0x03, 0x11, 0x04, 0x77, 0x05, 0x07],
    &[0xa8, 0x80, 0x03, 0x03, 0x12, 0x04, 0x44, 0x05, 0x44],
    &[0xa8, 0x80, 0x03, 0x03, 0x2a, 0x04, 0x11, 0x05, 0x11],
    &[0xa8, 0x80, 0x03, 0x03, 0x2b, 0x04, 0x11, 0x05, 0x11],
    &[0x88, 0x80, 0x03, 0x03, 0x42, 0x04, 0x40, 0x05, 0x80],
    &[0x80, 0x80, 0x03, 0x03, 0x46, 0x04, 0x04, 0x05, 0x82],
    &[0xa0, 0x80, 0x01, 0x00, 0x04],
    &[0x80, 0x80, 0x01, 0x00, 0x00],
    &[0x89, 0x81, 0x01, 0x40],
    &[0x81, 0x81, 0x01, 0x40],
    &[0x88, 0x80, 0x01, 0x00, 0x08],
    &[0x88, 0x80, 0x01, 0x00, 0x00],
    &[0x81, 0x81, 0x01, 0x19],
    &[0x81, 0x81, 0x01, 0x4a],
    &[0xa0, 0x80, 0x01, 0x15, 0x00],
    &[0xa8, 0x80, 0x03, 0x03, 0x0f, 0x04, 0x00, 0x05, 0x01],
    &[0x80, 0x80, 0x01, 0x00, 0x00],
    &[0x81, 0x81, 0x01, 0x19],
    &[0x84, 0x8c, 0x01, 0x08, 0x00, 0x77, 0x07, 0x02, 0x82, 0x40, 0x00, 0x09, 0xa4],
    &[0xa4, 0x8c, 0x01, 0x01, 0x23, 0x88],
    &[0x84, 0x8c, 0x01, 0x08, 0x00, 0x77, 0x07, 0x02, 0x82, 0x40, 0x00, 0x09, 0xa4],
    &[0x84, 0x8c, 0x01, 0x01, 0x23, 0x88],
    &[0xac, 0x8c, 0x00, 0x01, 0x00, 0xbb],
    &[0x84, 0x8c, 0x01, 0x08, 0x00, 0x77, 0x07, 0x02, 0x82, 0x40, 0x01, 0x0a, 0x27],
    &[0xac, 0x8c, 0x01, 0x01, 0x23, 0x88],
    &[0xac, 0x8c, 0x00, 0x01, 0x00, 0xbb],
    &[0xa4, 0x8c, 0x01, 0x08, 0x00, 0x77, 0x07, 0x02, 0x82, 0x40, 0x02, 0x8a, 0x25],
    &[0x84, 0x8c, 0x01, 0x01, 0x23, 0x88],
    &[0xa4, 0x8c, 0x00, 0x01, 0x00, 0xbb],
    &[0x8c, 0x8c, 0x01, 0x08, 0x00, 0x77, 0x07, 0x02, 0x82, 0x40, 0x03, 0x89, 0xa6],
    &[0x8c, 0x8c, 0x01, 0x01, 0x23, 0x88],
    &[0x84, 0x8c, 0x00, 0x01, 0x00, 0xbb],
    &[0xa4, 0x8c, 0x01, 0x08, 0x00, 0x77, 0x07, 0x02, 0x82, 0x40, 0x04, 0xca, 0x24],
    &[0x84, 0x8c, 0x01, 0x01, 0x23, 0x88],
    &[0xa4, 0x8c, 0x00, 0x01, 0x00, 0xbb],
    &[0xa4, 0x8c, 0x01, 0x08, 0x00, 0x77, 0x07, 0x02, 0x82, 0x40, 0x05, 0xc9, 0xa7],
    &[0x84, 0x8c, 0x01, 0x01, 0x23, 0x88],
    &[0xa4, 0x8c, 0x00, 0x01, 0x00, 0xbb],
    &[0xa0, 0x80, 0x01, 0x12, 0x04],
    &[0x23, 0x03, 0x1e, 0xea, 0xd9],
    &[0x7b, 0xdd, 0x7e],
    &[0x83, 0xee, 0x41, 0x7a, 0x2b, 0x7e, 0x4d, 0x64, 0x2b],
    &[0xfb, 0xde, 0xf7, 0xf4, 0xb7],
    &[0x4b, 0xd3, 0x8a],
    &[0x17, 0x82, 0x17, 0xee, 0x93, 0x79, 0x1c, 0xa5, 0x93, 0x0e, 0x16, 0xe5, 0x93, 0x0e, 0xcb, 0x66],
    &[0x6a, 0x4b, 0x06, 0xcd, 0x85, 0x4f],
    &[0x17, 0x6b, 0x55, 0x22, 0xd8, 0x6f],
    &[0xe8, 0xa2, 0x89, 0x7a, 0x07, 0xa6],
    &[0xcd, 0xea, 0x50, 0x0e, 0x0a, 0xee],
    &[0xf9, 0x66, 0x39, 0x35, 0x75, 0x51],
    &[
        0x5e, 0xcb, 0xdc, 0x1c, 0xf2, 0x30, 0xfa, 0x22, 0xf1, 0x47, 0xdd, 0x05, 0x0d, 0x00, 0xfd, 0xd4, 0x0c,
        0x0d, 0x14, 0xf4, 0x24, 0xfa, 0x4b, 0xb9, 0x9c, 0x2e, 0xbd, 0xcd, 0x26, 0xa7, 0xde, 0xc6, 0xf4, 0x61,
        0x32, 0x1d, 0xb2, 0x1e, 0x5f, 0x14, 0x30, 0x3b, 0xbb, 0x9b, 0x63,
    ],
    &[0xb8, 0x45, 0x3d, 0xb6, 0x18, 0x41],
    &[0xf5, 0x81, 0xd5, 0x9a, 0x51, 0xb6],
    &[0xd8, 0x7f, 0xcf, 0x9e, 0x74, 0x84, 0xc9, 0xd7, 0xf4, 0xf3, 0xce, 0xbe, 0x71],
    &[0x54, 0x0e, 0x50, 0x3f, 0xb3, 0x0a],
    &[0xc9, 0xe8, 0xac, 0xa0, 0x0e, 0xec],
    &[0xb3, 0x8a, 0x0f, 0x0c, 0x7c, 0x8e],
    &[0x3d, 0x37, 0x03, 0xf6, 0xd2, 0x33],
    &[0x0d, 0x99, 0x1c, 0xd7, 0xe2, 0x9d],
    &[0x74, 0x9c, 0x63, 0x72, 0xbb, 0x98],
    &[0x63, 0x97, 0x83, 0xd4, 0xa4, 0x93],
    &[0xb2, 0xd9, 0xfe, 0x07, 0x5d, 0xdd],
    &[0x97, 0x76, 0x45, 0x5d, 0x3b, 0x41],
    &[0x57, 0x06, 0x5f, 0x62, 0xdc],
    &[0x88, 0xd5, 0x88, 0xe8, 0x27, 0x51, 0x8b, 0xee, 0x28],
    &[0x32, 0x94, 0x29, 0x94],
    &[0x7c, 0x5b, 0x4a, 0x49],
    &[0x08, 0xac, 0x29, 0x3b],
    &[
        0x25, 0xf3, 0x49, 0xc3, 0xa5, 0x7b, 0x46, 0xca, 0xa5, 0x75, 0x47, 0xc4, 0xa5, 0x79, 0x46, 0xd8, 0xa5,
        0x78, 0x42, 0xcf, 0xa5, 0x69, 0x46, 0xce, 0xa5, 0x7d, 0x47, 0xd1, 0xa4, 0x60, 0x46, 0xd7, 0x25,
    ],
    &[
        0xf8, 0x46, 0xcf, 0x7c, 0x79, 0xce, 0xc6, 0x7b, 0x7b, 0xdc, 0xcb, 0x70, 0x6b, 0xca, 0xce, 0x6e, 0x62,
        0xd3,
    ],
];

/// The reply lengths after each of CONFIG_COMMANDS (0 means no reply).
pub const CONFIG_READS: [usize; 77] = [
    1, 1, 1, 1, 4, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 36, 1, 36, 1, 1, 36, 1, 1,
    36, 1, 1, 36, 1, 1, 36, 1, 1, 36, 1, 1, 1, 0, 1, 1, 0, 1, 68, 68, 68, 68, 1, 1, 5, 1, 1, 68, 68, 68, 68,
    68, 68, 68, 68, 1, 1, 1, 1, 1, 1, 1, 15,
];

/// The handshake commands and their reply lengths, in order.
///
/// Captured from our own sessions; the first bytes are the sender's masked forms and are encoded
/// by [`encode_command`] like every other command.
pub const HANDSHAKE: [(&[u8], usize); 5] = [
    (&[0x55, 0x7d, 0x55], 1),
    (&[0x8b, 0x8b], 128),
    (&[0x2f, 0x07, 0x33, 0x81, 0x08, 0x00, 0x08, 0x00], 8),
    (&[0x2f, 0x07, 0x33, 0x81, 0x20, 0x00, 0x06, 0x00], 6),
    (&[0x7e, 0x7e], 1),
];

/// The size of one stream read the app issues and the device fills: 52 blocks of 4096 bytes.
pub const STREAM_READ: usize = 212_992;

/// The size of the USB block the stream arrives in.
pub const STREAM_BLOCK: usize = 4096;

/// The four bytes the replay read on `0x82` repeated when the acquisition was not running.
///
/// The signal captures do not contain it, so it is the idle pattern rather than a quiet input.
pub const IDLE_WORD: [u8; 4] = [0x00, 0x00, 0x82, 0x02];

pub const HARDWARE: Hardware = Hardware {
    digital_channels: 16,
    analog_channels: 16,
    digital_rates_hz: &[500e6, 100e6, 50e6, 25e6, 12.5e6, 10e6, 6.25e6, 5e6, 4e6, 2.5e6, 2e6, 1e6],
    analog_rates_hz: &[50e6, 12.5e6, 6.25e6, 3.125e6, 1.5625e6, 781.25e3, 125e3, 5e3, 1e3, 100.0, 10.0],
    analog_range_volts: 10.0,
    adc_bits: 12,
    thresholds_volts: &[0.6, 0.9, 1.2, 1.65],
    digital_bandwidth_hz: 100e6,
    analog_bandwidth_hz: 5e6,
};

/// A standard USB device descriptor, as the device reports it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DeviceDescriptor {
    pub usb_version_bcd: u16,
    pub vendor_id: u16,
    pub product_id: u16,
    pub device_version_bcd: u16,
    /// bMaxPacketSize0. For a USB 3 device this is an exponent: 9 is 512 bytes.
    pub max_packet_size_0: u8,
    pub manufacturer_index: u8,
    pub product_index: u8,
    pub serial_index: u8,
    pub configurations: u8,
}

/// Why a descriptor could not be read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DescriptorError(pub &'static str);

impl std::fmt::Display for DescriptorError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.0)
    }
}

impl std::error::Error for DescriptorError {}

/// Reads the 18-byte standard device descriptor.
pub fn parse_device_descriptor(bytes: &[u8]) -> Result<DeviceDescriptor, DescriptorError> {
    if bytes.len() < 18 {
        return Err(DescriptorError("a device descriptor is 18 bytes"));
    }
    if bytes[0] != 18 {
        return Err(DescriptorError("the descriptor's bLength is not 18"));
    }
    if bytes[1] != 1 {
        return Err(DescriptorError("the descriptor's bDescriptorType is not 1 (device)"));
    }
    Ok(DeviceDescriptor {
        usb_version_bcd: u16::from_le_bytes([bytes[2], bytes[3]]),
        vendor_id: u16::from_le_bytes([bytes[8], bytes[9]]),
        product_id: u16::from_le_bytes([bytes[10], bytes[11]]),
        device_version_bcd: u16::from_le_bytes([bytes[12], bytes[13]]),
        max_packet_size_0: bytes[7],
        manufacturer_index: bytes[14],
        product_index: bytes[15],
        serial_index: bytes[16],
        configurations: bytes[17],
    })
}

/// The part of the active configuration this crate records.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Configuration {
    pub total_length: u16,
    pub interface_number: u8,
    pub interface_class: u8,
    pub endpoints: Vec<Endpoint>,
}

/// Reads the configuration descriptor's interfaces and endpoints, including each USB 3 endpoint
/// companion. Only the first interface is returned; the devices seen so far have one.
pub fn parse_configuration(bytes: &[u8]) -> Result<Configuration, DescriptorError> {
    if bytes.len() < 9 || bytes[1] != 2 {
        return Err(DescriptorError("not a configuration descriptor"));
    }
    let total_length = u16::from_le_bytes([bytes[2], bytes[3]]);
    let end = usize::from(total_length).min(bytes.len());
    let mut i = 0;
    let mut configuration = None;
    let mut current: Option<usize> = None;
    while i + 2 <= end {
        let length = usize::from(bytes[i]);
        if length < 2 || i + length > end {
            return Err(DescriptorError("descriptor length runs past the configuration"));
        }
        let kind = bytes[i + 1];
        match kind {
            4 => {
                if configuration.is_none() {
                    configuration = Some(Configuration {
                        total_length,
                        interface_number: bytes[i + 2],
                        interface_class: bytes[i + 5],
                        endpoints: Vec::new(),
                    });
                }
            }
            5 => {
                if let Some(c) = configuration.as_mut() {
                    let attributes = bytes[i + 3];
                    if attributes & 0x03 != 0x02 {
                        return Err(DescriptorError("an endpoint is not bulk"));
                    }
                    let address = bytes[i + 2];
                    c.endpoints.push(Endpoint {
                        address,
                        direction: if address & 0x80 != 0 { Direction::In } else { Direction::Out },
                        transfer: TransferType::Bulk,
                        max_packet_size: u16::from_le_bytes([bytes[i + 4], bytes[i + 5]]),
                        max_burst: None,
                    });
                    current = Some(c.endpoints.len() - 1);
                }
            }
            0x30 => {
                if let (Some(c), Some(index)) = (configuration.as_mut(), current)
                    && let Some(e) = c.endpoints.get_mut(index)
                {
                    e.max_burst = Some(bytes[i + 2]);
                }
            }
            _ => {}
        }
        i += length;
    }
    configuration.ok_or(DescriptorError("no interface in the configuration"))
}

#[cfg(test)]
mod tests {

    #[test]
    fn the_handshake_is_the_captured_one() {
        assert_eq!(HANDSHAKE.len(), 5);
        assert_eq!(HANDSHAKE.iter().map(|(_, r)| r).sum::<usize>(), 144);
        let mut first = HANDSHAKE[0].0.to_vec();
        encode_command(&mut first, 0x1122_3344, false);
        assert_eq!(first, [0x11, 0x4e, 0x77]);
    }

    #[test]
    fn the_configuration_replies_match_the_commands() {
        assert_eq!(CONFIG_READS.len(), CONFIG_COMMANDS.len());
        assert_eq!(CONFIG_READS.iter().sum::<usize>(), 1145);
        assert_eq!(CONFIG_READS[28], 36);
        assert_eq!(CONFIG_READS[76], 15);
    }

    #[test]
    fn the_configuration_sequence_is_the_captured_one() {
        let total: usize = CONFIG_COMMANDS.iter().map(|c| c.len()).sum();
        assert_eq!(CONFIG_COMMANDS.len(), 77);
        assert_eq!(total, 1432);
        let sum: u32 = CONFIG_COMMANDS.iter().flat_map(|c| c.iter()).map(|&b| u32::from(b)).sum();
        assert_eq!(sum, 139_170);
    }

    #[test]
    fn the_first_byte_is_masked_and_the_frame_flag_is_bit_three() {
        // The application's cmd1 for T = 0x11223344 went out as 11 4e 77 (plaintext 55 7d 55).
        let mut command = [0x55u8, 0x7d, 0x55];
        encode_command(&mut command, 0x1122_3344, false);
        assert_eq!(command, [0x11, 0x4e, 0x77]);
        let mut frame = [0x7fu8, 0xfc, 0x03];
        encode_command(&mut frame, 0x1122_3344, true);
        assert_eq!(frame[0], (0x57u8 | 0x08) ^ (0x44 & 0xd7));
        let mut small = [0x7fu8, 0xfc, 0x03];
        encode_command(&mut small, 0x1122_3344, false);
        assert_eq!(small[0], 0x57 ^ (0x44 & 0xd7));
    }

    #[test]
    fn the_token_command_matches_the_forced_token_runs() {
        // T = 0 with C = 0x82 gave a6 24 4b 35 8e on the device.
        assert_eq!(token_command(0, 0x82), [0xa6, 0x24, 0x4b, 0x35, 0x8e]);
        // T = 0x11223344 with C = 0x82 gave e2 60 78 17 9f.
        assert_eq!(token_command(0x1122_3344, 0x82), [0xe2, 0x60, 0x78, 0x17, 0x9f]);
        // T = 0xffffffff with C = 0x82 gave 71 db b4 ca 71.
        // T = 0xffffffff was captured with C = 0xaa: 71 db b4 ca 71.
        assert_eq!(token_command(0xffff_ffff, 0xaa), [0x71, 0xdb, 0xb4, 0xca, 0x71]);
    }

    #[test]
    fn a_frame_starts_with_the_prefix_and_the_marker() {
        let header = [0x3c, 0xff];
        let payload = [0u8; 4];
        let f = frame((&header, &payload), 0x7f);
        assert_eq!(&f[..6], &[0x7f, 0x7f, 0xfc, 0x03, 0x3c, 0xff]);
        assert_eq!(f.len(), 10);
    }

    #[test]
    fn the_image_pieces_rebuild_the_image() {
        let image: Vec<u8> = (0..(FRAME_PAYLOAD + 3 * (2 + FRAME_PAYLOAD) + 7))
            .map(|i| u8::try_from(i % 251).expect("modulo fits"))
            .collect();
        let pieces = image_pieces(&image);
        assert_eq!(pieces.len(), 4);
        assert_eq!(pieces[0].0, &[0xff, 0x00]);
        assert_eq!(pieces[0].1, &image[..FRAME_PAYLOAD]);
        assert_eq!(pieces[1].0, &image[FRAME_PAYLOAD..FRAME_PAYLOAD + 2]);
        assert_eq!(pieces[1].1, &image[FRAME_PAYLOAD + 2..FRAME_PAYLOAD + 2 + FRAME_PAYLOAD]);
        assert_eq!(pieces[3].0, &image[FRAME_PAYLOAD + 2 * 1020..FRAME_PAYLOAD + 2 * 1020 + 2]);
    }

    #[test]
    fn the_firmware_requests_cover_the_captured_download() {
        let total: usize = FIRMWARE_REQUESTS.iter().map(|(_, _, length)| length).sum();
        assert_eq!(total, 123_252);
        assert_eq!(FIRMWARE_REQUESTS[2], (0x0000, 0x2100, 896));
        assert_eq!(FIRMWARE_REQUESTS[30], (0x4003, 0x1000, 3572));
        assert_eq!(FIRMWARE_JUMP, (0x4000, 0xE020));
    }

    #[test]
    fn the_key_xors_from_byte_zero_and_is_its_own_inverse() {
        let mut buffer = [0u8; 8];
        apply_key(&mut buffer, 0x1122_3344);
        assert_eq!(buffer, [0x44, 0x33, 0x22, 0x11, 0x44, 0x33, 0x22, 0x11]);
        apply_key(&mut buffer, 0x1122_3344);
        assert_eq!(buffer, [0u8; 8]);
    }

    #[test]
    fn the_key_schedule_matches_the_measured_transitions() {
        for (before, after) in [
            (0x04b9_654f, 0xbf98_2a3b),
            (0x52a2_b567, 0x7a84_f67c),
            (0x34d0_5cbf, 0x83a4_9c8d),
            (0xe68e_9f1c, 0xfcb6_e8c0),
            (0xbbd3_8527, 0x93ff_2b1e),
            (0x0df3_f106, 0x99da_1d74),
        ] {
            assert_eq!(key_update(before), after);
        }
        for (before, after) in [
            (0x7b8a_6008, 0x70f5_82c9),
            (0x1e54_7502, 0x97ef_9769),
            (0x319a_3773, 0x95eb_88c2),
            (0x4a4e_9862, 0xf801_ef2f),
        ] {
            assert_eq!(key_update(before), after);
        }
    }

    #[test]
    fn a_digital_byte_is_eight_samples_most_significant_first() {
        assert_eq!(digital_samples(0xff), [true; 8]);
        assert_eq!(digital_samples(0x00), [false; 8]);
        assert_eq!(digital_samples(0xe0), [true, true, true, false, false, false, false, false]);
        assert_eq!(digital_samples(0x01), [false, false, false, false, false, false, false, true]);
    }

    #[test]
    fn the_stream_read_is_whole_blocks() {
        assert_eq!(STREAM_READ % STREAM_BLOCK, 0);
        assert_eq!(STREAM_READ / STREAM_BLOCK, 52);
        assert_eq!(IDLE_WORD, [0x00, 0x00, 0x82, 0x02]);
    }
    use super::*;

    /// Our own probe of the connected device on 2026-12-05; the same bytes are in
    /// ../fixtures/descriptors-2026-12-05.txt.
    const DEVICE: &str = "12 01 00 03 00 00 00 09 a9 21 06 10 00 00 01 02 04 01";
    const CONFIG: &str = "09 02 39 00 01 01 00 80 64 09 04 00 00 03 ff 00 00 00 \
                          07 05 01 02 00 04 00 06 30 00 00 00 00 \
                          07 05 81 02 00 04 00 06 30 00 00 00 00 \
                          07 05 82 02 00 04 00 06 30 0f 00 00 00";

    fn bytes(text: &str) -> Vec<u8> {
        text.split_whitespace().map(|b| u8::from_str_radix(b, 16).expect("hex")).collect()
    }

    #[test]
    fn a_live_pair_write_is_plain_key_xored() {
        let mut buffer = [0xdf, 0x33, 0x46, 0xe6, 0xca];
        encode_plain(&mut buffer, 0xcca0_147a);
        assert_eq!(buffer, [0xa5, 0x27, 0xe6, 0x2a, 0xb0]);
    }

    #[test]
    fn the_device_descriptor_parses() {
        let d = parse_device_descriptor(&bytes(DEVICE)).unwrap();
        assert_eq!(d.vendor_id, VENDOR_ID);
        assert_eq!(d.product_id, PRODUCT_ID);
        assert_eq!(d.usb_version_bcd, 0x0300, "USB 3.0");
        assert_eq!(d.device_version_bcd, 0);
        assert_eq!(d.max_packet_size_0, 9, "nine is the USB 3 exponent for 512 bytes");
        assert_eq!((d.manufacturer_index, d.product_index, d.serial_index), (1, 2, 4));
        assert_eq!(d.configurations, 1);
    }

    #[test]
    fn a_short_or_wrong_device_descriptor_is_refused() {
        assert_eq!(parse_device_descriptor(&[0x12]).unwrap_err().0, "a device descriptor is 18 bytes");
        let mut wrong = bytes(DEVICE);
        wrong[0] = 19;
        assert!(parse_device_descriptor(&wrong).is_err());
        let mut wrong = bytes(DEVICE);
        wrong[1] = 2;
        assert!(parse_device_descriptor(&wrong).is_err());
    }

    #[test]
    fn the_configuration_has_the_three_bulk_endpoints() {
        let c = parse_configuration(&bytes(CONFIG)).unwrap();
        assert_eq!(c.total_length, 57);
        assert_eq!(c.interface_number, INTERFACE_NUMBER);
        assert_eq!(c.interface_class, INTERFACE_CLASS);
        assert_eq!(c.endpoints, ENDPOINTS.to_vec());
        assert_eq!(DATA_IN.service_bytes(), 16 * 1024);
        assert_eq!(COMMAND_OUT.service_bytes(), 1024);
        assert!(COMMAND_OUT.is(0x01) && !COMMAND_OUT.is(0x81));
    }

    #[test]
    fn a_broken_configuration_is_refused() {
        let mut bad = bytes(CONFIG);
        bad[0] = 8;
        assert!(parse_configuration(&bad).is_err());
        let mut bad = bytes(CONFIG);
        bad[1] = 3;
        assert!(parse_configuration(&bad).is_err());
        let mut bad = bytes(CONFIG);
        bad[18 + 3] = 0x03;
        assert_eq!(parse_configuration(&bad).unwrap_err().0, "an endpoint is not bulk");
        let empty = [0x09, 0x02, 0x09, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00];
        assert_eq!(parse_configuration(&empty).unwrap_err().0, "no interface in the configuration");
    }

    /// The fixture and these tests must not drift apart.
    #[test]
    fn the_fixture_carries_the_same_bytes() {
        let text = include_str!("../../fixtures/descriptors-2026-12-05.txt");
        let (mut device, mut config) = (None, None);
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let mut parts = line.split_whitespace();
            let name = parts.next().unwrap_or_default();
            let hex = parts.collect::<Vec<_>>().join(" ");
            match name {
                "device_descriptor" => device = Some(hex),
                "configuration_descriptor" => config = Some(hex),
                _ => {}
            }
        }
        assert_eq!(device.as_deref(), Some(DEVICE));
        assert_eq!(config.as_deref(), Some(CONFIG));
    }

    #[test]
    fn the_hardware_figures_are_sane() {
        assert_eq!(HARDWARE.digital_channels, 16);
        assert_eq!(HARDWARE.analog_channels, 16);
        assert!(HARDWARE.digital_rates_hz.windows(2).all(|w| w[0] > w[1]), "fastest first");
        assert!(HARDWARE.analog_rates_hz.windows(2).all(|w| w[0] > w[1]), "fastest first");
        assert!(HARDWARE.thresholds_volts.windows(2).all(|w| w[0] < w[1]), "ascending");
        assert!((HARDWARE.analog_range_volts - 10.0).abs() < f64::EPSILON, "the datasheet gives +/-10 V");
        assert_eq!(HARDWARE.adc_bits, 12);
        assert_eq!(ENDPOINTS.len(), 3);
    }
}
