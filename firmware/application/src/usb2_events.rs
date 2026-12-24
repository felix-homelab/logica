//! The order in which the USB 2 block's events are handled, and the control endpoint's answers.
//!
//! The block has one flag for "a transfer has ended" and one for "a request has come" (SETUP).
//! It answers "busy" while an ended transfer waits to be handled, but a device may not refuse a
//! request, so one can come on top of it. When the loop was away for some milliseconds, both
//! wait: the end of the last request's transfer, and the next request. The transfer is the older
//! one, and handling it makes the control endpoint quiet. Handled second, it would take away the
//! answer that was just prepared: the computer would hear "busy" until it gives the request up,
//! which takes seconds.
//!
//! So what has ended comes first, then a bus reset, then the request, whose answer nothing touches
//! any more. That is also right for a transfer that ended after the request came: the
//! endpoint is made quiet and then given the answer.
//!
//! The registers are behind [`Block`]: `usb2.rs` runs this on the chip, the tests on a stand-in
//! with a computer behind it.

use logica_dla_bootloader::usb::{Control, control};

use crate::link::Host;
use crate::serial::{Answer, Serial};

/// `USB_INT_FG`: what has happened. Writing a flag clears it.
pub const FLAG_SETUP: u8 = 0x20;
pub const FLAG_TRANSFER: u8 = 0x02;
pub const FLAG_BUS_RESET: u8 = 0x01;
/// `USB_INT_ST`: the transfer that has ended.
const STATUS_TOGGLE_OK: u8 = 0x40;
const STATUS_TOKEN: u8 = 0x30;
const STATUS_ENDPOINT: u8 = 0x0F;
const TOKEN_OUT: u8 = 0x00;
const TOKEN_IN: u8 = 0x20;
/// An endpoint's answer to the host, and which of the two data packets is next.
pub const ACK: u8 = 0x00;
pub const NAK: u8 = 0x02;
pub const STALL: u8 = 0x03;
pub const DATA1: u8 = 0x08;

/// The registers and buffers of the block that the handling of events touches.
pub trait Block {
    /// `USB_INT_FG`, and the write that clears one of its flags.
    fn flags(&mut self) -> u8;
    fn clear(&mut self, flag: u8);
    /// `USB_INT_ST`.
    fn status(&mut self) -> u8;
    /// Address 0 and every endpoint as after a bus reset.
    fn reset(&mut self);
    fn set_address(&mut self, address: u8);
    /// The control endpoint's buffer: the request in it, and the answer put there. Gives how many
    /// bytes fit.
    fn request(&mut self) -> [u8; 8];
    fn put(&mut self, answer: &[u8]) -> u16;
    /// The control endpoint: the bytes to send, and its answers to IN and OUT.
    fn set_control(&mut self, length: u16, to_host: u8, from_host: u8);
    /// The host has taken the reply: the reply endpoint is quiet, the other data packet is next.
    fn reply_taken(&mut self);
    /// The host has cleared a halt of this endpoint: its data packets start again.
    fn clear_halt(&mut self, endpoint: u8);
}

/// The device's state between two looks at the block.
#[derive(Debug, Default)]
pub struct Device {
    /// An address the host has set, taken over once the request is finished.
    pending_address: u8,
    configuration: u8,
    /// Whether the host has sent a request since the device was switched on.
    pub heard: bool,
    /// What the host has done to set the device up.
    pub host: Host,
}

impl Device {
    /// Handles what has happened since the last call, the oldest first. `command` takes the packet
    /// that arrived on the command endpoint. Unless `ready`, that packet stays where it is.
    pub fn service<B: Block>(
        &mut self,
        block: &mut B,
        serial: &'static Serial,
        ready: bool,
        command: impl FnOnce(&mut B),
    ) {
        let flags = block.flags();
        if flags & FLAG_TRANSFER != 0 && self.transfer(block, ready, command) {
            block.clear(FLAG_TRANSFER);
        }
        if flags & FLAG_BUS_RESET != 0 {
            block.reset();
            (self.pending_address, self.configuration) = (0, 0);
            self.host.reset();
            block.clear(FLAG_BUS_RESET);
        }
        if flags & FLAG_SETUP != 0 {
            // Only a request counts: a block that was switched off without its engine reset
            // reported a bus reset with no host there (seen on a device).
            self.heard = true;
            self.setup(block, serial);
            block.clear(FLAG_SETUP);
        }
    }

    /// Handles a transfer that has ended. Returns whether it is done with.
    fn transfer<B: Block>(&mut self, block: &mut B, ready: bool, command: impl FnOnce(&mut B)) -> bool {
        let status = block.status();
        let token = status & STATUS_TOKEN;
        match status & STATUS_ENDPOINT {
            0 => {
                if token == TOKEN_IN && self.pending_address != 0 {
                    block.set_address(self.pending_address);
                    self.pending_address = 0;
                    self.host.addressed();
                }
                block.set_control(0, NAK, ACK | DATA1);
            }
            2 if token == TOKEN_OUT => {
                if !ready {
                    return false;
                }
                if status & STATUS_TOGGLE_OK != 0 {
                    command(block);
                }
            }
            2 if token == TOKEN_IN => block.reply_taken(),
            _ => {}
        }
        true
    }

    fn setup(&mut self, block: &mut impl Block, serial: &'static Serial) {
        let packet = block.request();
        self.host.request(&packet);
        let answer = match serial.usb2(&packet) {
            Answer::Data(data) => Control::Data(data),
            Answer::Stall => Control::Stall,
            Answer::Other => control(&packet, self.configuration),
        };
        let mut length = 0;
        match answer {
            Control::Data(data) => length = block.put(data),
            Control::SetAddress(address) => self.pending_address = address,
            Control::SetConfiguration(configuration) => self.configuration = configuration,
            Control::ClearHalt(endpoint) => block.clear_halt(endpoint),
            Control::Stall => return block.set_control(0, STALL, STALL),
        }
        // The data or status stage that follows a setup packet starts with DATA1.
        block.set_control(length, ACK | DATA1, ACK | DATA1);
    }
}

#[cfg(test)]
mod tests;
