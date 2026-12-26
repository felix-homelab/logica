//! The chunked store against a plain reference model (an initial level plus a sorted edge list),
//! for every way of writing data, with and without eviction, and past sample 2^32.

#![allow(clippy::cast_possible_truncation)]

use std::sync::Arc;

use logica_core::io::{MemFile, RandomAccess};
use logica_core::store::chunk::ChunkKind;
use logica_core::store::edges::Edge;
use logica_core::store::{CaptureStore, MAX_OFFSETS, MAX_SAMPLES, StoreError};
use logica_core::{Level, Sample};

mod common;
use common::*;

fn new_store(levels: &[Level], budget: usize) -> (CaptureStore, Arc<MemFile>) {
    let file = Arc::new(MemFile::new());
    let store = CaptureStore::new(levels, file.clone(), 16, budget);
    (store, file)
}

#[derive(Clone, Copy, Debug)]
enum Ingest {
    EdgesAtOnce,
    EdgesInPieces,
    Bits { piece: u64 },
}

/// Writes `models` (all starting at sample 0) into a store, `count` samples long.
fn build(models: &[Model], count: u64, how: Ingest, budget: usize) -> (CaptureStore, Arc<MemFile>) {
    let (mut s, f) = new_store(&models.iter().map(|m| m.initial).collect::<Vec<_>>(), budget);
    for (slot, m) in models.iter().enumerate() {
        match how {
            Ingest::EdgesAtOnce => s.push_edges(slot, &m.edges).unwrap(),
            Ingest::EdgesInPieces => {
                for piece in m.edges.chunks(997) {
                    s.push_edges(slot, piece).unwrap();
                }
            }
            Ingest::Bits { piece } => {
                let mut p = 0;
                while p < count {
                    let n = piece.min(count - p);
                    s.push_bits(slot, p, &m.bits(p, n), n).unwrap();
                    p += n;
                }
            }
        }
    }
    s.finish(count).unwrap();
    (s, f)
}

fn check(store: &CaptureStore, models: &[Model], count: u64, seed: u64) {
    assert_eq!(store.sample_count(), count);
    let mut rng = Rng(seed);
    for (slot, m) in models.iter().enumerate() {
        assert_eq!(store.initial_level(slot).unwrap(), m.initial);
        // every edge, and windows
        assert_eq!(store.edges_in(slot, 0, count).unwrap(), m.edges, "slot {slot} all edges");
        let mut points: Vec<Sample> = vec![0, count - 1];
        for k in 0..=count / C {
            for d in [0, 1, 2, 65_535, 65_536, 65_537] {
                points.push(k * C + d);
                points.push((k * C).saturating_sub(d));
            }
        }
        for _ in 0..300 {
            points.push(rng.below(count));
        }
        for &e in m.edges.iter().step_by(1 + m.edges.len() / 200) {
            points.extend([e.saturating_sub(1), e, e + 1]);
        }
        points.retain(|&p| p < count);
        for &p in &points {
            assert_eq!(store.level_at(slot, p).unwrap(), m.level_at(p), "slot {slot} level at {p}");
        }
        // a cursor, forwards then backwards
        let mut sorted = points.clone();
        sorted.sort_unstable();
        let mut cur = store.cursor(slot).unwrap();
        for &p in sorted.iter().chain(sorted.iter().rev()) {
            assert_eq!(cur.level_at(p).unwrap(), m.level_at(p), "slot {slot} cursor at {p}");
        }
        for _ in 0..100 {
            let a = rng.below(count);
            let b = (a + rng.below(3 * C)).min(count);
            assert_eq!(store.edges_in(slot, a, b).unwrap(), m.edges_in(a, b), "slot {slot} edges {a}..{b}");
            assert_eq!(
                store.transitions_in(slot, a, b).unwrap(),
                m.transitions_in(a, b),
                "slot {slot} count {a}..{b}"
            );
        }
        // LOD for aligned and unaligned bucket sizes
        for (start, bucket) in [(0, C), (0, 1 << 16), (0, 256), (7, 1 << 16), (0, 1_000_003), (C - 300, 777)]
        {
            let n = 300;
            let lod = store.lod(slot, start, bucket, n).unwrap();
            for (i, b) in lod.iter().enumerate() {
                let b0 = start + i as u64 * bucket;
                let b1 = (b0 + bucket).min(count);
                assert_eq!(b.transitions, m.transitions_in(b0, b1), "slot {slot} lod {b0}..{b1}");
                assert_eq!(b.start_level, m.level_at(b0), "slot {slot} lod level {b0}");
            }
        }
    }
}

