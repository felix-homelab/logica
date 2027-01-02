// word counts and indices in these tests are far below any integer's limit
#![allow(clippy::cast_possible_truncation)]

use super::super::{
    Ahead, Decoder, Frame, Framer, Item, PackedError, Sequencer, StartRule, StreamCheck, StreamWrong,
    block_to_bytes, crc32, folded_pattern, holds_changes, holds_runs, period_pattern,
};
use super::*;

/// The blocks' width and the sample times in each of their samples: every width, and the folds.
const MODES: [(Width, u32); 6] =
    [(Width::W4, 1), (Width::W8, 1), (Width::W16, 1), (Width::W32, 1), (Width::W4, 2), (Width::W4, 4)];

fn encoder(mode: (Width, u32), flush: u64) -> ChangesEncoder {
    if mode.1 == 1 { ChangesEncoder::new(mode.0, flush) } else { ChangesEncoder::folded(mode.1, flush) }
}

/// Packs `words`, one a clock from clock 0, with a cut before each of the words `cuts`.
fn pack_cut(mode: (Width, u32), words: &[u32], cuts: &[usize], flush: u64) -> Vec<Block> {
    let mut blocks = Vec::new();
    let mut encoder = encoder(mode, flush);
    for (clock, &word) in words.iter().enumerate() {
        if cuts.contains(&clock) {
            encoder.cut(&mut |block| blocks.push(*block));
        }
        encoder.push(word, clock as u64, &mut |block| blocks.push(*block));
    }
    encoder.finish(&mut |block| blocks.push(*block));
    blocks
}

fn pack(mode: (Width, u32), words: &[u32], flush: u64) -> Vec<Block> {
    pack_cut(mode, words, &[], flush)
}

/// The groups of 4 bits of a block's payload, the first lowest.
fn groups(block: &Block) -> impl Iterator<Item = u32> + '_ {
    block[PAYLOAD..PAYLOAD + PAYLOAD_WORDS]
        .iter()
        .flat_map(|word| (0..8).map(move |place| word >> (4 * place) & 0xF))
}

/// Reads a block of changes or a plain one back into its words, by the document alone: nothing
/// here comes from the encoder. Panics at anything the document does not allow.
fn read(block: &Block) -> Vec<u32> {
    assert_eq!(block[0] >> 8, 0x4C_5001);
    assert_eq!(block[255], crc32(&block[..255]));
    let bits = [8, 16, 32, 4][(block[0] & 3) as usize];
    if block[0] & 0x40 == 0 {
        assert_eq!(block[0] & 4, 0, "no runs");
        let used = (block[254] & 0xFFFF) as usize;
        assert_eq!((block[254] >> 16) as usize, used * 32 / bits);
        assert!(block[4 + used..254].iter().all(|&word| word == 0));
        return block[4..4 + used].to_vec();
    }
    let (used, count) = ((block[254] & 0xFF) as usize, (block[254] >> 8 & 0xF_FFFF) as usize);
    let apart = 1u32 << (block[254] >> 28);
    assert!(used <= 250 && apart as usize <= bits);
    if count == 0 {
        assert!(block[4..254].iter().all(|&word| word == 0));
        return Vec::new();
    }
    let mut groups = groups(block).skip(8);
    let mut taken = 8;
    let mut next = || {
        taken += 1;
        groups.next()
    };
    let mut words = vec![block[4]];
    let (mut last, mut earlier) = (0, 0);
    while let Some(code) = next() {
        let mut number = |count: u32| (0..count).fold(0, |all, place| all | next().unwrap() << (4 * place));
        let gap = match code {
            12 => 12 + number(1),
            13 => 28 + number(2),
            14 => 284 + number(4),
            15 => 284 + 65_536 + number(4),
            _ => code,
        };
        let Some(what) = next() else { break };
        let change = match what {
            0 => {
                assert_eq!(code, 0, "no change after a gap");
                break;
            }
            1 => last,
            2 => earlier,
            3 => {
                let mask = next().unwrap() | next().unwrap() << 4;
                assert!(mask.count_ones() > 1);
                (0..8).filter(|group| mask >> group & 1 != 0).fold(0, |all, group| {
                    let value = next().unwrap();
                    assert_ne!(value, 0);
                    all | value << (4 * group)
                })
            }
            8.. => next().unwrap() << (4 * (what - 8)),
            _ => panic!("a code that means nothing: {what}"),
        };
        assert_ne!(change, 0);
        let still = words[words.len() - 1] >> (32 - apart);
        let still = (0..32 / apart).fold(0, |all, place| all | still << (apart * place));
        words.extend((0..gap).map(|_| still));
        // each sample is the one before it xor its own bits of the change
        let mut sample = still >> (32 - apart);
        let word = (0..32 / apart).fold(0, |all, place| {
            sample ^= change >> (apart * place) & (u32::MAX >> (32 - apart));
            all | sample << (apart * place)
        });
        words.push(word);
        (earlier, last) = (last, change);
    }
    assert!(taken <= 2000 + 1 && words.len() <= count);
    assert!(groups.all(|group| group == 0), "nothing after the end");
    assert!(block[4 + used..254].iter().all(|&word| word == 0));
    let still = words[words.len() - 1] >> (32 - apart);
    let still = (0..32 / apart).fold(0, |all, place| all | still << (apart * place));
    words.resize(count, still);
    words
}

