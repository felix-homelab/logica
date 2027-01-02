#![allow(clippy::cast_possible_truncation, clippy::cast_precision_loss, clippy::cast_sign_loss)]
//! The live intake of our analyser's packed stream, stage by stage (`docs/development/benchmarks.md`,
//! "The live intake"). Needs no hardware: the packed test pattern is generated with the stream's
//! own encoder and fed to the driver's intake and the engine as fast as they take it. Run with
//! `cargo bench -p logica-engine --bench intake`.
//!
//! Stages, each alone so that a number is one stage's own:
//! 1. `reader`: `packed::Reader` and the decoder, the runs counted and dropped.
//! 2. `feeder`: the driver's `Intake` (reader, decoder, runs to each channel's edges) into a sink
//!    that only counts.
//! 3. `relay`: the same into the engine's `RelaySink` (owned copies over the bounded queue) and a
//!    thread that drops them.
//! 4. `store`: the same, each delivery applied to a capture store on the calling thread (in
//!    memory, then on disk): the cost of the store's append is the time spent in it.
//! 5. `engine`: the driver's stages (`capture::stages`, threads for framing, decoding and
//!    feeding) feeding a real engine capture (`capture.start`) that polls every
//!    2 ms as the MCP host's pump does, with a working file on disk. This is the whole path
//!    except USB.
//!
//! Stage `parts` takes framing, decoding, feeding and the store each alone, on one thread, each given
//! what the stage before it made. The signals named like `4ch1000-busy` are the stream modes (rate
//! in MS/s) with a quiet, ordinary (SPI at 10 MHz), busy (a 50 MHz bus) and worst-case signal
//! (noise held for as long as keeps it near 300 MB/s); `4ch1000*` is all four of a mode, and a row
//! of theirs says how many times the mode's rate it took. They are for
//! `LOGICA_BENCH_BLOCKS=changes` and `LOGICA_BENCH_PIECE=4096`, which is what the design sends and
//! what macOS reads. `LOGICA_BENCH_KEEP_MB` makes the engine's capture a ring capture.
//!
//! `LOGICA_BENCH_BLOCKS=changes` packs the signals into blocks of changes (issue #250, for testing
//! only: a test design sends them) instead of blocks of runs, and has the intake read them. The signals
//! `spi4` to `mix16` are models of dense buses at the stock's top rates, for that comparison.
//!
//! `LOGICA_BENCH_MB` (default 64) sets the packed bytes of stages 1 to 4; `LOGICA_BENCH_SECONDS`
//! (default 5) the length of stage 5 (60 for the sustained run); `LOGICA_BENCH_SIGNALS` a
//! comma-separated subset of `pattern4,pattern8,pattern16,pattern32,sparse,worst,plain4,plain8,plain16,plain32,fold2,fold1,foldrun2,foldrun1` or of the buses `spi4,qspi8,sdio8,emmc16,mix16,bus32`, which run only when named; `LOGICA_BENCH_DIR` where
//! the working files go (the temporary folder); `LOGICA_BENCH_PIECE` the bytes of one piece (358,400; the
//! relay's reads on macOS are 4,096), in whole blocks; `LOGICA_BENCH_STAGES` a subset of
//! `generate,parts,reader,feeder,stages,relay,store,engine` (`parts` only when named).

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::sync_channel;
use std::time::{Duration, Instant};

use logica_core::Level;
use logica_core::capture::{ChannelInfo, Note};
use logica_core::lacap::StoreTarget;
use logica_core::store::CaptureStore;
use logica_device::{
    Block, BlockSink, Capabilities, CaptureConfig, CaptureMode, Device, DeviceError, DeviceInfo, RateLimit,
    RunOutcome, StopSignal, VirtualDriver,
};
use logica_engine::live::{relay, relay_with};
use logica_engine::{Actor, Engine, EngineConfig, Invocation};
use logica_fnirsi_dla::capture::{Feeder, Intake, stages};
use logica_fnirsi_dla_protocol::packed::{
    BLOCK_BYTES, Block as PackedBlock, ChangesEncoder, Decoder, Encoder, Framer, Item, Reader, Sequencer,
    StartRule, Width, block_from_bytes, block_to_bytes, crc32, stream_pattern,
};
use serde_json::json;

/// The bytes of one piece, a read of the link: `LOGICA_BENCH_PIECE`, or 350 packets of 1 KiB.
fn piece_bytes() -> usize {
    static BYTES: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *BYTES.get_or_init(|| match std::env::var("LOGICA_BENCH_PIECE") {
        Ok(text) => text
            .parse()
            .ok()
            .filter(|bytes: &usize| *bytes > 0 && bytes.is_multiple_of(BLOCK_BYTES))
            .expect("LOGICA_BENCH_PIECE: whole blocks of 1,024 bytes"),
        Err(_) => 350 * BLOCK_BYTES,
    })
}

/// Whether the signals are packed into blocks of changes (`LOGICA_BENCH_BLOCKS`).
fn changes() -> bool {
    static CHANGES: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *CHANGES.get_or_init(|| match std::env::var("LOGICA_BENCH_BLOCKS").as_deref() {
        Err(_) | Ok("runs") => false,
        Ok("changes") => true,
        Ok(other) => panic!("LOGICA_BENCH_BLOCKS: runs or changes, not {other}"),
    })
}

#[derive(Clone, Copy)]
struct Signal {
    name: &'static str,
    width: Width,
    channels: u32,
    sample: fn(u64) -> u32,
    /// Sample times in a sample of the stream: 2 or 4 for the fast design's folded 2 and 1
    /// channels (`fpga::fast_fold`), where `channels` is the channels and the stream is W4.
    times: u32,
    /// The mode's rate in sample times a second, for the multiple of real time; 0 for none.
    rate: f64,
}

