//! What a session holds: open captures with their decoders, markers, view and channel settings.
//! The `…Summary` types are what `session.get` returns.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use logica_core::Sample;
use logica_core::capture::{CaptureMeta, CaptureState, Note, SavedDecoder, Source};
use logica_core::store::CaptureStore;
use logica_protocols::analyse::LiveDecode;
use logica_protocols::types::{DataFormat, DecodeResult, FrameKind, ProblemCode, Roles, Settings};

use crate::contract::Actor;
use crate::stack::LiveStack;

/// A decoder's configuration: what `decoder.add` takes and an undo restores.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct DecoderConfig {
    pub protocol: String,
    pub roles: Roles,
    pub settings: Settings,
    pub name: String,
    /// How its data is written in the waveform's text row (ASCII unless chosen).
    #[serde(default)]
    pub data_format: DataFormat,
    /// Whether the waveform has a second line under its data with each whole packet (a UART
    /// line, an I2C transaction) as one text.
    #[serde(default)]
    pub packet_line: bool,
    /// A stacked decoder (ADR 0015): the id of the decoder of this capture it reads instead of
    /// channels. Its roles are empty then.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input: Option<String>,
}

/// A decode that follows a running capture.
pub enum Live {
    /// From the capture's channels.
    Wires(LiveDecode),
    /// From the decoder a stacked decoder reads.
    Stack(LiveStack),
}

pub struct Decoder {
    pub config: DecoderConfig,
    /// The whole-capture decode (paged by `decoder.frames`); while capturing, what is decoded so
    /// far.
    pub result: DecodeResult,
    /// Channels its data frames are drawn under, in order. A stacked decoder's frames keep the
    /// channel of what they explain (a flash command under MOSI, the data read under MISO), so
    /// every channel one of its frames is on counts.
    pub lanes: Vec<u32>,
    /// Its channels in the protocol's role order (SPI: CLK, CS, MOSI, MISO); for a stacked
    /// decoder those of the decoder it reads.
    pub channels: Vec<u32>,
    /// The decode following the capture while it is captured.
    pub live: Option<Live>,
}

/// Frames that carry data (bytes, words, samples): what the waveform's text row writes out.
pub fn is_data(kind: FrameKind) -> bool {
    matches!(kind, FrameKind::Data | FrameKind::Sample)
}

/// Whether a frame's channel is one the decoder's frames are drawn under.
fn has_lane(cfg: &DecoderConfig, f: &logica_protocols::types::Frame) -> bool {
    f.row == 0 && (cfg.input.is_some() || is_data(f.kind))
}

impl Decoder {
    /// `role_order`: the protocol's role keys in display order; roles it does not name follow.
    pub fn new(config: DecoderConfig, result: DecodeResult, role_order: &[&str]) -> Self {
        let lanes: BTreeSet<u32> =
            result.frames.iter().filter(|f| has_lane(&config, f)).map(|f| f.lane).collect();
        let named = role_order.iter().filter_map(|k| config.roles.get(*k).copied().flatten());
        let rest =
            config.roles.iter().filter(|(k, _)| !role_order.contains(&k.as_str())).filter_map(|(_, c)| *c);
        let mut channels: Vec<u32> = Vec::new();
        for c in named.chain(rest) {
            if !channels.contains(&c) {
                channels.push(c);
            }
        }
        Decoder { config, result, lanes: lanes.into_iter().collect(), channels, live: None }
    }

    /// Adds the lanes of frames from index `from` on.
    fn absorb(&mut self, from: usize) {
        for f in &self.result.frames[from.min(self.result.frames.len())..] {
            if has_lane(&self.config, f) && !self.lanes.contains(&f.lane) {
                let at = self.lanes.partition_point(|&l| l < f.lane);
                self.lanes.insert(at, f.lane);
            }
        }
    }

    /// Decodes what arrived since the last call; returns whether anything new was decoded. A
    /// failing live decode ends with a note and keeps what it decoded. `below` is the decode of
    /// the decoder a stacked decoder reads, already advanced.
    pub fn advance_live(&mut self, store: &CaptureStore, below: Option<&DecodeResult>) -> bool {
        let (from, packets) = (self.result.frames.len(), self.result.packets.len());
        let changed = match (self.live.as_mut(), below) {
            (None, _) => return false,
            (Some(Live::Wires(live)), _) => live.advance(store, &mut self.result),
            (Some(Live::Stack(live)), Some(below)) => Ok(live.advance(below, &mut self.result)),
            (Some(Live::Stack(_)), None) => Err("the decoder it reads is gone.".into()),
        };
        match changed {
            Ok(changed) => {
                self.forget_early(from, packets, store.first_sample());
                self.absorb(from);
                changed
            }
            Err(e) => {
                self.live = None;
                self.result.notes.push(format!("Live decoding stopped: {e}"));
                true
            }
        }
    }

