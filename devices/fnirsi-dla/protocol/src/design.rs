// SPDX-License-Identifier: Apache-2.0

//! What a capture design says about itself: the reply to a describe frame
//! ([`crate::fpga::DESCRIBE`]). The host builds the device's capabilities from it each time a
//! design is loaded and keeps nothing between sessions; the firmware only passes the frame on.
//! The layout and the reasons are in `devices/fnirsi-dla/docs/packed-stream.md`, "The design
//! reports itself".
//!
//! A report is a row of 32-bit words, little-endian on the wire like a block's:
//!
//! | Word | Content |
//! |---|---|
//! | 0 | bits 31:16 [`MARK`] ("DR", not a block's "LP"); bits 15:8 [`VERSION`]; bits 7:0 0 |
//! | 1 | `F`, the number of words of fields that follow |
//! | 2 to 1+`F` | the fields |
//! | 2+`F` | the CRC-32 of words 0 to 1+`F` as bytes ([`crate::packed::crc32`]) |
//!
//! A field is a header word, its tag in bits 31:16 and its body's length in words in bits 15:0,
//! and the body. A reader skips a tag it does not know, and ignores words after the ones it
//! knows in a body it does, so a later design may add fields and widen bodies without a new
//! version; the version changes only for what an old reader could not skip. Words after the
//! checksum are ignored (a frame may be padded).

// the fields are bit fields of a word, cut to their width on purpose
#![allow(clippy::cast_possible_truncation)]

use core::fmt;

use crate::ours::{MODEL_DLA16, MODEL_DLA32, model_name};
use crate::packed::crc32;

pub mod features;
pub mod status;

pub use features::{
    BOARD_THRESHOLD, BOARD_THRESHOLD_DLA16, Features, OutputCaps, RING_UNIT, RingCaps, SETTINGS_VERSION,
    SettingsCaps, TAG_BLOCKS, TAG_MODEL, TAG_OUTPUTS, TAG_RING, TAG_SETTINGS, TAG_THRESHOLD, TAG_TRIGGER,
    THRESHOLD_STEPS, ThresholdCaps, ThresholdLine, ThresholdSetting, TriggerCaps,
};
pub use status::{Status, StatusError, TriggerState};

/// The upper half of a report's first word: "DR".
pub const MARK: u32 = 0x4452;
/// The layout's version, in bits 15:8 of the first word.
pub const VERSION: u32 = 1;
/// The most words a report has, with its header and checksum: one frame holds it.
pub const MOST_WORDS: usize = 64;
/// The longest design name, in bytes.
pub const MOST_NAME_BYTES: usize = 32;

/// Tag 1: the design's name, as UTF-8 bytes, low byte first, padded with zero bytes.
pub const TAG_NAME: u16 = 1;
/// Tag 2: the design's version, one word: major in bits 7:0, minor in 15:8, patch in 23:16.
pub const TAG_VERSION: u16 = 2;
/// Tag 3 (required): the rates. Word 0 the base rate in Hz, word 1 the most base clocks a sample
/// may take (the design's divider).
pub const TAG_RATE: u16 = 3;
/// Tag 4 (required): the widths, a word each: lanes in bits 7:0 (4, 8, 16 or 32), flags in
/// 15:8 ([`MODE_NEEDS_MEMORY`], [`MODE_ONLY_TOP`], [`MODE_FOLDS`]), the fewest base clocks a
/// sample takes in bits 31:16 (the width's top rate is the base rate over it).
pub const TAG_WIDTHS: u16 = 4;
/// Tag 5 (required): the inputs. One word: how many in bits 7:0, bit 8 set when the person may
/// choose any inputs for the lanes (the start frame's lane map), clear when only the first ones
/// are offered.
pub const TAG_INPUTS: u16 = 5;
/// Tag 6: the window's depth, one word: words of the ring (a word holds 32 over the lanes'
/// samples).
pub const TAG_WINDOW: u16 = 6;
/// Tag 7: the memory. Word 0 the flags ([`MEMORY_PRESENT`], [`MEMORY_CALIBRATED`]), word 1 its
/// size in MiB.
pub const TAG_MEMORY: u16 = 7;
/// Tag 8: the rates that pack, a word for each width that has them, laid out as a width of tag 4
/// with [`MODE_PACKS`] set: the width also samples from its fewest base clocks of tag 4 down to
/// this word's, faster, but there **only gap-free while the signal packs** (it changes seldom
/// enough that its blocks of runs fit what the link and the host carry); a busier signal drops
/// whole blocks, said. A reader that does not know the tag skips it and offers the rates of tag 4,
/// which are gap-free for any signal. Added 2026-12-20 (#208), for the fast design's packer.
pub const TAG_PACKS: u16 = 8;