/// What the decoder makes of `blocks`, told of blocks of changes, as words of the blocks' width.
fn decoded(mode: (Width, u32), blocks: &[Block]) -> Vec<u32> {
    let bits = mode.0.bits();
    let mut decoder = Decoder::new(mode.0).reading_changes(true);
    let mut words = Vec::new();
    let mut next = 0;
    for block in blocks {
        let taken = decoder
            .take(block, &mut |run| {
                assert_eq!(run.index, next);
                assert!(run.count != 0 && run.value <= mode.0.mask());
                next += run.count;
                for index in run.index..next {
                    if index % u64::from(32 / bits) == 0 {
                        words.push(0);
                    }
                    let at = words.len() - 1;
                    words[at] |= run.value << (bits * (index % u64::from(32 / bits)) as u32);
                }
            })
            .unwrap();
        assert_eq!(taken.first + taken.samples, next);
    }
    words
}

/// The blocks hold `words`, all of them, in order, with their numbers, indices and the last's
/// mark; and the blocks that say "trigger" begin at `cuts`. Returns the words of each block.
fn assert_holds(mode: (Width, u32), words: &[u32], blocks: &[Block], cuts: &[usize]) -> Vec<usize> {
    let k = 32 / mode.0.bits() as usize;
    let (mut at, mut lengths, mut marked) = (0, Vec::new(), Vec::new());
    for (number, block) in blocks.iter().enumerate() {
        assert_eq!(block[1] as usize, number);
        assert_eq!(u64::from(block[2]) | u64::from(block[3]) << 32, (at * k) as u64);
        assert_eq!(block[0] & 8 != 0, number + 1 == blocks.len(), "the last block says so");
        assert_eq!(block[0] & 0x93, mode.0.code(), "the width, and nothing dropped");
        assert!(!holds_runs(block));
        let held = read(block);
        assert_eq!(held[..], words[at..at + held.len()], "{mode:?}, block {number}");
        if block[0] & 0x20 != 0 {
            marked.push(at);
        }
        at += held.len();
        lengths.push(held.len());
    }
    assert_eq!(at, words.len());
    assert_eq!(marked, cuts, "{mode:?}");
    assert_eq!(decoded(mode, blocks), words, "{mode:?}: the decoder");
    lengths
}

const fn is_plain(block: &Block) -> bool {
    block[0] & FLAG_CHANGES == 0
}

fn random(seed: u32) -> impl FnMut() -> u32 {
    let mut state = seed;
    move || {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        state
    }
}

/// Words that stand still but for `changes`: (the words without a change before it, the change).
fn words_with(mode: (Width, u32), changes: &[(usize, u32)]) -> Vec<u32> {
    let apart = mode.0.bits() / mode.1;
    let mut words = vec![0u32];
    for &(gap, change) in changes {
        let mut sample = words[words.len() - 1] >> (32 - apart);
        let still = (0..32 / apart).fold(0, |all, place| all | sample << (apart * place));
        words.extend((0..gap).map(|_| still));
        words.push((0..32 / apart).fold(0, |all, place| {
            sample ^= change >> (apart * place) & (u32::MAX >> (32 - apart));
            all | sample << (apart * place)
        }));
    }
    words
}

/// Stretches that stand still, change now and then, change in every word and are noise.
fn mixed(length: usize, seed: u32) -> Vec<u32> {
    let mut next = random(seed);
    let mut words = Vec::new();
    while words.len() < length {
        let stretch = next() as usize % 1500 + 1;
        let kind = next() % 5;
        for _ in 0..stretch {
            let before = words.last().copied().unwrap_or(0);
            words.push(match kind {
                0 => before,
                1 if !next().is_multiple_of(9) => before,
                1 | 2 => before ^ 1 << (next() % 32),
                3 => before ^ (next() & next() & next()),
                _ => next(),
            });
        }
    }
    words.truncate(length);
    words
}

#[test]
fn the_worked_example_of_the_document() {
    // 8 channels: two words that stand still, channel 0 up at a word's third sample, a word that
    // stands still, channel 0 down at the third sample, channel 0 up at the first and 4 at the last
    let words = [0, 0, 0, 0x0101_0000, 0x0101_0101, 0x0000_0101, 0x1101_0101];
    let blocks = pack((Width::W8, 1), &words, u64::MAX);
    assert_eq!(blocks.len(), 1);
    assert_eq!(blocks[0][..7], [0x4C50_0148, 0, 0, 0, 0, 0x1301_11C2, 0x118]);
    assert_eq!(blocks[0][254..], [0x3000_0703, 0x3671_880E]);
    assert_holds((Width::W8, 1), &words, &blocks, &[]);
}

