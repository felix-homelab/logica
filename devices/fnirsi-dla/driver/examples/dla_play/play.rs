//! From a generated capture to the board's steps, and from what the analyser saw back to a capture
//! that can be compared with the original.

// times and counts as f64: exact far beyond any signal's length
#![allow(clippy::cast_precision_loss, clippy::cast_possible_truncation, clippy::cast_sign_loss)]

use logica_core::store::Level;
use logica_protocols::analyse::{Batching, analyse_capture, decode_store};
use logica_protocols::synth::{GenCapture, Lane};
use logica_protocols::types::{DecodeResult, Detection, Frame};
use logica_protocols::{Registry, registry};

/// How far an edge can be from its place on the wires, beyond the step it was put on: the board sends
/// single steps up to 13 ns late, and the analyser sees an edge at its next sample.
const EDGE_SECONDS: f64 = 35e-9;
/// How far apart the two clocks can run; 10 ppm were measured.
const CLOCKS_APART: f64 = 50e-6;

/// A capture as the board plays it: every input's level at each step.
pub struct Steps {
    pub step_hz: u32,
    /// Bit n for INn: the ones the capture has.
    pub inputs: u32,
    pub words: Vec<u32>,
}

impl Steps {
    /// Puts each edge on the step nearest to it.
    pub fn of(capture: &GenCapture, step_hz: u32) -> Result<Self, String> {
        let per_sample = f64::from(step_hz) / capture.rate;
        // the board takes them by fours
        let count = ((capture.sample_count as f64 * per_sample).ceil() as usize).next_multiple_of(4);
        let mut words = vec![0; count];
        let mut inputs = 0;
        for (index, name, lane) in &capture.channels {
            let bit =
                1u32.checked_shl(*index).ok_or_else(|| format!("{name} is beyond the board's inputs"))?;
            inputs |= bit;
            let mut high = lane.initial == Level::High;
            let (mut from, mut last) = (0, None);
            for &edge in &lane.edges {
                let step = ((edge as f64 * per_sample).round() as usize).min(count);
                if last == Some(step) {
                    return Err(format!(
                        "{name} has a pulse too short for {step_hz} steps a second, at step {step}"
                    ));
                }
                if high {
                    words[from..step].iter_mut().for_each(|word| *word |= bit);
                }
                (from, last, high) = (step, Some(step), !high);
            }
            if high {
                words[from..].iter_mut().for_each(|word| *word |= bit);
            }
        }
        Ok(Self { step_hz, inputs, words })
    }

    /// The first step at which a level changes.
    fn first_change(&self) -> Option<usize> {
        (1..self.words.len()).find(|&k| self.words[k] != self.words[0])
    }
}

/// Cuts the signal out of what the analyser captured, with its first edge where the first edge of
/// `steps` is, on the channels of `original`.
pub fn line_up(original: &GenCapture, steps: &Steps, seen: &GenCapture) -> Result<GenCapture, String> {
    let change = steps.first_change().ok_or("the signal has no edge")?;
    let of_input = |index: u32| {
        let found = seen.channels.iter().find(|channel| channel.0 == index);
        found.map(|channel| &channel.2).ok_or_else(|| format!("IN{index} was not captured"))
    };
    let mut first = None;
    for (index, _, _) in &original.channels {
        first = first.into_iter().chain(of_input(*index)?.edges.first().copied()).min();
    }
    let first = first.ok_or("no edge came: are the inputs wired?")?;
    let per_step = seen.rate / f64::from(steps.step_hz);
    let start = first.checked_sub((change as f64 * per_step).round() as u64);
    let start = start.ok_or("an edge came before the signal began")?;
    let count = (steps.words.len() as f64 * per_step) as u64;
    let mut channels = Vec::new();
    for (index, name, _) in &original.channels {
        let lane = of_input(*index)?;
        let edges = lane.edges.iter().map(|&edge| edge - start).take_while(|&edge| edge < count).collect();
        channels.push((*index, name.clone(), Lane { edges, ..Lane::new(seen.rate, lane.initial) }));
    }
    Ok(GenCapture { title: original.title.clone(), rate: seen.rate, sample_count: count, channels })
}

fn detect(capture: &GenCapture, registry: &Registry) -> Result<Vec<Detection>, String> {
    let store = capture.store().map_err(|error| error.to_string())?;
    let analysis = analyse_capture(&store, &capture.meta(), registry)?;
    Ok(analysis.chosen().cloned().collect())
}

fn decode(capture: &GenCapture, with: &Detection, registry: &Registry) -> Result<DecodeResult, String> {
    let store = capture.store().map_err(|error| error.to_string())?;
    let meta = capture.meta();
    let (protocol, roles) = (&with.protocol_id, &with.roles);
    decode_store(registry, &store, &meta, protocol, roles, &with.settings, Batching::Whole)
}

