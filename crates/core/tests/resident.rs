//! How a live capture's resident memory grows with its length (issue #186, ADR 0018): 32 channels
//! at 100 MS/s with an edge on every channel in every chunk, the regime in which a channel pays
//! the full cost per chunk (the issue's cases (a) and (b)). A counting allocator measures the live
//! heap; the cache's own bytes are taken off, as it is bounded by its budget. The working file is
//! a real file in the temporary folder, so coarse LODs and payloads pushed out of the cache are
//! read back from there.
//!
//! `LOGICA_RESIDENT_SECONDS` sets the data time (default 20 s, about 3,800 chunks; the figures in
//! `docs/development/benchmarks.md` used 600 s).

// The counting allocator below is the one unsafe item: it forwards to `System`.
#![allow(unsafe_code, clippy::cast_precision_loss, clippy::cast_possible_truncation, clippy::cast_sign_loss)]

use std::alloc::{GlobalAlloc, Layout, System};
use std::fs::File;
use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicIsize, Ordering};

use logica_core::io::RandomAccess;
use logica_core::lacap;
use logica_core::{Level, Sample};

static LIVE: AtomicIsize = AtomicIsize::new(0);

struct Counting;
// SAFETY: forwards every call to the system allocator and only counts sizes.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        LIVE.fetch_add(l.size() as isize, Ordering::Relaxed);
        unsafe { System.alloc(l) }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        LIVE.fetch_sub(l.size() as isize, Ordering::Relaxed);
        unsafe { System.dealloc(p, l) }
    }
    unsafe fn alloc_zeroed(&self, l: Layout) -> *mut u8 {
        LIVE.fetch_add(l.size() as isize, Ordering::Relaxed);
        unsafe { System.alloc_zeroed(l) }
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, new: usize) -> *mut u8 {
        LIVE.fetch_add(new as isize - l.size() as isize, Ordering::Relaxed);
        unsafe { System.realloc(p, l, new) }
    }
}

#[global_allocator]
static A: Counting = Counting;

const C: u64 = 1 << 24;
const CHANNELS: usize = 32;
const RATE: f64 = 100e6;

struct Disk(File);

impl RandomAccess for Disk {
    fn size(&self) -> io::Result<u64> {
        Ok(self.0.metadata()?.len())
    }
    fn read_exact_at(&self, offset: u64, buf: &mut [u8]) -> io::Result<()> {
        #[cfg(unix)]
        return std::os::unix::fs::FileExt::read_exact_at(&self.0, buf, offset);
        #[cfg(windows)]
        {
            let mut done = 0;
            while done < buf.len() {
                let n = std::os::windows::fs::FileExt::seek_read(
                    &self.0,
                    &mut buf[done..],
                    offset + done as u64,
                )?;
                if n == 0 {
                    return Err(io::ErrorKind::UnexpectedEof.into());
                }
                done += n;
            }
            Ok(())
        }
    }
    fn write_all_at(&self, offset: u64, data: &[u8]) -> io::Result<()> {
        #[cfg(unix)]
        return std::os::unix::fs::FileExt::write_all_at(&self.0, data, offset);
        #[cfg(windows)]
        {
            let mut done = 0;
            while done < data.len() {
                done +=
                    std::os::windows::fs::FileExt::seek_write(&self.0, &data[done..], offset + done as u64)?;
            }
            Ok(())
        }
    }
    fn set_len(&self, len: u64) -> io::Result<()> {
        self.0.set_len(len)
    }
    fn sync(&self) -> io::Result<()> {
        Ok(())
    }
}

#[test]
fn resident_memory_per_second_of_a_busy_capture() {
    let seconds: f64 =
        std::env::var("LOGICA_RESIDENT_SECONDS").ok().and_then(|v| v.parse().ok()).unwrap_or(20.0);
    let chunks = (seconds * RATE / C as f64).ceil() as u64;
    let path = std::env::temp_dir().join(format!("logica-resident-{}.lacap", std::process::id()));
    let file = Arc::new(Disk(
        File::options().read(true).write(true).create(true).truncate(true).open(&path).unwrap(),
    ));
    let budget = 8 << 20;
    let mut s = lacap::new_capture(file, &[Level::Low; CHANNELS], budget).unwrap();
    let heap =
        |s: &logica_core::store::CaptureStore| LIVE.load(Ordering::Relaxed) - s.cache_stats().used as isize;
    // the first chunks settle the cache and the lists' first allocations
    let fill = |s: &mut logica_core::store::CaptureStore, from: u64, to: u64| {
        for k in from..to {
            for slot in 0..CHANNELS {
                let edges: Vec<Sample> = (0..4).map(|i| k * C + 1 + slot as u64 + i * 1000).collect();
                s.push_edges(slot, &edges).unwrap();
            }
            s.advance_to((k + 1) * C).unwrap();
        }
    };
    let warm = 64.min(chunks / 4);
    fill(&mut s, 0, warm);
    let (before, accounted) = (heap(&s), s.resident_bytes());
    fill(&mut s, warm, chunks);
    let (after, accounted_after) = (heap(&s), s.resident_bytes());
    let data_seconds = (chunks - warm) as f64 * C as f64 / RATE;
    let per_second = (after - before) as f64 / data_seconds;
    let accounted_per_second = (accounted_after - accounted) as f64 / data_seconds;
    println!(
        "{CHANNELS} channels at 100 MS/s, an edge in every chunk, {data_seconds:.0} s of data: heap beyond the cache grows {:.1} KB/s ({:.2} GB an hour), the store counts {:.1} KB/s",
        per_second / 1e3,
        per_second * 3600.0 / 1e9,
        accounted_per_second / 1e3
    );
    // a summary per channel and chunk: about 32 x 5.96 x 120 bytes a second, where it was about
    // 120 KB/s with the coarse LODs resident. The heap moves in steps as the summary lists double,
    // so only a long run measures it well; the store's count is exact at any length.
    assert!(accounted_per_second < 30e3, "{accounted_per_second} bytes a second");
    if seconds >= 300.0 {
        assert!(per_second < 60e3, "{per_second} bytes a second");
    }
    // and reading it all back works, through the cache and the file
    assert_eq!(s.transitions_in(5, 0, s.sample_count()).unwrap(), 4 * chunks);
    assert_eq!(s.lod(0, 0, C, 4).unwrap().len(), 4);
    drop(s);
    std::fs::remove_file(&path).ok();
}
