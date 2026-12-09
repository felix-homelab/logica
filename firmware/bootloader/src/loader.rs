//! When the application is started, and the commands the bootloader answers.
//!
//! The commands are the ones the board's bootloaders already answer
//! (`firmware/bootloader-research.md`): a command starts with `0x0A` and a command byte, and
//! the reply is 64 bytes that start with `0x0A`, the command byte and 1 (done) or 0 (refused).
//!
//! | Command | Meaning |
//! |---|---|
//! | `0x81` | which bootloader this is, and whether it stays at the next start |
//! | `0x82` | an application image follows; its length is the 32-bit value at byte 2 |
//! | `0x83` | the next piece of the image: a 16-bit length at byte 2, the data from byte 4 |
//! | `0x89` | store the boot selection (byte 2: 1 stays in the bootloader, 0 starts the application) |
//! | `0x90` | restart (no reply) |
//!
//! Every piece is read back after it is written, and the first word of the image is written
//! last: an image that stops half way leaves an erased first word, which
//! [`should_start_application`] takes as "there is no application".

use crate::layout::{
    APPLICATION_END, APPLICATION_START, BOOT_SELECTION_WORD, SECTOR_BYTES, SETTINGS_ADDRESS, SETTINGS_WORDS,
    STAY_IN_BOOTLOADER, writable,
};
use crate::{FlashError, Hardware, ResetCause};

/// Every reply is this long.
pub const REPLY_BYTES: usize = 64;
/// The most image data one `0x83` command carries (a 512-byte packet less its 4-byte header).
pub const MAX_CHUNK_BYTES: usize = 508;

const CHUNK_WORDS: usize = MAX_CHUNK_BYTES / 4;
const MARK: u8 = 0x0A;
const VERSION: u8 = 0x81;
const IMAGE_START: u8 = 0x82;
const IMAGE_CHUNK: u8 = 0x83;
const BOOT_SELECT: u8 = 0x89;
const RESET: u8 = 0x90;
const ERASED: u32 = 0xFFFF_FFFF;
const SMALLEST_IMAGE_BYTES: u32 = 8;
/// Byte 9 of the version reply. FNIRSI's bootloader answers 0 there and the open project's 1.
pub const BOOTLOADER_KIND: u8 = 2;

/// The boot selection byte of the settings block. A block that cannot be read counts as "stay".
pub fn boot_selection<H: Hardware>(hardware: &mut H) -> u8 {
    let mut block = [0u32; BOOT_SELECTION_WORD + 1];
    match hardware.flash_read(SETTINGS_ADDRESS, &mut block) {
        Ok(()) => block[BOOT_SELECTION_WORD].to_le_bytes()[0],
        Err(FlashError) => STAY_IN_BOOTLOADER,
    }
}

/// Whether the first word of the application is there. It is written last, so it stands for the
/// whole image.
pub fn application_present<H: Hardware>(hardware: &mut H) -> bool {
    let mut first = [ERASED];
    hardware.flash_read(APPLICATION_START, &mut first).is_ok() && first[0] != ERASED
}

/// The start decision: the application runs unless it hung last time (the reset came from the
/// watchdog), someone asked for the bootloader, or there is no application.
pub fn should_start_application<H: Hardware>(hardware: &mut H) -> bool {
    hardware.reset_cause() != ResetCause::Watchdog
        && boot_selection(hardware) != STAY_IN_BOOTLOADER
        && application_present(hardware)
}

/// Programs `words` at `address` and reads them back. Nothing outside [`writable`] is touched.
fn write_checked<H: Hardware>(hardware: &mut H, address: u32, words: &[u32]) -> Result<(), FlashError> {
    let mut check = [0u32; CHUNK_WORDS];
    let check = check.get_mut(..words.len()).ok_or(FlashError)?;
    let bytes = u32::try_from(words.len() * 4).map_err(|_| FlashError)?;
    if !writable(address, bytes) {
        return Err(FlashError);
    }
    hardware.flash_write(address, words)?;
    hardware.flash_read(address, check)?;
    if check == words { Ok(()) } else { Err(FlashError) }
}

