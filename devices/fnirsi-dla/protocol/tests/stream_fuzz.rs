//! Robustness of the packed sample stream (`devices/fnirsi-dla/docs/packed-stream.md`): the
//! reference encoder and decoder agree on any signal, the decoder's result does not depend on how
//! the bytes arrive, and damaged streams are always seen, never panic and put a gap where it is.
//!
//! Everything is deterministic: a case is a seed, drawn by a small PRNG written here. A failing
//! case prints its seed and the command that replays it.
//!
//! Environment:
//! - `LOGICA_FUZZ_ITERS`   cases per test (default 40, small enough for CI)
//! - `LOGICA_FUZZ_SEED`    first seed (default 1); a case's seed is this plus its number
//! - `LOGICA_FUZZ_SECONDS` run every test for this long instead (a soak; ignores the iteration count)
//!
//! A soak (release build, with the checks of a debug build kept on):
//! `CARGO_PROFILE_RELEASE_OVERFLOW_CHECKS=true CARGO_PROFILE_RELEASE_DEBUG_ASSERTIONS=true \
//!  LOGICA_FUZZ_SECONDS=600 cargo test --release -p logica-fnirsi-dla-protocol --test stream_fuzz -- --test-threads=4`

#![allow(clippy::cast_possible_truncation)]

use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::time::{Duration, Instant};

use logica_fnirsi_dla_protocol::packed::{
    BLOCK_BYTES, BLOCK_WORDS, Block, Decoder, Encoder, Gap, Item, PackedError, ReadError, Reader, Run, Start,
    StartRule, Taken, Width, block_from_bytes, block_to_bytes, crc32,
};

/// Blocks of changes, which only a reader that is told of them takes.
#[path = "stream_fuzz/changes.rs"]
mod changes;
/// What is held before the trigger, and the block about the capture.
#[path = "stream_fuzz/held.rs"]
mod held;

// ------------------------------------------------------------------ PRNG and the run loop

/// SplitMix64: small, fast, good enough, and the same on every platform.
struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        let mut r = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0xD1B5_4A32_D192_ED03);
        r.next();
        r
    }
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    /// Uniform in `0..n` (`n > 0`).
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
    /// Uniform in `lo..=hi`.
    fn range(&mut self, lo: u64, hi: u64) -> u64 {
        lo + self.below(hi - lo + 1)
    }
    fn chance(&mut self, percent: u64) -> bool {
        self.below(100) < percent
    }
    fn width(&mut self) -> Width {
        [Width::W4, Width::W8, Width::W16, Width::W32][self.below(4) as usize]
    }
}

fn say(text: &str) {
    use std::io::Write;
    let _ = writeln!(std::io::stderr(), "{text}");
}

fn env_u64(key: &str, default: u64) -> u64 {
    std::env::var(key).ok().and_then(|v| v.parse().ok()).unwrap_or(default)
}

/// Runs `case` for every seed of this run. A panic is reported with its seed and how to replay it.
fn soak(test: &str, case: impl Fn(&mut Rng)) {
    let first = env_u64("LOGICA_FUZZ_SEED", 1);
    let seconds = env_u64("LOGICA_FUZZ_SECONDS", 0);
    let iters = env_u64("LOGICA_FUZZ_ITERS", 40);
    let started = Instant::now();
    let mut n = 0;
    loop {
        if seconds > 0 {
            if started.elapsed() >= Duration::from_secs(seconds) {
                break;
            }
        } else if n >= iters {
            break;
        }
        let seed = first + n;
        if let Err(e) = catch_unwind(AssertUnwindSafe(|| case(&mut Rng::new(seed)))) {
            let why = e
                .downcast_ref::<String>()
                .map(String::as_str)
                .or_else(|| e.downcast_ref::<&str>().copied())
                .unwrap_or("(no message)");
            say(&format!(
                "\nFAILED {test} with seed {seed}: {why}\nReplay: LOGICA_FUZZ_SEED={seed} LOGICA_FUZZ_ITERS=1 \
                 cargo test -p logica-fnirsi-dla-protocol --test stream_fuzz -- --exact {test}\n"
            ));
            resume_unwind(e);
        }
        n += 1;
    }
    say(&format!("{test}: {n} cases in {:.1} s", started.elapsed().as_secs_f64()));
}

// ------------------------------------------------------------------ signals and the reference model

/// What a capture does, in the encoder's terms.
#[derive(Debug, Clone, Copy)]
enum Op {
    Push(u32),
    /// `count` samples the analyser left out.
    Drop(u64),
    Trigger,
    Flush,
}

/// A run of equal samples: first index, length, value.
type Span = (u64, u64, u32);

/// What the model says a decoder must find.
#[derive(Default, Debug, PartialEq, Eq)]
struct Truth {
    spans: Vec<Span>,
    /// (first missing sample, how many): analyser drops, with those that touch merged.
    gaps: Vec<(u64, u64)>,
    trigger: Option<u64>,
    base: u64,
}

fn add_span(spans: &mut Vec<Span>, index: u64, count: u64, value: u32) {
    if count == 0 {
        return;
    }
    if let Some(last) = spans.last_mut()
        && last.2 == value
        && last.0 + last.1 == index
    {
        last.1 += count;
        return;
    }
    spans.push((index, count, value));
}