#[test]
fn every_signal_reads_back_at_every_width_and_fold() {
    for mode in MODES {
        for seed in 1..=6 {
            let words = mixed(40_000, seed);
            for flush in [u64::MAX, 4096, 300] {
                assert_holds(mode, &words, &pack(mode, &words, flush), &[]);
            }
        }
        let noise: Vec<u32> = (0..5000).scan(random(9), |next, _| Some(next())).collect();
        let blocks = pack(mode, &noise, u64::MAX);
        assert_eq!(assert_holds(mode, &noise, &blocks, &[]), [250; 20], "noise costs what it did");
        assert!(blocks.iter().all(is_plain));
        // a signal that stands still, and one whose every word has the same change
        for change in [0, 0x1111_1111] {
            let words = words_with(mode, &vec![(0, change); 20_000]);
            let blocks = pack(mode, &words, u64::MAX);
            assert_holds(mode, &words, &blocks, &[]);
            assert_eq!(blocks.len(), if change == 0 { 1 } else { 21 }, "2 groups a word");
        }
    }
}

#[test]
fn each_gap_at_its_limits() {
    let mode = (Width::W8, 1);
    let codes: [(usize, &[u32]); 10] = [
        (0, &[0]),
        (11, &[11]),
        (12, &[12, 0]),
        (27, &[12, 15]),
        (28, &[13, 0, 0]),
        (283, &[13, 15, 15]),
        (284, &[14, 0, 0, 0, 0]),
        (284 + 65_535, &[14, 15, 15, 15, 15]),
        (284 + 65_536, &[15, 0, 0, 0, 0]),
        // the longest there is: the first word, the gap and the change are a block's most words
        (MOST_WORDS - 2, &[15, 2, 14, 14, 15]),
    ];
    for (gap, code) in codes {
        let words = words_with(mode, &[(gap, 0x40)]);
        let blocks = pack(mode, &words, u64::MAX);
        assert_eq!(assert_holds(mode, &words, &blocks, &[]), [gap + 2]);
        let written: Vec<u32> = groups(&blocks[0]).skip(8).take(code.len() + 3).collect();
        assert_eq!(written, [code, &[9, 4, 0]].concat(), "a gap of {gap}");
        // and with other changes before and after it
        let words = words_with(mode, &[(3, 0x80), (gap, 0x40), (gap, 0x40), (0, 0x80), (1, 0x7000_0001)]);
        assert_holds(mode, &words, &pack(mode, &words, u64::MAX), &[]);
    }
}

#[test]
fn a_block_ends_at_the_most_words_it_can_hold() {
    let mode = (Width::W32, 1);
    // a gap one word longer: the change begins the next block
    let words = words_with(mode, &[(MOST_WORDS - 1, 1), (5, 1)]);
    let blocks = pack(mode, &words, u64::MAX);
    assert_eq!(assert_holds(mode, &words, &blocks, &[]), [MOST_WORDS, 7]);
}

#[test]
fn every_form_of_what_changed() {
    let mode = (Width::W16, 1);
    let written = |changes: &[(usize, u32)], skip: usize, take: usize| -> Vec<u32> {
        let words = words_with(mode, changes);
        let blocks = pack(mode, &words, u64::MAX);
        assert_holds(mode, &words, &blocks, &[]);
        groups(&blocks[0]).skip(8 + skip).take(take).collect()
    };
    // every group alone, with every value
    for group in 0..8 {
        for value in 1..16 {
            assert_eq!(written(&[(0, value << (4 * group))], 0, 5), [0, 8 + group, value, 0, 0]);
        }
    }
    // every mask of two groups and more
    for mask in (0u32..256).filter(|mask| mask.count_ones() > 1) {
        let places: Vec<u32> = (0..8).filter(|group| mask >> group & 1 != 0).collect();
        let change = places.iter().fold(0, |all, group| all | (group + 1) << (4 * group));
        let values: Vec<u32> = places.iter().map(|group| group + 1).collect();
        let expected = [&[0, 3, mask & 15, mask >> 4], &values[..], &[0, 0]].concat();
        assert_eq!(written(&[(0, change)], 0, expected.len()), expected, "{mask:#04x}");
    }
    // the last change again, the one before it again, and one longer ago, which is written out
    assert_eq!(written(&[(0, 0x70), (0, 0x70), (0, 0x70)], 3, 5), [0, 1, 0, 1, 0]);
    assert_eq!(written(&[(0, 0x70), (0, 0x300), (0, 0x70), (0, 0x300)], 6, 5), [0, 2, 0, 2, 0]);
    assert_eq!(written(&[(0, 1), (0, 2), (0, 3), (0, 1)], 9, 4), [0, 8, 1, 0]);
    // the last change counts first: 5 5 5 is the last again, not the one before
    assert_eq!(written(&[(0, 5), (0, 5), (0, 5)], 5, 2), [0, 1]);
}

#[test]
fn a_new_block_knows_no_change_of_the_one_before() {
    let mode = (Width::W8, 1);
    let words = words_with(mode, &[(0, 0x10); 6]);
    let blocks = pack_cut(mode, &words, &[3], u64::MAX);
    assert_holds(mode, &words, &blocks, &[3]);
    // the block's first word is written as it is, the change after it in full
    assert_eq!(groups(&blocks[1]).skip(8).take(5).collect::<Vec<_>>(), [0, 9, 1, 0, 1]);
}

