//! The firmware image for the CH569: start-up and the command loops over USB 3 and USB 2; which
//! of the two it is on is decided in `link.rs`. Everything that decides something is in the library next to this file and is tested on the computer; here
//! are only the registers. Built for anything but the chip, this program is empty, so the
//! workspace builds and tests as usual.
//!
//! It runs on one DLA-32 Plus since 2026-12-14. With a capture design of ours loaded from the bench
//! it captures on USB 3 (`firmware/application/README.md`).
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
    use logica_dla_firmware::commands::{Commands, LINK_USB2, LINK_USB3, REPLY_BYTES};
    use logica_dla_firmware::failure::{PLACE_BETWEEN, PLACE_COMMAND, PLACE_FOLLOW, PLACE_USB2, PLACE_USB3};
    use logica_dla_firmware::identity::model;
    use logica_dla_firmware::link::{GAP_MS, Go, Link};
    use logica_dla_firmware::serial::Serial;
    use logica_dla_firmware::stall::Taking;

    use crate::ch569::{
        Chip, TICKS_PER_MS, clock_120mhz, factory_model_bytes, failures, feed_watchdog, load_fpga, now,
        start_timer, ticks_since, unique_id, wait_ms,
    };
    use crate::usb2::Usb2;
    use crate::usb3_block::{Port, Serve, survey, try_link};
    use logica_dla_firmware::Hardware;
    use logica_dla_firmware::usb3::{
        BACK_BY_RESET_AFTER_SILENCE, BACK_BY_RESET_AS_ASKED, BACK_BY_USB2, HOST_PRESENT, MODE_AWAY,
        MODE_AWAY_CHIP_RESET, MODE_ENUMERATE, MODE_LEAVE, MODE_LINK, MODE_STAY, MODE_SURVEY, Trial,
    };

    /// The serial number's descriptors, for both USB links.
    static mut SERIAL: Serial = Serial::new(None, 0);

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
        failures().start();
        // before USB and before anything could interrupt: the flash is read once. The model decides
        // whether anything on the board is driven at all, which `commands.start` is the first to do
        let model = model(factory_model_bytes());
        let id = Serial::new(unique_id(), model);
        // SAFETY: nothing reads it yet (`serial`).
        unsafe { core::ptr::addr_of_mut!(SERIAL).write(id) };
        let mut chip = Chip;
        let mut commands = Commands::new(model, LINK_USB3);
        commands.start(&mut chip);
        commands.free_the_inputs();
        // a try that ended in a reset of the chip stays on USB 2, where the host waits for it
        let kept = kept();
        let (link, first) = Link::start(kept.is_some());
        if let Some(trial) = kept {
            commands.usb3_tried(trial);
        }
        Firmware { commands, chip, link, asked: false, returning: None }.run(first)
    }

    struct Firmware {
        commands: Commands,
        chip: Chip,
        link: Link,
        /// The host asked for this stay on USB 3: what it saw is kept, also when it saw nothing.
        asked: bool,
        /// What a try saw whose host has not spoken on USB 2 yet.
        returning: Option<Trial>,
    }

    impl Firmware {
        fn run(mut self, first: Go) -> ! {
            let mut go = first;
            loop {
                go = match go {
                    Go::Usb3 => self.on_usb3(),
                    Go::Usb2 => self.on_usb2(),
                    Go::Bootloader => {
                        self.commands.enter_bootloader(&mut self.chip);
                        Go::Usb2 // not reached: the chip restarts
                    }
                };
                failures().place(PLACE_BETWEEN);
                self.commands.between_links(&mut self.chip);
                wait_ms(GAP_MS);
            }
        }

        /// Takes the commands on USB 2 until the link is to change.
        fn on_usb2(&mut self) -> Go {
            let Self { commands, chip, link, .. } = self;
            commands.set_link(LINK_USB2);
            failures().place(PLACE_USB2);
            let mut usb = Usb2::start();
            let started = now();
            let mut clock = now();
            let go = loop {
                feed_watchdog();
                let mut spoken = false;
                usb.poll(|command, reply| {
                    spoken = true;
                    handle(commands, chip, command, reply)
                });
                let passed = passed_ms(&mut clock);
                if let Some(go) = link.turn(passed, usb.seen(spoken)) {
                    break go;
                }
                failures().turn();
                failures().passed(passed);
                follow(commands, chip, link, passed);
                if let Some(request) = commands.take_load() {
                    // The image follows on the command endpoint; the reply is sent when it is over.
                    let outcome = load_fpga(&mut usb, request);
                    usb.reply(|reply| commands.load_done(&outcome, reply));
                }
                if let Some((milliseconds, mode)) = commands.take_usb3_trial() {
                    // The reply goes out first. Then the device leaves USB 2.
                    turn_for_a_reply(|| usb.poll(|_, _| false));
                    if mode == MODE_STAY {
                        self.asked = true;
                        break link.stay();
                    }
                    // It tries the USB 3 link and comes back: a device is never on both.
                    usb.stop(mode != MODE_AWAY);
                    wait_ms(GAP_MS);
                    let mut trial = match mode {
                        MODE_LINK | MODE_ENUMERATE => try_link(milliseconds, mode == MODE_ENUMERATE),
                        MODE_SURVEY => survey(commands.usb3_survey()),
                        _ => {
                            wait_ms(milliseconds);
                            Trial::new()
                        }
                    };
                    if mode == MODE_AWAY_CHIP_RESET {
                        trial.came_back = BACK_BY_RESET_AS_ASKED;
                        keep(&trial);
                        chip.reset();
                    }
                    self.returning = Some(comes_back(trial));
                    return self.link.leave();
                }
                if let Some(trial) = self.returning {
                    if usb.heard() {
                        forget();
                        commands.usb3_tried(trial);
                        self.returning = None;
                    } else if ticks_since(started) > SILENCE_MS * TICKS_PER_MS {
                        chip.reset();
                    }
                }
            };
            usb.stop(true);
            go
        }

        /// Takes the commands on USB 3 until the link is to change.
        fn on_usb3(&mut self) -> Go {
            let Self { commands, chip, link, .. } = self;
            commands.set_link(LINK_USB3);
            failures().place(PLACE_USB3);
            let mut port = Port::start(Serve::Commands);
            let mut clock = now();
            let mut taking = Taking::default();
            let mut told = false;
            let go = loop {
                feed_watchdog();
                let arrived = port.turn(&mut |command, reply| handle(commands, chip, command, reply));
                if arrived {
                    // also a command that was refused because a relay runs
                    commands.host_heard();
                }
                if port.take_orphaned() {
                    commands.relay_left(chip);
                }
                if port.take_halted(false) {
                    commands.relay_halted(chip);
                }
                if taking.took(port.stream_taken(), port.gave_up()) {
                    commands.host_heard();
                }
                // between the parts of this loop, since a stream's next burst waits for it
                port.serve_stream();
                let passed = passed_ms(&mut clock);
                if passed > 0 {
                    failures().passed(passed);
                    port.watch(passed);
                }
                // not at every turn: a stream's next burst waits for this loop
                if (passed > 0 || arrived || port.lost())
                    && let Some(go) = link.turn(passed, port.seen(arrived))
                {
                    break go;
                }
                port.serve_stream();
                if port.take_damaged() {
                    commands.relay_damaged();
                }
                if commands.outputs_off_due() {
                    // the relay has the block: it ends before "off" is sent
                    port.stop_stream();
                }
                follow(commands, chip, link, passed);
                if let Some(test) = commands.take_stream() {
                    port.stream(test);
                }
                if let Some((_, MODE_LEAVE)) = commands.take_usb3_trial() {
                    turn_for_a_reply(|| {
                        port.turn(&mut |_, _| false);
                    });
                    told = true;
                    break link.leave();
                }
            };
            commands.set_link(LINK_USB2);
            // the relay has the block: it ends first
            port.stop_stream();
            if port.take_halted(true) {
                commands.relay_halted(chip);
            }
            commands.host_left();
            let mut trial = port.stop();
            if told {
                self.returning = Some(comes_back(trial));
            } else if self.asked || trial.ended & HOST_PRESENT != 0 {
                // why the link went, for `0xDA`; a look that found nobody does not replace it
                trial.came_back = if go == Go::Usb2 { BACK_BY_USB2 } else { 0 };
                commands.usb3_tried(trial);
            }
            self.asked = false;
            go
        }
    }

    /// Handles a command, and notes meanwhile which: a loop that stops there can say so after a
    /// restart.
    fn handle(
        commands: &mut Commands,
        chip: &mut Chip,
        command: &[u8],
        reply: &mut [u8; REPLY_BYTES],
    ) -> bool {
        let code = command.get(1).copied().unwrap_or(0);
        let place = failures().place(PLACE_COMMAND | u32::from(code));
        let answered = commands.handle(chip, command, reply);
        failures().place(place);
        answered
    }

    /// The same for what the firmware tells the design by itself.
    #[inline(always)]
    fn follow(commands: &mut Commands, chip: &mut Chip, link: &mut Link, passed: u32) {
        let place = failures().place(PLACE_FOLLOW);
        commands.follow(chip, link, passed);
        failures().place(place);
    }

    /// Keeps the link going until the reply to the last command has gone out.
    fn turn_for_a_reply(mut turn: impl FnMut()) {
        let asked = now();
        while ticks_since(asked) < 50 * TICKS_PER_MS {
            feed_watchdog();
            turn();
        }
    }

    /// The end of a try the host asked for. Should the host not speak once USB 2 is on again, the
    /// chip is reset; the try is kept through that, saying so.
    #[inline(never)]
    fn comes_back(mut trial: Trial) -> Trial {
        trial.came_back = BACK_BY_RESET_AFTER_SILENCE;
        keep(&trial);
        trial.came_back = BACK_BY_USB2;
        trial
    }

    /// The whole milliseconds since `clock`, which moves on when there is one.
    fn passed_ms(clock: &mut u32) -> u32 {
        let passed = ticks_since(*clock) / TICKS_PER_MS;
        // what is left of a millisecond counts the next time: the timer counts down
        *clock = clock.wrapping_sub(passed * TICKS_PER_MS);
        passed
    }

    /// The host is given this long to speak after a try it asked for.
    const SILENCE_MS: u32 = 3_000;
    /// Where a try is kept through a reset of the chip: RAMX that neither the USB buffers nor
    /// the loader's ring use, and that the start-up code does not clear.
    const KEPT: *mut u8 = 0x2002_0C00 as *mut u8;
    const KEPT_MARK: [u8; 4] = *b"LGT3";

    #[inline(never)]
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
    #[inline(never)]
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
    /// The processor stopped on an exception (`start.rs`): keeps why and where. The watchdog
    /// restarts the chip, and the start after it makes the record.
    #[unsafe(no_mangle)]
    extern "C" fn trapped(cause: u32, at: u32) -> ! {
        failures().trapped(cause, at, now());
        loop {
            core::hint::spin_loop();
        }
    }

    #[panic_handler]
    fn panic(info: &core::panic::PanicInfo<'_>) -> ! {
        failures().panicked(info.location().map_or(0, core::panic::Location::line));
        loop {
            core::hint::spin_loop();
        }
    }
}

#[cfg(target_arch = "riscv32")]
use image::serial;

#[cfg(not(target_arch = "riscv32"))]
fn main() {}
