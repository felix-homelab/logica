//! What the device says about itself at SuperSpeed, and what it does with a request on the
//! control endpoint there. The same device as on USB 2 (`names.rs`): the same IDs, names, serial
//! number and Microsoft descriptors, so a computer keeps the driver it has.
//!
//! What SuperSpeed asks for beyond USB 2 is from the USB 3 specification as
//! `firmware/usb3-research.md` (section 4) has it: 512-byte packets on the control endpoint,
//! 1,024 on bulk, a companion descriptor behind every endpoint, and two more capabilities in
//! the binary object store.

use logica_dla_bootloader::usb::{self, COMMAND_ENDPOINT, REPLY_ENDPOINT};

use crate::failure::{ANNOUNCES_4, ANNOUNCES_5};
use crate::names::{MANUFACTURER_STRING, PRODUCT_STRING};

/// Packet size of the control endpoint and of the bulk endpoints at SuperSpeed.
pub const EP0_BYTES: usize = 512;
pub const BULK_BYTES: usize = 1024;

/// The device descriptor: USB 3.0, and 9 for the control endpoint's packet size, which means
/// two to the power of 9.
pub const DEVICE: [u8; 18] = [
    18,
    1,
    0x00,
    0x03,
    0xFF,
    0x00,
    0x00,
    9,
    0x86,
    0x1A,
    0x37,
    0x55,
    0x00,
    0x01,
    MANUFACTURER_STRING,
    PRODUCT_STRING,
    1,
    1,
];

/// The endpoint a stream of samples leaves on. So far it carries a test pattern.
pub const STREAM_ENDPOINT: u8 = 0x81;
/// How many packets the stream endpoint sends in one burst at most.
pub const STREAM_BURST: u8 = 16;

/// One configuration with one vendor-specific interface: commands out, replies in and the
/// stream in, each endpoint followed by its companion (a burst on the stream only).
pub const CONFIGURATION: [u8; 57] = [
    9,
    2,
    57,
    0,
    1,
    1,
    0,
    0x80,
    12, // configuration: bus powered, 96 mA in units of 8
    9,
    4,
    0,
    0,
    3,
    0xFF,
    0x00,
    0x00,
    0, // interface 0
    7,
    5,
    COMMAND_ENDPOINT,
    2,
    0x00,
    0x04,
    0, // bulk out, 1,024 bytes
    6,
    0x30,
    0,
    0,
    0,
    0, // its companion
    7,
    5,
    REPLY_ENDPOINT,
    2,
    0x00,
    0x04,
    0, // bulk in, 1,024 bytes
    6,
    0x30,
    0,
    0,
    0,
    0, // its companion
    7,
    5,
    STREAM_ENDPOINT,
    2,
    0x00,
    0x04,
    0, // bulk in, 1,024 bytes
    6,
    0x30,
    STREAM_BURST - 1,
    0,
    0,
    0, // its companion: bursts of sixteen packets
];

/// The same with a shorter longest burst on the stream, for the bench ([`ANNOUNCES_4`]).
static BURSTS_OF_4: [u8; 57] = with_bursts_of(4);
static BURSTS_OF_5: [u8; 57] = with_bursts_of(5);

const fn with_bursts_of(packets: u8) -> [u8; 57] {
    let mut configuration = CONFIGURATION;
    configuration[53] = packets - 1;
    configuration
}

fn announced(behaviour: u8) -> &'static [u8] {
    if behaviour & ANNOUNCES_4 != 0 {
        &BURSTS_OF_4
    } else if behaviour & ANNOUNCES_5 != 0 {
        &BURSTS_OF_5
    } else {
        &CONFIGURATION
    }
}

/// The binary object store at SuperSpeed: the USB 2.0 extension (link power management, which
/// a SuperSpeed device has to name), the SuperSpeed capability (high speed and SuperSpeed,
/// everything works from high speed on, the longest exit latencies the fields allow), and the
/// Microsoft platform capability of the USB 2 device.
pub const BOS: [u8; 50] = {
    let mut bos = [0; 50];
    let head =
        [5, 0x0F, 50, 0, 3, 7, 0x10, 0x02, 0x02, 0, 0, 0, 10, 0x10, 0x03, 0, 0x0C, 0x00, 2, 10, 0xFF, 0x07];
    let mut at = 0;
    while at < head.len() {
        bos[at] = head[at];
        at += 1;
    }
    while at < 50 {
        bos[at] = usb::BOS[at - 17];
        at += 1;
    }
    bos
};

const GET_STATUS: u8 = 0;
const CLEAR_FEATURE: u8 = 1;
const SET_FEATURE: u8 = 3;
const SET_ADDRESS: u8 = 5;
const GET_DESCRIPTOR: u8 = 6;
const SET_SEL: u8 = 0x30;
const SET_ISOCHRONOUS_DELAY: u8 = 0x31;

