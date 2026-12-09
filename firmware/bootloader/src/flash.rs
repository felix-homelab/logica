//! Flash operations with their checks: nothing is erased or programmed outside the part an
//! operation is for, everything programmed is read back and compared by its CRC-32, and a range
//! is summed as a CRC-32.

use core::ops::Range;

use crate::layout::{SECTOR_BYTES, inside, whole};
use crate::{FlashError, Hardware, Memory};

/// The flash is read in pieces of this size when a range is summed.
const PIECE: u32 = 64;

/// One step of the CRC-32 everyone uses (reflected, polynomial `0xEDB88320`), on the raw
/// register: start with `!0` and invert the result.
pub fn crc32_step(mut crc: u32, bytes: &[u8]) -> u32 {
    for &byte in bytes {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xEDB8_8320 & 0u32.wrapping_sub(crc & 1));
        }
    }
    crc
}

/// The CRC-32 of some bytes.
pub fn crc32_of(bytes: &[u8]) -> u32 {
    !crc32_step(!0, bytes)
}

/// The CRC-32 of `bytes` bytes of flash from `address`. Both are whole words.
pub fn crc32<H: Hardware>(
    hardware: &mut H,
    memory: Memory,
    mut address: u32,
    bytes: u32,
) -> Result<u32, FlashError> {
    if !(address | bytes).is_multiple_of(4) || !inside(&whole(memory), address, bytes) {
        return Err(FlashError);
    }
    let mut left = bytes;
    let mut crc = !0;
    let mut piece = [0u8; PIECE as usize];
    while left > 0 {
        let length = left.min(PIECE);
        let piece = usize::try_from(length).ok().and_then(|length| piece.get_mut(..length));
        let piece = piece.ok_or(FlashError)?;
        hardware.read(memory, address, piece)?;
        crc = crc32_step(crc, piece);
        left -= length;
        address += PIECE;
    }
    Ok(!crc)
}

/// Programs `data` at `address`, reads it back and compares the CRC-32 of what the flash holds
/// with that of `data`. Refused unless all of it lies in `part`.
pub fn write_checked<H: Hardware>(
    hardware: &mut H,
    memory: Memory,
    part: &Range<u32>,
    address: u32,
    data: &[u8],
) -> Result<(), FlashError> {
    let bytes = u32::try_from(data.len()).map_err(|_| FlashError)?;
    if !inside(part, address, bytes) {
        return Err(FlashError);
    }
    hardware.program(memory, address, data)?;
    if crc32(hardware, memory, address, bytes)? == crc32_of(data) { Ok(()) } else { Err(FlashError) }
}