/// Tag 13: the rates offered. One word, a bit for each entry of [`STOCK_RATES_HZ`], bit 0 its
/// first: of the rates the widths allow, only those whose bit is set are to be offered. Bits
/// past the table are ignored. A design without the field leaves the choice to the host. Added
/// 2026-12-23 (#241).
pub const TAG_OFFERED: u16 = 13;
/// Tag 14: the design's interface number, one word. It changes when an older firmware or host
/// could not use the design; a report without the field is of interface 1, as every design so
/// far. Added 2026-12-24 (#240).
pub const TAG_INTERFACE: u16 = 14;
/// The interface this version of Logica and of its firmware are made for.
pub const INTERFACE: u32 = 1;
/// The interface of a design that sends blocks of changes (ADR 0021): nothing else differs, but a
/// host from before cannot read its stream. Our firmware says of every number but its own that the
/// design does not fit, and a host from before then refuses the analyser when it is opened.
pub const INTERFACE_CHANGES: u32 = 2;
/// The stock analyser's sample rates in Hz, in the order of their index (`PROTOCOL.md`, "Rate
/// index"): what the bits of tag 13 stand for.
pub const STOCK_RATES_HZ: [u32; 15] = [
    1_000_000,
    2_000_000,
    4_000_000,
    5_000_000,
    10_000_000,
    20_000_000,
    25_000_000,
    40_000_000,
    50_000_000,
    100_000_000,
    125_000_000,
    200_000_000,
    250_000_000,
    500_000_000,
    1_000_000_000,
];
/// Every bit of tag 13 that stands for a rate.
const ALL_RATES: u32 = (1 << STOCK_RATES_HZ.len()) - 1;

/// The most nanoseconds a sample of the fast design takes that its report offers: 1 MS/s. The
/// design's divider takes up to 2^24 - 1 (the start's bits 23:0); slower rates were not tried on
/// a device, where a block of 4 lanes then takes 2 ms and more.
pub const FAST_MOST_DIVIDE: u32 = 1_000;

/// In a width's flags: the width's top rates need the memory in the path (the plain stream is
/// more than the link carries), so with no calibrated memory the host must not offer them.
pub const MODE_NEEDS_MEMORY: u8 = 0x01;
/// In a width's flags: the width samples at its top rate only, not at the lower rates of the
/// divider: the start's divide must be the width's least. The fast design's widths were each one
/// fixed rate up to its version 0.1.0 (gateware/fast, "The modes"); since 0.2.0 they divide
/// (gateware/fast, "The rates") and no width says this. Added 2026-12-20 (#208).
pub const MODE_ONLY_TOP: u8 = 0x02;
/// In a width's flags, for 4 lanes only: the design also takes 2 and 1 channels at 2 and 4 times
/// the width's top rate, folded into its 4-lane samples (the start's word 0 bits 27:26,
/// [`crate::fpga::fast_fold`]). Added 2026-12-20 (#208).
pub const MODE_FOLDS: u8 = 0x04;
/// In a width's flags, in tag 8 ([`TAG_PACKS`]): its rates are gap-free only while the signal
/// packs. Added 2026-12-20 (#208).
pub const MODE_PACKS: u8 = 0x08;
/// In the memory's flags: the memory is on the board and the design uses it.
pub const MEMORY_PRESENT: u32 = 0x01;
/// In the memory's flags: its trial passed, so it holds samples without a wrong bit.
pub const MEMORY_CALIBRATED: u32 = 0x02;

