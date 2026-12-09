//! What the bootloader answers on the control endpoint: its descriptors and the standard
//! requests a host needs to enumerate a high-speed device with one bulk endpoint pair. The
//! registers are in the program (`usb2.rs`); this part is plain data and is tested on the
//! computer.

/// Packet size of the control endpoint.
pub const EP0_BYTES: usize = 64;
/// Packet size of the bulk endpoints at high speed.
pub const BULK_BYTES: usize = 512;
/// Commands arrive on this endpoint.
pub const COMMAND_ENDPOINT: u8 = 0x02;
/// Replies leave on this endpoint.
pub const REPLY_ENDPOINT: u8 = 0x82;

/// The device descriptor. `1a86:5537` is what the vendor's firmware and the open project's
/// bootloader report; whether a bootloader of ours gets an ID of its own is an open decision.
pub const DEVICE: [u8; 18] =
    [18, 1, 0x00, 0x02, 0xFF, 0x00, 0x00, 64, 0x86, 0x1A, 0x37, 0x55, 0x00, 0x01, 0, 0, 0, 1];

/// The device qualifier: the same device at the other speed, which is not offered.
pub const QUALIFIER: [u8; 10] = [10, 6, 0x00, 0x02, 0xFF, 0x00, 0x00, 64, 1, 0];

/// One configuration with one vendor-specific interface: commands out, replies in.
pub const CONFIGURATION: [u8; 32] = [
    9,
    2,
    32,
    0,
    1,
    1,
    0,
    0x80,
    50, // configuration: bus powered, 100 mA
    9,
    4,
    0,
    0,
    2,
    0xFF,
    0x00,
    0x00,
    0, // interface 0
    7,
    5,
    COMMAND_ENDPOINT,
    2,
    0x00,
    0x02,
    0, // bulk out, 512 bytes
    7,
    5,
    REPLY_ENDPOINT,
    2,
    0x00,
    0x02,
    0, // bulk in, 512 bytes
];

/// String descriptor 0: the only language is US English. There are no strings yet.
pub const LANGUAGES: [u8; 4] = [4, 3, 0x09, 0x04];

const GET_STATUS: u8 = 0;
const CLEAR_FEATURE: u8 = 1;
const SET_ADDRESS: u8 = 5;
const GET_DESCRIPTOR: u8 = 6;
const GET_CONFIGURATION: u8 = 8;
const SET_CONFIGURATION: u8 = 9;

/// What to do with a request on the control endpoint.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Control {
    /// Send these bytes (already cut to the length the host asked for).
    Data(&'static [u8]),
    /// Acknowledge, then answer at this address.
    SetAddress(u8),
    /// Acknowledge and remember the configuration (0 or 1).
    SetConfiguration(u8),
    /// Acknowledge and start this endpoint's data toggle again.
    ClearHalt(u8),
    /// Not supported: stall.
    Stall,
}

