// SPDX-License-Identifier: Apache-2.0

//! The settings frames of a design that reports tag 12 (`docs/packed-stream.md`, "Settings
//! frames"): the start's words 10 to 13, the trigger table, the outputs and the light. Each
//! frame carries the settings version and a nonce, which the design gives back in its status
//! words ([`crate::design::Status`]). `from_words` reads a frame the way a design does, so that
//! a test's stand-in and the host agree. Added 2026-12-23 (#241).

// the fields are bit fields of a word, cut to their width on purpose
#![allow(clippy::cast_possible_truncation)]

use core::fmt;

use crate::design::features::{MOST_LEVELS, OUTPUTS, RING_UNITS, RingCaps, SETTINGS_VERSION};
use crate::fpga::{LaneMap, Trigger, start_triggered, width_of};

/// The free bits of a trigger table's frame (the start and stop are [`crate::fpga::START`] and
/// [`crate::fpga::STOP`]).
pub const TRIGGER_TABLE: u32 = 4;
/// The free bits of an outputs frame.
pub const OUTPUTS_FRAME: u32 = 5;
/// The free bits of a light frame.
pub const LIGHT: u32 = 6;
/// The longest period of an output, in the design's units (28 bits).
pub const MOST_OUTPUT_PERIOD: u32 = (1 << 28) - 1;
/// In a start's word 11: wait for the trigger table.
const WAIT_FOR_TABLE: u32 = 1;
const LEVELS: usize = MOST_LEVELS as usize;

/// Why a frame cannot be made or read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsError {
    /// Not 1 to 16 levels.
    Levels(usize),
    /// A level's count is 0.
    Count,
    /// An output that is on has a period of 0, or one longer than the design counts.
    Period,
    /// An output is high for longer than its period.
    High,
    /// The settings version is not the one this version of Logica writes.
    Version(u8),
    /// The frame has too few words, or a value no field has.
    Malformed,
}

impl fmt::Display for SettingsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Levels(found) => write!(f, "A trigger has 1 to 16 levels; this one has {found}."),
            Self::Count => write!(f, "A trigger level counts to at least 1."),
            Self::Period => write!(f, "An output's period is 1 to {MOST_OUTPUT_PERIOD} units."),
            Self::High => write!(f, "An output cannot be high for longer than its period."),
            Self::Version(found) => write!(
                f,
                "The settings are version {found}; this version of Logica writes {SETTINGS_VERSION}."
            ),
            Self::Malformed => write!(f, "The settings frame is not as the layout says."),
        }
    }
}

impl std::error::Error for SettingsError {}

/// The version, `middle` in bits 15:8 and the nonce.
fn head(middle: u32, nonce: u16) -> u32 {
    u32::from(SETTINGS_VERSION) | middle << 8 | u32::from(nonce) << 16
}

/// Word 0's middle byte and nonce, when its version is ours.
fn read_head(word: u32) -> Result<(u32, u16), SettingsError> {
    if word as u8 != SETTINGS_VERSION {
        return Err(SettingsError::Version(word as u8));
    }
    Ok(((word >> 8) & 0xFF, (word >> 16) as u16))
}

/// What a start says beyond words 0 to 9.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct StartSettings {
    /// Word 10: a bit for each lane that is in use; 0 for all. The design sends the others as 0.
    pub lanes: u32,
    /// Word 11, bit 0: sampling waits for the trigger in the table.
    pub wait_for_table: bool,
    /// Word 11, bits 31:16.
    pub nonce: u16,
}

/// A start with the settings words: 12 words, word 0 as [`crate::fpga::rate_word`] makes it. A
/// design takes words 6 to 8 of a start this long as its lane map, so with fewer than 32 lanes
/// and no `map` they name the first inputs.
pub fn start(
    word: u32,
    top: u32,
    trigger: Option<Trigger>,
    map: Option<&LaneMap>,
    period: u32,
    settings: StartSettings,
) -> [u32; 12] {
    let mut words = [0; 12];
    let trigger = trigger.unwrap_or(Trigger { mask: 0, value: 0, edge: 0, before: 0 });
    words[..6].copy_from_slice(&start_triggered(word, top, trigger));
    let lanes = width_of(word).bits();
    let first = || LaneMap::new(&(0..lanes as u8).collect::<Vec<_>>()).ok();
    if let Some(map) = map.cloned().or_else(first) {
        words[6..9].copy_from_slice(&map.words());
    }
    words[9] = period;
    words[10] = settings.lanes;
    words[11] = u32::from(settings.wait_for_table) | u32::from(settings.nonce) << 16;
    words
}