fn reference_merge(models: &[Model], start: Sample, end: Sample) -> Vec<Edge> {
    let mut all: Vec<Edge> = Vec::new();
    for (i, m) in models.iter().enumerate() {
        for e in m.edges_in(start, end) {
            all.push(Edge { sample: e, slot: i as u8, level: m.level_at(e) });
        }
    }
    all.sort_by_key(|e| (e.sample, e.slot));
    all
}

fn merged(store: &CaptureStore, slots: &[usize], start: Sample, end: Sample, max: usize) -> Vec<Edge> {
    let mut m = store.merger(slots, start, end).unwrap();
    let mut out = Vec::new();
    let mut last_end = start;
    while let Some(b) = m.next_batch(max, Sample::MAX).unwrap() {
        // more than `max` only when the extra edges share the last sample
        let over = b.edges.len().saturating_sub(max.max(1));
        assert!(over < slots.len());
        if over > 0 {
            let last = b.edges.last().unwrap().sample;
            assert!(b.edges[b.edges.len() - over - 1..].iter().all(|e| e.sample == last));
        }
        assert!(b.end >= last_end, "batch ends never go back");
        assert!(b.edges.iter().all(|e| e.sample < b.end), "edges are before `end`");
        last_end = b.end;
        out.extend(b.edges);
    }
    assert_eq!(last_end, end.min(store.sample_count()));
    out
}

#[test]
fn every_ingest_path_reads_back_like_the_reference() {
    let count = 3 * C + 12_345;
    let models = vec![
        mixed_model(1, 0, count, Level::Low),
        mixed_model(2, 0, count, Level::High),
        Model { initial: Level::High, edges: vec![] },
        Model { initial: Level::Low, edges: vec![1, C - 1, C, C + 1, 2 * C, count - 1] },
    ];
    for how in [
        Ingest::EdgesAtOnce,
        Ingest::EdgesInPieces,
        Ingest::Bits { piece: C },
        Ingest::Bits { piece: 1_000_003 },
        Ingest::Bits { piece: 64 * 4099 },
    ] {
        let (s, _) = build(&models, count, how, 1 << 30);
        check(&s, &models, count, 11);
        // representation follows density
        let kinds: Vec<ChunkKind> = s.chunks(0).unwrap().iter().map(|c| c.kind).collect();
        assert!(kinds.contains(&ChunkKind::Bits), "{how:?}: dense part kept as bits: {kinds:?}");
        assert!(kinds.contains(&ChunkKind::Offsets), "{how:?}: {kinds:?}");
        assert!(
            s.chunks(2).unwrap().iter().all(|c| c.kind == ChunkKind::Quiet),
            "{how:?}: quiet bits stay quiet"
        );
    }
}

#[test]
fn eviction_to_the_backing_gives_the_same_answers() {
    let count = 3 * C + 999;
    let models = vec![mixed_model(5, 0, count, Level::Low), mixed_model(6, 0, count, Level::High)];
    // A budget of one byte: every payload and fine LOD goes to the backing at once.
    let (s, f) = build(&models, count, Ingest::EdgesAtOnce, 1);
    assert!(f.size().unwrap() > 1 << 20, "blobs were written");
    check(&s, &models, count, 12);
    let st = s.cache_stats();
    assert!(st.evictions > 0);
    // and with a budget of a few chunks, payloads are read back and evicted again
    s.set_cache_budget(5 << 20).unwrap();
    check(&s, &models, count, 13);
    assert!(s.cache_stats().high_water <= (5 << 20) + (2 << 20) + (136 << 10));
}

