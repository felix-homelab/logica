//! `.lacap` (`docs/formats/lacap.md`): round trips, saving in place, recovery from an interrupted save, damaged and
//! truncated files, blob offsets above 4 GiB, and run records (format 1.1) with what a hostile file can claim in them.

#![allow(clippy::cast_possible_truncation)]

mod common;

use std::collections::BTreeMap;
use std::io;
use std::sync::{Arc, Mutex};

use common::*;
use logica_core::capture::{CaptureMeta, CaptureState, ChannelInfo, Note, NoteLevel, Source, SourceKind};
use logica_core::io::{MemFile, RandomAccess};
use logica_core::lacap::{self, LacapError};
use logica_core::store::{CaptureStore, StoreError};
use logica_core::{Level, Sample};

fn meta(channels: usize) -> CaptureMeta {
    CaptureMeta {
        id: "c1".into(),
        title: "Test capture".into(),
        source: Source { kind: SourceKind::Synthetic, detail: "tests".into() },
        sample_rate_hz: 100e6,
        trigger: Some(12),
        channels: (0..channels)
            .map(|i| ChannelInfo {
                index: i as u32 * 2,
                name: format!("CH{i}"),
                colour: Some("#e54242".into()),
                enabled: true,
                threshold_volts: None,
            })
            .collect(),
        segments: vec![0..1000, 2000..3000],
        notes: vec![Note { level: NoteLevel::Info, message: "made by a test".into() }],
        state: CaptureState::Complete,
        failure: None,
        limit: None,
        artefact: None,
        saved_decoders: vec![],
    }
}

fn models(count: u64) -> Vec<Model> {
    vec![
        mixed_model(41, 0, count, Level::Low),
        Model { initial: Level::High, edges: vec![] },
        Model { initial: Level::Low, edges: vec![3, C, count - 1] },
    ]
}

/// A finished capture recorded into a working `.lacap` in `file`.
fn record(file: Arc<dyn RandomAccess>, models: &[Model], count: u64, budget: usize) -> CaptureStore {
    let levels: Vec<Level> = models.iter().map(|m| m.initial).collect();
    let mut s = lacap::new_capture(file, &levels, budget).unwrap();
    for (slot, m) in models.iter().enumerate() {
        s.push_edges(slot, &m.edges).unwrap();
    }
    s.finish(count).unwrap();
    s
}

fn reopen(bytes: Vec<u8>) -> Result<lacap::Opened, LacapError> {
    lacap::open(Arc::new(MemFile::from_bytes(bytes)), 1 << 30)
}

#[test]
fn save_in_place_and_save_as_round_trip() {
    let count = 2 * C + 4321;
    let ms = models(count);
    let file = Arc::new(MemFile::new());
    let s = record(file.clone(), &ms, count, 3 << 20); // small cache: some chunks evicted while recording
    let session = serde_json::json!({ "markers": [ { "at": 5 } ] });
    lacap::save(&s, &meta(3), &session).unwrap();
    let o = reopen(file.to_bytes()).unwrap();
    assert!(!o.recovered);
    assert_eq!(o.meta, meta(3));
    assert_eq!(o.session, session);
    assert_same(&s, &o.store);

    // a compact copy of the reopened capture, and of the original
    let copy = MemFile::new();
    lacap::save_as(&o.store, &o.meta, &o.session, &copy).unwrap();
    let o2 = reopen(copy.to_bytes()).unwrap();
    assert_same(&s, &o2.store);
    assert!(copy.size().unwrap() <= file.size().unwrap());

    // saving again appends; the newest save is what opens
    let mut m2 = meta(3);
    m2.title = "Renamed".into();
    lacap::save(&s, &m2, &session).unwrap();
    let o3 = reopen(file.to_bytes()).unwrap();
    assert_eq!(o3.meta.title, "Renamed");
    assert!(!o3.recovered);
    assert_same(&s, &o3.store);
}

#[test]
fn a_failure_is_kept_in_the_index_and_a_file_without_one_opens_as_before() {
    let count = C + 100;
    let ms = models(count);
    let file = Arc::new(MemFile::new());
    let s = record(file.clone(), &ms, count, 1 << 30);
    // no failure: the key is not written at all, which is what a file from before it looks like
    let mut m = meta(3);
    m.state = CaptureState::Aborted;
    lacap::save(&s, &m, &serde_json::Value::Null).unwrap();
    let index = lacap::read_index(&*file).unwrap().index;
    assert!(index["capture"].get("failure").is_none(), "{index}");
    let o = reopen(file.to_bytes()).unwrap();
    assert_eq!(o.meta.failure, None);
    assert_eq!(o.meta.state, CaptureState::Aborted);
    // with one: written as a string and read back
    m.failure = Some("The cable came loose.".into());
    lacap::save(&s, &m, &serde_json::Value::Null).unwrap();
    let index = lacap::read_index(&*file).unwrap().index;
    assert_eq!(index["capture"]["failure"], "The cable came loose.");
    let o = reopen(file.to_bytes()).unwrap();
    assert_eq!(o.meta.failure.as_deref(), Some("The cable came loose."));
}

