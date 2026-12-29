//! The firmware package (`devices/fnirsi-dla/docs/package.md`): what is written is read back, and
//! every way a file can be wrong is refused for its own reason. The files are built here by hand,
//! not by the writer, so that the two check each other. The images are made up.

#![allow(clippy::cast_possible_truncation)]

use logica_fnirsi_dla_protocol::boot::{BOOTLOADER_MARK, PROTOCOL_VERSION, crc32};
use logica_fnirsi_dla_protocol::design::{INTERFACE, INTERFACE_CHANGES};
use logica_fnirsi_dla_protocol::ours::{MODEL_DLA16, MODEL_DLA32};
use logica_fnirsi_dla_protocol::package::{
    MARK, MOST_APPLICATION_BYTES, MOST_BYTES, MOST_FPGA_BYTES, Package, PackageError, is_package,
};

const APPLICATION: [u8; 4] = [1, 2, 3, 4];
const FPGA: [u8; 5] = [0xAA, 0x55, 0xAA, 0x55, 5];

fn package() -> Package<'static> {
    Package {
        model: MODEL_DLA32,
        version: [0, 1, 0],
        bootloader_protocol: 1,
        interface: 1,
        application: &APPLICATION,
        fpga: &FPGA,
        design: None,
        commit: None,
        test: false,
        marked_never_ran: false,
    }
}

type Field = (u32, Vec<u8>);

fn image(bytes: &[u8]) -> Vec<u8> {
    [&crc32(bytes).to_le_bytes(), bytes].concat()
}

/// The fields every package has.
fn fields() -> Vec<Field> {
    vec![
        (1, vec![1, 0xFA]),
        (2, vec![0, 1, 0]),
        (3, vec![1]),
        (4, vec![1, 0, 0, 0]),
        (5, image(&APPLICATION)),
        (6, image(&FPGA)),
    ]
}

/// The file around raw field bytes, with a right length and checksum.
fn seal(fields: &[u8]) -> Vec<u8> {
    let length = fields.len() as u32 + 20;
    let mut file = [b"LogicaFW", &1u32.to_le_bytes()[..], &length.to_le_bytes(), fields].concat();
    file.extend(crc32(&file).to_le_bytes());
    file
}

fn raw(fields: &[Field]) -> Vec<u8> {
    fields
        .iter()
        .flat_map(|(tag, body)| [&tag.to_le_bytes()[..], &(body.len() as u32).to_le_bytes(), body].concat())
        .collect()
}

fn file(fields: &[Field]) -> Vec<u8> {
    seal(&raw(fields))
}

/// The usual package with the body of one field replaced.
fn with(tag: u32, body: &[u8]) -> Vec<u8> {
    let mut fields = fields();
    fields.iter_mut().find(|field| field.0 == tag).unwrap().1 = body.to_vec();
    file(&fields)
}

fn refused(file: &[u8]) -> PackageError {
    Package::decode(file).unwrap_err()
}

/// Refused as "not as its format says", with this in the sentence.
fn malformed(file: &[u8], why: &str) {
    let error = refused(file);
    assert!(matches!(error, PackageError::Malformed(_)), "{error:?}");
    assert!(error.to_string().contains(why), "{error} does not say: {why}");
}

#[test]
fn what_is_written_is_read_back() {
    let full = Package { design: Some("fast release"), commit: Some([7; 20]), test: true, ..package() };
    let largest = vec![0x5A; MOST_APPLICATION_BYTES];
    let usual = vec![0xA5; 763_724];
    for package in [
        package(),
        full,
        Package { version: [255, 0, 9], ..package() },
        Package { marked_never_ran: true, ..package() },
        Package { model: MODEL_DLA16, marked_never_ran: true, test: true, ..package() },
        Package { application: &largest, fpga: &usual, ..package() },
    ] {
        let file = package.encode().unwrap();
        assert!(is_package(&file) && file.len() <= MOST_BYTES);
        assert_eq!(Package::decode(&file).unwrap(), package);
        assert_eq!(package.encode().unwrap(), file, "the same package gives the same bytes");
    }
}

#[test]
fn the_writer_gives_the_file_the_layout_describes() {
    assert_eq!(package().encode().unwrap(), file(&fields()));
    let mut all = fields();
    all.extend([(7, vec![]), (0x8000_0001, b"demo".to_vec()), (0x8000_0002, vec![9; 20])]);
    let full = Package { design: Some("demo"), commit: Some([9; 20]), test: true, ..package() };
    assert_eq!(full.encode().unwrap(), file(&all));
}

