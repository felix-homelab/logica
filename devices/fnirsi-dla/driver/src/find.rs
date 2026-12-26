//! Which of the connected USB devices is a DLA, read from the computer's own list without
//! opening one.
//!
//! The USB ID `1a86:5537` belongs to WCH, whose chip the DLA uses, and other makers' analysers
//! have it too. Opening one of those claims it, and the driver's first request is a write, so a
//! device of another maker is left out before anything is opened. What a DLA is called:
//!
//! | It runs | Manufacturer | Product | Serial number |
//! |---|---|---|---|
//! | FNIRSI's firmware, USB 3 | `WCH` | `WCH USB3.0 DEVICE` | `0123456789` |
//! | FNIRSI's firmware, USB 2 | `WCH` | `WCH USB2.0 DEVICE` | none |
//! | our bootloader (USB 2) | none | none | `1337` |
//! | our firmware, USB 2 and USB 3 | `Logica` | `Logica DLA-32 Plus`, or its model | ten digits |
//! | our firmware from before the names (#326) | none | none | ten digits; before #310, 16 hex digits |
//!
//! A device without a name can still be another one: the driver asks it who it is.
//!
//! **An older Logica** finds a named analyser as before if it goes by the USB ID alone, which every
//! version up to the one that looks at names does. A build with #325 and without #326 takes the
//! names for another maker's and does not list it.

use logica_device::usb::{NusbTransport, UsbDevice};
use logica_device::{DeviceError, UsbFilter};

/// The USB IDs a DLA can have: the one list, for the driver, the search and the bench programs.
pub const USB_IDS: [UsbFilter; 1] = [UsbFilter { vendor_id: 0x1a86, product_id: Some(0x5537) }];

/// Whether a device with this USB ID can be a DLA. Its names say the rest ([`may_be_dla`]).
#[must_use]
pub fn has_dla_id(vendor_id: u16, product_id: u16) -> bool {
    USB_IDS.iter().any(|id| id.vendor_id == vendor_id && id.product_id.is_none_or(|p| p == product_id))
}

/// Whose names a device with the DLA's USB ID has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Named {
    /// It has none, as our bootloader and our firmware from before the names.
    Not,
    Wch,
    /// Our firmware's.
    Ours,
    Another,
}

/// The manufacturer decides where it is known. Windows knows only the product without asking the
/// device. Another device of Logica's is not a DLA.
fn named(manufacturer: Option<&str>, product: Option<&str>) -> Named {
    let known =
        |name: Option<&'_ str>| name.map(|name| name.trim().to_owned()).filter(|name| !name.is_empty());
    let begins =
        |name: &str, with: &str| name.get(..with.len()).is_some_and(|start| start.eq_ignore_ascii_case(with));
    let (manufacturer, product) = (known(manufacturer), known(product));
    let Some(name) = manufacturer.as_ref().or(product.as_ref()) else { return Named::Not };
    if begins(name, "WCH") {
        return Named::Wch;
    }
    let ours = manufacturer.is_none_or(|maker| maker == "Logica")
        && product.is_none_or(|product| begins(&product, "Logica DLA"));
    if ours { Named::Ours } else { Named::Another }
}

/// Whether a device with the DLA's USB ID and these names can be a DLA: it is called WCH or
/// Logica's DLA, or has no name.
#[must_use]
pub fn may_be_dla(manufacturer: Option<&str>, product: Option<&str>) -> bool {
    named(manufacturer, product) != Named::Another
}

/// Whether these names are those of FNIRSI's firmware: it is not asked what only ours knows.
#[must_use]
pub fn is_fnirsis(manufacturer: Option<&str>, product: Option<&str>) -> bool {
    named(manufacturer, product) == Named::Wch
}

/// Every connected device that can be a DLA. Opens none.
pub fn candidates() -> Result<Vec<UsbDevice>, DeviceError> {
    let mut devices = Vec::new();
    for id in USB_IDS {
        // Every entry names a product: the computer's list is asked for both.
        if let Some(product_id) = id.product_id {
            devices.extend(UsbDevice::list(id.vendor_id, product_id)?);
        }
    }
    devices.retain(|device| may_be_dla(device.manufacturer(), device.product()));
    Ok(devices)
}

/// The one device that can be a DLA, for the bench programs: they write firmware and load
/// designs, so they refuse to choose between two. Opens none; `None` when there is none.
pub fn only() -> Result<Option<UsbDevice>, DeviceError> {
    one_of(candidates()?, UsbDevice::location)
}

/// Opens the one device that can be a DLA ([`only`]).
pub fn open_only() -> Result<Option<NusbTransport>, DeviceError> {
    only()?.map(|device| device.open()).transpose()
}