#[test]
fn a_damaged_blob_is_reported_by_chunk_and_channel() {
    let count = 2 * C;
    let models = vec![Model { initial: Level::Low, edges: vec![10, 20, C + 5] }];
    let (s, f) = build(&models, count, Ingest::EdgesAtOnce, 1);
    // The newest item stays in the cache even over budget; push everything out first.
    s.set_cache_budget(0).unwrap();
    let loc = *s.chunks(0).unwrap()[1].payload_at.get().unwrap();
    let mut bytes = f.to_bytes();
    bytes[(loc.offset + 30) as usize] ^= 0xff;
    f.write_all_at(0, &bytes).unwrap();
    assert_eq!(s.level_at(0, 15).unwrap(), Level::High, "chunk 0 is fine");
    let err = s.level_at(0, C + 6).unwrap_err();
    assert!(matches!(err, StoreError::Damaged { slot: 0, chunk: 1, .. }));
    assert_eq!(
        err.to_string(),
        "Chunk 1 of channel 0 is damaged (checksum mismatch); the capture cannot be read there."
    );
    let err = s.edges_in(0, 0, count).unwrap_err();
    assert!(err.to_string().contains("Chunk 1 of channel 0"));
}

#[test]
fn captures_longer_than_2_pow_32_samples() {
    let b = 1u64 << 32;
    let count = b + 2 * C + 77;
    let m = Model { initial: Level::Low, edges: vec![5, b - 1, b, b + 1, b + C - 1, b + C, count - 1] };
    let mut dense = mixed_model(9, b - C, 3 * C, Level::Low);
    dense.edges.retain(|&e| e < count);
    dense.edges.insert(0, 3);
    let models = vec![m, dense];
    let (s, _) = build(&models, count, Ingest::EdgesAtOnce, 1 << 30);
    assert_eq!(s.chunk_count(0).unwrap(), count.div_ceil(C));
    // chunk 0, the quiet chunks 1 to 254 as one run, then the chunks around 2^32
    assert_eq!(s.chunks(0).unwrap()[1].count, (b / C) - 2);
    check(&s, &models, count, 14);
    // the merged stream across 2^32
    let all = merged(&s, &[0, 1], b - 100, b + 100, 3);
    assert_eq!(all, reference_merge(&models, b - 100, b + 100));
    // bits pushed across 2^32
    let (mut s2, _) = new_store(&[Level::Low], 1 << 30);
    s2.advance_to(b - C / 2).unwrap();
    let m2 = Model { initial: Level::Low, edges: vec![b - 3, b, b + 64, b + C / 2] };
    let n = C + 100;
    s2.push_bits(0, b - C / 2, &m2.bits(b - C / 2, n), n).unwrap();
    s2.finish(b - C / 2 + n).unwrap();
    assert_eq!(s2.edges_in(0, 0, u64::MAX).unwrap(), m2.edges);
}

#[test]
fn batching_never_changes_the_merged_stream() {
    let count = 2 * C + 5;
    let models = vec![
        mixed_model(21, 0, count, Level::Low),
        Model { initial: Level::High, edges: vec![100, 200, C, C + 7] },
        // edges at the same samples as channel 1, to pin the order by slot
        Model { initial: Level::Low, edges: vec![100, 150, 200, C] },
    ];
    let (s, _) = build(&models, count, Ingest::EdgesAtOnce, 1 << 30);
    // from a quiet sample, from one with edges on two channels, and from a chunk's first
    for start in [50, 100, C] {
        let want = reference_merge(&models, start, count);
        assert!(start == 50 || want.iter().any(|e| e.sample == start), "an edge at the start counts");
        for max in [1, 3, 1000, usize::MAX] {
            assert_eq!(merged(&s, &[0, 1, 2], start, count, max), want, "from {start}, batches of {max}");
        }
    }
    // time-limited batches: `end` advances to `until` even without edges
    let mut m = s.merger(&[1, 2], 0, count).unwrap();
    assert_eq!(m.start_levels(), &[Level::High, Level::Low]);
    let b = m.next_batch(10, 100).unwrap().unwrap();
    assert_eq!((b.edges.len(), b.end), (0, 100));
    // A batch never splits the edges of one sample, even beyond `max_edges`.
    let b = m.next_batch(1, 150).unwrap().unwrap();
    assert_eq!(
        b.edges,
        vec![
            Edge { sample: 100, slot: 0, level: Level::Low },
            Edge { sample: 100, slot: 1, level: Level::High }
        ]
    );
    assert_eq!(b.end, 150, "until");
    let rest = m.rest().unwrap();
    assert_eq!(rest.edges.first().map(|e| (e.sample, e.slot)), Some((150, 1)));
    assert_eq!(rest.end, count);
    assert!(m.next_batch(10, u64::MAX).unwrap().is_none());
}