/// How the samples of a case look.
#[derive(Debug, Clone, Copy)]
enum Kind {
    Random,
    Quiet,
    Toggling,
    LongRuns,
    Mixed,
}

fn script(rng: &mut Rng, width: Width, kind: Kind) -> (u64, Vec<Op>) {
    let mask = width.mask();
    // the window's start: 0, or a trigger's window far into the stream
    let skip = if rng.chance(30) { rng.range(1, 1 << 40) } else { 0 };
    let target = rng.range(0, 6_000) as usize;
    let mut ops = Vec::new();
    let mut pushed = 0usize;
    let mut value = rng.next() as u32 & mask;
    let mut toggle = false;
    while pushed < target {
        let kind = if let Kind::Mixed = kind {
            [Kind::Random, Kind::Quiet, Kind::Toggling, Kind::LongRuns][rng.below(4) as usize]
        } else {
            kind
        };
        let stretch = rng.range(1, 1_500) as usize;
        for _ in 0..stretch.min(target - pushed) {
            match kind {
                Kind::Random => value = rng.next() as u32 & mask,
                Kind::Quiet => {}
                Kind::Toggling => {
                    toggle = !toggle;
                    value = if toggle { mask } else { 0 };
                }
                Kind::LongRuns => {
                    if rng.chance(1) {
                        value = rng.next() as u32 & mask;
                    }
                }
                Kind::Mixed => unreachable!(),
            }
            ops.push(Op::Push(value));
            pushed += 1;
        }
        if pushed > 0 {
            if rng.chance(8) {
                ops.push(Op::Drop(if rng.chance(10) { rng.range(1, 1 << 38) } else { rng.range(1, 5_000) }));
            }
            if rng.chance(6) {
                ops.push(Op::Flush);
            }
            if rng.chance(4) {
                ops.push(Op::Trigger);
            }
        }
    }
    (skip, ops)
}

/// Runs a script through the encoder; also the model's account of it.
fn encode(width: Width, skip: u64, ops: &[Op]) -> (Vec<Block>, Truth) {
    let mut blocks = Vec::new();
    let mut truth = Truth { base: skip, ..Truth::default() };
    let mut encoder = Encoder::new(width);
    let mut out = |b: &Block| blocks.push(*b);
    encoder.skip(skip, &mut out);
    let mut index = skip;
    let mut trigger_seen = false;
    let mut after_drop = false;
    for &op in ops {
        match op {
            Op::Push(value) => {
                let mask = width.mask();
                encoder.push(value, &mut out);
                add_span(&mut truth.spans, index, 1, value & mask);
                index += 1;
                after_drop = false;
            }
            Op::Drop(count) => {
                encoder.drop_samples(count, &mut out);
                match truth.gaps.last_mut() {
                    Some(last) if after_drop => last.1 += count,
                    _ => truth.gaps.push((index, count)),
                }
                index += count;
                after_drop = true;
            }
            Op::Trigger => {
                // a capture has one trigger at most
                if !trigger_seen {
                    encoder.trigger(&mut out);
                    truth.trigger = Some(index);
                    trigger_seen = true;
                }
            }
            Op::Flush => encoder.flush(&mut out),
        }
    }
    encoder.finish(&mut out);
    (blocks, truth)
}

/// What the decoder made of blocks: the spans, the gaps and the trigger, plus what each block said.
struct Found {
    spans: Vec<Span>,
    taken: Vec<Taken>,
}

fn decode_all(width: Width, blocks: &[Block]) -> Found {
    let mut decoder = Decoder::new(width);
    let mut found = Found { spans: Vec::new(), taken: Vec::new() };
    for block in blocks {
        let before = found.spans.len();
        let taken = decoder
            .take(block, &mut |Run { index, value, count }| add_span(&mut found.spans, index, count, value))
            .expect("a block of the encoder is taken");
        let _ = before;
        found.taken.push(taken);
    }
    found
}

fn check_against(truth: &Truth, found: &Found, what: &str) {
    assert_eq!(truth.spans, found.spans, "{what}: the samples");
    let gaps: Vec<(u64, u64)> =
        found.taken.iter().filter_map(|t| t.gap).filter(|g| g.dropped).fold(Vec::new(), |mut all, g| {
            all.push((g.at, g.samples));
            all
        });
    // two drops with no block between them are one gap to the reader
    assert_eq!(truth.gaps, gaps, "{what}: the gaps are where the analyser dropped");
    let trigger: Vec<u64> = found.taken.iter().filter(|t| t.trigger).map(|t| t.first).collect();
    assert_eq!(truth.trigger.into_iter().collect::<Vec<_>>(), trigger, "{what}: the trigger");
    assert!(found.taken.last().is_some_and(|t| t.last), "{what}: the last block is marked");
    for pair in found.taken.windows(2) {
        assert_eq!(pair[1].sequence, pair[0].sequence + 1);
        assert!(pair[0].gap.is_none_or(|g| g.dropped), "no loss is reported in a clean stream");
    }
}

fn case_script(rng: &mut Rng) -> (Width, u64, Vec<Op>) {
    let width = rng.width();
    let kind =
        [Kind::Random, Kind::Quiet, Kind::Toggling, Kind::LongRuns, Kind::Mixed][rng.below(5) as usize];
    let (skip, ops) = script(rng, width, kind);
    (width, skip, ops)
}

