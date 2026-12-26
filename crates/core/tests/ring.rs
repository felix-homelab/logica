//! A ring capture keeps only its newest part (ADR 0018): whole chunks are dropped at the head of
//! every channel, sample indices stay as they were, reads before the first kept sample are refused
//! with the reason, dropped blobs are released to the backing, and a saved ring capture keeps its
//! sample numbers and opens with the same first sample.

#![allow(clippy::cast_possible_truncation)]

mod common;

use std::io;
use std::sync::{Arc, Mutex};

use common::*;
use logica_core::capture::{CaptureMeta, CaptureState, ChannelInfo, Source, SourceKind};
use logica_core::io::{MemFile, RandomAccess};
use logica_core::lacap;
use logica_core::store::CaptureStore;
use logica_core::{Level, Sample};

/// A memory file that records what was released.
#[derive(Default)]
struct Releasing {
    inner: MemFile,
    released: Mutex<Vec<(u64, u64)>>,
}

impl RandomAccess for Releasing {
    fn size(&self) -> io::Result<u64> {
        self.inner.size()
    }
    fn read_exact_at(&self, offset: u64, buf: &mut [u8]) -> io::Result<()> {
        // a released range is never read again
        let released = self.released.lock().unwrap();
        let end = offset + buf.len() as u64;
        assert!(
            released.iter().all(|&(o, l)| end <= o || offset >= o + l),
            "read of released bytes at {offset}"
        );
        self.inner.read_exact_at(offset, buf)
    }
    fn write_all_at(&self, offset: u64, data: &[u8]) -> io::Result<()> {
        self.inner.write_all_at(offset, data)
    }
    fn set_len(&self, len: u64) -> io::Result<()> {
        self.inner.set_len(len)
    }
    fn sync(&self) -> io::Result<()> {
        Ok(())
    }
    fn release(&self, offset: u64, len: u64) {
        self.released.lock().unwrap().push((offset, len));
    }
}

fn meta(channels: usize) -> CaptureMeta {
    CaptureMeta {
        id: "c1".into(),
        title: "Ring".into(),
        source: Source { kind: SourceKind::Synthetic, detail: "tests".into() },
        sample_rate_hz: 100e6,
        trigger: Some(5),
        channels: (0..channels)
            .map(|i| ChannelInfo {
                index: i as u32,
                name: format!("CH{i}"),
                colour: None,
                enabled: true,
                threshold_volts: None,
            })
            .collect(),
        segments: vec![],
        notes: vec![],
        state: CaptureState::Aborted,
        failure: None,
        limit: None,
        artefact: None,
        saved_decoders: vec![],
    }
}

fn models(count: u64) -> Vec<Model> {
    let with_edges_at_chunk_starts =
        [C / 2, 5 * C + 3, 6 * C, 7 * C].into_iter().filter(|&e| e < count).collect();
    vec![
        mixed_model(21, 0, count, Level::Low),
        Model { initial: Level::High, edges: with_edges_at_chunk_starts },
        Model { initial: Level::Low, edges: vec![] },
    ]
}

/// Checks that `s` reads like `models` from its first sample on, and refuses before it.
fn check(s: &CaptureStore, models: &[Model]) {
    let (first, end) = (s.first_sample(), s.sample_count());
    // what a decoder is given: the levels just before the first sample, and every edge from it on
    let slots: Vec<usize> = (0..models.len()).collect();
    let mut m = s.merger(&slots, 0, end).unwrap();
    let before = |m: &Model| if first == 0 { m.initial } else { m.level_at(first - 1) };
    assert_eq!(m.start_levels(), models.iter().map(before).collect::<Vec<_>>());
    let merged = m.rest().unwrap().edges;
    for (slot, m) in models.iter().enumerate() {
        let own = merged.iter().filter(|e| usize::from(e.slot) == slot);
        let want: Vec<_> = m.edges_in(first, end).into_iter().map(|e| (e, m.level_at(e))).collect();
        assert_eq!(own.map(|e| (e.sample, e.level)).collect::<Vec<_>>(), want, "slot {slot} merged");
    }
    for (slot, m) in models.iter().enumerate() {
        assert_eq!(s.edges_in(slot, 0, end).unwrap(), m.edges_in(first, end), "slot {slot} from 0");
        assert_eq!(s.edges_in(slot, first, end).unwrap(), m.edges_in(first, end), "slot {slot}");
        assert_eq!(s.transitions_in(slot, 0, end).unwrap(), m.transitions_in(first, end), "slot {slot}");
        assert_eq!(s.level_at(slot, first).unwrap(), m.level_at(first), "slot {slot} at the first sample");
        assert_eq!(s.level_at(slot, end - 1).unwrap(), m.level_at(end - 1));
        if first > 0 {
            let e = s.level_at(slot, first - 1).unwrap_err().to_string();
            assert_eq!(
                e,
                format!(
                    "Sample {} was dropped: this capture keeps only its newest part, from sample {first} on.",
                    first - 1
                )
            );
            // drawing from 0 shows nothing before the first sample, at the level it begins with
            let lod = s.lod(slot, 0, first, 2).unwrap();
            assert_eq!((lod[0].transitions, lod[0].start_level), (0, m.level_at(first)));
        }
    }
}

