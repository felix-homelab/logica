//! The commit records: which application is installed (`DESIGN.md`, "The commit records").
//!
//! The records' sector is a log of 16-byte records. A record is appended to the first erased
//! slot, and the last record whose own CRC is right is the one in force. A record that was cut
//! off while it was written has a wrong CRC and is skipped.

use crate::flash::{crc32_of, erase_checked, write_checked};
use crate::layout::RECORDS;
use crate::{FlashError, Hardware, Memory};

/// FNIRSI's application, which has no header of its own.
pub const KIND_VENDOR: u8 = 1;
/// An application of ours.
pub const KIND_OURS: u8 = 2;
/// Flag: the FPGA image in U38 is whole.
pub const FPGA_WHOLE: u8 = 0x01;
/// Flag: start the watchdog before the application.
pub const WATCHDOG: u8 = 0x02;

const RECORD_BYTES: u32 = 16;
type Slot = [u8; RECORD_BYTES as usize];

/// What a commit record says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Record {
    /// Length of the application in bytes.
    pub length: u32,
    /// CRC-32 of the application.
    pub crc: u32,
    pub kind: u8,
    pub flags: u8,
}

impl Record {
    fn bytes(&self) -> Slot {
        let mut slot = [0; RECORD_BYTES as usize];
        let (head, check) = slot.split_at_mut(12);
        let (numbers, about) = head.split_at_mut(8);
        let (length, crc) = numbers.split_at_mut(4);
        length.copy_from_slice(&self.length.to_le_bytes());
        crc.copy_from_slice(&self.crc.to_le_bytes());
        about.copy_from_slice(&[self.kind, self.flags, 0, 0]);
        check.copy_from_slice(&crc32_of(head).to_le_bytes());
        slot
    }

    fn read(slot: &Slot) -> Option<Self> {
        let (head, check) = slot.split_at(12);
        let [l0, l1, l2, l3, c0, c1, c2, c3, kind, flags, _, _] = *head.first_chunk::<12>()?;
        (crc32_of(head).to_le_bytes() == *check).then_some(Self {
            length: u32::from_le_bytes([l0, l1, l2, l3]),
            crc: u32::from_le_bytes([c0, c1, c2, c3]),
            kind,
            flags,
        })
    }
}

/// The records' sector, read once.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Log {
    /// The record in force, if there is one.
    pub in_force: Option<Record>,
    /// Where the next record goes; `None` when the sector is full.
    free: Option<u32>,
}

/// Reads the records' sector.
pub fn scan<H: Hardware>(hardware: &mut H) -> Result<Log, FlashError> {
    let mut log = Log { in_force: None, free: None };
    let mut slot = [0; RECORD_BYTES as usize];
    let mut address = RECORDS.start;
    while address < RECORDS.end {
        hardware.read(Memory::Code, address, &mut slot)?;
        if slot.iter().all(|&byte| byte == 0xFF) {
            log.free = Some(address);
            break;
        }
        if let Some(record) = Record::read(&slot) {
            log.in_force = Some(record);
        }
        address += RECORD_BYTES;
    }
    Ok(log)
}

/// Makes `record` the one in force. A full sector is erased first; if the power goes between
/// that and the write, no record is in force and the bootloader waits for the host to commit
/// again.
pub fn append<H: Hardware>(hardware: &mut H, record: &Record) -> Result<(), FlashError> {
    let address = match scan(hardware)?.free {
        Some(address) => address,
        None => {
            erase_checked(hardware, Memory::Code, &RECORDS, RECORDS.start)?;
            RECORDS.start
        }
    };
    write_checked(hardware, Memory::Code, &RECORDS, address, &record.bytes())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::SECTOR_BYTES;
    use crate::sim::Sim;

    fn record(n: u32) -> Record {
        Record { length: 0x100 + n, crc: 0xC0FF_EE00 ^ n, kind: KIND_OURS, flags: FPGA_WHOLE }
    }

    #[test]
    fn an_empty_sector_has_no_record() {
        let mut sim = Sim::new();
        assert_eq!(scan(&mut sim).unwrap().in_force, None);
        sim.fail_reads = true;
        assert_eq!(scan(&mut sim), Err(FlashError));
    }

    #[test]
    fn the_last_record_is_in_force() {
        let mut sim = Sim::new();
        for n in 0..5 {
            append(&mut sim, &record(n)).unwrap();
            assert_eq!(scan(&mut sim).unwrap().in_force, Some(record(n)));
        }
        assert!(sim.erased().is_empty(), "records are appended, the sector is not erased");
        assert_eq!(sim.writes().len(), 5);
        assert_eq!(sim.writes()[4], (RECORDS.start + 4 * RECORD_BYTES, RECORD_BYTES));
    }

    #[test]
    fn a_record_that_was_cut_off_is_skipped() {
        let mut sim = Sim::new();
        append(&mut sim, &record(1)).unwrap();
        // Half a record: its first two words, as a power cut leaves it.
        sim.put(RECORDS.start + RECORD_BYTES, &[0x11; 8]);
        assert_eq!(scan(&mut sim).unwrap().in_force, Some(record(1)));
        // The next record goes behind the broken one and counts.
        append(&mut sim, &record(2)).unwrap();
        assert_eq!(sim.writes()[1], (RECORDS.start + 2 * RECORD_BYTES, RECORD_BYTES));
        assert_eq!(scan(&mut sim).unwrap().in_force, Some(record(2)));
    }

    #[test]
    fn any_damaged_bit_makes_a_record_invalid() {
        let good = record(7).bytes();
        assert_eq!(Record::read(&good), Some(record(7)));
        for byte in 0..good.len() {
            for bit in 0..8 {
                let mut damaged = good;
                damaged[byte] ^= 1 << bit;
                assert_eq!(Record::read(&damaged), None, "byte {byte} bit {bit}");
            }
        }
        assert_eq!(Record::read(&[0; 16]), None, "a slot of zeros");
    }

    #[test]
    fn a_full_sector_is_erased_and_started_again() {
        let mut sim = Sim::new();
        let slots = SECTOR_BYTES / RECORD_BYTES;
        for n in 0..slots {
            append(&mut sim, &record(n)).unwrap();
        }
        assert!(sim.erased().is_empty());
        assert_eq!(scan(&mut sim).unwrap(), Log { in_force: Some(record(slots - 1)), free: None });

        append(&mut sim, &record(1000)).unwrap();
        assert_eq!(sim.erased(), [RECORDS.start]);
        assert_eq!(scan(&mut sim).unwrap().in_force, Some(record(1000)));
        assert_eq!(sim.writes().last(), Some(&(RECORDS.start, RECORD_BYTES)));
    }

    #[test]
    fn a_record_that_cannot_be_written_is_an_error() {
        let mut sim = Sim::new();
        sim.fail_writes = true;
        assert_eq!(append(&mut sim, &record(1)), Err(FlashError));
        sim.fail_writes = false;
        sim.stuck_bit = Some(RECORDS.start + 4);
        assert_eq!(append(&mut sim, &Record { crc: !0, ..record(1) }), Err(FlashError));
    }
}
