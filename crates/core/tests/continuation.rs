//! One capture after another from one stream (#508): a store goes on in a new one, which has what came
//! before as far as it is in memory. Both read like the model and like one long store, whatever
//! happens to the other: more data, a cut, its end, its file gone.

#![allow(clippy::cast_possible_truncation)]

mod common;

use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use common::*;
use logica_core::io::{MemFile, RandomAccess};
use logica_core::lacap::{self, StoreTarget};
use logica_core::store::{CaptureStore, StoreError};
use logica_core::{Level, Sample};

/// A memory file that counts reads and can refuse writes.
#[derive(Default)]
struct Counting {
    inner: MemFile,
    reads: AtomicU64,
    full: bool,
}

impl RandomAccess for Counting {
    fn size(&self) -> io::Result<u64> {
        self.inner.size()
    }
    fn read_exact_at(&self, offset: u64, buf: &mut [u8]) -> io::Result<()> {
        self.reads.fetch_add(1, Ordering::Relaxed);
        self.inner.read_exact_at(offset, buf)
    }
    fn write_all_at(&self, offset: u64, data: &[u8]) -> io::Result<()> {
        if self.full && offset > 0 {
            return Err(io::Error::other("the disk is full"));
        }
        self.inner.write_all_at(offset, data)
    }
    fn set_len(&self, len: u64) -> io::Result<()> {
        self.inner.set_len(len)
    }
    fn sync(&self) -> io::Result<()> {
        Ok(())
    }
}

fn target(cache_budget: usize) -> StoreTarget {
    StoreTarget { backing: Arc::new(MemFile::new()), cache_budget }
}

/// Lists, bits and quiet chunks; edges on and around chunk starts; a line that never changes.
fn models(seed: u64, count: u64) -> Vec<Model> {
    let around = [C - 1, C, 2 * C, 3 * C - 1, 3 * C + 1, 5 * C].into_iter().filter(|&e| e < count);
    vec![
        mixed_model(seed, 0, count, Level::Low),
        Model { initial: Level::High, edges: around.collect() },
        Model { initial: Level::High, edges: vec![] },
    ]
}

fn start(ms: &[Model], target: &StoreTarget) -> CaptureStore {
    target.create(&ms.iter().map(|m| m.initial).collect::<Vec<_>>()).unwrap()
}

/// Adds `[from, to)` of the models, in one of the ways data comes.
fn push(s: &mut CaptureStore, ms: &[Model], from: Sample, to: Sample, way: u64) {
    for (slot, m) in ms.iter().enumerate() {
        if way == 0 {
            s.push_bits(slot, from, &m.bits(from, to - from), to - from).unwrap();
        } else {
            s.push_edges(slot, &m.edges_in(from, to)).unwrap();
        }
    }
    s.advance_to(to).unwrap();
}

/// `s` has exactly the models' samples from its first one to `end`.
fn check(s: &CaptureStore, ms: &[Model], end: Sample, what: &str) {
    let first = s.first_sample();
    assert_eq!(s.sample_count(), end, "{what}: end");
    for (slot, m) in ms.iter().enumerate() {
        assert!(s.edges_in(slot, 0, end).unwrap() == m.edges_in(first, end), "{what}: edges of {slot}");
        if first < end {
            assert_eq!(s.level_at(slot, first).unwrap(), m.level_at(first), "{what}: first level of {slot}");
            assert_eq!(
                s.level_at(slot, end - 1).unwrap(),
                m.level_at(end - 1),
                "{what}: last level of {slot}"
            );
        }
    }
    if first > 0 {
        assert!(s.level_at(0, first - 1).is_err(), "{what}: before the first sample");
    }
}

/// The levels of detail of `s` are those of one long store.
fn check_lod(s: &CaptureStore, long: &CaptureStore, what: &str) {
    let first = s.first_sample();
    for slot in 0..s.slots() {
        for bucket in [1u64 << 8, 1 << 16, 77_777] {
            let n = ((s.sample_count() - first) / bucket).min(600) as usize;
            let (a, b) = (s.lod(slot, first, bucket, n).unwrap(), long.lod(slot, first, bucket, n).unwrap());
            assert!(a == b, "{what}: level of detail {bucket} of {slot}");
        }
    }
}