#[test]
fn a_block_is_full_when_the_most_a_word_takes_might_not_fit() {
    let mode = (Width::W32, 1);
    // 250 words of 8 or so groups' worth would go plain, so: words that say "again" (2 groups),
    // then changes of 12 groups, the most without a gap
    let mut next = random(4);
    let mut lengths = Vec::new();
    for again in 300..340 {
        let mut changes = vec![(0, 1); again];
        changes.extend((0..600).map(|_| (0, next() | 0x1111_1111)));
        let words = words_with(mode, &changes);
        let blocks = pack(mode, &words, u64::MAX);
        assert_holds(mode, &words, &blocks, &[]);
        assert!(!is_plain(&blocks[0]));
        lengths.push(blocks[0][254] & 0xFF);
        // the first word, `again` changes (the first takes 3) and as many of 12 as begin below FULL
        let busy = (FULL - 8 - 3 - 2 * (again - 1)).div_ceil(12);
        assert_eq!((blocks[0][254] >> 8 & 0xF_FFFF) as usize, 1 + again + busy);
    }
    assert!(lengths.contains(&250), "the last word is used too");
    // the most there is, a gap of 5 groups with every group changed, right below FULL
    let mut changes = vec![(0, 1); 250];
    changes.extend([(0, 2), (0, 2)]);
    while 8 + 3 + 2 * 249 + 3 + 2 * (changes.len() - 251) < FULL - 2 {
        changes.push((0, 2));
    }
    changes.extend([(400, 0x9876_5432), (0, 1)]);
    let words = words_with(mode, &changes);
    let blocks = pack(mode, &words, u64::MAX);
    let lengths = assert_holds(mode, &words, &blocks, &[]);
    assert_eq!(lengths, [words.len() - 1, 1], "the word after it finds the block full");
    assert_eq!(blocks[0][254] & 0xFF, 250);
}

#[test]
fn a_full_block_still_takes_words_without_a_change() {
    // the first change takes 3 groups and each after it 2: the 988th begins at 1,983 of them
    let mode = (Width::W8, 1);
    let mut changes = vec![(0, 0x10); 988];
    changes.extend([(700, 0x10), (0, 0x10)]);
    let words = words_with(mode, &changes);
    let blocks = pack(mode, &words, u64::MAX);
    assert_eq!(assert_holds(mode, &words, &blocks, &[]), [1 + 988 + 700, 2]);
}

#[test]
fn a_block_that_saves_little_goes_out_plain() {
    let mode = (Width::W4, 1);
    // 249 changes that take `groups` groups with the first word's 8: some of 12 groups, then some of
    // 3 and the rest "again", of 2
    let changes_of = |groups: usize| -> Vec<(usize, u32)> {
        let over = groups - 8 - 2 * 249;
        let (most, single) = (over / 10, over % 10);
        let mut changes: Vec<_> = (0..most as u32).map(|n| (0, 0x1111_1111 * (n % 3 + 1))).collect();
        changes.extend((0..single as u32).map(|n| (0, n % 3 + 1)));
        changes.resize(249, changes[changes.len() - 1]);
        changes
    };
    let mut seen = [false; 2];
    for groups in [SAVES_LITTLE - 2, SAVES_LITTLE - 1, SAVES_LITTLE, SAVES_LITTLE + 1] {
        let mut changes = changes_of(groups);
        changes.extend(vec![(9, 1); 10]);
        let words = words_with(mode, &changes);
        let blocks = pack(mode, &words, u64::MAX);
        let lengths = assert_holds(mode, &words, &blocks, &[]);
        assert_eq!(is_plain(&blocks[0]), groups >= SAVES_LITTLE, "{groups} groups");
        assert_eq!(lengths[0] == 250, groups >= SAVES_LITTLE, "a block of changes goes on");
        seen[usize::from(groups >= SAVES_LITTLE)] = true;
    }
    assert_eq!(seen, [true; 2]);
}

