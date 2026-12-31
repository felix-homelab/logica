// SPDX-License-Identifier: Apache-2.0

//! The firmware package: one file with our MCU firmware and our FPGA design, which only work as a
//! pair (ADR 0019). [`Package::decode`] is its only reader and [`Package::encode`] its only
//! writer. The layout, byte by byte, is in `devices/fnirsi-dla/docs/package.md`.
//!
//! The file is a head ([`MARK`], [`FORMAT`], its length), fields in the order of their tags, and
//! a CRC-32 over all of it. A field is a tag, its body's length and the body. A reader skips a tag
//! it does not know when bit 31 is set ([`OPTIONAL`]) and refuses the file otherwise. Every number
//! is 32 bits, little-endian, unless a tag says something else.
//!
//! The checksums find damage, not forgery: the package has no signature, and nothing here says
//! that it comes from us.

use core::fmt;

use crate::boot::{FPGA_BYTES, crc32};
use crate::design::{INTERFACE, INTERFACE_CHANGES};
use crate::ours::{MODEL_DLA16, MODEL_DLA32, model_name};

/// What every package starts with. Bytes 4 to 7 differ from a bootloader's
/// ([`crate::boot::BOOTLOADER_MARK`]) and the first ones from FNIRSI's file ("APP").
pub const MARK: [u8; 8] = *b"LogicaFW";
/// The layout's version. It changes only for what an old reader could neither skip nor refuse
/// by a tag.
pub const FORMAT: u32 = 1;
/// The bit of a tag that says: a reader that does not know it skips the field.
pub const OPTIONAL: u32 = 0x8000_0000;

/// Tag 1 (always there): the device, 2 bytes: the family ([`FAMILY_DLA`]) and the model byte.
pub const TAG_DEVICE: u32 = 1;
/// Tag 2 (always there): the package's own version (ADR 0022), 3 bytes: major, minor, patch.
pub const TAG_VERSION: u32 = 2;
/// Tag 3 (always there): the lowest protocol of our bootloader it can be written through, 1 byte.
pub const TAG_BOOTLOADER: u32 = 3;
/// Tag 4 (always there): the interface number the firmware and the design share
/// ([`crate::design::TAG_INTERFACE`]), one number.
pub const TAG_INTERFACE: u32 = 4;
/// Tag 5 (always there): the MCU application: its CRC-32, one number, then its bytes.
pub const TAG_APPLICATION: u32 = 5;
/// Tag 6 (always there): the FPGA image, laid out like tag 5.
pub const TAG_FPGA: u32 = 6;
/// Tag 7: a package for tests, not for an analyser. No body. It is not optional, so that a
/// reader that does not know it refuses the package.
pub const TAG_TEST: u32 = 7;
/// Tag 8: our firmware has never run on the model the package is for ([`RAN_ON`]). No body. It is
/// not optional: a Logica that cannot ask the person about it refuses the package.
pub const TAG_NEVER_RAN: u32 = 8;
/// Tag 1 with bit 31: the design's name, as its report has it: 1 to [`MOST_NAME_BYTES`] bytes.
pub const TAG_NAME: u32 = OPTIONAL | 1;
/// Tag 2 with bit 31: the Git commit both images were built from, 20 bytes.
pub const TAG_COMMIT: u32 = OPTIONAL | 2;

/// The models our firmware has run on. A model gets in here once an owner has reported that it
/// works there. A package for any other one carries [`TAG_NEVER_RAN`], and the person has to say
/// that they know before it is installed.
pub const RAN_ON: &[u8] = &[MODEL_DLA32];

/// The family in tag 1: the FNIRSI DLA-16/32 Plus.
pub const FAMILY_DLA: u8 = 1;
/// The most an MCU application can be: the CH569's 64 KiB of fast code without the bootloader's 4.
pub const MOST_APPLICATION_BYTES: usize = 61_440;
/// The most an FPGA image can be: the flash U38.
pub const MOST_FPGA_BYTES: usize = FPGA_BYTES as usize;
/// The longest design name.
pub const MOST_NAME_BYTES: usize = crate::design::MOST_NAME_BYTES;
/// The most a package can be, for a caller to look at before it reads the file: both images at
/// their largest and room for fields to come.
pub const MOST_BYTES: usize = 0x110_0000;