#[test]
fn representation_switches_at_the_documented_thresholds() {
    let (mut s, _) = new_store(&[Level::Low, Level::Low, Level::Low], 1 << 30);
    let at_max: Vec<Sample> = (1..=u64::from(MAX_OFFSETS)).map(|i| i * 2).collect();
    let above: Vec<Sample> = (1..=u64::from(MAX_OFFSETS) + 1).map(|i| i * 2).collect();
    s.push_edges(0, &at_max).unwrap();
    s.push_edges(1, &above).unwrap();
    // channel 2: a whole coarse bucket toggling on every sample, at the start of chunk 1
    s.push_edges(2, &(C..C + 65_536).collect::<Vec<_>>()).unwrap();
    s.finish(2 * C).unwrap();
    assert_eq!(s.chunks(0).unwrap()[0].kind, ChunkKind::Offsets);
    assert_eq!(s.chunks(1).unwrap()[0].kind, ChunkKind::Bits);
    let c1 = &s.chunks(2).unwrap()[1];
    assert!(c1.has_fine);
    assert!(c1.coarse.is_none(), "a capture being written keeps it in the cache");
    assert!(s.coarse(2, 1).unwrap().saturated(0));
    assert_eq!(s.transitions_in(2, C, C + 65_536).unwrap(), 65_536, "exact despite saturation");
    assert_eq!(s.lod(2, C, 1 << 16, 2).unwrap()[0].transitions, 65_536);
    assert_eq!(s.lod(2, 0, C, 2).unwrap()[1].transitions, 65_536);
}

#[test]
fn packed_samples_split_into_channels() {
    let count = C + 5000;
    let models = vec![
        mixed_model(31, 0, count, Level::Low),
        Model { initial: Level::High, edges: vec![1, 2, 3, C, C + 1] },
        Model { initial: Level::Low, edges: vec![] },
    ];
    // channel slot i lives in bit [3, 0, 9][i] of 2-byte samples; bit 5 is noise to be ignored
    let bit_of_slot = [3u32, 0, 9];
    let mut data = Vec::with_capacity(count as usize * 2);
    let mut levels: Vec<Level> = models.iter().map(|m| m.initial).collect();
    let mut idx = vec![0usize; models.len()];
    for s in 0..count {
        let mut w = 0u16;
        for (i, m) in models.iter().enumerate() {
            while idx[i] < m.edges.len() && m.edges[idx[i]] <= s {
                levels[i] = !levels[i];
                idx[i] += 1;
            }
            w |= u16::from(levels[i].is_high()) << bit_of_slot[i];
        }
        w |= ((s / 3) as u16 & 1) << 5;
        data.extend_from_slice(&w.to_le_bytes());
    }
    let (mut s, _) = new_store(&[Level::Low; 3], 1 << 30);
    let piece = 2 * 777_777;
    let mut at = 0u64;
    for part in data.chunks(piece) {
        s.push_packed(at, 2, part, &bit_of_slot).unwrap();
        at += (part.len() / 2) as u64;
        assert_eq!(s.sample_count(), at);
    }
    s.finish(count).unwrap();
    check(&s, &models, count, 15);
}

