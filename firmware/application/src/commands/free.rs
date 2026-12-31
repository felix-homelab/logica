//! Frees the inputs once after the FPGA's first start (issue #449).
//!
//! An input pin that is high when the FPGA's supply comes on is held high afterwards: at rest it
//! ignores its wire and the threshold, and a fast signal on it may not be seen. After plugging in
//! all inputs are in that state, presumably because no design drives the threshold yet and open
//! pins then rest high. What frees them, found on the bench: the highest threshold the design can
//! set, which pulls the pins low, and the FPGA's supply off and on while it holds. Wires that are
//! high all that time and then come off without going low stay the known gap (`README.md`).
//!
//! So the first design that answers after plugging in gets a start frame with that threshold.
//! Such a frame alone captures nothing: sampling begins with the first credit, and none is given.
//! After [`HIGH_MS`] the supply goes off and on, and the design starts as it always did, with its
//! own threshold. It happens once, and once more if the firmware itself reloads a silent design.
//! Describe says "starting" until then. A design made for the other model gets no such frame and no
//! restart: its supply goes as soon as its answer says so (`health.rs`).
//!
//! A host that works with the design before that keeps it: the supply goes only when its link has
//! been off for [`LINK_LEFT_MS`] and no output is on. When a command of the host switches the
//! supply off, the threshold is raised first, so that this one restart frees the inputs too. The
//! firmware adds no restart of its own there, as what the host loads next would be lost.

use super::Commands;
use super::health::Answer;
use super::watch::{CFG, ask, send};
use crate::Hardware;
use crate::design::Design;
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
/// A design that has not answered so many questions is left to the check for a silent one
/// (`health.rs`).
pub const ASKS: u8 = 16;
/// How long the host has to have left the design alone before it is asked.
pub const LINK_LEFT_MS: u32 = 1_000;
/// How often the design is asked before a command switches its supply off. It runs by then, but
/// a block of a capture that just ended can come in place of its answer.
pub const ASKS_BEFORE_OFF: u8 = 3;
/// The start frame: no divide and no channels of its own, and the threshold at duty 0 (bits 10:0)
/// with sign 1 (bit 11). That is about 9.3 V. The highest of sign 0, about 2.6 V, left an input
/// held whose wire rested at 1.0 V or more.
pub const HIGHEST_THRESHOLD: [u32; 2] = [0, 1 << 11];

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(super) enum Free {
    /// Nothing to do, or done.
    #[default]
    Done,
    /// Waits for the design: asks it in so many milliseconds, and so many times yet.
    Waits(u32, u8),
    /// The highest threshold is set, for this long yet.
    High(u32),
}

impl Free {
    /// The design has just been given its supply, or is about to get it.
    pub(super) const DUE: Self = Self::Waits(FIRST_ASK_MS, ASKS);
}

/// What came of asking the design to set its highest threshold.
enum Raised {
    Yes,
    /// The design is made for the other model: it is sent nothing.
    OtherModel(Design),
    /// A design of an interface this firmware does not know: nor what its start frame does.
    NotOurs,
    NoAnswer,
}

fn raise_the_threshold<H: Hardware>(hardware: &mut H, model: u8) -> Raised {
    hardware.hspi_start(CFG);
    let raised = match ask(hardware, CFG) {
        Answer::Report(design) if design.model != u32::from(model) => Raised::OtherModel(design),
        Answer::Report(design) if !design.start_known => Raised::NotOurs,
        Answer::Report(_) if send(hardware, CFG, START_FRAME, &HIGHEST_THRESHOLD) => Raised::Yes,
        _ => Raised::NoAnswer,
    };
    hardware.hspi_stop();
    raised
}

impl Commands {
    /// The inputs are to be freed when the design has started. For the chip's start.
    pub fn free_the_inputs(&mut self) {
        self.health.frees = true;
        self.health.free = Free::DUE;
    }

    /// Whether the host has the link to the FPGA, or has switched an output on.
    pub(super) fn host_works(&self) -> bool {
        self.hspi.is_some() || self.watch.outputs
    }

    /// Lets time pass for it. Returns whether nothing else is to be sent to the design now.
    pub(super) fn inputs_pass<H: Hardware>(&mut self, hardware: &mut H, passed_ms: u32) -> bool {
        match self.health.free {
            Free::Done => false,
            Free::Waits(left, asks) => {
                let left = left.saturating_sub(passed_ms);
                let left = if self.host_works() { left.max(LINK_LEFT_MS) } else { left };
                self.health.free = Free::Waits(left, asks);
                // the design is asked only while a computer is there, as everywhere
                if self.host_works() || !self.watch.has_host() || !self.fpga.is_on() {
                    return false;
                }
                self.health.on_ms = self.health.on_ms.saturating_add(passed_ms);
                if left == 0 && !self.watch.setting_up() {
                    self.health.free = match raise_the_threshold(hardware, self.model) {
                        Raised::Yes => Free::High(HIGH_MS),
                        Raised::NoAnswer if asks > 1 => Free::Waits(ASK_AGAIN_MS, asks - 1),
                        Raised::NoAnswer | Raised::NotOurs => Free::Done,
                        Raised::OtherModel(design) => {
                            // the next pass takes its supply away (`design_passes`)
                            self.health.free = Free::Done;
                            self.design_answered(Answer::Report(design));
                            return true;
                        }
                    };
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

    /// The supply goes off, and [`Commands::design_passes`] switches it on again.
    fn cut_the_supply<H: Hardware>(&mut self, hardware: &mut H) {
        self.health.free = Free::Done;
        self.health.off_ms = Some(OFF_MS);
        self.watch.supply_goes();
        self.fpga.switch(hardware, false);
    }

    /// A command wants the FPGA as it is: a restart that has begun is brought to its end first,
    /// which takes less than half a second.
    pub(super) fn finish_freeing<H: Hardware>(&mut self, hardware: &mut H) {
        if let Free::High(left) = self.health.free {
            hardware.wait_ms(left);
            self.cut_the_supply(hardware);
        }
    }

    /// A command is about to switch the supply off: the threshold is at its highest when it goes.
    /// A design that does not answer, or is not one of ours, is left as it is.
    pub(super) fn raise_before_off<H: Hardware>(&mut self, hardware: &mut H) {
        if let Free::High(left) = core::mem::take(&mut self.health.free) {
            hardware.wait_ms(left);
            return;
        }
        if !self.health.frees || !self.fpga.is_on() || self.watch.setting_up() {
            return;
        }
        self.stop_hspi(hardware);
        for _ in 0..ASKS_BEFORE_OFF {
            match raise_the_threshold(hardware, self.model) {
                Raised::Yes => return hardware.wait_ms(HIGH_MS),
                Raised::OtherModel(_) | Raised::NotOurs => return,
                Raised::NoAnswer => {}
            }
        }
    }
}
