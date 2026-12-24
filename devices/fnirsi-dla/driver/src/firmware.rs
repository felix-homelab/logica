//! Updating an analyser that waits in our bootloader, from FNIRSI's firmware file
//! (`devices/fnirsi-dla/docs/FIRMWARE.md`, "The container"; ADR 0016).
//!
//! [`Package`] reads the file: a header that names two images, the MCU application and the FPGA
//! image. [`DlaFirmware`] is the analyser opened for an update, as the engine uses it
//! (`logica_device::FirmwareUpdate`): it compares both images with what the analyser holds,
//! writes only what differs through [`crate::boot`], in the order that never starts a new
//! application with an old FPGA image or the reverse, and starts the firmware.
//!
//! The file may also be a bootloader image of ours ([`bootloader_image`]): then the bootloader
//! replaces itself with it (`0xC5`) and nothing else is touched.
//!
//! It only ever talks to our own bootloader: [`crate::boot::Bootloader::identify`] is the only way
//! to get one. An analyser with FNIRSI's bootloader is not touched.

use logica_device::{DeviceError, FirmwarePart, FirmwarePlan, FirmwareProgress, FirmwareUpdate};

use crate::boot::{BootError, Bootloader, Image, Kind, Link, Memory, Pair, Progress, Stage};
use crate::boot_wire::{BOOTLOADER_BYTES, BOOTLOADER_MARK};
use crate::ours_wire::model_name;

/// The header's length; the images follow it.
const HEADER_BYTES: usize = 0x1000;
/// One record of the header: a name, then offset, length and last offset as 32-bit numbers.
const RECORD_BYTES: usize = 44;
const NAME_BYTES: usize = 32;

const APPLICATION: &str = "MCU application";
const FPGA: &str = "FPGA image";
const BOOTLOADER: &str = "Bootloader";

/// Whether `file` is a bootloader image of ours: at most one sector, with our mark at byte 4.
/// Everything else about it is checked by [`Bootloader::replace`] before anything is written.
pub fn bootloader_image(file: &[u8]) -> bool {
    file.len() <= BOOTLOADER_BYTES as usize && file.get(4..8) == Some(&BOOTLOADER_MARK[..])
}

/// What a firmware file would write, read from the file alone, for an analyser that still runs
/// its application and so cannot be compared with it yet.
pub fn plan_unseen(file: &[u8]) -> Result<FirmwarePlan, DeviceError> {
    let state = "The analyser runs its firmware. To update it, Logica restarts it into its bootloader first, compares the file with what it holds, and writes only what differs.".to_string();
    if bootloader_image(file) {
        return Ok(FirmwarePlan {
            state,
            parts: vec![FirmwarePart {
                name: BOOTLOADER.to_string(),
                label: None,
                bytes: file.len() as u64,
                installed: false,
            }],
            notes: bootloader_notes(false),
        });
    }
    let package = Package::parse(file).map_err(DeviceError::new)?;
    let part = |name: &str, part: &Part<'_>| FirmwarePart {
        name: name.to_string(),
        label: Some(part.label.clone()),
        bytes: part.bytes.len() as u64,
        installed: false,
    };
    Ok(FirmwarePlan {
        state,
        parts: vec![part(APPLICATION, &package.application), part(FPGA, &package.fpga)],
        notes: vec![
            "What the analyser holds already is not written again; which images that are is known only once it is in its bootloader.".to_string(),
            "If the FPGA image is written, it must be the one for this model (16 or 32 channels). The file does not say which model it is for.".to_string(),
            "If the update stops, the analyser waits in its bootloader and the update can be run again.".to_string(),
        ],
    })
}

fn bootloader_notes(installed: bool) -> Vec<String> {
    if installed {
        return vec![
            "The analyser has exactly this bootloader. Nothing is written; the analyser is only restarted."
                .to_string(),
        ];
    }
    vec![
        "The new bootloader is first written to a spare part of the flash and checked there. Only then the bootloader erases itself and writes the new one in its place. The firmware, the FPGA image and the chip's settings are not touched.".to_string(),
        "Keep the analyser plugged in. For a moment during the replacement it has no bootloader: if the power goes exactly then, it can only be brought back with the case open (SW4 and WCH's tool).".to_string(),
    ]
}

