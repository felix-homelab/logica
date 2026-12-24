//! The bench's steps towards the first write of U38
//! (`devices/fnirsi-dla/docs/first-flash-write.md`), for `examples/dla_boot.rs`. The app and the
//! engine use none of this. Nothing here can name the bootloader's area: the trial and the forced
//! write go to U38, and an [`Image`] for the application cannot reach below `0x1000`.

use std::time::Duration;

use super::{BootError, Bootloader, Held, Image, Link, Memory, Pair, Progress, Stage, wire};
use crate::boot_wire::Record;
use crate::ours_wire::{self, model_name};

/// The one sector the trial writes: the last of U38, far above FNIRSI's image.
pub const TRIAL_SECTOR: u32 = wire::FPGA_BYTES - wire::SECTOR_BYTES;

const SECTOR: usize = wire::SECTOR_BYTES as usize;

/// What the trial writes: no two neighbouring bytes or pages alike, so that a swapped or lost
/// page shows in the sum.
pub fn trial_pattern() -> Vec<u8> {
    (0..SECTOR).map(|i| (i ^ (i >> 8) ^ 0x5A).to_le_bytes()[0]).collect()
}

fn erased_crc() -> u32 {
    wire::crc32(&[0xFF; SECTOR])
}

/// What the trial found before it wrote anything.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrialLook {
    /// The sector is erased, and U38 answers with something at its start.
    Ready,
    /// The sector holds something; the CRC-32 of it.
    NotErased(u32),
    /// The start of U38, where the FPGA image lies, reads as all ones or all zeros. A flash
    /// that sleeps reads like that, and would also seem to have an erased sector.
    Silent,
}

impl TrialLook {
    /// Why the trial does not write, if it does not.
    pub fn refusal(&self) -> Option<String> {
        match self {
            Self::Ready => None,
            Self::NotErased(crc) => Some(format!(
                "The sector at {TRIAL_SECTOR:#08x} of U38 is not erased (CRC-32 {crc:#010x}), so something may live there. Nothing was written. Stop here."
            )),
            Self::Silent => Some(
                "The start of U38 reads as all ones or all zeros, where the FPGA image lies: the flash sleeps, or holds no image. Nothing was written. Unplug the analyser, plug it in, and look again."
                    .to_string(),
            ),
        }
    }
}

impl<L: Link> Bootloader<L> {
    /// Looks at the trial sector and at the start of U38. It only reads.
    pub fn trial_look(&mut self) -> Result<TrialLook, BootError> {
        let start = self.check(Memory::Fpga, 0, wire::SECTOR_BYTES)?;
        if start == erased_crc() || start == wire::crc32(&[0; SECTOR]) {
            return Ok(TrialLook::Silent);
        }
        let sector = self.check(Memory::Fpga, TRIAL_SECTOR, wire::SECTOR_BYTES)?;
        Ok(if sector == erased_crc() { TrialLook::Ready } else { TrialLook::NotErased(sector) })
    }

    /// The first write of U38: erases, programs and compares [`TRIAL_SECTOR`], then erases it
    /// again and looks that it is erased. It refuses a sector that is not erased, and touches
    /// no other. At the first thing that is not as expected it stops and leaves the sector.
    pub fn trial_sector(&mut self, progress: &mut dyn FnMut(Progress)) -> Result<(), BootError> {
        if let Some(why) = self.trial_look()?.refusal() {
            return Err(BootError::Stopped(why));
        }
        let image = Image::fpga(&trial_pattern())?;
        self.write(Memory::Fpga, TRIAL_SECTOR, &image, progress)?;
        progress(Progress::Check);
        let got = self.check(Memory::Fpga, TRIAL_SECTOR, image.length())?;
        if got != image.crc() {
            let read = if got == erased_crc() {
                "still reads as erased: the flash took no write, as one that sleeps does".to_string()
            } else {
                format!("reads back with CRC-32 {got:#010x}, not {:#010x}", image.crc())
            };
            return Err(BootError::Stopped(format!(
                "The trial sector {read}. It was left as it is; nothing lives there. Stop here."
            )));
        }
        self.erase(Memory::Fpga, TRIAL_SECTOR)?;
        let got = self.check(Memory::Fpga, TRIAL_SECTOR, wire::SECTOR_BYTES)?;
        if got != erased_crc() {
            return Err(BootError::Stopped(format!(
                "The trial sector was written and read back right, but after the second erase it does not read as erased (CRC-32 {got:#010x}). Stop here."
            )));
        }
        Ok(())
    }

