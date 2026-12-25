//! The analyser's serial number: ten decimal digits computed from the chip's own ID
//! ([`number`]), given as USB string 1 on both links. It replaces the fixed `1337` of the
//! bootloader's descriptors.
//!
//! The device descriptors say which string it is, so this answers them too: with no ID to
//! report they point to none, rather than to a number that every unit shares. And with them the
//! names they point to ([`crate::names`]), of which the product's depends on the model.

use crate::names::{self, MANUFACTURER, MANUFACTURER_STRING, PRODUCT_STRING};
use crate::usb3_control;

const DIGITS: usize = 10;
/// Ten to the power of [`DIGITS`].
const NUMBERS: u64 = 10_000_000_000;
/// The string descriptor's two head bytes and two bytes per digit.
const DESCRIPTOR_BYTES: usize = 2 + 2 * DIGITS;
/// Where the device descriptor names the serial number's string.
const INDEX_AT: usize = 16;
const GET_DESCRIPTOR: u8 = 6;
const DEVICE_KIND: u8 = 1;
const STRING_KIND: u8 = 3;
const SERIAL_STRING: u8 = 1;

/// The descriptors that depend on the chip's ID and the analyser's model, and those with them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Serial {
    string: Option<[u8; DESCRIPTOR_BYTES]>,
    usb2: [u8; 18],
    usb3: [u8; 18],
    product: &'static [u8],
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
        Self::new(None, 0)
    }
}

