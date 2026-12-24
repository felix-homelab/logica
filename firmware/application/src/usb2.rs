//! The CH569's USB 2 high-speed device: the control endpoint and one bulk pair, polled.
//!
//! This is the bootloader's USB 2 device (`firmware/bootloader/src/usb2.rs`, which runs on a
//! device) with the firmware's reply length; the descriptors and the control requests are the
//! bootloader's too, so a computer sees the same device before and after the firmware starts
//! and keeps the driver it has for it. Where the registers and bits come from is in the
//! bootloader's `PROVENANCE.md` and ours. Two copies are a debt, as for `ch569.rs`.

use core::ptr::{read_volatile, write_volatile};

use logica_dla_bootloader::usb::{BULK_BYTES, COMMAND_ENDPOINT, Control, EP0_BYTES, REPLY_ENDPOINT, control};
use logica_dla_firmware::commands::REPLY_BYTES;
use logica_dla_firmware::link::{Host, Seen};
use logica_dla_firmware::serial::Answer;

use crate::ch569::Reg;

const CTRL: Reg<u8> = Reg::at(0x4000_9000);
const INT_EN: Reg<u8> = Reg::at(0x4000_9002);
const DEV_AD: Reg<u8> = Reg::at(0x4000_9003);
const INT_FG: Reg<u8> = Reg::at(0x4000_900A);
const INT_ST: Reg<u8> = Reg::at(0x4000_900B);
const RX_LEN: Reg<u16> = Reg::at(0x4000_900C);
const UEP2_3_MOD: Reg<u8> = Reg::at(0x4000_9011);
const UEP0_RT_DMA: Reg<u32> = Reg::at(0x4000_9014);
const UEP2_RX_DMA: Reg<u32> = Reg::at(0x4000_901C);
const UEP2_TX_DMA: Reg<u32> = Reg::at(0x4000_9038);
const UEP0_MAX_LEN: Reg<u16> = Reg::at(0x4000_9050);
const UEP2_MAX_LEN: Reg<u16> = Reg::at(0x4000_9058);
const UEP0_T_LEN: Reg<u16> = Reg::at(0x4000_9070);
const UEP0_TX_CTRL: Reg<u8> = Reg::at(0x4000_9072);
const UEP0_RX_CTRL: Reg<u8> = Reg::at(0x4000_9073);
const UEP2_T_LEN: Reg<u16> = Reg::at(0x4000_9078);
const UEP2_TX_CTRL: Reg<u8> = Reg::at(0x4000_907A);
const UEP2_RX_CTRL: Reg<u8> = Reg::at(0x4000_907B);

/// High speed, pull-up on, "busy" answered while a transfer waits to be handled, DMA on.
const CTRL_DEVICE: u8 = 0x20 | 0x10 | 0x08 | 0x01;
/// "Clear all" and "reset the engine".
const CTRL_RESET: u8 = 0x04 | 0x02;
const FLAG_SETUP: u8 = 0x20;
const FLAG_TRANSFER: u8 = 0x02;
const FLAG_BUS_RESET: u8 = 0x01;
const STATUS_TOGGLE_OK: u8 = 0x40;
const STATUS_TOKEN: u8 = 0x30;
const STATUS_ENDPOINT: u8 = 0x0F;
const TOKEN_OUT: u8 = 0x00;
const TOKEN_IN: u8 = 0x20;
const EP2_RX_AND_TX: u8 = 0x08 | 0x04;
const ACK: u8 = 0x00;
const NAK: u8 = 0x02;
const STALL: u8 = 0x03;
const RESPONSE: u8 = 0x03;
const DATA1: u8 = 0x08;

// The packet sizes as the 16-bit registers take them: 64, 512 and 64.
#[allow(clippy::cast_possible_truncation)]
const EP0_PACKET: u16 = EP0_BYTES as u16;
#[allow(clippy::cast_possible_truncation)]
const BULK_PACKET: u16 = BULK_BYTES as u16;
#[allow(clippy::cast_possible_truncation)]
const REPLY_PACKET: u16 = REPLY_BYTES as u16;

// The chip's USB DMA only reaches RAMX, and the firmware has no other use for it yet: the three
// packet buffers are the first bytes of it.
const EP0_BUFFER: *mut u8 = 0x2002_0000 as *mut u8;
const COMMAND_BUFFER: *mut u8 = 0x2002_0040 as *mut u8;
const REPLY_BUFFER: *mut u8 = 0x2002_0240 as *mut u8;

