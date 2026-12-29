//! What the firmware tells the design on its own: the light's state, and that every output is
//! to go off when the computer goes away. A safety function: an output must not keep driving
//! because a program crashed or a cable was pulled.
//!
//! The chip's loop says how much time passes on the link it is on ([`Commands::follow`]), when it
//! is between two links ([`Commands::between_links`]) and when the host goes or speaks
//! ([`Commands::host_left`], [`Commands::host_heard`]). Nothing is sent to a design that does not
//! report tag 12.
//!
//! An exchange with a design that does not answer keeps the loop for about 12 ms. A USB 3 link
//! that trains does not come up when the loop is held up for 0.2 ms, so nothing is sent while a
//! computer sets the device up ([`Link::setting_up`]). What is due waits until it is done, or goes
//! out between two links.

use super::health::Answer;
use super::{Commands, LINK_USB2, LINK_USB3, ask_design, send_frame};
use crate::Hardware;
use crate::design::{self, Design, Light};
use crate::hspi::Config;
use crate::link::{GAP_MS, Link};

/// How long the host may say nothing while it may have an output on. A host that keeps one on
/// sends a command or takes a running stream within this time. While a relay has nothing to
/// send, as while a capture waits for its trigger, that command is one the relay refuses
/// (`0xD3` will do): `0xD0` would end the relay.
pub const HOST_SILENT_MS: u32 = 5_000;
/// How long after a frame that did not go through it is sent again.
pub const OFF_AGAIN_MS: u32 = 100;
/// How long after a design that did not answer, or has a fault, the light is tried again: its
/// memory takes about a second to calibrate.
pub const LIGHT_AGAIN_MS: u32 = 1_000;
/// How often the light is tried, and "off" for a design that may never have had an output on.
pub const TRIES: u8 = 10;
/// The host's configuration of the block (`HSPI_CFG_TOGGLE`, `HSPI_AUX_PLAIN`).
pub(super) const CFG: Config = Config { cfg: 0x4B, aux: 0x21 };
/// How long the design is given to answer.
const ANSWER_MS: u8 = 5;

/// What is still to be told.
#[derive(Debug, Default)]
pub(super) struct Watch {
    /// The tries left for the light and for "all outputs off"; `None` when nothing is due.
    light: Option<u8>,
    off: Option<u8>,
    /// The host has sent an outputs frame since all were last known to be off, one that switches
    /// an output on or may.
    pub(super) outputs: bool,
    /// The nonce of the host's last outputs frame, when it switches all off.
    said_off: Option<u16>,
    /// A computer has set the device up in this stay on a link, or spoken to it.
    host: bool,
    /// The link needs the loop: nothing is sent now.
    setting_up: bool,
    silent_ms: u32,
    wait_ms: u32,
}

impl Watch {
    pub(super) const fn new() -> Self {
        Self {
            light: None,
            off: None,
            outputs: false,
            said_off: None,
            host: false,
            setting_up: false,
            silent_ms: 0,
            wait_ms: 0,
        }
    }

    /// A command came, or the host took a part of a stream.
    pub(super) fn heard(&mut self) {
        self.host = true;
        self.silent_ms = 0;
    }

    /// The host sends the design a frame. An outputs frame sets all four outputs, so it takes the
    /// place of an "off" that is still due as a precaution only: sent later, that would switch off
    /// what the host has just switched on.
    ///
    /// `first` is the frame's first word, when it is known. A frame that switches all off, as the
    /// driver sends at every opening, switches nothing on: a host that then says nothing for long,
    /// as one that is frozen while its capture waits for a trigger, has nothing to lose it for.
    pub(super) fn frame_sent(&mut self, user: u32, first: Option<u32>) {
        if user != design::OUTPUTS_FRAME {
            return;
        }
        self.said_off = first.and_then(design::outputs_off);
        if !self.outputs && self.said_off.is_none() {
            (self.outputs, self.off) = (true, None);
        }
    }

