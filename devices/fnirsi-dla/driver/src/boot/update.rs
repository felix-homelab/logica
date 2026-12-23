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

use super::{BootError, Bootloader, Image, Kind, Link, Memory, Progress, wire};
use crate::boot_wire::{Record, Refusal, Wait};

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
    /// The record in force.
    pub record: Option<Record>,
    /// Why the bootloader waits.
    pub waiting: Wait,
}

impl Held {
    /// Whether nothing is left to write: both images, and the record that says so.
    pub fn all_of(&self, pair: &Pair) -> bool {
        self.application && self.fpga && self.record == Some(pair.record())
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
        Ok(Held {
            application: self.verify(Memory::Code, wire::APPLICATION_START, &pair.application)?.matches(),
            fpga: self.verify(Memory::Fpga, 0, &pair.fpga)?.matches(),
            record: description.record,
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
    /// commits it. Writes nothing when the analyser holds all of it.
    pub fn update(
        &mut self,
        pair: &Pair,
        held: &Held,
        progress: &mut dyn FnMut(Stage),
    ) -> Result<(), BootError> {
        if held.all_of(pair) {
            return Ok(());
        }
        if !held.fpga {
            self.mark_fpga_not_whole(held.record, progress)?;
            self.write(Memory::Fpga, 0, &pair.fpga, &mut |step| progress(Stage::Fpga(step)))?;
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