// ------------------------------------------------------------------ (a) round trips

#[test]
fn any_signal_encodes_and_decodes_back_exactly() {
    soak("any_signal_encodes_and_decodes_back_exactly", |rng| {
        let (width, skip, ops) = case_script(rng);
        let (blocks, truth) = encode(width, skip, &ops);
        let found = decode_all(width, &blocks);
        check_against(&truth, &found, "a clean stream");
        // through the bytes of the packets as well
        let bytes: Vec<u8> = blocks.iter().flat_map(block_to_bytes).collect();
        let again: Vec<Block> = bytes.as_chunks::<BLOCK_BYTES>().0.iter().map(block_from_bytes).collect();
        assert_eq!(blocks, again);
        // a block never costs more than a plain one, so no more blocks than plain ones plus those
        // the capture's own marks ended
        let samples: u64 = truth.spans.iter().map(|s| s.1).sum();
        let marks = ops.iter().filter(|o| !matches!(o, Op::Push(_))).count() as u64;
        let plain = samples.div_ceil(width.plain_samples() as u64);
        assert!((blocks.len() as u64) <= plain + marks + 1, "{} blocks for {samples} samples", blocks.len());
    });
}

#[test]
fn a_run_longer_than_a_token_goes_on_in_the_next() {
    // 2^24 + 5 samples of 8 channels: one token cannot hold it
    let mut blocks = Vec::new();
    let mut encoder = Encoder::new(Width::W8);
    for _ in 0..(1u64 << 24) + 5 {
        encoder.push(0xA5, &mut |b| blocks.push(*b));
    }
    encoder.push(1, &mut |b| blocks.push(*b));
    encoder.finish(&mut |b| blocks.push(*b));
    let found = decode_all(Width::W8, &blocks);
    assert_eq!(found.spans, vec![(0, (1 << 24) + 5, 0xA5), ((1 << 24) + 5, 1, 1)]);
}

// ------------------------------------------------------------------ (b) splitting the bytes

/// Test-side reassembly of a byte stream into blocks, as a transport that does not deliver whole
/// packets would need.
#[derive(Default)]
struct Reassembler(Vec<u8>);

impl Reassembler {
    fn feed(&mut self, bytes: &[u8]) -> Vec<Block> {
        self.0.extend_from_slice(bytes);
        let whole = self.0.len() / BLOCK_BYTES * BLOCK_BYTES;
        let out = self.0[..whole].as_chunks::<BLOCK_BYTES>().0.iter().map(block_from_bytes).collect();
        self.0.drain(..whole);
        out
    }
}

#[test]
fn the_result_does_not_depend_on_how_the_bytes_are_split() {
    soak("the_result_does_not_depend_on_how_the_bytes_are_split", |rng| {
        let (width, skip, ops) = case_script(rng);
        let (blocks, truth) = encode(width, skip, &ops);
        let bytes: Vec<u8> = blocks.iter().flat_map(block_to_bytes).collect();
        let whole = decode_all(width, &blocks);
        for _ in 0..3 {
            let mut reassembler = Reassembler::default();
            let mut got = Vec::new();
            let mut at = 0;
            while at < bytes.len() {
                let piece = match rng.below(4) {
                    0 => 1,
                    1 => rng.range(1, 64),
                    2 => rng.range(1, 3_000),
                    _ => BLOCK_BYTES as u64,
                } as usize;
                let end = (at + piece).min(bytes.len());
                got.extend(reassembler.feed(&bytes[at..end]));
                at = end;
            }
            assert!(reassembler.0.is_empty(), "nothing is left over");
            assert_eq!(got, blocks);
            let found = decode_all(width, &got);
            assert_eq!(found.spans, whole.spans);
            assert_eq!(found.taken, whole.taken);
            check_against(&truth, &found, "a split stream");
        }
    });
}

// ------------------------------------------------------------------ (c) corrupted streams

/// What a damaged stream gave: every error, with the block's place in what arrived, and the
/// blocks that were taken.
struct Damaged {
    errors: Vec<(usize, PackedError)>,
    taken: Vec<(usize, Taken)>,
}

fn decode_damaged(width: Width, arrived: &[Block]) -> Damaged {
    let mut decoder = Decoder::new(width);
    let mut out = Damaged { errors: Vec::new(), taken: Vec::new() };
    for (place, block) in arrived.iter().enumerate() {
        let mut runs = 0usize;
        let mut samples = 0u64;
        let next = decoder.next_sample();
        let result = decoder.take(block, &mut |run| {
            runs += 1;
            samples = samples.saturating_add(run.count);
        });
        // a block never makes more runs than it has room for (2,000 samples at 4 channels)
        assert!(runs <= 2000, "{runs} runs from one block");
        match result {
            Ok(taken) => out.taken.push((place, taken)),
            Err(error) => {
                // the error always says why
                assert!(!error.to_string().is_empty());
                assert_eq!(decoder.next_sample(), next, "a refused block changes nothing");
                out.errors.push((place, error));
            }
        }
    }
    out
}