#[test]
fn an_interrupted_save_opens_the_previous_state_and_the_next_save_cuts_it_off() {
    let count = C + 100;
    let ms = models(count);
    let file = Arc::new(MemFile::new());
    let s = record(file.clone(), &ms, count, 1 << 30);
    lacap::save(&s, &meta(3), &serde_json::Value::Null).unwrap();
    let good = file.to_bytes();
    // A second save that stopped half way: some table bytes, no footer.
    let mut m2 = meta(3);
    m2.title = "second".into();
    lacap::save(&s, &m2, &serde_json::Value::Null).unwrap();
    let full = file.to_bytes();
    for cut in [good.len() + 1, good.len() + 50, full.len() - 33, full.len() - 1] {
        let o = reopen(full[..cut].to_vec()).unwrap();
        assert!(o.recovered, "cut at {cut}");
        assert_eq!(o.meta.title, "Test capture");
        assert!(o.meta.notes.iter().any(|n| n.message.contains("interrupted")));
        assert_same(&s, &o.store);
    }
    // Saving the recovered capture cuts the partial append off and leaves a clean file.
    let partial = Arc::new(MemFile::from_bytes(full[..good.len() + 50].to_vec()));
    let o = lacap::open(partial.clone(), 1 << 30).unwrap();
    lacap::save(&o.store, &m2, &o.session).unwrap();
    let again = lacap::open(partial.clone(), 1 << 30).unwrap();
    assert!(!again.recovered);
    assert_eq!(again.meta.title, "second");
    assert_same(&s, &again.store);
}

#[test]
fn the_index_reads_without_opening_and_reports_an_unfinished_save() {
    let count = C + 100;
    let file = Arc::new(MemFile::new());
    let s = record(file.clone(), &models(count), count, 1 << 30);
    let session = serde_json::json!({ "markers": [] });
    lacap::save(&s, &meta(3), &session).unwrap();
    let good = file.to_bytes();
    let i = lacap::read_index(&MemFile::from_bytes(good.clone())).unwrap();
    // No run record in it, so it is a 1.0 file that older builds read too.
    assert_eq!(i.version, (lacap::MAJOR, 0));
    assert!(!i.recovered);
    assert_eq!((i.unfinished_bytes, i.size), (0, good.len() as u64));
    assert_eq!(i.index["format"], "lacap");
    assert_eq!(i.index["sampleCount"], count);
    assert_eq!(i.index["capture"]["title"], "Test capture");
    assert_eq!(i.index["session"], session);
    assert_eq!(i.index["tables"].as_array().unwrap().len(), 3);

    // a save that stopped half way: the previous index, and how much is unfinished
    let mut m2 = meta(3);
    m2.title = "second".into();
    lacap::save(&s, &m2, &session).unwrap();
    let cut = file.to_bytes()[..good.len() + 50].to_vec();
    let i = lacap::read_index(&MemFile::from_bytes(cut)).unwrap();
    assert!(i.recovered);
    assert_eq!(i.unfinished_bytes, 50);
    assert_eq!(i.index["capture"]["title"], "Test capture");

    // not a .lacap, and a newer format
    assert!(matches!(
        lacap::read_index(&MemFile::from_bytes(b"PK\x03\x04 not ours".to_vec())),
        Err(LacapError::NotLacap)
    ));
    let mut newer = good.clone();
    newer[8] = 9;
    assert!(matches!(
        lacap::read_index(&MemFile::from_bytes(newer)),
        Err(LacapError::Newer { major: 9, .. })
    ));
}

#[test]
fn truncated_files_never_panic_and_say_why() {
    let count = C + 10;
    let file = Arc::new(MemFile::new());
    let s = record(file.clone(), &models(count), count, 1 << 30);
    lacap::save(&s, &meta(3), &serde_json::Value::Null).unwrap();
    let bytes = file.to_bytes();
    let mut cuts: Vec<usize> = (0..40).collect();
    cuts.extend((40..bytes.len()).step_by(bytes.len() / 97 + 1));
    cuts.extend(bytes.len() - 40..bytes.len());
    for cut in cuts {
        let err = reopen(bytes[..cut].to_vec()).unwrap_err();
        let msg = err.to_string();
        match err {
            LacapError::NotLacap => assert!(cut < 16, "cut {cut}: {msg}"),
            LacapError::NoCompleteSave => assert!(msg.contains("no complete save"), "{msg}"),
            other => panic!("cut {cut}: unexpected {other}"),
        }
    }
}

