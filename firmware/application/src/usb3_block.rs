//! The CH569's USB 3 block, as far as a first try of the link needs it: switching it on and
//! off, and doing what the link asks of firmware while it trains. Polled; the block's two
//! interrupts stay off in the interrupt controller.
//!
//! WCH does not document the block. Where the registers are, what is written to start and
//! stop it and what each flag asks for are the facts collected in `firmware/usb3-research.md`
//! (sections 1 and 3) from Apache-2.0 and MIT example code; the code is written new from that
//! note. Nothing answers on any endpoint: this is the link only.

use core::ptr::{read_volatile, write_volatile};

use logica_dla_firmware::usb3::{
    ADDRESSED, CONFIGURED, DESCRIPTOR_EVENT, HOST_PRESENT, LINK_DISABLED, LINK_READY, REQUEST_EVENT, SET_UP,
    STAYED_BUSY, TRIED, Trial, USB_STATUS_EVENT,
};
use logica_dla_firmware::usb3_control::{Control, EP0_BYTES, control};

use crate::ch569::{Reg, TICKS_PER_MS, feed_watchdog, now, ticks_since, wait_ms};

const fn register(offset: usize) -> Reg<u32> {
    Reg::at(0x4000_8000 + offset)
}

const LINK_CFG: Reg<u32> = register(0x00);
const LINK_CTRL: Reg<u32> = register(0x04);
const LINK_INT_CTRL: Reg<u32> = register(0x08);
const LINK_INT_FLAG: Reg<u32> = register(0x0C);
const LINK_STATUS: Reg<u32> = register(0x10);
const USB_CONTROL: Reg<u32> = register(0x20);
const USB_STATUS: Reg<u32> = register(0x24);
const USB_FC_CTRL: Reg<u32> = register(0x44);
const LMP_TX_DATA0: Reg<u32> = register(0x48);
const LMP_TX_DATA1: Reg<u32> = register(0x4C);
const LMP_TX_DATA2: Reg<u32> = register(0x50);
const LMP_RX_DATA0: Reg<u32> = register(0x58);
const UEP_CFG: Reg<u32> = register(0x70);
const UEP0_DMA: Reg<u32> = register(0x74);
const UEP0_RX_CTRL: Reg<u32> = register(0x78);
const UEP0_TX_CTRL: Reg<u32> = register(0x7C);

/// The buffer of endpoint 0 in RAMX, 512 bytes between the USB 2 buffers and the loader's
/// ring, for both directions.
const EP0_BUFFER: u32 = 0x2002_0800;

/// Endpoint 0's control registers take whole values: acknowledge one packet, send one packet
/// (its length is added), stall.
const EP0_TAKE_ONE: u32 = 0x0401_0000;
const EP0_SEND_ONE: u32 = 0x1401_0000;
const EP0_STALL: u32 = 0x0801_0000;
/// "Ready" for endpoint 0: the host may go on with the request.
const EP0_READY: u32 = 0x41;
const EP0_IS_SETUP: u32 = 1 << 30;
const EP0_IS_STATUS: u32 = 1 << 29;
const USB_DIRECTION_IN: u32 = 1 << 12;
const USB_ENDPOINT: u32 = 7 << 8;

/// What the control endpoint remembers between the stages of a request.
#[derive(Default)]
struct Ep0 {
    configuration: u8,
    /// An address the host has set, taken over when the request is finished.
    pending_address: Option<u8>,
}