/// The mark, the format and the length.
const HEAD_BYTES: usize = 16;
/// The head and the checksum.
const LEAST_BYTES: usize = HEAD_BYTES + 4;
const APPLICATION: &str = "MCU firmware";
const FPGA: &str = "FPGA image";

/// Why a package was not read, not written, or not taken for an analyser.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PackageError {
    /// The file does not start with the mark.
    NotAPackage,
    /// A later layout than this version of Logica reads.
    NewerFormat { found: u32 },
    /// A field that must be understood, and is not known.
    NewerField { tag: u32 },
    /// Fewer bytes than the file says it has.
    CutShort { need: usize, have: usize },
    /// The checksum over the file does not fit.
    Damaged { expected: u32, found: u32 },
    /// The file is whole, but an image is not the one its checksum was made of.
    WrongImage { what: &'static str, expected: u32, found: u32 },
    /// An image that is empty or larger than its room.
    ImageSize { what: &'static str, bytes: usize, most: usize },
    /// Something is not as the layout says.
    Malformed(&'static str),
    /// A field every package has is not there.
    Missing(&'static str),
    /// For another kind of device.
    OtherDevice { family: u8 },
    /// For a model this version does not know.
    UnknownModel { model: u8 },
    /// Marked as a test.
    Test,
    /// For the other model.
    OtherModel { package: u8, analyser: u8 },
    /// The analyser's bootloader is too old for it.
    OldBootloader { need: u8, have: u8 },
    /// Its firmware and design speak a later interface than this version of Logica.
    NewerInterface { found: u32 },
    /// Writing only: the design has an interface number that the firmware beside this code does not
    /// work with.
    OtherInterface { design: u32 },
    /// Writing only: for a model our firmware has never run on, without saying so.
    NotMarked { model: u8 },
}

impl fmt::Display for PackageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name = |model: u8| model_name(model).map_or("analyser of an unknown model", |(name, _)| name);
        match *self {
            Self::NotAPackage => {
                write!(f, "This is not a firmware package of Logica: it does not start like one.")
            }
            Self::NewerFormat { found } => write!(
                f,
                "The firmware package has format {found}, which this version of Logica cannot read (it reads format {FORMAT}). Update Logica."
            ),
            Self::NewerField { tag } => write!(
                f,
                "The firmware package needs something this version of Logica does not know (field {tag}). Update Logica."
            ),
            Self::CutShort { need, have } => write!(
                f,
                "The firmware package is cut short: it needs {need} bytes and has {have}. Get the file again."
            ),
            Self::Damaged { expected, found } => write!(
                f,
                "The firmware package is damaged: its checksum is {found:#010x}, its content gives {expected:#010x}. Get the file again."
            ),
            Self::WrongImage { what, expected, found } => write!(
                f,
                "The {what} in the firmware package is not the one it was made with: its checksum is {found:#010x}, its content gives {expected:#010x}. The package was made wrong; use another one."
            ),
            Self::ImageSize { what, bytes: 0, .. } => {
                write!(f, "The {what} for the firmware package is empty.")
            }
            Self::ImageSize { what, bytes, most } => write!(
                f,
                "The {what} for the firmware package is {bytes} bytes; the analyser has room for {most}."
            ),
            Self::Malformed(what) => {
                write!(f, "The firmware package is not as its format says: {what}. Use another one.")
            }
            Self::Missing(what) => {
                write!(f, "The firmware package leaves out {what}, which every package has. Use another one.")
            }
            Self::OtherDevice { family } => write!(
                f,
                "The firmware package is for another kind of device (family {family}), not for a DLA-16/32 Plus."
            ),
            Self::UnknownModel { model } => write!(
                f,
                "The firmware package is for a model this version of Logica does not know (model byte {model:#04x}). Update Logica."
            ),
            Self::Test => write!(
                f,
                "This firmware package is marked as a test. It was made to try Logica, not to run on an analyser."
            ),
            Self::OtherModel { package, analyser } => write!(
                f,
                "The firmware package is for a {}, and this is a {}. The FPGA image fits one model only.",
                name(package),
                name(analyser)
            ),
            Self::OldBootloader { need, have } => write!(
                f,
                "The firmware package needs a bootloader with protocol {need} or later; the analyser's has protocol {have}. Update the bootloader first."
            ),
            Self::NewerInterface { found } => write!(
                f,
                "The firmware and the FPGA design in the package speak interface {found}, and this version of Logica knows them up to {INTERFACE_CHANGES}. Update Logica."
            ),
            Self::OtherInterface { design } => write!(
                f,
                "The FPGA design has interface {design}, and the MCU firmware works with {INTERFACE} to {INTERFACE_CHANGES}. They cannot be a pair."
            ),
            Self::NotMarked { model } => write!(
                f,
                "Logica's firmware has never run on a {}, and the package has to say so.",
                name(model)
            ),
        }
    }
}

impl std::error::Error for PackageError {}

/// A firmware package. The images are parts of the file it was read from; nothing is copied.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Package<'a> {
    /// The model byte of the analyser it is for: [`MODEL_DLA32`] or [`MODEL_DLA16`].
    pub model: u8,
    /// The version of the firmware and of the design, which are released as one (ADR 0022).
    pub version: [u8; 3],
    /// The lowest protocol of our bootloader it can be written through.
    pub bootloader_protocol: u8,
    pub interface: u32,
    pub application: &'a [u8],
    pub fpga: &'a [u8],
    /// The design's name, when the package says it.
    pub design: Option<&'a str>,
    /// The commit both images were built from, when the package says it.
    pub commit: Option<[u8; 20]>,
    /// For tests only: [`Package::check_for`] refuses it.
    pub test: bool,
    /// Marked: our firmware has never run on this model. [`Package::never_ran`] is what decides.
    pub marked_never_ran: bool,
}