#[test]
fn damage_is_reported_by_place() {
    let count = 2 * C;
    let ms = vec![Model { initial: Level::Low, edges: vec![5, C + 5] }];
    let file = Arc::new(MemFile::new());
    let s = record(file.clone(), &ms, count, 1 << 30);
    let mut m = meta(1);
    m.channels.truncate(1);
    lacap::save(&s, &m, &serde_json::Value::Null).unwrap();
    let bytes = file.to_bytes();

    // a chunk blob
    let loc = *s.chunks(0).unwrap()[1].payload_at.get().unwrap();
    let mut b = bytes.clone();
    b[(loc.offset + 20) as usize] ^= 1;
    let o = reopen(b).unwrap();
    assert_eq!(o.store.level_at(0, 6).unwrap(), Level::High, "chunk 0 still reads");
    let e = o.store.edges_in(0, 0, count).unwrap_err();
    assert!(matches!(e, StoreError::Damaged { slot: 0, chunk: 1, .. }), "{e}");

    // the index (just before the footer): no earlier save, so it is damage
    let mut b = bytes.clone();
    let n = b.len();
    b[n - 40] ^= 0xff;
    let e = reopen(b).unwrap_err();
    assert_eq!(e.to_string(), "This .lacap file is damaged: its index does not match its checksum.");

    // the channel table: the last blob before the index; flip a byte inside it
    let mut b = bytes.clone();
    let index_at = u64::from_le_bytes(b[b.len() - 32..b.len() - 24].try_into().unwrap()) as usize;
    b[index_at - 30] ^= 0xff;
    let e = reopen(b).unwrap_err();
    assert!(
        e.to_string().starts_with("This .lacap file is damaged: the channel table of channel 0 is unusable"),
        "{e}"
    );
}

#[test]
fn foreign_and_newer_files_are_refused_clearly() {
    let e = reopen(b"PK\x03\x04 this is a zip".to_vec()).unwrap_err();
    assert_eq!(e.to_string(), "This is not a .lacap file: it does not start with the LACAP header.");
    let mut h = b"LACAP\0\r\n".to_vec();
    h.extend_from_slice(&2u16.to_le_bytes());
    h.extend_from_slice(&3u16.to_le_bytes());
    h.extend_from_slice(&[0; 4]);
    h.extend_from_slice(&[0; 64]);
    let e = reopen(h).unwrap_err();
    assert!(e.to_string().contains("newer version of Logica (format 2.3)"), "{e}");
}

#[test]
fn only_finished_captures_with_matching_channels_are_saved() {
    let file = Arc::new(MemFile::new());
    let mut s = lacap::new_capture(file, &[Level::Low], 1 << 20).unwrap();
    s.push_edges(0, &[4]).unwrap();
    let e = lacap::save(&s, &meta(1), &serde_json::Value::Null).unwrap_err();
    assert_eq!(e.to_string(), "The capture is still running; it can be saved once it has ended.");
    s.finish(10).unwrap();
    let e = lacap::save(&s, &meta(2), &serde_json::Value::Null).unwrap_err();
    assert!(e.to_string().contains("describes 2 channel(s) but holds data for 1"));
}

#[test]
fn empty_captures_round_trip() {
    let file = Arc::new(MemFile::new());
    let mut s = lacap::new_capture(file.clone(), &[Level::High, Level::Low], 1 << 20).unwrap();
    s.finish(0).unwrap();
    lacap::save(&s, &meta(2), &serde_json::Value::Null).unwrap();
    let o = reopen(file.to_bytes()).unwrap();
    assert_eq!(o.store.sample_count(), 0);
    assert_eq!(o.store.initial_level(0).unwrap(), Level::High);
}