#[test]
fn a_block_goes_out_plain_sooner_when_it_began_while_the_link_kept_up() {
    // a change of one group in each of the first words, none after: 8 groups for the first word, 3
    // for each of the first two changes, 2 for the others, each the one before the last again
    let words = |changes: usize| {
        let all: Vec<_> = (1..=changes).map(|at| (0, if at % 2 == 0 { 0x10 } else { 0x200 })).collect();
        let mut words = words_with(MODES[1], &all);
        let still = (words.last().unwrap() >> 24) * 0x0101_0101;
        words.resize(600, still);
        words
    };
    // told before each block's first word that the link keeps up, or not
    let pack = |from: usize, words: &[u32], easy: &dyn Fn(usize) -> bool| {
        let mut blocks: Vec<Block> = Vec::new();
        let mut encoder = encoder(MODES[1], u64::MAX).plain_when_easy(from);
        for (at, &word) in words.iter().enumerate() {
            encoder.link_keeps_up(easy(at));
            encoder.push(word, at as u64, &mut |block| blocks.push(*block));
        }
        encoder.finish(&mut |block| blocks.push(*block));
        assert_eq!(decoded(MODES[1], &blocks), words);
        blocks.iter().map(|block| block[0] & FLAG_CHANGES == 0).collect::<Vec<_>>()
    };
    let used = |changes: usize| {
        let mut encoder = encoder(MODES[1], u64::MAX);
        for (at, word) in words(changes).into_iter().take(250).enumerate() {
            encoder.push(word, at as u64, &mut |_| ());
        }
        encoder.used
    };
    // the most changes that stay under the limit, and one more
    let most = (1..249).take_while(|&changes| used(changes) < 256).last().unwrap();
    assert_eq!(pack(256, &words(most), &|_| true), [false], "under it, one block of changes");
    assert_eq!(pack(256, &words(most + 1), &|_| true), [true, false], "from it the first 250 go plain");
    assert_eq!(pack(256, &words(most + 1), &|_| false), [false], "not while the link does not keep up");
    // only the block's first word counts
    assert_eq!(pack(256, &words(most + 1), &|at| at == 0), [true, false]);
    assert_eq!(pack(256, &words(most + 1), &|at| at != 0), [false]);
    // a limit above the one there always is changes nothing
    assert_eq!(pack(2_000, &mixed(5_000, 9), &|_| true), pack(SAVES_LITTLE, &mixed(5_000, 9), &|_| false));
    // told nothing, the link does not keep up
    let mut blocks = Vec::new();
    let mut silent = encoder(MODES[1], u64::MAX).plain_when_easy(256);
    for (at, &word) in words(most + 1).iter().enumerate() {
        silent.push(word, at as u64, &mut |block: &Block| blocks.push(*block));
    }
    silent.finish(&mut |block| blocks.push(*block));
    assert_eq!(blocks.len(), 1);
}

#[test]
fn a_flush_sends_the_block_before_the_next_word() {
    for mode in MODES {
        let words = words_with(mode, &vec![(6, 1); 100]);
        let blocks = pack(mode, &words, 64);
        let lengths = assert_holds(mode, &words, &blocks, &[]);
        assert!(lengths[..lengths.len() - 1].iter().all(|&length| length == 64), "{lengths:?}");
        // noise: short plain blocks
        let noise: Vec<u32> = (0..1000).scan(random(3), |next, _| Some(next())).collect();
        let blocks = pack(mode, &noise, 249);
        assert_eq!(assert_holds(mode, &noise, &blocks, &[]), [249, 249, 249, 249, 4]);
        assert!(blocks[..4].iter().all(is_plain) && !is_plain(&blocks[4]), "4 words are changes");
    }
    // by the clock, not by the words: the block goes only when a word comes
    let mut blocks = Vec::new();
    let mut encoder = encoder((Width::W8, 1), 64);
    for clock in [10, 11, 73, 74, 1000] {
        encoder.push(0, clock, &mut |block| blocks.push(*block));
    }
    encoder.finish(&mut |block| blocks.push(*block));
    assert_eq!(assert_holds((Width::W8, 1), &[0; 5], &blocks, &[]), [3, 1, 1]);
}

#[test]
fn a_cut_at_every_word_of_a_block_begins_a_block_there() {
    for mode in MODES {
        let noise: Vec<u32> = (0..600).scan(random(7), |next, _| Some(next())).collect();
        for words in [noise, words_with(mode, &vec![(3, 0x101); 150])] {
            // 0 is a cut with nothing in work, 250 one right after a full plain block
            for at in 0..=252 {
                let blocks = pack_cut(mode, &words, &[at], u64::MAX);
                assert_holds(mode, &words, &blocks, &[at]);
            }
            let blocks = pack_cut(mode, &words, &[10, 11, 12, 300], 100);
            assert_holds(mode, &words, &blocks, &[10, 11, 12, 300]);
        }
    }
}

#[test]
fn block_0_before_a_cut_holds_exactly_250_words() {
    for mode in MODES {
        let mut next = random(8);
        for quiet in [0, 1, 2, 7, 50] {
            // the trigger's window: 250 words before it, however they pack, then its word
            let words = (0..900).fold(vec![0u32], |mut words, _| {
                let change = if quiet == 0 { next() } else { u32::from(next().is_multiple_of(quiet)) };
                words.push(words[words.len() - 1] ^ change);
                words
            });
            let blocks = pack_cut(mode, &words, &[PAYLOAD_WORDS], u64::MAX);
            let lengths = assert_holds(mode, &words, &blocks, &[PAYLOAD_WORDS]);
            assert_eq!(lengths[0], PAYLOAD_WORDS);
        }
    }
}

#[test]
fn a_capture_of_exactly_one_full_block_ends_with_it() {
    let mode = (Width::W8, 1);
    let noise: Vec<u32> = (0..250).scan(random(5), |next, _| Some(next())).collect();
    for words in [noise, vec![0x55; 250]] {
        let blocks = pack(mode, &words, u64::MAX);
        assert_eq!(assert_holds(mode, &words, &blocks, &[]), [250]);
    }
}