/// One image of a firmware file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Part<'a> {
    /// The name the file gives it, such as `APP_DLA32_V1.1_260520.bin`.
    pub label: String,
    pub bytes: &'a [u8],
}

/// FNIRSI's firmware file, read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Package<'a> {
    pub application: Part<'a>,
    pub fpga: Part<'a>,
}

fn not_a_package(why: &str) -> String {
    format!(
        "This is not a firmware file for the DLA-16/32 Plus: {why}. Choose the .bin file from FNIRSI's firmware download."
    )
}

fn record<'a>(file: &'a [u8], index: usize, prefix: &str, what: &str) -> Result<Part<'a>, String> {
    let at = index * RECORD_BYTES;
    let raw = file.get(at..at + RECORD_BYTES).ok_or_else(|| not_a_package("it is too short"))?;
    let (name, numbers) = raw.split_at(NAME_BYTES);
    let end = name.iter().position(|&byte| byte == 0).unwrap_or(NAME_BYTES);
    let label = name.get(..end).unwrap_or_default();
    if label.is_empty() || !label.iter().all(|byte| byte.is_ascii_graphic()) {
        return Err(not_a_package(&format!("its header does not name the {what}")));
    }
    let label = String::from_utf8_lossy(label).into_owned();
    if !label.starts_with(prefix) {
        return Err(not_a_package(&format!("where the {what} is expected its header names \"{label}\"")));
    }
    let number = |k: usize| {
        numbers
            .get(k * 4..k * 4 + 4)
            .and_then(|b| b.first_chunk::<4>())
            .map_or(0, |b| u64::from(u32::from_le_bytes(*b)))
    };
    let (offset, length, last) = (number(0), number(1), number(2));
    let whole = offset >= HEADER_BYTES as u64
        && length > 0
        && offset + length <= file.len() as u64
        && last + 1 == offset + length;
    if !whole {
        return Err(not_a_package(&format!("the {what} its header describes does not lie in the file")));
    }
    let (from, to) = (usize::try_from(offset).unwrap_or(0), usize::try_from(offset + length).unwrap_or(0));
    let bytes = file.get(from..to).ok_or_else(|| not_a_package("it is cut off"))?;
    Ok(Part { label, bytes })
}

impl<'a> Package<'a> {
    /// For the bench tool, which takes a firmware file or a plain image: the package when
    /// `file` starts like one (its first record names the application), refused when it then
    /// is not a whole one; `None` for a plain image, which starts with an instruction.
    pub fn recognise(file: &'a [u8]) -> Result<Option<Self>, String> {
        if file.starts_with(b"APP") { Self::parse(file).map(Some) } else { Ok(None) }
    }

    /// Reads a firmware file. Everything the header says is checked against the file; a file
    /// that is something else is refused with the reason.
    pub fn parse(file: &'a [u8]) -> Result<Self, String> {
        if file.len() < HEADER_BYTES {
            return Err(not_a_package("it is too short"));
        }
        let application = record(file, 0, "APP", APPLICATION)?;
        let fpga = record(file, 1, "FPGA", FPGA)?;
        let rest = file.get(2 * RECORD_BYTES..HEADER_BYTES).unwrap_or_default();
        if rest.iter().any(|&byte| byte != 0) {
            return Err(not_a_package("its header holds more than the two images Logica knows"));
        }
        Ok(Package { application, fpga })
    }
}

fn device(error: BootError) -> DeviceError {
    DeviceError::new(error.to_string())
}

/// What a step of writing one image is called. An erase belongs to the writing after it, and the
/// commit is a stage of its own.
fn step_text(what: &str, step: Progress) -> Option<String> {
    match step {
        Progress::Erase { .. } | Progress::Commit => None,
        Progress::Program { .. } => Some(format!("Writing the {what}")),
        Progress::Check => Some(format!("Checking the {what}")),
    }
}

