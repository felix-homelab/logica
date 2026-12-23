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
    use logica_dla_firmware::commands::{Commands, LINK_USB2, LINK_USB3};
    use logica_dla_firmware::identity::model;
    use logica_dla_firmware::serial::Serial;

    use crate::ch569::{
        Chip, TICKS_PER_MS, clock_120mhz, factory_model_bytes, feed_watchdog, load_fpga, now, start_timer,
        ticks_since, unique_id, wait_ms,
    };
    use crate::usb2::Usb2;
    use crate::usb3_block::{Port, Serve, survey, try_link};
    use logica_dla_firmware::Hardware;
    use logica_dla_firmware::usb3::{
        BACK_BY_RESET_AFTER_SILENCE, BACK_BY_RESET_AS_ASKED, BACK_BY_USB2, MODE_AWAY, MODE_AWAY_CHIP_RESET,
        MODE_ENUMERATE, MODE_LEAVE, MODE_LINK, MODE_STAY, MODE_SURVEY, Trial,
    };

    /// The serial number's descriptors, for both USB links.
    static mut SERIAL: Serial = Serial::new(None);

    pub fn serial() -> &'static Serial {
        // SAFETY: written once, at the start of `main`, before anything that reads it runs;
        // interrupts stay off.
        unsafe { &*core::ptr::addr_of!(SERIAL) }
    }

    /// Entered from the start-up code with the stack set and interrupts off.
    #[unsafe(no_mangle)]
    extern "C" fn main() -> ! {
        clock_120mhz();
        feed_watchdog();
        start_timer();
        // before USB and before anything could interrupt: the flash is read once
        let id = Serial::new(unique_id());
        // SAFETY: nothing reads it yet (`serial`).
        unsafe { core::ptr::addr_of_mut!(SERIAL).write(id) };
        let mut chip = Chip;
        let mut commands = Commands::new(model(factory_model_bytes()), LINK_USB2);
        commands.start(&mut chip);
        if let Some(trial) = kept() {
            commands.usb3_tried(trial);
        }
        let mut usb = Usb2::start();
        let mut returning: Option<(u32, Trial)> = None;
        let mut clock = now();
        let mut configured = false;
        loop {
            feed_watchdog();
            usb.poll(|command, reply| commands.handle(&mut chip, command, reply));
            if usb.configured() && !configured {
                commands.host_on_usb2();
            }
            configured = usb.configured();
            commands.tick(&mut chip, passed_ms(&mut clock));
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
                let mut trial = match mode {
                    MODE_LINK | MODE_ENUMERATE => try_link(milliseconds, mode == MODE_ENUMERATE),
                    MODE_STAY => on_usb3(&mut commands, &mut chip),
                    MODE_SURVEY => survey(commands.usb3_survey()),
                    _ => {
                        wait_ms(milliseconds);
                        Trial::new()
                    }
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
                configured = false;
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

    /// The whole milliseconds since `clock`, which moves on when there is one.
    fn passed_ms(clock: &mut u32) -> u32 {
        let passed = ticks_since(*clock) / TICKS_PER_MS;
        if passed > 0 {
            *clock = now();
        }
        passed
    }

    /// On USB 3 the first command has to come within this long, or the firmware goes back.
    const FIRST_COMMAND_MS: u32 = 10_000;

    /// Takes the commands on USB 3 until the host says to leave, the link is lost, or no
    /// command came in the first seconds. Gives what the link reported meanwhile.
    fn on_usb3(commands: &mut Commands, chip: &mut Chip) -> Trial {
        let mut port = Port::start(Serve::Commands);
        commands.set_link(LINK_USB3);
        let mut spoken = false;
        let mut clock = now();
        let mut taken = None;
        loop {
            feed_watchdog();
            let arrived = port.turn(&mut |command, reply| commands.handle(chip, command, reply));
            if arrived {
                if !spoken {
                    commands.host_on_usb3();
                }
                // also a command that was refused because a relay runs
                commands.host_heard();
            }
            spoken |= arrived;
            if port.take_orphaned() {
                commands.relay_left(chip);
            }
            if port.stream_taken() != taken {
                taken = port.stream_taken();
                commands.host_heard();
            }
            if commands.outputs_off_due() {
                // the relay has the block: it ends before "off" is sent
                port.stop_stream();
            }
            commands.tick(chip, passed_ms(&mut clock));
            if let Some(test) = commands.take_stream() {
                port.stream(test);
            }
            if port.lost() || (!spoken && port.ms() > FIRST_COMMAND_MS) {
                break;
            }
            if let Some((_, MODE_LEAVE)) = commands.take_usb3_trial() {
                // the reply goes out first
                let asked = now();
                while ticks_since(asked) < 50 * TICKS_PER_MS {
                    feed_watchdog();
                    port.turn(&mut |_, _| false);
                }
                break;
            }
        }
        commands.set_link(LINK_USB2);
        // the relay has the block: it ends first
        port.stop_stream();
        commands.host_left();
        commands.tick(chip, 0);
        port.stop()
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

#[cfg(target_arch = "riscv32")]
use image::serial;

#[cfg(not(target_arch = "riscv32"))]
fn main() {}