/// Reads words 10 and 11 of a start; a start without them says nothing: all lanes, no table.
pub fn start_settings(words: &[u32]) -> StartSettings {
    let word = |at: usize| words.get(at).copied().unwrap_or(0);
    StartSettings {
        lanes: word(10),
        wait_for_table: word(11) & WAIT_FOR_TABLE != 0,
        nonce: (word(11) >> 16) as u16,
    }
}

/// The notes the design takes in the time asked for before the trigger (`packed::Ring`).
pub const NOTES: u32 = 16;
/// The words of samples Logica asks for beyond the time the person wants: the design hears of the
/// trigger a little late and may drop a block more until then.
pub const KEEP_MORE: u64 = 1_024;

/// What a start asks the design to keep from before its trigger (words 12 and 13, ADR 0028), only to
/// a design that reports tag 17 ([`crate::design::Report::ring`]) and with a start that waits for the
/// trigger table. A design that does not have the ring ignores the words.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Keep {
    /// Word 12, bits 11:0: the most the ring may hold, in units of [`crate::design::RING_UNIT`]
    /// blocks. Never 0, which asks for no ring.
    pub units: u16,
    /// Word 13: the words of samples (32 bits each) between two of the design's notes, a sixteenth
    /// of the time. 0 drops by room only.
    pub words_a_note: u32,
}

impl Keep {
    /// At least `words` words of samples before the trigger's, as far as `ring` has room for them. A
    /// time longer than word 13 can say is longer than the memory can hold: a block goes out after 2^17
    /// words at the latest, and the memory's 2^19 blocks of those are the 2^36 words of 16 such notes.
    pub fn at_least(words: u64, ring: RingCaps) -> Self {
        let note = words.saturating_add(KEEP_MORE).div_ceil(u64::from(NOTES));
        Self { units: ring.most_units, words_a_note: u32::try_from(note).unwrap_or(u32::MAX) }
    }

    /// The start of [`start`] with words 12 and 13: 14 words, the most the firmware takes at once.
    pub fn start(self, start: [u32; 12]) -> [u32; 14] {
        let mut words = [0; 14];
        words[..12].copy_from_slice(&start);
        words[12] = u32::from(self.units) & RING_UNITS;
        words[13] = self.words_a_note;
        words
    }

    /// What a start asks for, as a design reads it: `None` without the words, with a room of 0, or when
    /// the start does not wait for the trigger table.
    pub fn from_start(words: &[u32]) -> Option<Self> {
        let &[room, words_a_note] = words.get(12..14)?.first_chunk()?;
        let units = (room & RING_UNITS) as u16;
        (units != 0 && start_settings(words).wait_for_table).then_some(Self { units, words_a_note })
    }
}

/// What a level asks of one input, with the stock analyser's codes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Condition {
    Low = 0,
    High = 1,
    /// The input is not looked at.
    #[default]
    Off = 2,
    Rising = 3,
    Falling = 4,
    /// Either edge.
    Change = 5,
}

impl Condition {
    const ALL: [Self; 6] = [Self::Low, Self::High, Self::Off, Self::Rising, Self::Falling, Self::Change];
}

/// One level of a trigger table: what it asks of each of the 32 inputs, and how often.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Level {
    pub inputs: [Condition; 32],
    /// 1 to 255.
    pub count: u8,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TriggerTable {
    /// 1 to 16, in the order they are waited for.
    pub levels: Vec<Level>,
    pub nonce: u16,
}

impl TriggerTable {
    /// Word 0 the version, the levels in 12:8 and the nonce; words 1 to 4 the 16 counts, a byte
    /// each; then 4 words a level, 4 bits an input, input 0 lowest.
    pub fn words(&self) -> Result<Vec<u32>, SettingsError> {
        let count = self.levels.len();
        if !(1..=LEVELS).contains(&count) {
            return Err(SettingsError::Levels(count));
        }
        if self.levels.iter().any(|level| level.count == 0) {
            return Err(SettingsError::Count);
        }
        let mut words = vec![head(count as u32, self.nonce), 0, 0, 0, 0];
        for (at, level) in self.levels.iter().enumerate() {
            words[1 + at / 4] |= u32::from(level.count) << (8 * (at % 4));
            words.extend(
                level
                    .inputs
                    .chunks(8)
                    .map(|eight| eight.iter().rev().fold(0, |word, &condition| word << 4 | condition as u32)),
            );
        }
        Ok(words)
    }

