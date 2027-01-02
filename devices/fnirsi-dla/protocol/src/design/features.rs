// SPDX-License-Identifier: Apache-2.0

//! The fields a report says its settings frames with (tags 9 to 12, `docs/packed-stream.md`,
//! "The design reports itself"): the trigger, the threshold in volts, the outputs and the
//! settings protocol. A design without a field does not have the feature; a reader that does not
//! know the tag skips it. Added 2026-12-23 (#241). And tag 15, the blocks it sends, with
//! tag 14, the interface number (#250), and tag 16, the model it is made for (#454). And tag 17, what
//! it can keep from before a trigger (#509).

// the fields are bit fields of a word, cut to their width on purpose
#![allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, clippy::cast_possible_wrap)]

use super::{ReportError, field};

/// Tag 9: the trigger table the design takes. Word 0: levels in bits 7:0, the most count of a
/// level in 15:8, flags in 23:16 ([`TRIGGER_NOT_CAPTURED`], [`TRIGGER_FOLDED`]). Word 1: the
/// words sent from before the trigger.
pub const TAG_TRIGGER: u16 = 9;
/// Tag 10: the threshold. Eight words: the duty's steps, the settling time in µs, the lowest and
/// highest voltage, and for sign 0 then sign 1 the voltage at duty 0 and per step. Voltages are
/// signed microvolts.
pub const TAG_THRESHOLD: u16 = 10;
/// Tag 11: the outputs. Word 0 how many, word 1 the unit of period and high time in ps, word 2
/// the longest period in units.
pub const TAG_OUTPUTS: u16 = 11;
/// Tag 12: the settings frames. Word 0 the settings version, word 1 how many status words follow
/// the report's checksum ([`super::status`]), word 2 flags ([`SETTINGS_LANES`]).
pub const TAG_SETTINGS: u16 = 12;

/// Tag 15: the blocks the design sends, besides plain ones and runs. One word of flags
/// ([`BLOCKS_CHANGES`], [`BLOCKS_LEVELS`]). A design that has the field is of interface [`super::INTERFACE_CHANGES`].
pub const TAG_BLOCKS: u16 = 15;

/// Tag 16: the analyser the design is made for, one word, the model byte in bits 7:0
/// ([`crate::ours::MODEL_DLA32`], [`crate::ours::MODEL_DLA16`]). The two boards have their inputs on
/// other pins. Added 2026-12-29 (#454); every design from before it is a DLA-32 Plus's.
pub const TAG_MODEL: u16 = 16;

/// Tag 17: the ring in the analyser's memory that holds the newest blocks until the trigger (ADR 0028).
/// One word: in bits 11:0 the most it may hold, in units of [`RING_UNIT`] blocks. The other bits are
/// for the Buffer mode (#471) and not looked at. Left out while the memory is not calibrated; a start
/// asks for the ring with its words 12 and 13 ([`crate::settings::Keep`]). Added 2027-01-02 (#509).
pub const TAG_RING: u16 = 17;
/// The blocks in a unit of tag 17 and of a start's word 12.
pub const RING_UNIT: u32 = 256;
/// The bits of a count of such units.
pub(crate) const RING_UNITS: u32 = 0xFFF;

/// In tag 15's flags: the design sends blocks of changes (`packed::FLAG_CHANGES`, ADR 0021).
pub const BLOCKS_CHANGES: u32 = 0x01;
/// In tag 15's flags: it sends them only when needed, and a start can name the levels for that
/// (`fpga::LinkLevels`).
pub const BLOCKS_LEVELS: u32 = 0x02;
/// In a trigger's flags: the trigger sees inputs the capture does not keep.
pub const TRIGGER_NOT_CAPTURED: u8 = 0x01;
/// In a trigger's flags: the trigger works when 1 or 2 channels are folded.
pub const TRIGGER_FOLDED: u8 = 0x02;
/// In the settings' flags: the start's word 10 names the lanes in use.
pub const SETTINGS_LANES: u32 = 0x01;
/// The settings version this version of Logica writes. Adding a tag, a frame or a word does not
/// raise it; changing the meaning of one does.
pub const SETTINGS_VERSION: u8 = 1;
/// The most levels a trigger table has, and the most outputs a frame sets.
pub const MOST_LEVELS: u8 = 16;
/// The duties a start's word can say: its field has 11 bits (`fpga::fast_top_word`).
pub const THRESHOLD_STEPS: u16 = 1 << 11;
pub const OUTPUTS: u8 = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TriggerCaps {
    /// 1 to [`MOST_LEVELS`].
    pub levels: u8,
    /// The most count of a level, 1 to 255.
    pub most_count: u8,
    /// Words the design sends from before the trigger's sample.
    pub words_before: u32,
    pub inputs_not_captured: bool,
    pub folded: bool,
}