#[test]
fn a_package_for_a_model_our_firmware_never_ran_on_says_so() {
    let usual = package().encode().unwrap();
    assert!(!Package::decode(&usual).unwrap().never_ran(), "the DLA-32 Plus needs no mark");

    let unmarked = Package { model: MODEL_DLA16, ..package() };
    let error = unmarked.encode().unwrap_err();
    assert_eq!(error, PackageError::NotMarked { model: MODEL_DLA16 });
    assert!(error.to_string().contains("never run on a FNIRSI DLA-16 Plus"), "{error}");

    let mut marked = fields();
    marked[0].1 = vec![1, 0xFC];
    // one from before there was a mark is held to the same
    let old = file(&marked);
    assert!(!Package::decode(&old).unwrap().marked_never_ran);
    assert!(Package::decode(&old).unwrap().never_ran());
    // a reader that does not know the field refuses the file: its tag has no bit 31
    marked.push((8, vec![]));
    let marked = file(&marked);
    assert_eq!(Package { marked_never_ran: true, ..unmarked }.encode().unwrap(), marked);
    assert!(Package::decode(&marked).unwrap().never_ran());
    // whoever marks a package for the DLA-32 Plus is believed
    let mut other = fields();
    other.push((8, vec![]));
    assert!(Package::decode(&file(&other)).unwrap().never_ran());
    other[6].1 = vec![1];
    malformed(&file(&other), "tag's length");
}

#[test]
fn the_example_in_the_document_is_what_the_writer_gives() {
    let document = include_str!("../../docs/package.md");
    let example = document.split("```text\n").nth(1).unwrap().split("```").next().unwrap();
    let bytes: Vec<u8> =
        example.split_whitespace().map(|byte| u8::from_str_radix(byte, 16).unwrap()).collect();
    let written = Package { design: Some("demo"), test: true, ..package() }.encode().unwrap();
    let hex: Vec<String> = written
        .chunks(16)
        .map(|line| line.iter().map(|byte| format!("{byte:02x}")).collect::<Vec<_>>().join(" "))
        .collect();
    assert_eq!(bytes, written, "the example should be:\n{}", hex.join("\n"));
}

#[test]
fn the_file_is_named_by_model_and_version() {
    assert_eq!(package().file_name(), "logica-dla32-0.1.0.fw");
    let other = Package { model: MODEL_DLA16, version: [1, 20, 3], test: true, ..package() };
    assert_eq!(other.file_name(), "logica-dla16-1.20.3-test.fw");
}

#[test]
fn a_file_that_is_something_else_is_not_a_package() {
    for other in [&b""[..], b"Logica", b"APP_DLA32_V1.1_260520.bin", &[0xFF; 64], &[0; 64]] {
        assert!(!is_package(other));
        assert_eq!(refused(other), PackageError::NotAPackage);
    }
    assert_ne!(MARK[4..8], BOOTLOADER_MARK, "a small package would be taken for a bootloader");
}

#[test]
fn a_file_cut_anywhere_or_longer_is_refused() {
    let whole = package().encode().unwrap();
    for have in 0..whole.len() {
        let expected = match have {
            0..8 => PackageError::NotAPackage,
            8..16 => PackageError::CutShort { need: 20, have },
            _ => PackageError::CutShort { need: whole.len(), have },
        };
        assert_eq!(refused(&whole[..have]), expected);
    }
    malformed(&[&whole[..], &[0]].concat(), "more bytes follow");
}

#[test]
fn a_length_no_package_has_is_refused_before_anything_is_read() {
    for length in [0, 19, MOST_BYTES as u32 + 1, u32::MAX] {
        let mut file = package().encode().unwrap();
        file[12..16].copy_from_slice(&length.to_le_bytes());
        malformed(&file, "not one a package can have");
    }
}

#[test]
fn every_changed_byte_is_found() {
    let whole = package().encode().unwrap();
    for at in 0..whole.len() {
        let mut file = whole.clone();
        file[at] ^= 0x10;
        let error = refused(&file);
        match at {
            0..8 => assert_eq!(error, PackageError::NotAPackage),
            8..12 => assert!(matches!(error, PackageError::NewerFormat { .. }), "{error:?}"),
            12..16 => {
                assert!(
                    matches!(error, PackageError::Malformed(_) | PackageError::CutShort { .. }),
                    "{error:?}"
                );
            }
            _ => assert!(matches!(error, PackageError::Damaged { .. }), "byte {at}: {error:?}"),
        }
    }
}

