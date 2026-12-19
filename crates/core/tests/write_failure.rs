//! A capture file that can no longer be written (a full disk, issue #186): no chunk that was
//! accepted is lost, reads keep working, more data is refused with the reason, and the capture is
//! finished at the last sample every channel has and can be saved elsewhere.

#![allow(clippy::cast_possible_truncation)]

mod common;

use std::io;
use std::sync::Arc;

use common::*;
use logica_core::capture::{CaptureMeta, CaptureState, ChannelInfo, Source, SourceKind, whole};
use logica_core::io::{MemFile, RandomAccess};
use logica_core::lacap;
use logica_core::store::CaptureStore;
use logica_core::{Level, Sample};

/// A file on a disk that is full after `cap` bytes: a write that would go past it fails and writes
/// nothing, as `write_all_at` on a full disk may.
struct Full {
    inner: MemFile,
    cap: u64,
}

impl RandomAccess for Full {
    fn size(&self) -> io::Result<u64> {
        self.inner.size()
    }
    fn read_exact_at(&self, offset: u64, buf: &mut [u8]) -> io::Result<()> {
        self.inner.read_exact_at(offset, buf)
    }
    fn write_all_at(&self, offset: u64, data: &[u8]) -> io::Result<()> {
        if offset + data.len() as u64 > self.cap {
            return Err(io::Error::other("No space left on device (os error 28)"));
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

fn meta(channels: usize, end: Sample) -> CaptureMeta {
    CaptureMeta {
        id: "c1".into(),
        title: "Full disk".into(),
        source: Source { kind: SourceKind::Synthetic, detail: "tests".into() },
        sample_rate_hz: 100e6,
        trigger: None,
        channels: (0..channels)
            .map(|i| ChannelInfo {
                index: i as u32,
                name: format!("CH{i}"),
                colour: None,
                enabled: true,
                threshold_volts: None,
            })
            .collect(),
        segments: whole(end),
        notes: vec![],
        state: CaptureState::Aborted,
        failure: None,
        limit: None,
        artefact: None,
        saved_decoders: vec![],
    }
}

/// What `models` hold up to `end`, recorded without any trouble.
fn reference(models: &[Model], end: Sample) -> CaptureStore {
    let levels: Vec<Level> = models.iter().map(|m| m.initial).collect();
    let mut s = CaptureStore::new(&levels, Arc::new(MemFile::new()), 16, 1 << 30);
    for (slot, m) in models.iter().enumerate() {
        s.push_edges(slot, &m.edges_in(0, end)).unwrap();
    }
    s.finish(end).unwrap();
    s
}

fn models(count: u64) -> Vec<Model> {
    vec![
        mixed_model(7, 0, count, Level::Low),
        mixed_model(8, 0, count, Level::High),
        Model { initial: Level::Low, edges: vec![5, C + 3, 2 * C + 9] },
    ]
}

#[test]
fn a_full_disk_loses_no_chunk_and_the_capture_ends_readable_and_saveable() {
    let count = 6 * C;
    let ms = models(count);
    let file = Arc::new(Full { inner: MemFile::new(), cap: 3 << 20 });
    let levels: Vec<Level> = ms.iter().map(|m| m.initial).collect();
    // a cache of 3 MiB pushes chunks out early, so the 3 MiB disk fills mid-capture
    let mut s = lacap::new_capture(file.clone(), &levels, 3 << 20).unwrap();
    let piece = C / 3;
    let mut failed = None;
    'outer: for start in (0..count).step_by(piece as usize) {
        let n = piece.min(count - start);
        // channel by channel, as devices that send tiles do: the first runs ahead of the others
        for (slot, m) in ms.iter().enumerate() {
            if let Err(e) = s.push_bits(slot, start, &m.bits(start, n), n) {
                failed = Some(e.to_string());
                break 'outer;
            }
        }
    }
    let failed = failed.expect("the disk filled up");
    assert!(failed.contains("Could not write chunk") && failed.contains("No space left"), "{failed}");
    assert_eq!(s.write_failure(), Some(failed.as_str()));
    assert!(file.size().unwrap() <= 3 << 20);

    // more data is refused, with the reason
    let end = s.sample_count();
    let e = s.push_bits(2, s.written_to(2).unwrap(), &[0], 1).unwrap_err().to_string();
    assert!(e.contains("could not be written earlier") && e.contains("No space left"), "{e}");
    assert!(end > C, "some chunks were taken in before the disk filled");

    // reads work before and after the end: chunks that were never written are still in memory
    for (slot, m) in ms.iter().enumerate() {
        assert_eq!(s.edges_in(slot, 0, end).unwrap(), m.edges_in(0, end), "slot {slot}");
    }
    s.finish_cut(end).unwrap();
    assert!(s.is_finished());
    assert_same(&reference(&ms, end), &s);

    // saved elsewhere, it opens with everything that was kept
    let copy = MemFile::new();
    lacap::save_as(&s, &meta(3, end), &serde_json::json!({}), &copy).unwrap();
    let o = lacap::open(Arc::new(MemFile::from_bytes(copy.to_bytes())), 1 << 30).unwrap();
    assert_same(&s, &o.store);
    // saving in place fails again, as the disk is still full, and loses nothing either
    assert!(lacap::save(&s, &meta(3, end), &serde_json::json!({})).is_err());
    assert_same(&reference(&ms, end), &s);
}

#[test]
fn edges_pushed_out_to_a_full_disk_are_kept_too() {
    // sparse edges: chunks of offsets, many of them, in a tiny cache
    let count = 40 * C;
    let mut rng = Rng(3);
    let mut edges = Vec::new();
    random_edges(&mut rng, 0, count, C / 64, &mut edges);
    let ms = vec![Model { initial: Level::Low, edges }, Model { initial: Level::High, edges: vec![] }];
    let file = Arc::new(Full { inner: MemFile::new(), cap: 4096 });
    let mut s = lacap::new_capture(file, &[Level::Low, Level::High], 1024).unwrap();
    let mut failed = false;
    for chunk in 0..40 {
        let (a, b) = (chunk * C, (chunk + 1) * C);
        if s.push_edges(0, &ms[0].edges_in(a, b)).and_then(|()| s.advance_to(b)).is_err() {
            failed = true;
            break;
        }
    }
    assert!(failed && s.write_failure().is_some());
    let end = s.sample_count();
    s.finish_cut(end).unwrap();
    assert_same(&reference(&ms, end), &s);
}

#[test]
fn cutting_back_reopens_completed_chunks_of_every_kind() {
    let count = 3 * C;
    let dense = mixed_model(11, 0, count, Level::High);
    let ms = vec![
        dense.clone(),
        Model { initial: Level::Low, edges: vec![10, C + 7] },
        // quiet past the end: a run of quiet chunks is trimmed
        Model { initial: Level::High, edges: vec![3] },
        Model { initial: Level::Low, edges: vec![] },
    ];
    for end in [C / 2, C, C + 7, C + 8, 2 * C + 3 * C / 8, 2 * C + 5 * C / 8 + 2] {
        let levels: Vec<Level> = ms.iter().map(|m| m.initial).collect();
        let mut s = CaptureStore::new(&levels, Arc::new(MemFile::new()), 16, 1 << 20);
        for (slot, m) in ms.iter().enumerate() {
            s.push_edges(slot, &m.edges).unwrap();
            // the last channel ends where the capture ends, the others run past it
            let to = if slot == 3 { end } else { count };
            s.extend(slot, to).unwrap();
        }
        assert_eq!(s.sample_count(), end);
        let e = s.finish(end).unwrap_err().to_string();
        assert!(e.contains("past the end"), "{e}");
        s.finish_cut(end).unwrap();
        assert_same(&reference(&ms, end), &s);
        assert_eq!(s.level_at(0, end - 1).unwrap(), dense.level_at(end - 1), "end {end}");
    }
}