fn pattern(i: u64) -> u32 {
    stream_pattern(i)
}

/// A bus-like signal: a clock-like line, a slow strobe and a few lines that change now and then.
fn sparse(i: u64) -> u32 {
    let mut v = 0u32;
    v |= u32::from((i / 25) & 1 == 1);
    v |= u32::from((i / 5_000) & 1 == 1) << 1;
    let word = i / 1_300;
    // a stable pseudo-random byte per word of 1,300 samples
    let h = word.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 56;
    v | ((h as u32 & 0x3F) << 2)
}

/// The worst case: every line changes at random at every sample.
fn worst(i: u64) -> u32 {
    let mut x = i.wrapping_add(0x9E37_79B9_7F4A_7C15);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    (x ^ (x >> 31)) as u32
}

/// A busy bus the packer sends as plain blocks: the value changes at every third sample, too
/// often for the runs to fit (a token for three samples is more words than the samples take).
fn third(i: u64) -> u32 {
    (i / 3) as u32
}

/// Line `line` of a bus at `ns`: a new random level every `every` ns, up to 1 ns early or late as
/// the lines of a real bus are.
fn data(ns: u64, line: u32, every: u64) -> u32 {
    let skew = u64::from(line * 7 % 5) / 2;
    (worst((ns + skew) / every * 64 + u64::from(line)) & 1) << line
}

/// Line `line`: a clock with a period of `period` ns.
fn clock(ns: u64, line: u32, period: u64) -> u32 {
    u32::from(ns * 2 / period % 2 == 1) << line
}

/// `lines` data lines from line 1 on that change every `every` ns, and line 0 their clock.
fn bus(ns: u64, lines: u32, every: u64, period: u64) -> u32 {
    (1..=lines).fold(clock(ns, 0, period), |all, line| all | data(ns, line, every))
}

/// SPI at 25 MHz on 4 channels at 500 MS/s.
fn spi4(i: u64) -> u32 {
    bus(i * 2, 2, 40, 40)
}

/// QSPI at 50 MHz on both edges, 8 channels at 250 MS/s: next to noise.
fn qspi8(i: u64) -> u32 {
    bus(i * 4, 4, 10, 20)
}

/// SDIO at 50 MHz with 4 data lines, 8 channels at 250 MS/s.
fn sdio8(i: u64) -> u32 {
    bus(i * 4, 4, 20, 20)
}

/// eMMC at 50 MHz with 8 data lines, 16 channels at 125 MS/s.
fn emmc16(i: u64) -> u32 {
    bus(i * 8, 8, 20, 20)
}

/// SDIO at 50 MHz, SPI at 25 MHz, a UART and a free clock of 12 MHz, 16 channels at 125 MS/s.
fn mix16(i: u64) -> u32 {
    let ns = i * 8;
    bus(ns, 4, 20, 20) | bus(ns + 7, 2, 40, 40) << 5 | data(ns, 8, 1_085) | clock(ns, 9, 83)
}

/// 32 channels at 50 MS/s: SPI at 10 MHz twice, JTAG at 10 MHz, a clock of 12 MHz and slow lines.
fn bus32(i: u64) -> u32 {
    let ns = i * 20;
    bus(ns, 2, 100, 100)
        | bus(ns + 31, 2, 100, 100) << 8
        | bus(ns + 57, 3, 100, 100) << 16
        | clock(ns, 24, 83)
        | (25..32).fold(0, |all, line| all | data(ns, line, 2_500))
}

// The signals of the modes, by the time a sample takes: NS nanoseconds, LINES lines.

/// One line changes every 50 us.
fn quiet<const NS: u64>(i: u64) -> u32 {
    u32::from((i * NS / 50_000) % 2 == 1)
}

/// SPI at 10 MHz on 3 lines (all of them that 4 channels have but one), the rest still.
fn ordinary<const NS: u64>(i: u64) -> u32 {
    bus(i * NS, 2, 100, 100)
}

/// A bus at 50 MHz: its clock and DATA data lines that change at every clock.
fn busy<const NS: u64, const DATA: u32>(i: u64) -> u32 {
    bus(i * NS, DATA, 20, 20)
}

/// Every line at a new random level every HOLD samples: close to noise, and what the link still
/// carries (HOLD is chosen for about 300 MB/s).
fn noise<const HOLD: u64>(i: u64) -> u32 {
    worst(i / HOLD)
}

/// A stream mode of the DLA-32 Plus and a signal on it.
const fn mode(name: &'static str, width: Width, rate: f64, sample: fn(u64) -> u32) -> Signal {
    Signal { name, width, channels: width.bits(), sample, times: 1, rate }
}

