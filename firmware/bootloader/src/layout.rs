//! Where things are in the CH569's code flash on this board, as the vendor's application and
//! the open firmware project use it (`firmware/bootloader-research.md`, "The flash layout in use
//! today").

/// One erase block of the code flash.
pub const SECTOR_BYTES: u32 = 0x1000;
/// The bootloader has the first sector.
pub const BOOTLOADER_BYTES: u32 = SECTOR_BYTES;
/// The application is linked here and entered here.
pub const APPLICATION_START: u32 = 0x1000;
/// The first address the application may not reach.
pub const APPLICATION_END: u32 = 0x65000;
/// The settings block the vendor's application keeps. It is `0x68` bytes long.
pub const SETTINGS_ADDRESS: u32 = 0x66000;
/// The settings block in words.
pub const SETTINGS_WORDS: usize = 0x68 / 4;
/// Byte 4 of the settings block: 1 means "stay in the bootloader at the next start".
pub const BOOT_SELECTION_WORD: usize = 1;
/// The value of the boot selection byte that keeps the bootloader.
pub const STAY_IN_BOOTLOADER: u8 = 1;
/// The factory block (the model bytes). The bootloader never writes it.
pub const FACTORY_ADDRESS: u32 = 0x6F000;

/// Whether the update commands may erase or program `bytes` bytes from `address`: only inside
/// the application's range or the settings sector, so never the bootloader's own sector, the
/// factory block or anything above the code flash.
pub fn writable(address: u32, bytes: u32) -> bool {
    let Some(end) = address.checked_add(bytes) else {
        return false;
    };
    let within = |from: u32, to: u32| address >= from && end <= to;
    within(APPLICATION_START, APPLICATION_END) || within(SETTINGS_ADDRESS, SETTINGS_ADDRESS + SECTOR_BYTES)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_application_and_the_settings_sector_are_writable() {
        assert!(writable(APPLICATION_START, 4));
        assert!(writable(APPLICATION_END - 4, 4));
        assert!(writable(SETTINGS_ADDRESS, SECTOR_BYTES));

        assert!(!writable(0, 4), "the bootloader's own sector");
        assert!(!writable(APPLICATION_START - 4, 8), "a write that starts in the bootloader");
        assert!(!writable(APPLICATION_END - 4, 8), "a write that runs past the application");
        assert!(!writable(APPLICATION_END, 4), "the sector between application and settings");
        assert!(!writable(SETTINGS_ADDRESS + SECTOR_BYTES, 4));
        assert!(!writable(FACTORY_ADDRESS, 4), "the factory block");
        assert!(!writable(0x70000, 4), "above the code flash");
        assert!(!writable(u32::MAX - 1, 4), "an address that wraps");
    }
}