/// A sparse in-memory file, so blob offsets above 4 GiB can be tested without 4 GiB of memory.
#[derive(Default)]
struct SparseFile {
    pages: Mutex<BTreeMap<u64, Vec<u8>>>,
    size: Mutex<u64>,
}
const PAGE: u64 = 1 << 16;
impl RandomAccess for SparseFile {
    fn size(&self) -> io::Result<u64> {
        Ok(*self.size.lock().unwrap())
    }
    fn read_exact_at(&self, offset: u64, buf: &mut [u8]) -> io::Result<()> {
        if offset + buf.len() as u64 > *self.size.lock().unwrap() {
            return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "eof"));
        }
        let pages = self.pages.lock().unwrap();
        for (i, b) in buf.iter_mut().enumerate() {
            let p = offset + i as u64;
            *b = pages.get(&(p / PAGE)).map_or(0, |v| v[(p % PAGE) as usize]);
        }
        Ok(())
    }
    fn write_all_at(&self, offset: u64, data: &[u8]) -> io::Result<()> {
        let mut pages = self.pages.lock().unwrap();
        for (i, &b) in data.iter().enumerate() {
            let p = offset + i as u64;
            pages.entry(p / PAGE).or_insert_with(|| vec![0; PAGE as usize])[(p % PAGE) as usize] = b;
        }
        let mut size = self.size.lock().unwrap();
        *size = (*size).max(offset + data.len() as u64);
        Ok(())
    }
    fn set_len(&self, len: u64) -> io::Result<()> {
        *self.size.lock().unwrap() = len;
        self.pages.lock().unwrap().retain(|&p, _| p * PAGE < len);
        Ok(())
    }
    fn sync(&self) -> io::Result<()> {
        Ok(())
    }
}

#[test]
fn blob_offsets_above_4_gib() {
    let file: Arc<SparseFile> = Arc::new(SparseFile::default());
    let dynfile: Arc<dyn RandomAccess> = file.clone();
    lacap::new_capture(dynfile.clone(), &[Level::Low], 1).unwrap();
    // Blobs start at 5 GiB: the gap is dead space, which readers never look at.
    let mut s = CaptureStore::new(&[Level::Low], dynfile.clone(), 5 << 30, 1);
    let edges: Vec<Sample> = (1..5000).map(|i| i * 3).collect();
    s.push_edges(0, &edges).unwrap();
    s.finish(C + 7).unwrap();
    let mut m = meta(1);
    m.channels.truncate(1);
    lacap::save(&s, &m, &serde_json::Value::Null).unwrap();
    assert!(s.chunks(0).unwrap()[0].payload_at.get().unwrap().offset > 1 << 32);
    let o = lacap::open(dynfile, 1).unwrap();
    assert_eq!(o.store.edges_in(0, 0, C).unwrap(), edges);
    assert_eq!(o.store.transitions_in(0, 0, 1 << 16).unwrap(), 4999);
}

/// Replaces the index of a saved file by `edit(json)`, packed and sealed with a right checksum.
fn with_index(bytes: &[u8], edit: impl FnOnce(&mut serde_json::Value)) -> Vec<u8> {
    let foot = bytes.len() - 32;
    let le = |at: usize| u64::from_le_bytes(bytes[at..at + 8].try_into().unwrap()) as usize;
    let (at, len) = (le(foot), le(foot + 8));
    let json = miniz_oxide::inflate::decompress_to_vec(&bytes[at..at + len]).unwrap();
    let mut v: serde_json::Value = serde_json::from_slice(&json).unwrap();
    edit(&mut v);
    let packed = miniz_oxide::deflate::compress_to_vec(&serde_json::to_vec(&v).unwrap(), 6);
    let mut out = bytes[..at].to_vec();
    out.extend_from_slice(&packed);
    out.extend_from_slice(&(at as u64).to_le_bytes());
    out.extend_from_slice(&(packed.len() as u64).to_le_bytes());
    out.extend_from_slice(&crc32fast::hash(&packed).to_le_bytes());
    out.extend_from_slice(&bytes[foot + 20..]);
    out
}

#[test]
fn an_index_claiming_a_capture_beyond_the_store_limit_is_refused_with_a_reason() {
    let count = C + 100;
    let file = Arc::new(MemFile::new());
    let s = record(file.clone(), &models(count), count, 1 << 30);
    lacap::save(&s, &meta(3), &serde_json::Value::Null).unwrap();
    let bytes = file.to_bytes();
    for claimed in [logica_core::store::MAX_SAMPLES + 1, u64::MAX >> 10] {
        let hostile = with_index(&bytes, |v| v["sampleCount"] = claimed.into());
        let e = reopen(hostile).unwrap_err();
        assert!(matches!(e, LacapError::Store(StoreError::TooLong { .. })), "{e}");
        assert!(e.to_string().contains("too long to hold"), "{e}");
    }
    // The same edit within the limit, far or near, is caught by the table check (which lists the
    // chunks the capture needs), not mistaken for a long capture.
    for claimed in [u64::MAX >> 12, count + C] {
        let wrong = with_index(&bytes, |v| v["sampleCount"] = claimed.into());
        let e = reopen(wrong).unwrap_err();
        assert!(
            matches!(e, LacapError::Damaged(_)) && e.to_string().contains("but the capture needs"),
            "{e}"
        );
    }
}

