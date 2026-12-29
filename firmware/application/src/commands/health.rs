//! What the describe reply says of the analyser's state: what is known of the design in the
//! FPGA, and why the firmware is on USB 2. A design that stays silent gets its supply switched
//! off and on once, by itself; after that the firmware says so and leaves it alone.
//!
//! The design is asked by the light's exchanges (`watch.rs`), so only while a computer is there
//! and never while the host has the block or a link trains.

use super::free::Free;
use super::{
    Commands, FLASH, FPGA_SUPPLY, HSPI, LINK_USB3, LISTEN, LOAD, Reply, SET_LINE, SUPPLY_OFF,
    SUPPLY_OFF_AND_ON,
};
use crate::Hardware;
use crate::design::Design;
use crate::fpga::{Fpga, OFF_MS};
use crate::link::Why;

/// How long after its supply comes on a design may take to answer: the FPGA loads its image
/// for about 1.9 s. Silence before that says nothing.
pub const LOAD_MS: u32 = 2_500;
/// How often in a row the design is asked in vain before that counts.
pub const SILENT_TRIES: u8 = 3;

/// What an exchange with the design brought.
#[derive(Debug, Clone, Copy)]
pub(super) enum Answer {
    None,
    /// A frame that is no report.
    Other,
    Report(Design),
}

impl Answer {
    pub(super) fn design(self) -> Option<Design> {
        match self {
            Self::Report(design) => Some(design),
            _ => None,
        }
    }
}

/// The design's state as byte 13 of the describe reply has it; 0 is "no supply".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Verdict {
    Answered = 2,
    Silent = 3,
    OtherInterface = 4,
    NotAReport = 5,
    OtherModel = 7,
}
const STARTING: u8 = 1;
/// The same byte: the analyser's model is not known, so the FPGA gets no supply.
pub const UNKNOWN_MODEL: u8 = 6;

#[derive(Debug, Default)]
pub(super) struct Health {
    /// `None` while it is not known what the design is.
    verdict: Option<Verdict>,
    /// How long the FPGA has had its design started.
    pub(super) on_ms: u32,
    in_vain: u8,
    /// The supply is to go off and on; how long it is still off.
    silent: bool,
    pub(super) off_ms: Option<u32>,
    /// Whether the inputs are freed after a start by the firmware itself, and how far that is
    /// (`free.rs`).
    pub(super) frees: bool,
    pub(super) free: Free,
    /// The one time is used up, or the host took the supply or the FPGA in hand.
    hands_off: bool,
    why: Option<Why>,
}

impl Health {
    pub(super) const fn new() -> Self {
        Self {
            verdict: None,
            on_ms: 0,
            in_vain: 0,
            silent: false,
            off_ms: None,
            frees: false,
            free: Free::Done,
            hands_off: false,
            why: None,
        }
    }

    pub(super) fn starting(&self) -> bool {
        self.verdict.is_none()
    }

    /// Notes why the link is on USB 2.
    pub(super) fn note(&mut self, why: Option<Why>) {
        self.why = why;
    }

    pub(super) fn design_byte(&self, fpga: &Fpga, host_works: bool) -> u8 {
        match self.verdict {
            _ if !fpga.is_known() => UNKNOWN_MODEL,
            _ if self.off_ms.is_some() => STARTING,
            // its supply was taken away for it
            Some(Verdict::OtherModel) => Verdict::OtherModel as u8,
            _ if !fpga.is_on() => 0,
            // the inputs are not free yet; a host that works with the design already keeps it
            _ if self.free != Free::Done && !host_works => STARTING,
            None => STARTING,
            Some(verdict) => verdict as u8,
        }
    }

    pub(super) fn usb2_byte(&self, link: u8) -> u8 {
        match self.why {
            _ if link == LINK_USB3 => 0,
            None => 0,
            Some(Why::NoHost) => 1,
            Some(Why::DidNotHold) => 2,
            Some(Why::Asked) => 3,
        }
    }

    /// A design started: nothing is known of it.
    fn begin(&mut self) {
        (self.verdict, self.on_ms, self.in_vain, self.silent) = (None, 0, 0, false);
    }
}

impl Commands {
    /// Notes that the FPGA started a design since the last look.
    pub(super) fn note_start(&mut self) {
        if self.fpga.take_started() {
            self.health.begin();
        }
    }

