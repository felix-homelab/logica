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
//! `LOGICA_BENCH_MB` (default 64) sets the packed bytes of stages 1 to 4; `LOGICA_BENCH_SECONDS`
//! (default 5) the length of stage 5 (60 for the sustained run); `LOGICA_BENCH_SIGNALS` a
//! comma-separated subset of `pattern4,pattern8,pattern16,pattern32,sparse,worst,plain4,plain8,plain16,plain32,fold2,fold1,foldrun2,foldrun1`; `LOGICA_BENCH_DIR` where
//! the working files go (the temporary folder); `LOGICA_BENCH_PIECE` the bytes of one piece (358,400; the
//! relay's reads on macOS are 4,096), in whole blocks; `LOGICA_BENCH_STAGES` a subset of
//! `generate,reader,feeder,stages,relay,store,engine`.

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
use logica_engine::live::relay;
use logica_engine::{Actor, Engine, EngineConfig, Invocation};
use logica_fnirsi_dla::capture::{Feeder, Intake, stages};
use logica_fnirsi_dla_protocol::packed::{
    BLOCK_BYTES, Decoder, Encoder, Reader, StartRule, Width, block_from_bytes, block_to_bytes, crc32,
    stream_pattern,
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

#[derive(Clone, Copy)]
struct Signal {
    name: &'static str,
    width: Width,
    channels: u32,
    sample: fn(u64) -> u32,
    /// Sample times in a sample of the stream: 2 or 4 for the fast design's folded 2 and 1
    /// channels (`fpga::fast_fold`), where `channels` is the channels and the stream is W4.
    times: u32,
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

const SIGNALS: [Signal; 14] = [
    Signal { name: "pattern4", width: Width::W4, channels: 4, sample: pattern, times: 1 },
    Signal { name: "pattern32", width: Width::W32, channels: 32, sample: pattern, times: 1 },
    Signal { name: "pattern16", width: Width::W16, channels: 16, sample: pattern, times: 1 },
    Signal { name: "pattern8", width: Width::W8, channels: 8, sample: pattern, times: 1 },
    Signal { name: "sparse", width: Width::W32, channels: 32, sample: sparse, times: 1 },
    Signal { name: "worst", width: Width::W32, channels: 32, sample: worst, times: 1 },
    // every block a plain one (the runs never fit), as a busy signal at that width gives
    Signal { name: "plain4", width: Width::W4, channels: 4, sample: third, times: 1 },
    Signal { name: "plain8", width: Width::W8, channels: 8, sample: third, times: 1 },
    Signal { name: "plain16", width: Width::W16, channels: 16, sample: third, times: 1 },
    Signal { name: "plain32", width: Width::W32, channels: 32, sample: third, times: 1 },
    // 1 and 2 channels at 1 GS/s in folded 4-lane blocks: busy (plain blocks), and the pattern
    // (runs)
    Signal { name: "fold2", width: Width::W4, channels: 2, sample: third, times: 2 },
    Signal { name: "fold1", width: Width::W4, channels: 1, sample: third, times: 4 },
    Signal { name: "foldrun2", width: Width::W4, channels: 2, sample: pattern, times: 2 },
    Signal { name: "foldrun1", width: Width::W4, channels: 1, sample: pattern, times: 4 },
];

/// Packed pieces of a signal, from its first sample on, as the encoder makes them.
struct Generator {
    signal: Signal,
    encoder: Encoder,
    next: u64,
    bytes: Vec<u8>,
}

impl Generator {
    fn new(signal: Signal) -> Self {
        Self { signal, encoder: Encoder::new(signal.width), next: 0, bytes: Vec::new() }
    }

    /// The next `piece_bytes` bytes (or a little more: whole blocks).
    fn piece(&mut self) -> Vec<u8> {
        let mut out = std::mem::take(&mut self.bytes);
        out.clear();
        out.reserve(piece_bytes() + BLOCK_BYTES);
        while out.len() < piece_bytes() {
            let i = self.next;
            self.next += 1;
            self.encoder.push((self.signal.sample)(i), &mut |b| out.extend_from_slice(&block_to_bytes(b)));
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
        while blocks.len() < 24 << 20 {
            blocks.extend_from_slice(&generator.piece());
        }
        let mut decoder = Decoder::new(signal.width);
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
    while total < megabytes << 20 {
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

fn new_intake(signal: Signal) -> Intake {
    Intake::new(signal.width, StartRule::FromZero, new_feeder(signal))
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

struct Row {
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
        r.extra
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
        let mut reader = Reader::new(signal.width);
        let mut runs = 0u64;
        let t = Instant::now();
        for p in data {
            reader.push(p, &mut |_| runs += 1).unwrap();
        }
        (t.elapsed().as_secs_f64(), runs)
    });
    print(&Row {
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
        let ((), outcome) =
            stages::run(signal.width, StartRule::FromZero, new_feeder(signal), &mut sink, |feed| {
                for p in data {
                    assert!(feed.push(p));
                }
            });
        assert!(outcome.error.is_none());
        (t.elapsed().as_secs_f64(), sink.edges)
    });
    print(&Row {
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

/// A device that plays a generated stream through the driver's intake, as fast as the engine
/// takes it, until stopped.
struct Replay {
    info: DeviceInfo,
    caps: Capabilities,
    signal: Signal,
    bytes: Arc<AtomicU64>,
}

impl Device for Replay {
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
            stages::run(self.signal.width, StartRule::FromZero, new_feeder(self.signal), sink, |feed| {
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
    let started = run(&mut e, "capture.start", json!({ "device": "replay/0", "wait": false }));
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
        "| {} whole engine, {} s, pump every {} ms | {:.1} MS/s | {:.0} MB/s | {} polls, longest {:.0} ms, {} events, session.get {:.1} ms; {:.0} MS/s after the first second |",
        signal.name,
        seconds,
        pump,
        taken as f64 / ran / 1e6,
        packed as f64 / ran / 1e6,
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
    for signal in SIGNALS.iter().filter(|s| has(&signals, s.name)) {
        if ["reader", "feeder", "stages", "relay", "store"].iter().any(|s| has(&stages, s)) {
            let (data, samples) = pieces(*signal, megabytes);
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