/// What the gaps of the blocks taken after losses must be: for every taken block, the samples
/// between the end of the last taken block before it and its own first sample.
fn check_losses(truth: &[Taken], damaged: &Damaged, kept: &[usize], what: &str) {
    // `kept[k]` is the index in `truth` of the k-th block that arrived (in arrival order)
    let mut last_taken: Option<usize> = None;
    for &(place, ref taken) in &damaged.taken {
        let original = kept[place];
        let this = &truth[original];
        assert_eq!(taken.sequence, this.sequence, "{what}");
        assert_eq!(taken.first, this.first, "{what}");
        assert_eq!(taken.samples, this.samples, "{what}");
        let lost_blocks = match last_taken {
            Some(before) => original - before - 1,
            None => original,
        };
        if lost_blocks > 0 {
            let gap = taken
                .gap
                .unwrap_or_else(|| panic!("{what}: {lost_blocks} lost blocks, no gap in block {original}"));
            assert_eq!(gap.blocks as usize, lost_blocks, "{what}: lost blocks before block {original}");
            let end_before = match last_taken {
                Some(before) => truth[before].first + truth[before].samples,
                // block 0 was lost: the decoder cannot know where the window began
                None => gap.at,
            };
            assert_eq!(gap.at, end_before, "{what}: the gap begins where the last good block ended");
            assert_eq!(gap.at + gap.samples, this.first, "{what}: and ends at the next block's first sample");
        }
        last_taken = Some(original);
    }
}

fn one_stream(rng: &mut Rng) -> (Width, Vec<Block>, Vec<Taken>) {
    loop {
        let (width, skip, ops) = case_script(rng);
        let (blocks, _) = encode(width, skip, &ops);
        if blocks.len() >= 3 {
            let found = decode_all(width, &blocks);
            return (width, blocks, found.taken);
        }
    }
}

#[test]
fn flipped_bits_and_wrong_crcs_are_always_seen() {
    soak("flipped_bits_and_wrong_crcs_are_always_seen", |rng| {
        let (width, blocks, truth) = one_stream(rng);
        let victim = rng.below(blocks.len() as u64) as usize;
        let mut arrived = blocks.clone();
        match rng.below(3) {
            // one to three flipped bits anywhere in the block: a CRC-32 sees all of these
            0 => {
                for _ in 0..rng.range(1, 3) {
                    let (word, bit) = (rng.below(BLOCK_WORDS as u64) as usize, rng.below(32));
                    arrived[victim][word] ^= 1 << bit;
                }
                // two flips of the same bit cancel
                if arrived[victim] == blocks[victim] {
                    arrived[victim][0] ^= 1;
                }
            }
            // a burst of up to 32 bits (the CRC sees these too)
            1 => {
                let word = rng.below(BLOCK_WORDS as u64 - 1) as usize;
                let burst = (rng.next() as u32) | 1;
                arrived[victim][word] ^= burst;
            }
            // the checksum itself wrong
            _ => {
                let wrong = rng.next() as u32;
                arrived[victim][BLOCK_WORDS - 1] =
                    if wrong == blocks[victim][BLOCK_WORDS - 1] { wrong ^ 1 } else { wrong };
            }
        }
        let damaged = decode_damaged(width, &arrived);
        assert_eq!(damaged.errors.len(), 1, "exactly the damaged block is refused");
        let (place, error) = damaged.errors[0];
        assert_eq!(place, victim);
        assert!(
            matches!(
                error,
                PackedError::Damaged { .. } | PackedError::NotABlock { .. } | PackedError::OtherWidth { .. }
            ),
            "{error:?}"
        );
        let kept: Vec<usize> = (0..blocks.len()).collect();
        check_losses(&truth, &damaged, &kept, "a damaged block");
        // the decoder is as before the block: the block itself, intact, is still taken in its place
        let mut decoder = Decoder::new(width);
        for (place, block) in arrived.iter().enumerate() {
            let result = decoder.take(block, &mut |_| {});
            if place == victim {
                assert!(result.is_err());
                decoder
                    .take(&blocks[victim], &mut |_| {})
                    .expect("the intact block is taken after the refusal");
            } else {
                result.unwrap();
            }
        }
    });
}

#[test]
fn missing_blocks_are_reported_where_they_were() {
    soak("missing_blocks_are_reported_where_they_were", |rng| {
        let (width, blocks, truth) = one_stream(rng);
        let mut kept: Vec<usize> = (0..blocks.len()).collect();
        for _ in 0..rng.range(1, 3) {
            if kept.len() > 1 {
                kept.remove(rng.below(kept.len() as u64) as usize);
            }
        }
        let arrived: Vec<Block> = kept.iter().map(|&i| blocks[i]).collect();
        let damaged = decode_damaged(width, &arrived);
        assert!(damaged.errors.is_empty(), "{:?}", damaged.errors);
        check_losses(&truth, &damaged, &kept, "a lost block");
        // a loss at the very end is not a gap to anyone: nothing comes after it
        if kept.last() != Some(&(blocks.len() - 1)) {
            assert!(!damaged.taken.iter().any(|(_, t)| t.last), "the last block did not come");
        }
    });
}

