//! The detection window (`docs/architecture.md`): from the end of a start-up artefact, at most 2^26 samples and at
//! most [`MAX_WINDOW_EDGES`] edges per channel, so detection stays fast on huge captures.

use logica_core::capture::CaptureMeta;
use logica_core::store::{CaptureStore, StoreResult};
use logica_core::{Level, Sample};

/// Longest detection window: 2^26 samples (67 M), enough for every fixture whole.
pub const MAX_WINDOW: u64 = 1 << 26;
/// Most edges per channel in a detection window; a busier channel shortens the window.
pub const MAX_WINDOW_EDGES: usize = 1 << 20;

/// One channel inside the window.
#[derive(Clone, Debug, PartialEq)]
pub struct WinChannel {
    /// Physical channel number.
    pub index: u32,
    /// Slot in the store.
    pub slot: usize,
    pub name: String,
    /// Level just before the window.
    pub initial: Level,
    /// Edges inside the window, absolute samples.
    pub edges: Vec<Sample>,
}

impl WinChannel {
    /// Level at absolute sample `s` inside the window.
    pub fn level_at(&self, s: Sample) -> Level {
        let n = self.edges.partition_point(|&e| e <= s);
        if n % 2 == 1 { !self.initial } else { self.initial }
    }

    /// Level of pulse `i` (from edge `i` to edge `i + 1`).
    pub fn pulse_level(&self, i: usize) -> Level {
        logica_core::measure::pulse_level(self.initial, i)
    }

    /// Index of the first edge at or after `s`.
    pub fn lower_bound(&self, s: f64) -> usize {
        self.edges.partition_point(|&e| (e as f64) < s)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Window {
    pub start: Sample,
    pub end: Sample,
    pub channels: Vec<WinChannel>,
    /// Why the window is shorter than the capture, if it is.
    pub note: Option<String>,
}

impl Window {
    /// The window of `store` starting at `from` (usually the end of a start-up artefact).
    pub fn from_store(store: &CaptureStore, meta: &CaptureMeta, from: Sample) -> StoreResult<Window> {
        Self::from_store_range(store, meta, from, Sample::MAX)
    }

    /// The window of `store` over `[from, to)` (at most 2^26 samples and 2^20 edges per channel).
    pub fn from_store_range(
        store: &CaptureStore,
        meta: &CaptureMeta,
        from: Sample,
        to: Sample,
    ) -> StoreResult<Window> {
        let count = store.sample_count().min(to);
        let start = from.min(count);
        let mut end = count.min(start.saturating_add(MAX_WINDOW));
        let mut note = (end < count).then(|| {
            format!(
                "Detection looked at the first {} samples after the start; the capture is longer.",
                end - start
            )
        });
        // a channel with too many edges shortens the window for all
        let mut edges = Vec::with_capacity(store.slots());
        for slot in 0..store.slots() {
            let mut list = Vec::new();
            for e in store.edges(slot, start, end)? {
                let e = e?;
                if list.len() == MAX_WINDOW_EDGES {
                    end = e;
                    note = Some(format!(
                        "Detection stopped at sample {e}, where a channel had changed level {MAX_WINDOW_EDGES} times."
                    ));
                    break;
                }
                list.push(e);
            }
            edges.push(list);
        }
        let mut channels = Vec::with_capacity(store.slots());
        for ((slot, info), mut edges) in meta.channels.iter().enumerate().zip(edges) {
            let initial =
                if start == 0 { store.initial_level(slot)? } else { store.level_at(slot, start - 1)? };
            // read before a later channel shortened the window
            edges.truncate(edges.partition_point(|&e| e < end));
            channels.push(WinChannel { index: info.index, slot, name: info.name.clone(), initial, edges });
        }
        Ok(Window { start, end, channels, note })
    }

    /// A window over channels given directly (generated examples, tests).
    pub fn from_channels(channels: Vec<WinChannel>, start: Sample, end: Sample) -> Window {
        Window { start, end, channels, note: None }
    }

    pub fn channel(&self, index: u32) -> Option<&WinChannel> {
        self.channels.iter().find(|c| c.index == index)
    }

    pub fn samples(&self) -> u64 {
        self.end - self.start
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::synth::{Lane, make_capture};

    #[test]
    fn a_busy_channel_shortens_the_window_for_every_channel() {
        let rate = 1e6;
        let busy: Vec<Sample> = (0..MAX_WINDOW_EDGES as u64 + 50).map(|i| 10 + 2 * i).collect();
        let cut = busy[MAX_WINDOW_EDGES];
        // read first, before the busy channel moves the end: one edge inside, two past the cut
        let calm = vec![100, cut, cut + 7];
        let lane = |edges: &[Sample]| Lane { edges: edges.to_vec(), ..Lane::low(rate) };
        let g = make_capture("busy", rate, 3.0, vec![(0, "calm", lane(&calm)), (1, "busy", lane(&busy))]);
        let w = Window::from_store(&g.store().unwrap(), &g.meta(), 0).unwrap();
        assert_eq!((w.start, w.end), (0, cut));
        assert_eq!(w.channels[1].edges, busy[..MAX_WINDOW_EDGES]);
        assert_eq!(w.channels[0].edges, [100]);
        assert!(w.note.as_deref().is_some_and(|n| n.contains(&format!("sample {cut}"))), "{:?}", w.note);

        // nothing is cut where no channel is that busy
        let g = make_capture("calm", rate, 3.0, vec![(0, "calm", lane(&calm))]);
        let w = Window::from_store(&g.store().unwrap(), &g.meta(), 50).unwrap();
        assert_eq!((w.start, w.end, w.note.clone()), (50, 3_000_000, None));
        assert_eq!(w.channels[0].edges, calm);
    }
}