#[test]
fn a_capture_goes_on_from_any_place_of_a_chunk() {
    let count = 5 * C + 4321;
    let ms = models(3, count);
    let mut long = start(&ms, &target(1 << 30));
    push(&mut long, &ms, 0, count, 0);
    for at in [1, 63, C - 1, C, C + 1, 2 * C + C / 2, 3 * C - 1, 3 * C, 3 * C + 1, 4 * C + 64] {
        for before in [0, C / 2, 2 * C + 5, u64::MAX] {
            let what = format!("at {at}, {before} before");
            let from = at.saturating_sub(before);
            let mut old = start(&ms, &target(1 << 30));
            push(&mut old, &ms, 0, at, 0);
            let mut next = target(1 << 30).continue_from(&old, from).unwrap();
            assert_eq!(next.first_sample(), from / C * C, "{what}");
            check(&next, &ms, at, &what);

            push(&mut next, &ms, at, count, at % 2);
            check(&old, &ms, at, &what);
            old.finish(at).unwrap();
            next.finish(count).unwrap();
            check(&old, &ms, at, &what);
            check(&next, &ms, count, &what);
            check_lod(&next, &long, &what);
        }
    }
}

/// Captures of random lengths from one stream, with random pieces, parts before and cache sizes. The
/// older ones are cut to their length late, closed, or written to further; views of them stay.
#[test]
fn a_chain_of_captures_reads_like_one_long_store() {
    for seed in 1..=8u64 {
        let mut rng = Rng(seed);
        let count = (4 + rng.below(4)) * C + rng.below(C);
        let ms = models(seed, count);
        let mut long = start(&ms, &target(1 << 30));
        push(&mut long, &ms, 0, count, 0);
        let budget = |rng: &mut Rng| [1usize << 30, 6 << 20, 1 << 20][rng.below(3) as usize];

        let mut running = start(&ms, &target(budget(&mut rng)));
        let (mut at, mut done) = (0, 0);
        let mut views: Vec<(CaptureStore, Sample)> = Vec::new();
        while at < count {
            let most = [C / 300, C][rng.below(2) as usize];
            let to = (at + 1 + rng.below(most)).min(count);
            push(&mut running, &ms, at, to, rng.below(2));
            at = to;
            if rng.below(3) > 0 {
                continue;
            }
            let what = format!("seed {seed}, capture {done}");
            let end = at - rng.below(at - running.first_sample() + 1).min(C + 9);
            let from = end.saturating_sub(rng.below(3 * C));
            let view = running.reader();
            let next = target(budget(&mut rng)).continue_from(&running, from).unwrap();
            assert!(next.first_sample().is_multiple_of(C) && next.first_sample() >= running.first_sample());
            check(&next, &ms, at, &what);
            let mut old = std::mem::replace(&mut running, next);
            match rng.below(3) {
                0 => {
                    old.finish_cut(end).unwrap();
                    check(&old, &ms, end, &what);
                    check_lod(&old, &long, &what);
                }
                1 => {
                    let more = (at + C / 3).min(count);
                    push(&mut old, &ms, at, more, 0);
                    check(&old, &ms, more, &what);
                    views.push((view, at));
                }
                _ => views.push((view, at)),
            }
            done += 1;
        }
        running.finish(count).unwrap();
        check(&running, &ms, count, &format!("seed {seed}, the last"));
        check_lod(&running, &long, &format!("seed {seed}, the last"));
        for (i, (view, end)) in views.iter().enumerate() {
            check(view, &ms, *end, &format!("seed {seed}, view {i}"));
        }
    }
}