    /// Words past the table's are ignored (a frame may be padded).
    pub fn from_words(words: &[u32]) -> Result<Self, SettingsError> {
        let (levels, nonce) = read_head(*words.first().ok_or(SettingsError::Malformed)?)?;
        let count = levels as usize;
        if !(1..=LEVELS).contains(&count) {
            return Err(SettingsError::Levels(count));
        }
        let table = words.get(5..5 + 4 * count).ok_or(SettingsError::Malformed)?;
        let mut read = Vec::with_capacity(count);
        for (at, four) in table.chunks(4).enumerate() {
            let times = (words[1 + at / 4] >> (8 * (at % 4))) as u8;
            if times == 0 {
                return Err(SettingsError::Count);
            }
            let mut inputs = [Condition::Off; 32];
            for (input, condition) in inputs.iter_mut().enumerate() {
                let code = (four[input / 8] >> (4 * (input % 8))) & 0xF;
                *condition = *Condition::ALL.get(code as usize).ok_or(SettingsError::Malformed)?;
            }
            read.push(Level { inputs, count: times });
        }
        Ok(Self { levels: read, nonce })
    }
}

/// One output, in the design's units (tag 11).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct OutputSetting {
    pub on: bool,
    pub period: u32,
    pub high: u32,
}

/// All four outputs at once: a frame always says each of them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Outputs {
    pub outputs: [OutputSetting; OUTPUTS as usize],
    /// Start every output that is on again in the same clock.
    pub align: bool,
    pub nonce: u16,
}

impl Outputs {
    fn check(&self) -> Result<(), SettingsError> {
        for output in &self.outputs {
            if (output.on && output.period == 0) || output.period > MOST_OUTPUT_PERIOD {
                return Err(SettingsError::Period);
            }
            if output.high > output.period {
                return Err(SettingsError::High);
            }
        }
        Ok(())
    }

    /// Word 0 the version, the outputs on in 11:8, align in 12 and the nonce; then the period
    /// and high time of each output.
    pub fn words(&self) -> Result<[u32; 9], SettingsError> {
        self.check()?;
        let mut words = [0; 9];
        let mut middle = u32::from(self.align) << 4;
        for (at, output) in self.outputs.iter().enumerate() {
            middle |= u32::from(output.on) << at;
            words[1 + 2 * at] = output.period;
            words[2 + 2 * at] = output.high;
        }
        words[0] = head(middle, self.nonce);
        Ok(words)
    }

    pub fn from_words(words: &[u32]) -> Result<Self, SettingsError> {
        let words = words.get(..9).ok_or(SettingsError::Malformed)?;
        let (middle, nonce) = read_head(words[0])?;
        let mut read = Self { align: middle & 0x10 != 0, nonce, ..Self::default() };
        for (at, output) in read.outputs.iter_mut().enumerate() {
            *output = OutputSetting {
                on: middle >> at & 1 != 0,
                period: words[1 + 2 * at],
                high: words[2 + 2 * at],
            };
        }
        read.check()?;
        Ok(read)
    }
}

/// The light's base state, as the MCU sets it; the design shows what only it knows over it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Light {
    Off = 0,
    /// White.
    Ready = 1,
    /// Yellow: on USB 2, which cannot capture.
    Usb2 = 2,
    /// Red.
    Fault = 3,
}

impl Light {
    /// Word 0 the version, the state in 11:8 and the nonce.
    pub fn words(self, nonce: u16) -> [u32; 1] {
        [head(self as u32, nonce)]
    }

    /// The state and the nonce.
    pub fn from_words(words: &[u32]) -> Result<(Self, u16), SettingsError> {
        let (state, nonce) = read_head(*words.first().ok_or(SettingsError::Malformed)?)?;
        let light = [Self::Off, Self::Ready, Self::Usb2, Self::Fault]
            .get((state & 0xF) as usize)
            .copied()
            .ok_or(SettingsError::Malformed)?;
        Ok((light, nonce))
    }
}

#[cfg(test)]
mod tests;