/// The format minor of a file, from its header.
fn minor(bytes: &[u8]) -> u16 {
    u16::from_le_bytes([bytes[10], bytes[11]])
}

/// One channel slot's table blob: where it starts and how long it is.
fn table_of(bytes: &[u8], slot: usize) -> (usize, usize) {
    let i = lacap::read_index(&MemFile::from_bytes(bytes.to_vec())).unwrap();
    let t = &i.index["tables"][slot];
    (t[0].as_u64().unwrap() as usize, t[1].as_u64().unwrap() as usize)
}

/// Changes the payload of a channel table (after its blob header) and seals it with a right CRC,
/// so the change reaches the checks behind the checksum.
fn edit_table(bytes: &[u8], slot: usize, edit: impl FnOnce(&mut [u8])) -> Vec<u8> {
    let (at, len) = table_of(bytes, slot);
    let mut b = bytes.to_vec();
    edit(&mut b[at + 16..at + len - 4]);
    let crc = crc32fast::hash(&b[at + 16..at + len - 4]);
    b[at + len - 4..at + len].copy_from_slice(&crc.to_le_bytes());
    b
}

fn u32_in(t: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(t[at..at + 4].try_into().unwrap())
}

/// A finished capture of `count` samples saved once into a working file: its bytes and its store.
fn saved(ms: &[Model], count: u64) -> (Vec<u8>, CaptureStore) {
    let file = Arc::new(MemFile::new());
    let s = record(file.clone(), ms, count, 1 << 20);
    let mut m = meta(ms.len());
    m.channels.truncate(ms.len());
    lacap::save(&s, &m, &serde_json::Value::Null).unwrap();
    (file.to_bytes(), s)
}

/// Reopens `bytes`, checks it holds the same signal as `s`, and that a compact copy does too and has
/// the same version. Returns the copy.
fn round_trip(bytes: Vec<u8>, s: &CaptureStore) -> Vec<u8> {
    let v = minor(&bytes);
    let o = reopen(bytes).unwrap();
    assert_same(s, &o.store);
    let copy = MemFile::new();
    lacap::save_as(&o.store, &o.meta, &o.session, &copy).unwrap();
    let copy = copy.to_bytes();
    assert_eq!(minor(&copy), v, "save as keeps the version");
    assert_same(s, &reopen(copy.clone()).unwrap().store);
    copy
}

/// 2^50 samples with a few edges: a quiet line is one run record, so the file is a few kilobytes
/// (format 1.0 needed a record per chunk: 2^26 x 40 bytes = 2.5 GiB per channel).
#[test]
fn a_capture_of_2_pow_50_samples_with_a_few_edges_is_a_small_file() {
    let count = 1u64 << 50;
    let far = count - 3 * C;
    let ms = vec![
        Model { initial: Level::Low, edges: vec![5, 1000 * C + 3, far + 7, far + C] },
        Model { initial: Level::High, edges: vec![] },
    ];
    let (bytes, s) = saved(&ms, count);
    let _ = std::io::Write::write_all(
        &mut std::io::stderr(),
        format!("2^50 samples, 2 channels, 4 edges: {} bytes\n", bytes.len()).as_bytes(),
    );
    assert!(bytes.len() < 8 << 10, "{} bytes", bytes.len());
    assert_eq!(minor(&bytes), 1);
    let i = lacap::read_index(&MemFile::from_bytes(bytes.clone())).unwrap();
    assert_eq!(i.index["version"], serde_json::json!([1, 1]));
    let copy = round_trip(bytes, &s);
    assert!(copy.len() < 8 << 10);
    let o = reopen(copy).unwrap();
    assert_eq!(o.store.chunk_count(0).unwrap(), count / C);
    assert_eq!(o.store.chunks(1).unwrap().len(), 1, "a quiet line is one summary");
    for (slot, m) in ms.iter().enumerate() {
        assert_eq!(o.store.edges_in(slot, 0, count).unwrap(), m.edges);
        for at in [0, 6, far + 6, far + 7, far + C - 1, far + C, count - 1] {
            assert_eq!(o.store.level_at(slot, at).unwrap(), m.level_at(at), "slot {slot} at {at}");
        }
    }
}