#[test]
fn a_saved_capture_that_went_on_has_all_its_chunks_in_its_own_file() {
    let count = 4 * C + 99;
    let ms = models(8, count);
    let mut old = start(&ms, &target(1 << 30));
    push(&mut old, &ms, 0, 3 * C + 50, 0);
    old.flush().unwrap();
    let file = Arc::new(MemFile::new());
    let own = StoreTarget { backing: file.clone(), cache_budget: 1 << 20 };
    let mut next = own.continue_from(&old, C + 5).unwrap();
    let old_file = Arc::downgrade(old.backing());
    drop(old);
    assert!(old_file.upgrade().is_none(), "nothing holds the file of a closed capture");

    push(&mut next, &ms, 3 * C + 50, count, 1);
    next.finish(count).unwrap();
    let meta = serde_json::from_value(serde_json::json!({
        "id": "c2", "title": "Next", "source": { "kind": "synthetic", "detail": "tests" },
        "sampleRateHz": 1e9, "channels": [], "segments": [], "notes": [],
        "state": "complete", "savedDecoders": []
    }));
    let mut meta: logica_core::capture::CaptureMeta = meta.unwrap();
    meta.channels = (0..3)
        .map(|index| logica_core::capture::ChannelInfo {
            index,
            name: format!("CH{index}"),
            colour: None,
            enabled: true,
            threshold_volts: None,
        })
        .collect();
    lacap::save(&next, &meta, &serde_json::json!({})).unwrap();
    let opened = lacap::open(Arc::new(MemFile::from_bytes(file.to_bytes())), 1 << 30).unwrap().store;
    assert_eq!(opened.first_sample(), C);
    check(&opened, &ms, count, "opened");
    assert_same(&next, &opened);
}

#[test]
fn what_is_no_longer_in_memory_is_left_out_and_not_read_back() {
    let ms = models(5, 6 * C);
    let file = Arc::new(Counting::default());
    let mut old = start(&ms, &StoreTarget { backing: file.clone(), cache_budget: 2 << 20 });
    push(&mut old, &ms, 0, 5 * C + 7, 0);
    let held = old.cache_stats();
    assert!(held.evictions > 0);

    let next = target(1 << 30).continue_from(&old, 0).unwrap();
    assert_eq!(file.reads.load(Ordering::Relaxed), 0, "the disk is not asked");
    assert_eq!(old.cache_stats(), held, "the older capture's cache stays as it is");
    assert!((C..=5 * C).contains(&next.first_sample()), "{}", next.first_sample());
    check(&next, &ms, 5 * C + 7, "the rest");

    // nothing but the chunk being written
    old.set_cache_budget(0).unwrap();
    let next = target(1 << 30).continue_from(&old, 0).unwrap();
    assert_eq!(file.reads.load(Ordering::Relaxed), 0);
    assert!(next.first_sample() >= 4 * C, "{}", next.first_sample());
    check(&next, &ms, 5 * C + 7, "the newest");
}

#[test]
fn a_channel_ahead_of_the_others_keeps_what_it_has() {
    let count = 5 * C;
    let ms = models(6, count);
    let file = Arc::new(Counting::default());
    let mut old = start(&ms, &StoreTarget { backing: file.clone(), cache_budget: 0 });
    old.push_bits(0, 0, &ms[0].bits(0, 4 * C + 9), 4 * C + 9).unwrap();
    for slot in [1, 2] {
        old.push_bits(slot, 0, &ms[slot].bits(0, C + 3), C + 3).unwrap();
    }
    let mut next = target(1 << 30).continue_from(&old, count).unwrap();
    assert_eq!(next.first_sample(), C, "what every channel completed");
    assert!(file.reads.load(Ordering::Relaxed) > 0, "its chunks are needed, so they come from the file");
    check(&next, &ms, C + 3, "as far as all are");
    next.push_bits(0, 4 * C + 9, &ms[0].bits(4 * C + 9, C - 9), C - 9).unwrap();
    for slot in [1, 2] {
        next.push_bits(slot, C + 3, &ms[slot].bits(C + 3, count - C - 3), count - C - 3).unwrap();
    }
    next.finish(count).unwrap();
    check(&next, &ms, count, "all");
}

