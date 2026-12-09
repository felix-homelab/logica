//! The start decision (`DESIGN.md`, "The start decision"): the application is started only when
//! nothing asked for the bootloader and the flash holds exactly the application that was
//! committed.

use crate::flash::crc32;
use crate::layout::{APPLICATION, BOOT_SELECTION_BYTE, SETTINGS, STAY_IN_BOOTLOADER, inside};
use crate::record::{FPGA_WHOLE, Record, WATCHDOG, scan};
use crate::{FlashError, Hardware, Memory, ResetCause};

/// The value our own firmware puts into the reset-surviving byte to ask for the bootloader. The
/// vendor's application keeps the model there (`0xFA`, `0xFC`), which this must not be.
pub const STAY_MARK: u8 = 0xB7;

/// Why the bootloader did not start the application. The numbers go out in the `0xC0` reply.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Wait {
    /// The application was running and did not feed the watchdog.
    Watchdog = 1,
    /// Our firmware asked, through the reset-surviving byte.
    StayMark = 2,
    /// The boot selection byte of the settings block asks for the bootloader.
    BootSelection = 3,
    /// No application has been committed, or the records cannot be read.
    NoRecord = 4,
    /// The flash does not hold the application that was committed.
    Damaged = 5,
    /// The record says the FPGA image is not whole.
    FpgaNotWhole = 6,
}

/// What to do after a reset.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Start {
    /// Jump to the application, with the watchdog started first if it asks for that.
    Application { watchdog: bool },
    /// Stay and answer the host.
    Wait(Wait),
}

/// The boot selection byte of the settings block. A block that cannot be read counts as "stay".
pub fn boot_selection<H: Hardware>(hardware: &mut H) -> u8 {
    let mut block = [0u8; 8];
    match hardware.read(Memory::Code, SETTINGS.start, &mut block) {
        Ok(()) => block[BOOT_SELECTION_BYTE],
        Err(FlashError) => STAY_IN_BOOTLOADER,
    }
}

/// Whether the flash holds the application `record` describes.
pub fn matches<H: Hardware>(hardware: &mut H, record: &Record) -> bool {
    record.length != 0
        && inside(&APPLICATION, APPLICATION.start, record.length)
        && crc32(hardware, Memory::Code, APPLICATION.start, record.length) == Ok(record.crc)
}

