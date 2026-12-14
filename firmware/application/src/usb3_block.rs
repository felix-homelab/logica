//! The CH569's USB 3 block, as far as a first try of the link needs it: switching it on and
//! off, and doing what the link asks of firmware while it trains. Polled; the block's two
//! interrupts stay off in the interrupt controller.
//!
//! WCH does not document the block. Where the registers are, what is written to start and
//! stop it and what each flag asks for are the facts collected in `firmware/usb3-research.md`
//! (sections 1 and 3) from Apache-2.0 and MIT example code; the code is written new from that
//! note. Nothing answers on any endpoint: this is the link only.

use logica_dla_firmware::usb3::{
    CONFIGURED, HOST_PRESENT, LINK_DISABLED, LINK_READY, STAYED_BUSY, TRIED, Trial, USB_STATUS_EVENT,
};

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
const LMP_TX_DATA0: Reg<u32> = register(0x48);
const LMP_TX_DATA1: Reg<u32> = register(0x4C);
const LMP_TX_DATA2: Reg<u32> = register(0x50);
const LMP_RX_DATA0: Reg<u32> = register(0x58);
const UEP_CFG: Reg<u32> = register(0x70);
const UEP0_DMA: Reg<u32> = register(0x74);

/// A buffer for endpoint 0 in RAMX, between the USB 2 buffers and the loader's ring. The
/// endpoint is not enabled; the address is set so that the block has a place that is ours.
const EP0_BUFFER: u32 = 0x2002_0800;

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

fn start(trial: &mut Trial) {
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
    UEP_CFG.write(0);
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
/// USB 2 device must be off meanwhile.
pub fn try_link(milliseconds: u32) -> Trial {
    let mut trial = Trial::new();
    let mut capability_due = false;
    let mut status_seen = 0;
    start(&mut trial);
    let started = now();
    loop {
        feed_watchdog();
        let ms = ticks_since(started) / TICKS_PER_MS;
        if ms >= milliseconds || trial.ended & LINK_DISABLED != 0 {
            break;
        }
        let flags = LINK_INT_FLAG.read();
        if flags != 0 {
            for bit in 0..32u8 {
                if flags & (1 << bit) != 0 {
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
                start(&mut trial);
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
            start(&mut trial);
            LINK_CTRL.write(LINK_CTRL.read() | CTRL_WARM_RESET);
            let waiting = now();
            while LINK_STATUS.read() & STATUS_WARM_RESET != 0 && ticks_since(waiting) < 200 * TICKS_PER_MS {
                feed_watchdog();
            }
            LINK_CTRL.write(LINK_CTRL.read() & !CTRL_WARM_RESET);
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
        if new != 0 {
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
        // A transaction (the host's first request) is noted and left: no endpoint answers.
        let _ = USB_TRANSACTION;
    }
    trial.link_status = LINK_STATUS.read();
    trial.link_cfg = LINK_CFG.read();
    stop(&mut trial);
    trial.ended |= TRIED;
    trial
}