    /// A report the host asked for says what the design is too.
    pub(super) fn host_read_the_design<H: Hardware>(&mut self, hardware: &mut H, reply: &Reply) {
        if reply[4] == super::ASKED_ANSWERED
            && let Some(design) = super::watch::report_in(hardware, reply[5])
        {
            self.watch.host_read(design);
            self.design_answered(Answer::Report(design));
        }
    }

    /// Takes in what the design answered. A report counts at once; silence and anything else
    /// only when the design had its time to load, several times in a row, and never against
    /// a design that has answered.
    pub(super) fn design_answered(&mut self, answer: Answer) {
        let health = &mut self.health;
        if let Answer::Report(design) = answer {
            health.verdict = Some(match design.fits {
                _ if design.model != u32::from(self.model) => Verdict::OtherModel,
                true => Verdict::Answered,
                false => Verdict::OtherInterface,
            });
            (health.in_vain, health.silent) = (0, false);
            return;
        }
        if health.on_ms < LOAD_MS
            || matches!(
                health.verdict,
                Some(Verdict::Answered | Verdict::OtherInterface | Verdict::OtherModel)
            )
        {
            return;
        }
        health.in_vain = health.in_vain.saturating_add(1);
        if health.in_vain < SILENT_TRIES {
            return;
        }
        match answer {
            Answer::None if !health.hands_off => health.silent = true,
            Answer::None => health.verdict = Some(Verdict::Silent),
            _ => health.verdict = Some(Verdict::NotAReport),
        }
    }

    /// Lets time pass for the design: notes a new start and does the one reload of a silent
    /// one. Returns whether the supply is off for it, so that nothing is to be sent.
    pub(super) fn design_passes<H: Hardware>(&mut self, hardware: &mut H, passed_ms: u32) -> bool {
        self.note_start();
        if let Some(left) = self.health.off_ms {
            let left = left.saturating_sub(passed_ms);
            self.health.off_ms = (left > 0).then_some(left);
            if left == 0 {
                self.fpga.switch(hardware, true);
            }
            return true;
        }
        // not while the host has the block: it is reading the report that says so
        if self.has_another_models_design() && self.hspi.is_none() && self.fpga.is_on() {
            self.watch.supply_goes();
            self.fpga.switch(hardware, false);
            return true;
        }
        if self.inputs_pass(hardware, passed_ms) {
            return true;
        }
        self.health.on_ms = self.health.on_ms.saturating_add(passed_ms);
        // the block drives lines into the FPGA: it is the host's, or off
        if self.health.silent && self.hspi.is_none() && !self.watch.setting_up() {
            (self.health.silent, self.health.hands_off) = (false, true);
            self.health.off_ms = Some(OFF_MS);
            if self.health.frees {
                self.health.free = Free::DUE;
            }
            self.watch.supply_goes();
            self.fpga.switch(hardware, false);
            return true;
        }
        // nothing is known of the design and nothing is due that would ask it: after a reload,
        // or after the host switched the supply
        if self.health.starting() && self.fpga.is_on() && self.watch.has_host() && !self.watch.light_waits() {
            self.watch.light_due();
        }
        false
    }

    /// The design that runs, or ran last, is made for another model: its inputs are on other pins,
    /// so nothing it samples is passed on, and it loses its supply.
    pub(super) fn has_another_models_design(&self) -> bool {
        self.health.verdict == Some(Verdict::OtherModel)
    }

    /// A command that wants the FPGA as it is: a reload that is under way is finished first.
    /// One that takes the supply or the FPGA in hand also ends the firmware's own reload.
    pub(super) fn host_takes_the_fpga<H: Hardware>(&mut self, hardware: &mut H, command: &[u8]) {
        let Some(&code) = command.get(1) else {
            return;
        };
        let takes = matches!(code, FPGA_SUPPLY | SET_LINE | FLASH | LISTEN | LOAD);
        if !takes && code != HSPI {
            return;
        }
        let switches_off = code == LISTEN
            || (code == FPGA_SUPPLY && matches!(command.get(2), Some(&(SUPPLY_OFF | SUPPLY_OFF_AND_ON))));
        if switches_off {
            self.raise_before_off(hardware);
            // off already, by the firmware: the command goes on from there
            if let Some(left) = self.health.off_ms.take() {
                hardware.wait_ms(left);
            }
        }
        self.finish_freeing(hardware);
        if let Some(left) = self.health.off_ms.take() {
            hardware.wait_ms(left);
            self.fpga.switch(hardware, true);
        }
        if takes {
            (self.health.silent, self.health.hands_off) = (false, true);
            self.health.free = Free::Done;
        }
    }
}