const MODES: [Signal; 32] = [
    mode("4ch1000-quiet", Width::W4, 1e9, quiet::<1>),
    mode("4ch1000-ordinary", Width::W4, 1e9, ordinary::<1>),
    mode("4ch1000-busy", Width::W4, 1e9, busy::<1, 3>),
    mode("4ch1000-worst", Width::W4, 1e9, noise::<5>),
    mode("8ch500-quiet", Width::W8, 500e6, quiet::<2>),
    mode("8ch500-ordinary", Width::W8, 500e6, ordinary::<2>),
    mode("8ch500-busy", Width::W8, 500e6, busy::<2, 4>),
    mode("8ch500-worst", Width::W8, 500e6, noise::<5>),
    mode("16ch250-quiet", Width::W16, 250e6, quiet::<4>),
    mode("16ch250-ordinary", Width::W16, 250e6, ordinary::<4>),
    mode("16ch250-busy", Width::W16, 250e6, busy::<4, 8>),
    mode("16ch250-worst", Width::W16, 250e6, noise::<3>),
    mode("32ch125-quiet", Width::W32, 125e6, quiet::<8>),
    mode("32ch125-ordinary", Width::W32, 125e6, ordinary::<8>),
    mode("32ch125-busy", Width::W32, 125e6, busy::<8, 16>),
    mode("32ch125-worst", Width::W32, 125e6, noise::<3>),
    mode("4ch500-quiet", Width::W4, 500e6, quiet::<2>),
    mode("4ch500-ordinary", Width::W4, 500e6, ordinary::<2>),
    mode("4ch500-busy", Width::W4, 500e6, busy::<2, 3>),
    mode("4ch500-worst", Width::W4, 500e6, noise::<1>),
    mode("8ch250-quiet", Width::W8, 250e6, quiet::<4>),
    mode("8ch250-ordinary", Width::W8, 250e6, ordinary::<4>),
    mode("8ch250-busy", Width::W8, 250e6, busy::<4, 4>),
    mode("8ch250-worst", Width::W8, 250e6, noise::<1>),
    mode("16ch125-quiet", Width::W16, 125e6, quiet::<8>),
    mode("16ch125-ordinary", Width::W16, 125e6, ordinary::<8>),
    mode("16ch125-busy", Width::W16, 125e6, busy::<8, 8>),
    mode("16ch125-worst", Width::W16, 125e6, noise::<1>),
    mode("32ch50-quiet", Width::W32, 50e6, quiet::<20>),
    mode("32ch50-ordinary", Width::W32, 50e6, ordinary::<20>),
    mode("32ch50-busy", Width::W32, 50e6, busy::<20, 16>),
    mode("32ch50-worst", Width::W32, 50e6, noise::<1>),
];

const SIGNALS: [Signal; 20] = [
    Signal { name: "pattern4", width: Width::W4, channels: 4, sample: pattern, times: 1, rate: 0.0 },
    Signal { name: "pattern32", width: Width::W32, channels: 32, sample: pattern, times: 1, rate: 0.0 },
    Signal { name: "pattern16", width: Width::W16, channels: 16, sample: pattern, times: 1, rate: 0.0 },
    Signal { name: "pattern8", width: Width::W8, channels: 8, sample: pattern, times: 1, rate: 0.0 },
    Signal { name: "sparse", width: Width::W32, channels: 32, sample: sparse, times: 1, rate: 0.0 },
    Signal { name: "worst", width: Width::W32, channels: 32, sample: worst, times: 1, rate: 0.0 },
    // every block a plain one (the runs never fit), as a busy signal at that width gives
    Signal { name: "plain4", width: Width::W4, channels: 4, sample: third, times: 1, rate: 0.0 },
    Signal { name: "plain8", width: Width::W8, channels: 8, sample: third, times: 1, rate: 0.0 },
    Signal { name: "plain16", width: Width::W16, channels: 16, sample: third, times: 1, rate: 0.0 },
    Signal { name: "plain32", width: Width::W32, channels: 32, sample: third, times: 1, rate: 0.0 },
    // 1 and 2 channels at 1 GS/s in folded 4-lane blocks: busy (plain blocks), and the pattern
    // (runs)
    Signal { name: "fold2", width: Width::W4, channels: 2, sample: third, times: 2, rate: 0.0 },
    Signal { name: "fold1", width: Width::W4, channels: 1, sample: third, times: 4, rate: 0.0 },
    Signal { name: "foldrun2", width: Width::W4, channels: 2, sample: pattern, times: 2, rate: 0.0 },
    Signal { name: "foldrun1", width: Width::W4, channels: 1, sample: pattern, times: 4, rate: 0.0 },
    // buses, for blocks of changes
    Signal { name: "spi4", width: Width::W4, channels: 4, sample: spi4, times: 1, rate: 0.0 },
    Signal { name: "qspi8", width: Width::W8, channels: 8, sample: qspi8, times: 1, rate: 0.0 },
    Signal { name: "sdio8", width: Width::W8, channels: 8, sample: sdio8, times: 1, rate: 0.0 },
    Signal { name: "emmc16", width: Width::W16, channels: 16, sample: emmc16, times: 1, rate: 0.0 },
    Signal { name: "mix16", width: Width::W16, channels: 16, sample: mix16, times: 1, rate: 0.0 },
    Signal { name: "bus32", width: Width::W32, channels: 32, sample: bus32, times: 1, rate: 0.0 },
];

/// The encoder of a signal's blocks: a sample at a time into runs, a word at a time into changes.
// one of a kind in each generator
#[allow(clippy::large_enum_variant)]
enum Packer {
    Runs(Encoder),
    Changes(ChangesEncoder),
}

/// Packed pieces of a signal, from its first sample on, as the encoder makes them.
struct Generator {
    signal: Signal,
    encoder: Packer,
    next: u64,
    bytes: Vec<u8>,
}

impl Generator {
    fn new(signal: Signal) -> Self {
        // (a block of changes goes out after 1 ms at the latest, as the design's do; a mode's
        // after 1.3 ms, by its rate)
        let flush = if signal.rate > 0.0 {
            (1.3e-3 * signal.rate) as u64 / u64::from(32 / signal.width.bits())
        } else {
            1 << 17
        };
        let encoder = match (changes(), signal.times) {
            (false, _) => Packer::Runs(Encoder::new(signal.width)),
            (true, 1) => Packer::Changes(ChangesEncoder::new(signal.width, flush)),
            (true, times) => Packer::Changes(ChangesEncoder::folded(times, 1 << 17)),
        };
        Self { signal, encoder, next: 0, bytes: Vec::new() }
    }