/// One width the design offers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Mode {
    /// Lanes in a sample: 4, 8, 16 or 32.
    pub lanes: u8,
    /// Needs the calibrated memory ([`MODE_NEEDS_MEMORY`]).
    pub needs_memory: bool,
    /// The fewest base clocks a sample takes: the width's top rate is the base rate over it.
    pub least_divide: u16,
    /// Only the top rate ([`MODE_ONLY_TOP`]).
    pub only_top: bool,
    /// 4 lanes that also fold 2 and 1 channels ([`MODE_FOLDS`]).
    pub folds: bool,
}

impl Mode {
    /// Whether the width samples `divide` base clocks apart, with the design's `most_divide`.
    pub const fn takes(&self, divide: u32, most_divide: u32) -> bool {
        if self.only_top {
            divide == self.least_divide as u32
        } else {
            divide >= self.least_divide as u32 && divide <= most_divide
        }
    }
}

/// Rates of a width that are gap-free only while the signal packs ([`TAG_PACKS`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Packs {
    /// Lanes in a sample: 4, 8, 16 or 32, a width of the report's [`Report::modes`].
    pub lanes: u8,
    /// Needs the calibrated memory ([`MODE_NEEDS_MEMORY`]): it takes up what the link cannot
    /// pass on while the signal is busy.
    pub needs_memory: bool,
    /// The fewest base clocks a sample takes when packed: the width's top rate for a signal that
    /// packs, faster than its plain top rate.
    pub least_divide: u16,
}

/// The design's memory.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Memory {
    pub present: bool,
    /// Its trial passed (#134).
    pub calibrated: bool,
    pub mebibytes: u32,
}

impl Memory {
    /// Whether samples may go through it.
    pub const fn usable(&self) -> bool {
        self.present && self.calibrated
    }
}

/// What a design reports.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    /// Empty when the design does not say.
    pub name: String,
    /// `[0, 0, 0]` when the design does not say.
    pub version: [u8; 3],
    /// The rate the design counts samples in, in Hz (1 GS/s for the fast designs).
    pub base_rate_hz: u32,
    /// The most base clocks a sample takes (the divider's width).
    pub most_divide: u32,
    pub modes: Vec<Mode>,
    /// The widths' faster rates that are gap-free only while the signal packs ([`TAG_PACKS`]).
    pub packs: Vec<Packs>,
    pub inputs: u8,
    /// The person may choose any inputs (a lane map in the start), not only the first ones.
    pub any_inputs: bool,
    pub window_words: Option<u32>,
    pub memory: Option<Memory>,
    /// The rates offered, as tag 13 has them ([`Report::offers_rate`]); `None` when the design
    /// does not say.
    pub rates_offered: Option<u32>,
    /// What the settings frames can set (tags 9 to 12), the blocks it sends (tags 14 and 15), the model
    /// it is made for (tag 16) and what it keeps from before a trigger (tag 17).
    pub features: Features,
}

/// Why a report was not read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReportError {
    /// The words are not a report: they do not start with the mark.
    NotAReport { word: u32 },
    /// A later layout than this version of Logica reads.
    Newer { found: u32 },
    /// Fewer words than the report says it has.
    Truncated { need: usize, have: usize },
    /// The checksum does not fit.
    Damaged { expected: u32, found: u32 },
    /// A field is not as the layout says.
    Malformed(&'static str),
    /// A field every report has is not there.
    Missing(&'static str),
}

impl fmt::Display for ReportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotAReport { word } => {
                write!(f, "The design's answer is not a report: it starts with {word:#010x}.")
            }
            Self::Newer { found } => write!(
                f,
                "The capture design reports itself in layout {found}, which this version of Logica cannot read (it reads layout {VERSION}). Update Logica."
            ),
            Self::Truncated { need, have } => {
                write!(f, "The design's report is cut short: it needs {need} words and {have} came.")
            }
            Self::Damaged { expected, found } => write!(
                f,
                "The design's report is damaged: its checksum is {found:#010x}, its content gives {expected:#010x}."
            ),
            Self::Malformed(what) => write!(f, "The design's report is not as the layout says: {what}."),
            Self::Missing(what) => {
                write!(f, "The design's report leaves out {what}, which every report has.")
            }
        }
    }
}