#[test]
fn a_later_format_asks_for_a_newer_logica_and_format_0_is_none() {
    let mut later = package().encode().unwrap();
    later[8] = 2;
    // whatever a later format has behind its number
    later.truncate(14);
    let error = refused(&later);
    assert_eq!(error, PackageError::NewerFormat { found: 2 });
    assert!(error.to_string().ends_with("Update Logica."));
    let mut none = package().encode().unwrap();
    none[8] = 0;
    malformed(&none, "format is 0");
}

#[test]
fn every_field_that_is_always_there_is_missed() {
    for (at, what) in
        ["the model", "its version", "the bootloader", "the interface", "the MCU firmware", "the FPGA image"]
            .into_iter()
            .enumerate()
    {
        let mut fields = fields();
        fields.remove(at);
        let error = refused(&file(&fields));
        assert!(matches!(error, PackageError::Missing(_)), "{error:?}");
        assert!(error.to_string().contains(what), "{error} does not say: {what}");
    }
    assert!(matches!(refused(&file(&[])), PackageError::Missing(_)));
}

#[test]
fn every_field_that_is_doubled_or_out_of_order_is_refused() {
    let mut all = fields();
    all.extend([
        (7, vec![]),
        (0x8000_0001, b"demo".to_vec()),
        (0x8000_0002, vec![9; 20]),
        (0x8000_0009, vec![1]),
    ]);
    Package::decode(&file(&all)).unwrap();
    for at in 0..all.len() {
        let mut twice = all.clone();
        twice.insert(at, all[at].clone());
        malformed(&file(&twice), "twice or out of order");
        // again at the end, after the others
        let mut later = all.clone();
        later.push(all[at].clone());
        malformed(&file(&later), "twice or out of order");
    }
    let mut swapped = fields();
    swapped.swap(4, 5);
    malformed(&file(&swapped), "twice or out of order");
    malformed(&file(&[&[(0, vec![])], &fields()[..]].concat()), "twice or out of order");
}

#[test]
fn every_body_of_a_wrong_length_is_refused() {
    for (tag, body) in fields().into_iter().take(4) {
        malformed(&with(tag, &body[..body.len() - 1]), "its tag's length");
        malformed(&with(tag, &[&body[..], &[0]].concat()), "its tag's length");
        malformed(&with(tag, &[]), "its tag's length");
    }
    for tag in [5, 6] {
        malformed(&with(tag, &[1, 2, 3]), "its tag's length");
    }
    for (tag, body) in [(7, vec![0]), (0x8000_0002, vec![0; 19]), (0x8000_0002, vec![0; 21])] {
        malformed(&file(&[&fields()[..], &[(tag, body)]].concat()), "its tag's length");
    }
}

#[test]
fn a_field_that_runs_past_the_end_is_refused() {
    let whole = raw(&fields());
    let last = whole.len() - (8 + 4 + FPGA.len());
    // the last field cut at every byte, with everything around it right
    for end in last + 1..whole.len() {
        malformed(&seal(&whole[..end]), "past the end");
    }
    let mut endless = whole;
    endless[last + 4..last + 8].copy_from_slice(&u32::MAX.to_le_bytes());
    malformed(&seal(&endless), "past the end");
}

#[test]
fn wrong_values_are_refused() {
    assert_eq!(refused(&with(1, &[2, 0xFA])), PackageError::OtherDevice { family: 2 });
    assert_eq!(refused(&with(1, &[1, 0x00])), PackageError::UnknownModel { model: 0 });
    malformed(&with(3, &[0]), "cannot be 0");
    malformed(&with(4, &[0; 4]), "cannot be 0");
    for name in [&b""[..], &[b'x'; 33], b"two\nlines", b"nul\0", &[0xFF, 0xFE]] {
        malformed(&file(&[&fields()[..], &[(0x8000_0001, name.to_vec())]].concat()), "design's name");
    }
}

#[test]
fn an_optional_field_that_is_not_known_is_skipped_and_a_required_one_refused() {
    let plain = package();
    for body in [vec![], vec![1, 2, 3], vec![0xFF; 5000]] {
        let known = file(&[&fields()[..], &[(0x8000_0003, body.clone()), (u32::MAX, body)]].concat());
        assert_eq!(Package::decode(&known).unwrap(), plain);
    }
    for tag in [9, 0x7FFF_FFFF] {
        let error = refused(&file(&[&fields()[..], &[(tag, vec![1])]].concat()));
        assert_eq!(error, PackageError::NewerField { tag });
        assert!(error.to_string().ends_with("Update Logica."));
    }
}