    /// Writes all of `pair`'s FPGA image into U38 even though U38 holds it, in the order of an
    /// update ([`Bootloader::update`]); the application is written only if it differs.
    /// [`rewrite_refusal`] says when it does not.
    pub fn rewrite_u38(&mut self, pair: &Pair, progress: &mut dyn FnMut(Stage)) -> Result<(), BootError> {
        let held = self.compare(pair)?;
        if let Some(why) = rewrite_refusal(&held) {
            return Err(BootError::Stopped(why.to_string()));
        }
        self.update(pair, &Held { fpga: false, ..held }, progress)
    }
}

/// Why the forced write of U38 does not start: it writes an image over itself, or repeats a
/// write that stopped (the record then says "FPGA image not whole"). Another image on a whole
/// U38 is what a wrong file looks like, and it is not this step.
pub fn rewrite_refusal(held: &Held) -> Option<&'static str> {
    let stopped = held.record.as_ref().is_some_and(|record: &Record| !record.fpga_whole());
    (!held.fpga && !stopped).then_some(
        "U38 does not hold the FPGA image of this file, and no record says that a write of it stopped. This step writes an image over itself only. Nothing was written. Is it the file for this model (16 or 32 channels)?",
    )
}

/// What `describe` says of the factory word, and of what follows from it.
pub fn model_report(word: [u8; 4]) -> String {
    let byte = wire::model_byte(word);
    let at = if byte == word[1] { 1 } else { 0 };
    let [a, b, c, d] = word;
    let start = format!(
        "Factory word at {:#07x}: {a:02x} {b:02x} {c:02x} {d:02x}. Model byte, from byte {at} of it: {byte:#04x}",
        wire::MODEL_WORD_AT
    );
    match model_name(byte) {
        Some((name, _)) => format!("{start}, {name}."),
        None => format!(
            "{start}, which is no model Logica knows: the app writes no firmware to this analyser. Stop, and note the four bytes. This tool's install writes the MCU application without asking for the model (first-flash-write.md, \"If the model is not known\")."
        ),
    }
}

/// What came of telling a firmware of ours to hang.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hang {
    /// It answers no more.
    Hung,
    /// It still answers: it was not built with `bench-hang`.
    NotInThisBuild,
}

const HANG_WAIT: Duration = Duration::from_secs(2);

/// Tells a bench build of our firmware to hang, and looks whether it did. It writes no flash.
/// Nothing but our firmware is sent the command.
pub fn hang(link: &mut impl Link) -> Result<Hang, BootError> {
    link.send(wire::version().as_bytes())?;
    let version = link.receive(HANG_WAIT)?.and_then(|raw| wire::parse_version(&raw).ok());
    if version.is_none_or(|version| version.kind != ours_wire::FIRMWARE_KIND) {
        return Err(BootError::Stopped(
            "What answers is not our firmware, so nothing was sent to it.".to_string(),
        ));
    }
    link.send(crate::bench_wire::HANG)?;
    // a hung firmware may no longer even take the question
    let answers =
        link.send(wire::version().as_bytes()).is_ok() && matches!(link.receive(HANG_WAIT), Ok(Some(_)));
    Ok(if answers { Hang::NotInThisBuild } else { Hang::Hung })
}
