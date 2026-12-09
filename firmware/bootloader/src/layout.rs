//! Where things are in the CH569's code flash on this board (`DESIGN.md`, "Flash layout"), and
//! which part each operation may write.

use core::ops::Range;

use crate::Memory;

/// One erase block of the code flash.
pub const SECTOR_BYTES: u32 = 0x1000;
/// One program page of the code flash.
pub const PAGE_BYTES: u32 = 0x100;
/// The first address above the code flash.
pub const FLASH_END: u32 = 0x70000;
/// The bootloader has the first sector.
pub const BOOTLOADER: Range<u32> = 0..0x1000;
/// The application. It is linked at the start of this range and entered there.
pub const APPLICATION: Range<u32> = 0x1000..0x64000;
/// The commit records: which application is installed.
pub const RECORDS: Range<u32> = 0x64000..0x65000;
/// The sector with the settings block the vendor's application keeps.
pub const SETTINGS: Range<u32> = 0x66000..0x67000;
/// The length of the settings block.
pub const SETTINGS_BYTES: usize = 0x68;
/// Byte 4 of the settings block: 1 means "stay in the bootloader at the next start".
pub const BOOT_SELECTION_BYTE: usize = 4;
/// The value of the boot selection byte that keeps the bootloader.
pub const STAY_IN_BOOTLOADER: u8 = 1;
/// The factory block (the model bytes). The bootloader never writes it.
pub const FACTORY: Range<u32> = 0x6F000..0x70000;

/// Where a new bootloader is put before it replaces the running one: the last sector of the
/// application's part, which an application shorter than that never reaches.
pub const STAGED_BOOTLOADER: Range<u32> = 0x6_3000..0x6_4000;

/// U38, the flash with the FPGA image: 16 MiB, all of it the bootloader's to write.
pub const FPGA_FLASH: Range<u32> = 0..0x100_0000;

/// All of a memory.
pub fn whole(memory: Memory) -> Range<u32> {
    match memory {
        Memory::Code => 0..FLASH_END,
        Memory::Fpga => FPGA_FLASH,
    }
}

/// Whether `bytes` bytes from `address` lie inside `range`.
pub fn inside(range: &Range<u32>, address: u32, bytes: u32) -> bool {
    match address.checked_add(bytes) {
        Some(end) => address >= range.start && end <= range.end,
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inside_means_wholly_inside() {
        assert!(inside(&APPLICATION, APPLICATION.start, 4));
        assert!(inside(&APPLICATION, APPLICATION.end - 4, 4));
        assert!(inside(&SETTINGS, SETTINGS.start, SECTOR_BYTES));

        assert!(!inside(&APPLICATION, 0, 4), "the bootloader's own sector");
        assert!(!inside(&APPLICATION, APPLICATION.start - 4, 8), "starts in the bootloader");
        assert!(!inside(&APPLICATION, APPLICATION.end - 4, 8), "runs into the records");
        assert!(!inside(&APPLICATION, RECORDS.start, 4));
        assert!(!inside(&APPLICATION, FACTORY.start, 4));
        assert!(!inside(&APPLICATION, u32::MAX - 1, 4), "an address that wraps");
        assert!(!inside(&(0..FLASH_END), FLASH_END - 4, 8), "past the end of the flash");
    }

    #[test]
    fn the_parts_do_not_overlap_and_lie_in_the_flash() {
        let parts = [BOOTLOADER, APPLICATION, RECORDS, SETTINGS, FACTORY];
        for pair in parts.windows(2) {
            assert!(pair[0].end <= pair[1].start);
        }
        for part in &parts {
            assert_eq!(part.start % SECTOR_BYTES, 0);
            assert_eq!(part.end % SECTOR_BYTES, 0);
            assert!(part.end <= FLASH_END);
        }
    }
}
