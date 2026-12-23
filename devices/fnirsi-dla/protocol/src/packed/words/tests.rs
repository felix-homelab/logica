// sample counts and indices in these tests are far below any integer's limit
#![allow(clippy::cast_possible_truncation)]

use super::super::{Decoder, Start, StartRule, StreamCheck, StreamWrong, Taken, period_pattern};
use super::*;

const WIDTHS: [Width; 4] = [Width::W4, Width::W8, Width::W16, Width::W32];

fn k(width: Width) -> usize {
    32 / width.bits() as usize
}

/// The words of `samples` (a whole number of words), K to a word, the first lowest.
fn words_of(width: Width, samples: &[u32]) -> Vec<u32> {
    samples
        .chunks(k(width))
        .map(|word| word.iter().rev().fold(0u64, |acc, &s| acc << width.bits() | u64::from(s)) as u32)
        .collect()
}

/// Packs `words`, one a clock from clock 0, and returns the blocks.
fn pack(width: Width, words: &[u32], flush: u64) -> Vec<Block> {
    let mut blocks = Vec::new();
    let mut encoder = WordEncoder::new(width, flush);
    for (clock, &word) in words.iter().enumerate() {
        encoder.push(word, clock as u64, &mut |block| blocks.push(*block));
    }
    encoder.finish(&mut |block| blocks.push(*block));
    blocks
}

fn decode(width: Width, blocks: &[Block]) -> (Vec<(u64, u32)>, Vec<Taken>) {
    let mut decoder = Decoder::new(width);
    let (mut samples, mut taken) = (Vec::new(), Vec::new());
    for block in blocks {
        let report = decoder
            .take(block, &mut |run| samples.extend((0..run.count).map(|n| (run.index + n, run.value))))
            .unwrap();
        taken.push(report);
    }
    (samples, taken)
}

/// Stretches that stand still and stretches that change every few samples, as a bus does.
fn bus(width: Width, length: usize, seed: u32) -> Vec<u32> {
    let mut state = seed;
    let mut next = move || {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        state >> 8
    };
    let mut samples = Vec::with_capacity(length);
    while samples.len() < length {
        let stretch = (next() % 3000) as usize + 1;
        let every = [1, 2, 3, 5, 9, 40][(next() % 6) as usize];
        let mut value = next() & width.mask();
        for n in 0..stretch {
            if n % every == 0 {
                value = (value + 1 + next() % 3) & width.mask();
            }
            samples.push(value);
        }
    }
    samples.truncate(length - length % k(width));
    samples
}

#[test]
fn what_goes_in_comes_out_for_every_width() {
    for (width, seed) in WIDTHS.iter().copied().zip(1..) {
        let samples = bus(width, 400_000, seed);
        let blocks = pack(width, &words_of(width, &samples), u64::MAX);
        let (decoded, taken) = decode(width, &blocks);
        assert_eq!(decoded.len(), samples.len(), "{width:?}");
        assert!(
            decoded.iter().enumerate().all(|(n, &(index, value))| index == n as u64 && value == samples[n])
        );
        assert!(taken.iter().all(|block| block.gap.is_none()));
        assert_eq!(taken.iter().filter(|block| block.last).count(), 1);
        // some blocks are plain and some runs: both ways were taken
        assert!(blocks.iter().any(|block| block[0] & FLAG_RUNS == 0), "{width:?}");
        assert!(blocks.iter().any(|block| block[0] & FLAG_RUNS != 0), "{width:?}");
        // a block never holds fewer samples than a plain one, but for the last
        let full = width.plain_samples() as u64;
        assert!(taken[..taken.len() - 1].iter().all(|block| block.samples >= full), "{width:?}");
    }
}

#[test]
fn a_signal_that_changes_at_every_sample_is_plain_and_costs_six_words_a_block() {
    for width in WIDTHS {
        let samples: Vec<u32> = (0..10 * width.plain_samples() as u32).map(|n| n & width.mask()).collect();
        let blocks = pack(width, &words_of(width, &samples), u64::MAX);
        assert_eq!(blocks.len(), 11, "{width:?}");
        assert!(blocks[..10].iter().all(|block| block[0] & FLAG_RUNS == 0 && block[USED] & 0xFFFF == 250));
        assert_eq!(blocks[10][USED], 0);
    }
}

