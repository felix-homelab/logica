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
//! | our firmware, USB 2 and USB 3 | none | none | ten digits; before #310, 16 hex digits |
//!
//! A device without a name can still be another one: the driver asks it who it is.

use logica_device::DeviceError;
use logica_device::usb::{NusbTransport, UsbDevice};

const VENDOR: u16 = 0x1a86;
const PRODUCT: u16 = 0x5537;

/// Whether a device with the DLA's USB ID and these names can be a DLA: it is called WCH or has
/// no name. Windows knows only the product without asking the device, so that decides where the
/// manufacturer is not known.
#[must_use]
pub fn may_be_dla(manufacturer: Option<&str>, product: Option<&str>) -> bool {
    let named = |name: &&str| !name.trim().is_empty();
    match manufacturer.filter(named).or(product.filter(named)) {
        None => true,
        Some(name) => name.trim().get(..3).is_some_and(|start| start.eq_ignore_ascii_case("WCH")),
    }
}

/// Whether these names, of a device that can be a DLA, are those of FNIRSI's firmware: it is not
/// asked what only ours knows.
#[must_use]
pub fn is_fnirsis(manufacturer: Option<&str>, product: Option<&str>) -> bool {
    let named = |name: &Option<&str>| name.is_some_and(|name| !name.trim().is_empty());
    [manufacturer, product].iter().any(named) && may_be_dla(manufacturer, product)
}

/// Every connected device that can be a DLA. Opens none.
pub fn candidates() -> Result<Vec<UsbDevice>, DeviceError> {
    let mut devices = UsbDevice::list(VENDOR, PRODUCT)?;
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
    fn a_dla_is_found_whatever_it_runs() {
        assert!(may_be_dla(Some("WCH"), Some("WCH USB3.0 DEVICE")), "FNIRSI's firmware on USB 3");
        assert!(may_be_dla(Some("WCH"), Some("WCH USB2.0 DEVICE")), "and on USB 2");
        assert!(may_be_dla(None, Some("WCH USB3.0 DEVICE")), "as Windows lists it");
        assert!(may_be_dla(None, None), "our bootloader and our firmware");
        assert!(may_be_dla(Some(""), Some(" ")), "an empty name is no name");
    }

    #[test]
    fn only_a_named_dla_runs_fnirsis_firmware() {
        assert!(is_fnirsis(Some("WCH"), Some("WCH USB3.0 DEVICE")));
        assert!(is_fnirsis(None, Some("WCH USB2.0 DEVICE")), "as Windows lists it");
        assert!(!is_fnirsis(None, None), "our bootloader and our firmware");
        assert!(!is_fnirsis(Some("WeAct Studio"), Some("Logic Analyzer V2")));
    }

    #[test]
    fn our_images_have_no_name_that_would_leave_them_out() {
        // bytes 14 and 15 of a device descriptor: the manufacturer's and the product's string
        assert_eq!(logica_dla_bootloader::usb::DEVICE[14..16], [0, 0]);
        assert_eq!(logica_dla_firmware::usb3_control::DEVICE[14..16], [0, 0]);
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
