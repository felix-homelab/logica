//! Stacked decoders (ADR 0015, `docs/architecture.md`): a decoder that reads what another decoder
//! decoded instead of channels. SPI flash commands are spoken inside SPI frames and the memory
//! addresses of an EEPROM inside I2C transactions, so their decoders sit on an SPI or I2C decoder
//! and take its frames and packets.
//!
//! A stacked decoder is a [`Layer`]: it is handed one packet of the decoder below at a time (a
//! chip-select frame, an I2C transaction) with that packet's frames, once the packet is complete.
//! What it emits for a packet depends only on that packet and on what it remembers of earlier
//! ones, so the output is the same however the decoder below was fed, and for snapshot and restore
//! in between: the batching rules of streaming decoders hold for a stack as a whole.

use std::collections::VecDeque;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use logica_core::Sample;

use crate::stream::{Out, Output};
use crate::types::{Frame, Packet, Settings};

/// The decoder a stacked decoder reads.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Below {
    /// Its protocol's id, such as `spi`.
    pub protocol: String,
    /// Its settings with defaults applied.
    pub settings: Settings,
    /// The roles it has a channel for, such as `clk`, `cs`, `mosi`.
    pub roles: Vec<String>,
}

/// What a stacked decoder is created from.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StackSetup {
    pub sample_rate_hz: f64,
    pub below: Below,
    /// The stacked decoder's own settings with defaults applied.
    pub settings: Settings,
}

/// A decoder fed by the output of another decoder.
pub trait StackedDecoder: Send {
    /// What the decoder below emitted since the last push, in its order. A packet comes once it
    /// is complete, after all of its frames.
    fn push(&mut self, frames: &[Frame], packets: &[Packet]);
    /// The decoder below has finished: the capture ends at `end`.
    fn finish(&mut self, end: Sample);
    /// Frames, complete packets and notes since the last drain.
    fn drain(&mut self) -> Output;
    /// The whole state as data, to resume later.
    fn snapshot(&self) -> serde_json::Value;
}

/// The protocol-specific part of a stacked decoder.
pub trait Layer: Send + Serialize + DeserializeOwned + 'static {
    /// One complete packet of the decoder below with its frames, in order.
    fn transaction(&mut self, packet: &Packet, frames: &[Frame], out: &mut Out);
    /// Called once, after the last packet.
    fn at_end(&mut self, _end: Sample, _out: &mut Out) {}
}

#[derive(Serialize, Deserialize)]
#[serde(bound = "")]
struct Driver<L: Layer> {
    layer: L,
    /// Frames whose packet is not complete yet.
    waiting: VecDeque<Frame>,
    out: Out,
    ended: bool,
}

impl<L: Layer> StackedDecoder for Driver<L> {
    fn push(&mut self, frames: &[Frame], packets: &[Packet]) {
        if self.ended {
            return;
        }
        self.waiting.extend(frames.iter().cloned());
        for p in packets {
            let mut own = Vec::new();
            while self.waiting.front().is_some_and(|f| f.packet <= p.index) {
                let Some(f) = self.waiting.pop_front() else { break };
                // frames from before the first packet carry its index too
                if f.packet == p.index && f.end > p.start {
                    own.push(f);
                }
            }
            self.layer.transaction(p, &own, &mut self.out);
        }
    }

    fn finish(&mut self, end: Sample) {
        if self.ended {
            return;
        }
        self.ended = true;
        self.waiting.clear();
        self.layer.at_end(end, &mut self.out);
        self.out.finish();
    }

    fn drain(&mut self) -> Output {
        self.out.drain()
    }

    fn snapshot(&self) -> serde_json::Value {
        serde_json::to_value(self).unwrap_or(serde_json::Value::Null)
    }
}

/// Wraps a layer as a stacked decoder, or restores one from a snapshot.
pub fn decoder<L: Layer>(
    layer: L,
    snapshot: Option<serde_json::Value>,
) -> Result<Box<dyn StackedDecoder>, String> {
    if let Some(v) = snapshot {
        let d: Driver<L> = serde_json::from_value(v)
            .map_err(|e| format!("The saved decoder state cannot be read ({e})."))?;
        return Ok(Box::new(d));
    }
    Ok(Box::new(Driver { layer, waiting: VecDeque::new(), out: Out::new(true), ended: false }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stream::NewFrame;
    use crate::types::FrameKind;

    /// Says how many frames each packet had.
    #[derive(Default, Serialize, Deserialize)]
    struct Count {
        packets: u64,
    }

    impl Layer for Count {
        fn transaction(&mut self, p: &Packet, frames: &[Frame], out: &mut Out) {
            self.packets += 1;
            out.open_packet(p.start, format!("{} frames", frames.len()));
            out.add(NewFrame::new(p.start, p.end, 0, FrameKind::Info, p.title.clone()));
        }
        fn at_end(&mut self, _: Sample, out: &mut Out) {
            out.note(format!("{} packets", self.packets));
        }
    }

    fn frame(start: Sample, packet: u64) -> Frame {
        Frame {
            start,
            end: start + 5,
            lane: 0,
            kind: FrameKind::Data,
            value: None,
            label: String::new(),
            detail: None,
            problems: Vec::new(),
            packet,
            row: 0,
        }
    }

    fn packet(index: u64, start: Sample) -> Packet {
        Packet { index, start, end: start + 20, title: format!("p{index}"), streams: Vec::new() }
    }

    #[test]
    fn a_packet_is_handed_over_with_its_own_frames_however_they_arrive() {
        // a frame before the first packet, two frames of packet 0, one of packet 1
        let frames = [frame(2, 0), frame(10, 0), frame(16, 0), frame(40, 1)];
        let packets = [packet(0, 10), packet(1, 40)];
        let titles = |d: &mut Box<dyn StackedDecoder>| -> Vec<String> {
            d.finish(100);
            let o = d.drain();
            assert_eq!(o.notes, ["2 packets"]);
            assert_eq!(o.frames.iter().map(|f| f.label.as_str()).collect::<Vec<_>>(), ["p0", "p1"]);
            o.packets.into_iter().map(|p| p.title).collect()
        };
        let mut whole = decoder(Count::default(), None).unwrap();
        whole.push(&frames, &packets);
        assert_eq!(titles(&mut whole), ["2 frames", "1 frames"]);

        // frames first, each packet later, with a snapshot and restore in between
        let mut d = decoder(Count::default(), None).unwrap();
        d.push(&frames[..3], &[]);
        d.push(&frames[3..], &packets[..1]);
        let mut d = decoder(Count::default(), Some(d.snapshot())).unwrap();
        d.push(&[], &packets[1..]);
        assert_eq!(titles(&mut d), ["2 frames", "1 frames"]);
    }

    #[test]
    fn nothing_is_taken_after_the_end() {
        let mut d = decoder(Count::default(), None).unwrap();
        d.finish(10);
        d.push(&[frame(1, 0)], &[packet(0, 0)]);
        d.finish(20);
        let o = d.drain();
        assert_eq!((o.packets.len(), o.notes), (0, vec!["0 packets".to_string()]));
    }
}
