//! The one command of a bench build of our firmware (its feature `bench-hang`), with which it
//! hangs, so that the watchdog can be tried. A release image does not have it and, like any
//! command it does not know, does not answer it.

/// The command with its argument, as one bulk transfer. The words are long so that nothing
/// sends them by accident and so that they can be searched for in an image.
pub const HANG: &[u8] = b"\x0A\xDFLOGICA-BENCH-HANG";