/// A capture past the store's old limit of 2^44 samples saves small as well and reopens with its
/// quiet runs.
#[test]
fn a_capture_past_2_pow_44_samples_saves_small_and_reopens_with_its_quiet_runs() {
    let far = 1u64 << 44;
    let count = far + 3 * C + 5;
    let ms = vec![
        Model { initial: Level::Low, edges: vec![5, 1000 * C + 3, far + 7, far + C] },
        Model { initial: Level::High, edges: vec![] },
    ];
    let (bytes, s) = saved(&ms, count);
    assert!(bytes.len() < 8 << 10, "{} bytes", bytes.len());
    let o = reopen(bytes.clone()).unwrap();
    assert_eq!(o.store.chunks(0).unwrap().len(), s.chunks(0).unwrap().len());
    round_trip(bytes, &s);
}

/// Dense, sparse and quiet chunks side by side, with runs at the start, in the middle and at the
/// end of a channel, and a channel that is quiet throughout.
#[test]
fn mixed_dense_and_quiet_channels_round_trip_with_runs_at_both_ends() {
    let chunks = lacap::RUNS_FROM + 10;
    let count = chunks * C - 77;
    let mid = (chunks / 2) * C;
    let mut dense: Vec<Sample> = vec![mid + 3];
    dense.extend((0..700_000).map(|k| mid + C + 10 + 2 * k)); // more than 2^19: a bits chunk
    dense.push(mid + 3 * C + 9);
    let ms = vec![
        // a run at the start and at the end, dense and sparse chunks between
        Model { initial: Level::High, edges: dense },
        // edges in the first and the last chunk, a run between
        Model { initial: Level::Low, edges: vec![1, 2, 3, count - C / 2, count - 2] },
        Model { initial: Level::High, edges: vec![] },
    ];
    let (bytes, s) = saved(&ms, count);
    assert_eq!(minor(&bytes), 1);
    assert!(bytes.len() < 4 << 20, "{} bytes: no record per chunk", bytes.len());
    // The table header lists the chunks and, apart, its records: one per summary.
    for slot in 0..3 {
        let (at, _) = table_of(&bytes, slot);
        let t = &bytes[at + 16..];
        assert_eq!(u64::from(u32_in(t, 4)), chunks);
        assert_eq!(u32_in(t, 12) as usize, s.chunks(slot).unwrap().len());
    }
    round_trip(bytes.clone(), &s);
    let o = reopen(bytes).unwrap();
    for (slot, m) in ms.iter().enumerate() {
        for at in [0, 3, 4, mid, mid + 3, mid + 4, mid + C + 11, count - C, count - 2, count - 1] {
            assert_eq!(o.store.level_at(slot, at).unwrap(), m.level_at(at), "slot {slot} at {at}");
        }
        assert_eq!(o.store.transitions_in(slot, 0, count).unwrap(), m.edges.len() as u64);
    }
}

/// Run records are written only when they spare at least `RUNS_FROM` records: below that a file is
/// a 1.0 file, byte for byte what an older build writes and reads.
#[test]
fn ordinary_captures_stay_format_1_0_and_long_quiet_ones_become_1_1() {
    for (chunks, want) in [(1, 0), (2, 0), (lacap::RUNS_FROM, 0), (lacap::RUNS_FROM + 1, 1)] {
        let count = chunks * C;
        let ms = vec![Model { initial: Level::High, edges: vec![] }];
        let (bytes, s) = saved(&ms, count);
        assert_eq!(minor(&bytes), want, "{chunks} chunks");
        let (at, len) = table_of(&bytes, 0);
        let t = &bytes[at + 16..at + len - 4];
        if want == 0 {
            assert_eq!(u32_in(t, 12), 0, "a 1.0 table: reserved, a record per chunk");
            assert_eq!(t.len() as u64, 16 + chunks * 40);
        } else {
            assert_eq!((u32_in(t, 12), t.len()), (1, 16 + 40), "one run record");
            assert_eq!(&t[16..19], &[3, 1, 1]);
        }
        round_trip(bytes, &s);
    }
    // Busy channels spare nothing: a long capture with an edge in every chunk stays 1.0.
    let count = 40 * C;
    let ms = vec![Model { initial: Level::Low, edges: (0..40).map(|k| k * C + 9).collect() }];
    assert_eq!(minor(&saved(&ms, count).0), 0);
}