fn erase_checked<H: Hardware>(hardware: &mut H, address: u32) -> Result<(), FlashError> {
    if !writable(address & !(SECTOR_BYTES - 1), SECTOR_BYTES) {
        return Err(FlashError);
    }
    hardware.flash_erase_sector(address)
}

/// Stores the boot selection in the settings block and keeps the rest of the block. Like the
/// vendor's application it erases the sector to do so; a block that already holds the value is
/// left alone.
pub fn store_boot_selection<H: Hardware>(hardware: &mut H, selection: u8) -> Result<(), FlashError> {
    let mut block = [0u32; SETTINGS_WORDS];
    hardware.flash_read(SETTINGS_ADDRESS, &mut block)?;
    let word = &mut block[BOOT_SELECTION_WORD];
    if word.to_le_bytes()[0] == selection {
        return Ok(());
    }
    *word = (*word & !0xFF) | u32::from(selection);
    erase_checked(hardware, SETTINGS_ADDRESS)?;
    write_checked(hardware, SETTINGS_ADDRESS, &block)
}

/// An application image on its way in.
#[derive(Debug, Default)]
pub struct Loader {
    /// Length of the image in bytes; 0 when no image is open.
    image_bytes: u32,
    received: u32,
    first_word: u32,
}

impl Loader {
    pub const fn new() -> Self {
        Self { image_bytes: 0, received: 0, first_word: 0 }
    }

    /// Handles one command. Returns whether `reply` is to be sent.
    pub fn handle<H: Hardware>(
        &mut self,
        hardware: &mut H,
        command: &[u8],
        reply: &mut [u8; REPLY_BYTES],
    ) -> bool {
        let Some(&[MARK, code]) = command.first_chunk::<2>() else {
            return false;
        };
        let done = match code {
            VERSION => true,
            IMAGE_START => self.start(command),
            IMAGE_CHUNK => {
                let done = self.chunk(hardware, command).is_some();
                if !done {
                    self.image_bytes = 0; // a refused piece ends the image; the host starts again
                }
                done
            }
            BOOT_SELECT => {
                let selection = u8::from(command.get(2).is_some_and(|&value| value != 0));
                store_boot_selection(hardware, selection).is_ok()
            }
            RESET => {
                hardware.reset();
                return false;
            }
            _ => return false,
        };
        *reply = [0; REPLY_BYTES];
        reply[0] = MARK;
        reply[1] = code;
        reply[2] = u8::from(done);
        if code == VERSION {
            reply[3] = if boot_selection(hardware) == STAY_IN_BOOTLOADER { 0x62 } else { 0x61 };
            reply[6] = 1;
            reply[9] = BOOTLOADER_KIND;
        }
        true
    }

    fn start(&mut self, command: &[u8]) -> bool {
        self.image_bytes = 0;
        self.received = 0;
        let Some(length) = command.get(2..).and_then(|rest| rest.first_chunk::<4>()) else {
            return false;
        };
        let length = u32::from_le_bytes(*length);
        if !(SMALLEST_IMAGE_BYTES..=APPLICATION_END - APPLICATION_START).contains(&length) {
            return false;
        }
        self.image_bytes = length;
        true
    }

