//! The FPGA's supply. The MCU switches it, and the FPGA fetches its image from the flash U38
//! by itself every time it gets power, in about 1.85 s (measured on a DLA-32 Plus with
//! FNIRSI's firmware, `devices/fnirsi-dla/bench/nucleo.md`, "Who loads the FPGA"). So switching
//! the supply off and on is how the firmware makes the FPGA load its image anew, and without
//! supply the FPGA's JTAG port does not answer.

use crate::Hardware;

/// How long the supply stays off before it is switched on again. Not measured: long enough,
/// we take it, for the supply to fall so far that the FPGA forgets its design.
pub const OFF_MS: u32 = 200;

/// The supply as the firmware left it. After a reset of the chip it is off.
#[derive(Debug, Default)]
pub struct Fpga {
    on: bool,
}

impl Fpga {
    pub const fn new() -> Self {
        Self { on: false }
    }

    /// Whether the firmware has the supply switched on.
    pub fn is_on(&self) -> bool {
        self.on
    }

    /// Switches the supply. Switching it to what it is already does nothing, so an FPGA that
    /// runs keeps its design.
    pub fn switch<H: Hardware>(&mut self, hardware: &mut H, on: bool) {
        if self.on != on {
            hardware.set_fpga_supply(on);
            self.on = on;
        }
    }

    /// Switches the supply off, waits, and switches it on while the chip listens on the bus
    /// between the FPGA and its flash.
    pub fn restart_and_listen<H: Hardware>(&mut self, hardware: &mut H, heard: &mut crate::bus::Heard) {
        self.switch(hardware, false);
        hardware.wait_ms(OFF_MS);
        hardware.listen_while_fpga_starts(heard);
        self.on = true;
    }

    /// Switches the supply off and on again, whatever it was: the FPGA loads its image anew.
    pub fn reload<H: Hardware>(&mut self, hardware: &mut H) {
        self.switch(hardware, false);
        hardware.wait_ms(OFF_MS);
        self.switch(hardware, true);
    }
}