/// The voltage a sign of the threshold gives: `at_zero_uv + duty * per_step_uv`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ThresholdLine {
    pub at_zero_uv: i32,
    pub per_step_uv: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ThresholdCaps {
    pub steps: u32,
    pub settle_us: u32,
    pub lowest_uv: i32,
    pub highest_uv: i32,
    /// For sign 0, then sign 1.
    pub signs: [ThresholdLine; 2],
}

/// A setting of the threshold's PWM and sign, and the voltage it gives by its line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ThresholdSetting {
    pub duty: u16,
    pub sign: bool,
    pub uv: i32,
}

/// What duty and sign give on the board of the **DLA-32 Plus**. The voltage comes from the board's
/// filter behind the PWM and not from the design, so it holds for a design that does not say its own.
///
/// Measured on 2026-12-27 on one device, one input (IN23) and one evening: the level at which the
/// input switches, at 10 duties from 0 to 512 with sign 0. They lie on 2.5871 V - 4.3747 mV * duty
/// within 2.6 mV, rising and falling alike, in a band of noise of about 20 mV to each side. The
/// level came from the test board, which knows it to about 7.5 mV; no meter was used. FNIRSI's
/// firmware on the same input agrees within 20 mV. Sign 1 was measured on 2026-12-29 on the same input,
/// from 0.5 V to 3.1 V, within 6 mV of 9.316 V - 4.382 mV * duty.
///
/// **Below 0.2 V and above 3.1 V the voltage is calculated from these lines, not measured**
/// (`bench/threshold.md`). Sign 0 has the finer steps, so [`ThresholdCaps::setting`] takes it as far
/// as it reaches, to 2.58 V, and sign 1 from 2.59 V: both are measured there.
///
/// The inputs settle within 39 ms after the largest jumps, a change of sign among them. A change of
/// sign alone, at the same voltage, disturbs them for up to 22 ms. So every change waits; 100 ms are
/// taken.
pub const BOARD_THRESHOLD: ThresholdCaps = ThresholdCaps {
    steps: 2_048,
    settle_us: 100_000,
    lowest_uv: -5_100_000,
    highest_uv: 5_100_000,
    signs: [
        ThresholdLine { at_zero_uv: 2_587_100, per_step_uv: -4_375 },
        ThresholdLine { at_zero_uv: 9_316_000, per_step_uv: -4_382 },
    ],
};

/// The same on the board of a DLA-16 Plus, whose range and settling time are taken from
/// [`BOARD_THRESHOLD`].
///
/// **Measured** on 2026-12-29 by the owner of one DLA-16 Plus, on input IN0 with sign 0: flips at duty
/// 356.5, 204 and 121 with 0.990, 1.655 and 2.014 V, which is this line of sign 0 within 2 mV. The
/// voltages came from a test board's DAC and were read by its own ADC, not with a multimeter.
///
/// **Everything else is calculated, not measured**: sign 0 below 0.99 V and above 2.01 V, the whole of
/// sign 1, which is the DLA-32 Plus's line 40 mV lower, as sign 0 was found to be, and the time the
/// inputs take to settle (`bench/threshold.md`).
pub const BOARD_THRESHOLD_DLA16: ThresholdCaps = ThresholdCaps {
    signs: [
        ThresholdLine { at_zero_uv: 2_541_000, per_step_uv: -4_350 },
        ThresholdLine { at_zero_uv: 9_276_000, per_step_uv: -4_382 },
    ],
    ..BOARD_THRESHOLD
};