/// Saving in place over a 1.1 file: the header says 1.1 before the first run record and stays so.
#[test]
fn saving_in_place_keeps_format_1_1_and_writes_it_before_the_runs() {
    let count = (lacap::RUNS_FROM + 3) * C;
    let ms = vec![Model { initial: Level::Low, edges: vec![C + 1] }];
    let (bytes, s) = saved(&ms, count);
    assert_eq!(minor(&bytes), 1);
    let file = Arc::new(MemFile::from_bytes(bytes));
    let o = lacap::open(file.clone(), 1 << 20).unwrap();
    lacap::save(&o.store, &o.meta, &serde_json::json!({ "markers": [1] })).unwrap();
    let again = file.to_bytes();
    assert_eq!(minor(&again), 1);
    let o = reopen(again.clone()).unwrap();
    assert_eq!(o.session, serde_json::json!({ "markers": [1] }));
    assert_same(&s, &o.store);
    // An interrupted save of runs over a 1.0 file leaves a 1.1 header over 1.0 content: it opens.
    let short = vec![Model { initial: Level::Low, edges: vec![9] }];
    let (one_o, s1) = saved(&short, 3 * C);
    let mut b = one_o;
    b[10] = 1;
    b.extend_from_slice(&[0xAB; 100]);
    let o = reopen(b).unwrap();
    assert!(o.recovered);
    assert_same(&s1, &o.store);
}

/// Every claim a hostile run record can make is refused with its reason, or, where it describes a
/// valid capture, costs one summary.
#[test]
fn hostile_run_records_are_refused_with_a_reason() {
    let chunks = lacap::RUNS_FROM + 4;
    let count = chunks * C;
    // records: chunk 0 (offsets), chunk 1 (offsets), a run of the rest
    let ms = vec![Model { initial: Level::Low, edges: vec![5, C + 3] }];
    let (good, _) = saved(&ms, count);
    assert!(reopen(good.clone()).is_ok());
    let run = 16 + 2 * 40;
    let set_u64 = |t: &mut [u8], at: usize, v: u64| t[at..at + 8].copy_from_slice(&v.to_le_bytes());
    let refused = |b: Vec<u8>, why: &str| {
        let e = reopen(b).unwrap_err();
        assert!(matches!(e, LacapError::Damaged(_)), "{e}");
        let text = e.to_string();
        assert!(
            text.starts_with("This .lacap file is damaged: the channel table of channel 0 is unusable: "),
            "{text}"
        );
        assert!(text.contains(why), "want {why:?}: {text}");
    };
    refused(edit_table(&good, 0, |t| set_u64(t, run + 8, 0)), "chunk 2 is a run of no chunks");
    for n in [chunks - 1, chunks, u64::MAX >> 1, u64::MAX] {
        refused(edit_table(&good, 0, |t| set_u64(t, run + 8, n)), "the run at chunk 2 reaches past the end");
    }
    let short = format!("its records cover {} of the {chunks} chunks", chunks - 1);
    refused(edit_table(&good, 0, |t| set_u64(t, run + 8, chunks - 3)), &short);
    refused(
        edit_table(&good, 0, |t| t[run + 1..run + 3].copy_from_slice(&[1, 1])),
        "chunk 2 does not continue",
    );
    refused(edit_table(&good, 0, |t| t[run + 2] = 1), "the record of chunk 2 contradicts itself");
    refused(edit_table(&good, 0, |t| t[run + 1..run + 3].copy_from_slice(&[2, 2])), "neither 0 nor 1");
    for at in [3, 4, 7, 16, 24, 39] {
        refused(edit_table(&good, 0, |t| t[run + at] = 1), "the record of chunk 2 contradicts itself");
    }
    // The record count: more than the chunks, more than the blob holds, fewer than the runs need.
    for n in [chunks as u32 + 1, u32::MAX] {
        refused(edit_table(&good, 0, |t| t[12..16].copy_from_slice(&n.to_le_bytes())), "more records than");
    }
    refused(edit_table(&good, 0, |t| t[12..16].copy_from_slice(&1000u32.to_le_bytes())), "cut short");
    refused(
        edit_table(&good, 0, |t| t[12..16].copy_from_slice(&2u32.to_le_bytes())),
        "its records cover 2 of",
    );
    // 0 (one record per chunk) with a run in it: the run reaches the end with records still listed.
    refused(edit_table(&good, 0, |t| t[12..16].copy_from_slice(&0u32.to_le_bytes())), "");
    // A run record in a file whose header says 1.0.
    let mut b = good.clone();
    b[10] = 0;
    refused(b, "chunk 2 is a run of quiet chunks, which format 1.0 does not have");

    // A newer minor that this version cannot read is reported as newer, not as damaged; one it
    // can read opens.
    let mut b = edit_table(&good, 0, |t| t[run] = 4);
    b[10] = 2;
    let e = reopen(b).unwrap_err();
    assert!(matches!(e, LacapError::Newer { major: 1, minor: 2 }), "{e}");
    assert!(e.to_string().contains("(format 1.2); this version reads formats up to 1.1"), "{e}");
    let mut b = good.clone();
    b[10] = 2;
    assert!(reopen(b).is_ok());

    // 2^53 samples in a few bytes: one run of 2^29 chunks. That is a valid quiet line and costs
    // one summary.
    let quiet = vec![Model { initial: Level::High, edges: vec![] }];
    let (q, _) = saved(&quiet, count);
    let max = logica_core::store::MAX_SAMPLES;
    let all = max / C;
    let b = with_index(&q, |v| v["sampleCount"] = max.into());
    let b = edit_table(&b, 0, |t| {
        t[4..8].copy_from_slice(&(all as u32).to_le_bytes());
        set_u64(t, 16 + 8, all);
    });
    let o = reopen(b).unwrap();
    assert_eq!(o.store.sample_count(), max);
    assert_eq!(o.store.chunks(0).unwrap().len(), 1);
    assert_eq!(o.store.level_at(0, max - 1).unwrap(), Level::High);
    assert_eq!(o.store.transitions_in(0, 0, max).unwrap(), 0);
}