    /// Forgets the frames and packets that began before `first` (a ring capture dropped samples
    /// they were decoded from, so the kept ones no longer support them). Returns how many of each
    /// it forgot.
    pub fn drop_before(&mut self, first: Sample) -> (usize, usize) {
        let r = &mut self.result;
        let had = (r.frames.len(), r.packets.len());
        r.frames.retain(|f| f.start >= first);
        r.packets.retain(|p| p.start >= first);
        (had.0 - r.frames.len(), had.1 - r.packets.len())
    }

    /// [`Decoder::drop_before`] among the frames and packets from these indices on: what was just
    /// decoded may have begun in a part dropped since.
    fn forget_early(&mut self, frames: usize, packets: usize, first: Sample) {
        if first > 0 {
            let r = &mut self.result;
            let (f, p) = (r.frames.split_off(frames), r.packets.split_off(packets));
            r.frames.extend(f.into_iter().filter(|f| f.start >= first));
            r.packets.extend(p.into_iter().filter(|p| p.start >= first));
        }
    }

    /// The decoder this one reads forgot `frames` and `packets` from its front.
    pub fn below_dropped(&mut self, frames: usize, packets: usize) {
        if let Some(Live::Stack(s)) = &mut self.live {
            s.shift(frames, packets);
        }
    }