    /// Whether a mode's signal has run for `seconds`: a quiet one makes few bytes.
    fn ran(&self, seconds: f64) -> bool {
        self.signal.rate > 0.0 && self.next as f64 >= self.signal.rate * seconds
    }

    /// The next `piece_bytes` bytes (or a little more: whole blocks).
    fn piece(&mut self) -> Vec<u8> {
        let mut out = std::mem::take(&mut self.bytes);
        out.clear();
        out.reserve(piece_bytes() + BLOCK_BYTES);
        let (sample, bits) = (self.signal.sample, self.signal.width.bits());
        while out.len() < piece_bytes() {
            let i = self.next;
            let mut put = |b: &PackedBlock| out.extend_from_slice(&block_to_bytes(b));
            match &mut self.encoder {
                Packer::Runs(encoder) => {
                    encoder.push(sample(i), &mut put);
                    self.next += 1;
                }
                Packer::Changes(encoder) => {
                    let samples = 32 / bits;
                    let word = (0..samples).fold(0, |word, at| {
                        word | (sample(i + u64::from(at)) & self.signal.width.mask()) << (bits * at)
                    });
                    encoder.push(word, i / u64::from(samples), &mut put);
                    self.next += u64::from(samples);
                }
            }
        }
        out
    }
}

/// A signal's own blocks, to be played over and over as one endless stream.
struct Template {
    blocks: Vec<u8>,
    /// The index of each block's first sample, and the samples in the whole template.
    firsts: Vec<u64>,
    samples: u64,
}

impl Template {
    fn new(signal: Signal) -> Self {
        let mut generator = Generator::new(signal);
        let mut blocks = Vec::new();
        while blocks.len() < 24 << 20 && !generator.ran(0.2) {
            blocks.extend_from_slice(&generator.piece());
        }
        let mut decoder = Decoder::new(signal.width).reading_changes(changes());
        let mut firsts = Vec::new();
        let mut samples = 0;
        for bytes in blocks.as_chunks::<BLOCK_BYTES>().0 {
            let block = block_from_bytes(bytes);
            let taken = decoder.take(&block, &mut |_| {}).unwrap();
            firsts.push(taken.first);
            samples = taken.first + taken.samples;
        }
        Self { blocks, firsts, samples }
    }

    /// Piece `n` of the endless stream: `piece_bytes() / BLOCK_BYTES` blocks, numbered on from the
    /// piece before.
    fn piece(&self, n: u64) -> Vec<u8> {
        let per_piece = (piece_bytes() / BLOCK_BYTES) as u64;
        let mut out = Vec::with_capacity(piece_bytes());
        for number in n * per_piece..(n + 1) * per_piece {
            let at = (number % self.firsts.len() as u64) as usize;
            let cycle = number / self.firsts.len() as u64;
            let mut block =
                block_from_bytes(self.blocks[at * BLOCK_BYTES..(at + 1) * BLOCK_BYTES].try_into().unwrap());
            let first = self.firsts[at] + cycle * self.samples;
            block[1] = number as u32;
            block[2] = first as u32;
            block[3] = (first >> 32) as u32;
            block[255] = crc32(&block[..255]);
            out.extend_from_slice(&block_to_bytes(&block));
        }
        out
    }
}

fn pieces(signal: Signal, megabytes: usize) -> (Vec<Vec<u8>>, u64) {
    let mut generator = Generator::new(signal);
    let mut all = Vec::new();
    let mut total = 0;
    while total < megabytes << 20 && !generator.ran(0.5) {
        let piece = generator.piece();
        total += piece.len();
        all.push(piece);
    }
    // in sample times: a folded sample is 2 or 4 of them
    (all, generator.next * u64::from(signal.times))
}

fn channel_infos(n: u32) -> Vec<ChannelInfo> {
    (0..n)
        .map(|index| ChannelInfo {
            index,
            name: format!("CH{index}"),
            colour: None,
            enabled: true,
            threshold_volts: None,
        })
        .collect()
}

fn new_feeder(signal: Signal) -> Feeder {
    let lines: Vec<u32> = (0..signal.channels).collect();
    Feeder::new(lines, channel_infos(signal.channels), 100e6, u64::MAX >> 12).folded(signal.times)
}

fn new_sequencer(signal: Signal) -> Sequencer {
    Sequencer::with_start(signal.width, StartRule::FromZero).reading_changes(changes())
}

fn new_intake(signal: Signal) -> Intake {
    Intake::new(signal.width, StartRule::FromZero, new_feeder(signal)).reading_changes(changes())
}

/// Counts what it is given, copies nothing.
#[derive(Default)]
struct Counting {
    edges: u64,
    blocks: u64,
}

impl BlockSink for Counting {
    fn begin(&mut self, _: &[ChannelInfo], _: &[Level], _: f64) -> Result<(), DeviceError> {
        Ok(())
    }
    fn block(&mut self, b: Block<'_>) -> Result<(), DeviceError> {
        self.blocks += 1;
        if let Block::Transitions { edges, .. } = b {
            self.edges += edges.len() as u64;
        }
        Ok(())
    }
    fn note(&mut self, _: Note) {}
}

/// Applies every block to a store on the spot and keeps the time that took.
struct Applying {
    target: StoreTarget,
    store: Option<CaptureStore>,
    inside: Duration,
    edges: u64,
}