/// Decides a setup packet. `configuration` is the value last set.
pub fn control(setup: &[u8; 8], configuration: u8) -> Control {
    let [kind, request, value_low, value_high, index_low, _, length_low, length_high] = *setup;
    if kind & 0x60 != 0 {
        return Control::Stall; // class and vendor requests: none yet
    }
    let data: &'static [u8] = match request {
        GET_DESCRIPTOR => match (value_high, value_low) {
            (1, _) => &DEVICE,
            (2, _) => &CONFIGURATION,
            (3, 0) => &LANGUAGES,
            (6, _) => &QUALIFIER,
            _ => return Control::Stall,
        },
        GET_STATUS => &[0, 0],
        GET_CONFIGURATION => {
            if configuration == 0 {
                &[0]
            } else {
                &[1]
            }
        }
        SET_ADDRESS => return Control::SetAddress(value_low & 0x7F),
        SET_CONFIGURATION if value_low <= 1 => return Control::SetConfiguration(value_low),
        CLEAR_FEATURE => return Control::ClearHalt(index_low),
        _ => return Control::Stall,
    };
    let requested = usize::from(u16::from_le_bytes([length_low, length_high]));
    Control::Data(data.get(..requested).unwrap_or(data))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn get_descriptor(kind: u8, index: u8, length: u16) -> [u8; 8] {
        let [low, high] = length.to_le_bytes();
        [0x80, GET_DESCRIPTOR, index, kind, 0, 0, low, high]
    }

    #[test]
    fn the_descriptors_say_their_own_length_and_fit_one_packet() {
        assert_eq!(usize::from(DEVICE[0]), DEVICE.len());
        assert_eq!(usize::from(QUALIFIER[0]), QUALIFIER.len());
        assert_eq!(usize::from(LANGUAGES[0]), LANGUAGES.len());
        assert_eq!(
            usize::from(u16::from_le_bytes([CONFIGURATION[2], CONFIGURATION[3]])),
            CONFIGURATION.len()
        );
        // The control endpoint sends one packet per request and never a second one.
        for length in [DEVICE.len(), QUALIFIER.len(), CONFIGURATION.len(), LANGUAGES.len()] {
            assert!(length < EP0_BYTES);
        }
        assert_eq!(usize::from(DEVICE[7]), EP0_BYTES);
    }

    #[test]
    fn the_configuration_lists_the_two_bulk_endpoints() {
        let mut at = 0;
        let mut endpoints = Vec::new();
        while at < CONFIGURATION.len() {
            let length = usize::from(CONFIGURATION[at]);
            if CONFIGURATION[at + 1] == 5 {
                let size = u16::from_le_bytes([CONFIGURATION[at + 4], CONFIGURATION[at + 5]]);
                endpoints.push((CONFIGURATION[at + 2], CONFIGURATION[at + 3], usize::from(size)));
            }
            at += length;
        }
        assert_eq!(at, CONFIGURATION.len());
        assert_eq!(endpoints, [(COMMAND_ENDPOINT, 2, BULK_BYTES), (REPLY_ENDPOINT, 2, BULK_BYTES)]);
        assert_eq!(usize::from(CONFIGURATION[9 + 4]), endpoints.len());
    }

    #[test]
    fn a_descriptor_is_cut_to_what_the_host_asks_for() {
        assert_eq!(control(&get_descriptor(1, 0, 64), 0), Control::Data(&DEVICE));
        assert_eq!(control(&get_descriptor(1, 0, 8), 0), Control::Data(&DEVICE[..8]));
        assert_eq!(control(&get_descriptor(2, 0, 9), 0), Control::Data(&CONFIGURATION[..9]));
        assert_eq!(control(&get_descriptor(2, 0, 255), 0), Control::Data(&CONFIGURATION));
        assert_eq!(control(&get_descriptor(6, 0, 10), 0), Control::Data(&QUALIFIER));
        assert_eq!(control(&get_descriptor(3, 0, 255), 0), Control::Data(&LANGUAGES));
    }

    #[test]
    fn what_is_not_there_is_stalled() {
        assert_eq!(control(&get_descriptor(3, 1, 255), 0), Control::Stall, "there are no strings");
        assert_eq!(control(&get_descriptor(7, 0, 255), 0), Control::Stall, "no other-speed configuration");
        assert_eq!(control(&[0xC0, 0x01, 0, 0, 0, 0, 16, 0], 0), Control::Stall, "a vendor request");
        assert_eq!(control(&[0x00, 3, 0, 0, 0, 0, 0, 0], 0), Control::Stall, "SET_FEATURE");
        assert_eq!(control(&[0x00, SET_CONFIGURATION, 2, 0, 0, 0, 0, 0], 0), Control::Stall);
    }

    #[test]
    fn address_configuration_and_halt() {
        assert_eq!(control(&[0x00, SET_ADDRESS, 23, 0, 0, 0, 0, 0], 0), Control::SetAddress(23));
        assert_eq!(control(&[0x00, SET_CONFIGURATION, 1, 0, 0, 0, 0, 0], 0), Control::SetConfiguration(1));
        assert_eq!(control(&[0x00, SET_CONFIGURATION, 0, 0, 0, 0, 0, 0], 1), Control::SetConfiguration(0));
        assert_eq!(control(&[0x80, GET_CONFIGURATION, 0, 0, 0, 0, 1, 0], 0), Control::Data(&[0]));
        assert_eq!(control(&[0x80, GET_CONFIGURATION, 0, 0, 0, 0, 1, 0], 1), Control::Data(&[1]));
        assert_eq!(control(&[0x80, GET_STATUS, 0, 0, 0, 0, 2, 0], 1), Control::Data(&[0, 0]));
        assert_eq!(control(&[0x02, CLEAR_FEATURE, 0, 0, 0x82, 0, 0, 0], 1), Control::ClearHalt(0x82));
    }
}