fn one_of<T>(mut found: Vec<T>, location: impl Fn(&T) -> String) -> Result<Option<T>, DeviceError> {
    if found.len() > 1 {
        let places: Vec<String> = found.iter().map(location).collect();
        return Err(DeviceError::new(format!(
            "{} connected devices can be the analyser (USB ID 1a86:5537, at {}), and this program does not choose between them. Unplug all but the one it is for. Nothing was sent to any of them.",
            found.len(),
            places.join(" and ")
        )));
    }
    Ok(found.pop())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_listed_usb_ids_are_a_dlas() {
        assert!(has_dla_id(0x1a86, 0x5537));
        assert!(!has_dla_id(0x1a86, 0x5523), "another product of the same vendor");
        assert!(!has_dla_id(0x0000, 0x5537), "the same product number of another vendor");
        assert!(USB_IDS.iter().all(|id| id.product_id.is_some()), "the search leaves out an entry without");
    }

    #[test]
    fn a_dla_is_found_whatever_it_runs() {
        assert!(may_be_dla(Some("WCH"), Some("WCH USB3.0 DEVICE")), "FNIRSI's firmware on USB 3");
        assert!(may_be_dla(Some("WCH"), Some("WCH USB2.0 DEVICE")), "and on USB 2");
        assert!(may_be_dla(None, Some("WCH USB3.0 DEVICE")), "as Windows lists it");
        assert!(may_be_dla(None, None), "our bootloader, and our firmware from before the names");
        assert!(may_be_dla(Some(""), Some(" ")), "an empty name is no name");
    }

    #[test]
    fn only_a_named_dla_runs_fnirsis_firmware() {
        assert!(is_fnirsis(Some("WCH"), Some("WCH USB3.0 DEVICE")));
        assert!(is_fnirsis(None, Some("WCH USB2.0 DEVICE")), "as Windows lists it");
        assert!(!is_fnirsis(None, None), "our bootloader, and our firmware from before the names");
        assert!(!is_fnirsis(Some("Logica"), Some("Logica DLA-32 Plus")));
        assert!(!is_fnirsis(Some("WeAct Studio"), Some("Logic Analyzer V2")));
    }

    /// The names as the image reports them, by the numbers in its device descriptor (bytes 14 and
    /// 15: the manufacturer's and the product's string).
    #[test]
    fn our_images_are_found_by_the_names_they_report() {
        use logica_dla_firmware::identity::{MODEL_DLA16, MODEL_DLA32};
        use logica_dla_firmware::serial::{Answer, Serial};
        for model in [MODEL_DLA32, MODEL_DLA16, 0xFF] {
            let serial = Serial::new(None, model);
            for answer in [Serial::usb2, Serial::usb3] {
                let get = |kind: u8, index: u8| {
                    let Answer::Data(data) = answer(&serial, &[0x80, 6, index, kind, 0, 0, 255, 0]) else {
                        panic!("{kind}, {index} is not answered");
                    };
                    data
                };
                let string = |index: u8| {
                    let units =
                        get(3, index)[2..].as_chunks::<2>().0.iter().map(|two| u16::from_le_bytes(*two));
                    String::from_utf16(&units.collect::<Vec<_>>()).unwrap()
                };
                let (maker, product) = (string(get(1, 0)[14]), string(get(1, 0)[15]));
                assert_eq!(named(Some(&maker), Some(&product)), Named::Ours);
                assert_eq!(named(None, Some(&product)), Named::Ours, "as Windows lists it");
                assert_eq!(named(Some(&maker), None), Named::Ours);
            }
        }
        // the bootloader has none
        assert_eq!(logica_dla_bootloader::usb::DEVICE[14..16], [0, 0]);
    }

    #[test]
    fn a_name_that_only_looks_like_ours_is_another_makers() {
        for (maker, product) in [
            (Some("Logica"), Some("Logica WeAct LA")),
            (Some("Logican"), Some("Logica DLA-32 Plus")),
            (Some("WeAct Studio"), Some("Logica DLA-32 Plus")),
            (None, Some("Logica")),
            (None, Some("Logic Analyzer")),
        ] {
            assert!(!may_be_dla(maker, product), "{maker:?}, {product:?}");
        }
    }

    #[test]
    fn an_analyser_of_another_maker_is_left_out() {
        assert!(!may_be_dla(Some("WeAct Studio"), Some("Logic Analyzer V2")));
        assert!(!may_be_dla(None, Some("Logic Analyzer V2")), "as Windows lists it");
        assert!(!may_be_dla(Some("WeAct Studio"), None));
        assert!(!may_be_dla(Some("WeAct Studio"), Some("WCH USB3.0 DEVICE")), "the maker decides");
        assert!(!may_be_dla(Some("Wé"), None), "a short name with a wide letter");
    }

    #[test]
    fn a_bench_program_does_not_choose_between_two() {
        let at = |place: &&str| (*place).to_string();
        assert_eq!(one_of(vec![], at).unwrap(), None);
        assert_eq!(one_of(vec!["0/2"], at).unwrap(), Some("0/2"));
        let refused = one_of(vec!["0/2", "3/1"], at).unwrap_err().0;
        assert!(refused.contains("2 connected devices") && refused.contains("0/2 and 3/1"), "{refused}");
        assert!(refused.contains("Nothing was sent"), "{refused}");
    }
}
