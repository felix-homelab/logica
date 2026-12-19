//! The working file of a ring capture (ADR 0018): one address space kept in segments of a fixed
//! size, `c1.lacap`, `c1.lacap.1`, `c1.lacap.2` and so on. Offsets only grow, as in any working
//! `.lacap`; when every byte written to a segment has been released (the chunks in it were dropped)
//! and it is not the last one, its file is deleted, so the disk holds what the capture keeps and at
//! most a segment more. Segment 0 holds the header and stays.
//!
//! Such a capture is saved with a compact copy (`lacap::save_as`), never in place: its working
//! file is several files.

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

use logica_core::io::RandomAccess;

use crate::fs::StdFile;

/// Bytes per segment unless chosen: 1 GiB.
pub const SEGMENT: u64 = 1 << 30;

struct Segments {
    files: BTreeMap<u64, StdFile>,
    /// Bytes written to each segment and not released yet.
    live: BTreeMap<u64, u64>,
    len: u64,
}

pub struct SegmentedFile {
    base: PathBuf,
    segment: u64,
    state: Mutex<Segments>,
}

impl std::fmt::Debug for SegmentedFile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SegmentedFile").field("base", &self.base).field("segment", &self.segment).finish()
    }
}

/// The file of segment `i` of `base`.
pub fn segment_path(base: &Path, i: u64) -> PathBuf {
    if i == 0 {
        base.to_path_buf()
    } else {
        let mut name = base.as_os_str().to_owned();
        name.push(format!(".{i}"));
        PathBuf::from(name)
    }
}

impl SegmentedFile {
    /// An empty file at `base` in segments of `segment` bytes (at least 1). Segments of an earlier
    /// file with the same name are removed first.
    pub fn create(base: &Path, segment: u64) -> io::Result<Self> {
        let first = StdFile::create(base)?;
        // `c1.lacap.<n>` beside it: dropping may have deleted the ones between
        let name = base.file_name().map(|n| format!("{}.", n.to_string_lossy())).unwrap_or_default();
        let dir = base.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or(Path::new("."));
        for entry in std::fs::read_dir(dir)?.flatten() {
            let file = entry.file_name().to_string_lossy().into_owned();
            let numbered = file
                .strip_prefix(&name)
                .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
            if numbered {
                std::fs::remove_file(entry.path())?;
            }
        }
        Ok(SegmentedFile {
            base: base.to_path_buf(),
            segment: segment.max(1),
            state: Mutex::new(Segments {
                files: BTreeMap::from([(0, first)]),
                live: BTreeMap::new(),
                len: 0,
            }),
        })
    }

    fn lock(&self) -> MutexGuard<'_, Segments> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// How many segment files there are now (tests and the disk figures of a capture).
    pub fn segments(&self) -> usize {
        self.lock().files.len()
    }

    /// The parts of `[offset, offset + len)`: segment, offset in it, offset in the range, length.
    fn parts(&self, offset: u64, len: u64) -> impl Iterator<Item = (u64, u64, usize, u64)> + use<> {
        let seg = self.segment;
        let mut at = offset;
        let end = offset.saturating_add(len);
        std::iter::from_fn(move || {
            (at < end).then(|| {
                let i = at / seg;
                let n = (seg - at % seg).min(end - at);
                let part = (i, at % seg, usize::try_from(at - offset).unwrap_or(usize::MAX), n);
                at += n;
                part
            })
        })
    }
}

impl RandomAccess for SegmentedFile {
    fn size(&self) -> io::Result<u64> {
        Ok(self.lock().len)
    }