/// The device's state between polls.
pub struct Usb2 {
    /// An address the host has set, taken over once the request is finished.
    pending_address: u8,
    configuration: u8,
    /// Whether the host has sent a request since the device was switched on.
    heard: bool,
    /// What the host has done to set the device up.
    host: Host,
}

impl Usb2 {
    /// Switches the device on. The host sees it from here.
    pub fn start() -> Self {
        CTRL.write(0);
        CTRL.write(CTRL_DEVICE);
        INT_EN.write(FLAG_SETUP | FLAG_TRANSFER | FLAG_BUS_RESET);
        UEP2_3_MOD.write(EP2_RX_AND_TX);
        UEP0_MAX_LEN.write(EP0_PACKET);
        UEP2_MAX_LEN.write(BULK_PACKET);
        UEP0_RT_DMA.write(EP0_BUFFER as u32);
        UEP2_RX_DMA.write(COMMAND_BUFFER as u32);
        UEP2_TX_DMA.write(REPLY_BUFFER as u32);
        let mut usb = Self { pending_address: 0, configuration: 0, heard: false, host: Host::default() };
        usb.bus_reset();
        usb
    }

    /// Takes the device off the bus: the host sees it unplugged.
    /// With `engine_reset` the block's engine is held in reset meanwhile. Without it the
    /// device did not come back on a DLA-32 Plus when it was started again: that way is
    /// kept only so that the experiment can be repeated.
    pub fn stop(self, engine_reset: bool) {
        INT_EN.write(0);
        CTRL.write(if engine_reset { CTRL_RESET } else { 0 });
        DEV_AD.write(0);
    }

    /// Whether the host has spoken to the device since it was switched on.
    pub fn heard(&self) -> bool {
        self.heard
    }

    /// What was seen since the last call; `spoken` when a command came.
    pub fn seen(&mut self, spoken: bool) -> Seen {
        let (tried, enumerated) = (self.host.take_tried(), self.host.enumerated());
        Seen { tried, enumerated, spoken, ..Seen::default() }
    }

    fn bus_reset(&mut self) {
        DEV_AD.write(0);
        self.pending_address = 0;
        self.configuration = 0;
        UEP0_T_LEN.write(0);
        UEP0_TX_CTRL.write(NAK);
        UEP0_RX_CTRL.write(ACK);
        UEP2_T_LEN.write(0);
        UEP2_TX_CTRL.write(NAK);
        UEP2_RX_CTRL.write(ACK);
    }

    /// Handles what has happened on the bus since the last call. `command` gets every packet
    /// that arrives on the command endpoint and says whether the reply it wrote is to be sent.
    pub fn poll(&mut self, command: impl FnOnce(&[u8], &mut [u8; REPLY_BYTES]) -> bool) {
        self.service(true, command);
    }

    /// As [`Usb2::poll`], but what arrives on the command endpoint is data for `take`, and it
    /// is taken only when `ready`: otherwise the packet waits in the chip, which answers
    /// "busy" to the host meanwhile.
    pub fn poll_data(&mut self, ready: bool, take: impl FnOnce(&[u8])) {
        self.service(ready, |packet, _| {
            take(packet);
            false
        });
    }

    /// Sends a reply that no command of this poll asked for: the end of a longer piece of work.
    pub fn reply(&mut self, fill: impl FnOnce(&mut [u8; REPLY_BYTES])) {
        // SAFETY: the reply buffer is RAMX set aside for this endpoint, and the chip does not
        // read it before the reply is released below.
        fill(unsafe { &mut *REPLY_BUFFER.cast::<[u8; REPLY_BYTES]>() });
        UEP2_T_LEN.write(REPLY_PACKET);
        UEP2_TX_CTRL.write((UEP2_TX_CTRL.read() & !RESPONSE) | ACK);
    }