    /// The host has read the design's report. After the host switched all off, the outputs count
    /// as off once the status says so of that very frame: an answer from before has another nonce.
    pub(super) fn host_read(&mut self, found: Design) {
        let confirmed = self.said_off.is_some_and(|nonce| nonce != 0 && nonce == found.outputs_nonce);
        if confirmed && found.outputs_on == Some(0) {
            self.outputs = false;
        }
    }

    /// The design changed: the light it shows is the one it starts with.
    pub(super) fn light_due(&mut self) {
        self.light = Some(TRIES);
    }

    pub(super) fn setting_up(&self) -> bool {
        self.setting_up
    }

    pub(super) fn light_waits(&self) -> bool {
        self.light.is_some()
    }

    /// The light's tries also ask the design what it is, until the firmware knows.
    pub(super) fn has_host(&self) -> bool {
        self.host
    }

    /// The FPGA's supply goes: nothing is driven, and nothing can be told.
    pub(super) fn supply_goes(&mut self) {
        (self.light, self.off, self.outputs) = (None, None, false);
    }

    pub(super) fn off_due(&mut self) {
        self.off = Some(TRIES);
        // not held back by a light that waits
        self.wait_ms = 0;
    }
}

impl Commands {
    /// The computer has set the device up on the link it is on: at the start, or after another
    /// link or a restart of the chip, either of which may have left an output on.
    pub fn host_set_up(&mut self) {
        self.watch.heard();
        self.watch.off_due();
        self.watch.light_due();
    }

    /// The stay on USB 3 has ended: the host said to leave, or the link is lost. Nothing is due
    /// when no computer was there.
    pub fn host_left(&mut self) {
        if self.watch.host || self.watch.outputs {
            self.watch.off_due();
        }
        self.watch.host = false;
    }

    /// Lets this much time pass on the link, and sends the design what is due when the link does
    /// not need the loop.
    pub fn follow<H: Hardware>(&mut self, hardware: &mut H, link: &mut Link, passed_ms: u32) {
        if link.take_settled() {
            self.host_set_up();
        }
        self.watch.setting_up = link.setting_up();
        self.health.note(link.why());
        self.tick(hardware, passed_ms);
    }

    /// The device is on no link for [`GAP_MS`]: what is due is sent now, whatever comes next.
    pub fn between_links<H: Hardware>(&mut self, hardware: &mut H) {
        self.watch.setting_up = false;
        self.tick(hardware, GAP_MS);
    }

    /// The host sent a command, taken or refused, or took a part of a running stream.
    pub fn host_heard(&mut self) {
        self.watch.heard();
    }

    /// Whether "all outputs off" is waiting to be sent: a running stream has to end for it.
    pub fn outputs_off_due(&self) -> bool {
        self.watch.off.is_some() && !self.watch.setting_up && !self.off_can_wait()
    }

    /// On USB 3, where the host captures, an "off" that is only a precaution waits like the light
    /// does while the host works with the block: no output was switched on through this firmware.
    fn off_can_wait(&self) -> bool {
        self.link == LINK_USB3 && !self.watch.outputs
    }

    /// Lets this much time pass and sends what is due.
    pub fn tick<H: Hardware>(&mut self, hardware: &mut H, passed_ms: u32) {
        if self.design_passes(hardware, passed_ms) {
            return;
        }
        let watch = &mut self.watch;
        watch.silent_ms = watch.silent_ms.saturating_add(passed_ms);
        watch.wait_ms = watch.wait_ms.saturating_sub(passed_ms);
        if watch.outputs && watch.off.is_none() && watch.silent_ms >= HOST_SILENT_MS {
            watch.off_due();
            // a relay may run on the block: the chip's loop sees that "off" is due
            // (`outputs_off_due`) and ends it before the next turn sends the frame
            if self.hspi.is_some() {
                return;
            }
        }
        if watch.wait_ms > 0 || watch.setting_up {
            return;
        }
        let (off, light) = (watch.off.is_some(), watch.light.is_some());
        // the light waits while the host works with the block, in a capture above all
        let waits = self.hspi.is_some() && (!off || self.off_can_wait());
        if (off || light) && !waits {
            self.tell(hardware);
        }
    }

