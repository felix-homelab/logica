//! What the firmware says about itself: its version and the analyser's model.

/// The model byte of a DLA-32 Plus.
pub const MODEL_DLA32: u8 = 0xFA;
/// The model byte of a DLA-16 Plus.
pub const MODEL_DLA16: u8 = 0xFC;
/// Where the two model bytes are in the factory block of the code flash.
pub const FACTORY_MODEL_OFFSET: u32 = 0x18;

/// The model byte from bytes `0x18` and `0x19` of the factory block: the second one, unless it
/// was never written (`0x00` or `0xFF`), then the first. FNIRSI's application and the open
/// firmware project read it the same way (`devices/fnirsi-dla/docs/mcu-firmware.md`, "Model
/// selection"). The result is passed on as it is: what is neither [`MODEL_DLA32`] nor
/// [`MODEL_DLA16`] is a model this firmware does not know, and the host says so.
pub fn model(factory: [u8; 2]) -> u8 {
    let [first, second] = factory;
    if second == 0x00 || second == 0xFF { first } else { second }
}

/// Whether this firmware knows the board of an analyser with this model byte. On any other it
/// drives no line and switches no supply on ([`crate::fpga::Fpga`]).
pub const fn is_known(model: u8) -> bool {
    matches!(model, MODEL_DLA32 | MODEL_DLA16)
}

/// The firmware's version: the DLA firmware package's own, in this crate's manifest (ADR 0022).
/// Analysers from the bench say 0.2.0, from before it: nothing may take a higher number for
/// a newer image.
pub const VERSION: [u8; 3] = numbers(env!("CARGO_PKG_VERSION"));

/// The three numbers of a version like `1.2.3` or `1.2.3-rc.1`. A version that is not three
/// numbers below 256 does not build.
const fn numbers(version: &str) -> [u8; 3] {
    let text = version.as_bytes();
    let mut parts = [0u8; 3];
    let mut part = 0;
    let mut digits = 0;
    let mut at = 0;
    while at < text.len() {
        let byte = text[at];
        if byte.is_ascii_digit() {
            let tens = match parts[part].checked_mul(10) {
                Some(tens) => tens.checked_add(byte - b'0'),
                None => None,
            };
            let Some(value) = tens else {
                panic!("a part of the version is above 255");
            };
            parts[part] = value;
            digits += 1;
        } else if byte == b'.' && part < 2 {
            assert!(digits > 0, "a part of the version is empty");
            part += 1;
            digits = 0;
        } else {
            break;
        }
        at += 1;
    }
    assert!(part == 2 && digits > 0, "the version is not three numbers");
    parts
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_second_factory_byte_names_the_model_unless_it_was_never_written() {
        assert_eq!(model([0x00, MODEL_DLA32]), MODEL_DLA32);
        assert_eq!(model([MODEL_DLA16, MODEL_DLA32]), MODEL_DLA32);
        assert_eq!(model([MODEL_DLA16, 0xFF]), MODEL_DLA16);
        assert_eq!(model([MODEL_DLA32, 0x00]), MODEL_DLA32);
    }

    #[test]
    fn an_unknown_model_is_passed_on_as_it_is() {
        assert_eq!(model([0xFF, 0xFF]), 0xFF, "an erased factory block");
        assert_eq!(model([0x00, 0x00]), 0x00);
        assert_eq!(model([0x12, 0x34]), 0x34);
    }

    #[test]
    fn two_models_are_known_and_no_other_byte() {
        let known: Vec<u8> = (0..=0xFF).filter(|&model| is_known(model)).collect();
        assert_eq!(known, [MODEL_DLA32, MODEL_DLA16]);
    }

    #[test]
    fn a_version_is_three_numbers() {
        assert_eq!(numbers("0.2.0"), [0, 2, 0]);
        assert_eq!(numbers("1.20.255"), [1, 20, 255]);
        assert_eq!(numbers("1.2.3-rc.4"), [1, 2, 3], "a release candidate has the release's numbers");
        assert_eq!(numbers("1.2.3+build.5"), [1, 2, 3]);
    }

    #[test]
    fn the_version_is_the_crates() {
        let text = format!("{}.{}.{}", VERSION[0], VERSION[1], VERSION[2]);
        assert!(env!("CARGO_PKG_VERSION").starts_with(&text));
    }
}