/// Handles one event on endpoint 0 (`usb3-research.md`, section 4). Every answer is one
/// packet: nothing this device says is longer than 512 bytes.
fn endpoint0(state: &mut Ep0, in_taken: bool, trial: &mut Trial, mut note: impl FnMut(&mut Trial, u8)) {
    if in_taken {
        // the data has gone: take the host's status stage
        USB_FC_CTRL.write(EP0_READY);
        UEP0_RX_CTRL.write(EP0_TAKE_ONE);
        UEP0_TX_CTRL.write(EP0_SEND_ONE);
        return;
    }
    let event = UEP0_RX_CTRL.read();
    if event & EP0_IS_SETUP != 0 {
        let mut setup = [0u8; 8];
        for (index, byte) in setup.iter_mut().enumerate() {
            // SAFETY: the endpoint's buffer, which the block has filled.
            *byte = unsafe { read_volatile((EP0_BUFFER as *const u8).add(index)) };
        }
        UEP0_RX_CTRL.write(0);
        let kind = if setup[0] & 0x60 == 0 && setup[1] == 6 {
            REQUEST_EVENT | DESCRIPTOR_EVENT | (setup[3] & 0x3F)
        } else {
            REQUEST_EVENT | (setup[1] & 0x3F)
        };
        note(trial, kind);
        match control(&setup, state.configuration) {
            Control::Data(data) => {
                let data = &data[..data.len().min(EP0_BYTES)];
                for (index, &byte) in data.iter().enumerate() {
                    // SAFETY: at most 512 bytes into the 512-byte buffer.
                    unsafe { write_volatile((EP0_BUFFER as *mut u8).add(index), byte) };
                }
                USB_FC_CTRL.write(EP0_READY);
                UEP0_TX_CTRL.write(EP0_SEND_ONE | u32::try_from(data.len()).unwrap_or(0));
                return;
            }
            Control::Stall => {
                USB_FC_CTRL.write(EP0_READY);
                if setup[0] & 0x80 != 0 {
                    UEP0_TX_CTRL.write(EP0_STALL);
                } else {
                    UEP0_RX_CTRL.write(EP0_STALL);
                }
                return;
            }
            Control::SetAddress(address) => state.pending_address = Some(address),
            Control::SetConfiguration(value) => {
                state.configuration = value;
                if value != 0 {
                    trial.ended |= SET_UP;
                }
            }
            Control::ClearHalt(_) | Control::Acknowledge | Control::TakeData => {}
        }
        // no data, or data from the host: one arming takes whichever comes
        USB_FC_CTRL.write(EP0_READY);
        UEP0_RX_CTRL.write(EP0_TAKE_ONE);
    } else if event & EP0_IS_STATUS != 0 {
        if let Some(address) = state.pending_address.take() {
            USB_CONTROL.write((USB_CONTROL.read() & 0x00FF_FFFF) | (u32::from(address) << 24));
            trial.ended |= ADDRESSED;
        }
        UEP0_RX_CTRL.write(0);
        UEP0_TX_CTRL.write(0);
    } else {
        // data from the host: now its status stage
        USB_FC_CTRL.write(EP0_READY);
        UEP0_RX_CTRL.write(EP0_TAKE_ONE);
    }
}

// Link flags, by bit.
const READY: u32 = 1 << 0;
const INACTIVE: u32 = 1 << 2;
const DISABLED: u32 = 1 << 3;
const GO_U3: u32 = 1 << 4;
const GO_U2: u32 = 1 << 5;
const GO_U1: u32 = 1 << 6;
const TERMINATION: u32 = 1 << 10;
const EQUALISATION: u32 = 1 << 11;
const LEAVE_LOW_POWER: u32 = 1 << 12;
const WARM_RESET: u32 = 1 << 13;
const HOT_RESET: u32 = 1 << 15;
const RECEIVER_DETECT: u32 = 1 << 20;
/// The flags the examples enable.
const LINK_ENABLES: u32 = 0x0010_BC7D;

const STATUS_PARTNER_PRESENT: u32 = 1 << 0;
const STATUS_WARM_RESET: u32 = 1 << 1;
const STATUS_BUSY: u32 = 1 << 2;
const CTRL_POLLING: u32 = 1 << 12;
const CTRL_WARM_RESET: u32 = 1 << 8;

const USB_TRANSACTION: u32 = 1 << 0;
const USB_LINK_PACKET: u32 = 1 << 1;
const USB_TIMESTAMP: u32 = 1 << 3;

/// The block is given this long to finish a change of its power state.
const BUSY_MS: u32 = 50;