impl BlockSink for Applying {
    fn begin(&mut self, _: &[ChannelInfo], initial: &[Level], _: f64) -> Result<(), DeviceError> {
        self.store = Some(self.target.create(initial).map_err(|e| DeviceError::new(e.to_string()))?);
        Ok(())
    }
    fn block(&mut self, b: Block<'_>) -> Result<(), DeviceError> {
        let t = Instant::now();
        let store = self.store.as_mut().unwrap();
        match b {
            Block::Transitions { slot, edges } => {
                self.edges += edges.len() as u64;
                store.push_edges(slot, edges)
            }
            Block::Advance { end } => store.advance_to(end),
            _ => Ok(()),
        }
        .map_err(|e| DeviceError::new(e.to_string()))?;
        self.inside += t.elapsed();
        Ok(())
    }
    fn note(&mut self, _: Note) {}
}

/// A speed as a multiple of the mode's rate, or nothing for a signal without one.
fn times_real(samples_a_second: f64, rate: f64) -> String {
    if rate > 0.0 { format!("{:.2} x; ", samples_a_second / rate) } else { String::new() }
}

struct Row {
    rate: f64,
    what: String,
    seconds: f64,
    samples: u64,
    bytes: u64,
    extra: String,
}

fn print(r: &Row) {
    println!(
        "| {} | {:.1} MS/s | {:.0} MB/s | {} |",
        r.what,
        r.samples as f64 / r.seconds / 1e6,
        r.bytes as f64 / r.seconds / 1e6,
        times_real(r.samples as f64 / r.seconds, r.rate) + &r.extra
    );
}

fn best<T>(n: usize, mut f: impl FnMut() -> (f64, T)) -> (f64, T) {
    let mut best: Option<(f64, T)> = None;
    for _ in 0..n {
        let r = f();
        if best.as_ref().is_none_or(|b| r.0 < b.0) {
            best = Some(r);
        }
    }
    best.unwrap()
}

/// How fast the generator alone makes the stream: the engine stage's producer thread cannot
/// give more than this, so it is the ceiling of what stage 5 can show.
fn stage_generate(signal: Signal) {
    let mut generator = Generator::new(signal);
    let t = Instant::now();
    let mut bytes = 0u64;
    while t.elapsed() < Duration::from_secs(1) {
        let piece = generator.piece();
        bytes += piece.len() as u64;
        generator.bytes = piece;
    }
    let seconds = t.elapsed().as_secs_f64();
    print(&Row {
        rate: signal.rate,
        what: format!("{} generator alone", signal.name),
        seconds,
        samples: generator.next * u64::from(signal.times),
        bytes,
        extra: "the producer thread of stage 5".into(),
    });
}

fn stage_reader(signal: Signal, data: &[Vec<u8>], samples: u64) {
    let bytes: u64 = data.iter().map(|p| p.len() as u64).sum();
    let (seconds, runs) = best(3, || {
        let mut reader = Reader::new(signal.width).reading_changes(changes());
        let mut runs = 0u64;
        let t = Instant::now();
        for p in data {
            reader.push(p, &mut |_| runs += 1).unwrap();
        }
        (t.elapsed().as_secs_f64(), runs)
    });
    print(&Row {
        rate: signal.rate,
        what: format!("{} reader and decoder", signal.name),
        seconds,
        samples,
        bytes,
        extra: format!("{runs} items"),
    });
}

fn stage_feeder(signal: Signal, data: &[Vec<u8>], samples: u64) {
    let bytes: u64 = data.iter().map(|p| p.len() as u64).sum();
    let (seconds, (edges, blocks)) = best(3, || {
        let mut intake = new_intake(signal);
        let mut sink = Counting::default();
        let t = Instant::now();
        for p in data {
            intake.push(p, &mut sink).unwrap();
        }
        (t.elapsed().as_secs_f64(), (sink.edges, sink.blocks))
    });
    print(&Row {
        rate: signal.rate,
        what: format!("{} reader, decoder and feeder", signal.name),
        seconds,
        samples,
        bytes,
        extra: format!("{:.1} M edges, {blocks} blocks of edges", edges as f64 / 1e6),
    });
}

/// The driver's stages (framing, decoding and feeding on threads of their own) into a sink that
/// counts: what the host's intake gives before the engine's store.
fn stage_stages(signal: Signal, data: &[Vec<u8>], samples: u64) {
    let bytes: u64 = data.iter().map(|p| p.len() as u64).sum();
    let (seconds, edges) = best(3, || {
        let mut sink = Counting::default();
        let t = Instant::now();
        let ((), outcome) = stages::run_with(new_sequencer(signal), new_feeder(signal), &mut sink, |feed| {
            for p in data {
                assert!(feed.push(p));
            }
        });
        assert!(outcome.error.is_none());
        (t.elapsed().as_secs_f64(), sink.edges)
    });
    print(&Row {
        rate: signal.rate,
        what: format!("{} stages on threads, into a counting sink", signal.name),
        seconds,
        samples,
        bytes,
        extra: format!("{:.1} M edges", edges as f64 / 1e6),
    });
}

fn stage_relay(signal: Signal, data: &[Vec<u8>], samples: u64) {
    let bytes: u64 = data.iter().map(|p| p.len() as u64).sum();
    let (seconds, deliveries) = best(3, || {
        let mut intake = new_intake(signal);
        let (mut sink, rx) = relay();
        let drain = std::thread::spawn(move || {
            let mut n = 0u64;
            loop {
                match rx.recv_timeout(Duration::from_millis(50)) {
                    Ok(_) => n += 1,
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                    Err(_) => break n,
                }
            }
        });
        let t = Instant::now();
        for p in data {
            intake.push(p, &mut sink).unwrap();
        }
        drop(sink);
        let n = drain.join().unwrap();
        (t.elapsed().as_secs_f64(), n)
    });
    print(&Row {
        rate: signal.rate,
        what: format!("{} feeder into the relay queue", signal.name),
        seconds,
        samples,
        bytes,
        extra: format!("{deliveries} deliveries"),
    });
}