/// Decides what to do after a reset. The first reason to wait wins.
pub fn decide<H: Hardware>(hardware: &mut H) -> Start {
    if hardware.reset_cause() == ResetCause::Watchdog {
        return Start::Wait(Wait::Watchdog);
    }
    if hardware.reset_keep() == STAY_MARK {
        hardware.set_reset_keep(0);
        return Start::Wait(Wait::StayMark);
    }
    if boot_selection(hardware) == STAY_IN_BOOTLOADER {
        return Start::Wait(Wait::BootSelection);
    }
    let Ok(Some(record)) = scan(hardware).map(|log| log.in_force) else {
        return Start::Wait(Wait::NoRecord);
    };
    if !matches(hardware, &record) {
        return Start::Wait(Wait::Damaged);
    }
    if record.flags & FPGA_WHOLE == 0 {
        return Start::Wait(Wait::FpgaNotWhole);
    }
    Start::Application { watchdog: record.flags & WATCHDOG != 0 }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::flash::crc32_of;
    use crate::record::{KIND_VENDOR, append};
    use crate::sim::{Op, Sim};

    /// A flash with an application and its record, as an installed analyser has it.
    fn installed(flags: u8) -> (Sim, Vec<u8>) {
        let mut sim = Sim::new();
        let image: Vec<u8> = (0..0x1234u32).map(|i| (i * 13).to_le_bytes()[0]).collect();
        sim.put(APPLICATION.start, &image);
        sim.put(SETTINGS.start + 4, &[0]);
        let record = Record {
            length: u32::try_from(image.len()).unwrap(),
            crc: crc32_of(&image),
            kind: KIND_VENDOR,
            flags,
        };
        append(&mut sim, &record).unwrap();
        sim.log.clear();
        (sim, image)
    }

    #[test]
    fn a_committed_application_is_started() {
        let (mut sim, _) = installed(FPGA_WHOLE);
        assert_eq!(decide(&mut sim), Start::Application { watchdog: false });
        sim.cause = ResetCause::Software;
        assert_eq!(decide(&mut sim), Start::Application { watchdog: false });
        assert!(sim.log.iter().all(|op| matches!(op, Op::Read(..))), "deciding writes nothing");

        let (mut sim, _) = installed(FPGA_WHOLE | WATCHDOG);
        assert_eq!(decide(&mut sim), Start::Application { watchdog: true });
    }

    #[test]
    fn every_reason_to_wait() {
        let (mut sim, _) = installed(FPGA_WHOLE);
        sim.cause = ResetCause::Watchdog;
        assert_eq!(decide(&mut sim), Start::Wait(Wait::Watchdog));

        let (mut sim, _) = installed(FPGA_WHOLE);
        sim.keep = STAY_MARK;
        assert_eq!(decide(&mut sim), Start::Wait(Wait::StayMark));
        assert_eq!(sim.keep, 0, "the mark is used up");
        assert_eq!(decide(&mut sim), Start::Application { watchdog: false });

        let (mut sim, _) = installed(FPGA_WHOLE);
        sim.put(SETTINGS.start + 4, &[STAY_IN_BOOTLOADER]);
        assert_eq!(decide(&mut sim), Start::Wait(Wait::BootSelection));

        let mut sim = Sim::new();
        sim.put(SETTINGS.start + 4, &[0]);
        sim.put(APPLICATION.start, &[0x6F, 0, 0x40, 0]);
        assert_eq!(decide(&mut sim), Start::Wait(Wait::NoRecord), "an application nobody committed");

        let (mut sim, _) = installed(0);
        assert_eq!(decide(&mut sim), Start::Wait(Wait::FpgaNotWhole));

        let (mut sim, _) = installed(FPGA_WHOLE);
        sim.fail_reads = true;
        assert_eq!(decide(&mut sim), Start::Wait(Wait::BootSelection), "a flash that cannot be read");
    }

    #[test]
    fn the_model_bytes_of_the_vendor_application_are_not_the_stay_mark() {
        for model in [0xFA, 0xFC] {
            let (mut sim, _) = installed(FPGA_WHOLE);
            sim.keep = model;
            assert_eq!(decide(&mut sim), Start::Application { watchdog: false });
            assert_eq!(sim.keep, model, "and they are left alone");
        }
    }

    #[test]
    fn one_changed_bit_anywhere_in_the_application_is_noticed() {
        let (sim, image) = installed(FPGA_WHOLE);
        for at in [0, 1, 0xFF, 0x100, 0x1000, image.len() - 1] {
            let mut sim = sim.clone();
            let address = APPLICATION.start + u32::try_from(at).unwrap();
            sim.put(address, &[image[at] ^ 0x10]);
            assert_eq!(decide(&mut sim), Start::Wait(Wait::Damaged), "byte {at:#x}");
        }
        // A byte behind the application is not part of it.
        let mut sim = sim.clone();
        sim.put(APPLICATION.start + u32::try_from(image.len()).unwrap(), &[0]);
        assert_eq!(decide(&mut sim), Start::Application { watchdog: false });
    }

    #[test]
    fn a_record_with_a_length_that_cannot_be_is_not_followed() {
        for length in [0, 6, APPLICATION.end - APPLICATION.start + 4, u32::MAX] {
            let mut sim = Sim::new();
            sim.put(SETTINGS.start + 4, &[0]);
            let record = Record { length, crc: 0, kind: KIND_VENDOR, flags: FPGA_WHOLE };
            append(&mut sim, &record).unwrap();
            assert_eq!(decide(&mut sim), Start::Wait(Wait::Damaged), "{length:#x}");
        }
    }
}