/// Erases the sector that holds `address`. Refused unless that sector lies in `part`.
pub fn erase_checked<H: Hardware>(
    hardware: &mut H,
    memory: Memory,
    part: &Range<u32>,
    address: u32,
) -> Result<(), FlashError> {
    let sector = address & !(SECTOR_BYTES - 1);
    if !inside(part, sector, SECTOR_BYTES) {
        return Err(FlashError);
    }
    hardware.erase_sector(memory, sector)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::{APPLICATION, FLASH_END, FPGA_FLASH, RECORDS};
    use crate::sim::Sim;

    #[test]
    fn the_crc_is_the_usual_crc_32() {
        // The check value everyone quotes for this CRC.
        assert_eq!(crc32_of(b"123456789"), 0xCBF4_3926);
        assert_eq!(crc32_of(b""), 0);
    }

    #[test]
    fn a_range_of_flash_is_summed_in_whole_words() {
        let mut sim = Sim::new();
        let data: Vec<u8> = (0..1000u32).map(|i| i.to_le_bytes()[0] ^ 0x35).collect();
        sim.put(APPLICATION.start, &data);
        for length in [0usize, 4, 8, 60, 64, 68, 256, 1000] {
            let expected = crc32_of(&data[..length]);
            let length = u32::try_from(length).unwrap();
            assert_eq!(
                crc32(&mut sim, Memory::Code, APPLICATION.start, length),
                Ok(expected),
                "{length} bytes"
            );
        }
        assert_eq!(
            crc32(&mut sim, Memory::Code, APPLICATION.start + 2, 4),
            Err(FlashError),
            "not a word address"
        );
        assert_eq!(crc32(&mut sim, Memory::Code, APPLICATION.start, 6), Err(FlashError), "not whole words");
        assert_eq!(crc32(&mut sim, Memory::Code, FLASH_END - 4, 8), Err(FlashError), "past the flash");
        // The last bytes of the flash can be summed: nothing is read past its end.
        assert!(crc32(&mut sim, Memory::Code, FLASH_END - 256, 256).is_ok());
        assert!(crc32(&mut sim, Memory::Code, FLASH_END - 4, 4).is_ok());
        sim.fail_reads = true;
        assert_eq!(crc32(&mut sim, Memory::Code, APPLICATION.start, 4), Err(FlashError));
    }

    #[test]
    fn writes_and_erases_stay_in_their_part() {
        let mut sim = Sim::new();
        assert_eq!(write_checked(&mut sim, Memory::Code, &APPLICATION, APPLICATION.start, &[1; 8]), Ok(()));
        assert_eq!(
            write_checked(&mut sim, Memory::Code, &APPLICATION, APPLICATION.end - 4, &[1; 8]),
            Err(FlashError)
        );
        assert_eq!(
            write_checked(&mut sim, Memory::Code, &APPLICATION, RECORDS.start, &[1; 4]),
            Err(FlashError)
        );
        assert_eq!(write_checked(&mut sim, Memory::Code, &APPLICATION, 0, &[1; 4]), Err(FlashError));
        assert_eq!(erase_checked(&mut sim, Memory::Code, &APPLICATION, APPLICATION.end - 1), Ok(()));
        assert_eq!(erase_checked(&mut sim, Memory::Code, &APPLICATION, APPLICATION.end), Err(FlashError));
        assert_eq!(erase_checked(&mut sim, Memory::Code, &APPLICATION, 0xFFF), Err(FlashError));
        assert_eq!(sim.writes(), [(APPLICATION.start, 8)]);
        assert_eq!(sim.erased(), [APPLICATION.end - SECTOR_BYTES]);
    }

    #[test]
    fn the_fpga_flash_is_a_memory_of_its_own() {
        let mut sim = Sim::new();
        let data = [0x5A; 256];
        assert_eq!(write_checked(&mut sim, Memory::Fpga, &FPGA_FLASH, 0x20_0000, &data), Ok(()));
        assert_eq!(crc32(&mut sim, Memory::Fpga, 0x20_0000, 256), Ok(crc32_of(&data)));
        assert_eq!(crc32(&mut sim, Memory::Code, 0x2_0000, 256), Ok(crc32_of(&[0xFF; 256])));
        assert!(
            sim.log.iter().all(|op| matches!(op, crate::sim::Op::Read(..))),
            "the code flash was not written"
        );
        assert_eq!(erase_checked(&mut sim, Memory::Fpga, &FPGA_FLASH, 0x20_0010), Ok(()));
        assert_eq!(crc32(&mut sim, Memory::Fpga, 0x20_0000, 256), Ok(crc32_of(&[0xFF; 256])));
        // Its end is its own too.
        assert!(crc32(&mut sim, Memory::Fpga, FPGA_FLASH.end - 4, 4).is_ok());
        assert_eq!(crc32(&mut sim, Memory::Fpga, FPGA_FLASH.end - 4, 8), Err(FlashError));
        assert_eq!(
            write_checked(&mut sim, Memory::Fpga, &FPGA_FLASH, FPGA_FLASH.end, &[0; 4]),
            Err(FlashError)
        );
        assert_eq!(erase_checked(&mut sim, Memory::Fpga, &FPGA_FLASH, FPGA_FLASH.end), Err(FlashError));
    }

    #[test]
    fn what_reads_back_differently_is_an_error() {
        let mut sim = Sim::new();
        sim.stuck_bit = Some(APPLICATION.start + 4);
        assert_eq!(
            write_checked(&mut sim, Memory::Code, &APPLICATION, APPLICATION.start, &[0xFF; 8]),
            Err(FlashError)
        );
        // Programming over what is already there does not give what was asked for either.
        sim.stuck_bit = None;
        assert_eq!(
            write_checked(&mut sim, Memory::Code, &APPLICATION, APPLICATION.start + 0x100, &[0x0F; 4]),
            Ok(())
        );
        assert_eq!(
            write_checked(&mut sim, Memory::Code, &APPLICATION, APPLICATION.start + 0x100, &[0xF0; 4]),
            Err(FlashError)
        );
    }
}