fn stage_store(signal: Signal, data: &[Vec<u8>], samples: u64, dir: &std::path::Path, on_disk: bool) {
    let bytes: u64 = data.iter().map(|p| p.len() as u64).sum();
    let (seconds, (inside, edges)) = best(3, || {
        let target = if on_disk {
            let file = logica_formats::fs::StdFile::create(&dir.join("store-bench.lacap")).unwrap();
            StoreTarget { backing: Arc::new(file), cache_budget: logica_core::store::DEFAULT_CACHE_BUDGET }
        } else {
            StoreTarget::memory()
        };
        let mut intake = new_intake(signal);
        let mut sink = Applying { target, store: None, inside: Duration::ZERO, edges: 0 };
        let t = Instant::now();
        for p in data {
            intake.push(p, &mut sink).unwrap();
        }
        (t.elapsed().as_secs_f64(), (sink.inside.as_secs_f64(), sink.edges))
    });
    print(&Row {
        rate: signal.rate,
        what: format!("{} feeder and store ({})", signal.name, if on_disk { "disk" } else { "memory" }),
        seconds,
        samples,
        bytes,
        extra: format!(
            "store append {:.0} ms of {:.0} ms ({:.1} M edges/s inside it)",
            inside * 1e3,
            seconds * 1e3,
            edges as f64 / inside / 1e6
        ),
    });
    let _ = std::fs::remove_file(dir.join("store-bench.lacap"));
}

/// Each stage of the path by itself, on one thread, each given what the stage before it made:
/// framing, decoding, feeding, and the store taking what the engine's intake would.
fn stage_parts(signal: Signal, data: &[Vec<u8>], samples: u64, dir: &std::path::Path) {
    let bytes: u64 = data.iter().map(|p| p.len() as u64).sum();
    let row = |what: &str, seconds: f64, extra: String| {
        print(&Row {
            rate: signal.rate,
            what: format!("{} {what}", signal.name),
            seconds,
            samples,
            bytes,
            extra,
        });
    };
    let (seconds, frames) = best(3, || {
        let mut framer = Framer::with_checksum(crc32fast::hash);
        let mut frames = Vec::with_capacity(bytes as usize / BLOCK_BYTES);
        let t = Instant::now();
        for p in data {
            framer.push(p, &mut |frame| frames.push(frame));
        }
        (t.elapsed().as_secs_f64(), frames)
    });
    row("framing alone", seconds, String::new());

    let (seconds, (blocks, runs, words)) = best(3, || {
        let mut sequencer = new_sequencer(signal);
        let (mut blocks, mut runs, mut words) = (Vec::new(), Vec::new(), Vec::new());
        let mut taken_runs = 0;
        let t = Instant::now();
        for frame in &frames {
            let (before, mut block) = (words.len(), None);
            sequencer
                .frame_words(frame, &mut words, &mut |item| match item {
                    Item::Run(run) => runs.push((run.value, (run.count - 1) as u32)),
                    Item::Block(taken) => block = Some(taken),
                    _ => {}
                })
                .unwrap();
            if let Some(taken) = block {
                let held = if words.len() > before {
                    (true, words.len() - before)
                } else {
                    let n = runs.len() - taken_runs;
                    taken_runs = runs.len();
                    (false, n)
                };
                blocks.push((taken, held));
            }
        }
        (t.elapsed().as_secs_f64(), (blocks, runs, words))
    });
    row(
        "decoding alone",
        seconds,
        format!("{:.1} M runs, {:.1} M words", runs.len() as f64 / 1e6, words.len() as f64 / 1e6),
    );

    let feed = |sink: &mut dyn BlockSink| {
        let mut feeder = new_feeder(signal);
        let (mut runs, mut words) = (&runs[..], &words[..]);
        for (taken, (plain, count)) in &blocks {
            if *plain {
                let of_block;
                (of_block, words) = words.split_at(*count);
                feeder.words(signal.width, taken, of_block, sink).unwrap();
            } else {
                let of_block;
                (of_block, runs) = runs.split_at(*count);
                feeder.block(taken.first, of_block, sink).unwrap();
            }
        }
        feeder.send(sink).unwrap();
    };
    let (seconds, ()) = best(3, || {
        let mut sink = Counting::default();
        let t = Instant::now();
        feed(&mut sink);
        (t.elapsed().as_secs_f64(), ())
    });
    row("feeding alone", seconds, String::new());

    // what the engine's intake is given, kept to be applied
    let deliveries = || {
        let (mut sink, rx) = relay_with(usize::MAX);
        feed(&mut sink);
        drop(sink);
        std::iter::from_fn(|| rx.try_recv().ok()).collect::<Vec<_>>()
    };
    // in memory; on disk, as the app's working file is; and on disk keeping the newest part
    for (what, on_disk, ring) in [
        ("store alone (memory)", false, false),
        ("store alone (disk)", true, false),
        ("store alone (disk, ring)", true, true),
    ] {
        let path = dir.join("store-bench.lacap");
        let (seconds, ()) = best(3, || {
            let target = if on_disk {
                let file = logica_formats::fs::StdFile::create(&path).unwrap();
                StoreTarget {
                    backing: Arc::new(file),
                    cache_budget: logica_core::store::DEFAULT_CACHE_BUDGET,
                }
            } else {
                StoreTarget::memory()
            };
            let deliveries = deliveries();
            let mut store = target.create(&vec![Level::Low; signal.channels as usize]).unwrap();
            let t = Instant::now();
            for delivery in deliveries {
                delivery.apply(&mut store).unwrap();
                if ring {
                    // the newest tenth of the signal is kept
                    store.drop_before(store.sample_count().saturating_sub(samples / 10));
                }
            }
            (t.elapsed().as_secs_f64(), ())
        });
        row(what, seconds, String::new());
        let _ = std::fs::remove_file(&path);
    }
}