impl Serial {
    /// From the eight bytes of the chip's ID; `None` when they could not be read. All zeros and
    /// all ones are what an unwritten or unreadable place reads as, and count as no ID. `model` is
    /// the model byte ([`crate::identity::model`]).
    #[must_use]
    pub const fn new(id: Option<[u8; 8]>, model: u8) -> Self {
        let string = match id {
            Some(id) if !all(&id, 0x00) && !all(&id, 0xFF) => Some(descriptor(&id)),
            _ => None,
        };
        let mut usb2 = names::DEVICE;
        let mut usb3 = usb3_control::DEVICE;
        if string.is_none() {
            usb2[INDEX_AT] = 0;
            usb3[INDEX_AT] = 0;
        }
        Self { string, usb2, usb3, product: names::product(model) }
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
            (STRING_KIND, MANUFACTURER_STRING) => &MANUFACTURER,
            (STRING_KIND, PRODUCT_STRING) => self.product,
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

/// The serial number of the chip with this ID, below [`NUMBERS`].
///
/// **Never to be changed after the first release:** an analyser is recognised by this number. The
/// eight bytes, in the order they are read, are a little-endian number of 64 bits. It is mixed so
/// that every bit of the ID reaches every digit (the last step of the SplitMix64 generator, all
/// modulo 2^64), and the rest of the division by 10^10 is the serial number.
///
/// The number does not show the ID. It is no secret and protects nothing: who has a guess at an ID
/// can check it.
const fn number(id: [u8; 8]) -> u64 {
    let mut mixed = u64::from_le_bytes(id);
    mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    (mixed ^ (mixed >> 31)) % NUMBERS
}

/// String descriptor 1: the serial number in UTF-16, always all ten digits.
const fn descriptor(id: &[u8; 8]) -> [u8; DESCRIPTOR_BYTES] {
    let mut out = [0; DESCRIPTOR_BYTES];
    // the length fits a byte: 22
    out[0] = 22;
    out[1] = STRING_KIND;
    let mut rest = number(*id);
    let mut left = DIGITS;
    while left > 0 {
        left -= 1;
        // the last digit first
        out[2 + 2 * left] = b'0' + (rest % 10) as u8;
        rest /= 10;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::identity::{MODEL_DLA16, MODEL_DLA32};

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
    fn the_number_is_ten_digits_on_both_links() {
        let serial = Serial::new(Some(ID), MODEL_DLA32);
        assert_eq!(text(serial.usb2(&get(3, 1, 255))), "5025903542");
        assert_eq!(serial.usb2(&get(3, 1, 255)), serial.usb3(&get(3, 1, 255)));
        assert_eq!(serial.usb2(&get(1, 0, 64)), Answer::Data(&names::DEVICE), "string 1, as before");
        assert_eq!(serial.usb3(&get(1, 0, 64)), Answer::Data(&usb3_control::DEVICE));
        let Answer::Data(cut) = serial.usb2(&get(3, 1, 2)) else { panic!() };
        assert_eq!(cut, [22, 3]);
    }

    /// The table of the README, "The serial number", all with made-up IDs. An analyser is
    /// recognised by its number: a change that makes this test fail must not be released.
    #[test]
    fn the_numbers_never_change() {
        for (id, expected) in [
            ([0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08], "5660805383"),
            (ID, "5025903542"),
            ([0x01, 0x23, 0x45, 0x67, 0x89, 0xAB, 0xCD, 0xEE], "7643895013"),
            ([0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01], "7780570806"),
            ([0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00], "7940578789"),
            // leading zeros stay
            ([0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x00, 0x2A], "0011906183"),
        ] {
            assert_eq!(text(Serial::new(Some(id), MODEL_DLA32).usb2(&get(3, 1, 255))), expected, "{id:02X?}");
        }
    }

    #[test]
    fn chips_of_one_batch_get_numbers_far_apart() {
        // IDs that differ in one bit or only count up, as the IDs of one batch may
        let mut numbers = std::collections::BTreeSet::new();
        for bit in 0..64 {
            numbers.insert(number((u64::from_le_bytes(ID) ^ (1 << bit)).to_le_bytes()));
        }
        assert_eq!(numbers.len(), 64);
        for place in [0, 24, 56] {
            let mut first_digits = [0u32; 10];
            for count in 1..=200u64 {
                let number = number((u64::from_le_bytes(ID) ^ (count << place)).to_le_bytes());
                assert!(number < NUMBERS);
                first_digits[usize::try_from(number / (NUMBERS / 10)).unwrap()] += 1;
            }
            assert!(first_digits.iter().all(|&count| (5..=40).contains(&count)), "{first_digits:?}");
        }
    }

    #[test]
    fn two_chips_give_two_numbers() {
        let mut other = ID;
        other[7] ^= 1;
        assert_ne!(Serial::new(Some(ID), 0), Serial::new(Some(other), 0));
    }

    #[test]
    fn without_an_id_no_number_is_reported() {
        for id in [None, Some([0x00; 8]), Some([0xFF; 8])] {
            let serial = Serial::new(id, MODEL_DLA32);
            for (answer, device) in [
                (serial.usb2(&get(1, 0, 18)), names::DEVICE),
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
        assert!(Serial::new(Some([0, 0, 0, 0, 0, 0, 0, 1]), 0).string.is_some());
    }

    #[test]
    fn the_names_are_the_same_on_both_links_with_and_without_a_number() {
        for (model, expected) in
            [(MODEL_DLA32, "Logica DLA-32 Plus"), (MODEL_DLA16, "Logica DLA-16 Plus"), (0xFF, "Logica DLA")]
        {
            for id in [Some(ID), None] {
                let serial = Serial::new(id, model);
                for answer in [Serial::usb2, Serial::usb3] {
                    // by the numbers the device descriptor gives
                    let Answer::Data(device) = answer(&serial, &get(1, 0, 18)) else { panic!() };
                    assert_eq!(text(answer(&serial, &get(3, device[14], 255))), "Logica");
                    assert_eq!(text(answer(&serial, &get(3, device[15], 255))), expected);
                    assert_eq!(device[8..12], [0x86, 0x1A, 0x37, 0x55], "the ID stays WCH's");
                }
            }
        }
        // cut to what the host asks for, as Linux does first
        let serial = Serial::new(None, MODEL_DLA32);
        assert_eq!(serial.usb2(&get(3, PRODUCT_STRING, 2)), Answer::Data(&[38, 3]));
    }

    #[test]
    fn every_other_request_is_left_to_the_link() {
        let serial = Serial::new(Some(ID), MODEL_DLA32);
        for setup in
            [get(3, 4, 255), get(2, 0, 9), get(3, 0, 255), get(0x0F, 0, 5), [0xC0, 1, 0, 0, 7, 0, 30, 0]]
        {
            assert_eq!(serial.usb2(&setup), Answer::Other);
            assert_eq!(serial.usb3(&setup), Answer::Other);
        }
    }
}