#[test]
fn both_caches_count_what_they_share() {
    let ms = models(4, 4 * C);
    let mut old = start(&ms, &target(1 << 30));
    push(&mut old, &ms, 0, 4 * C, 0);
    let all = old.cache_stats().used;
    let next = target(1 << 30).continue_from(&old, 0).unwrap();
    assert_eq!((next.cache_stats().used, old.cache_stats().used), (all, all));
    let later = target(1 << 30).continue_from(&old, 2 * C).unwrap();
    assert!((1..all).contains(&later.cache_stats().used));
    assert!(Arc::ptr_eq(&old.coarse(0, 2).unwrap(), &later.coarse(0, 2).unwrap()), "shared, not copied");

    // a smaller budget holds from the first write on, and nothing is lost
    let mut small = target(1 << 20).continue_from(&old, 0).unwrap();
    push(&mut small, &ms, 4 * C, 4 * C, 0);
    assert!(small.cache_stats().used < 4 << 20, "{:?}", small.cache_stats());
    check(&small, &ms, 4 * C, "small");
}

#[test]
fn empty_and_very_short_captures() {
    // before the first sample: the data that comes sets the first level, as in any new store
    let none = CaptureStore::new(&[Level::Low], Arc::new(MemFile::new()), 16, 1 << 20);
    let mut next = target(1 << 20).continue_from(&none, 77).unwrap();
    assert_eq!((next.first_sample(), next.sample_count()), (0, 0));
    next.push_bits(0, 0, &[1], 1).unwrap();
    assert_eq!(next.level_at(0, 0).unwrap(), Level::High);

    // a capture for each sample, across a chunk start
    let (from, to) = (C - 40, C + 40);
    let mut edges = vec![9, C - 41];
    edges.extend((from..to).filter(|s| s % 3 != 0));
    let ms = [Model { initial: Level::Low, edges }];
    let mut running = start(&ms, &target(1 << 20));
    push(&mut running, &ms, 0, from, 1);
    for at in from..to {
        let next = target(1 << 20).continue_from(&running, at).unwrap();
        let mut old = std::mem::replace(&mut running, next);
        old.finish_cut(at).unwrap();
        check(&old, &ms, at, "short");
        push(&mut running, &ms, at, at + 1, at % 2);
        check(&running, &ms, at + 1, "next");
    }

    // no channels at all
    let none = CaptureStore::new(&[], Arc::new(MemFile::new()), 16, 1 << 20);
    assert_eq!(target(0).continue_from(&none, 5).unwrap().slots(), 0);
}

#[test]
fn a_part_dropped_from_a_ring_does_not_come_back() {
    let ms = models(2, 5 * C);
    let mut old = start(&ms, &target(1 << 30));
    push(&mut old, &ms, 0, 4 * C + 1, 0);
    old.drop_before(2 * C);
    let mut next = target(1 << 30).continue_from(&old, 0).unwrap();
    assert_eq!(next.first_sample(), 2 * C);
    push(&mut next, &ms, 4 * C + 1, 5 * C, 0);
    assert_eq!(next.drop_before(3 * C + 5), 3 * C, "it can be a ring itself");
    check(&next, &ms, 5 * C, "next");
    check(&old, &ms, 4 * C + 1, "old");
}

#[test]
fn a_full_disk_of_the_older_capture_does_not_reach_the_next() {
    let ms = &models(7, 3 * C)[..1];
    let full =
        StoreTarget { backing: Arc::new(Counting { full: true, ..Counting::default() }), cache_budget: 0 };
    let mut old = start(ms, &full);
    old.push_bits(0, 0, &ms[0].bits(0, 2 * C + 5), 2 * C + 5).unwrap_err();
    assert!(old.write_failure().is_some());
    let mut next = target(1 << 20).continue_from(&old, 0).unwrap();
    assert_eq!(next.first_sample(), 0, "what could not be written is in memory");
    push(&mut next, ms, 2 * C + 5, 3 * C, 0);
    check(&next, ms, 3 * C, "next");
    assert!(next.write_failure().is_none());
}

#[test]
fn a_view_and_a_finished_capture_cannot_go_on() {
    let ms = models(1, C);
    let mut s = start(&ms, &target(1 << 20));
    push(&mut s, &ms, 0, 1000, 0);
    let e = target(1 << 20).continue_from(&s.reader(), 0).unwrap_err().to_string();
    assert!(e.contains("a view can be behind it"), "{e}");
    s.finish(1000).unwrap();
    let e = target(1 << 20).continue_from(&s, 0).unwrap_err().to_string();
    assert_eq!(e, StoreError::Finished.to_string());
}