#[test]
fn a_capture_of_nothing_is_one_empty_block() {
    let blocks = pack((Width::W16, 1), &[], u64::MAX);
    assert_eq!(blocks.len(), 1);
    assert_eq!(blocks[0][0], 0x4C50_0149);
    assert_eq!(blocks[0][1..254], [0; 253]);
    assert_eq!(blocks[0][254], 0x4000_0000);
}

#[test]
fn dropped_words_come_between_blocks_and_take_a_cut_with_them() {
    let mut blocks = Vec::new();
    let mut encoder = encoder((Width::W16, 1), u64::MAX);
    let mut out = |block: &Block| blocks.push(*block);
    encoder.drop_words(0, &mut out);
    encoder.push(1, 0, &mut out);
    // the trigger's word is dropped, and two more
    encoder.cut(&mut out);
    encoder.drop_words(3, &mut out);
    encoder.drop_words(0, &mut out);
    encoder.push(2, 4, &mut out);
    // and a cut with the capture's end after it
    encoder.cut(&mut out);
    encoder.finish(&mut out);
    let flags: Vec<u32> = blocks.iter().map(|block| block[0] & 0xFF).collect();
    assert_eq!(flags, [0x41, 0x51, 0x49]);
    let first: Vec<u32> = blocks.iter().map(|block| block[2]).collect();
    assert_eq!(first, [0, 8, 10]);
    assert_eq!(blocks.iter().map(read).collect::<Vec<_>>(), [vec![1], vec![2], vec![]]);
}

#[test]
fn a_fold_compares_each_sample_time_with_the_one_before() {
    // one channel that changes once: one group of the word, where the same bits as 4 lanes are two
    let word = 0xFFFF_FE00;
    let cost = |mode| {
        let blocks = pack(mode, &[0, word, u32::MAX], u64::MAX);
        assert_holds(mode, &[0, word, u32::MAX], &blocks, &[]);
        groups(&blocks[0]).skip(8).collect::<Vec<_>>().iter().rposition(|&group| group != 0).unwrap() + 1
    };
    assert_eq!(cost((Width::W4, 4)), 3);
    assert_eq!(cost((Width::W4, 1)), 6);
    // the block says how far apart the samples compared are
    let apart: Vec<u32> = MODES.map(|mode| pack(mode, &[0], u64::MAX)[0][254] >> 28).to_vec();
    assert_eq!(apart, [2, 3, 4, 5, 1, 0]);
    // only 2 and 4 sample times are folds
    assert_eq!(ChangesEncoder::folded(3, 1).apart, 4);
}

#[test]
fn never_more_blocks_than_plain() {
    for mode in MODES {
        for seed in 20..40 {
            let words = mixed(20_000, seed);
            assert!(pack(mode, &words, u64::MAX).len() <= words.len().div_ceil(PAYLOAD_WORDS));
        }
    }
}

#[test]
fn a_reader_that_is_not_told_refuses_a_block_of_changes() {
    let blocks = pack((Width::W8, 1), &[0, 1, 2], u64::MAX);
    for mut decoder in [Decoder::new(Width::W8), Decoder::new(Width::W8).reading_changes(false)] {
        let refused = decoder.take(&blocks[0], &mut |_| panic!("no samples"));
        assert_eq!(refused, Err(PackedError::Unknown { flags: FLAG_CHANGES }));
    }
    // and one that is told still says of another bit that it does not know it
    let mut newer = blocks[0];
    newer[0] |= 0x80;
    newer[CRC] = crc32(&newer[..CRC]);
    let refused = Decoder::new(Width::W8).reading_changes(true).take(&newer, &mut |_| panic!("no samples"));
    assert_eq!(refused, Err(PackedError::Unknown { flags: 0x80 }));
}