/// Waits for the block not to be busy. `false` when it stays busy.
fn settled() -> bool {
    let started = now();
    while LINK_STATUS.read() & STATUS_BUSY != 0 {
        if ticks_since(started) > BUSY_MS * TICKS_PER_MS {
            return false;
        }
    }
    true
}

/// Sets the PHY's power state, 0 to 3.
fn power(state: u32, trial: &mut Trial) {
    if !settled() {
        trial.ended |= STAYED_BUSY;
    }
    LINK_CTRL.write((LINK_CTRL.read() & !3) | state);
}

fn start(trial: &mut Trial, enumerate: bool) {
    LINK_CFG.write(0x140);
    LINK_CTRL.write(0x12);
    if !settled() {
        trial.ended |= STAYED_BUSY;
    }
    for endpoint in 0..8 {
        register(0x78 + 16 * endpoint).write(0);
        register(0x7C + 16 * endpoint).write(0);
    }
    USB_STATUS.write(0x13);
    USB_CONTROL.write(0x0003_0021);
    // endpoint 0 both ways, or nothing
    UEP_CFG.write(if enumerate { 0x0101 } else { 0 });
    UEP0_DMA.write(EP0_BUFFER);
    LINK_CFG.write(LINK_CFG.read() | 0x2);
    LINK_INT_CTRL.write(LINK_ENABLES);
    LINK_CTRL.write(0x2);
}

fn stop(trial: &mut Trial) {
    power(2, trial);
    LINK_CFG.write(0x28);
    LINK_CTRL.write(0x13);
    LINK_INT_CTRL.write(0);
    USB_CONTROL.write(0x6);
}