/// A device that plays a generated stream through the driver's intake, as fast as the engine
/// takes it, until stopped.
struct Replay {
    info: DeviceInfo,
    caps: Capabilities,
    signal: Signal,
    bytes: Arc<AtomicU64>,
}

impl Device for Replay {
    fn gone(&mut self) -> bool {
        false
    }

    fn info(&self) -> &DeviceInfo {
        &self.info
    }
    fn capabilities(&self) -> &Capabilities {
        &self.caps
    }
    fn configure(&mut self, _: &CaptureConfig) -> Result<(), DeviceError> {
        Ok(())
    }
    fn run(&mut self, sink: &mut dyn BlockSink, stop: &StopSignal) -> Result<RunOutcome, DeviceError> {
        // producer threads stand for the USB reads: they fill buffers ahead, as the operating
        // system does, and this thread takes them in order, as the driver's read loop does. The
        // stream is a template of the signal's own blocks, repeated with the block numbers, the
        // indices and the checksums made anew, so that the encoder is not the ceiling.
        const PRODUCERS: usize = 3;
        let template = Arc::new(Template::new(self.signal));
        let stopped = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let mut receivers = Vec::new();
        let mut producers = Vec::new();
        for k in 0..PRODUCERS {
            let (tx, rx) = sync_channel::<Vec<u8>>(16);
            receivers.push(rx);
            let (template, stopped) = (template.clone(), stopped.clone());
            producers.push(std::thread::spawn(move || {
                let mut piece = k as u64;
                while !stopped.load(Ordering::Relaxed) {
                    if tx.send(template.piece(piece)).is_err() {
                        break;
                    }
                    piece += PRODUCERS as u64;
                }
            }));
        }
        let bytes = &self.bytes;
        // the driver's stages: this thread stands for the read loop and hands the pieces on
        let (_, outcome) =
            stages::run_with(new_sequencer(self.signal), new_feeder(self.signal), sink, |feed| {
                let mut next = 0usize;
                while !stop.is_stopped() {
                    let Ok(piece) = receivers[next % PRODUCERS].recv_timeout(Duration::from_millis(100))
                    else {
                        continue;
                    };
                    next += 1;
                    bytes.fetch_add(piece.len() as u64, Ordering::Relaxed);
                    if !feed.push(&piece) {
                        break;
                    }
                }
            });
        if let Some(error) = outcome.error {
            return Err(error);
        }
        let samples = outcome.feeder.samples();
        stopped.store(true, Ordering::Relaxed);
        drop(receivers);
        for producer in producers {
            let _ = producer.join();
        }
        Ok(RunOutcome { samples, stopped: true })
    }
    fn close(&mut self) {}
}

struct ReplayDriver {
    signal: Signal,
    bytes: Arc<AtomicU64>,
}

impl ReplayDriver {
    fn info(&self) -> DeviceInfo {
        DeviceInfo {
            id: "replay/0".into(),
            driver: "replay".into(),
            model: "Replay".into(),
            serial: None,
            firmware: None,
            port: None,
            link_speed: None,
            channels: 32,
            updatable: false,
            problem: None,
            waiting: None,
            needs_firmware: false,
        }
    }
}

impl VirtualDriver for ReplayDriver {
    fn id(&self) -> &str {
        "replay"
    }
    fn name(&self) -> &str {
        "Replay"
    }
    fn enumerate(&self) -> Vec<DeviceInfo> {
        vec![self.info()]
    }
    fn open(&self, _: &str) -> Result<Box<dyn Device>, DeviceError> {
        let caps = Capabilities {
            channels: (0..32).collect(),
            channel_names: Vec::new(),
            rates_hz: vec![100e6],
            limits: vec![RateLimit {
                max_channels: 32,
                max_rate_hz: 100e6,
                modes: Vec::new(),
                max_samples: None,
            }],
            max_samples: None,
            modes: vec![CaptureMode::Stream],
            threshold: None,
            outputs: 0,
            trigger_levels: 0,
            own_trigger: logica_device::OwnTrigger::default(),
        };
        Ok(Box::new(Replay { info: self.info(), caps, signal: self.signal, bytes: self.bytes.clone() }))
    }
}