    /// The capture ended at `end`: the decoder emits what is pending and stops following.
    /// `below` as for [`Decoder::advance_live`], already finished.
    pub fn finish_live(&mut self, store: &CaptureStore, end: Sample, below: Option<&DecodeResult>) -> bool {
        let Some(live) = self.live.take() else { return false };
        let from = self.result.frames.len();
        let done = match (live, below) {
            (Live::Wires(live), _) => live.finish(store, end, &mut self.result),
            (Live::Stack(live), Some(below)) => {
                live.finish(below, end, &mut self.result);
                Ok(())
            }
            (Live::Stack(_), None) => Err("the decoder it reads is gone.".into()),
        };
        if let Err(e) = done {
            self.result.notes.push(format!("Live decoding stopped: {e}"));
        }
        self.absorb(from);
        true
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Marker {
    pub id: String,
    /// Sample of the marker, or the start of a range note.
    pub at: Sample,
    /// End of a range note.
    pub end: Option<Sample>,
    pub label: String,
    pub note: Option<String>,
    /// Who placed it; agents' markers carry an "agent" badge in the window.
    pub by: Actor,
}

/// A tab's view (`docs/development/ui.md`): the visible range, cursors and selection.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct View {
    pub from: Sample,
    pub to: Sample,
    pub cursor_a: Option<Sample>,
    pub cursor_b: Option<Sample>,
    /// Selected range, start and end.
    pub selection: Option<(Sample, Sample)>,
}

pub struct Capture {
    pub meta: CaptureMeta,
    pub store: CaptureStore,
    /// The file it was opened from or last saved to.
    pub path: Option<PathBuf>,
    /// Whether the store reads from `path` itself (an opened or saved `.lacap`).
    pub backed_by_path: bool,
    pub decoders: BTreeMap<String, Decoder>,
    /// Virtual analog channels (ADR 0010).
    pub analog: BTreeMap<String, crate::analog::Analog>,
    pub markers: BTreeMap<String, Marker>,
    pub view: View,
    /// Bus groups: name to physical channels.
    pub groups: BTreeMap<String, Vec<u32>>,
    pub hidden: BTreeSet<u32>,
    /// Changes not in any file yet: a capture from a device, or edits since the last open or save.
    pub unsaved: bool,
}

impl Capture {
    pub fn seconds(&self, s: Sample) -> f64 {
        s as f64 / self.meta.sample_rate_hz
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ChannelEntry {
    pub index: u32,
    pub name: String,
    pub colour: Option<String>,
    pub hidden: bool,
    pub group: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct DecoderSummary {
    pub id: String,
    pub config: DecoderConfig,
    /// Channels its data appears under (SPI: MOSI and MISO; UART: RX and TX), in order; for a
    /// stacked decoder every channel one of its frames is on.
    pub lanes: Vec<u32>,
    /// Its channels in the protocol's role order (SPI: CLK, CS, MOSI, MISO): the order they are
    /// shown in, grouped under the decoder. A stacked decoder (`config.input`) has the channels
    /// of the decoder it reads.
    pub channels: Vec<u32>,
    pub frames: usize,
    pub packets: usize,
    pub problem_counts: BTreeMap<ProblemCode, u64>,
    pub notes: Vec<String>,
}

impl DecoderSummary {
    pub fn of(id: &str, d: &Decoder) -> Self {
        DecoderSummary {
            id: id.into(),
            config: d.config.clone(),
            lanes: d.lanes.clone(),
            channels: d.channels.clone(),
            frames: d.result.frames.len(),
            packets: d.result.packets.len(),
            problem_counts: d.result.problem_counts.clone(),
            notes: d.result.notes.clone(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct CaptureSummary {
    pub id: String,
    pub title: String,
    pub path: Option<String>,
    pub source: Source,
    pub sample_rate_hz: f64,
    pub sample_count: Sample,
    pub seconds: f64,
    pub state: CaptureState,
    /// Why the capture ended in failure; absent for a stop by the person, an end at a limit and a
    /// complete capture. A file saved before it existed has none either: there, not known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failure: Option<String>,
    /// Which limit the engine ended the capture at, before memory or disk ran out (ADR 0018);
    /// absent otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<logica_core::capture::LimitReached>,
    /// Where the kept part of a ring capture begins (ADR 0018): samples before it were dropped
    /// while capturing; sample numbers stay those since the capture's start. Absent (0) otherwise.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub first_sample: Sample,
    pub trigger: Option<Sample>,
    /// Samples left out of analysis (a start-up artefact).
    pub artefact: Option<(Sample, Sample)>,
    pub notes: Vec<Note>,
    pub channels: Vec<ChannelEntry>,
    pub decoders: Vec<DecoderSummary>,
    /// Virtual analog channels (ADR 0010).
    pub analog: Vec<crate::analog::AnalogSummary>,
    pub markers: Vec<Marker>,
    pub view: View,
    /// Decoder settings found in the file: for comparison, never used by detection.
    pub saved_decoders: Vec<SavedDecoder>,
    /// Closing it loses something: a capture from a device that was never saved, or decoders,
    /// markers, names or groups changed since the file was opened or saved.
    pub unsaved: bool,
}

impl CaptureSummary {
    pub fn of(id: &str, c: &Capture) -> Self {
        let group_of = |ch: u32| c.groups.iter().find(|(_, list)| list.contains(&ch)).map(|(g, _)| g.clone());
        CaptureSummary {
            id: id.into(),
            title: c.meta.title.clone(),
            path: c.path.as_ref().map(|p| p.display().to_string()),
            source: c.meta.source.clone(),
            sample_rate_hz: c.meta.sample_rate_hz,
            sample_count: c.store.sample_count(),
            seconds: c.seconds(c.store.sample_count()),
            state: c.meta.state,
            failure: c.meta.failure.clone(),
            limit: c.meta.limit.clone(),
            first_sample: c.store.first_sample(),
            trigger: c.meta.trigger,
            artefact: c.meta.artefact.as_ref().map(|a| (a.start, a.end)),
            notes: c.meta.notes.clone(),
            channels: c
                .meta
                .channels
                .iter()
                .map(|ch| ChannelEntry {
                    index: ch.index,
                    name: ch.name.clone(),
                    colour: ch.colour.clone(),
                    hidden: c.hidden.contains(&ch.index),
                    group: group_of(ch.index),
                })
                .collect(),
            decoders: c.decoders.iter().map(|(id, d)| DecoderSummary::of(id, d)).collect(),
            analog: c.analog.iter().map(|(id, a)| crate::analog::AnalogSummary::of(id, a)).collect(),
            markers: c.markers.values().cloned().collect(),
            view: c.view.clone(),
            saved_decoders: c.meta.saved_decoders.clone(),
            unsaved: c.unsaved,
        }
    }
}

/// What is saved with a capture in the `.lacap` index (`docs/formats/README.md`, "session state").
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct SavedSession {
    pub decoders: BTreeMap<String, DecoderConfig>,
    /// Virtual analog channel definitions; their values are computed again on open (`docs/formats/README.md`).
    #[serde(default)]
    pub analog: BTreeMap<String, crate::analog::AnalogConfig>,
    pub markers: Vec<Marker>,
    pub groups: BTreeMap<String, Vec<u32>>,
    pub hidden: Vec<u32>,
}

fn is_zero(s: &Sample) -> bool {
    *s == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decoders_saved_before_data_formats_existed_open_as_ascii() {
        let old =
            r#"{ "protocol": "uart", "roles": { "data": 0 }, "settings": { "baud": 9600 }, "name": "UART" }"#;
        let cfg: DecoderConfig = serde_json::from_str(old).unwrap();
        assert_eq!(cfg.data_format, DataFormat::Ascii);
    }
}
