//! Capture metadata (`docs/architecture.md`, "Capture"). The transitions themselves are in [`crate::store`].

use std::ops::Range;

use serde::{Deserialize, Serialize};

use crate::Sample;

/// The segment list of a capture without gaps: one segment of `count` samples.
pub fn whole(count: Sample) -> Vec<Range<Sample>> {
    std::iter::once(0..count).collect()
}

/// Where a capture came from.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum SourceKind {
    Device,
    File,
    Synthetic,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Source {
    pub kind: SourceKind,
    /// For example "FNIRSI .demo file mystery_D.demo" or "synthetic device, program mix".
    pub detail: String,
}

/// One channel as the person sees it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ChannelInfo {
    /// Physical channel number on the device or in the file (CH0 = 0).
    pub index: u32,
    pub name: String,
    /// `#rrggbb`, when the source has one.
    pub colour: Option<String>,
    pub enabled: bool,
    /// Threshold in volts, where adjustable.
    pub threshold_volts: Option<f64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum NoteLevel {
    Info,
    Warning,
}

/// Format surprises, dropped data, artefacts: shown to the person and in MCP summaries.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Note {
    pub level: NoteLevel,
    pub message: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum CaptureState {
    Capturing,
    Complete,
    Aborted,
}

/// Decoder settings found in an imported file: shown for comparison, never used by detection.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct SavedDecoder {
    /// The file's own protocol name, normalised to lower case (`uart`, `i2c`, `spi`, …).
    pub protocol: String,
    /// Role name to physical channel; `None` where the file leaves it unassigned.
    pub channels: Vec<(String, Option<u32>)>,
    /// Option name to value, as text.
    pub options: Vec<(String, String)>,
}

/// What the engine watches so a live capture ends before the machine runs out (ADR 0018).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum LimitResource {
    /// Memory the engine holds for capture data.
    Memory,
    /// Free space on the disk with the working folder.
    Disk,
}

/// A capture the engine ended before memory or disk ran out: which limit, and why as a sentence.
/// Neither a stop by the person nor a failure of the device.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct LimitReached {
    pub resource: LimitResource,
    pub message: String,
}

/// Everything about a capture except its transitions.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct CaptureMeta {
    pub id: String,
    pub title: String,
    pub source: Source,
    /// Samples per second. Not always an integer (a VCD file may step in thirds of a second).
    pub sample_rate_hz: f64,
    /// Time 0 in the UI.
    pub trigger: Option<Sample>,
    /// In store slot order.
    pub channels: Vec<ChannelInfo>,
    /// Covered sample ranges; gaps between them are stream restarts or chunks of an export.
    pub segments: Vec<Range<Sample>>,
    pub notes: Vec<Note>,
    pub state: CaptureState,
    /// Why the capture ended in failure, as a sentence. Only on an `aborted` capture that failed;
    /// absent for a stop by the person, a complete capture and files saved before it existed
    /// (there it says nothing about how an `aborted` capture ended).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failure: Option<String>,
    /// Which limit ended the capture, when the engine ended it to keep memory or disk from
    /// running out (ADR 0018). Only on an `aborted` capture; absent otherwise and in older files.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<LimitReached>,
    /// A start-up artefact excluded from analysis (DLA captures).
    pub artefact: Option<Range<Sample>>,
    pub saved_decoders: Vec<SavedDecoder>,
}