fn stage_engine(signal: Signal, seconds: u64, dir: &std::path::Path) {
    let bytes = Arc::new(AtomicU64::new(0));
    let work = dir.join("engine-bench");
    let _ = std::fs::remove_dir_all(&work);
    let mut e = Engine::new(EngineConfig { data_dir: Some(work.clone()), ..EngineConfig::default() });
    e.add_driver(Box::new(ReplayDriver { signal, bytes: bytes.clone() }));
    let events = e.subscribe();
    let agent = Actor::Agent("bench".into());
    let run = |e: &mut Engine, command: &str, input: serde_json::Value| {
        e.execute(&agent, &Invocation { command: command.into(), input })
            .unwrap_or_else(|x| panic!("{command}: {}", x.message))
    };
    run(&mut e, "device.list", json!({}));
    run(&mut e, "device.connect", json!({ "device": "replay/0" }));
    let channels: Vec<u32> = (0..signal.channels).collect();
    run(
        &mut e,
        "device.configure",
        json!({ "device": "replay/0", "config": { "channels": channels, "sampleRateHz": 100e6, "samples": 1u64 << 50, "mode": "stream" } }),
    );
    // a ring capture that keeps this many megabytes
    let keep: Option<u64> = std::env::var("LOGICA_BENCH_KEEP_MB").ok().and_then(|v| v.parse().ok());
    let mut input = json!({ "device": "replay/0", "wait": false });
    if let Some(megabytes) = keep {
        input["keep"] = json!({ "megabytes": megabytes });
    }
    let started = run(&mut e, "capture.start", input);
    let id = started["id"].as_str().unwrap().to_string();
    let t = Instant::now();
    let mut polls = 0u64;
    let mut longest = Duration::ZERO;
    let mut samples_at_1s = 0;
    let mut progress = 0u64;
    // the pump of the MCP host: poll, sleep 2 ms (`LOGICA_BENCH_PUMP_MS` for a host whose sleeps
    // run long, as a background process's do on a busy computer)
    let pump: u64 = std::env::var("LOGICA_BENCH_PUMP_MS").ok().and_then(|v| v.parse().ok()).unwrap_or(2);
    while t.elapsed() < Duration::from_secs(seconds) {
        std::thread::sleep(Duration::from_millis(pump));
        let p = Instant::now();
        e.poll();
        longest = longest.max(p.elapsed());
        polls += 1;
        progress += events.try_iter().count() as u64;
        if samples_at_1s == 0 && t.elapsed() > Duration::from_secs(1) {
            samples_at_1s = sample_count(&mut e, &id);
        }
    }
    let ran = t.elapsed().as_secs_f64();
    let packed = bytes.load(Ordering::Relaxed);
    let q = Instant::now();
    let taken = sample_count(&mut e, &id);
    let session_get = q.elapsed();
    run(&mut e, "capture.stop", json!({ "device": "replay/0" }));
    println!(
        "| {}{} whole engine, {} s, pump every {} ms | {:.1} MS/s | {:.0} MB/s | {}{} polls, longest {:.0} ms, {} events, session.get {:.1} ms; {:.0} MS/s after the first second |",
        signal.name,
        if keep.is_some() { " ring" } else { "" },
        seconds,
        pump,
        taken as f64 / ran / 1e6,
        packed as f64 / ran / 1e6,
        times_real((taken - samples_at_1s) as f64 / (ran - 1.0), signal.rate),
        polls,
        longest.as_secs_f64() * 1e3,
        progress,
        session_get.as_secs_f64() * 1e3,
        (taken - samples_at_1s) as f64 / (ran - 1.0) / 1e6
    );
    drop(e);
    let _ = std::fs::remove_dir_all(&work);
}

fn sample_count(e: &mut Engine, id: &str) -> u64 {
    let s = e.execute(&Actor::User, &Invocation { command: "session.get".into(), input: json!({}) }).unwrap();
    s["captures"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"] == id)
        .map_or(0, |c| c["sampleCount"].as_u64().unwrap_or(0))
}

fn main() {
    let env = |k: &str, d: &str| std::env::var(k).unwrap_or_else(|_| d.to_string());
    let megabytes: usize = env("LOGICA_BENCH_MB", "64").parse().unwrap();
    let seconds: u64 = env("LOGICA_BENCH_SECONDS", "5").parse().unwrap();
    let signals = env(
        "LOGICA_BENCH_SIGNALS",
        "pattern4,pattern8,pattern16,pattern32,sparse,worst,plain4,plain8,plain16,plain32,fold2,fold1,foldrun2,foldrun1",
    );
    let stages = env("LOGICA_BENCH_STAGES", "reader,feeder,stages,relay,store,engine");
    let dir = std::path::PathBuf::from(env("LOGICA_BENCH_DIR", &std::env::temp_dir().to_string_lossy()));
    let has = |list: &str, name: &str| list.split(',').any(|s| s == name);
    println!("| Stage | Samples | Packed | Note |\n|---|---|---|---|");
    // `modes` stands for every mode signal, and a part of a name with a `*` for those it is in
    let wanted = |name: &str| {
        signals
            .split(',')
            .any(|s| s == name || s.strip_suffix('*').is_some_and(|start| name.starts_with(start)))
    };
    for signal in SIGNALS.iter().chain(&MODES).filter(|s| wanted(s.name)) {
        if ["reader", "feeder", "stages", "relay", "store", "parts"].iter().any(|s| has(&stages, s)) {
            let (data, samples) = pieces(*signal, megabytes);
            if has(&stages, "parts") {
                stage_parts(*signal, &data, samples, &dir);
            }
            if has(&stages, "reader") {
                stage_reader(*signal, &data, samples);
            }
            if has(&stages, "feeder") {
                stage_feeder(*signal, &data, samples);
            }
            if has(&stages, "stages") {
                stage_stages(*signal, &data, samples);
            }
            if has(&stages, "relay") {
                stage_relay(*signal, &data, samples);
            }
            if has(&stages, "store") {
                stage_store(*signal, &data, samples, &dir, false);
                stage_store(*signal, &data, samples, &dir, true);
            }
        }
        if has(&stages, "generate") {
            stage_generate(*signal);
        }
        if has(&stages, "engine") {
            stage_engine(*signal, seconds, &dir);
        }
    }
}