/// A file the released v0.2.0 wrote (format 1.0, `fixtures/README.md`): what it holds is stated here,
/// not taken from the file.
#[test]
fn a_file_written_by_v0_2_0_opens_with_the_same_contents() {
    let bytes = include_bytes!("../../../fixtures/formats/lacap/v0.2.0.lacap");
    assert_eq!(minor(bytes), 0, "the fixture was not written again by a newer build");
    let opened = reopen(bytes.to_vec()).unwrap();

    let meta = &opened.meta;
    assert_eq!((meta.id.as_str(), meta.title.as_str()), ("c1", "Made-up signals"));
    assert_eq!(meta.source.kind, SourceKind::File);
    assert_eq!(meta.source.detail, "value change dump (VCD)");
    assert_eq!(meta.sample_rate_hz.to_bits(), 1e6_f64.to_bits());
    assert_eq!((meta.trigger, &meta.limit, &meta.failure), (None, &None, &None));
    assert_eq!(meta.state, CaptureState::Complete);
    assert_eq!(meta.segments, std::slice::from_ref(&(0..5000)));
    let channels: Vec<_> =
        meta.channels.iter().map(|c| (c.index, c.name.as_str(), c.colour.as_deref())).collect();
    let expected =
        [(0, "TX", "#e54242"), (1, "Clock", "#ff7f00"), (2, "EN", "#007fff"), (3, "HIGH", "#26ad34")];
    assert_eq!(channels, expected.map(|(i, name, colour)| (i, name, Some(colour))));

    // The signals of `signals.vcd`.
    let mut uart = Vec::new();
    let mut level = 1;
    for (i, byte) in b"Logica v0.2.0".iter().enumerate() {
        let bits = std::iter::once(0).chain((0..8).map(|b| (byte >> b) & 1)).chain(std::iter::once(1));
        for (n, bit) in bits.enumerate() {
            if bit != level {
                uart.push(100 + 120 * i as u64 + 10 * n as u64);
                level = bit;
            }
        }
    }
    let clock: Vec<u64> = (1..160).map(|n| n * 25).collect();
    let signals =
        [(Level::High, uart), (Level::Low, clock), (Level::Low, vec![91, 1660]), (Level::High, vec![])];
    assert_eq!(opened.store.sample_count(), 5000);
    for (slot, (initial, edges)) in signals.into_iter().enumerate() {
        assert_eq!(opened.store.initial_level(slot).unwrap(), initial, "channel {slot}");
        assert_eq!(opened.store.edges_in(slot, 0, 5000).unwrap(), edges, "channel {slot}");
    }

    assert_eq!(
        opened.session,
        serde_json::json!({
            "analog": {},
            "decoders": {"uart1": {
                "dataFormat": "ascii", "name": "Greeting", "packetLine": false, "protocol": "uart",
                "roles": {"data": 0}, "settings": {"baud": 100_000.0}
            }},
            "groups": {},
            "hidden": [],
            "markers": [
                {"at": 100, "by": "agent:fixture", "end": null, "id": "m2", "label": "first start bit",
                 "note": "made for the fixture"},
                {"at": 1000, "by": "agent:fixture", "end": 1500, "id": "m3", "label": "a range", "note": null}
            ]
        })
    );
}