impl std::error::Error for ReportError {}

/// What the fast design's builds with the memory report (gateware/fast, "The modes", "The
/// rates", "Packed"), version 0.6.0: 1 ns base clocks; 4 lanes at up to 500 MS/s that fold 2 and
/// 1 channels at 1 GS/s, 8 at up to 250 MS/s, 16 at 125, 32 at 62.5, each also at every rate of
/// 1 GS/s divided by a whole number down to [`FAST_MOST_DIVIDE`] (1 MS/s); above those, packed,
/// 4 lanes up to 1 GS/s, 8 up to 500 MS/s, 16 up to 250, 32 up to 125, gap-free only while the
/// signal packs ([`TAG_PACKS`]), with the memory; any of the 32 inputs; the memory of 512 MiB,
/// calibrated or not as it is when asked. `pattern`: the build that sends the test pattern.
pub fn fast(pattern: bool, calibrated: bool) -> Report {
    let mode = |lanes: u8, least_divide: u16| Mode {
        lanes,
        needs_memory: false,
        least_divide,
        only_top: false,
        folds: lanes == 4,
    };
    Report {
        name: if pattern { "fast pattern" } else { "fast" }.to_string(),
        version: [0, 6, 0],
        base_rate_hz: 1_000_000_000,
        most_divide: FAST_MOST_DIVIDE,
        modes: vec![mode(4, 2), mode(8, 4), mode(16, 8), mode(32, 16)],
        packs: [(4, 1), (8, 2), (16, 4), (32, 8)]
            .map(|(lanes, least_divide)| Packs { lanes, needs_memory: true, least_divide })
            .to_vec(),
        inputs: 32,
        any_inputs: true,
        window_words: None,
        memory: Some(Memory { present: true, calibrated, mebibytes: 512 }),
        rates_offered: None,
        // which settings are in force (gateware/fast/rtl/fast_settings.v); a start's word 10 names
        // the lanes in use (rtl/fast_modes.v); only the release's builds have a trigger and
        // outputs, so it reports none
        features: Features {
            settings: Some(SettingsCaps {
                version: SETTINGS_VERSION,
                status_words: status::STATUS_WORDS as u8,
                lanes_in_use: true,
            }),
            ..Features::default()
        },
    }
}

/// What the fast design's release builds report (gateware/fast, "The release build"), version
/// 0.9.0: [`fast`] with the stock analyser's stream rates and no more, with the trigger and the
/// four signal outputs. 32 lanes sample at 50 MS/s at the most, no rates that pack are listed (the
/// build packs, but offers only rates that are gap-free for any signal), and tag 13 lists the
/// stock's rates. The design itself takes every rate [`fast`] does.
pub fn fast_release(pattern: bool, calibrated: bool) -> Report {
    let mut report = fast(pattern, calibrated);
    report.name = if pattern { "fast release pattern" } else { "fast release" }.to_string();
    report.packs = Vec::new();
    for mode in &mut report.modes {
        if mode.lanes == 32 {
            mode.least_divide = 20;
        }
    }
    report.rates_offered = Some(ALL_RATES);
    // gateware/fast/rtl/fast_trigger.v looks at the divider's samples, so at every input and
    // folded too; rtl/trigger_gate.v keeps the block before
    report.version = [0, 9, 0];
    // gateware/fast/constraints: the inputs are on the DLA-32 Plus's pins
    report.features.model = Some(MODEL_DLA32);
    report.features.trigger = Some(TriggerCaps {
        levels: 16,
        most_count: 255,
        words_before: 250,
        inputs_not_captured: true,
        folded: true,
    });
    // rtl/fast_outputs.v: half a clock of 100 MHz is the unit
    report.features.outputs = Some(OutputCaps { outputs: 4, unit_ps: 5_000, most_period: (1 << 28) - 1 });
    report
}