impl ThresholdCaps {
    /// The setting nearest to `uv`, or `None` when neither sign reaches it (its range is not
    /// looked at). A voltage that both signs reach takes the sign with the finer steps, and sign 0
    /// when they are alike: so going through the voltages changes the sign only where the finer
    /// line ends, not from one voltage to the next.
    pub fn setting(&self, uv: i32) -> Option<ThresholdSetting> {
        if self.steps == 0 || self.steps > u32::from(THRESHOLD_STEPS) {
            return None;
        }
        let [plain, signed] = self.signs;
        let finer = signed.per_step_uv.unsigned_abs() < plain.per_step_uv.unsigned_abs();
        [finer, !finer].into_iter().find_map(|sign| {
            let line = self.signs[usize::from(sign)];
            let (mut over, mut step) =
                (i64::from(uv) - i64::from(line.at_zero_uv), i64::from(line.per_step_uv));
            if step == 0 {
                return None;
            }
            if step < 0 {
                (over, step) = (-over, -step);
            }
            // to the nearest step, a tie to the larger duty
            let duty = (2 * over + step).div_euclid(2 * step);
            if !(0..i64::from(self.steps)).contains(&duty) {
                return None;
            }
            let gives = i64::from(line.at_zero_uv) + duty * i64::from(line.per_step_uv);
            Some(ThresholdSetting { duty: u16::try_from(duty).ok()?, sign, uv: i32::try_from(gives).ok()? })
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OutputCaps {
    /// 1 to [`OUTPUTS`].
    pub outputs: u8,
    pub unit_ps: u32,
    pub most_period: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SettingsCaps {
    pub version: u8,
    /// Words after the report's checksum, at least [`super::status::STATUS_WORDS`].
    pub status_words: u8,
    /// The start's word 10 names the lanes in use.
    pub lanes_in_use: bool,
}

/// What a design can keep from before its trigger ([`TAG_RING`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RingCaps {
    /// The most units of [`RING_UNIT`] blocks the ring may hold, 1 to 4,095.
    pub most_units: u16,
}

impl RingCaps {
    /// The same in blocks.
    pub const fn most_blocks(&self) -> u32 {
        self.most_units as u32 * RING_UNIT
    }
}

/// The features a design says, each absent when it does not have it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Features {
    pub trigger: Option<TriggerCaps>,
    pub threshold: Option<ThresholdCaps>,
    pub outputs: Option<OutputCaps>,
    pub settings: Option<SettingsCaps>,
    /// It sends blocks of changes ([`BLOCKS_CHANGES`]).
    pub sends_changes: bool,
    /// It sends them only when needed, by levels a start can name ([`BLOCKS_LEVELS`]).
    pub takes_levels: bool,
    /// Its interface number ([`super::TAG_INTERFACE`]); `None` when it does not say, which is 1.
    pub interface: Option<u32>,
    /// The model byte it is made for ([`TAG_MODEL`]); `None` when it does not say, which is a
    /// DLA-32 Plus.
    pub model: Option<u8>,
    /// It holds blocks from before the trigger ([`TAG_RING`]). Whether it can now is for
    /// [`super::Report::ring`] to say.
    pub ring: Option<RingCaps>,
}

impl Features {
    pub(super) fn encode(&self, fields: &mut Vec<u32>) {
        if let Some(trigger) = self.trigger {
            let flags = if trigger.inputs_not_captured { TRIGGER_NOT_CAPTURED } else { 0 }
                | if trigger.folded { TRIGGER_FOLDED } else { 0 };
            let word =
                u32::from(trigger.levels) | u32::from(trigger.most_count) << 8 | u32::from(flags) << 16;
            fields.extend(field(TAG_TRIGGER, &[word, trigger.words_before]));
        }
        if let Some(threshold) = self.threshold {
            let [plain, signed] = threshold.signs;
            let body = [
                threshold.steps,
                threshold.settle_us,
                threshold.lowest_uv as u32,
                threshold.highest_uv as u32,
                plain.at_zero_uv as u32,
                plain.per_step_uv as u32,
                signed.at_zero_uv as u32,
                signed.per_step_uv as u32,
            ];
            fields.extend(field(TAG_THRESHOLD, &body));
        }
        if let Some(outputs) = self.outputs {
            let body = [u32::from(outputs.outputs), outputs.unit_ps, outputs.most_period];
            fields.extend(field(TAG_OUTPUTS, &body));
        }
        if let Some(settings) = self.settings {
            let flags = if settings.lanes_in_use { SETTINGS_LANES } else { 0 };
            let body = [u32::from(settings.version), u32::from(settings.status_words), flags];
            fields.extend(field(TAG_SETTINGS, &body));
        }
        let blocks = if self.sends_changes { BLOCKS_CHANGES } else { 0 }
            | if self.takes_levels { BLOCKS_LEVELS } else { 0 };
        if blocks != 0 {
            fields.extend(field(TAG_BLOCKS, &[blocks]));
        }
        if let Some(interface) = self.interface {
            fields.extend(field(super::TAG_INTERFACE, &[interface]));
        }
        if let Some(model) = self.model {
            fields.extend(field(TAG_MODEL, &[u32::from(model)]));
        }
        if let Some(ring) = self.ring {
            fields.extend(field(TAG_RING, &[u32::from(ring.most_units)]));
        }
    }

    /// Reads the body of one of these tags; a longer body is a later design's and its further
    /// words are ignored. `false` for a tag that is not one of these.
    pub(super) fn decode(&mut self, tag: u16, body: &[u32]) -> Result<bool, ReportError> {
        let short = ReportError::Malformed("a field is shorter than its tag has");
        match tag {
            TAG_TRIGGER => {
                let [word, words_before, ..] = *body else { return Err(short) };
                let flags = (word >> 16) as u8;
                self.trigger = Some(TriggerCaps {
                    levels: word as u8,
                    most_count: (word >> 8) as u8,
                    words_before,
                    inputs_not_captured: flags & TRIGGER_NOT_CAPTURED != 0,
                    folded: flags & TRIGGER_FOLDED != 0,
                });
            }
            TAG_THRESHOLD => {
                let [steps, settle_us, lowest, highest, a, b, c, d, ..] = *body else { return Err(short) };
                let line = |at_zero: u32, per_step: u32| ThresholdLine {
                    at_zero_uv: at_zero as i32,
                    per_step_uv: per_step as i32,
                };
                self.threshold = Some(ThresholdCaps {
                    steps,
                    settle_us,
                    lowest_uv: lowest as i32,
                    highest_uv: highest as i32,
                    signs: [line(a, b), line(c, d)],
                });
            }
            TAG_OUTPUTS => {
                let [outputs, unit_ps, most_period, ..] = *body else { return Err(short) };
                let outputs = u8::try_from(outputs).unwrap_or(u8::MAX);
                self.outputs = Some(OutputCaps { outputs, unit_ps, most_period });
            }
            TAG_SETTINGS => {
                let [version, status_words, flags, ..] = *body else { return Err(short) };
                self.settings = Some(SettingsCaps {
                    version: u8::try_from(version).unwrap_or(u8::MAX),
                    status_words: u8::try_from(status_words).unwrap_or(u8::MAX),
                    lanes_in_use: flags & SETTINGS_LANES != 0,
                });
            }
            TAG_BLOCKS => {
                let [flags, ..] = *body else { return Err(short) };
                self.sends_changes = flags & BLOCKS_CHANGES != 0;
                self.takes_levels = flags & BLOCKS_LEVELS != 0;
            }
            super::TAG_INTERFACE => {
                let [interface, ..] = *body else { return Err(short) };
                self.interface = Some(interface);
            }
            TAG_MODEL => {
                let [model, ..] = *body else { return Err(short) };
                self.model = Some(u8::try_from(model).unwrap_or(u8::MAX));
            }
            TAG_RING => {
                let [word, ..] = *body else { return Err(short) };
                self.ring = Some(RingCaps { most_units: (word & RING_UNITS) as u16 });
            }
            _ => return Ok(false),
        }
        Ok(true)
    }

    pub(super) fn check(&self) -> Result<(), ReportError> {
        let wrong = |what| Err(ReportError::Malformed(what));
        if self.trigger.is_some_and(|t| !(1..=MOST_LEVELS).contains(&t.levels) || t.most_count == 0) {
            return wrong("the trigger has no levels, more than 16, or counts to 0");
        }
        if self.threshold.is_some_and(|t| {
            t.steps == 0 || t.lowest_uv >= t.highest_uv || t.signs.iter().any(|line| line.per_step_uv == 0)
        }) {
            return wrong("the threshold has no steps, no range or a step of no voltage");
        }
        if self
            .outputs
            .is_some_and(|o| !(1..=OUTPUTS).contains(&o.outputs) || o.unit_ps == 0 || o.most_period == 0)
        {
            return wrong("the outputs are none or more than 4, or have no unit or period");
        }
        if self
            .settings
            .is_some_and(|s| s.version == 0 || usize::from(s.status_words) < super::status::STATUS_WORDS)
        {
            return wrong("the settings have version 0 or fewer status words than a status has");
        }
        if self.ring.is_some_and(|r| r.most_units == 0 || u32::from(r.most_units) > RING_UNITS) {
            return wrong("the ring for the time before the trigger holds no block, or more than it can say");
        }
        Ok(())
    }
}