#[test]
fn a_block_of_changes_that_is_not_as_the_layout_says_is_refused_with_the_reason() {
    // 8 channels, the first word 0, then these groups, `used` words of the payload used and `count`
    // words of samples
    let made = |groups: &[u32], used: u32, count: u32| {
        let mut block = [0; BLOCK_WORDS];
        block[0] = 0x4C50_0148;
        for (at, group) in groups.iter().enumerate() {
            block[PAYLOAD + 1 + at / 8] |= group << (4 * (at % 8));
        }
        block[USED] = used | count << 8 | 3 << 28;
        block
    };
    let take = |mut block: Block| {
        block[CRC] = crc32(&block[..CRC]);
        let mut decoder = Decoder::new(Width::W8).reading_changes(true);
        let mut runs = 0;
        let result = decoder.take(&block, &mut |_| runs += 1);
        assert_eq!(result.is_err(), runs == 0, "a refused block gives no samples");
        assert_eq!(result.is_err(), decoder.next_sample() == 0, "and changes nothing");
        result.map(|taken| taken.samples)
    };
    // a change, a repeat, and the end
    let good = [2, 9, 4, 0, 1, 0, 0];
    assert_eq!(take(made(&good, 2, 5)), Ok(20));
    assert_eq!(take(made(&good, 2, MOST_WORDS as u32)), Ok(4 * MOST_WORDS as u64));
    // what lies past the words used is not looked at, as in the other blocks
    assert_eq!(take(made(&good, 1, 5)), Ok(20));
    // one group left at the end of the words used is no pair, and must be 0
    assert_eq!(take(made(&[0, 9, 4, 0, 9, 4, 0, 0], 2, 3)), Ok(12));
    assert_eq!(take(made(&[0, 9, 4, 0, 1, 0, 1, 0], 2, 5)), Ok(20));

    let wrong: &[(&[u32], u32, u32, &str)] = &[
        (&good, 251, 5, "more words are used"),
        (&good, 255, 5, "more words are used"),
        (&good, 2, MOST_WORDS as u32 + 1, "more words of samples than"),
        (&good, 2, 0, "do not fit the number of samples"),
        (&good, 0, 5, "do not fit the number of samples"),
        (&good, 3, 5, "end before the words used do"),
        (&good, 2, 4, "of more words than it holds"),
        (&[13, 15, 15, 9, 1], 2, 284, "of more words than it holds"),
        (&[15, 15, 15, 15, 15, 9, 1], 2, MOST_WORDS as u32, "of more words than it holds"),
        (&[0, 1], 2, 9, "one that the block does not have"),
        (&[0, 2], 2, 9, "one that the block does not have"),
        (&[0, 9, 4, 0, 2], 2, 9, "one that the block does not have"),
        (&[0, 4, 1], 2, 9, "no meaning"),
        (&[0, 7, 1], 2, 9, "no meaning"),
        // no change after a gap
        (&[3, 0, 1], 2, 9, "no meaning"),
        (&[12, 0, 0, 1], 2, 40, "no meaning"),
        (&[0, 9, 0, 1, 1], 2, 9, "has not"),
        (&[0, 3, 3, 0, 1, 0], 2, 9, "has not"),
        (&[0, 3, 1, 0, 1], 2, 9, "fewer than two"),
        (&[0, 3, 0, 0, 1], 2, 9, "fewer than two"),
        (&[2, 9, 4, 0, 0, 1], 2, 9, "follows the end"),
        (&[0, 9, 4, 0, 9, 4, 0, 9], 2, 9, "runs past the words used"),
        (&[0, 9, 4, 0, 9, 4, 3, 3], 2, 9, "names fewer than two"),
        (&[0, 9, 4, 0, 9, 4, 0, 3], 2, 9, "names fewer than two"),
        (&[0, 9, 4, 0, 1, 14, 1, 1, 1], 2, 999, "no meaning"),
        (&[0, 9, 4, 0, 3, 15, 15, 1, 1, 1, 1, 1, 1, 1, 1], 2, 9, "runs past the words used"),
    ];
    for (groups, used, count, why) in wrong {
        let Err(PackedError::Malformed(said)) = take(made(groups, *used, *count)) else {
            panic!("{groups:?}, {used} words used, {count} words: not refused");
        };
        assert!(said.contains(why), "{groups:?}, {used} words used, {count} words: {said}");
    }
    // the distance: only the width's, or 1 or 2 bits in 4 lanes
    for (code, distances) in [(0, 1 << 3), (1, 1 << 4), (2, 1 << 5), (3, 0b111u32)] {
        for distance in 0..16 {
            let mut block = made(&good, 2, 5);
            block[0] = 0x4C50_0148 | code;
            block[USED] = block[USED] & 0xFFF_FFFF | distance << 28;
            block[CRC] = crc32(&block[..CRC]);
            let mut decoder = Decoder::new(Width::from_code(code)).reading_changes(true);
            let taken = decoder.take(&block, &mut |_| ());
            assert_eq!(taken.is_ok(), distances >> distance & 1 != 0, "code {code}, distance {distance}");
        }
    }
    // runs and changes at once, and samples past the last index there is
    let mut both = made(&good, 2, 5);
    both[0] |= 4;
    assert!(matches!(take(both), Err(PackedError::Malformed(why)) if why.contains("runs and changes")));
    let mut far = made(&good, 2, 5);
    (far[FIRST_LOW], far[FIRST_HIGH]) = (u32::MAX - 18, u32::MAX);
    assert!(matches!(take(far), Err(PackedError::Malformed(why)) if why.contains("last index")));
}

