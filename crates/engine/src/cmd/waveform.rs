//! `waveform.get`: what the window draws for a range (`docs/development/ui.md`). Zoomed in, every edge; zoomed out,
//! level-of-detail buckets (`docs/architecture.md`), so the answer's size follows the width in pixels, not the
//! length of the range.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use logica_core::Sample;
use logica_core::store::Level;
use logica_protocols::format::value_as;
use logica_protocols::types::{DataFormat, FrameKind, Packet};

use crate::contract::{CommandError, ErrorCode};
use crate::engine::{Ctx, Done, Engine, err};
use crate::state::{DecoderConfig, is_data};

use super::out;

/// Most buckets (pixel columns) per request.
pub const MAX_BUCKETS: u32 = 8192;

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WaveformIn {
    pub capture: String,
    pub from: Sample,
    /// End sample (exclusive); limited to the capture's length.
    pub to: Sample,
    /// Pixel columns to fill (1 to 8192).
    pub buckets: u32,
    /// Physical channels; the visible ones when absent.
    pub channels: Option<Vec<u32>>,
    /// Include decoder frames (default true).
    pub decoders: Option<bool>,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct WaveTrace {
    pub channel: u32,
    /// Level just before `from` (the capture's first level when `from` is 0): the edges switch
    /// it, including one at `from` itself.
    pub start_level: Level,
    /// Every edge in the range (first samples at a new level), when there are few enough to draw.
    pub edges: Option<Vec<Sample>>,
    /// Otherwise transitions per bucket of `bucket` samples from `from`.
    pub counts: Option<Vec<u32>>,
    /// And the level at the start of each bucket: "0" or "1" per bucket.
    pub levels: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct WaveFrame {
    pub start: Sample,
    pub end: Sample,
    pub label: String,
    pub kind: FrameKind,
    /// Physical channel it is drawn under: one of the decoder's data channels (`lanes` in the
    /// session); frames on another channel (an I2C start on SCL) go under the first of them.
    pub lane: u32,
    pub problem: bool,
    /// For data frames: the value in the decoder's data format ("A", "65", "01000001").
    pub text: Option<String>,
    /// Packet it belongs to: neighbours in one packet join into a string in the text row.
    pub packet: u64,
}

/// A whole packet (a UART line, an I2C transaction) for a decoder's packet line.
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct WavePacket {
    pub start: Sample,
    pub end: Sample,
    /// Its data in the decoder's data format, each stream named where the name says more than
    /// the channel does ("Write to 0x50: 00 10", "MOSI: 9F | MISO: EF 40 18"); the packet's
    /// title when it carries no data.
    pub text: String,
    /// Whether one of its frames has a problem.
    pub problem: bool,
}

/// Bytes of one stream written out at most; a packet line is a glance, the table has it all.
const PACKET_BYTES: usize = 64;

fn packet_line_text(p: &Packet, cfg: &DecoderConfig) -> String {
    let bytes = |b: &[u8]| {
        let shown = &b[..b.len().min(PACKET_BYTES)];
        // as the frames above write them: ASCII runs together, the other formats with spaces
        let sep = if cfg.data_format == DataFormat::Ascii { "" } else { " " };
        let mut t =
            shown.iter().map(|&v| value_as(f64::from(v), cfg.data_format)).collect::<Vec<_>>().join(sep);
        if b.len() > shown.len() {
            t.push('…');
        }
        t
    };
    // a stream named after a signal ("RX", "MOSI"), its role or its channel says nothing the row
    // does not; "Write to 0x50" does
    let plain = |label: &str| {
        label.starts_with("channel ")
            || (label.len() <= 4 && label.chars().all(|c| c.is_ascii_uppercase()))
            || cfg.roles.keys().any(|role| role.eq_ignore_ascii_case(label))
    };
    match p.streams.as_slice() {
        [] => p.title.clone(),
        [one] if plain(&one.label) => bytes(&one.bytes),
        many => {
            many.iter().map(|s| format!("{}: {}", s.label, bytes(&s.bytes))).collect::<Vec<_>>().join(" | ")
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct WaveDecoder {
    pub id: String,
    pub name: String,
    /// Frames in the range, when there are few enough to draw one by one.
    pub frames: Option<Vec<WaveFrame>>,
    /// Otherwise stretches of frames closer than a bucket, per channel drawn under, as
    /// (start, end, any problem, lane).
    pub spans: Option<Vec<(Sample, Sample, bool, u32)>>,
    /// With the decoder's packet line on: the packets in the range, when there are few enough
    /// to draw one by one.
    pub packets: Option<Vec<WavePacket>>,
    /// Otherwise stretches of packets closer than a bucket, as (start, end, any problem).
    pub packet_spans: Option<Vec<(Sample, Sample, bool)>>,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct WaveformOut {
    pub from: Sample,
    pub to: Sample,
    /// Samples per bucket (at least 1).
    pub bucket: u64,
    pub traces: Vec<WaveTrace>,
    pub decoders: Vec<WaveDecoder>,
}

fn level_char(l: Level) -> char {
    if l == Level::High { '1' } else { '0' }
}

pub(crate) fn get(e: &mut Engine, _: &Ctx, i: WaveformIn) -> Result<Done, CommandError> {
    let c = e.capture(&i.capture)?;
    let count = c.store.sample_count();
    let to = i.to.min(count);
    if i.from >= to {
        return Err(err(
            ErrorCode::InvalidInput,
            format!("The range is empty: choose from < to inside 0 to {count}."),
        ));
    }
    if i.buckets == 0 || i.buckets > MAX_BUCKETS {
        return Err(err(
            ErrorCode::InvalidInput,
            format!("The number of buckets must be 1 to {MAX_BUCKETS}; {} was asked for.", i.buckets),
        ));
    }
    let span = to - i.from;
    let bucket = span.div_ceil(u64::from(i.buckets)).max(1);
    let n = usize::try_from(span.div_ceil(bucket)).unwrap_or(0);
    // edges are cheap to draw while there are about two per pixel column or fewer
    let edge_limit = u64::from(i.buckets) * 2;
    let wanted: Vec<u32> = match &i.channels {
        Some(list) => list.clone(),
        None => c.meta.channels.iter().map(|ch| ch.index).filter(|x| !c.hidden.contains(x)).collect(),
    };
    let fail = |x: logica_core::store::StoreError| err(ErrorCode::Failed, x.to_string());
    let mut traces = Vec::with_capacity(wanted.len());
    for ch in wanted {
        let slot = c.meta.channels.iter().position(|x| x.index == ch).ok_or_else(|| {
            err(ErrorCode::NotFound, format!("Channel {ch} is not in capture {}.", i.capture))
        })?;
        // the level before `from`, so an edge exactly at `from` is not counted twice (a view that
        // started on an edge was drawn inverted)
        let before =
            |s: Sample| if s == 0 { c.store.initial_level(slot) } else { c.store.level_at(slot, s - 1) };
        let start_level = before(i.from).map_err(fail)?;
        let total = c.store.transitions_in(slot, i.from, to).map_err(fail)?;
        if total <= edge_limit {
            let edges = c.store.edges_in(slot, i.from, to).map_err(fail)?;
            traces.push(WaveTrace {
                channel: ch,
                start_level,
                edges: Some(edges),
                counts: None,
                levels: None,
            });
        } else {
            let lod = c.store.lod(slot, i.from, bucket, n).map_err(fail)?;
            let counts = lod.iter().map(|b| u32::try_from(b.transitions).unwrap_or(u32::MAX)).collect();
            let levels = lod.iter().map(|b| level_char(b.start_level)).collect();
            traces.push(WaveTrace {
                channel: ch,
                start_level,
                edges: None,
                counts: Some(counts),
                levels: Some(levels),
            });
        }
    }
    let mut decoders = Vec::new();
    if i.decoders.unwrap_or(true) {
        for (id, d) in &c.decoders {
            let inside: Vec<&logica_protocols::types::Frame> =
                d.result.frames.iter().filter(|f| f.row == 0 && f.end > i.from && f.start < to).collect();
            let lane = |l: u32| match d.lanes.first() {
                Some(&first) if !d.lanes.contains(&l) => first,
                _ => l,
            };
            let (frames, spans) = if inside.len() as u64 <= u64::from(i.buckets) {
                let frames = inside
                    .iter()
                    .map(|f| WaveFrame {
                        start: f.start,
                        end: f.end,
                        label: f.label.clone(),
                        kind: f.kind,
                        lane: lane(f.lane),
                        problem: !f.problems.is_empty(),
                        text: f.value.filter(|_| is_data(f.kind)).map(|v| value_as(v, d.config.data_format)),
                        packet: f.packet,
                    })
                    .collect();
                (Some(frames), None)
            } else {
                let mut spans: Vec<(Sample, Sample, bool, u32)> = Vec::new();
                let mut sorted = inside;
                sorted.sort_by_key(|f| (lane(f.lane), f.start));
                for f in sorted {
                    let problem = !f.problems.is_empty();
                    let l = lane(f.lane);
                    match spans.last_mut() {
                        Some(last) if last.3 == l && f.start <= last.1.saturating_add(bucket) => {
                            last.1 = last.1.max(f.end);
                            last.2 |= problem;
                        }
                        _ => spans.push((f.start, f.end, problem, l)),
                    }
                }
                (None, Some(spans))
            };
            let (packets, packet_spans) = if d.config.packet_line {
                let troubled: std::collections::BTreeSet<u64> = d
                    .result
                    .frames
                    .iter()
                    .filter(|f| !f.problems.is_empty() && f.end > i.from && f.start < to)
                    .map(|f| f.packet)
                    .collect();
                let inside: Vec<&Packet> =
                    d.result.packets.iter().filter(|p| p.end > i.from && p.start < to).collect();
                if inside.len() as u64 <= u64::from(i.buckets) {
                    let packets = inside
                        .iter()
                        .map(|p| WavePacket {
                            start: p.start,
                            end: p.end,
                            text: packet_line_text(p, &d.config),
                            problem: troubled.contains(&p.index),
                        })
                        .collect();
                    (Some(packets), None)
                } else {
                    let mut spans: Vec<(Sample, Sample, bool)> = Vec::new();
                    for p in inside {
                        let problem = troubled.contains(&p.index);
                        match spans.last_mut() {
                            Some(last) if p.start <= last.1.saturating_add(bucket) => {
                                last.1 = last.1.max(p.end);
                                last.2 |= problem;
                            }
                            _ => spans.push((p.start, p.end, problem)),
                        }
                    }
                    (None, Some(spans))
                }
            } else {
                (None, None)
            };
            decoders.push(WaveDecoder {
                id: id.clone(),
                name: d.config.name.clone(),
                frames,
                spans,
                packets,
                packet_spans,
            });
        }
    }
    Ok(Done::query(out(&WaveformOut { from: i.from, to, bucket, traces, decoders })))
}