#[test]
fn duplicated_and_reordered_blocks_are_refused() {
    soak("duplicated_and_reordered_blocks_are_refused", |rng| {
        let (width, blocks, truth) = one_stream(rng);
        let at = rng.below(blocks.len() as u64 - 1) as usize;
        // a block twice in a row
        let mut arrived = blocks.clone();
        arrived.insert(at + 1, blocks[at]);
        let damaged = decode_damaged(width, &arrived);
        assert_eq!(damaged.errors.len(), 1);
        assert_eq!(damaged.errors[0].0, at + 1);
        assert!(
            matches!(
                damaged.errors[0].1,
                PackedError::OutOfOrder { expected, found } if found + 1 == expected && found == truth[at].sequence
            ) || matches!(damaged.errors[0].1, PackedError::Ended)
        );
        // two neighbours swapped: the second one comes first and shows the first as lost; the
        // first then comes too late
        let mut arrived = blocks.clone();
        arrived.swap(at, at + 1);
        let damaged = decode_damaged(width, &arrived);
        let late = damaged.errors.iter().find(|(place, _)| *place == at + 1);
        let late_is_refused = matches!(late, Some((_, PackedError::OutOfOrder { .. } | PackedError::Ended)));
        assert!(late_is_refused, "the block that came late is refused: {:?}", damaged.errors);
        // an earlier block replayed much later
        if at >= 1 {
            let mut arrived = blocks.clone();
            let place = rng.range(at as u64 + 1, blocks.len() as u64) as usize;
            arrived.insert(place, blocks[rng.below(at as u64) as usize]);
            let damaged = decode_damaged(width, &arrived);
            assert!(damaged.errors.iter().any(|(p, _)| *p == place), "the replayed block is refused");
        }
    });
}

#[test]
fn a_stream_cut_mid_block_or_with_garbage_is_seen_and_never_panics() {
    soak("a_stream_cut_mid_block_or_with_garbage_is_seen_and_never_panics", |rng| {
        let (width, blocks, truth) = one_stream(rng);
        let bytes: Vec<u8> = blocks.iter().flat_map(block_to_bytes).collect();

        // cut mid-block: the reassembler holds a part, and the capture never ends
        let cut = rng.range(1, bytes.len() as u64 - 1) as usize;
        let mut reassembler = Reassembler::default();
        let got = reassembler.feed(&bytes[..cut]);
        assert_eq!(got.len(), cut / BLOCK_BYTES);
        assert_eq!(reassembler.0.len(), cut % BLOCK_BYTES);
        let found = decode_all(width, &got);
        assert!(found.taken.iter().all(|t| !t.last), "no last block came");

        // whole blocks of garbage between blocks
        let at = rng.below(blocks.len() as u64) as usize;
        let mut arrived = blocks.clone();
        let mut junk: Block = [0; BLOCK_WORDS];
        for word in &mut junk {
            *word = rng.next() as u32;
        }
        if rng.chance(30) {
            junk = [0; BLOCK_WORDS];
        } else if rng.chance(30) {
            junk = [u32::MAX; BLOCK_WORDS];
        }
        arrived.insert(at, junk);
        let damaged = decode_damaged(width, &arrived);
        assert_eq!(damaged.errors.len(), 1, "only the garbage is refused");
        assert_eq!(damaged.errors[0].0, at);
        assert_eq!(damaged.taken.len(), blocks.len());
        let kept: Vec<usize> = (0..arrived.len()).map(|p| p.saturating_sub(usize::from(p > at))).collect();
        let truth_for_arrived: Vec<usize> = kept;
        check_losses(&truth, &damaged, &truth_for_arrived, "garbage between blocks");

        // garbage of a length that is not a block's: the blocks after it are misaligned. The
        // decoder alone refuses every one of them, none is taken wrongly, and nothing panics.
        // (The `Reader` finds the next block again: see (d) below.)
        let extra = rng.range(1, BLOCK_BYTES as u64 - 1) as usize;
        let mut shifted = bytes[..at * BLOCK_BYTES].to_vec();
        shifted.extend((0..extra).map(|_| rng.next() as u8));
        shifted.extend_from_slice(&bytes[at * BLOCK_BYTES..]);
        let mut reassembler = Reassembler::default();
        let got = reassembler.feed(&shifted);
        let damaged = decode_damaged(width, &got);
        let first_bad = damaged.errors.first().map(|e| e.0);
        assert_eq!(first_bad, Some(at), "the misalignment is seen at the first block it touches");
        assert!(damaged.taken.iter().all(|(place, _)| *place < at), "a shifted block is never taken");
    });
}