/// Whether `file` starts like a package. It may still be damaged or too new to read.
pub fn is_package(file: &[u8]) -> bool {
    file.starts_with(&MARK)
}

/// The number at the start of `bytes`, and what follows it.
fn number(bytes: &[u8]) -> Option<(u32, &[u8])> {
    bytes.split_first_chunk::<4>().map(|(number, rest)| (u32::from_le_bytes(*number), rest))
}

/// A body that has exactly the length of its tag.
fn exactly<const N: usize>(body: &[u8]) -> Result<[u8; N], PackageError> {
    body.try_into().map_err(|_| PackageError::Malformed("a field does not have its tag's length"))
}

fn image_size(what: &'static str, bytes: usize, most: usize) -> Result<(), PackageError> {
    if bytes == 0 || bytes > most { Err(PackageError::ImageSize { what, bytes, most }) } else { Ok(()) }
}

/// The body of an image's field: a size the analyser has room for, then the checksum.
fn image<'a>(what: &'static str, body: &'a [u8], most: usize) -> Result<&'a [u8], PackageError> {
    let (found, bytes) =
        number(body).ok_or(PackageError::Malformed("a field does not have its tag's length"))?;
    image_size(what, bytes.len(), most)?;
    let expected = crc32(bytes);
    if found == expected { Ok(bytes) } else { Err(PackageError::WrongImage { what, expected, found }) }
}

fn put(file: &mut Vec<u8>, tag: u32, body: &[&[u8]]) {
    let length: usize = body.iter().map(|part| part.len()).sum();
    file.extend_from_slice(&tag.to_le_bytes());
    // `check` has held every body far below 4 GiB
    file.extend_from_slice(&u32::try_from(length).unwrap_or(u32::MAX).to_le_bytes());
    for part in body {
        file.extend_from_slice(part);
    }
}

impl<'a> Package<'a> {
    /// Whether our firmware has never run on the model the package is for, as far as the package
    /// or this version of Logica knows. A package without the mark, from before there was one, is
    /// so held to the same.
    pub fn never_ran(&self) -> bool {
        self.marked_never_ran || !RAN_ON.contains(&self.model)
    }