/// What the fast design's builds that send blocks of changes wherever they save something report
/// (gateware/fast, "Blocks of changes"; issue #250): [`fast_release`] under another name, with the fields
/// that say it sends them and that an older host cannot read it.
pub fn fast_changes(pattern: bool, calibrated: bool) -> Report {
    let mut report = fast_release(pattern, calibrated);
    report.name = if pattern { "fast changes pattern" } else { "fast changes test" }.to_string();
    report.features.sends_changes = true;
    report.features.interface = Some(INTERFACE_CHANGES);
    report
}

/// The same of the builds that send blocks of changes only when needed (gateware/fast, "Changes when
/// needed"): [`fast_changes`] under another name, which says that a start can name the levels.
pub fn fast_needed(pattern: bool, calibrated: bool) -> Report {
    let mut report = fast_changes(pattern, calibrated);
    report.name = if pattern { "fast needed pattern" } else { "fast needed" }.to_string();
    report.features.takes_levels = true;
    report
}

/// The same design for the DLA-16 Plus (gateware/fast, "The DLA-16 Plus"; issue #454): [`fast_needed`]
/// with 16 inputs, so without 32 lanes, and made for that model.
pub fn fast_dla16(pattern: bool, calibrated: bool) -> Report {
    let mut report = fast_needed(pattern, calibrated);
    report.name = if pattern { "fast dla16 pattern" } else { "fast dla16" }.to_string();
    report.modes.retain(|mode| mode.lanes <= 16);
    report.inputs = 16;
    report.features.model = Some(MODEL_DLA16);
    report
}

/// A report from the checksummed words of its fields: for tests, and for the design's simulation
/// to be compared with. `fields` are whole fields (a header word and its body, one after the
/// other).
pub fn seal(fields: &[u32]) -> Vec<u32> {
    let mut words = vec![(MARK << 16) | (VERSION << 8), u32::try_from(fields.len()).unwrap_or(u32::MAX)];
    words.extend_from_slice(fields);
    words.push(crc32(&words));
    words
}

fn field(tag: u16, body: &[u32]) -> Vec<u32> {
    let mut words = vec![u32::from(tag) << 16 | u32::try_from(body.len()).unwrap_or(0xFFFF)];
    words.extend_from_slice(body);
    words
}

impl Report {
    /// Why this version of Logica cannot use the design, in words for the person: it is of a later
    /// interface than [`INTERFACE_CHANGES`]. `None` when it can.
    pub fn too_new(&self) -> Option<String> {
        let interface = self.features.interface.unwrap_or(INTERFACE);
        (interface > INTERFACE_CHANGES).then(|| {
            format!(
                "The analyser's FPGA design has interface {interface}, and this version of Logica knows them up to {INTERFACE_CHANGES}, so it cannot capture with it. Update Logica."
            )
        })
    }

    /// The model byte of the analyser the design is made for. A design that does not say is from
    /// before there was one for the DLA-16 Plus.
    pub fn made_for(&self) -> u8 {
        self.features.model.unwrap_or(MODEL_DLA32)
    }

    /// Why the design is the wrong one for an analyser with this model byte, in words for the
    /// person: the channels would be read from other pins than the ones with the signals. `None` when
    /// it is the right one.
    pub fn wrong_for(&self, model: u8) -> Option<String> {
        let name = |byte| model_name(byte).map_or("not known", |(name, _)| name);
        (self.made_for() != model).then(|| {
            format!(
                "Its FPGA design is made for another model ({}) than this one ({}), so its channels would show the wrong inputs and it cannot capture. Update its firmware, which writes the right design too.",
                name(self.made_for()),
                name(model),
            )
        })
    }