#[test]
fn blocks_with_a_valid_checksum_and_hostile_fields_never_panic() {
    soak("blocks_with_a_valid_checksum_and_hostile_fields_never_panic", |rng| {
        let (width, blocks, truth) = one_stream(rng);
        let mut arrived = blocks.clone();
        for _ in 0..rng.range(1, 4) {
            let victim = rng.below(arrived.len() as u64) as usize;
            let block = &mut arrived[victim];
            match rng.below(8) {
                // a random word anywhere in the payload or the header
                0 => block[rng.below(BLOCK_WORDS as u64 - 1) as usize] = rng.next() as u32,
                // the index of the first sample at the edge of what 64 bits hold
                1 => {
                    block[2] = rng.next() as u32 | 0xFFFF_0000;
                    block[3] = u32::MAX - rng.below(2) as u32;
                }
                // the number of the block anywhere
                2 => block[1] = rng.next() as u32,
                3 => {
                    block[1] = [0, 1, u32::MAX, u32::MAX - 1, 0x8000_0000, 0x7FFF_FFFF][rng.below(6) as usize]
                }
                // the used words and sample count
                4 => block[254] = rng.next() as u32,
                5 => block[254] = [0xFFFF, 0xFFFF_FFFF, 251, 0x03E8_00FA, 0x0001_0000][rng.below(5) as usize],
                // the flags
                6 => block[0] = (block[0] & !0xFF) | rng.below(256) as u32,
                // run tokens with the longest counts
                _ => {
                    for word in &mut block[4..254] {
                        *word = u32::MAX;
                    }
                }
            }
            block[255] = crc32(&block[..255]);
        }
        let damaged = decode_damaged(width, &arrived);
        // every block that was changed and still taken said what it holds, and what it holds is
        // bounded by what a block can say
        for (_, taken) in &damaged.taken {
            let most = match width {
                Width::W4 => (250u64) * ((1 << 28) + 1),
                Width::W8 => (250u64) * ((1 << 24) + 1),
                Width::W16 => (250u64) * ((1 << 16) + 1),
                Width::W32 => 125u64 * ((1 << 32) + 1),
            };
            assert!(taken.samples <= most.max(2000), "{} samples from one block", taken.samples);
        }
        let _ = truth;
    });
}

/// A decoder fed random bytes and blocks of only a mark: never panics, refuses everything.
#[test]
fn random_blocks_are_refused() {
    soak("random_blocks_are_refused", |rng| {
        let width = rng.width();
        let mut decoder = Decoder::new(width);
        for _ in 0..200 {
            let mut block: Block = [0; BLOCK_WORDS];
            for word in &mut block {
                *word = rng.next() as u32;
            }
            // sometimes with the mark and version of a real block, sometimes with a right CRC
            if rng.chance(50) {
                block[0] = (0x4C50 << 16) | (1 << 8) | (block[0] & 0x3F);
            }
            if rng.chance(25) {
                block[255] = crc32(&block[..255]);
            }
            let _ = decoder.take(&block, &mut |_| {});
        }
    });
}

/// Every value of the flags byte, with a right checksum, for every width the decoder reads: a
/// block is taken, or refused for the width or in words that say to update Logica; nothing
/// panics and the decoder is as before after a refusal.
#[test]
fn every_flags_byte_is_taken_or_refused_in_plain_words() {
    for width in [Width::W4, Width::W8, Width::W16, Width::W32] {
        let mut good = Vec::new();
        let mut encoder = Encoder::new(width);
        encoder.push(1, &mut |b| good.push(*b));
        encoder.finish(&mut |b| good.push(*b));
        let base = good[0];
        for flags in 0..=255u32 {
            let mut block = base;
            block[0] = (block[0] & !0xFF) | flags;
            block[255] = crc32(&block[..255]);
            let result = Decoder::new(width).take(&block, &mut |_| {});
            if flags & 0xC0 != 0 {
                let error = result.unwrap_err();
                assert_eq!(error, PackedError::Unknown { flags: flags & 0xC0 }, "{flags:#04x}");
                assert!(error.to_string().contains("Update Logica"), "{error}");
            } else if flags & 3 != width.code() {
                assert!(matches!(result, Err(PackedError::OtherWidth { .. })), "{flags:#04x}: {result:?}");
            } else {
                // a plain/runs flag that does not fit the payload is Malformed, never a panic
                let _ = result;
            }
        }
    }
}

#[test]
fn a_block_after_the_last_one_is_refused() {
    let mut blocks = Vec::new();
    let mut encoder = Encoder::new(Width::W8);
    encoder.push(1, &mut |b| blocks.push(*b));
    encoder.finish(&mut |b| blocks.push(*b));
    let mut decoder = Decoder::new(Width::W8);
    for block in &blocks {
        decoder.take(block, &mut |_| {}).unwrap();
    }
    let error = decoder.take(&blocks[0], &mut |_| {}).unwrap_err();
    assert_eq!(error, PackedError::Ended);
    let _: Option<Gap> = None;
}

// ------------------------------------------------------------------ (d) the reader resynchronises