    fn chunk<H: Hardware>(&mut self, hardware: &mut H, command: &[u8]) -> Option<()> {
        let length = usize::from(u16::from_le_bytes(*command.get(2..)?.first_chunk::<2>()?));
        let data = command.get(4..)?.get(..length)?;
        let next = self.received.checked_add(u32::try_from(length).ok()?)?;
        // Pieces are whole words, except the last one of the image.
        if length == 0 || next > self.image_bytes || (length % 4 != 0 && next != self.image_bytes) {
            return None;
        }

        let mut words = [ERASED; CHUNK_WORDS];
        let words = words.get_mut(..length.div_ceil(4))?;
        for (word, bytes) in words.iter_mut().zip(data.chunks(4)) {
            let mut padded = [0xFF; 4];
            for (to, from) in padded.iter_mut().zip(bytes) {
                *to = *from;
            }
            *word = u32::from_le_bytes(padded);
        }

        // A piece is shorter than a sector, so at most one sector begins inside it.
        let address = APPLICATION_START + self.received;
        let last_sector = (APPLICATION_START + next - 1) & !(SECTOR_BYTES - 1);
        if last_sector >= address {
            erase_checked(hardware, last_sector).ok()?;
        }

        if self.received == 0 {
            let (first, rest) = words.split_first()?;
            self.first_word = *first;
            write_checked(hardware, address + 4, rest).ok()?;
        } else {
            write_checked(hardware, address, words).ok()?;
        }
        self.received = next;
        if next == self.image_bytes {
            self.image_bytes = 0;
            write_checked(hardware, APPLICATION_START, &[self.first_word]).ok()?;
        }
        Some(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::FACTORY_ADDRESS;
    use crate::sim::{Op, Sim};

    fn send(loader: &mut Loader, sim: &mut Sim, command: &[u8]) -> Option<[u8; REPLY_BYTES]> {
        let mut reply = [0xEE; REPLY_BYTES];
        loader.handle(sim, command, &mut reply).then_some(reply)
    }

    fn start(length: u32) -> Vec<u8> {
        let mut command = vec![MARK, IMAGE_START];
        command.extend_from_slice(&length.to_le_bytes());
        command
    }

    fn chunk(data: &[u8]) -> Vec<u8> {
        let mut command = vec![MARK, IMAGE_CHUNK];
        command.extend_from_slice(&u16::try_from(data.len()).unwrap().to_le_bytes());
        command.extend_from_slice(data);
        command
    }

    fn image(bytes: usize) -> Vec<u8> {
        (0..bytes).map(|i| u8::try_from(i * 7 % 251).unwrap()).collect()
    }

    /// Sends a whole image in pieces of `piece` bytes and returns the status byte of each reply.
    fn install(loader: &mut Loader, sim: &mut Sim, image: &[u8], piece: usize) -> Vec<u8> {
        let mut statuses = vec![send(loader, sim, &start(u32::try_from(image.len()).unwrap())).unwrap()[2]];
        for data in image.chunks(piece) {
            statuses.push(send(loader, sim, &chunk(data)).unwrap()[2]);
        }
        statuses
    }

    fn application(sim: &Sim, bytes: usize) -> &[u8] {
        sim.bytes(APPLICATION_START, bytes)
    }

    #[test]
    fn the_application_starts_only_when_nothing_speaks_against_it() {
        let mut sim = Sim::new();
        assert!(!should_start_application(&mut sim), "an empty flash has no application");

        sim.put(APPLICATION_START, &[0x6F, 0x00, 0x40, 0x00]);
        assert!(should_start_application(&mut sim));
        sim.cause = ResetCause::Software;
        assert!(should_start_application(&mut sim));

        sim.cause = ResetCause::Watchdog;
        assert!(!should_start_application(&mut sim), "the application hung last time");
        sim.cause = ResetCause::PowerOn;

        sim.put(SETTINGS_ADDRESS + 4, &[STAY_IN_BOOTLOADER]);
        assert!(!should_start_application(&mut sim), "the bootloader was asked for");
        sim.put(SETTINGS_ADDRESS + 4, &[0]);

        sim.fail_reads = true;
        assert!(!should_start_application(&mut sim), "a flash that cannot be read");
    }

    #[test]
    fn the_version_reply_names_this_bootloader_and_the_boot_selection() {
        let mut sim = Sim::new();
        let mut loader = Loader::new();
        sim.put(SETTINGS_ADDRESS + 4, &[0]);
        let reply = send(&mut loader, &mut sim, &[MARK, VERSION]).unwrap();
        assert_eq!(reply[..10], [0x0A, 0x81, 1, 0x61, 0, 0, 1, 0, 0, BOOTLOADER_KIND]);
        assert!(reply[10..].iter().all(|&byte| byte == 0));

        sim.put(SETTINGS_ADDRESS + 4, &[1]);
        assert_eq!(send(&mut loader, &mut sim, &[MARK, VERSION]).unwrap()[3], 0x62);
        assert!(sim.writes().is_empty(), "asking for the version changes nothing");
    }

    #[test]
    fn what_is_not_a_command_gets_no_reply() {
        let mut sim = Sim::new();
        let mut loader = Loader::new();
        for command in [&[][..], &[MARK], &[0x0B, VERSION], &[MARK, 0x10], &[MARK, 0x85, 0, 0, 0, 0]] {
            assert_eq!(send(&mut loader, &mut sim, command), None, "{command:02x?}");
        }
        assert!(sim.log.iter().all(|op| matches!(op, Op::Read(..))));
    }

    #[test]
    fn an_image_arrives_whole_and_its_first_word_is_written_last() {
        for piece in [256, 508, 4, 64] {
            let mut sim = Sim::new();
            let mut loader = Loader::new();
            let image = image(0x2345);
            let statuses = install(&mut loader, &mut sim, &image, piece);
            assert!(statuses.iter().all(|&status| status == 1), "pieces of {piece}");
            assert_eq!(application(&sim, image.len()), image, "pieces of {piece}");
            assert_eq!(sim.writes().last(), Some(&(APPLICATION_START, 4)), "pieces of {piece}");
            assert_eq!(
                sim.erased(),
                [APPLICATION_START, APPLICATION_START + 0x1000, APPLICATION_START + 0x2000],
                "every sector the image reaches is erased once, pieces of {piece}"
            );
            assert!(should_start_application(&mut sim));
        }
    }

    #[test]
    fn an_image_that_stops_half_way_is_not_started() {
        let mut sim = Sim::new();
        let mut loader = Loader::new();
        sim.put(SETTINGS_ADDRESS + 4, &[0]);
        let old = image(0x1800);
        assert!(install(&mut loader, &mut sim, &old, 256).iter().all(|&status| status == 1));
        assert!(should_start_application(&mut sim));

        // Every piece of a new image but the last: the first word stays erased.
        let new: Vec<u8> = image(0x1800).iter().map(|byte| byte ^ 0x5A).collect();
        send(&mut loader, &mut sim, &start(0x1800)).unwrap();
        for data in new.chunks(256).take(0x17) {
            assert_eq!(send(&mut loader, &mut sim, &chunk(data)).unwrap()[2], 1);
            assert_eq!(application(&sim, 4), [0xFF; 4]);
            assert!(!should_start_application(&mut sim));
        }
        assert_eq!(send(&mut loader, &mut sim, &chunk(&new[0x1700..])).unwrap()[2], 1);
        assert_eq!(application(&sim, new.len()), new);
        assert!(should_start_application(&mut sim));
    }

    #[test]
    fn the_last_piece_may_be_short_and_is_padded_with_erased_bytes() {
        let mut sim = Sim::new();
        let mut loader = Loader::new();
        let image = image(0x101);
        assert_eq!(install(&mut loader, &mut sim, &image, 256), [1, 1, 1]);
        assert_eq!(application(&sim, 0x101), image);
        assert_eq!(application(&sim, 0x104)[0x101..], [0xFF; 3]);
    }

    #[test]
    fn images_and_pieces_that_do_not_fit_are_refused() {
        let mut sim = Sim::new();
        let mut loader = Loader::new();
        let refused =
            |loader: &mut Loader, sim: &mut Sim, command: &[u8]| send(loader, sim, command).unwrap()[2] == 0;

        assert!(refused(&mut loader, &mut sim, &chunk(&[1, 2, 3, 4])), "a piece with no image open");
        assert!(refused(&mut loader, &mut sim, &start(4)), "too small to be an image");
        assert!(refused(&mut loader, &mut sim, &start(APPLICATION_END - APPLICATION_START + 1)));
        assert!(refused(&mut loader, &mut sim, &[MARK, IMAGE_START, 0, 1]), "a start with no length");
        assert!(sim.log.is_empty(), "nothing was read, erased or written for any of this");

        assert_eq!(send(&mut loader, &mut sim, &start(16)).unwrap()[2], 1);
        assert!(refused(&mut loader, &mut sim, &chunk(&[0; 20])), "more than the image");
        assert!(refused(&mut loader, &mut sim, &chunk(&[0; 8])), "the refusal closed the image");

        assert_eq!(send(&mut loader, &mut sim, &start(16)).unwrap()[2], 1);
        assert!(refused(&mut loader, &mut sim, &chunk(&[0; 6])), "a piece that is not whole words");

        assert_eq!(send(&mut loader, &mut sim, &start(16)).unwrap()[2], 1);
        assert!(refused(&mut loader, &mut sim, &chunk(&[])), "an empty piece");

        assert_eq!(send(&mut loader, &mut sim, &start(16)).unwrap()[2], 1);
        assert!(
            refused(&mut loader, &mut sim, &[MARK, IMAGE_CHUNK, 8, 0, 1, 2, 3]),
            "less data than it says"
        );

        // The largest image is accepted, and its last piece ends at the application's limit.
        assert_eq!(send(&mut loader, &mut sim, &start(APPLICATION_END - APPLICATION_START)).unwrap()[2], 1);
    }

    #[test]
    fn a_piece_that_reads_back_differently_is_refused() {
        let mut sim = Sim::new();
        let mut loader = Loader::new();
        let image = image(0x400);
        sim.stuck_bit = Some(APPLICATION_START + 0x234);
        assert_eq!(install(&mut loader, &mut sim, &image, 256), [1, 1, 1, 0, 0]);
        assert!(!should_start_application(&mut sim));
    }

    #[test]
    fn a_flash_that_fails_refuses_the_piece() {
        let mut sim = Sim::new();
        let mut loader = Loader::new();
        sim.fail_writes = true;
        assert_eq!(install(&mut loader, &mut sim, &image(16), 16), [1, 0]);
    }

    #[test]
    fn the_boot_selection_is_stored_and_the_rest_of_the_settings_kept() {
        let mut sim = Sim::new();
        let mut loader = Loader::new();
        let settings: Vec<u8> = (0..0x68).map(|i| 0x80 + i).collect();
        sim.put(SETTINGS_ADDRESS, &settings);

        assert_eq!(
            send(&mut loader, &mut sim, &[MARK, BOOT_SELECT, 1]).unwrap()[..3],
            [MARK, BOOT_SELECT, 1]
        );
        let mut expected = settings.clone();
        expected[4] = 1;
        assert_eq!(sim.bytes(SETTINGS_ADDRESS, 0x68), expected);
        assert_eq!(boot_selection(&mut sim), 1);
        assert_eq!(sim.erased(), [SETTINGS_ADDRESS]);

        // The same value again does not wear the sector.
        send(&mut loader, &mut sim, &[MARK, BOOT_SELECT, 7]).unwrap();
        assert_eq!(sim.erased(), [SETTINGS_ADDRESS]);

        // No argument means "start the application".
        assert_eq!(send(&mut loader, &mut sim, &[MARK, BOOT_SELECT]).unwrap()[2], 1);
        expected[4] = 0;
        assert_eq!(sim.bytes(SETTINGS_ADDRESS, 0x68), expected);

        sim.fail_writes = true;
        assert_eq!(send(&mut loader, &mut sim, &[MARK, BOOT_SELECT, 1]).unwrap()[2], 0);
    }

    #[test]
    fn reset_restarts_and_does_not_answer() {
        let mut sim = Sim::new();
        let mut loader = Loader::new();
        assert_eq!(send(&mut loader, &mut sim, &[MARK, RESET]), None);
        assert_eq!(sim.resets, 1);
    }

    #[test]
    fn no_command_touches_the_bootloader_or_the_factory_block() {
        let mut sim = Sim::new();
        let mut loader = Loader::new();
        sim.put(0, &[0x11; 0x1000]);
        sim.put(FACTORY_ADDRESS, &[0x22; 0x40]);
        let largest = usize::try_from(APPLICATION_END - APPLICATION_START).unwrap();
        assert!(install(&mut loader, &mut sim, &image(largest), 508).iter().all(|&status| status == 1));
        send(&mut loader, &mut sim, &[MARK, BOOT_SELECT, 1]).unwrap();
        send(&mut loader, &mut sim, &[MARK, BOOT_SELECT, 0]).unwrap();

        assert_eq!(sim.bytes(0, 0x1000), [0x11; 0x1000]);
        assert_eq!(sim.bytes(FACTORY_ADDRESS, 0x40), [0x22; 0x40]);
        for op in &sim.log {
            let (address, bytes) = match *op {
                Op::Read(..) => continue,
                Op::Erase(address) => (address, SECTOR_BYTES),
                Op::Write(address, bytes) => (address, bytes),
            };
            assert!(writable(address, bytes), "{op:?}");
        }
    }
}