#[test]
fn packed_samples_of_every_width() {
    // a channel that changes at every sample, one that changes now and then, one that never does
    let count = 3 * 4096 + 77;
    let models = vec![
        Model { initial: Level::Low, edges: (1..count).collect() },
        Model { initial: Level::High, edges: vec![1, 63, 64, 4095, 4096, 4097, 9000, count - 1] },
        Model { initial: Level::High, edges: vec![] },
    ];
    for unit in 1..=8usize {
        // the busy channel in the top bit of the last byte, the others in the first byte
        let bit_of_slot = [unit as u32 * 8 - 1, 0, 3];
        let mut data = Vec::with_capacity(count as usize * unit);
        for s in 0..count {
            let mut w = 0u64;
            for (m, bit) in models.iter().zip(bit_of_slot) {
                w |= u64::from(m.level_at(s).is_high()) << bit;
            }
            // noise in a bit no channel uses
            w |= ((s / 5) & 1) << 2;
            data.extend_from_slice(&w.to_le_bytes()[..unit]);
        }
        let (mut s, _) = new_store(&[Level::Low; 3], 1 << 30);
        // pieces that end inside a block of samples and inside a group of eight
        let mut at = 0u64;
        for part in data.chunks(unit * 5003) {
            s.push_packed(at, unit, part, &bit_of_slot).unwrap();
            at += (part.len() / unit) as u64;
            assert_eq!(s.sample_count(), at, "{unit} bytes per sample");
        }
        s.finish(count).unwrap();
        check(&s, &models, count, unit as u64);
    }
}

#[test]
fn reading_while_writing_sees_the_open_chunk() {
    let (mut s, _) = new_store(&[Level::Low], 1 << 30);
    s.push_edges(0, &[10, 20]).unwrap();
    assert_eq!(s.sample_count(), 21);
    assert_eq!(s.level_at(0, 15).unwrap(), Level::High);
    assert_eq!(s.edges_in(0, 0, 100).unwrap(), vec![10, 20]);
    s.advance_to(C + 10).unwrap();
    assert_eq!(s.chunks(0).unwrap().len(), 1);
    assert_eq!(s.level_at(0, C + 9).unwrap(), Level::Low);
    assert_eq!(s.lod(0, 0, 16, 2).unwrap()[0].transitions, 1);
}

#[test]
fn an_edge_in_the_middle_of_a_list_that_is_not_after_the_one_before_ends_it_and_keeps_the_rest() {
    let (mut s, _) = new_store(&[Level::Low], 1 << 20);
    let e = s.push_edges(0, &[3, 8, 8, 20]).unwrap_err();
    assert!(matches!(e, StoreError::Order { slot: 0, expected: 9, got: 8 }));
    // 3 and 8 were kept; the channel goes on from 9
    s.push_edges(0, &[9, 20]).unwrap();
    s.advance_to(30).unwrap();
    let edges: Vec<Sample> = s.edges(0, 0, 30).unwrap().map(Result::unwrap).collect();
    assert_eq!(edges, [3, 8, 9, 20]);
}

#[test]
fn mistakes_get_clear_errors() {
    let (mut s, _) = new_store(&[Level::Low, Level::Low], 1 << 20);
    s.push_edges(0, &[5, 9]).unwrap();
    let e = s.push_edges(0, &[7]).unwrap_err();
    assert_eq!(e.to_string(), "Data for channel 0 must continue at sample 10, but it starts at sample 7.");
    let e = s.push_edges(2, &[1]).unwrap_err();
    assert_eq!(e.to_string(), "There is no channel 2; this capture has 2 channel(s).");
    let e = s.push_bits(1, 3, &[0], 10).unwrap_err();
    assert!(matches!(e, StoreError::Order { slot: 1, expected: 0, got: 3 }));
    assert!(s.push_bits(1, 0, &[0], 65).unwrap_err().to_string().contains("only 64 were given"));
    assert!(s.push_packed(0, 0, &[], &[0, 1]).is_err());
    assert!(s.push_packed(10, 1, &[1, 2, 3], &[0, 1]).is_err(), "channel 1 is not at sample 10");
    assert!(s.push_packed(0, 1, &[1], &[0, 8]).unwrap_err().to_string().contains("Bit 8"));
    assert_eq!(s.sample_count(), 0, "channel 1 has nothing yet");
    let e = s.level_at(0, 0).unwrap_err();
    assert_eq!(e.to_string(), "Sample 0 is past the end of the capture, which has 0 sample(s) so far.");
    let e = s.finish(8).unwrap_err();
    assert!(e.to_string().contains("past the end at sample 8"));
    s.finish(100).unwrap();
    assert!(matches!(s.push_edges(0, &[200]), Err(StoreError::Finished)));
    assert!(s.lod(0, 0, 0, 1).is_err());
    assert_eq!(s.lod(0, 90, 7, 10).unwrap().len(), 2, "stops at the end, last bucket short");
}

