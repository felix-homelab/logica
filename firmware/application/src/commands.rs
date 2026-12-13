//! The commands the firmware answers.
//!
//! A command starts with `0x0A` and a command byte, as for the bootloader and FNIRSI's
//! application. The reply is 64 bytes: `0x0A`, the command byte, 1 (done), and the result from
//! byte 3. Anything else gets no reply at all.
//!
//! | Command | Arguments | Result |
//! |---|---|---|
//! | `0x81` version | | byte 3: `0x62` when the bootloader was asked for at the next restart, else `0x61`; bytes 4 and 5: the firmware's version, major and minor; byte 6: 1; byte 9: 3, this firmware |
//! | `0x89` boot selection | byte 2: 1 asks for the bootloader at the next restart, 0 takes that back | |
//! | `0x90` restart | | no reply |
//! | `0xD0` describe | | byte 4: protocol version; 5 to 7: the firmware's version; 8: the model byte; 9: the USB link (2 or 3); 10: what it can do, no bit set yet |
//! | `0xD1` restart into the bootloader | | no reply |
//!
//! `0x81`, `0x89` and `0x90` are the three commands FNIRSI's application and both bootloaders
//! take, so a host that knows only those can find out what answers and send it into the
//! bootloader. Unlike FNIRSI's application this firmware does not store the boot selection in
//! the flash: it remembers it until the restart and then leaves the bootloader's stay mark in
//! the byte that survives a reset. A power cut in between forgets it.
//!
//! `0x10`, the request for the model name that FNIRSI's software sends, is not answered on
//! purpose: a host that got `DL32` back would take this for a working analyser and start a
//! capture. The model is in the describe reply.

use logica_dla_bootloader::boot::STAY_MARK;

use crate::Hardware;
use crate::identity::VERSION as FIRMWARE_VERSION;

/// Every reply is this long.
pub const REPLY_BYTES: usize = 64;
/// The version of the commands from `0xD0` on.
pub const PROTOCOL_VERSION: u8 = 1;
/// Byte 9 of the version reply. FNIRSI's bootloader answers 0 there, the open project's 1 and
/// our bootloader 2.
pub const FIRMWARE_KIND: u8 = 3;
/// The describe reply's byte for a USB 2 link.
pub const LINK_USB2: u8 = 2;

pub const MARK: u8 = 0x0A;
pub const VERSION: u8 = 0x81;
pub const BOOT_SELECT: u8 = 0x89;
pub const RESTART: u8 = 0x90;
pub const DESCRIBE: u8 = 0xD0;
pub const ENTER_BOOTLOADER: u8 = 0xD1;

type Reply = [u8; REPLY_BYTES];

/// The command handler.
#[derive(Debug)]
pub struct Commands {
    model: u8,
    link: u8,
    /// Whether the next restart is to end in the bootloader.
    stay: bool,
}

impl Commands {
    /// `model` is the model byte from the factory block and `link` the USB link the host is on.
    pub const fn new(model: u8, link: u8) -> Self {
        Self { model, link, stay: false }
    }

