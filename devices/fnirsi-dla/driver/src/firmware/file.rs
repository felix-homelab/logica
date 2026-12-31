//! Which of the three kinds of file an update was given, and what it holds. Reading it needs no
//! analyser: a file that is damaged, too new or something else is refused before one is touched.

use logica_device::DeviceError;

use super::{Package, Part, bootloader_image};
use crate::boot::{Image, Kind, Pair};
use crate::ours_wire::MODEL_DLA16;
use crate::package_wire::{Package as Ours, PackageError, is_package};

/// A file an update takes.
pub(super) enum File<'a> {
    /// A bootloader image of ours; [`crate::boot::Bootloader::replace`] checks the rest of it.
    Bootloader,
    Firmware(Firmware<'a>),
}

/// Both images of a firmware, FNIRSI's or ours.
pub(super) struct Firmware<'a> {
    pub images: Package<'a>,
    /// The package of ours the images are from; `None` for FNIRSI's file.
    pub ours: Option<Ours<'a>>,
}

/// The firmware an analyser has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Installed {
    Vendor,
    /// Ours, with its version.
    Ours([u8; 3]),
}

impl Installed {
    fn name(self) -> String {
        match self {
            Self::Vendor => "FNIRSI's firmware".to_string(),
            Self::Ours([major, minor, patch]) => format!("Logica {major}.{minor}.{patch}"),
        }
    }

    /// The same in a sentence of the plan, where "Logica 0.1.0" alone would read as the app.
    fn said(self) -> String {
        match self {
            Self::Vendor => self.name(),
            Self::Ours([major, minor, patch]) => {
                format!("Logica's firmware {major}.{minor}.{patch}")
            }
        }
    }
}

fn refused(error: PackageError) -> DeviceError {
    DeviceError::new(error.to_string())
}

impl<'a> File<'a> {
    pub fn read(file: &'a [u8]) -> Result<Self, DeviceError> {
        if is_package(file) {
            let ours = Ours::decode(file).map_err(refused)?;
            let name = Installed::Ours(ours.version).name();
            let design = ours.design.map_or_else(|| name.clone(), |design| format!("{name}, {design}"));
            let images = Package {
                application: Part { label: name, bytes: ours.application },
                fpga: Part { label: design, bytes: ours.fpga },
            };
            return Ok(Self::Firmware(Firmware { images, ours: Some(ours) }));
        }
        if bootloader_image(file) {
            return Ok(Self::Bootloader);
        }
        let images = Package::parse(file).map_err(DeviceError::new)?;
        Ok(Self::Firmware(Firmware { images, ours: None }))
    }
}

impl Firmware<'_> {
    /// Both images as they are written. The watchdog is on for ours and never for FNIRSI's
    /// (ADR 0019).
    pub fn pair(&self) -> Result<Pair, DeviceError> {
        let image = |image: Result<Image, _>| image.map_err(super::device);
        Ok(Pair {
            application: image(Image::application(self.images.application.bytes))?,
            fpga: image(Image::fpga(self.images.fpga.bytes))?,
            kind: if self.ours.is_some() { Kind::Ours { watchdog: true } } else { Kind::Vendor },
        })
    }

    /// Whether it may be written to an analyser with this model byte through a bootloader with
    /// this protocol. FNIRSI's file does not say what it is for.
    pub fn check_for(&self, model: u8, bootloader_protocol: u8) -> Result<(), DeviceError> {
        self.ours.as_ref().map_or(Ok(()), |ours| ours.check_for(model, bootloader_protocol).map_err(refused))
    }

    /// What was tried of our firmware on the model a package of ours is for, where that is less
    /// than on the DLA-32 Plus. Said in the plan, with nothing to tick: the maintainer decided on
    /// 2026-12-31 that the DLA-16 Plus's package is installed like the other (#454). The package's
    /// own "never ran" mark stays, for the versions of Logica that go by it.
    pub fn tried(&self) -> Option<String> {
        self.ours.as_ref().filter(|ours| ours.model == MODEL_DLA16).map(|_| {
            // on 2026-12-29, started by another bootloader than ours
            "On a DLA-16 Plus, a trial build of Logica's firmware ran on one analyser, with another bootloader than Logica's. The package of a release has not run on that model.".to_string()
        })
    }

    /// From which firmware to which the update goes. The versions are told, never used to
    /// decide anything (ADR 0022).
    pub fn change(&self, from: Option<Installed>) -> Option<String> {
        let to = self.ours.as_ref().map_or(Installed::Vendor, |ours| Installed::Ours(ours.version));
        let name = to.said();
        match (from, to) {
            (Some(Installed::Vendor), Installed::Vendor) => None,
            (None, _) => Some(format!("The update installs {name}.")),
            (Some(Installed::Ours(from)), Installed::Ours(to)) if from == to => {
                Some(format!("The version stays {name}."))
            }
            (Some(from @ Installed::Ours(old)), Installed::Ours(new)) if new < old => Some(format!(
                "The analyser goes back from {} to {name}, a lower version number. That is allowed; an older firmware may lack what the installed one can do.",
                from.said()
            )),
            (Some(from), _) => Some(format!("The analyser goes from {} to {name}.", from.said())),
        }
    }
}
