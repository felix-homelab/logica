//! For the bench only, behind the cargo feature `bench-hang`: a command with which the firmware
//! hangs, so that the watchdog the bootloader starts can be tried (`devices/fnirsi-dla/docs/
//! first-flash-write.md`, step 3). **A release image is built without the feature** and CI
//! looks that the words are not in it.

/// The command byte.
pub const HANG: u8 = 0xDF;
/// What follows it. Without exactly this the command is unknown.
pub const HANG_WORDS: &[u8] = b"LOGICA-BENCH-HANG";

/// Whether `command` carries the words. They are hidden from the optimiser, which would else
/// compare them as numbers, so that they stay findable in the image.
pub fn asks_to_hang(command: &[u8]) -> bool {
    command.get(2..2 + HANG_WORDS.len()) == Some(core::hint::black_box(HANG_WORDS))
}