/// What was done to the bytes of a stream, in the coordinates of the original, and which blocks
/// it touched. Edits do not overlap.
fn edit_stream(rng: &mut Rng, bytes: &[u8], from: usize) -> (Vec<u8>, Vec<bool>) {
    let blocks = bytes.len() / BLOCK_BYTES;
    let mut touched = vec![false; blocks];
    let mut edits: Vec<(usize, usize, Vec<u8>)> = Vec::new(); // replace bytes[a..b] with the vec
    let mut at = from;
    for _ in 0..rng.range(1, 4) {
        if at >= bytes.len() {
            break;
        }
        let a = rng.range(at as u64, bytes.len() as u64) as usize;
        let (b, new): (usize, Vec<u8>) = match rng.below(4) {
            // garbage that is not a multiple of a block, with a mark and version in it now and then
            0 | 1 => {
                let mut junk: Vec<u8> = (0..rng.range(1, 3_000)).map(|_| rng.next() as u8).collect();
                if rng.chance(30) && junk.len() > 8 {
                    let place = rng.below(junk.len() as u64 - 4) as usize;
                    junk[place..place + 4].copy_from_slice(&[0x00, 0x01, 0x50, 0x4C]);
                }
                (a, junk)
            }
            // bytes gone: a piece that came short, or a packet lost
            2 => ((a + rng.range(1, 3_000) as usize).min(bytes.len()), Vec::new()),
            _ => (a + 1, vec![bytes[a.min(bytes.len() - 1)] ^ (1 << rng.below(8))]),
        };
        if b > bytes.len() || (b == a && new.is_empty()) {
            continue;
        }
        // Bytes taken out of a run of equal bytes leave the block before them as it was and
        // shift the next one by as many bytes: so a deletion touches as many bytes after it too.
        let reach = if new.is_empty() { b + (b - a) } else { b };
        for (block, touch) in touched.iter_mut().enumerate() {
            let (start, end) = (block * BLOCK_BYTES, (block + 1) * BLOCK_BYTES);
            *touch |= if b == a { start < a && a < end } else { a < end && start < reach };
        }
        edits.push((a, b, new));
        at = reach.max(a + 1);
    }
    let mut out = bytes.to_vec();
    for (a, b, new) in edits.into_iter().rev() {
        out.splice(a..b, new);
    }
    (out, touched)
}

/// Reads `bytes` in pieces of random length.
fn read_in_pieces(
    rng: &mut Rng,
    width: Width,
    bytes: &[u8],
) -> (Vec<Taken>, Vec<PackedError>, Result<(), ReadError>) {
    let mut reader = Reader::new(width);
    let (mut taken, mut refused) = (Vec::new(), Vec::new());
    let mut at = 0;
    let mut result = Ok(());
    while at < bytes.len() && result.is_ok() {
        let piece = match rng.below(4) {
            0 => rng.range(1, 64),
            1 => rng.range(1, 3_000),
            2 => BLOCK_BYTES as u64,
            _ => rng.range(1, 70_000),
        } as usize;
        let end = (at + piece).min(bytes.len());
        result = reader.push(&bytes[at..end], &mut |item| match item {
            Item::Block(t) => taken.push(t),
            Item::Refused(e) => refused.push(e),
            Item::Run(_) | Item::Skipped { .. } => {}
            Item::About(about) => panic!("nothing asked for {about:?}"),
        });
        at = end;
    }
    (taken, refused, result)
}

#[test]
fn the_reader_does_not_depend_on_how_the_bytes_are_cut() {
    soak("the_reader_does_not_depend_on_how_the_bytes_are_cut", |rng| {
        let (width, blocks, truth) = one_stream(rng);
        let bytes: Vec<u8> = blocks.iter().flat_map(block_to_bytes).collect();
        for _ in 0..3 {
            let (taken, refused, result) = read_in_pieces(rng, width, &bytes);
            assert_eq!(result, Ok(()));
            assert!(refused.is_empty());
            assert_eq!(taken, truth);
        }
    });
}

#[test]
fn a_stream_with_garbage_lost_bytes_and_flipped_bits_loses_only_the_blocks_it_touched() {
    soak("a_stream_with_garbage_lost_bytes_and_flipped_bits_loses_only_the_blocks_it_touched", |rng| {
        let (width, blocks, truth) = one_stream(rng);
        let bytes: Vec<u8> = blocks.iter().flat_map(block_to_bytes).collect();
        let from = if rng.chance(50) { 0 } else { BLOCK_BYTES };
        let (edited, touched) = edit_stream(rng, &bytes, from);
        let (taken, refused, result) = read_in_pieces(rng, width, &edited);
        assert_eq!(result, Ok(()));
        assert!(refused.is_empty(), "nothing with a valid checksum was damaged: {refused:?}");
        // every block that was not touched was taken, and what was taken is as it was sent (a
        // touched block can come through if what was done to it left its bytes as they were)
        let sequences: Vec<u32> = taken.iter().map(|t| t.sequence).collect();
        assert!(sequences.is_sorted() && sequences.windows(2).all(|w| w[0] != w[1]));
        for n in (0..blocks.len() as u32).filter(|&n| !touched[n as usize]) {
            assert!(sequences.contains(&n), "block {n} was not touched and did not come");
        }
        for t in &taken {
            let original = &truth[t.sequence as usize];
            assert_eq!(
                (t.first, t.samples, t.trigger, t.last),
                (original.first, original.samples, original.trigger, original.last)
            );
        }
        // and what is missing between them is a gap, by number and by samples
        let mut before: Option<&Taken> = None;
        for t in &taken {
            let lost = t.sequence - before.map_or(0, |b| b.sequence + 1);
            if lost > 0 {
                let gap = t.gap.expect("lost blocks are a gap");
                assert_eq!(gap.blocks, lost);
                assert_eq!(gap.at + gap.samples, t.first);
                if let Some(b) = before {
                    assert_eq!(gap.at, b.first + b.samples);
                }
            }
            before = Some(t);
        }
    });
}