    /// What the reader and the writer both hold a package to.
    fn check(&self) -> Result<(), PackageError> {
        if model_name(self.model).is_none() {
            return Err(PackageError::UnknownModel { model: self.model });
        }
        if self.bootloader_protocol == 0 || self.interface == 0 {
            return Err(PackageError::Malformed("the bootloader protocol and the interface cannot be 0"));
        }
        if let Some(name) = self.design
            && (name.is_empty() || name.len() > MOST_NAME_BYTES || name.chars().any(char::is_control))
        {
            return Err(PackageError::Malformed("the design's name is empty, too long or not plain text"));
        }
        image_size(APPLICATION, self.application.len(), MOST_APPLICATION_BYTES)?;
        image_size(FPGA, self.fpga.len(), MOST_FPGA_BYTES)
    }

    /// The package as a file. The same package always gives the same bytes: there is no time in
    /// it. Refused when a reader would refuse it, or when the firmware that is built beside this code
    /// does not work with the design: it does with its own interface, [`INTERFACE`], and with
    /// [`INTERFACE_CHANGES`], in which only the stream differs, which the firmware passes on unread.
    /// Refused too without the mark a model outside [`RAN_ON`] needs.
    pub fn encode(&self) -> Result<Vec<u8>, PackageError> {
        self.check()?;
        if !(INTERFACE..=INTERFACE_CHANGES).contains(&self.interface) {
            return Err(PackageError::OtherInterface { design: self.interface });
        }
        if self.never_ran() && !self.marked_never_ran {
            return Err(PackageError::NotMarked { model: self.model });
        }
        let mut file = Vec::with_capacity(self.application.len() + self.fpga.len() + 256);
        file.extend_from_slice(&MARK);
        file.extend_from_slice(&FORMAT.to_le_bytes());
        file.extend_from_slice(&[0; 4]);
        put(&mut file, TAG_DEVICE, &[&[FAMILY_DLA, self.model]]);
        put(&mut file, TAG_VERSION, &[&self.version]);
        put(&mut file, TAG_BOOTLOADER, &[&[self.bootloader_protocol]]);
        put(&mut file, TAG_INTERFACE, &[&self.interface.to_le_bytes()]);
        for (tag, bytes) in [(TAG_APPLICATION, self.application), (TAG_FPGA, self.fpga)] {
            put(&mut file, tag, &[&crc32(bytes).to_le_bytes(), bytes]);
        }
        if self.test {
            put(&mut file, TAG_TEST, &[]);
        }
        if self.marked_never_ran {
            put(&mut file, TAG_NEVER_RAN, &[]);
        }
        if let Some(name) = self.design {
            put(&mut file, TAG_NAME, &[name.as_bytes()]);
        }
        if let Some(commit) = &self.commit {
            put(&mut file, TAG_COMMIT, &[commit]);
        }
        let length = u32::try_from(file.len() + 4).unwrap_or(u32::MAX);
        file[HEAD_BYTES - 4..HEAD_BYTES].copy_from_slice(&length.to_le_bytes());
        let crc = crc32(&file);
        file.extend_from_slice(&crc.to_le_bytes());
        Ok(file)
    }

    /// Reads a package. Whether it may be written to an analyser is [`Package::check_for`]'s to
    /// say: a test package, or one for the other model, is read like any other.
    pub fn decode(file: &'a [u8]) -> Result<Self, PackageError> {
        let after_mark = file.strip_prefix(&MARK).ok_or(PackageError::NotAPackage)?;
        let have = file.len();
        let short = PackageError::CutShort { need: LEAST_BYTES, have };
        let (format, rest) = number(after_mark).ok_or(short.clone())?;
        if format > FORMAT {
            return Err(PackageError::NewerFormat { found: format });
        }
        if format == 0 {
            return Err(PackageError::Malformed("its format is 0"));
        }
        let (need, _) = number(rest).ok_or(short)?;
        let need = need as usize;
        if !(LEAST_BYTES..=MOST_BYTES).contains(&need) {
            return Err(PackageError::Malformed("the length it gives is not one a package can have"));
        }
        if have < need {
            return Err(PackageError::CutShort { need, have });
        }
        if have > need {
            return Err(PackageError::Malformed("more bytes follow after its end"));
        }
        let (content, found) = file.split_at(need - 4);
        let found = u32::from_le_bytes(exactly(found)?);
        let expected = crc32(content);
        if found != expected {
            return Err(PackageError::Damaged { expected, found });
        }
        Self::fields(&content[HEAD_BYTES..])
    }

