//! The FPGA's supply. The MCU switches it, and the FPGA fetches its image from the flash U38
//! by itself every time it gets power, in about 1.85 s (measured on a DLA-32 Plus with
//! FNIRSI's firmware, `devices/fnirsi-dla/bench/nucleo.md`, "Who loads the FPGA"). So switching
//! the supply off and on is how the firmware makes the FPGA load its image anew, and without
//! supply the FPGA's JTAG port does not answer.

use crate::Hardware;

/// How long the supply stays off before it is switched on again. Not measured: long enough,
/// we take it, for the supply to fall so far that the FPGA forgets its design.
pub const OFF_MS: u32 = 200;

/// How long the FPGA waits for its first supply after the chip starts. After plugging in, 25 of
/// the 32 inputs can stay high (#449), and what decides it is the state the lines are in when the
/// supply comes; this lets them settle first. A draft's value, to be set by the measurement.
pub const FIRST_OFF_MS: u32 = 3_000;

/// The supply as the firmware left it. After a reset of the chip it is off.
#[derive(Debug, Default)]
pub struct Fpga {
    on: bool,
    /// An image was loaded over USB, for which the flash was sent to sleep: it is woken
    /// before the FPGA gets its supply the next time, so that the FPGA finds its image there.
    flash_asleep: bool,
    /// A design started since the last look ([`Fpga::take_started`]).
    started: bool,
}

/// A flash that was woken is given this long before the FPGA asks it for the image.
pub const WAKE_MS: u32 = 1;

impl Fpga {
    pub const fn new() -> Self {
        Self { on: false, flash_asleep: false, started: false }
    }

    /// Whether the firmware has the supply switched on.
    pub fn is_on(&self) -> bool {
        self.on
    }

    /// Switches the supply. Switching it to what it is already does nothing, so an FPGA that
    /// runs keeps its design.
    pub fn switch<H: Hardware>(&mut self, hardware: &mut H, on: bool) {
        if self.on != on {
            if on && self.flash_asleep {
                self.wake_flash(hardware);
            }
            hardware.set_fpga_supply(on);
            self.on = on;
            self.started = on;
        }
    }

    /// Switches the supply off, waits, and switches it on while the chip listens on the bus
    /// between the FPGA and its flash.
    pub fn restart_and_listen<H: Hardware>(&mut self, hardware: &mut H, heard: &mut crate::bus::Heard) {
        self.switch(hardware, false);
        hardware.wait_ms(OFF_MS);
        hardware.listen_while_fpga_starts(heard);
        (self.on, self.started) = (true, true);
    }

    /// Whether the FPGA has started a design since the last call: it got its supply, or an
    /// image was loaded.
    pub fn take_started(&mut self) -> bool {
        core::mem::take(&mut self.started)
    }

    /// Wakes the flash from deep power-down; a flash that is awake ignores it. Only while
    /// the FPGA has no supply: with supply the bus is the FPGA's.
    pub fn wake_flash<H: Hardware>(&mut self, hardware: &mut H) {
        hardware.flash_exchange(&[crate::bus::RELEASE], &mut []);
        hardware.wait_ms(WAKE_MS);
        self.flash_asleep = false;
    }

    /// Before a restart of the chip: takes the supply away and wakes the flash, which a load over
    /// USB leaves asleep. The bootloader writes that flash and does not wake it; a flash that
    /// sleeps ignores every write.
    pub fn leave<H: Hardware>(&mut self, hardware: &mut H) {
        self.switch(hardware, false);
        // the flash's bus is the FPGA's until its supply has gone
        hardware.wait_ms(OFF_MS);
        self.wake_flash(hardware);
    }

    /// Notes that the chip loaded an image over USB: it switched the supply on by itself
    /// and left the flash asleep.
    pub fn was_loaded(&mut self) {
        (self.on, self.started) = (true, true);
        self.flash_asleep = true;
    }

    /// Switches the supply off and on again, whatever it was: the FPGA loads its image anew.
    pub fn reload<H: Hardware>(&mut self, hardware: &mut H) {
        self.switch(hardware, false);
        hardware.wait_ms(OFF_MS);
        self.switch(hardware, true);
    }
}
