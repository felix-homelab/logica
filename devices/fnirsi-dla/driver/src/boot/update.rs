//! Both images of a firmware, the MCU application and the FPGA image, in one safe order.
//!
//! The two only work as a pair, and the bootloader starts an application when it matches the
//! record in force and that record says "FPGA image whole". So:
//!
//! 1. If U38 differs, the **present** application is committed without "whole". From here on the
//!    bootloader waits.
//! 2. U38 is written and its CRC-32 compared.
//! 3. The application is written and its CRC-32 compared.
//! 4. **One** commit: the new application, "whole", the flags of its kind.
//!
//! A cut-off or failed write, or a computer that stops, leaves the old pair starting (before 1 is
//! in the flash), the new pair starting (once 4 is), or the bootloader waiting. No new
//! application starts with an old FPGA image or the reverse, and running the update again is the
//! way on from every state.
//!
//! **A flash that sleeps** reads as all ones and takes no write; a load of a design over USB
//! leaves U38 like that. When U38 reads empty although the record in force vouches for an image
//! in it, the update is refused before step 1, so the old pair still starts ([`Held::refusal`]).
//! When nothing vouches for U38 it may really be empty: the bootloader waits already, so the
//! update tries, and stops at the first command U38 does not do.

use super::{BootError, Bootloader, Image, Kind, Link, Memory, Progress, wire};
use crate::boot_wire::{Record, Refusal, Wait};

/// Version 0.1.0 of the bootloader, by its length and CRC-32: it cannot write U38 (#240), and it
/// reports the same protocol version as the ones that can.
const CANNOT_WRITE_U38: (u32, u32) = (4072, 0x7095_48A2);

/// Both images of a firmware.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pair {
    pub application: Image,
    pub fpga: Image,
    pub kind: Kind,
}

impl Pair {
    /// The record that says that this pair is installed.
    fn record(&self) -> Record {
        self.kind.record(&self.application, true)
    }
}

/// What the analyser holds of a [`Pair`]; from [`Bootloader::compare`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Held {
    /// The code flash holds the application.
    pub application: bool,
    /// U38 holds the FPGA image.
    pub fpga: bool,
    /// U38 reads as all ones or all zeros where the FPGA image goes: it is empty, or it sleeps.
    pub fpga_empty: bool,
    /// The bootloader is version 0.1.0, which cannot write U38.
    pub old_bootloader: bool,
    /// The record in force.
    pub record: Option<Record>,
    /// The code flash holds the application that record describes.
    pub recorded: bool,
    /// Why the bootloader waits.
    pub waiting: Wait,
}

impl Held {
    /// Whether nothing is left to write: both images, and the record that says so.
    pub fn all_of(&self, pair: &Pair) -> bool {
        self.application && self.fpga && self.record == Some(pair.record())
    }

    /// Why nothing may be written now, if so: the bootloader cannot write U38, or U38 seems to
    /// sleep.
    pub fn refusal(&self) -> Option<&'static str> {
        if self.old_bootloader && !self.fpga {
            return Some(
                "The analyser's bootloader is version 0.1.0, which cannot write the flash with the FPGA image (U38). No image was written. Install version 0.1.1 or later of Logica's bootloader first, then run the update again.",
            );
        }
        let vouched = self.recorded && self.record.as_ref().is_some_and(Record::fpga_whole);
        (self.fpga_empty && vouched).then_some(
            "The flash with the FPGA image (U38) reads as empty, but the bootloader's record says that it holds a whole image. A flash that sleeps reads like that, and takes no write. No image was written. Unplug the analyser, plug it in again, and run the update again.",
        )
    }
}

/// Which part of an update is being done, for a progress display.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    /// The record in force loses "FPGA image whole".
    Mark,
    Fpga(Progress),
    Application(Progress),
    /// The one commit at the end.
    Commit,
}

impl<L: Link> Bootloader<L> {
    /// Compares both images with what the analyser holds. It only reads.
    pub fn compare(&mut self, pair: &Pair) -> Result<Held, BootError> {
        let description = self.describe()?;
        let application = self.verify(Memory::Code, wire::APPLICATION_START, &pair.application)?;
        let fpga = self.verify(Memory::Fpga, 0, &pair.fpga)?;
        let all = |byte: u8| wire::crc32(&vec![byte; pair.fpga.bytes().len()]);
        let recorded = match &description.record {
            Some(record) => self.holds_recorded(record)?,
            None => false,
        };
        let (length, crc) = CANNOT_WRITE_U38;
        let old_bootloader = self.check(Memory::Code, 0, length)? == crc;
        Ok(Held {
            application: application.matches(),
            fpga: fpga.matches(),
            fpga_empty: !fpga.matches() && [all(0xFF), all(0x00)].contains(&fpga.flash),
            old_bootloader,
            record: description.record,
            recorded,
            waiting: description.waiting,
        })
    }

    /// Makes sure that the bootloader waits while U38 is written: the application in force is
    /// committed again without "FPGA image whole". Where no record is in force, or the flash does
    /// not hold the application it describes, the bootloader waits already.
    fn mark_fpga_not_whole(
        &mut self,
        in_force: Option<Record>,
        progress: &mut dyn FnMut(Stage),
    ) -> Result<(), BootError> {
        let Some(record) = in_force.filter(Record::fpga_whole) else {
            return Ok(());
        };
        progress(Stage::Mark);
        let marked = Record { flags: record.flags & !wire::FPGA_WHOLE, ..record };
        match self.commit_record(&marked) {
            // a length that is not whole words cannot be sent, and no application matches it
            Err(BootError::Refused { refusal: Refusal::Mismatch, .. } | BootError::Unbuildable(_)) => Ok(()),
            other => other,
        }
    }

    /// Writes what `held` says is missing of `pair`, in the order this module describes, and
    /// commits it. Writes nothing when the analyser holds all of it, or when
    /// [`Held::refusal`] says why it cannot be written.
    pub fn update(
        &mut self,
        pair: &Pair,
        held: &Held,
        progress: &mut dyn FnMut(Stage),
    ) -> Result<(), BootError> {
        if held.all_of(pair) {
            return Ok(());
        }
        if let Some(why) = held.refusal() {
            return Err(BootError::Stopped(why.to_string()));
        }
        if !held.fpga {
            self.mark_fpga_not_whole(held.record, progress)?;
            self.write(Memory::Fpga, 0, &pair.fpga, &mut |step| progress(Stage::Fpga(step))).map_err(
                |error| match error {
                    BootError::Refused { .. } if held.fpga_empty => BootError::Stopped(format!(
                        "{error} The flash with the FPGA image (U38) read as empty before, as one that sleeps does. Unplug the analyser, plug it in again, and run the update again."
                    )),
                    error => error,
                },
            )?;
            progress(Stage::Fpga(Progress::Check));
            self.read_back(
                Memory::Fpga,
                0,
                &pair.fpga,
                "The FPGA image in U38",
                "The bootloader waits and starts nothing; the update can be run again.",
            )?;
        }
        if !held.application {
            self.write_application(&pair.application, &mut |step| progress(Stage::Application(step)))?;
        }
        progress(Stage::Commit);
        self.commit_record(&pair.record())
    }
}