#[test]
fn a_word_with_three_changes_makes_the_block_plain() {
    // 8 channels, K = 4: one word with changes at three of its samples, the rest standing still
    let width = Width::W8;
    let mut samples = vec![5u32; 4 * 300];
    samples[401] = 6;
    samples[403] = 6;
    let blocks = pack(width, &words_of(width, &samples), u64::MAX);
    assert_eq!(blocks[0][0] & FLAG_RUNS, 0, "the first block is plain");
    assert_eq!(blocks[0][USED] >> 16, 1_000);
    let (decoded, _) = decode(width, &blocks);
    assert!(decoded.iter().enumerate().all(|(n, &(_, value))| value == samples[n]));
    // two changes in a word fit
    let mut samples = vec![5u32; 4 * 300];
    samples[401] = 6;
    let blocks = pack(width, &words_of(width, &samples), u64::MAX);
    assert_eq!(blocks.len(), 1);
    assert_ne!(blocks[0][0] & FLAG_RUNS, 0);
    assert_eq!(&blocks[0][PAYLOAD..PAYLOAD + 4], &[5 | 400 << 8, 6, 5 | (1_200 - 402 - 1) << 8, 0]);
}

#[test]
fn once_the_block_is_runs_only_a_word_with_too_many_changes_begins_the_next() {
    // 8 channels, K = 4: runs only after 250 words, then a word [2, 1, 2, 2] that closes three
    let width = Width::W8;
    let mut samples = vec![1u32; 4 * 600];
    samples.extend([2, 1, 2, 2]);
    samples.extend(vec![2u32; 4 * 10]);
    let blocks = pack(width, &words_of(width, &samples), u64::MAX);
    assert_eq!(blocks.len(), 2);
    assert_ne!(blocks[0][0] & FLAG_RUNS, 0);
    assert_eq!(blocks[0][USED], 1);
    let (decoded, taken) = decode(width, &blocks);
    assert_eq!(taken[0].samples, 2_400);
    assert!(decoded.iter().enumerate().all(|(n, &(index, value))| index == n as u64 && value == samples[n]));
}

#[test]
fn a_run_longer_than_a_token_holds_is_cut_at_a_word() {
    // 16 channels: a token holds 2^16 samples; a run is cut once it holds more than 2^16 - 2
    let width = Width::W16;
    let samples = vec![0xABCDu32; 300_000];
    let blocks = pack(width, &words_of(width, &samples), u64::MAX);
    assert_eq!(blocks.len(), 1);
    let block = &blocks[0];
    let used = block[USED] as usize;
    let counts: Vec<u32> = block[PAYLOAD..PAYLOAD + used].iter().map(|token| (token >> 16) + 1).collect();
    assert_eq!(counts, [65_536, 65_536, 65_536, 65_536, 37_856]);
    assert!(block[PAYLOAD..PAYLOAD + used].iter().all(|token| token & 0xFFFF == 0xABCD));
    // 4 channels, K = 8: a run of 2^28 - 4 is cut at the next word, but not where the word's
    // first sample changes anyway
    let width = Width::W4;
    let mut encoder = WordEncoder::new(width, u64::MAX);
    encoder.run = Some((3, (1 << 28) - 4));
    let step = encoder.step(0x3333_3333).unwrap();
    assert_eq!((step.count, step.tokens[0], step.run), (1, (3, (1 << 28) - 4), (3, 8)));
    let step = encoder.step(0x4444_4443).unwrap();
    assert_eq!(step.count, 2);
    assert_eq!(&step.tokens[..2], &[(3, (1 << 28) - 4), (3, 1)]);
    assert_eq!(step.run, (4, 7));
    // three tokens do not go in
    assert!(encoder.step(0x3333_3343).is_none());
    // a change at the word's first sample closes the long run itself
    let step = encoder.step(0x3333_3335).unwrap();
    assert_eq!((step.count, step.tokens[0], step.run), (2, (3, (1 << 28) - 4), (3, 7)));
    assert_eq!(step.tokens[1], (5, 1));
}

#[test]
fn a_block_goes_out_by_time_and_the_next_word_begins_another() {
    let width = Width::W32;
    let samples = vec![9u32; 10_000];
    let blocks = pack(width, &samples, 4_096);
    // 10,000 words of one value: blocks of 4,096 words, then the rest as the last
    assert_eq!(blocks.len(), 3);
    let (_, taken) = decode(width, &blocks);
    assert_eq!(taken.iter().map(|block| block.samples).collect::<Vec<_>>(), [4_096, 4_096, 1_808]);
    assert!(taken.iter().all(|block| block.gap.is_none()));
    // the time counts from the block's first word, whatever came between
    let mut encoder = WordEncoder::new(width, 100);
    let mut out = Vec::new();
    encoder.push(1, 1_000, &mut |block| out.push(*block));
    encoder.push(1, 1_099, &mut |block| out.push(*block));
    assert!(out.is_empty());
    encoder.push(1, 1_100, &mut |block| out.push(*block));
    assert_eq!(out.len(), 1);
}