#[test]
fn a_ring_keeps_the_newest_chunks_and_releases_the_rest() {
    let count = 10 * C + 1234;
    let ms = models(count);
    let file = Arc::new(Releasing::default());
    let levels: Vec<Level> = ms.iter().map(|m| m.initial).collect();
    let mut s = lacap::new_capture(file.clone(), &levels, 3 << 20).unwrap();
    let keep = 3 * C;
    let piece = C / 2;
    let mut start = 0;
    while start < count {
        let n = piece.min(count - start);
        for (slot, m) in ms.iter().enumerate() {
            s.push_bits(slot, start, &m.bits(start, n), n).unwrap();
        }
        start += n;
        let first = s.drop_before(s.sample_count().saturating_sub(keep));
        assert_eq!(first % C, 0, "whole chunks only");
        assert!(s.sample_count() - first <= keep + C, "at most a chunk more than asked");
        check(&s, &ms);
    }
    assert_eq!(s.first_sample(), 7 * C);
    assert!(!file.released.lock().unwrap().is_empty(), "dropped blobs were released");
    s.finish(count).unwrap();
    check(&s, &ms);
    assert!(s.chunks(0).unwrap().len() <= 6, "the dropped head is one summary");

    // saved, it keeps its sample numbers and where it begins
    let copy = MemFile::new();
    lacap::save_as(&s, &meta(3), &serde_json::json!({}), &copy).unwrap();
    let o = lacap::open(Arc::new(MemFile::from_bytes(copy.to_bytes())), 1 << 30).unwrap();
    assert_eq!((o.store.first_sample(), o.store.sample_count()), (7 * C, count));
    check(&o.store, &ms);
    assert_same(&s, &o.store);
    // saved in place (its own working file) too
    lacap::save(&s, &meta(3), &serde_json::json!({})).unwrap();
    let o = lacap::open(Arc::new(MemFile::from_bytes(file.inner.to_bytes())), 1 << 30).unwrap();
    assert_eq!(o.store.first_sample(), 7 * C);
    assert_same(&s, &o.store);
}

#[test]
fn dropping_stops_at_what_every_channel_completed() {
    let mut s = CaptureStore::new(&[Level::Low, Level::Low], Arc::new(MemFile::new()), 16, 1 << 20);
    s.push_edges(0, &[5, C + 5, 4 * C + 5]).unwrap();
    s.extend(0, 6 * C).unwrap();
    s.extend(1, 2 * C + 10).unwrap();
    // channel 1 completed two chunks: nothing past them is dropped
    assert_eq!(s.drop_before(5 * C), 2 * C);
    assert_eq!(s.drop_before(C), 2 * C, "never back");
    assert_eq!(s.edges_in(0, 0, s.sample_count()).unwrap(), Vec::<Sample>::new());
    s.extend(1, 6 * C).unwrap();
    assert_eq!(s.drop_before(5 * C + 7), 5 * C);
    assert!(s.edges_in(0, 0, 6 * C).unwrap().is_empty(), "the edge at 4C+5 went with its chunk");
    assert_eq!(s.level_at(0, 5 * C).unwrap(), Level::High, "three edges: high after them");
}

#[test]
fn a_number_of_bytes_to_keep_counts_whole_chunks() {
    let mut s = CaptureStore::new(&[Level::Low], Arc::new(MemFile::new()), 16, 1 << 30);
    // 100 edges in each of 6 chunks: 400 bytes of offsets each
    for k in 0..6 {
        let edges: Vec<Sample> = (0..100).map(|i| k * C + 1 + i * 10).collect();
        s.push_edges(0, &edges).unwrap();
    }
    s.extend(0, 6 * C).unwrap();
    assert_eq!(s.keep_bytes_from(10_000), 0, "everything fits");
    assert_eq!(s.keep_bytes_from(1_200), 3 * C);
    assert_eq!(s.keep_bytes_from(1_199), 4 * C);
    assert_eq!(s.keep_bytes_from(0), 6 * C);
    s.drop_before(s.keep_bytes_from(800));
    assert_eq!(s.first_sample(), 4 * C);
}

#[test]
fn a_saved_first_sample_that_does_not_fit_is_damage() {
    let ms = models(6 * C);
    let mut s =
        CaptureStore::new(&[Level::Low, Level::High, Level::Low], Arc::new(MemFile::new()), 16, 1 << 30);
    for (slot, m) in ms.iter().enumerate() {
        s.push_edges(slot, &m.edges).unwrap();
    }
    s.finish(6 * C).unwrap();
    assert!(s.set_first_sample(C + 1).is_err(), "not a chunk start");
    assert!(s.set_first_sample(C).is_err(), "channel 0 has edges before it");
    assert!(s.set_first_sample(7 * C).is_err(), "past the end");
    s.set_first_sample(0).unwrap();
}

#[test]
fn random_pieces_and_drops_read_like_the_model_from_the_first_sample_on() {
    for seed in 1..=6u64 {
        let mut rng = Rng(seed);
        let count = (4 + rng.below(5)) * C + rng.below(C);
        let ms = vec![
            mixed_model(seed, 0, count, Level::Low),
            Model { initial: Level::High, edges: vec![rng.below(count - 1) + 1] },
        ];
        let file = Arc::new(Releasing::default());
        let mut s =
            lacap::new_capture(file.clone(), &[Level::Low, Level::High], (1 + rng.below(4) as usize) << 20)
                .unwrap();
        let mut start = 0;
        while start < count {
            let n = (1 + rng.below(C)).min(count - start);
            for (slot, m) in ms.iter().enumerate() {
                s.push_bits(slot, start, &m.bits(start, n), n).unwrap();
            }
            start += n;
            if rng.below(3) == 0 {
                s.drop_before(rng.below(s.sample_count() + 1));
            }
            check(&s, &ms);
        }
        s.finish(count).unwrap();
        check(&s, &ms);
        let copy = MemFile::new();
        lacap::save_as(&s, &meta(2), &serde_json::json!({}), &copy).unwrap();
        let o = lacap::open(Arc::new(MemFile::from_bytes(copy.to_bytes())), 1 << 30).unwrap();
        assert_eq!(o.store.first_sample(), s.first_sample(), "seed {seed}");
        assert_same(&s, &o.store);
    }
}
