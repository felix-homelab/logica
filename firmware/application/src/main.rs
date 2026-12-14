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
mod usb3_block;

#[cfg(target_arch = "riscv32")]
mod image {
    use logica_dla_firmware::commands::{Commands, LINK_USB2};
    use logica_dla_firmware::identity::model;

    use crate::ch569::{
        Chip, TICKS_PER_MS, clock_120mhz, factory_model_bytes, feed_watchdog, load_fpga, now, start_timer,
        ticks_since, wait_ms,
    };
    use crate::usb2::Usb2;
    use crate::usb3_block::try_link;
    use logica_dla_firmware::Hardware;
    use logica_dla_firmware::usb3::{
        BACK_BY_RESET_AFTER_SILENCE, BACK_BY_RESET_AS_ASKED, BACK_BY_USB2, MODE_AWAY, MODE_AWAY_CHIP_RESET,
        MODE_ENUMERATE, MODE_LINK, Trial,
    };

    /// Entered from the start-up code with the stack set and interrupts off.
    #[unsafe(no_mangle)]
    extern "C" fn main() -> ! {
        clock_120mhz();
        feed_watchdog();
        start_timer();
        let mut chip = Chip;
        let mut commands = Commands::new(model(factory_model_bytes()), LINK_USB2);
        commands.start(&mut chip);
        if let Some(trial) = kept() {
            commands.usb3_tried(trial);
        }
        let mut usb = Usb2::start();
        let mut returning: Option<(u32, Trial)> = None;
        loop {
            feed_watchdog();
            usb.poll(|command, reply| commands.handle(&mut chip, command, reply));
            if let Some(request) = commands.take_load() {
                // The image follows on the command endpoint; the reply is sent when it is over.
                let outcome = load_fpga(&mut usb, request);
                usb.reply(|reply| commands.load_done(&outcome, reply));
            }
            if let Some((milliseconds, mode)) = commands.take_usb3_trial() {
                // The reply goes out first. Then the device leaves USB 2, tries the USB 3
                // link and comes back: a device is never on both.
                let asked = now();
                while ticks_since(asked) < 50 * TICKS_PER_MS {
                    feed_watchdog();
                    usb.poll(|_, _| false);
                }
                usb.stop(mode != MODE_AWAY);
                wait_ms(100);
                let mut trial = if mode == MODE_LINK || mode == MODE_ENUMERATE {
                    try_link(milliseconds, mode == MODE_ENUMERATE)
                } else {
                    wait_ms(milliseconds);
                    Trial::new()
                };
                wait_ms(20);
                if mode == MODE_AWAY_CHIP_RESET {
                    trial.came_back = BACK_BY_RESET_AS_ASKED;
                    keep(&trial);
                    chip.reset();
                }
                // Should the host not speak once USB 2 is on again, the chip is reset; the
                // try is kept through that, saying so.
                trial.came_back = BACK_BY_RESET_AFTER_SILENCE;
                keep(&trial);
                trial.came_back = BACK_BY_USB2;
                returning = Some((now(), trial));
                usb = Usb2::start();
            }
            if let Some((since, trial)) = returning {
                if usb.heard() {
                    forget();
                    commands.usb3_tried(trial);
                    returning = None;
                } else if ticks_since(since) > SILENCE_MS * TICKS_PER_MS {
                    chip.reset();
                }
            }
        }
    }

    /// The host is given this long to speak after USB 2 was started again.
    const SILENCE_MS: u32 = 3_000;
    /// Where a try is kept through a reset of the chip: RAMX that neither the USB buffers nor
    /// the loader's ring use, and that the start-up code does not clear.
    const KEPT: *mut u8 = 0x2002_0C00 as *mut u8;
    const KEPT_MARK: [u8; 4] = *b"LGT3";

    fn keep(trial: &Trial) {
        let mut bytes = [0; 64];
        trial.write(&mut bytes);
        bytes[..4].copy_from_slice(&KEPT_MARK);
        for (index, &byte) in bytes.iter().enumerate() {
            // SAFETY: 64 bytes of RAMX nothing else uses.
            unsafe { core::ptr::write_volatile(KEPT.add(index), byte) };
        }
    }

    fn forget() {
        // SAFETY: as above.
        unsafe { core::ptr::write_volatile(KEPT, 0) };
    }

    /// A try that was kept through a reset, once.
    fn kept() -> Option<Trial> {
        let mut bytes = [0; 64];
        for (index, byte) in bytes.iter_mut().enumerate() {
            // SAFETY: as above; after power-on it holds anything, which the mark tells apart.
            *byte = unsafe { core::ptr::read_volatile(KEPT.add(index)) };
        }
        if bytes[..4] != KEPT_MARK {
            return None;
        }
        forget();
        Some(Trial::read(&bytes))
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