#[test]
fn dropped_words_come_between_whole_blocks_and_are_said() {
    let width = Width::W8;
    let mut encoder = WordEncoder::new(width, u64::MAX);
    let mut blocks = Vec::new();
    let mut out = |block: &Block| blocks.push(*block);
    for clock in 0..300 {
        encoder.push(0x0101_0101, clock, &mut out);
    }
    encoder.drop_words(1_000, &mut out);
    for clock in 0..10 {
        encoder.push(0x0807_0605, 2_000 + clock, &mut out);
    }
    encoder.finish(&mut out);
    let (_, taken) = decode(width, &blocks);
    assert_eq!(taken.len(), 2);
    assert_eq!(taken[0].samples, 1_200);
    let gap = taken[1].gap.unwrap();
    assert!(gap.dropped);
    assert_eq!((gap.at, gap.samples, taken[1].first), (1_200, 4_000, 5_200));
}

#[test]
fn an_empty_capture_is_one_empty_last_block_of_runs() {
    let blocks = pack(Width::W4, &[], 100);
    assert_eq!(blocks.len(), 1);
    assert_eq!(blocks[0][0], 0x4C50_010F);
    assert_eq!(blocks[0][USED], 0);
}

#[test]
fn the_period_pattern_packs_and_its_check_takes_runs_whole() {
    for (width, period) in [(Width::W4, 8), (Width::W8, 37), (Width::W16, 1), (Width::W32, 1_000_000)] {
        let samples: Vec<u32> = (0..200_000u64).map(|n| period_pattern(n, period) & width.mask()).collect();
        let blocks = pack(width, &words_of(width, &samples), 1 << 17);
        let mut check = StreamCheck::with_period(width, period);
        for block in &blocks {
            check.take(block).unwrap();
        }
        assert_eq!(check.samples, samples.len() as u64, "{width:?} {period}");
        assert_eq!((check.dropped, check.lost_blocks), (0, 0));
    }
    // a capture that began at a later sample, as one that waited for a trigger
    let samples: Vec<u32> = (0..5_000u64).map(|n| period_pattern(n + 1_234, 37) & 0xFF).collect();
    let blocks = pack(Width::W8, &words_of(Width::W8, &samples), 1 << 17);
    let mut check = StreamCheck::with_period(Width::W8, 37).from_sample(1_234);
    for block in &blocks {
        check.take(block).unwrap();
    }
    let mut check = StreamCheck::with_period(Width::W8, 37).from_sample(1_235);
    assert!(matches!(check.take(&blocks[0]), Err(StreamWrong::Sample { .. })), "a sample off");
    // a wrong value, and a run that runs into the next period, are found
    let width = Width::W16;
    let mut samples: Vec<u32> = (0..2_000u64).map(|n| period_pattern(n, 100) & 0xFFFF).collect();
    samples[100] = 0;
    let blocks = pack(width, &words_of(width, &samples), u64::MAX);
    let mut check = StreamCheck::with_period(width, 100);
    let wrong = check.take(&blocks[0]).unwrap_err();
    assert_eq!(wrong, StreamWrong::Sample { index: 100, found: 0, expected: 1 });
    samples[100] = 1;
    samples[150] = 2;
    let blocks = pack(width, &words_of(width, &samples), u64::MAX);
    let mut check = StreamCheck::with_period(width, 100);
    assert!(matches!(check.take(&blocks[0]), Err(StreamWrong::Sample { index: 150, .. })));
    // the check of the stream pattern is not changed by it
    assert!(matches!(StreamCheck::with_width(width).take(&blocks[0]), Err(StreamWrong::Sample { .. })));
}

/// Packs `words` with a cut before each of the words `cuts`, one a clock.
fn pack_cut(width: Width, words: &[u32], cuts: &[usize], flush: u64) -> Vec<Block> {
    let mut blocks = Vec::new();
    let mut encoder = WordEncoder::new(width, flush);
    for (clock, &word) in words.iter().enumerate() {
        if cuts.contains(&clock) {
            encoder.cut(&mut |block| blocks.push(*block));
        }
        encoder.push(word, clock as u64, &mut |block| blocks.push(*block));
    }
    encoder.finish(&mut |block| blocks.push(*block));
    blocks
}