/// Both images of FNIRSI's package, as they are written.
fn pair(package: &Package<'_>) -> Result<Pair, DeviceError> {
    Ok(Pair {
        application: Image::application(package.application.bytes).map_err(device)?,
        fpga: Image::fpga(package.fpga.bytes).map_err(device)?,
        kind: Kind::Vendor,
    })
}

/// An analyser in our bootloader, opened for an update.
pub struct DlaFirmware<L: Link> {
    boot: Bootloader<L>,
}

impl<L: Link> DlaFirmware<L> {
    pub fn new(boot: Bootloader<L>) -> Self {
        Self { boot }
    }

    /// The analyser's name, or why no firmware may be written to it: the FPGA image is for one
    /// model, and a model is never guessed.
    pub fn model(&mut self) -> Result<&'static str, DeviceError> {
        let byte = self.boot.model_byte().map_err(|error| {
            DeviceError::new(format!(
                "Logica could not read which model the analyser is, so it writes no firmware to it: {error}"
            ))
        })?;
        model_name(byte).map(|(name, _)| name).ok_or_else(|| {
            DeviceError::new(format!(
                "The analyser's factory settings hold the model byte {byte:#04x}, which is neither a DLA-32 Plus (0xfa) nor a DLA-16 Plus (0xfc). The FPGA image is made for one model, so Logica writes no firmware to it."
            ))
        })
    }

    /// Lets an analyser that was sent into its bootloader for an update start its application
    /// again, when nothing was written.
    pub fn start_again(&mut self) -> Result<(), DeviceError> {
        self.boot.set_boot_selection(false).map_err(device)?;
        self.boot.restart().map_err(device)
    }

    /// Takes the bootloader back (the tests look at the device afterwards).
    pub fn into_bootloader(self) -> Bootloader<L> {
        self.boot
    }

    /// Whether the bootloader in place is exactly `file`.
    fn holds_bootloader(&mut self, file: &[u8]) -> Result<bool, DeviceError> {
        let image = Image::new(file, BOOTLOADER_BYTES, "bootloader").map_err(device)?;
        Ok(self.boot.verify(Memory::Code, 0, &image).map_err(device)?.matches())
    }

    /// Replaces the bootloader with `file` and restarts the analyser.
    fn run_bootloader(
        &mut self,
        file: &[u8],
        progress: &mut dyn FnMut(FirmwareProgress),
    ) -> Result<String, DeviceError> {
        let total = file.len().next_multiple_of(4) as u64;
        let mut did = Vec::new();
        if !self.holds_bootloader(file)? {
            let mut written = 0;
            self.boot
                .replace(file, &mut |step| {
                    let step = match step {
                        Progress::Erase { .. } => return,
                        Progress::Program { done, .. } => {
                            written = u64::from(done);
                            "Writing the new bootloader to the spare sector"
                        }
                        Progress::Check => "Checking the new bootloader",
                        Progress::Commit => "Replacing the bootloader. Keep the analyser plugged in",
                    };
                    progress(FirmwareProgress { step: step.to_string(), done: written, total });
                })
                .map_err(device)?;
            did.push("replaced the bootloader".to_string());
        }
        progress(FirmwareProgress { step: "Restarting the analyser".to_string(), done: total, total });
        if self.boot.stays().map_err(device)? {
            self.boot.set_boot_selection(false).map_err(device)?;
        }
        self.boot.restart().map_err(device)?;
        did.push("restarted the analyser".to_string());
        Ok(did.join(", "))
    }

    /// Writes what the analyser does not hold of `pair`, commits it and starts it.
    fn write(
        &mut self,
        package: &Package<'_>,
        pair: &Pair,
        progress: &mut dyn FnMut(FirmwareProgress),
    ) -> Result<String, DeviceError> {
        let held = self.boot.compare(pair).map_err(device)?;
        let fpga_bytes = if held.fpga { 0 } else { u64::from(pair.fpga.length()) };
        let application_bytes = if held.application { 0 } else { u64::from(pair.application.length()) };
        let total = fpga_bytes + application_bytes;
        let mut done = 0;
        self.boot
            .update(pair, &held, &mut |stage| {
                let step = match stage {
                    Stage::Mark => Some("Recording that the FPGA image is being replaced".to_string()),
                    Stage::Fpga(step) => {
                        if let Progress::Program { done: written, .. } = step {
                            done = u64::from(written);
                        }
                        step_text(FPGA, step)
                    }
                    Stage::Application(step) => {
                        if let Progress::Program { done: written, .. } = step {
                            done = fpga_bytes + u64::from(written);
                        }
                        step_text(APPLICATION, step)
                    }
                    Stage::Commit => Some("Recording the firmware as installed".to_string()),
                };
                if let Some(step) = step {
                    progress(FirmwareProgress { step, done, total });
                }
            })
            .map_err(device)?;

        let mut did = Vec::new();
        if !held.fpga {
            did.push(format!("wrote the FPGA image ({})", package.fpga.label));
        }
        if !held.application {
            did.push(format!("wrote the MCU application ({})", package.application.label));
        }
        if did.is_empty() && !held.all_of(pair) {
            did.push("recorded the firmware as installed".to_string());
        }
        progress(FirmwareProgress { step: "Starting the firmware".to_string(), done: total, total });
        if self.boot.stays().map_err(device)? {
            self.boot.set_boot_selection(false).map_err(device)?;
        }
        self.boot.restart().map_err(device)?;
        did.push("started the firmware".to_string());
        Ok(did.join(", "))
    }
}

