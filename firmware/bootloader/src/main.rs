//! The bootloader image for the CH569: start-up, the start decision, and the command loop over
//! USB 2. Everything that decides something is in the library next to this file and is tested
//! on the computer; here are only the registers. Built for anything but the chip, this program
//! is empty, so the workspace builds and tests as usual.
//!
//! **Experimental.** It runs on one DLA-32 Plus since 2026-12-09; what has and has not been
//! used there is in `firmware/bootloader/README.md`, "On a device".
#![cfg_attr(target_arch = "riscv32", no_std, no_main)]
// Registers, packet buffers at fixed addresses and the jump into the application.
#![allow(unsafe_code)]

#[cfg(target_arch = "riscv32")]
mod ch569;
#[cfg(target_arch = "riscv32")]
mod start;
#[cfg(target_arch = "riscv32")]
mod u38;
#[cfg(target_arch = "riscv32")]
mod usb2;

#[cfg(target_arch = "riscv32")]
mod image {
    use core::ffi::c_void;
    use logica_dla_bootloader::Hardware;
    use logica_dla_bootloader::boot::{Start, decide};

    use logica_dla_bootloader::commands::Commands;
    use logica_dla_bootloader::layout::APPLICATION;

    use crate::ch569::{Chip, clock_120mhz};
    use crate::usb2::Usb2;

    /// Entered from the start-up code with the stack set and interrupts off.
    #[unsafe(no_mangle)]
    extern "C" fn main() -> ! {
        clock_120mhz();
        let mut chip = Chip;
        let waiting = match decide(&mut chip) {
            Start::Wait(waiting) => waiting,
            Start::Application { watchdog } => {
                if watchdog {
                    chip.start_watchdog();
                }
                // SAFETY: the flash holds the application that was committed, and an application
                // begins with its entry (a jump to its own start-up code). It does not come back.
                let application: extern "C" fn() -> ! =
                    unsafe { core::mem::transmute(APPLICATION.start as usize) };
                application()
            }
        };
        let mut usb = Usb2::start();
        let mut commands = Commands::new(waiting);
        loop {
            usb.poll(|command, reply| commands.handle(&mut chip, command, reply));
        }
    }

    /// The compiler calls `memset` to clear buffers. This one takes the place of the support
    /// library's, which is built for speed and several times as large.
    ///
    /// # Safety
    /// `to` points to `count` writable bytes, as for the C function.
    #[unsafe(no_mangle)]
    unsafe extern "C" fn memset(to: *mut c_void, value: i32, count: usize) -> *mut c_void {
        let value = value.to_le_bytes()[0];
        let mut at = 0;
        while at < count {
            // SAFETY: inside the `count` bytes. Volatile, so that the compiler does not turn
            // this loop back into a call to `memset`.
            unsafe { to.cast::<u8>().add(at).write_volatile(value) };
            at += 1;
        }
        to
    }

    unsafe extern "C" {
        /// Defined nowhere. See [`panic`].
        fn logica_bootloader_must_not_panic() -> !;
    }

    /// 4 KiB have no room for panic messages, so the bootloader is written to have no path that
    /// panics. If one is left after optimisation, this call to a function that does not exist
    /// fails the link, instead of the image quietly growing by the formatting code.
    #[panic_handler]
    fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
        // SAFETY: never runs; an image that would reach this does not link.
        unsafe { logica_bootloader_must_not_panic() }
    }
}

#[cfg(not(target_arch = "riscv32"))]
fn main() {}