    fn fields(mut rest: &'a [u8]) -> Result<Self, PackageError> {
        let (mut model, mut version, mut bootloader, mut interface) = (None, None, None, None);
        let (mut application, mut fpga, mut design, mut commit) = (None, None, None, None);
        let (mut test, mut marked_never_ran) = (false, false);
        let mut last = 0;
        while !rest.is_empty() {
            let past = PackageError::Malformed("a field runs past the end");
            let (tag, after) = number(rest).ok_or(past.clone())?;
            let (length, after) = number(after).ok_or(past.clone())?;
            let (body, after) = after.split_at_checked(length as usize).ok_or(past)?;
            if tag <= last {
                return Err(PackageError::Malformed("a field is there twice or out of order"));
            }
            (last, rest) = (tag, after);
            match tag {
                TAG_DEVICE => {
                    let [family, byte] = exactly(body)?;
                    if family != FAMILY_DLA {
                        return Err(PackageError::OtherDevice { family });
                    }
                    model = Some(byte);
                }
                TAG_VERSION => version = Some(exactly(body)?),
                TAG_BOOTLOADER => bootloader = Some(exactly::<1>(body)?[0]),
                TAG_INTERFACE => interface = Some(u32::from_le_bytes(exactly(body)?)),
                TAG_APPLICATION => application = Some(image(APPLICATION, body, MOST_APPLICATION_BYTES)?),
                TAG_FPGA => fpga = Some(image(FPGA, body, MOST_FPGA_BYTES)?),
                TAG_TEST => {
                    exactly::<0>(body)?;
                    test = true;
                }
                TAG_NEVER_RAN => {
                    exactly::<0>(body)?;
                    marked_never_ran = true;
                }
                TAG_NAME => {
                    let name = core::str::from_utf8(body)
                        .map_err(|_| PackageError::Malformed("the design's name is not text"))?;
                    design = Some(name);
                }
                TAG_COMMIT => commit = Some(exactly(body)?),
                _ if tag & OPTIONAL != 0 => {}
                _ => return Err(PackageError::NewerField { tag }),
            }
        }
        let package = Self {
            model: model.ok_or(PackageError::Missing("the model it is for"))?,
            version: version.ok_or(PackageError::Missing("its version"))?,
            bootloader_protocol: bootloader.ok_or(PackageError::Missing("the bootloader it needs"))?,
            interface: interface.ok_or(PackageError::Missing("the interface number"))?,
            application: application.ok_or(PackageError::Missing("the MCU firmware"))?,
            fpga: fpga.ok_or(PackageError::Missing("the FPGA image"))?,
            design,
            commit,
            test,
            marked_never_ran,
        };
        package.check()?;
        Ok(package)
    }

    /// Whether the package may be written to an analyser with this model byte and this protocol
    /// of its bootloader: `Err` with the reason when it is a test, for the other model, or needs
    /// a newer bootloader or a newer Logica. To be asked before anything is written.
    pub fn check_for(&self, model: u8, bootloader_protocol: u8) -> Result<(), PackageError> {
        if self.test {
            return Err(PackageError::Test);
        }
        if self.model != model {
            return Err(PackageError::OtherModel { package: self.model, analyser: model });
        }
        if self.bootloader_protocol > bootloader_protocol {
            return Err(PackageError::OldBootloader {
                need: self.bootloader_protocol,
                have: bootloader_protocol,
            });
        }
        if self.interface > INTERFACE_CHANGES {
            return Err(PackageError::NewerInterface { found: self.interface });
        }
        Ok(())
    }

    /// The name of its file, such as `logica-dla32-0.1.0.fw`; a test's ends in `-test.fw`. A
    /// reader goes by the content, never by the name.
    pub fn file_name(&self) -> String {
        let model = match self.model {
            MODEL_DLA32 => "dla32",
            MODEL_DLA16 => "dla16",
            _ => "dla",
        };
        let [major, minor, patch] = self.version;
        format!("logica-{model}-{major}.{minor}.{patch}{}.fw", if self.test { "-test" } else { "" })
    }
}
