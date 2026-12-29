//! The lines between the MCU and the FPGA, one at a time: for finding out on the bench which
//! MCU pin reaches which FPGA pin, before anything is sent over them.
//!
//! A line is tried by pulling it up or down with the MCU's own weak resistors, which cannot
//! fight anything that drives the line. Only the six lines that the MCU drives towards the
//! FPGA in every design can also be driven, and only while the FPGA has its supply. Pins that
//! do not go to the FPGA (USB, the flash with the FPGA image, the download pin) are refused.
//!
//! Which pins go to the FPGA is the open firmware project's list for the DLA-16 Plus
//! (`PROVENANCE.md`); on a DLA-32 Plus it is what this module is there to check.

/// A port of the CH569.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Port {
    A,
    B,
}

/// What the MCU does with a line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Mode {
    /// An input with no resistor.
    Float = 0,
    /// An input, pulled down weakly.
    PullDown = 1,
    /// An input, pulled up weakly.
    PullUp = 2,
    /// Driven low.
    DriveLow = 3,
    /// Driven high.
    DriveHigh = 4,
}

/// Why a line was not set; byte 3 of the refused reply.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Refusal {
    /// The command is too short, or names a port, pin or mode that does not exist.
    Malformed = 1,
    /// The pin is not a line to the FPGA, or not one the MCU may drive.
    NotALine = 2,
    /// A line is driven only while the FPGA has its supply.
    SupplyOff = 3,
}

/// The pins of port A that go to the FPGA: PA0 to PA6, PA9 to PA11 and PA16 to PA23.
pub const PORT_A_LINES: u32 = 0x00FF_0E7F;
/// The pins of port B that go to the FPGA: PB0 to PB23. PB24 is the supply's switch.
pub const PORT_B_LINES: u32 = 0x00FF_FFFF;
/// The lines of port A that the MCU drives towards the FPGA: PA9, PA10, PA11 and PA21.
pub const PORT_A_DRIVEN: u32 = (1 << 9) | (1 << 10) | (1 << 11) | (1 << 21);
/// The lines of port B that the MCU drives towards the FPGA: PB22 and PB23.
pub const PORT_B_DRIVEN: u32 = (1 << 22) | (1 << 23);

/// One line and what to do with it, as the command names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Setting {
    pub port: Port,
    pub pin: u8,
    pub mode: Mode,
}

impl Setting {
    /// Reads the three bytes of the command: port (0 A, 1 B), pin (0 to 31) and mode.
    pub fn parse(port: u8, pin: u8, mode: u8) -> Result<Self, Refusal> {
        let port = match port {
            0 => Port::A,
            1 => Port::B,
            _ => return Err(Refusal::Malformed),
        };
        let mode = match mode {
            0 => Mode::Float,
            1 => Mode::PullDown,
            2 => Mode::PullUp,
            3 => Mode::DriveLow,
            4 => Mode::DriveHigh,
            _ => return Err(Refusal::Malformed),
        };
        if pin > 31 {
            return Err(Refusal::Malformed);
        }
        Ok(Self { port, pin, mode })
    }

    /// The pin as a bit of its port.
    pub fn bit(&self) -> u32 {
        1 << self.pin
    }