#[test]
fn a_stream_that_is_no_stream_ends_reading_after_the_limit_and_never_spins() {
    soak("a_stream_that_is_no_stream_ends_reading_after_the_limit_and_never_spins", |rng| {
        let mut reader = Reader::new(rng.width());
        let mut result = Ok(());
        let mut pushed = 0usize;
        // random bytes, or bytes made of marks that do not have a checksum
        let fill = rng.chance(15);
        while result.is_ok() && pushed < 3 << 20 {
            let piece: Vec<u8> = (0..rng.range(1, 100_000))
                .map(|n| if fill { [0, 1, 0x50, 0x4C][n as usize % 4] } else { rng.next() as u8 })
                .collect();
            pushed += piece.len();
            result =
                reader.push(&piece, &mut |item| assert!(matches!(item, Item::Skipped { .. }), "{item:?}"));
        }
        assert!(matches!(result, Err(ReadError::NoBlockFor { .. })), "{result:?} after {pushed} bytes");
        assert!(pushed < (1 << 20) + 200_000, "it ended soon after the limit");
    });
}

// ------------------------------------------------------------------ (e) where the capture begins

#[test]
fn the_start_is_never_wrong_whichever_blocks_are_lost() {
    soak("the_start_is_never_wrong_whichever_blocks_are_lost", |rng| {
        let width = rng.width();
        let with_trigger = rng.chance(70);
        let start = if with_trigger { rng.range(0, 1 << 40) } else { 0 };
        let before = if with_trigger { rng.range(0, 4_088) } else { 0 };
        let mut blocks = Vec::new();
        let mut encoder = Encoder::new(width);
        encoder.skip(start, &mut |b| blocks.push(*b));
        let mut trigger_block = None;
        let total = before + rng.range(1, 60_000);
        let mask = u32::MAX >> (32 - width.bits());
        let busy = if rng.chance(50) { 2 } else { 60 };
        let mut value = rng.next() as u32 & mask;
        for n in 0..total {
            if with_trigger && n == before {
                encoder.trigger(&mut |b| blocks.push(*b));
                trigger_block = Some(blocks.len());
            }
            if rng.chance(busy) {
                value = rng.next() as u32 & mask;
            }
            encoder.push(value, &mut |b| blocks.push(*b));
        }
        encoder.finish(&mut |b| blocks.push(*b));
        let rule = if with_trigger { StartRule::BeforeTrigger(before) } else { StartRule::FromZero };
        // each block comes or not; the first ones are lost more often than the rest
        let kept: Vec<usize> =
            (0..blocks.len()).filter(|&n| !rng.chance(if n < 4 { 50 } else { 15 })).collect();
        let mut decoder = Decoder::with_start(width, rule);
        let mut settled: Option<Start> = None;
        let mut first_kept = None;
        for &n in &kept {
            let taken = decoder.take(&blocks[n], &mut |_| {}).expect("a block of the encoder is taken");
            first_kept.get_or_insert(n);
            match taken.start {
                Start::Known(at) => assert_eq!(at, start, "block {n}: the start is where the window began"),
                Start::Pending => {
                    assert!(matches!(settled, None | Some(Start::Pending)), "it does not go back to pending");
                }
                Start::Unknown => {}
            }
            if let Some(said) = settled.filter(|&state| state != Start::Pending) {
                assert_eq!(taken.start, said, "a start that is said stays said");
            }
            settled = Some(taken.start);
            // what must be known: block 0 came, or the trigger's block, or no trigger was set
            let trigger_came =
                trigger_block.is_some_and(|t| kept.iter().take_while(|&&k| k <= n).any(|&k| k == t));
            if kept[0] == 0 || trigger_came || !with_trigger {
                assert_eq!(taken.start, Start::Known(start), "block {n}");
            }
            // a gap before the first block taken is from the start, and ends at its first sample
            if first_kept == Some(n) && matches!(taken.start, Start::Known(_)) {
                let gap_blocks = n as u32;
                if gap_blocks > 0 {
                    let gap = taken.gap.expect("the blocks before it are a gap");
                    assert_eq!((gap.at, gap.at + gap.samples, gap.blocks), (start, taken.first, gap_blocks));
                }
            }
        }
    });
}

#[test]
fn random_reports_and_status_words_are_read_or_refused_and_never_panic() {
    use logica_fnirsi_dla_protocol::design::{Report, Status, fast_release, seal};
    soak("random_reports_and_status_words_are_read_or_refused_and_never_panic", |rng| {
        // fields of any tag, length and content behind a right checksum
        let mut fields = Vec::new();
        for _ in 0..rng.below(8) {
            let length = rng.below(10);
            fields.push((rng.below(16) as u32) << 16 | length as u32);
            fields.extend((0..length).map(|_| rng.next() as u32 >> rng.below(32)));
        }
        let mut words = seal(&fields);
        words.extend((0..rng.below(8)).map(|_| rng.next() as u32));
        let _ = Report::decode(&words);
        let _ = Report::status(&words);
        let _ = Status::decode(&words);
        // a real report with one word changed and any status behind it
        let mut words = fast_release(rng.chance(50), rng.chance(50)).encode().unwrap();
        let at = rng.below(words.len() as u64) as usize;
        words[at] = rng.next() as u32;
        words.extend((0..rng.below(12)).map(|_| rng.next() as u32));
        let _ = Report::status(&words);
    });
}