/// Whether what is detected in `seen` and decoded from it, with the settings found in the original, is
/// what the original gives. The first difference, or what was compared.
pub fn difference(original: &GenCapture, seen: &GenCapture, step_hz: u32) -> Result<String, String> {
    let registry = registry();
    let wanted = detect(original, &registry)?;
    let names = |list: &[Detection]| {
        let names: Vec<String> =
            list.iter().map(|d| format!("{} on {:?}", d.protocol_id, d.channels)).collect();
        if names.is_empty() { "nothing".into() } else { names.join(" and ") }
    };
    let [detection] = &wanted[..] else {
        return Err(format!("the original itself is detected as {}, not one protocol", names(&wanted)));
    };
    let (wanted, got) = (names(&wanted), names(&detect(seen, &registry)?));
    if got != wanted {
        return Err(format!("detected {got} instead of {wanted}"));
    }
    let expected = decode(original, detection, &registry)?;
    let decoded = decode(seen, detection, &registry)?;
    if expected.frames.is_empty() {
        return Err("the original itself decodes to nothing".into());
    }
    let seconds = |frame: &Frame, capture: &GenCapture| {
        (frame.start as f64 / capture.rate, frame.end as f64 / capture.rate)
    };
    for (k, want) in expected.frames.iter().enumerate() {
        let at = seconds(want, original);
        let place = format!("frame {} of {} at {:.6} s", k + 1, expected.frames.len(), at.0);
        let Some(got) = decoded.frames.get(k) else {
            return Err(format!("{place}, {}, is missing", said(want)));
        };
        // two edges are uncertain: the frame's own, and the one that lines the two captures up or,
        // for a duration, the one it is measured from
        let allowed = 2.0 * (0.5 / f64::from(step_hz) + EDGE_SECONDS) + at.1 * CLOCKS_APART;
        if !same_but_for_durations(&said(want), &said(got), allowed) {
            return Err(format!("{place} is {} instead of {}", said(got), said(want)));
        }
        let is = seconds(got, seen);
        let off = (is.0 - at.0).abs().max((is.1 - at.1).abs());
        if off > allowed {
            return Err(format!("{place}, {}, is {:.0} ns from its place", said(want), off * 1e9));
        }
    }
    if let Some(more) = decoded.frames.get(expected.frames.len()) {
        return Err(format!("after the last frame comes {}", said(more)));
    }
    let packets = |result: &DecodeResult| {
        // a title can name the packet's first sample, which the two rates count differently
        let title = |title: &str| title.split(" at sample ").next().unwrap_or_default().to_string();
        result.packets.iter().map(|p| (title(&p.title), p.streams.clone())).collect::<Vec<_>>()
    };
    if packets(&expected) != packets(&decoded) {
        return Err("the frames are right, but their packets are not".into());
    }
    if expected.notes != decoded.notes {
        return Err(format!("the decoder's notes are {:?} instead of {:?}", decoded.notes, expected.notes));
    }
    Ok(format!("{wanted}, {} frames", expected.frames.len()))
}

/// Whether two texts are the same, with the durations measured in them no more than `allowed` seconds
/// apart, beyond what their last digit leaves open.
pub fn same_but_for_durations(one: &str, other: &str, allowed: f64) -> bool {
    let (one, other): (Vec<&str>, Vec<&str>) = (one.split(' ').collect(), other.split(' ').collect());
    one.len() == other.len()
        && (0..one.len()).all(|k| {
            let unit = match one.get(k + 1).map(|unit| unit.trim_end_matches([')', ',', ':', ';'])) {
                Some("ns") => 1e-9,
                Some("µs") => 1e-6,
                Some("ms") => 1e-3,
                Some("s") => 1.0,
                _ => return one[k] == other[k],
            };
            let (Ok(a), Ok(b)) = (one[k].parse::<f64>(), other[k].parse::<f64>()) else {
                return one[k] == other[k];
            };
            let digit =
                |text: &str| 0.1f64.powi(text.split('.').nth(1).map_or(0, |after| after.len() as i32));
            (a - b).abs() * unit <= allowed + digit(one[k]).max(digit(other[k])) * unit
        })
}

/// All of a frame but its place.
fn said(frame: &Frame) -> String {
    let detail = frame.detail.as_deref().map(|detail| format!(" ({detail})")).unwrap_or_default();
    let problems: String = frame.problems.iter().map(|p| format!(", {:?}: {}", p.code, p.message)).collect();
    format!("{:?} {:?}{detail} on lane {} row {}{problems}", frame.kind, frame.label, frame.lane, frame.row)
}