    /// The report as the words of a frame, the way the reference says a design builds it.
    /// `Err` for a report that could not be read back: no modes, a width that is not 4, 8, 16
    /// or 32, a name that is too long or holds a zero byte.
    pub fn encode(&self) -> Result<Vec<u32>, ReportError> {
        self.check()?;
        let mut fields = Vec::new();
        if !self.name.is_empty() {
            let bytes = self.name.as_bytes();
            let body: Vec<u32> = bytes
                .chunks(4)
                .map(|chunk| chunk.iter().rev().fold(0u32, |word, &byte| word << 8 | u32::from(byte)))
                .collect();
            fields.extend(field(TAG_NAME, &body));
        }
        if self.version != [0; 3] {
            let [major, minor, patch] = self.version.map(u32::from);
            fields.extend(field(TAG_VERSION, &[major | minor << 8 | patch << 16]));
        }
        fields.extend(field(TAG_RATE, &[self.base_rate_hz, self.most_divide]));
        let modes: Vec<u32> = self
            .modes
            .iter()
            .map(|mode| {
                let flags = if mode.needs_memory { MODE_NEEDS_MEMORY } else { 0 }
                    | if mode.only_top { MODE_ONLY_TOP } else { 0 }
                    | if mode.folds { MODE_FOLDS } else { 0 };
                u32::from(mode.lanes) | u32::from(flags) << 8 | u32::from(mode.least_divide) << 16
            })
            .collect();
        fields.extend(field(TAG_WIDTHS, &modes));
        if !self.packs.is_empty() {
            let words: Vec<u32> = self
                .packs
                .iter()
                .map(|packs| {
                    let flags = MODE_PACKS | if packs.needs_memory { MODE_NEEDS_MEMORY } else { 0 };
                    u32::from(packs.lanes) | u32::from(flags) << 8 | u32::from(packs.least_divide) << 16
                })
                .collect();
            fields.extend(field(TAG_PACKS, &words));
        }
        fields.extend(field(TAG_INPUTS, &[u32::from(self.inputs) | u32::from(self.any_inputs) << 8]));
        if let Some(words) = self.window_words {
            fields.extend(field(TAG_WINDOW, &[words]));
        }
        if let Some(memory) = self.memory {
            let flags = if memory.present { MEMORY_PRESENT } else { 0 }
                | if memory.calibrated { MEMORY_CALIBRATED } else { 0 };
            fields.extend(field(TAG_MEMORY, &[flags, memory.mebibytes]));
        }
        self.features.encode(&mut fields);
        if let Some(rates) = self.rates_offered {
            fields.extend(field(TAG_OFFERED, &[rates]));
        }
        let words = seal(&fields);
        let status = self.features.settings.map_or(0, |settings| usize::from(settings.status_words));
        if words.len() + status > MOST_WORDS {
            return Err(ReportError::Malformed("the report is longer than a frame holds"));
        }
        Ok(words)
    }

    fn check(&self) -> Result<(), ReportError> {
        if self.name.len() > MOST_NAME_BYTES || self.name.contains('\0') {
            return Err(ReportError::Malformed("the name is too long or holds a zero byte"));
        }
        if self.base_rate_hz == 0 || self.most_divide == 0 {
            return Err(ReportError::Malformed("the base rate and the divider cannot be 0"));
        }
        if self.modes.is_empty() {
            return Err(ReportError::Missing("the widths"));
        }
        for (place, mode) in self.modes.iter().enumerate() {
            if !matches!(mode.lanes, 4 | 8 | 16 | 32) {
                return Err(ReportError::Malformed("a width is not 4, 8, 16 or 32 lanes"));
            }
            if mode.least_divide == 0 || u32::from(mode.least_divide) > self.most_divide {
                return Err(ReportError::Malformed("a width's fastest rate is not within the divider"));
            }
            if mode.folds && mode.lanes != 4 {
                return Err(ReportError::Malformed("a width that is not 4 lanes says it folds"));
            }
            if self.modes[..place].iter().any(|before| before.lanes == mode.lanes) {
                return Err(ReportError::Malformed("a width is listed twice"));
            }
        }
        for (place, packs) in self.packs.iter().enumerate() {
            let Some(mode) = self.modes.iter().find(|mode| mode.lanes == packs.lanes) else {
                return Err(ReportError::Malformed("a width that packs is not one of the widths"));
            };
            if packs.least_divide == 0 || packs.least_divide >= mode.least_divide || mode.only_top {
                return Err(ReportError::Malformed("a width's rates that pack are not above its plain ones"));
            }
            if self.packs[..place].iter().any(|before| before.lanes == packs.lanes) {
                return Err(ReportError::Malformed("a width that packs is listed twice"));
            }
        }
        if self.rates_offered.is_some_and(|rates| rates & ALL_RATES == 0) {
            return Err(ReportError::Malformed("the rates offered hold none of the stock's"));
        }
        self.features.check()?;
        if !(1..=32).contains(&self.inputs) {
            return Err(ReportError::Malformed("the design has no inputs or more than 32"));
        }
        Ok(())
    }

