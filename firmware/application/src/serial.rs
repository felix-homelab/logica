//! The analyser's serial number: the chip's own ID as sixteen hex digits, given as USB string 1
//! on both links. It replaces the fixed `1337` of the bootloader's descriptors.
//!
//! The device descriptors say which string it is, so this answers them too: with no ID to
//! report they point to none, rather than to a number that every unit shares.

use logica_dla_bootloader::usb;

use crate::usb3_control;

const DIGITS: usize = 16;
/// The string descriptor's two head bytes and two bytes per digit.
const DESCRIPTOR_BYTES: usize = 2 + 2 * DIGITS;
/// Where the device descriptor names the serial number's string.
const INDEX_AT: usize = 16;
const GET_DESCRIPTOR: u8 = 6;
const DEVICE_KIND: u8 = 1;
const STRING_KIND: u8 = 3;
const SERIAL_STRING: u8 = 1;

/// The descriptors that depend on the chip's ID.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Serial {
    string: Option<[u8; DESCRIPTOR_BYTES]>,
    usb2: [u8; 18],
    usb3: [u8; 18],
}

/// What this has to say about a setup packet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer<'a> {
    /// Send these bytes (already cut to the length the host asked for).
    Data(&'a [u8]),
    /// Stall: there is no such string.
    Stall,
    /// Not one of these requests: the link's own control answers it.
    Other,
}

impl Default for Serial {
    fn default() -> Self {
        Self::new(None)
    }
}

impl Serial {
    /// From the eight bytes of the chip's ID; `None` when they could not be read. All zeros and
    /// all ones are what an unwritten or unreadable place reads as, and count as no ID.
    #[must_use]
    pub const fn new(id: Option<[u8; 8]>) -> Self {
        let string = match id {
            Some(id) if !all(&id, 0x00) && !all(&id, 0xFF) => Some(descriptor(&id)),
            _ => None,
        };
        let mut usb2 = usb::DEVICE;
        let mut usb3 = usb3_control::DEVICE;
        if string.is_none() {
            usb2[INDEX_AT] = 0;
            usb3[INDEX_AT] = 0;
        }
        Self { string, usb2, usb3 }
    }

    /// The answer to a setup packet on USB 2.
    #[must_use]
    pub fn usb2(&self, setup: &[u8; 8]) -> Answer<'_> {
        self.answer(setup, &self.usb2)
    }

    /// The answer to a setup packet at SuperSpeed.
    #[must_use]
    pub fn usb3(&self, setup: &[u8; 8]) -> Answer<'_> {
        self.answer(setup, &self.usb3)
    }

    fn answer<'a>(&'a self, setup: &[u8; 8], device: &'a [u8; 18]) -> Answer<'a> {
        let [kind, request, index, descriptor, _, _, length_low, length_high] = *setup;
        if kind & 0x60 != 0 || request != GET_DESCRIPTOR {
            return Answer::Other;
        }
        let data: &[u8] = match (descriptor, index) {
            (DEVICE_KIND, _) => device,
            (STRING_KIND, SERIAL_STRING) => match &self.string {
                Some(string) => string,
                None => return Answer::Stall,
            },
            _ => return Answer::Other,
        };
        let requested = usize::from(u16::from_le_bytes([length_low, length_high]));
        Answer::Data(data.get(..requested).unwrap_or(data))
    }
}

const fn all(id: &[u8; 8], value: u8) -> bool {
    let mut at = 0;
    while at < id.len() {
        if id[at] != value {
            return false;
        }
        at += 1;
    }
    true
}

/// String descriptor 1: the ID's bytes in the order they are read, two upper-case hex digits
/// each, in UTF-16.
const fn descriptor(id: &[u8; 8]) -> [u8; DESCRIPTOR_BYTES] {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut out = [0; DESCRIPTOR_BYTES];
    // the length fits a byte: 34
    out[0] = 34;
    out[1] = STRING_KIND;
    let mut at = 0;
    while at < id.len() {
        out[2 + 4 * at] = HEX[(id[at] >> 4) as usize];
        out[4 + 4 * at] = HEX[(id[at] & 0x0F) as usize];
        at += 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: [u8; 8] = [0x01, 0x23, 0x45, 0x67, 0x89, 0xAB, 0xCD, 0xEF];

    fn get(kind: u8, index: u8, length: u16) -> [u8; 8] {
        let [low, high] = length.to_le_bytes();
        [0x80, GET_DESCRIPTOR, index, kind, 0, 0, low, high]
    }

    fn text(answer: Answer<'_>) -> String {
        let Answer::Data(data) = answer else { panic!("no data: {answer:?}") };
        assert_eq!(usize::from(data[0]), data.len());
        assert_eq!(data[1], STRING_KIND);
        let units: Vec<u16> = data[2..].chunks(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        String::from_utf16(&units).unwrap()
    }

    #[test]
    fn the_id_is_sixteen_upper_case_hex_digits_on_both_links() {
        let serial = Serial::new(Some(ID));
        assert_eq!(text(serial.usb2(&get(3, 1, 255))), "0123456789ABCDEF");
        assert_eq!(serial.usb2(&get(3, 1, 255)), serial.usb3(&get(3, 1, 255)));
        assert_eq!(serial.usb2(&get(1, 0, 64)), Answer::Data(&usb::DEVICE), "string 1, as before");
        assert_eq!(serial.usb3(&get(1, 0, 64)), Answer::Data(&usb3_control::DEVICE));
        let Answer::Data(cut) = serial.usb2(&get(3, 1, 2)) else { panic!() };
        assert_eq!(cut, [34, 3]);
    }

    #[test]
    fn two_chips_give_two_numbers() {
        let mut other = ID;
        other[7] ^= 1;
        assert_ne!(Serial::new(Some(ID)), Serial::new(Some(other)));
    }

    #[test]
    fn without_an_id_no_number_is_reported() {
        for id in [None, Some([0x00; 8]), Some([0xFF; 8])] {
            let serial = Serial::new(id);
            for (answer, device) in [
                (serial.usb2(&get(1, 0, 18)), usb::DEVICE),
                (serial.usb3(&get(1, 0, 18)), usb3_control::DEVICE),
            ] {
                let Answer::Data(data) = answer else { panic!("{id:?}") };
                assert_eq!(data[INDEX_AT], 0, "{id:?}: no serial number string");
                assert_eq!(data[..INDEX_AT], device[..INDEX_AT]);
                assert_eq!(data[INDEX_AT + 1..], device[INDEX_AT + 1..]);
            }
            assert_eq!(serial.usb2(&get(3, 1, 255)), Answer::Stall, "{id:?}");
            assert_eq!(serial.usb3(&get(3, 1, 255)), Answer::Stall, "{id:?}");
        }
        // an ID that only starts or ends with zeros is one
        assert!(Serial::new(Some([0, 0, 0, 0, 0, 0, 0, 1])).string.is_some());
    }

    #[test]
    fn every_other_request_is_left_to_the_link() {
        let serial = Serial::new(Some(ID));
        for setup in [get(2, 0, 9), get(3, 0, 255), get(0x0F, 0, 5), [0xC0, 1, 0, 0, 7, 0, 30, 0]] {
            assert_eq!(serial.usb2(&setup), Answer::Other);
            assert_eq!(serial.usb3(&setup), Answer::Other);
        }
    }
}
