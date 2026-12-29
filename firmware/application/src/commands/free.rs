//! Frees the inputs once after the FPGA's first start (issue #449).
//!
//! An input pin that is high when the FPGA's supply comes on stays high afterwards, whatever its
//! wire does, and a fast signal on it is not seen. While no design drives the threshold, all
//! input pins rest high, so that is their state after plugging in. What frees them, found on the
//! bench: the highest threshold the design can set, which pulls the pins low, and the FPGA's
//! supply off and on while it holds.
//!
//! So the first design that answers after plugging in gets a start frame with that threshold.
//! Such a frame alone captures nothing: sampling begins with the first credit, and none is given.
//! After [`HIGH_MS`] the supply goes off and on, and the design starts as it always did, with its
//! own threshold. It happens once, and once more if the firmware itself reloads a silent design.
//! Describe says "starting" until then.

use super::health::Answer;
use super::watch::{CFG, ask, send};
use super::{Commands, HSPI};
use crate::Hardware;
use crate::fpga::OFF_MS;
use crate::hspi::START_FRAME;

/// How long the highest threshold is held before the supply goes off. The threshold takes up to
/// 39 ms to settle. On the bench 20 ms were enough, and 50 ms without the supply, which is off
/// for [`OFF_MS`].
pub const HIGH_MS: u32 = 200;
/// The design is not asked before this: the FPGA loads its image for about 1.9 s.
pub const FIRST_ASK_MS: u32 = 1_800;
/// How long after an answer that did not come the design is asked again. Each such question
/// keeps the loop for about 12 ms.
pub const ASK_AGAIN_MS: u32 = 100;
/// A design that has not answered by now is left to the check for a silent one (`health.rs`).
pub const GIVE_UP_MS: u32 = 3_500;
/// The start frame: no divide and no channels of its own, and the threshold at duty 0, sign 0.
pub const HIGHEST_THRESHOLD: [u32; 2] = [0, 0];

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(super) enum Free {
    /// Nothing to do, or done.
    #[default]
    Done,
    /// Waits for the design; asks it when this many milliseconds have passed.
    Waits(u32),
    /// The highest threshold is set, for this long yet.
    High(u32),
}

impl Commands {
    /// The inputs are to be freed when the design has started. For the chip's start.
    pub fn free_the_inputs(&mut self) {
        self.health.frees = true;
        self.health.free = Free::Waits(FIRST_ASK_MS);
    }

    /// Lets time pass for it. Returns whether nothing else is to be sent to the design now.
    pub(super) fn inputs_pass<H: Hardware>(&mut self, hardware: &mut H, passed_ms: u32) -> bool {
        match self.health.free {
            Free::Done => false,
            Free::Waits(_) if self.hspi.is_some() || !self.fpga.is_on() => false,
            Free::Waits(left) => {
                let left = left.saturating_sub(passed_ms);
                self.health.free = Free::Waits(left);
                // the design is asked only while a computer is there, as everywhere
                if !self.watch.has_host() {
                    return false;
                }
                self.health.on_ms = self.health.on_ms.saturating_add(passed_ms);
                if left == 0 && !self.watch.setting_up() {
                    self.health.free = self.raise_the_threshold(hardware);
                }
                self.health.free != Free::Done
            }
            Free::High(left) => {
                let left = left.saturating_sub(passed_ms);
                self.health.free = Free::High(left);
                if left == 0 {
                    self.cut_the_supply(hardware);
                }
                true
            }
        }
    }

    fn raise_the_threshold<H: Hardware>(&mut self, hardware: &mut H) -> Free {
        hardware.hspi_start(CFG);
        let answer = ask(hardware, CFG);
        let sent = answer.design().is_some_and(|design| design.fits)
            && send(hardware, CFG, START_FRAME, &HIGHEST_THRESHOLD);
        hardware.hspi_stop();
        match answer {
            _ if sent => Free::High(HIGH_MS),
            // another interface: what its start frame does is not known
            Answer::Report(design) if !design.fits => Free::Done,
            _ if self.health.on_ms >= GIVE_UP_MS => Free::Done,
            _ => Free::Waits(ASK_AGAIN_MS),
        }
    }

    /// The supply goes off, and [`Commands::design_passes`] switches it on again.
    fn cut_the_supply<H: Hardware>(&mut self, hardware: &mut H) {
        self.health.free = Free::Done;
        self.health.off_ms = Some(OFF_MS);
        self.watch.supply_goes();
        self.fpga.switch(hardware, false);
    }

    /// A command wants the FPGA. One for the link to it waits until the inputs are free, less than
    /// a second; if the design has not answered yet, they stay as they are, as they do for a
    /// command that takes the supply or the FPGA in hand.
    pub(super) fn inputs_give_way<H: Hardware>(&mut self, hardware: &mut H, code: u8) {
        if let Free::High(left) = self.health.free
            && code == HSPI
        {
            hardware.wait_ms(left);
            self.cut_the_supply(hardware);
        }
        self.health.free = Free::Done;
    }
}