    /// One exchange with the design: asks for its report and, if it takes settings, sends what
    /// is due. "Off" counts as done only when the design's status says that no output is on.
    pub(super) fn tell<H: Hardware>(&mut self, hardware: &mut H) {
        if !self.fpga.is_on() {
            // an FPGA without supply drives nothing and shows nothing
            self.watch.supply_goes();
            return;
        }
        let host_has_it = self.hspi;
        let config = host_has_it.unwrap_or(CFG);
        // a block that was in use may be in the middle of a relay: it starts afresh
        if host_has_it.is_some() {
            hardware.hspi_stop();
        }
        hardware.hspi_start(config);

        let answer = ask(hardware, config);
        let mut found = answer.design();
        if self.watch.off.is_some() {
            if found.is_some_and(|design| design.takes_settings) {
                send(hardware, config, design::OUTPUTS_FRAME, &design::OUTPUTS_OFF);
                found = ask(hardware, config).design();
            }
            match found {
                // nothing may be sent to it, so there is nothing more to do
                Some(design) if !design.takes_settings => self.off_done(),
                Some(design) if design.outputs_on == Some(0) => self.off_done(),
                _ => {
                    // as long as the host may have had one on, this does not give up
                    let left = self.watch.off.map_or(0, |left| left.saturating_sub(1));
                    self.watch.off = (self.watch.outputs || left > 0).then_some(left);
                }
            }
        }
        self.design_answered(answer);
        let mut told = false;
        if self.watch.light.is_some()
            && let Some(design) = found
        {
            let light = match design.fault {
                _ if self.link == LINK_USB2 => Light::Usb2,
                true => Light::Fault,
                false => Light::Ready,
            };
            let went = design.takes_settings
                && send(hardware, config, design::LIGHT_FRAME, &design::light_frame(light));
            // a design without settings keeps its own light; a fault may pass, so ask again
            told = !design.takes_settings || (went && light != Light::Fault);
        }
        if told {
            self.watch.light = None;
        } else if let Some(left) = self.watch.light
            // the tries are not used up while it is still not known what the design is
            && !self.health.starting()
        {
            self.watch.light = left.checked_sub(1).filter(|&left| left > 0);
        }
        self.watch.wait_ms = if self.watch.off.is_some() {
            OFF_AGAIN_MS
        } else if self.watch.light.is_some() {
            LIGHT_AGAIN_MS
        } else {
            0
        };
        if host_has_it.is_none() {
            hardware.hspi_stop();
        }
    }

    fn off_done(&mut self) {
        (self.watch.off, self.watch.outputs) = (None, false);
    }
}

pub(super) fn send<H: Hardware>(hardware: &mut H, config: Config, user: u32, words: &[u32]) -> bool {
    hardware.hspi_put(0, words);
    #[allow(clippy::cast_possible_truncation)]
    send_frame(hardware, config, user, words.len() as u16).done
}

pub(super) fn ask<H: Hardware>(hardware: &mut H, config: Config) -> Answer {
    let mut reply = [0; super::REPLY_BYTES];
    ask_design(hardware, config, ANSWER_MS, &mut reply);
    if reply[4] != super::ASKED_ANSWERED {
        return Answer::None;
    }
    report_in(hardware, reply[5]).map_or(Answer::Other, Answer::Report)
}

/// The report in the block's receive buffer `buffer`, when that is one.
pub(super) fn report_in<H: Hardware>(hardware: &mut H, buffer: u8) -> Option<Design> {
    let mut bytes = [0; 4 * design::MOST_WORDS];
    hardware.hspi_buffer(buffer, 0, &mut bytes);
    let mut words = [0; design::MOST_WORDS];
    for (word, four) in words.iter_mut().zip(bytes.as_chunks::<4>().0) {
        *word = u32::from_le_bytes(*four);
    }
    design::read(&words)
}