    fn service(&mut self, ready: bool, command: impl FnOnce(&[u8], &mut [u8; REPLY_BYTES]) -> bool) {
        let flags = INT_FG.read();
        // Only a request counts: a block that was switched off without its engine reset
        // reported a bus reset with no host there (seen on a device).
        if flags & FLAG_SETUP != 0 {
            self.heard = true;
        }
        if flags & FLAG_BUS_RESET != 0 {
            self.bus_reset();
            self.host.reset();
            INT_FG.write(FLAG_BUS_RESET);
        }
        if flags & FLAG_SETUP != 0 {
            self.setup();
            INT_FG.write(FLAG_SETUP);
        }
        if flags & FLAG_TRANSFER != 0 {
            let status = INT_ST.read();
            let token = status & STATUS_TOKEN;
            match status & STATUS_ENDPOINT {
                0 => self.control_transfer(token),
                2 if token == TOKEN_OUT => {
                    if !ready {
                        return;
                    }
                    if status & STATUS_TOGGLE_OK != 0 {
                        Self::command_arrived(command);
                    }
                }
                2 if token == TOKEN_IN => {
                    // The reply has gone: the next one is the other data packet, when there is one.
                    UEP2_TX_CTRL.write(((UEP2_TX_CTRL.read() ^ DATA1) & !RESPONSE) | NAK);
                }
                _ => {}
            }
            INT_FG.write(FLAG_TRANSFER);
        }
    }

    fn setup(&mut self) {
        let mut packet = [0u8; 8];
        for (i, byte) in packet.iter_mut().enumerate() {
            // SAFETY: the control endpoint's buffer is 64 bytes of RAMX the chip has filled.
            *byte = unsafe { read_volatile(EP0_BUFFER.add(i)) };
        }
        self.host.request(&packet);
        let answer = match crate::serial().usb2(&packet) {
            Answer::Data(data) => Control::Data(data),
            Answer::Stall => Control::Stall,
            Answer::Other => control(&packet, self.configuration),
        };
        let mut length = 0;
        match answer {
            Control::Data(data) => {
                for (i, &byte) in data.iter().take(EP0_BYTES).enumerate() {
                    // SAFETY: at most 64 bytes into the 64-byte buffer.
                    unsafe { write_volatile(EP0_BUFFER.add(i), byte) };
                    length += 1;
                }
            }
            Control::SetAddress(address) => self.pending_address = address,
            Control::SetConfiguration(configuration) => self.configuration = configuration,
            Control::ClearHalt(COMMAND_ENDPOINT) => UEP2_RX_CTRL.write(ACK),
            Control::ClearHalt(REPLY_ENDPOINT) => UEP2_TX_CTRL.write(NAK),
            Control::ClearHalt(_) => {}
            Control::Stall => {
                UEP0_T_LEN.write(0);
                UEP0_TX_CTRL.write(STALL);
                UEP0_RX_CTRL.write(STALL);
                return;
            }
        }
        // The data or status stage that follows a setup packet starts with DATA1.
        UEP0_T_LEN.write(length);
        UEP0_TX_CTRL.write(ACK | DATA1);
        UEP0_RX_CTRL.write(ACK | DATA1);
    }

    fn control_transfer(&mut self, token: u8) {
        if token == TOKEN_IN && self.pending_address != 0 {
            DEV_AD.write(self.pending_address);
            self.pending_address = 0;
            self.host.addressed();
        }
        UEP0_T_LEN.write(0);
        UEP0_TX_CTRL.write(NAK);
        UEP0_RX_CTRL.write(ACK | DATA1);
    }

    fn command_arrived(command: impl FnOnce(&[u8], &mut [u8; REPLY_BYTES]) -> bool) {
        UEP2_RX_CTRL.write(UEP2_RX_CTRL.read() ^ DATA1);
        let length = usize::from(RX_LEN.read()).min(BULK_BYTES);
        // SAFETY: both buffers are RAMX set aside for this endpoint pair, 512 bytes each. The
        // chip answers "busy" until the transfer flag is cleared, so it does not write the
        // command buffer while the command is read, and it does not read the reply buffer
        // before the reply is released below.
        let (packet, reply) = unsafe {
            (
                core::slice::from_raw_parts(COMMAND_BUFFER, length),
                &mut *REPLY_BUFFER.cast::<[u8; REPLY_BYTES]>(),
            )
        };
        if command(packet, reply) {
            UEP2_T_LEN.write(REPLY_PACKET);
            UEP2_TX_CTRL.write((UEP2_TX_CTRL.read() & !RESPONSE) | ACK);
        }
    }
}