#[test]
fn data_at_sample_0_defines_the_initial_level() {
    let (mut s, _) = new_store(&[Level::Low, Level::Low, Level::Low], 1 << 20);
    s.push_edges(0, &[0, 4]).unwrap();
    s.push_bits(1, 0, &[0b1110], 8).unwrap();
    s.push_edges(2, &[]).unwrap();
    s.finish(8).unwrap();
    assert_eq!(s.initial_level(0).unwrap(), Level::High);
    assert_eq!(s.edges_in(0, 0, 8).unwrap(), vec![4]);
    assert_eq!(s.initial_level(1).unwrap(), Level::Low);
    assert_eq!(s.edges_in(1, 0, 8).unwrap(), vec![1, 4]);
    assert_eq!(s.edges_in(2, 0, 8).unwrap(), Vec::<u64>::new());
}

#[test]
fn an_empty_capture_is_readable_as_empty() {
    let (mut s, _) = new_store(&[Level::High], 1 << 20);
    s.finish(0).unwrap();
    assert_eq!(s.sample_count(), 0);
    assert_eq!(s.edges_in(0, 0, 10).unwrap(), Vec::<u64>::new());
    assert!(s.lod(0, 0, 10, 5).unwrap().is_empty());
    let mut m = s.merger(&[0], 0, 10).unwrap();
    assert_eq!(m.start_levels(), [Level::High]);
    assert!(m.rest().unwrap().edges.is_empty());
}

/// Checks a long, sparse capture against its model without visiting every chunk: around every
/// edge and every chunk boundary next to one, at random points, in windows across whole runs, and
/// as LODs of a few buckets over the whole capture.
fn check_sparse(store: &CaptureStore, models: &[Model], count: u64, seed: u64) {
    assert_eq!(store.sample_count(), count);
    let mut rng = Rng(seed);
    for (slot, m) in models.iter().enumerate() {
        assert_eq!(store.edges_in(slot, 0, count).unwrap(), m.edges, "slot {slot} all edges");
        assert_eq!(store.transitions_in(slot, 0, count).unwrap(), m.edges.len() as u64);
        let mut points: Vec<Sample> = vec![0, 1, count - 1, count / 2];
        for &e in &m.edges {
            let k = e / C * C;
            for p in [e - 1, e, e + 1, k.saturating_sub(1), k, k + C - 1, k + C, k + 2 * C] {
                points.push(p);
            }
        }
        for _ in 0..300 {
            points.push(rng.next() * rng.next() % count);
        }
        points.retain(|&p| p < count);
        points.sort_unstable();
        let mut cur = store.cursor(slot).unwrap();
        for &p in points.iter().chain(points.iter().rev()) {
            assert_eq!(store.level_at(slot, p).unwrap(), m.level_at(p), "slot {slot} level at {p}");
            assert_eq!(cur.level_at(p).unwrap(), m.level_at(p), "slot {slot} cursor at {p}");
        }
        for w in points.windows(3) {
            let (a, b) = (w[0], w[2]);
            assert_eq!(store.edges_in(slot, a, b).unwrap(), m.edges_in(a, b), "slot {slot} edges {a}..{b}");
            assert_eq!(store.transitions_in(slot, a, b).unwrap(), m.transitions_in(a, b), "{a}..{b}");
        }
        for (start, bucket) in [(0, count.div_ceil(300)), (5, C), (count / 3, 1 << 16)] {
            let lod = store.lod(slot, start, bucket, 300).unwrap();
            for (i, b) in lod.iter().enumerate() {
                let b0 = start + i as u64 * bucket;
                let b1 = (b0 + bucket).min(count);
                assert_eq!(b.transitions, m.transitions_in(b0, b1), "slot {slot} lod {b0}..{b1}");
                assert_eq!(b.start_level, m.level_at(b0), "slot {slot} lod level {b0}");
            }
        }
    }
}