    /// Handles one command. Returns whether `reply` is to be sent.
    pub fn handle<H: Hardware>(&mut self, hardware: &mut H, command: &[u8], reply: &mut Reply) -> bool {
        let Some(&[MARK, code]) = command.first_chunk::<2>() else {
            return false;
        };
        let [major, minor, patch] = FIRMWARE_VERSION;
        let mut result = [0; REPLY_BYTES];
        match code {
            VERSION => {
                result[3] = if self.stay { 0x62 } else { 0x61 };
                result[4] = major;
                result[5] = minor;
                result[6] = 1;
                result[9] = FIRMWARE_KIND;
            }
            BOOT_SELECT => self.stay = command.get(2).is_some_and(|&value| value != 0),
            RESTART => {
                if self.stay {
                    hardware.set_reset_keep(STAY_MARK);
                }
                hardware.reset();
                return false;
            }
            DESCRIBE => {
                result[4] = PROTOCOL_VERSION;
                result[5] = major;
                result[6] = minor;
                result[7] = patch;
                result[8] = self.model;
                result[9] = self.link;
            }
            ENTER_BOOTLOADER => {
                hardware.set_reset_keep(STAY_MARK);
                hardware.reset();
                return false;
            }
            _ => return false,
        }
        result[0] = MARK;
        result[1] = code;
        result[2] = 1;
        *reply = result;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::identity::MODEL_DLA32;

    /// The chip as far as the commands see it: the byte that survives a reset, and how often
    /// the chip was restarted.
    #[derive(Default)]
    struct Chip {
        reset_keep: u8,
        resets: u32,
    }

    impl Hardware for Chip {
        fn set_reset_keep(&mut self, value: u8) {
            self.reset_keep = value;
        }

        fn reset(&mut self) {
            self.resets += 1;
        }
    }

    const UNTOUCHED: Reply = [0xEE; REPLY_BYTES];

    fn firmware() -> (Commands, Chip) {
        (Commands::new(MODEL_DLA32, LINK_USB2), Chip::default())
    }

    /// Sends one command; the reply, when there is one.
    fn send(commands: &mut Commands, chip: &mut Chip, command: &[u8]) -> Option<Reply> {
        let mut reply = UNTOUCHED;
        if commands.handle(chip, command, &mut reply) {
            Some(reply)
        } else {
            assert_eq!(reply, UNTOUCHED, "no reply is sent, so none is written");
            None
        }
    }

    #[test]
    fn the_version_reply_says_that_this_is_our_firmware() {
        let (mut commands, mut chip) = firmware();
        let reply = send(&mut commands, &mut chip, &[MARK, VERSION, 0, 0]).unwrap();
        let [major, minor, _] = FIRMWARE_VERSION;
        assert_eq!(reply[..10], [MARK, VERSION, 1, 0x61, major, minor, 1, 0, 0, FIRMWARE_KIND]);
        assert!(reply[10..].iter().all(|&byte| byte == 0));
        // not what our bootloader answers there, so a host does not start an update against it
        assert_ne!(reply[9], logica_dla_bootloader::commands::BOOTLOADER_KIND);
    }

    #[test]
    fn a_request_as_long_as_the_hosts_packet_is_answered_too() {
        // FNIRSI's software and our driver send 512 bytes, zero after the command.
        let (mut commands, mut chip) = firmware();
        let mut packet = [0u8; 512];
        packet[..2].copy_from_slice(&[MARK, VERSION]);
        assert!(send(&mut commands, &mut chip, &packet).is_some());
    }

    #[test]
    fn describe_gives_the_version_the_model_and_the_link() {
        let (mut commands, mut chip) = firmware();
        let reply = send(&mut commands, &mut chip, &[MARK, DESCRIBE]).unwrap();
        let [major, minor, patch] = FIRMWARE_VERSION;
        assert_eq!(
            reply[..11],
            [MARK, DESCRIBE, 1, 0, PROTOCOL_VERSION, major, minor, patch, MODEL_DLA32, LINK_USB2, 0]
        );
        assert!(reply[11..].iter().all(|&byte| byte == 0));

        let mut unknown = Commands::new(0xFF, LINK_USB2);
        let reply = send(&mut unknown, &mut chip, &[MARK, DESCRIBE]).unwrap();
        assert_eq!(reply[8], 0xFF, "a model it does not know is passed on, not guessed");
    }

    #[test]
    fn a_restart_starts_the_firmware_again() {
        let (mut commands, mut chip) = firmware();
        assert_eq!(send(&mut commands, &mut chip, &[MARK, RESTART]), None);
        assert_eq!(chip.resets, 1);
        assert_eq!(chip.reset_keep, 0, "nothing asks for the bootloader");
    }

    #[test]
    fn boot_selection_and_restart_end_in_the_bootloader() {
        let (mut commands, mut chip) = firmware();
        let reply = send(&mut commands, &mut chip, &[MARK, BOOT_SELECT, 1, 0]).unwrap();
        assert_eq!(reply[..3], [MARK, BOOT_SELECT, 1]);
        assert_eq!((chip.resets, chip.reset_keep), (0, 0), "nothing happens before the restart");
        assert_eq!(send(&mut commands, &mut chip, &[MARK, VERSION]).unwrap()[3], 0x62);

        assert_eq!(send(&mut commands, &mut chip, &[MARK, RESTART]), None);
        assert_eq!((chip.resets, chip.reset_keep), (1, STAY_MARK));
    }

    #[test]
    fn a_boot_selection_can_be_taken_back() {
        let (mut commands, mut chip) = firmware();
        send(&mut commands, &mut chip, &[MARK, BOOT_SELECT, 1]).unwrap();
        send(&mut commands, &mut chip, &[MARK, BOOT_SELECT, 0]).unwrap();
        assert_eq!(send(&mut commands, &mut chip, &[MARK, VERSION]).unwrap()[3], 0x61);
        send(&mut commands, &mut chip, &[MARK, RESTART]);
        assert_eq!((chip.resets, chip.reset_keep), (1, 0));

        // a selection without its byte is "start the firmware", as for the bootloader
        send(&mut commands, &mut chip, &[MARK, BOOT_SELECT, 1]).unwrap();
        send(&mut commands, &mut chip, &[MARK, BOOT_SELECT]).unwrap();
        assert_eq!(send(&mut commands, &mut chip, &[MARK, VERSION]).unwrap()[3], 0x61);
    }

    #[test]
    fn restart_into_the_bootloader_needs_no_selection() {
        let (mut commands, mut chip) = firmware();
        assert_eq!(send(&mut commands, &mut chip, &[MARK, ENTER_BOOTLOADER]), None);
        assert_eq!((chip.resets, chip.reset_keep), (1, STAY_MARK));
    }

    #[test]
    fn the_stay_mark_is_one_the_bootloader_acts_on() {
        use logica_dla_bootloader::boot::{Start, Wait, decide};
        use logica_dla_bootloader::sim::Sim;
        use logica_dla_bootloader::{Hardware as _, ResetCause};

        let (mut commands, mut chip) = firmware();
        send(&mut commands, &mut chip, &[MARK, ENTER_BOOTLOADER]);

        let mut flash = Sim::new();
        flash.cause = ResetCause::Software;
        flash.set_reset_keep(chip.reset_keep);
        assert_eq!(decide(&mut flash), Start::Wait(Wait::StayMark));
    }

    #[test]
    fn what_is_not_a_command_of_ours_gets_no_reply() {
        let (mut commands, mut chip) = firmware();
        for command in [
            &[][..],
            &[MARK],
            &[0x0B, VERSION],
            &[0x00, 0x00, 0x00, 0x00],
            // FNIRSI's identification: flush and the model name
            &[MARK, 0x0B, 0, 0],
            &[MARK, 0x10, 0, 0],
            // FNIRSI's status light, and the bootloader's commands
            &[MARK, 0x87, 1, 0],
            &[MARK, 0xC0],
            &[MARK, 0xC1, 0, 0, 0, 0x10, 0, 0, 0, 0, 0, 0],
            &[MARK, 0xC4, 2, 1, 0, 0, 0, 0, 0, 0, 0, 0],
            &[MARK, 0xC5, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
            &[MARK, 0xFF],
        ] {
            assert_eq!(send(&mut commands, &mut chip, command), None, "{command:02x?}");
        }
        assert_eq!((chip.resets, chip.reset_keep), (0, 0));
    }
}