    fn read_exact_at(&self, offset: u64, buf: &mut [u8]) -> io::Result<()> {
        let st = self.lock();
        if offset.saturating_add(buf.len() as u64) > st.len {
            return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "read past the end of the file"));
        }
        for (i, at, from, n) in self.parts(offset, buf.len() as u64) {
            let f = st.files.get(&i).ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::NotFound,
                    "that part of the capture was dropped and its file deleted",
                )
            })?;
            let to = from + usize::try_from(n).unwrap_or(usize::MAX);
            f.read_exact_at(at, &mut buf[from..to])?;
        }
        Ok(())
    }

    fn write_all_at(&self, offset: u64, data: &[u8]) -> io::Result<()> {
        let mut st = self.lock();
        for (i, at, from, n) in self.parts(offset, data.len() as u64) {
            let f = match st.files.entry(i) {
                std::collections::btree_map::Entry::Occupied(f) => f.into_mut(),
                std::collections::btree_map::Entry::Vacant(v) => {
                    v.insert(StdFile::create(&segment_path(&self.base, i))?)
                }
            };
            let to = from + usize::try_from(n).unwrap_or(usize::MAX);
            f.write_all_at(at, &data[from..to])?;
            *st.live.entry(i).or_default() += n;
            st.len = st.len.max(i * self.segment + at + n);
        }
        Ok(())
    }

    fn set_len(&self, len: u64) -> io::Result<()> {
        let mut st = self.lock();
        let last = len.div_ceil(self.segment);
        for i in st.files.keys().copied().filter(|&i| i > 0 && i >= last).collect::<Vec<_>>() {
            st.files.remove(&i);
            st.live.remove(&i);
            std::fs::remove_file(segment_path(&self.base, i))?;
        }
        if let Some(f) = st.files.get(&(len / self.segment)) {
            f.set_len(len % self.segment)?;
        }
        st.len = len;
        Ok(())
    }

    fn sync(&self) -> io::Result<()> {
        self.lock().files.values().try_for_each(StdFile::sync)
    }

    fn release(&self, offset: u64, len: u64) {
        let mut st = self.lock();
        let tail = st.len.saturating_sub(1) / self.segment;
        for (i, _, _, n) in self.parts(offset, len) {
            let left = st.live.get(&i).map_or(0, |l| l.saturating_sub(n));
            st.live.insert(i, left);
            // the segment being written to stays, and so does the one with the header
            if left == 0 && i > 0 && i < tail && st.files.remove(&i).is_some() {
                st.live.remove(&i);
                let _ = std::fs::remove_file(segment_path(&self.base, i));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("logica-segments-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("c1.lacap")
    }

    #[test]
    fn one_address_space_across_segments() {
        let b = base("rw");
        let f = SegmentedFile::create(&b, 10).unwrap();
        f.write_all_at(0, b"0123456789abcdefghij0123").unwrap();
        assert_eq!((f.size().unwrap(), f.segments()), (24, 3));
        let mut buf = [0u8; 8];
        f.read_exact_at(8, &mut buf).unwrap();
        assert_eq!(&buf, b"89abcdef");
        assert!(segment_path(&b, 2).exists());
        assert_eq!(f.read_exact_at(20, &mut buf).unwrap_err().kind(), io::ErrorKind::UnexpectedEof);
        f.set_len(12).unwrap();
        assert_eq!((f.size().unwrap(), f.segments()), (12, 2));
        assert!(!segment_path(&b, 2).exists());
        std::fs::remove_dir_all(b.parent().unwrap()).unwrap();
    }

    #[test]
    fn a_segment_whose_bytes_were_all_released_is_deleted() {
        let b = base("release");
        let f = SegmentedFile::create(&b, 10).unwrap();
        f.write_all_at(0, &[7u8; 45]).unwrap();
        assert_eq!(f.segments(), 5);
        f.release(10, 5);
        assert!(segment_path(&b, 1).exists(), "half of segment 1 is still in use");
        f.release(15, 12);
        assert!(!segment_path(&b, 1).exists(), "segment 1 is free");
        assert!(segment_path(&b, 2).exists(), "segment 2 has 3 bytes in use");
        f.release(0, 10);
        assert!(b.exists(), "segment 0 holds the header and stays");
        f.release(27, 18);
        assert!(!segment_path(&b, 2).exists() && !segment_path(&b, 3).exists());
        assert!(segment_path(&b, 4).exists(), "the last segment stays: it is being written");
        let mut buf = [0u8; 3];
        assert_eq!(f.read_exact_at(12, &mut buf).unwrap_err().kind(), io::ErrorKind::NotFound);
        f.read_exact_at(40, &mut buf).unwrap();
        // a new file with the same name starts without the old segments
        drop(f);
        let f = SegmentedFile::create(&b, 10).unwrap();
        assert!(!segment_path(&b, 4).exists());
        assert_eq!((f.size().unwrap(), f.segments()), (0, 1));
        std::fs::remove_dir_all(b.parent().unwrap()).unwrap();
    }
}
