//! What the firmware is called on USB, and its device descriptor for USB 2 (#326).
//!
//! A computer lists the names without opening the device, so that an analyser with this firmware
//! can be told from another maker's device with the same USB ID. The ID is still WCH's, as in
//! FNIRSI's firmware and our bootloader.
//!
//! USB 2 had the bootloader's descriptor until the names came. The bootloader reports none before
//! its next update, so this is a constant of the firmware's own.

use crate::identity::{MODEL_DLA16, MODEL_DLA32};

/// The device descriptor for USB 2: the bootloader's (`logica_dla_bootloader::usb::DEVICE`) with
/// strings 2 and 3 as the manufacturer's and the product's name.
pub const DEVICE: [u8; 18] = [
    18,
    1,
    0x01,
    0x02,
    0xFF,
    0x00,
    0x00,
    64,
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

/// The strings' numbers; 1 is the serial number.
pub const MANUFACTURER_STRING: u8 = 2;
pub const PRODUCT_STRING: u8 = 3;

/// String descriptor 2.
pub const MANUFACTURER: [u8; 14] = descriptor("Logica");

const DLA32: [u8; 38] = descriptor("Logica DLA-32 Plus");
const DLA16: [u8; 38] = descriptor("Logica DLA-16 Plus");
const DLA: [u8; 22] = descriptor("Logica DLA");

/// String descriptor 3 for the analyser with this model byte. One this firmware does not know is
/// not given a model's name.
#[must_use]
pub const fn product(model: u8) -> &'static [u8] {
    match model {
        MODEL_DLA32 => &DLA32,
        MODEL_DLA16 => &DLA16,
        _ => &DLA,
    }
}

/// An ASCII text as a string descriptor: UTF-16 behind the length and the kind. A size that is not
/// the text's, or a text that is not ASCII, does not build.
const fn descriptor<const BYTES: usize>(text: &str) -> [u8; BYTES] {
    let text = text.as_bytes();
    assert!(BYTES == 2 + 2 * text.len() && BYTES < 256);
    let mut out = [0; BYTES];
    out[0] = BYTES.to_le_bytes()[0];
    out[1] = 3;
    let mut at = 0;
    while at < text.len() {
        assert!(text[at].is_ascii());
        out[2 + 2 * at] = text[at];
        at += 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use logica_dla_bootloader::usb;

    use super::*;

    #[test]
    fn on_usb_2_only_the_names_differ_from_the_bootloader() {
        let mut unnamed = DEVICE;
        (unnamed[14], unnamed[15]) = (0, 0);
        assert_eq!(unnamed, usb::DEVICE, "the same ID, version and serial number string");
        assert_eq!(usb::DEVICE[14..16], [0, 0], "the bootloader has no names yet");
    }

    #[test]
    fn a_name_goes_in_one_packet_on_either_link() {
        for name in [&MANUFACTURER[..], product(MODEL_DLA32), product(MODEL_DLA16), product(0xFF)] {
            assert_eq!(usize::from(name[0]), name.len());
            assert!(name.len() < usb::EP0_BYTES, "a full packet would need an empty one after it");
        }
    }
}
