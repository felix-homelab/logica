//! A sink for the bench programs: each channel's edges, from whichever blocks the driver sends.

use logica_core::Sample;
use logica_core::capture::{ChannelInfo, Note};
use logica_core::store::Level;
use logica_device::{Block, BlockSink, DeviceError};

#[derive(Default)]
pub struct Edges {
    /// Edges are kept up to this sample; all of them are counted.
    pub keep: Sample,
    pub initial: Vec<Level>,
    pub edges: Vec<Vec<Sample>>,
    pub counts: Vec<u64>,
    pub first_edge: Vec<Option<Sample>>,
    /// Each channel's level after its last edge.
    high: Vec<bool>,
    /// Every channel is known up to here.
    pub end: Sample,
    pub trigger: Option<Sample>,
    pub notes: Vec<String>,
}

impl Edges {
    pub fn keeping(keep: Sample) -> Self {
        Self { keep, ..Self::default() }
    }

    fn edge(&mut self, slot: usize, at: Sample) {
        self.high[slot] = !self.high[slot];
        self.counts[slot] += 1;
        self.first_edge[slot].get_or_insert(at);
        if at < self.keep {
            self.edges[slot].push(at);
        }
    }
}

impl BlockSink for Edges {
    fn begin(&mut self, channels: &[ChannelInfo], initial: &[Level], _rate: f64) -> Result<(), DeviceError> {
        self.initial = initial.to_vec();
        self.high = initial.iter().map(|&level| level == Level::High).collect();
        self.edges = vec![Vec::new(); channels.len()];
        self.counts = vec![0; channels.len()];
        self.first_edge = vec![None; channels.len()];
        Ok(())
    }

    fn block(&mut self, block: Block<'_>) -> Result<(), DeviceError> {
        match block {
            Block::Transitions { slot, edges } => {
                for &at in edges {
                    self.edge(slot, at);
                }
            }
            Block::Advance { end } => self.end = end,
            // a busy signal comes as each sample's level: sample k in bit k % 64 of word k / 64
            Block::Bits { slot, start, words, count } => {
                for (at, &word) in (0..count).step_by(64).zip(words) {
                    let before = word << 1 | u64::from(self.high[slot]);
                    let in_word = (count - at).min(64);
                    let mut changes = (word ^ before) & (u64::MAX >> (64 - in_word));
                    while changes != 0 {
                        self.edge(slot, start + at + u64::from(changes.trailing_zeros()));
                        changes &= changes - 1;
                    }
                }
            }
            Block::Packed { .. } => {
                return Err(DeviceError::new("The driver sends no packed blocks."));
            }
        }
        Ok(())
    }

    fn note(&mut self, note: Note) {
        self.notes.push(note.message);
    }

    fn trigger(&mut self, at: Sample) {
        self.trigger = Some(at);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(index: u32) -> ChannelInfo {
        ChannelInfo { index, name: String::new(), colour: None, enabled: true, threshold_volts: None }
    }

    #[test]
    fn bits_and_edges_make_the_same_edges() {
        let mut sink = Edges::keeping(200);
        sink.begin(&[info(0)], &[Level::High], 1e6).unwrap();
        sink.block(Block::Transitions { slot: 0, edges: &[3] }).unwrap();
        // low to sample 10, then high over the word's end, and 3 samples of a last word whose
        // other bits are not samples
        let words = [!0u64 << 6, 0b011];
        sink.block(Block::Bits { slot: 0, start: 4, words: &words, count: 67 }).unwrap();
        sink.block(Block::Transitions { slot: 0, edges: &[250] }).unwrap();
        assert_eq!(sink.edges[0], [3, 10, 70], "edges past `keep` are not kept");
        assert_eq!((sink.counts[0], sink.first_edge[0]), (4, Some(3)));
    }
}