impl<L: Link + Send> FirmwareUpdate for DlaFirmware<L> {
    fn plan(&mut self, file: &[u8]) -> Result<FirmwarePlan, DeviceError> {
        if bootloader_image(file) {
            let installed = self.holds_bootloader(file)?;
            let waiting = self.boot.describe().map_err(device)?.waiting.reason();
            return Ok(FirmwarePlan {
                state: format!("The analyser waits in its bootloader: {waiting}."),
                parts: vec![FirmwarePart {
                    name: BOOTLOADER.to_string(),
                    label: None,
                    bytes: file.len() as u64,
                    installed,
                }],
                notes: bootloader_notes(installed),
            });
        }
        let package = Package::parse(file).map_err(DeviceError::new)?;
        let pair = pair(&package)?;
        let model = self.model()?;
        let held = self.boot.compare(&pair).map_err(device)?;
        let mut notes = Vec::new();
        if !held.fpga {
            notes.push(format!(
                "This analyser is the {model}, and the FPGA image must be the one for it. The file does not say which model it is for: with the other model's image the analyser cannot capture until the right file is installed."
            ));
        }
        if held.fpga && held.application && !held.all_of(&pair) {
            notes.push(
                "The analyser holds both images already, but the bootloader has no record that says so. The update writes only that record."
                    .to_string(),
            );
        }
        if held.all_of(&pair) {
            notes.push(
                "The analyser holds exactly this firmware. Nothing is written; the update only starts it."
                    .to_string(),
            );
        } else {
            notes.push(
                "If the update stops, for example because the cable is pulled, the analyser waits in its bootloader and the update can be run again."
                    .to_string(),
            );
        }
        let part = |name: &str, part: &Part<'_>, installed| FirmwarePart {
            name: name.to_string(),
            label: Some(part.label.clone()),
            bytes: part.bytes.len() as u64,
            installed,
        };
        Ok(FirmwarePlan {
            state: format!("The analyser waits in its bootloader: {}.", held.waiting.reason()),
            parts: vec![
                part(APPLICATION, &package.application, held.application),
                part(FPGA, &package.fpga, held.fpga),
            ],
            notes,
        })
    }

    fn run(
        &mut self,
        file: &[u8],
        progress: &mut dyn FnMut(FirmwareProgress),
    ) -> Result<String, DeviceError> {
        if bootloader_image(file) {
            return self.run_bootloader(file, progress);
        }
        let package = Package::parse(file).map_err(DeviceError::new)?;
        let pair = pair(&package)?;
        self.model()?;
        self.write(&package, &pair, progress)
    }
}

#[cfg(test)]
mod tests;