    /// Reads the words of a report. Fields it does not know are skipped.
    pub fn decode(words: &[u32]) -> Result<Self, ReportError> {
        let [head, count, ..] = *words else {
            return Err(ReportError::Truncated { need: 3, have: words.len() });
        };
        if head >> 16 != MARK {
            return Err(ReportError::NotAReport { word: head });
        }
        let version = (head >> 8) & 0xFF;
        if version > VERSION {
            return Err(ReportError::Newer { found: version });
        }
        if version == 0 {
            return Err(ReportError::Malformed("the layout's version is 0"));
        }
        let count = count as usize;
        if count > MOST_WORDS - 3 {
            return Err(ReportError::Malformed("the report is longer than a frame holds"));
        }
        let end = 2 + count;
        if words.len() < end + 1 {
            return Err(ReportError::Truncated { need: end + 1, have: words.len() });
        }
        let expected = crc32(&words[..end]);
        if words[end] != expected {
            return Err(ReportError::Damaged { expected, found: words[end] });
        }

        let mut report = Self {
            name: String::new(),
            version: [0; 3],
            base_rate_hz: 0,
            most_divide: 0,
            modes: Vec::new(),
            packs: Vec::new(),
            inputs: 0,
            any_inputs: false,
            window_words: None,
            memory: None,
            rates_offered: None,
            features: Features::default(),
        };
        let (mut rate, mut inputs) = (false, false);
        let mut seen = 0u32;
        let mut at = 2;
        while at < end {
            let (tag, length) = ((words[at] >> 16) as u16, (words[at] & 0xFFFF) as usize);
            if at + 1 + length > end {
                return Err(ReportError::Malformed("a field runs past the end of the report"));
            }
            let body = &words[at + 1..at + 1 + length];
            at += 1 + length;
            if (1..=TAG_RING).contains(&tag) {
                // a tag that is known twice is a design that is wrong, not one that is newer
                if seen & (1 << tag) != 0 {
                    return Err(ReportError::Malformed("a field is there twice"));
                }
                seen |= 1 << tag;
            }
            let short = ReportError::Malformed("a field is shorter than its tag has");
            match tag {
                TAG_NAME => {
                    let bytes: Vec<u8> = body.iter().flat_map(|word| word.to_le_bytes()).collect();
                    let end = bytes.iter().rposition(|&byte| byte != 0).map_or(0, |last| last + 1);
                    report.name = String::from_utf8(bytes[..end].to_vec())
                        .map_err(|_| ReportError::Malformed("the name is not text"))?;
                    if report.name.contains('\0') || report.name.len() > MOST_NAME_BYTES {
                        return Err(ReportError::Malformed("the name is too long or holds a zero byte"));
                    }
                }
                TAG_VERSION => {
                    let Some(&word) = body.first() else { return Err(short) };
                    report.version = [word as u8, (word >> 8) as u8, (word >> 16) as u8];
                }
                TAG_RATE => {
                    let [hz, divide, ..] = *body else { return Err(short) };
                    (report.base_rate_hz, report.most_divide, rate) = (hz, divide, true);
                }
                TAG_WIDTHS => {
                    report.modes = body
                        .iter()
                        .map(|&word| Mode {
                            lanes: word as u8,
                            needs_memory: (word >> 8) as u8 & MODE_NEEDS_MEMORY != 0,
                            least_divide: (word >> 16) as u16,
                            only_top: (word >> 8) as u8 & MODE_ONLY_TOP != 0,
                            folds: (word >> 8) as u8 & MODE_FOLDS != 0,
                        })
                        .collect();
                }
                TAG_PACKS => {
                    report.packs = body
                        .iter()
                        .map(|&word| Packs {
                            lanes: word as u8,
                            needs_memory: (word >> 8) as u8 & MODE_NEEDS_MEMORY != 0,
                            least_divide: (word >> 16) as u16,
                        })
                        .collect();
                }
                TAG_INPUTS => {
                    let [word, ..] = *body else { return Err(short) };
                    report.inputs = word as u8;
                    report.any_inputs = word & 0x100 != 0;
                    inputs = true;
                }
                TAG_WINDOW => {
                    let [words, ..] = *body else { return Err(short) };
                    report.window_words = Some(words);
                }
                TAG_OFFERED => {
                    let [rates, ..] = *body else { return Err(short) };
                    report.rates_offered = Some(rates);
                }
                TAG_MEMORY => {
                    let [flags, mebibytes, ..] = *body else { return Err(short) };
                    report.memory = Some(Memory {
                        present: flags & MEMORY_PRESENT != 0,
                        calibrated: flags & MEMORY_CALIBRATED != 0,
                        mebibytes,
                    });
                }
                _ => {
                    report.features.decode(tag, body)?;
                }
            }
        }
        if !rate {
            return Err(ReportError::Missing("the rates"));
        }
        if !inputs {
            return Err(ReportError::Missing("the inputs"));
        }
        report.check()?;
        Ok(report)
    }

