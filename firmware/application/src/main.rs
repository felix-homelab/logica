//! The firmware image for the CH569: start-up and the command loop over USB 2. Everything that
//! decides something is in the library next to this file and is tested on the computer; here
//! are only the registers. Built for anything but the chip, this program is empty, so the
//! workspace builds and tests as usual.
//!
//! It runs on one DLA-32 Plus since 2026-12-14, and it cannot capture (`firmware/application/README.md`).
#![cfg_attr(target_arch = "riscv32", no_std, no_main)]
// Registers and packet buffers at fixed addresses.
#![allow(unsafe_code)]

#[cfg(target_arch = "riscv32")]
mod ch569;
#[cfg(target_arch = "riscv32")]
mod start;
#[cfg(target_arch = "riscv32")]
mod usb2;

#[cfg(target_arch = "riscv32")]
mod image {
    use logica_dla_firmware::commands::{Commands, LINK_USB2};
    use logica_dla_firmware::identity::model;

    use crate::ch569::{Chip, clock_120mhz, factory_model_bytes, feed_watchdog, load_fpga, start_timer};
    use crate::usb2::Usb2;

    /// Entered from the start-up code with the stack set and interrupts off.
    #[unsafe(no_mangle)]
    extern "C" fn main() -> ! {
        clock_120mhz();
        feed_watchdog();
        start_timer();
        let mut chip = Chip;
        let mut commands = Commands::new(model(factory_model_bytes()), LINK_USB2);
        commands.start(&mut chip);
        let mut usb = Usb2::start();
        loop {
            feed_watchdog();
            usb.poll(|command, reply| commands.handle(&mut chip, command, reply));
            if let Some(request) = commands.take_load() {
                // The image follows on the command endpoint; the reply is sent when it is over.
                let outcome = load_fpga(&mut usb, request);
                usb.reply(|reply| commands.load_done(&outcome, reply));
            }
        }
    }

    /// A panic stops the firmware. When the bootloader started the watchdog, the watchdog then
    /// restarts the chip and the bootloader waits for the host, saying why.
    #[panic_handler]
    fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
        loop {
            core::hint::spin_loop();
        }
    }
}

#[cfg(not(target_arch = "riscv32"))]
fn main() {}