/// What to do with a request on the control endpoint.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Control {
    /// Send these bytes (already cut to the length the host asked for).
    Data(&'static [u8]),
    /// Acknowledge, then answer at this address once the request is finished.
    SetAddress(u8),
    /// Acknowledge and remember the configuration (0 or 1).
    SetConfiguration(u8),
    /// Acknowledge and start this endpoint's sequence again.
    ClearHalt(u8),
    /// Acknowledge; nothing else to do.
    Acknowledge,
    /// Take the data the host sends with the request, and acknowledge. What it says is not used.
    TakeData,
    /// Not supported: stall.
    Stall,
}

/// Decides a setup packet at SuperSpeed. `configuration` is the value last set, `behaviour` what the
/// bench has switched on.
pub fn control(setup: &[u8; 8], configuration: u8, behaviour: u8) -> Control {
    let [kind, request, value_low, value_high, _, _, length_low, length_high] = *setup;
    let requested = usize::from(u16::from_le_bytes([length_low, length_high]));
    let cut = |data: &'static [u8]| Control::Data(data.get(..requested).unwrap_or(data));
    if kind & 0x60 == 0 {
        match (request, value_high) {
            (GET_DESCRIPTOR, 1) => return cut(&DEVICE),
            (GET_DESCRIPTOR, 2) => return cut(announced(behaviour)),
            (GET_DESCRIPTOR, 0x0F) => return cut(&BOS),
            // No other speed is described at SuperSpeed.
            (GET_DESCRIPTOR, 6 | 7) => return Control::Stall,
            // The host's exit latencies: six bytes that this device has no use for.
            (SET_SEL, _) => return Control::TakeData,
            (SET_ISOCHRONOUS_DELAY, _) => return Control::Acknowledge,
            // U1, U2 and their like are switched by the host; the link does the rest.
            (SET_FEATURE | CLEAR_FEATURE, _) if kind == 0x00 => return Control::Acknowledge,
            // "Self powered" is bit 0; the bits for U1 and U2 stay 0.
            (GET_STATUS, _) if kind == 0x80 => return cut(&[0, 0]),
            (SET_ADDRESS, _) => return Control::SetAddress(value_low & 0x7F),
            _ => {}
        }
    }
    // The languages, the Microsoft request, configuration and halt are as on USB 2.
    match usb::control(setup, configuration) {
        usb::Control::Data(data) => Control::Data(data),
        usb::Control::SetAddress(address) => Control::SetAddress(address),
        usb::Control::SetConfiguration(value) => Control::SetConfiguration(value),
        usb::Control::ClearHalt(endpoint) => Control::ClearHalt(endpoint),
        usb::Control::Stall => Control::Stall,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn control(setup: &[u8; 8], configuration: u8) -> Control {
        super::control(setup, configuration, 0)
    }

    fn get_descriptor(kind: u8, index: u8, length: u16) -> [u8; 8] {
        let [low, high] = length.to_le_bytes();
        [0x80, GET_DESCRIPTOR, index, kind, 0, 0, low, high]
    }

    #[test]
    fn the_descriptors_say_their_own_length() {
        assert_eq!(usize::from(DEVICE[0]), DEVICE.len());
        assert_eq!(1usize << DEVICE[7], EP0_BYTES);
        assert_eq!(DEVICE[2..4], [0x00, 0x03]);
        assert_eq!(
            DEVICE[8..],
            crate::names::DEVICE[8..],
            "the same IDs, names and serial number as on USB 2"
        );
        assert_eq!(
            usize::from(u16::from_le_bytes([CONFIGURATION[2], CONFIGURATION[3]])),
            CONFIGURATION.len()
        );
        assert_eq!(usize::from(u16::from_le_bytes([BOS[2], BOS[3]])), BOS.len());
    }

    #[test]
    fn every_endpoint_is_followed_by_its_companion() {
        let mut at = 0;
        let mut seen = Vec::new();
        while at < CONFIGURATION.len() {
            let length = usize::from(CONFIGURATION[at]);
            seen.push((CONFIGURATION[at + 1], length));
            if CONFIGURATION[at + 1] == 5 {
                let size = u16::from_le_bytes([CONFIGURATION[at + 4], CONFIGURATION[at + 5]]);
                assert_eq!(usize::from(size), BULK_BYTES);
            }
            at += length;
        }
        assert_eq!(at, CONFIGURATION.len());
        assert_eq!(seen, [(2, 9), (4, 9), (5, 7), (0x30, 6), (5, 7), (0x30, 6), (5, 7), (0x30, 6)]);
        assert_eq!(usize::from(CONFIGURATION[13]), seen.iter().filter(|&&(kind, _)| kind == 5).count());
        assert_eq!((CONFIGURATION[46], CONFIGURATION[53]), (STREAM_ENDPOINT, STREAM_BURST - 1));
        assert_eq!((CONFIGURATION[20], CONFIGURATION[33]), (COMMAND_ENDPOINT, REPLY_ENDPOINT));
    }

    #[test]
    fn the_object_store_has_three_capabilities_that_fill_it() {
        let mut at = 5;
        let mut kinds = Vec::new();
        while at < BOS.len() {
            assert_eq!(BOS[at + 1], 0x10);
            kinds.push(BOS[at + 2]);
            at += usize::from(BOS[at]);
        }
        assert_eq!(at, BOS.len());
        assert_eq!(kinds, [2, 3, 5]);
        assert_eq!(usize::from(BOS[4]), kinds.len());
        assert_ne!(BOS[8] & 0x02, 0, "link power management is named");
        assert_eq!(BOS[22..], usb::BOS[5..], "Microsoft's capability is the USB 2 device's");
    }

    #[test]
    fn superspeed_descriptors_are_served_and_cut() {
        assert_eq!(control(&get_descriptor(1, 0, 18), 0), Control::Data(&DEVICE));
        assert_eq!(control(&get_descriptor(1, 0, 8), 0), Control::Data(&DEVICE[..8]));
        assert_eq!(control(&get_descriptor(2, 0, 9), 0), Control::Data(&CONFIGURATION[..9]));
        assert_eq!(control(&get_descriptor(2, 0, 512), 0), Control::Data(&CONFIGURATION));
        assert_eq!(control(&get_descriptor(0x0F, 0, 5), 0), Control::Data(&BOS[..5]));
        assert_eq!(control(&get_descriptor(0x0F, 0, 50), 0), Control::Data(&BOS));
        assert_eq!(control(&get_descriptor(6, 0, 10), 0), Control::Stall, "no qualifier at SuperSpeed");
        assert_eq!(control(&get_descriptor(7, 0, 10), 0), Control::Stall);
    }

    #[test]
    fn the_bench_can_have_shorter_bursts_announced_and_nothing_else_changes() {
        let others = !(ANNOUNCES_4 | ANNOUNCES_5);
        for (behaviour, burst) in [(0, 16), (others, 16), (ANNOUNCES_4, 4), (ANNOUNCES_5, 5)] {
            let mut expected = CONFIGURATION;
            expected[53] = burst - 1;
            let said = super::control(&get_descriptor(2, 0, 512), 0, behaviour);
            let Control::Data(said) = said else { panic!("no configuration") };
            assert_eq!(said, expected, "{behaviour:#x}");
        }
    }

    #[test]
    fn strings_and_the_microsoft_request_are_the_usb_2_device_s() {
        assert_eq!(control(&get_descriptor(3, 1, 255), 0), Control::Data(&usb::SERIAL));
        assert_eq!(control(&get_descriptor(3, 0, 255), 0), Control::Data(&usb::LANGUAGES));
        let fetch = [0xC0, usb::MS_VENDOR_CODE, 0, 0, 7, 0, 30, 0];
        assert_eq!(control(&fetch, 0), Control::Data(&usb::MS_OS_20));
        assert_eq!(control(&[0xC0, 0x05, 0, 0, 0, 0, 16, 0], 0), Control::Stall);
    }

    #[test]
    fn what_superspeed_hosts_send_besides_is_taken() {
        assert_eq!(control(&[0x00, SET_SEL, 0, 0, 0, 0, 6, 0], 0), Control::TakeData);
        assert_eq!(control(&[0x00, SET_ISOCHRONOUS_DELAY, 40, 0, 0, 0, 0, 0], 0), Control::Acknowledge);
        assert_eq!(control(&[0x00, SET_FEATURE, 48, 0, 0, 0, 0, 0], 1), Control::Acknowledge, "U1");
        assert_eq!(control(&[0x00, CLEAR_FEATURE, 49, 0, 0, 0, 0, 0], 1), Control::Acknowledge, "U2");
        assert_eq!(control(&[0x80, GET_STATUS, 0, 0, 0, 0, 2, 0], 1), Control::Data(&[0, 0]));
        assert_eq!(control(&[0x00, SET_ADDRESS, 23, 0, 0, 0, 0, 0], 0), Control::SetAddress(23));
        assert_eq!(control(&[0x00, 9, 1, 0, 0, 0, 0, 0], 0), Control::SetConfiguration(1));
        assert_eq!(control(&[0x02, CLEAR_FEATURE, 0, 0, 0x82, 0, 0, 0], 1), Control::ClearHalt(0x82));
        assert_eq!(control(&[0x00, 9, 2, 0, 0, 0, 0, 0], 0), Control::Stall);
    }

    #[test]
    fn the_hosts_stop_of_a_stream_is_a_cleared_halt_on_the_stream_endpoint() {
        // what a host sends when it stops a relay (the driver's `restart_endpoint`): the
        // block's code ends the stream on it, counted or not (`usb3_block.rs`)
        let stop = [0x02, CLEAR_FEATURE, 0, 0, STREAM_ENDPOINT, 0, 0, 0];
        assert_eq!(control(&stop, 1), Control::ClearHalt(STREAM_ENDPOINT));
        assert_eq!(STREAM_ENDPOINT, 0x81);
    }
}