#[test]
fn each_image_is_held_to_its_own_checksum() {
    for (tag, what) in [(5, "MCU firmware"), (6, "FPGA image")] {
        let mut body = fields()[tag as usize - 1].1.clone();
        *body.last_mut().unwrap() ^= 1;
        // the checksum of the whole file is right
        let error = refused(&with(tag, &body));
        assert!(matches!(error, PackageError::WrongImage { what: said, .. } if said == what), "{error:?}");
        assert!(error.to_string().contains(what));
    }
}

#[test]
fn an_empty_or_oversized_image_is_neither_written_nor_read() {
    let application = vec![0; MOST_APPLICATION_BYTES + 1];
    let fpga = vec![0; MOST_FPGA_BYTES + 1];
    for (tag, bytes, most) in [
        (5, &application, MOST_APPLICATION_BYTES),
        (6, &fpga, MOST_FPGA_BYTES),
        (5, &vec![], 0),
        (6, &vec![], 0),
    ] {
        let package = if tag == 5 {
            Package { application: bytes, ..package() }
        } else {
            Package { fpga: bytes, ..package() }
        };
        let (written, read) = (package.encode().unwrap_err(), refused(&with(tag, &image(bytes))));
        assert_eq!(written, read);
        assert!(matches!(read, PackageError::ImageSize { bytes: said, .. } if said == bytes.len()));
        let sentence = read.to_string();
        let why = if most == 0 { "is empty".to_string() } else { format!("room for {most}") };
        assert!(sentence.contains(&why), "{sentence}");
    }
}

#[test]
fn the_writer_refuses_what_a_reader_would_and_a_pair_that_does_not_fit() {
    let design = INTERFACE_CHANGES + 1;
    let error = Package { interface: design, ..package() }.encode().unwrap_err();
    assert_eq!(error, PackageError::OtherInterface { design });
    assert!(error.to_string().contains("cannot be a pair"), "{error}");
    let long = "x".repeat(33);
    for wrong in [
        Package { model: 0, ..package() },
        Package { bootloader_protocol: 0, ..package() },
        Package { interface: 0, ..package() },
        Package { design: Some(""), ..package() },
        Package { design: Some(&long), ..package() },
        Package { design: Some("a\tb"), ..package() },
    ] {
        assert!(wrong.encode().is_err(), "{wrong:?}");
    }
}

#[test]
fn a_package_is_for_one_model_and_a_test_for_none() {
    let ours = package();
    assert_eq!(ours.check_for(MODEL_DLA32, PROTOCOL_VERSION), Ok(()));
    assert_eq!(ours.check_for(MODEL_DLA32, PROTOCOL_VERSION + 1), Ok(()));

    let error = ours.check_for(MODEL_DLA16, PROTOCOL_VERSION).unwrap_err();
    assert_eq!(error, PackageError::OtherModel { package: MODEL_DLA32, analyser: MODEL_DLA16 });
    let sentence = error.to_string();
    assert!(sentence.contains("DLA-32 Plus") && sentence.contains("DLA-16 Plus"), "{sentence}");
    assert!(ours.check_for(0xFF, PROTOCOL_VERSION).unwrap_err().to_string().contains("unknown model"));

    let test = Package { test: true, ..package() }.encode().unwrap();
    let test = Package::decode(&test).unwrap();
    assert_eq!(test.check_for(MODEL_DLA32, PROTOCOL_VERSION), Err(PackageError::Test));

    let newer = with(3, &[2]);
    let error = Package::decode(&newer).unwrap().check_for(MODEL_DLA32, 1).unwrap_err();
    assert_eq!(error, PackageError::OldBootloader { need: 2, have: 1 });

    // a design that sends blocks of changes goes with the same firmware, and this version reads it
    for interface in [INTERFACE, INTERFACE_CHANGES] {
        let file = Package { interface, ..package() }.encode().unwrap();
        let read = Package::decode(&file).unwrap();
        assert_eq!((read.interface, read.check_for(MODEL_DLA32, 1)), (interface, Ok(())));
    }
    let found = INTERFACE_CHANGES + 1;
    let newer = with(4, &found.to_le_bytes());
    let error = Package::decode(&newer).unwrap().check_for(MODEL_DLA32, 1).unwrap_err();
    assert_eq!(error, PackageError::NewerInterface { found });
}