/// The samples all come out as they went in, and the blocks that say "trigger" begin at `cuts`.
fn assert_cut_at(width: Width, samples: &[u32], blocks: &[Block], cuts: &[usize]) {
    let (decoded, taken) = decode(width, blocks);
    assert_eq!(decoded.len(), samples.len());
    assert!(decoded.iter().enumerate().all(|(n, &(index, value))| index == n as u64 && value == samples[n]));
    let marked: Vec<u64> = taken.iter().filter(|block| block.trigger).map(|block| block.first).collect();
    let expected: Vec<u64> = cuts.iter().map(|&word| (word * k(width)) as u64).collect();
    assert_eq!(marked, expected, "{width:?} {cuts:?}");
}

/// Samples that change every time, so that blocks are plain, and samples that stand still long.
fn plain_and_runs(width: Width, length: usize) -> [Vec<u32>; 2] {
    let changing = (0..length).map(|n| (n as u32 + n as u32 / 7) & width.mask()).collect();
    let still = (0..length).map(|n| (n as u32 / 997) & width.mask()).collect();
    [changing, still]
}

#[test]
fn a_cut_at_every_word_of_a_block_begins_a_block_there() {
    for width in WIDTHS {
        for samples in plain_and_runs(width, 600 * k(width)) {
            let words = words_of(width, &samples);
            // 0 is a cut with nothing in work, 250 one right after a full plain block
            for at in 0..=252 {
                let blocks = pack_cut(width, &words, &[at], u64::MAX);
                assert_cut_at(width, &samples, &blocks, &[at]);
            }
        }
    }
}

#[test]
fn with_block_0_lost_the_cut_block_says_where_the_capture_began() {
    for width in WIDTHS {
        for samples in plain_and_runs(width, 900 * k(width)) {
            let blocks = pack_cut(width, &words_of(width, &samples), &[PAYLOAD_WORDS], u64::MAX);
            let before = (PAYLOAD_WORDS * k(width)) as u64;
            let mut decoder = Decoder::with_start(width, StartRule::BeforeTrigger(before));
            let taken = decoder.take(&blocks[1], &mut |_| {}).unwrap();
            assert!(taken.trigger, "{width:?}");
            assert_eq!(taken.first, before);
            assert_eq!(decoder.start(), Start::Known(0));
        }
    }
}

#[test]
fn a_cut_beside_a_flush_by_time_makes_one_block_not_two() {
    let width = Width::W8;
    let samples = vec![3; 1000 * k(width)];
    let words = words_of(width, &samples);
    let flush = 100;
    for at in 99..=101 {
        let blocks = pack_cut(width, &words, &[at], flush);
        let (_, taken) = decode(width, &blocks);
        assert!(taken[..taken.len() - 1].iter().all(|block| block.samples != 0));
        assert_cut_at(width, &samples, &blocks, &[at]);
    }
}

#[test]
fn a_cut_on_a_word_with_three_changes_and_two_cuts_in_a_row() {
    let width = Width::W8;
    let mut samples = vec![0; 40 * k(width)];
    samples[10 * k(width)..11 * k(width)].copy_from_slice(&[1, 2, 3, 4]);
    let blocks = pack_cut(width, &words_of(width, &samples), &[10, 11], u64::MAX);
    assert_cut_at(width, &samples, &blocks, &[10, 11]);
    let (_, taken) = decode(width, &blocks);
    assert_eq!(taken[1].samples, k(width) as u64);
}

#[test]
fn a_cut_without_its_word_marks_nothing() {
    let width = Width::W16;
    let mut blocks = Vec::new();
    let mut encoder = WordEncoder::new(width, u64::MAX);
    let mut out = |block: &Block| blocks.push(*block);
    encoder.push(1, 0, &mut out);
    // the trigger's word is dropped
    encoder.cut(&mut out);
    encoder.drop_words(1, &mut out);
    encoder.push(2, 2, &mut out);
    // and a cut with the capture's end after it
    encoder.cut(&mut out);
    encoder.finish(&mut out);
    let (_, taken) = decode(width, &blocks);
    assert_eq!(taken.len(), 3);
    assert!(taken.iter().all(|block| !block.trigger));
}
