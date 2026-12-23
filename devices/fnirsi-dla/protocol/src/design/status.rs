// SPDX-License-Identifier: Apache-2.0

//! The status words a design adds after its report's checksum (tag 12 says how many): what it
//! has in force, so that a host never captures with settings the design did not take. A reader
//! that does not know them ignores the words after the checksum. Added 2026-12-23 (#241).
//!
//! | Word | Content |
//! |---|---|
//! | 0 | bits 31:16 [`STATUS_MARK`] ("DS"), bits 15:0 0 |
//! | 1 | the nonce of the start in force in bits 15:0, of the trigger table in 31:16 |
//! | 2 | the nonce of the outputs frame in bits 15:0, the outputs that are on in 19:16 |
//! | 3 | the trigger's state in bits 1:0 ([`TriggerState`]), the level reached in 12:8 |
//! | 4 | frames refused |
//! | last | the XOR of the words before it (a later design may add words before it) |

// the fields are bit fields of a word, cut to their width on purpose
#![allow(clippy::cast_possible_truncation)]

use core::fmt;

use super::{Report, ReportError};

/// The upper half of a status's first word: "DS".
pub const STATUS_MARK: u32 = 0x4453;
/// The words of a status as this version knows it, its XOR included.
pub const STATUS_WORDS: usize = 6;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum TriggerState {
    /// No trigger in force.
    #[default]
    Idle,
    Waiting,
    Fired,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Status {
    /// The nonces of the start, trigger table and outputs frame in force; 0 before any.
    pub start: u16,
    pub trigger_table: u16,
    pub outputs: u16,
    /// Bit n: output n is on.
    pub outputs_on: u8,
    pub trigger: TriggerState,
    /// The trigger's level reached, 0 to 16.
    pub level: u8,
    pub refused: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StatusError {
    /// The report before the status does not read.
    Report(ReportError),
    /// The design does not say it sends a status (no tag 12).
    NotSaid,
    /// The words that should be the status are missing, or are not one.
    NotAStatus,
    /// The XOR does not fit, or a field has no such value.
    Damaged,
}

impl fmt::Display for StatusError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Report(error) => error.fmt(f),
            Self::NotSaid => write!(f, "The design does not say what settings it took."),
            Self::NotAStatus => write!(f, "The design's answer does not hold what settings it took."),
            Self::Damaged => write!(f, "The design's answer about its settings is damaged."),
        }
    }
}

impl std::error::Error for StatusError {}

impl Status {
    /// The words a design sends.
    pub fn encode(&self) -> [u32; STATUS_WORDS] {
        let state = match self.trigger {
            TriggerState::Idle => 0,
            TriggerState::Waiting => 1,
            TriggerState::Fired => 2,
        };
        let mut words = [
            STATUS_MARK << 16,
            u32::from(self.start) | u32::from(self.trigger_table) << 16,
            u32::from(self.outputs) | u32::from(self.outputs_on & 0xF) << 16,
            state | u32::from(self.level & 0x1F) << 8,
            self.refused,
            0,
        ];
        words[STATUS_WORDS - 1] = words[..STATUS_WORDS - 1].iter().fold(0, |all, word| all ^ word);
        words
    }

    /// Reads a status from exactly its words: at least [`STATUS_WORDS`], the last the XOR.
    pub fn decode(words: &[u32]) -> Result<Self, StatusError> {
        let (Some((&xor, rest)), true) = (words.split_last(), words.len() >= STATUS_WORDS) else {
            return Err(StatusError::NotAStatus);
        };
        if rest[0] >> 16 != STATUS_MARK {
            return Err(StatusError::NotAStatus);
        }
        if rest.iter().fold(0, |all, word| all ^ word) != xor {
            return Err(StatusError::Damaged);
        }
        let trigger = match rest[3] & 3 {
            0 => TriggerState::Idle,
            1 => TriggerState::Waiting,
            2 => TriggerState::Fired,
            _ => return Err(StatusError::Damaged),
        };
        Ok(Self {
            start: rest[1] as u16,
            trigger_table: (rest[1] >> 16) as u16,
            outputs: rest[2] as u16,
            outputs_on: (rest[2] >> 16) as u8 & 0xF,
            trigger,
            level: (rest[3] >> 8) as u8 & 0x1F,
            refused: rest[4],
        })
    }
}

impl Report {
    /// The status that follows the report in the words of a design's answer.
    pub fn status(words: &[u32]) -> Result<Status, StatusError> {
        let report = Self::decode(words).map_err(StatusError::Report)?;
        let settings = report.features.settings.ok_or(StatusError::NotSaid)?;
        // decode has checked that word 1 counts fields that are there
        let at = 3 + words[1] as usize;
        let status = words.get(at..at + usize::from(settings.status_words)).ok_or(StatusError::NotAStatus)?;
        Status::decode(status)
    }
}