/// Switches the block on, serves the link for `milliseconds` and switches the block off. The
/// USB 2 device must be off meanwhile. With `enumerate` the control endpoint answers too, and
/// only the link's larger events and each kind of request are noted.
pub fn try_link(milliseconds: u32, enumerate: bool) -> Trial {
    const LARGER: u32 = READY | INACTIVE | DISABLED | WARM_RESET | HOT_RESET;
    let mut trial = Trial::new();
    let mut ep0 = Ep0::default();
    let mut requests_seen = [false; 128];
    let mut capability_due = false;
    let mut status_seen = 0;
    start(&mut trial, enumerate);
    let started = now();
    loop {
        feed_watchdog();
        let ms = ticks_since(started) / TICKS_PER_MS;
        if ms >= milliseconds || trial.ended & LINK_DISABLED != 0 {
            break;
        }
        let flags = LINK_INT_FLAG.read();
        if flags != 0 {
            let noted = if enumerate { flags & LARGER } else { flags };
            for bit in 0..32u8 {
                if noted & (1 << bit) != 0 {
                    trial.note(bit, ms);
                }
            }
        }
        if flags & RECEIVER_DETECT != 0 {
            LINK_INT_FLAG.write(RECEIVER_DETECT);
            power(2, &mut trial);
        }
        if flags & TERMINATION != 0 {
            LINK_INT_FLAG.write(TERMINATION);
            if LINK_STATUS.read() & STATUS_PARTNER_PRESENT != 0 {
                trial.ended |= HOST_PRESENT;
                power(2, &mut trial);
                LINK_CTRL.write(LINK_CTRL.read() | CTRL_POLLING);
            } else {
                // the partner went away: off and on again
                LINK_INT_CTRL.write(0);
                wait_ms(2);
                stop(&mut trial);
                wait_ms(20);
                start(&mut trial, enumerate);
            }
        }
        if flags & EQUALISATION != 0 {
            capability_due = true;
            LINK_INT_FLAG.write(EQUALISATION);
            power(0, &mut trial);
        }
        if flags & READY != 0 {
            LINK_INT_FLAG.write(READY);
            if capability_due {
                capability_due = false;
                // the port capability packet a device owes once the link is up
                LMP_TX_DATA0.write(0x280);
                LMP_TX_DATA1.write(0x0002_0004);
                LMP_TX_DATA2.write(0);
            }
            trial.ended |= LINK_READY;
        }
        if flags & INACTIVE != 0 {
            LINK_INT_FLAG.write(INACTIVE);
            power(2, &mut trial);
        }
        if flags & DISABLED != 0 {
            LINK_INT_FLAG.write(DISABLED);
            trial.ended |= LINK_DISABLED;
        }
        if flags & GO_U1 != 0 {
            power(1, &mut trial);
            LINK_INT_FLAG.write(GO_U1);
        }
        if flags & (GO_U2 | GO_U3) != 0 {
            power(2, &mut trial);
            LINK_INT_FLAG.write(flags & (GO_U2 | GO_U3));
        }
        if flags & LEAVE_LOW_POWER != 0 {
            LINK_CFG.write(0x142);
            power(0, &mut trial);
            LINK_INT_FLAG.write(LEAVE_LOW_POWER);
        }
        if flags & WARM_RESET != 0 {
            LINK_INT_FLAG.write(WARM_RESET);
            power(2, &mut trial);
            stop(&mut trial);
            wait_ms(20);
            start(&mut trial, enumerate);
            LINK_CTRL.write(LINK_CTRL.read() | CTRL_WARM_RESET);
            let waiting = now();
            while LINK_STATUS.read() & STATUS_WARM_RESET != 0 && ticks_since(waiting) < 200 * TICKS_PER_MS {
                feed_watchdog();
            }
            LINK_CTRL.write(LINK_CTRL.read() & !CTRL_WARM_RESET);
            ep0 = Ep0::default();
        }
        if flags & HOT_RESET != 0 {
            USB_CONTROL.write(USB_CONTROL.read() | (1 << 31));
            LINK_INT_FLAG.write(HOT_RESET);
            for endpoint in 0..8 {
                register(0x78 + 16 * endpoint).write(0);
                register(0x7C + 16 * endpoint).write(0);
            }
            USB_CONTROL.write(USB_CONTROL.read() & 0x00FF_FFFF);
            LINK_CTRL.write(LINK_CTRL.read() & !(1 << 16));
            ep0 = Ep0::default();
        }
        // What this code has no answer for is cleared, so that it is noted once.
        let rest = flags
            & !(RECEIVER_DETECT
                | TERMINATION
                | EQUALISATION
                | READY
                | INACTIVE
                | DISABLED
                | GO_U1
                | GO_U2
                | GO_U3
                | LEAVE_LOW_POWER
                | WARM_RESET
                | HOT_RESET);
        if rest != 0 {
            LINK_INT_FLAG.write(rest);
        }

        let status = USB_STATUS.read();
        let new = status & 0xFF & !status_seen;
        if new != 0 && !enumerate {
            for bit in 0..8u8 {
                if new & (1 << bit) != 0 {
                    trial.note(USB_STATUS_EVENT | bit, ms);
                }
            }
            status_seen |= new;
        }
        if status & USB_LINK_PACKET != 0 {
            // a port configuration packet is answered with its response
            if LMP_RX_DATA0.read() & 0x1E0 == 0xA0 {
                LMP_TX_DATA0.write(0x2C0);
                LMP_TX_DATA1.write(0);
                LMP_TX_DATA2.write(0);
                trial.ended |= CONFIGURED;
            }
            USB_STATUS.write(USB_LINK_PACKET);
        }
        if status & USB_TIMESTAMP != 0 {
            USB_STATUS.write(USB_TIMESTAMP);
        }
        if enumerate && status & USB_TRANSACTION != 0 {
            if status & USB_ENDPOINT == 0 {
                endpoint0(&mut ep0, status & USB_DIRECTION_IN != 0, &mut trial, |trial, kind| {
                    let seen = &mut requests_seen[usize::from(kind & 0x7F)];
                    if !*seen {
                        *seen = true;
                        trial.note(kind, ms);
                    }
                });
            }
            USB_STATUS.write(USB_TRANSACTION);
        }
    }
    trial.link_status = LINK_STATUS.read();
    trial.link_cfg = LINK_CFG.read();
    stop(&mut trial);
    trial.ended |= TRIED;
    trial
}