    /// Whether the design lets the host offer `rate_hz`: every rate when the report has no tag
    /// 13, else only a rate of the stock's table whose bit is set. Whether a width samples that
    /// fast is for the widths to say.
    pub fn offers_rate(&self, rate_hz: u32) -> bool {
        self.rates_offered.is_none_or(|rates| {
            STOCK_RATES_HZ.iter().position(|&stock| stock == rate_hz).is_some_and(|at| rates >> at & 1 != 0)
        })
    }

    /// The ring for the time before the trigger, with the memory as the design reports it: a design
    /// leaves the field out while its memory is not calibrated, and one that says both is not believed.
    pub fn ring(&self) -> Option<RingCaps> {
        self.features.ring.filter(|_| self.memory.is_some_and(|memory| memory.usable()))
    }

    /// The widths to offer with the memory as the design reports it, narrowest first: a width
    /// that needs the memory is left out unless the memory is usable (a report with no memory
    /// field counts as no memory).
    pub fn offered(&self) -> Vec<Mode> {
        let memory = self.memory.is_some_and(|memory| memory.usable());
        let mut modes: Vec<Mode> =
            self.modes.iter().copied().filter(|mode| memory || !mode.needs_memory).collect();
        modes.sort_by_key(|mode| mode.lanes);
        modes
    }

    /// The rates that pack ([`TAG_PACKS`]) to offer with the memory as the design reports it,
    /// of the widths [`Report::offered`] offers, narrowest first.
    pub fn offered_packs(&self) -> Vec<Packs> {
        let memory = self.memory.is_some_and(|memory| memory.usable());
        let offered = self.offered();
        let mut packs: Vec<Packs> = self
            .packs
            .iter()
            .copied()
            .filter(|packs| memory || !packs.needs_memory)
            .filter(|packs| offered.iter().any(|mode| mode.lanes == packs.lanes))
            .collect();
        packs.sort_by_key(|packs| packs.lanes);
        packs
    }
}

#[cfg(test)]
mod tests;