/// A quiet stretch is one summary however long it is: two edges 2^50 samples apart cost what two
/// edges side by side cost, and every reader steps over the stretch at once.
#[test]
fn a_run_of_quiet_chunks_is_one_summary_and_reads_like_its_chunks() {
    let far = 1u64 << 50;
    let count = far + 3 * C + 5;
    // Activity at a run's first chunk start, at the last sample of a chunk after a run, in the
    // middle of a long one, and a last partial chunk that is quiet.
    let edges = vec![5, 1000 * C, 1000 * C + 3, 2001 * C - 1, far + 7, far + 8, far + C];
    let models = vec![Model { initial: Level::Low, edges }, Model { initial: Level::High, edges: vec![] }];
    for how in [Ingest::EdgesAtOnce, Ingest::EdgesInPieces] {
        let (s, _) = build(&models, count, how, 1 << 20);
        assert_eq!(s.chunk_count(0).unwrap(), count.div_ceil(C));
        let runs: Vec<(u64, u64, bool)> =
            s.chunks(0).unwrap().iter().map(|c| (c.first, c.count, c.kind == ChunkKind::Quiet)).collect();
        let k = far / C;
        assert_eq!(
            runs,
            [
                (0, 1, false),
                (1, 999, true),
                (1000, 1, false),
                (1001, 999, true),
                (2000, 1, false),
                (2001, k - 2001, true),
                (k, 1, false),
                (k + 1, 1, false),
                (k + 2, 2, true)
            ],
            "{how:?}"
        );
        assert_eq!(s.chunks(1).unwrap().len(), 1, "a quiet line is one summary");
        assert!(std::mem::size_of_val(s.chunks(0).unwrap()) < 1024);
        check_sparse(&s, &models, count, 3);
    }
}

#[test]
fn a_capture_far_past_2_pow_44_extends_advances_and_takes_every_kind_of_data() {
    let old_limit = 1u64 << 44;
    let (mut s, _) = new_store(&[Level::Low, Level::Low], 1 << 20);
    s.push_edges(0, &[3]).unwrap();
    s.extend(0, old_limit + 11).unwrap();
    s.advance_to(old_limit + C + 1).unwrap();
    assert_eq!(s.sample_count(), old_limit + C + 1);
    // the open chunk after a run is readable while it is written
    s.push_edges(0, &[old_limit + C + 5]).unwrap();
    s.extend(1, old_limit + C + 6).unwrap();
    assert_eq!(s.level_at(0, old_limit + C + 4).unwrap(), Level::High);
    assert_eq!(s.edges_in(0, 0, old_limit + 2 * C).unwrap(), [3, old_limit + C + 5]);
    s.advance_to(1 << 47).unwrap();
    // bits and packed samples continue where the run ends
    let at = 1u64 << 47;
    s.push_bits(0, at, &[0b0110], 64).unwrap();
    s.push_bits(1, at, &[0], 64).unwrap();
    s.push_packed(at + 64, 1, &[0, 3, 3, 0], &[0, 1]).unwrap();
    s.finish((1 << 48) + 9).unwrap();
    let models = [
        Model { initial: Level::Low, edges: vec![3, old_limit + C + 5, at + 1, at + 3, at + 65, at + 67] },
        Model { initial: Level::Low, edges: vec![at + 65, at + 67] },
    ];
    check_sparse(&s, &models, (1 << 48) + 9, 5);
    assert!(s.chunks(0).unwrap().len() <= 6 && s.chunks(1).unwrap().len() <= 3);
}