#[test]
fn the_check_of_the_pattern_reads_blocks_of_changes_when_told() {
    for (width, times, period) in
        [(Width::W4, 1, Some(16)), (Width::W32, 1, Some(16)), (Width::W8, 1, None), (Width::W4, 2, None)]
    {
        let samples = 32 / width.bits();
        let sample = |index: u64| match period {
            Some(period) => period_pattern(index, period) & width.mask(),
            None => folded_pattern(index, width.mask(), times),
        };
        let words: Vec<u32> = (0..20_000u64)
            .map(|word| {
                (0..samples).fold(0, |all, place| {
                    all | sample(word * u64::from(samples) + u64::from(place)) << (width.bits() * place)
                })
            })
            .collect();
        let blocks = pack((width, times), &words, u64::MAX);
        let check = || match period {
            Some(period) => StreamCheck::with_period(width, period),
            None => StreamCheck::folded(width, times),
        };
        let mut told = check().reading_changes(true);
        for block in &blocks {
            told.take(block).unwrap();
        }
        assert_eq!(told.samples, 20_000 * u64::from(samples));
        let of_changes = blocks.iter().filter(|block| holds_changes(block)).count() as u64;
        assert_eq!((told.blocks, told.change_blocks, told.run_blocks), (blocks.len() as u64, of_changes, 0));
        assert!(of_changes > 0);
        let refused = blocks.iter().find(|block| holds_changes(block)).map(|block| check().take(block));
        assert!(matches!(refused, Some(Err(StreamWrong::Block(PackedError::Unknown { .. })))));
        // a changed line that is not the pattern's is found
        let mut wrong = words.clone();
        wrong[700] ^= 1 << 5;
        let mut told = check().reading_changes(true);
        let found = pack((width, times), &wrong, u64::MAX).iter().find_map(|block| told.take(block).err());
        assert!(matches!(found, Some(StreamWrong::Sample { .. })), "{found:?}");
    }
}

/// What the sequencer gives of `blocks` as whole words again: the words it hands over as they are,
/// and the runs of the rest put back together. Also how many blocks came each way.
fn taken_as_words(mode: (Width, u32), blocks: &[Block], ahead_of_time: bool) -> (Vec<u32>, usize, usize) {
    let mut framer = Framer::new();
    let mut frames = Vec::new();
    for block in blocks {
        framer.push(&block_to_bytes(block), &mut |frame| frames.push(frame));
    }
    let mut sequencer = Sequencer::with_start(mode.0, StartRule::FromZero).reading_changes(true);
    let (bits, mut words) = (mode.0.bits(), Vec::new());
    let (mut as_words, mut as_runs) = (0, 0);
    let mut ahead = Ahead::new();
    for frame in &frames {
        let read = match frame {
            Frame::Block(block) if ahead_of_time && holds_changes(block) => {
                ahead.read(block, mode.0);
                Some(&ahead)
            }
            _ => None,
        };
        let (before, mut runs) = (words.len(), Vec::new());
        let mut out = |item| {
            if let Item::Run(run) = item {
                runs.push(run);
            }
        };
        sequencer.frame_ahead(frame, read, &mut words, &mut out).unwrap();
        if words.len() > before {
            assert!(runs.is_empty(), "a block comes one way");
            as_words += 1;
            continue;
        }
        as_runs += 1;
        let (mut word, mut filled) = (0, 0);
        for run in runs {
            for _ in 0..run.count {
                word |= run.value << filled;
                filled += bits;
                if filled == 32 {
                    words.push(word);
                    (word, filled) = (0, 0);
                }
            }
        }
        assert_eq!(filled, 0);
    }
    (words, as_words, as_runs)
}

#[test]
fn a_block_taken_as_words_holds_what_its_runs_do() {
    for mode in MODES {
        // stretches of every kind, then blocks that stand still but for a change now and then
        let mut words = mixed(60_000, 3);
        let sparse = words_with((mode.0, mode.1), &vec![(40, 1); 600]);
        let last = words[words.len() - 1] >> (32 - mode.0.bits() / mode.1);
        let level = (0..32 / (mode.0.bits() / mode.1))
            .fold(0, |all, place| all | last << (mode.0.bits() / mode.1 * place));
        words.extend(sparse.iter().map(|word| word ^ level));
        let blocks = pack(mode, &words, u64::MAX);
        for ahead_of_time in [false, true] {
            let (got, as_words, as_runs) = taken_as_words(mode, &blocks, ahead_of_time);
            assert_eq!(got, words, "{mode:?}");
            assert!(as_words > 0 && as_runs > 0, "{mode:?}: both ways, {as_words} and {as_runs}");
        }
    }
}

#[test]
fn a_block_read_ahead_that_is_not_as_the_layout_says_gives_nothing() {
    let mode = (Width::W8, 1);
    let mut block = pack(mode, &words_with(mode, &vec![(0, 1); 2_000]), u64::MAX)
        .into_iter()
        .find(holds_changes)
        .unwrap();
    block[254] = (block[254] & !0xFF) | 251;
    block[255] = crc32(&block[..255]);
    let mut frames = Vec::new();
    Framer::new().push(&block_to_bytes(&block), &mut |frame| frames.push(frame));
    let mut ahead = Ahead::new();
    ahead.read(&block, mode.0);
    let mut sequencer = Sequencer::with_start(mode.0, StartRule::FromZero).reading_changes(true);
    let (mut words, mut refused, mut other) = (Vec::new(), 0, 0);
    sequencer
        .frame_ahead(&frames[0], Some(&ahead), &mut words, &mut |item| match item {
            Item::Refused(PackedError::Malformed(_)) => refused += 1,
            _ => other += 1,
        })
        .unwrap();
    assert_eq!((words.len(), refused, other), (0, 1, 0));
    assert_eq!(sequencer.decoder().next_sample(), 0, "the decoder did not move");
}
