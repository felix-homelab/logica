//! Updating an analyser that waits in our bootloader, from FNIRSI's firmware file
//! (`devices/fnirsi-dla/docs/FIRMWARE.md`, "The container"; ADR 0016) or from a package of ours
//! (`devices/fnirsi-dla/docs/package.md`; ADR 0019).
//!
//! [`Package`] reads FNIRSI's file: a header that names two images, the MCU application and the
//! FPGA image. A package of ours holds the same two and says what it is for; both go the same way
//! from there. [`DlaFirmware`] is the analyser opened for an update, as the engine uses it
//! (`logica_device::FirmwareUpdate`): it compares both images with what the analyser holds,
//! writes only what differs through [`crate::boot`], in the order that never starts a new
//! application with an old FPGA image or the reverse, and starts the firmware.
//!
//! The file may also be a bootloader image of ours ([`bootloader_image`]): then the bootloader
//! replaces itself with it (`0xC5`) and nothing else is touched.
//!
//! It only ever talks to our own bootloader: [`crate::boot::Bootloader::identify`] is the only way
//! to get one. An analyser with FNIRSI's bootloader is not touched.

use logica_device::{
    DeviceError, FirmwareConfirm, FirmwarePart, FirmwarePlan, FirmwareProgress, FirmwareUpdate,
};

use crate::boot::{BootError, Bootloader, Held, Image, Link, Memory, Pair, Progress, Stage};
use crate::boot_wire::{APPLICATION_START, BOOTLOADER_BYTES, BOOTLOADER_MARK, KIND_VENDOR};
use crate::ours_wire::{FIRMWARE_MARK, model_name};
use crate::package_wire::is_package;

mod file;

use file::{File, Firmware, Installed};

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

/// What an analyser that runs our firmware says of itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RunsOurs {
    pub version: [u8; 3],
    pub model: u8,
}

/// What a firmware file would write, read from the file alone, for an analyser that still runs
/// its application and so cannot be compared with it yet. `runs` is what our firmware says of
/// itself, when that is what runs.
pub fn plan_unseen(file: &[u8], runs: Option<RunsOurs>) -> Result<FirmwarePlan, DeviceError> {
    let state = "The analyser runs its firmware. To update it, Logica restarts it into its bootloader first, compares the file with what it holds, and writes only what differs.".to_string();
    let firmware = match File::read(file)? {
        File::Bootloader => {
            return Ok(FirmwarePlan {
                state,
                parts: vec![bootloader_part(file, false)],
                notes: bootloader_notes(false),
                confirm: None,
            });
        }
        File::Firmware(firmware) => firmware,
    };
    let model = if let Some(ours) = &firmware.ours {
        // which bootloader it has is seen only there
        firmware.check_for(runs.map_or(ours.model, |runs| runs.model), u8::MAX)?;
        format!(
            "The package is for the {}. Once the analyser is in its bootloader, Logica asks it for its model and writes nothing to another one.",
            model_name(ours.model).map_or("DLA-16/32 Plus", |(name, _)| name)
        )
    } else {
        "If the FPGA image is written, it must be the one for this model (16 or 32 channels). The file does not say which model it is for.".to_string()
    };
    let mut notes: Vec<String> =
        firmware.change(runs.map(|runs| Installed::Ours(runs.version))).into_iter().collect();
    notes.extend([
        "What the analyser holds already is not written again; which images that are is known only once it is in its bootloader.".to_string(),
        model,
        STOPS_AND_RESTARTS.to_string(),
    ]);
    let parts = firmware_parts(&firmware.images, false, false);
    Ok(FirmwarePlan { state, parts, notes, confirm: firmware.confirm() })
}

/// What the person has to confirm before `file` is written, whatever the analyser's state.
pub fn confirm(file: &[u8]) -> Result<Option<FirmwareConfirm>, DeviceError> {
    Ok(match File::read(file)? {
        File::Bootloader => None,
        File::Firmware(firmware) => firmware.confirm(),
    })
}