#[test]
fn a_capture_as_long_as_the_limit_costs_a_few_summaries() {
    let (mut s, _) = new_store(&[Level::Low], 1 << 20);
    s.push_edges(0, &[5, MAX_SAMPLES / 2, MAX_SAMPLES - 1]).unwrap();
    s.finish(MAX_SAMPLES).unwrap();
    assert_eq!(s.chunk_count(0).unwrap(), MAX_SAMPLES / C);
    assert_eq!(s.chunks(0).unwrap().len(), 5);
    let models = [Model { initial: Level::Low, edges: vec![5, MAX_SAMPLES / 2, MAX_SAMPLES - 1] }];
    check_sparse(&s, &models, MAX_SAMPLES, 7);
}

#[test]
fn a_span_beyond_the_limit_is_refused_by_every_way_in_before_anything_is_allocated() {
    let too_far = MAX_SAMPLES + 1;
    let check = |r: Result<(), StoreError>| match r {
        Err(e @ StoreError::TooLong { .. }) => {
            let text = e.to_string();
            assert!(text.contains("too long to hold"), "{text}");
        }
        other => panic!("expected TooLong, got {other:?}"),
    };
    let fresh = || new_store(&[Level::Low, Level::High], 1 << 20).0;
    check(fresh().push_edges(0, &[10, too_far]));
    check(fresh().push_edges(0, &[u64::MAX]));
    check(fresh().extend(0, too_far));
    check(fresh().advance_to(too_far));
    check(fresh().finish(too_far));
    check(fresh().finish(u64::MAX));
    let mut near = fresh();
    near.advance_to(MAX_SAMPLES - 10).unwrap();
    check(near.push_bits(0, MAX_SAMPLES - 10, &[0], 64));
    // A store that refused still works, and the limit itself is allowed.
    let mut s = fresh();
    s.push_edges(0, &[5]).unwrap();
    check(s.push_edges(0, &[too_far]));
    s.push_edges(0, &[9]).unwrap();
    s.finish(MAX_SAMPLES).unwrap();
    assert_eq!(s.edges_in(0, 0, MAX_SAMPLES).unwrap(), vec![5, 9]);
    assert_eq!(s.chunk_count(0).unwrap(), MAX_SAMPLES / C);
    assert_eq!(s.chunks(0).unwrap().len(), 2, "chunk 0 and one quiet run");
}

#[test]
fn packed_samples_past_the_limit_are_refused() {
    let (mut s, _) = new_store(&[Level::Low], 1 << 20);
    s.advance_to(MAX_SAMPLES - 1).unwrap();
    assert!(matches!(s.push_packed(MAX_SAMPLES - 1, 1, &[0, 1, 0], &[0]), Err(StoreError::TooLong { .. })));
}

#[test]
fn resident_bytes_follow_active_chunks_not_length() {
    let (mut s, _) = new_store(&[Level::Low, Level::Low], 1 << 20);
    let empty = s.resident_bytes();
    s.advance_to(1000 * C).unwrap();
    let quiet = s.resident_bytes();
    assert!(quiet - empty < 1024, "a quiet stretch is one summary per channel: {}", quiet - empty);
    for k in 1000..1100 {
        s.push_edges(0, &[k * C + 5]).unwrap();
    }
    s.push_edges(0, &[1100 * C + 1]).unwrap();
    let open = s.resident_bytes();
    s.advance_to(1101 * C).unwrap();
    let busy = s.resident_bytes();
    // a summary and the list's spare room per chunk with an edge; its coarse LOD of 544 bytes is
    // in the cache with its payload (ADR 0018)
    let per = (busy - quiet) / 101;
    assert!((64..400).contains(&per), "{per} bytes per active chunk");
    assert!(open > quiet, "the chunk being written counts too");
    assert_eq!(s.cache_stats().used as u64, 101 * (4 + 544), "payloads and coarse LODs are in the cache");
}