    /// Whether the firmware may do this, with the FPGA's supply on or off.
    pub fn check(&self, supply_on: bool) -> Result<(), Refusal> {
        let (lines, driven) = match self.port {
            Port::A => (PORT_A_LINES, PORT_A_DRIVEN),
            Port::B => (PORT_B_LINES, PORT_B_DRIVEN),
        };
        let drives = matches!(self.mode, Mode::DriveLow | Mode::DriveHigh);
        let allowed = if drives { driven } else { lines };
        if allowed & self.bit() == 0 {
            return Err(Refusal::NotALine);
        }
        // Trial build: a line may be driven low while the FPGA has no supply, never high.
        if self.mode == Mode::DriveHigh && !supply_on {
            return Err(Refusal::SupplyOff);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setting(port: Port, pin: u8, mode: Mode) -> Setting {
        Setting { port, pin, mode }
    }

    #[test]
    fn the_command_bytes_name_a_port_a_pin_and_a_mode() {
        assert_eq!(Setting::parse(0, 9, 4), Ok(setting(Port::A, 9, Mode::DriveHigh)));
        assert_eq!(Setting::parse(1, 31, 0), Ok(setting(Port::B, 31, Mode::Float)));
        assert_eq!(Setting::parse(2, 0, 0), Err(Refusal::Malformed), "no port C");
        assert_eq!(Setting::parse(0, 32, 0), Err(Refusal::Malformed), "no pin 32");
        assert_eq!(Setting::parse(0, 0, 5), Err(Refusal::Malformed), "no mode 5");
    }

    #[test]
    fn every_line_to_the_fpga_can_be_pulled_with_the_supply_on_or_off() {
        for pin in (0..=6).chain(9..=11).chain(16..=23) {
            for mode in [Mode::Float, Mode::PullDown, Mode::PullUp] {
                assert_eq!(setting(Port::A, pin, mode).check(false), Ok(()), "PA{pin}");
                assert_eq!(setting(Port::A, pin, mode).check(true), Ok(()), "PA{pin}");
            }
        }
        for pin in 0..=23 {
            assert_eq!(setting(Port::B, pin, Mode::PullUp).check(false), Ok(()), "PB{pin}");
        }
    }

    #[test]
    fn pins_that_do_not_go_to_the_fpga_are_refused() {
        // PA7 and PA8, the flash with the FPGA image and the download pin (PA12 to PA15),
        // the top of port A, the supply's switch and the rest of port B
        for pin in [7, 8, 12, 13, 14, 15, 24, 31] {
            for mode in [Mode::Float, Mode::PullDown, Mode::PullUp, Mode::DriveLow, Mode::DriveHigh] {
                assert_eq!(setting(Port::A, pin, mode).check(true), Err(Refusal::NotALine), "PA{pin}");
            }
        }
        for pin in 24..=31 {
            assert_eq!(setting(Port::B, pin, Mode::PullUp).check(true), Err(Refusal::NotALine), "PB{pin}");
            assert_eq!(setting(Port::B, pin, Mode::DriveLow).check(true), Err(Refusal::NotALine), "PB{pin}");
        }
    }

    #[test]
    fn only_the_six_lines_towards_the_fpga_are_driven() {
        let driven =
            [(Port::A, 9), (Port::A, 10), (Port::A, 11), (Port::A, 21), (Port::B, 22), (Port::B, 23)];
        for port in [Port::A, Port::B] {
            for pin in 0..32 {
                let expected = if driven.contains(&(port, pin)) { Ok(()) } else { Err(Refusal::NotALine) };
                assert_eq!(setting(port, pin, Mode::DriveHigh).check(true), expected, "{port:?}{pin}");
                assert_eq!(setting(port, pin, Mode::DriveLow).check(true), expected, "{port:?}{pin}");
            }
        }
        // the lines the FPGA drives (PA6, PA18, PA19, PA23) are among those never driven
        assert_eq!(setting(Port::A, 18, Mode::DriveLow).check(true), Err(Refusal::NotALine));
    }

    #[test]
    fn nothing_is_driven_into_an_fpga_without_supply() {
        assert_eq!(setting(Port::A, 9, Mode::DriveHigh).check(false), Err(Refusal::SupplyOff));
        assert_eq!(setting(Port::B, 23, Mode::DriveHigh).check(false), Err(Refusal::SupplyOff));
        assert_eq!(setting(Port::B, 23, Mode::DriveLow).check(false), Ok(()), "trial build");
        assert_eq!(setting(Port::A, 9, Mode::PullUp).check(false), Ok(()), "a pull is too weak to matter");
    }
}