const STOPS_AND_RESTARTS: &str = "When the update is done, the analyser restarts with this firmware. If the update stops, for example because the cable is pulled, the analyser waits in its bootloader and the update can be run again.";

fn bootloader_part(file: &[u8], installed: bool) -> FirmwarePart {
    FirmwarePart { name: BOOTLOADER.to_string(), label: None, bytes: file.len() as u64, installed }
}

/// Both images, and whether the analyser holds them.
fn firmware_parts(images: &Package<'_>, application: bool, fpga: bool) -> Vec<FirmwarePart> {
    let part = |name: &str, part: &Part<'_>, installed| FirmwarePart {
        name: name.to_string(),
        label: Some(part.label.clone()),
        bytes: part.bytes.len() as u64,
        installed,
    };
    vec![part(APPLICATION, &images.application, application), part(FPGA, &images.fpga, fpga)]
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
    /// is not a whole one; `None` for a plain image, which starts with an instruction. A package
    /// of ours is refused: the tool writes one image or FNIRSI's file, and would take the whole
    /// package for an image.
    pub fn recognise(file: &'a [u8]) -> Result<Option<Self>, String> {
        if is_package(file) {
            return Err("This is a firmware package of Logica with both images, not a plain image. Install it in the app with \"Update firmware…\", which checks what it is for and writes both images in the safe order; here, use the .bin images it was made from.".to_string());
        }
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

/// An analyser in our bootloader, opened for an update.
pub struct DlaFirmware<L: Link> {
    boot: Bootloader<L>,
    /// The update has come to its first command that changes flash.
    changed: bool,
}

impl<L: Link> DlaFirmware<L> {
    pub fn new(boot: Bootloader<L>) -> Self {
        Self { boot, changed: false }
    }

    /// The analyser's model byte and name, or why no firmware may be written to it: the FPGA
    /// image is for one model, and a model is never guessed.
    pub fn model(&mut self) -> Result<(u8, &'static str), DeviceError> {
        let byte = self.boot.model_byte().map_err(|error| {
            DeviceError::new(format!(
                "Logica could not read which model the analyser is, so it writes no firmware to it: {error}"
            ))
        })?;
        model_name(byte).map(|(name, _)| (byte, name)).ok_or_else(|| {
            DeviceError::new(format!(
                "The analyser's factory settings hold the model byte {byte:#04x}, which is neither a DLA-32 Plus (0xfa) nor a DLA-16 Plus (0xfc). The FPGA image is made for one model, so Logica writes no firmware to it."
            ))
        })
    }

    /// Whether `firmware` may be written to this analyser, by what the analyser itself says: its
    /// model's name, or why not.
    fn admit(&mut self, firmware: &Firmware<'_>) -> Result<&'static str, DeviceError> {
        let (model, name) = self.model()?;
        let protocol = self.boot.describe().map_err(device)?.protocol;
        firmware.check_for(model, protocol)?;
        Ok(name)
    }

    /// The firmware the record in force is for, when the flash holds it. Ours says its version.
    fn installed(&mut self, held: &Held) -> Result<Option<Installed>, DeviceError> {
        let Some(record) = held.record.filter(|_| held.recorded) else {
            return Ok(None);
        };
        if self.boot.code_word(APPLICATION_START + 4).map_err(device)? == FIRMWARE_MARK {
            let [version @ .., _] = self.boot.code_word(APPLICATION_START + 8).map_err(device)?;
            return Ok(Some(Installed::Ours(version)));
        }
        Ok((record.kind == KIND_VENDOR).then_some(Installed::Vendor))
    }

    /// [`FirmwareUpdate::run`] for an analyser that was sent into its bootloader for it: when the
    /// update is refused before anything was changed, the analyser is not left waiting but
    /// started again. That also wakes a flash that sleeps, if our firmware runs on it.
    pub fn run_sent(
        &mut self,
        file: &[u8],
        progress: &mut dyn FnMut(FirmwareProgress),
    ) -> Result<String, DeviceError> {
        self.changed = false;
        self.update(file, progress).map_err(|why| {
            if self.changed {
                return why;
            }
            let back = match self.start_again() {
                Ok(()) => "it was restarted into its firmware again.".to_string(),
                Err(error) => format!("it could not be restarted and waits in its bootloader: {error}"),
            };
            DeviceError::new(format!("{why} Nothing in the analyser was changed, and {back}"))
        })
    }

    fn start_again(&mut self) -> Result<(), DeviceError> {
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
                    self.changed = true;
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
                self.changed = true;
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

    fn update(
        &mut self,
        file: &[u8],
        progress: &mut dyn FnMut(FirmwareProgress),
    ) -> Result<String, DeviceError> {
        let firmware = match File::read(file)? {
            File::Bootloader => return self.run_bootloader(file, progress),
            File::Firmware(firmware) => firmware,
        };
        let pair = firmware.pair()?;
        self.admit(&firmware)?;
        self.write(&firmware.images, &pair, progress)
    }
}

impl<L: Link + Send> FirmwareUpdate for DlaFirmware<L> {
    fn plan(&mut self, file: &[u8]) -> Result<FirmwarePlan, DeviceError> {
        let firmware = match File::read(file)? {
            File::Bootloader => {
                let installed = self.holds_bootloader(file)?;
                let waiting = self.boot.describe().map_err(device)?.waiting.reason();
                return Ok(FirmwarePlan {
                    state: format!("The analyser waits in its bootloader: {waiting}."),
                    parts: vec![bootloader_part(file, installed)],
                    notes: bootloader_notes(installed),
                    confirm: None,
                });
            }
            File::Firmware(firmware) => firmware,
        };
        let pair = firmware.pair()?;
        let model = self.admit(&firmware)?;
        let held = self.boot.compare(&pair).map_err(device)?;
        if let Some(why) = held.refusal() {
            return Err(DeviceError::new(why));
        }
        let mut notes = Vec::new();
        if !held.all_of(&pair) {
            notes.extend(firmware.change(self.installed(&held)?));
        }
        if held.fpga_empty {
            notes.push(
                "The flash with the FPGA image (U38) reads as empty. If the update cannot write it, it sleeps: unplug the analyser, plug it in again, and run the update again."
                    .to_string(),
            );
        }
        if !held.fpga && firmware.ours.is_none() {
            notes.push(format!(
                "This analyser is the {model}, and the FPGA image must be the one for it. The file does not say which model it is for: with the other model's image the analyser cannot capture until the right file is installed."
            ));
        }
        if held.fpga && held.application && !held.all_of(&pair) {
            let record = if held.record.is_some() {
                "the bootloader's record is not the one this firmware gets"
            } else {
                "the bootloader has no record that says so"
            };
            notes.push(format!(
                "The analyser holds both images already, but {record}. The update writes only that record."
            ));
        }
        if held.all_of(&pair) {
            notes.push(
                "The analyser holds exactly this firmware. Nothing is written; the update only starts it."
                    .to_string(),
            );
        } else {
            notes.push(STOPS_AND_RESTARTS.to_string());
        }
        Ok(FirmwarePlan {
            state: format!("The analyser waits in its bootloader: {}.", held.waiting.reason()),
            parts: firmware_parts(&firmware.images, held.application, held.fpga),
            notes,
            confirm: firmware.confirm(),
        })
    }

    fn confirm(&self, file: &[u8]) -> Result<Option<FirmwareConfirm>, DeviceError> {
        confirm(file)
    }

    fn run(
        &mut self,
        file: &[u8],
        progress: &mut dyn FnMut(FirmwareProgress),
    ) -> Result<String, DeviceError> {
        self.update(file, progress)
    }
}

#[cfg(test)]
mod tests;
