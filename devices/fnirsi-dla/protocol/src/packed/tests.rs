// sample counts and indices in these tests are far below any integer's limit
#![allow(clippy::cast_possible_truncation)]

use super::*;

/// Encodes `samples` and returns the blocks.
fn encode(width: Width, samples: impl IntoIterator<Item = u32>) -> Vec<Block> {
    let mut blocks = Vec::new();
    let mut encoder = Encoder::new(width);
    for sample in samples {
        encoder.push(sample, &mut |block| blocks.push(*block));
    }
    encoder.finish(&mut |block| blocks.push(*block));
    blocks
}

/// Decodes `blocks` into samples, with what each block reported.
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

/// A signal that stands still for a while and then changes at every sample for a while.
fn mixed(width: Width, length: usize, seed: u32) -> Vec<u32> {
    let mut state = seed;
    let mut next = move || {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        state >> 8
    };
    let mut samples = Vec::with_capacity(length);
    while samples.len() < length {
        let stretch = (next() % 3000) as usize + 1;
        if next() % 3 == 0 {
            samples.extend((0..stretch).map(|_| next() & width.mask()));
        } else {
            let value = next().wrapping_mul(0x0101_0101) & width.mask();
            samples.extend(core::iter::repeat_n(value, stretch));
        }
    }
    samples.truncate(length);
    samples
}

#[test]
fn what_goes_in_comes_out_for_every_width() {
    for (width, seed) in [(Width::W4, 4), (Width::W8, 1), (Width::W16, 2), (Width::W32, 3)] {
        let samples = mixed(width, 200_000, seed);
        let blocks = encode(width, samples.iter().copied());
        let (decoded, taken) = decode(width, &blocks);
        assert_eq!(decoded.len(), samples.len(), "{width:?}");
        assert!(
            decoded.iter().enumerate().all(|(n, &(index, value))| index == n as u64 && value == samples[n])
        );
        assert!(taken.iter().all(|block| block.gap.is_none()));
        assert!(taken.iter().enumerate().all(|(n, block)| block.sequence == n as u32));
        assert_eq!(taken.iter().filter(|block| block.last).count(), 1);
        assert!(taken.last().unwrap().last);
    }
}

#[test]
fn a_signal_that_changes_at_every_sample_costs_only_the_words_around_the_samples() {
    for width in [Width::W4, Width::W8, Width::W16, Width::W32] {
        let per_block = width.plain_samples();
        let samples = (0..10 * per_block as u32).map(|n| n.wrapping_mul(0x9E37_79B9) >> 7);
        let blocks = encode(width, samples);
        // ten full plain blocks and the empty last one
        assert_eq!(blocks.len(), 11, "{width:?}");
        assert!(blocks[..10].iter().all(|block| block[0] & FLAG_RUNS == 0));
        assert_eq!(blocks[10][USED], 0);
    }
    // 250 of 256 words are samples: 2.4 % more than the samples alone
    assert_eq!(Width::W16.plain_samples(), 500);
    assert_eq!(Width::W8.plain_samples(), 1000);
    assert_eq!(Width::W4.plain_samples(), 2000);
    assert_eq!(Width::W32.plain_samples(), 250);
}

#[test]
fn a_signal_that_stands_still_takes_almost_nothing() {
    // 20 million samples of 16 channels: 40 MB as they are, two blocks packed
    let blocks = encode(Width::W16, core::iter::repeat_n(0xBEEF, 20_000_000));
    assert_eq!(blocks.len(), 2);
    let mut decoder = Decoder::new(Width::W16);
    let mut total = 0;
    for block in &blocks {
        let taken = decoder.take(block, &mut |run| assert_eq!(run.value, 0xBEEF)).unwrap();
        total += taken.samples;
    }
    assert_eq!(total, 20_000_000);
    // one token of 32 channels holds 2^32 samples
    let mut encoder = Encoder::new(Width::W32);
    let mut blocks = Vec::new();
    for _ in 0..70_000 {
        encoder.push(7, &mut |block| blocks.push(*block));
    }
    encoder.finish(&mut |block| blocks.push(*block));
    assert_eq!(blocks.len(), 1);
    assert_eq!(&blocks[0][PAYLOAD..PAYLOAD + 2], &[7, 69_999]);
}

#[test]
fn four_channels_are_code_3_with_two_thousand_samples_to_a_block_and_a_token_of_28_bits() {
    assert_eq!(Width::W4.code(), 3);
    assert_eq!(Width::from_code(3), Width::W4);
    assert_eq!((Width::W8.code(), Width::W16.code(), Width::W32.code()), (0, 1, 2));
    for code in 0..16 {
        let width = Width::from_code(code);
        assert_eq!(width.code(), code & 3, "only the two low bits are the width");
    }
    assert_eq!((Width::W4.bits(), Width::W4.mask(), Width::W4.longest_run()), (4, 0xF, 1 << 28));

    // plain: eight samples a word, the first in the lowest bits
    let blocks = encode(Width::W4, (0..2000u32).map(|n| (n * 7 + n / 3) & 0xF));
    assert_eq!(blocks[0][0] & 0xFF, 3, "code 3, plain");
    assert_eq!(blocks[0][USED], 250 | (2000 << 16));
    let samples: Vec<u32> = (0..2000u32).map(|n| (n * 7 + n / 3) & 0xF).collect();
    assert_eq!(blocks[0][PAYLOAD], (0..8).fold(0, |word, n| word | samples[n] << (4 * n)));
    let (decoded, _) = decode(Width::W4, &blocks);
    assert!(decoded.iter().all(|&(index, value)| value == samples[index as usize]));
    assert_eq!(decoded.len(), 2000);

    // runs: the value in bits 3:0, the count less one in bits 31:4; bits above the width are lost
    let blocks = encode(Width::W4, [0xA5, 0x5, 0x5, 0x3]);
    assert_eq!(blocks[0][0] & 0xFF, 3 | 4 | 8, "code 3, runs, last");
    assert_eq!(&blocks[0][PAYLOAD..PAYLOAD + 2], &[0x0000_0025, 0x0000_0003]);
    assert_eq!(blocks[0][USED], 2);
    // two tokens of the longest run and a little more: 2^28 samples and two (a block made by hand,
    // as 2^28 samples are not pushed in a test)
    let mut block = encode(Width::W4, [9])[0];
    block[PAYLOAD] = 0xFFFF_FFF9;
    block[PAYLOAD + 1] = 0x0000_0019;
    block[USED] = 2;
    block[CRC] = crc32(&block[..CRC]);
    let blocks = [block];
    let (_, taken) = decode(Width::W4, &blocks);
    assert_eq!(taken[0].samples, (1 << 28) + 2);
}

#[test]
fn a_block_of_another_width_is_refused_in_words_that_name_both() {
    let four = encode(Width::W4, [1, 2, 3]);
    let error = Decoder::new(Width::W8).take(&four[0], &mut |_| {}).unwrap_err();
    assert_eq!(error, PackedError::OtherWidth { bits: 4 });
    assert!(error.to_string().contains("4 channels"), "{error}");
}

#[test]
fn a_run_longer_than_a_token_holds_goes_on_in_the_next_token() {
    let blocks = encode(Width::W16, core::iter::repeat_n(5, 65_536 + 3));
    assert_eq!(blocks.len(), 1);
    assert_eq!(&blocks[0][PAYLOAD..PAYLOAD + 2], &[0xFFFF_0005, 0x0002_0005]);
    assert_eq!(blocks[0][USED], 2);
}

#[test]
fn a_block_of_runs_holds_at_least_what_a_plain_one_does() {
    for (width, seed) in [(Width::W4, 14), (Width::W8, 11), (Width::W16, 12), (Width::W32, 13)] {
        let samples = mixed(width, 300_000, seed);
        let (_, taken) = decode(width, &encode(width, samples));
        let (last, full) = taken.split_last().unwrap();
        assert!(last.last);
        assert!(full.iter().all(|block| block.samples >= width.plain_samples() as u64), "{width:?}");
    }
}

#[test]
fn a_lost_block_is_reported_with_its_place_and_length() {
    let samples = mixed(Width::W16, 100_000, 21);
    let mut blocks = encode(Width::W16, samples.iter().copied());
    let (_, whole) = decode(Width::W16, &blocks);
    assert!(blocks.len() > 8);
    let lost = whole[5];
    blocks.remove(5);
    let (decoded, taken) = decode(Width::W16, &blocks);
    assert_eq!(taken[5].gap, Some(Gap { at: lost.first, samples: lost.samples, blocks: 1, dropped: false }));
    assert_eq!(taken.iter().filter(|block| block.gap.is_some()).count(), 1);
    // everything outside the gap is as it was, at its own place
    assert_eq!(decoded.len() as u64, samples.len() as u64 - lost.samples);
    assert!(decoded.iter().all(|&(index, value)| value == samples[index as usize]));
}

#[test]
fn a_damaged_block_is_refused_and_shows_as_a_gap() {
    let samples = mixed(Width::W8, 50_000, 31);
    let mut blocks = encode(Width::W8, samples.iter().copied());
    blocks[2][PAYLOAD + 3] ^= 0x0000_0400;
    let mut decoder = Decoder::new(Width::W8);
    let mut gaps = Vec::new();
    let mut refused = 0;
    for block in &blocks {
        match decoder.take(block, &mut |_| {}) {
            Ok(taken) => gaps.extend(taken.gap),
            Err(error) => {
                assert!(matches!(error, PackedError::Damaged { .. }), "{error}");
                assert!(error.to_string().contains("damaged"), "{error}");
                refused += 1;
            }
        }
    }
    assert_eq!(refused, 1);
    assert_eq!(gaps.len(), 1);
    assert_eq!(gaps[0].blocks, 1);
    assert!(gaps[0].samples >= Width::W8.plain_samples() as u64);
}

#[test]
fn samples_the_analyser_dropped_are_marked_and_counted() {
    let mut blocks = Vec::new();
    let mut encoder = Encoder::new(Width::W16);
    for sample in 0..700 {
        encoder.push(sample, &mut |block| blocks.push(*block));
    }
    encoder.drop_samples(123_456, &mut |block| blocks.push(*block));
    encoder.drop_samples(0, &mut |block| blocks.push(*block));
    for sample in 0..10 {
        encoder.push(sample, &mut |block| blocks.push(*block));
    }
    encoder.finish(&mut |block| blocks.push(*block));
    let (decoded, taken) = decode(Width::W16, &blocks);
    assert_eq!(taken.len(), 3);
    assert_eq!(taken[2].gap, Some(Gap { at: 700, samples: 123_456, blocks: 0, dropped: true }));
    assert_eq!(decoded.len(), 710);
    assert_eq!(decoded[700], (700 + 123_456, 0));
    assert_eq!(taken[1].gap, None);
}

#[test]
fn a_flush_sends_the_block_in_work_and_the_next_goes_on_from_there() {
    let mut blocks = Vec::new();
    let mut encoder = Encoder::new(Width::W32);
    encoder.flush(&mut |block| blocks.push(*block));
    assert!(blocks.is_empty(), "nothing in work, nothing sent");
    // lines that stand still: one run, sent by each flush
    for round in 0..3u32 {
        for _ in 0..1000 {
            encoder.push(0xAAAA_0000 | round, &mut |block| blocks.push(*block));
        }
        encoder.flush(&mut |block| blocks.push(*block));
        encoder.flush(&mut |block| blocks.push(*block));
    }
    assert_eq!(blocks.len(), 3, "a second flush with nothing new sends nothing");
    for sample in 0..300 {
        encoder.push(sample, &mut |block| blocks.push(*block));
    }
    encoder.finish(&mut |block| blocks.push(*block));
    let (decoded, taken) = decode(Width::W32, &blocks);
    assert!(taken.iter().all(|report| report.gap.is_none()), "a flush is not a gap");
    assert_eq!(decoded.len(), 3300);
    assert_eq!(decoded[999], (999, 0xAAAA_0000));
    assert_eq!(decoded[1000], (1000, 0xAAAA_0001));
    assert_eq!(decoded[3299], (3299, 299));
}

#[test]
fn a_capture_with_a_trigger_begins_at_its_window_and_marks_the_trigger_sample() {
    let mut blocks = Vec::new();
    let mut encoder = Encoder::new(Width::W32);
    encoder.skip(5000, &mut |block| blocks.push(*block));
    for index in 5000..6000u32 {
        encoder.push(index / 100, &mut |block| blocks.push(*block));
    }
    encoder.trigger(&mut |block| blocks.push(*block));
    for index in 6000..9000u32 {
        encoder.push(index / 100, &mut |block| blocks.push(*block));
    }
    encoder.finish(&mut |block| blocks.push(*block));
    let (decoded, taken) = decode(Width::W32, &blocks);
    assert_eq!(decoded.first(), Some(&(5000, 50)), "the window begins at its first sample");
    assert_eq!(decoded.len(), 4000);
    assert!(taken.iter().all(|report| report.gap.is_none()), "a window's start is not a gap");
    let triggered: Vec<u64> =
        taken.iter().filter(|report| report.trigger).map(|report| report.first).collect();
    assert_eq!(triggered, [6000], "one block, and it starts at the trigger's sample");
    assert_eq!(decoded[1000], (6000, 60));
}

#[test]
fn blocks_that_are_not_as_the_layout_says_are_refused() {
    let blocks = encode(Width::W16, [1, 1, 2]);
    let good = blocks[0];
    let take = |block: &Block| Decoder::new(Width::W16).take(block, &mut |_| {});
    let sealed = |mut block: Block| {
        block[CRC] = crc32(&block[..CRC]);
        block
    };
    assert!(take(&good).is_ok());

    let mut other = good;
    other[0] ^= 1 << 16;
    assert_eq!(take(&other), Err(PackedError::NotABlock { word: other[0] }));
    let mut version = good;
    version[0] ^= 3 << 8;
    assert!(matches!(take(&sealed(version)), Err(PackedError::NotABlock { .. })));

    assert_eq!(Decoder::new(Width::W8).take(&good, &mut |_| {}), Err(PackedError::OtherWidth { bits: 16 }));

    // a flag of a later layout is refused with words that say what to do
    let mut flag = good;
    flag[0] |= 1 << 7;
    let error = take(&sealed(flag)).unwrap_err();
    assert_eq!(error, PackedError::Unknown { flags: 0x80 });
    assert!(error.to_string().contains("Update Logica"), "{error}");
    let mut used = good;
    used[USED] = 251;
    assert!(matches!(take(&sealed(used)), Err(PackedError::Malformed(_))));
    // The capture's first block may begin anywhere (a trigger's window); a later one may not.
    let mut later = good;
    later[FIRST_LOW] = 9;
    assert_eq!(take(&sealed(later)).unwrap().first, 9);
    let mut decoder = Decoder::new(Width::W16);
    let mut open = good;
    open[0] &= !FLAG_LAST;
    let first = decoder.take(&sealed(open), &mut |_| {}).unwrap();
    let mut next = good;
    next[SEQUENCE] = 1;
    next[FIRST_LOW] = u32::try_from(first.samples).unwrap() + 9;
    let error = decoder.take(&sealed(next), &mut |_| {}).unwrap_err();
    assert!(error.to_string().contains("nothing says why"), "{error}");

    // half a run of 32 channels
    let mut half = encode(Width::W32, [1, 2])[0];
    half[USED] = 3;
    assert!(matches!(
        Decoder::new(Width::W32).take(&sealed(half), &mut |_| {}),
        Err(PackedError::Malformed(_))
    ));

    // a plain block whose words do not fit its samples
    let plain = encode(Width::W8, (0..1000).map(|n| n * 7))[0];
    assert_eq!(plain[0] & FLAG_RUNS, 0);
    let mut short = plain;
    short[USED] -= 1;
    assert!(matches!(
        Decoder::new(Width::W8).take(&sealed(short), &mut |_| {}),
        Err(PackedError::Malformed(_))
    ));
}

#[test]
fn a_block_that_comes_again_or_after_the_last_is_refused() {
    let blocks = encode(Width::W16, mixed(Width::W16, 50_000, 41));
    assert!(blocks.len() >= 3);
    let mut decoder = Decoder::new(Width::W16);
    decoder.take(&blocks[0], &mut |_| {}).unwrap();
    decoder.take(&blocks[1], &mut |_| {}).unwrap();
    assert_eq!(decoder.take(&blocks[1], &mut |_| {}), Err(PackedError::OutOfOrder { expected: 2, found: 1 }));
    assert_eq!(decoder.next_sample(), u64::from(blocks[2][FIRST_LOW]));
    for block in &blocks[2..] {
        decoder.take(block, &mut |_| {}).unwrap();
    }
    assert_eq!(decoder.take(&blocks[0], &mut |_| {}), Err(PackedError::Ended));
}

#[test]
fn a_block_is_the_same_as_bytes_and_as_words() {
    let block = encode(Width::W16, [0x1234, 0x1234, 0xABCD])[0];
    let bytes = block_to_bytes(&block);
    assert_eq!(&bytes[..4], &[0x0D, 0x01, 0x50, 0x4C], "the last block, runs of 16 channels; version 1; LP");
    assert_eq!(block_from_bytes(&bytes), block);
    // the checksum is the one of zip: of the bytes "1234" it is 0x9BE3E0A3
    assert_eq!(crc32(&[]), 0);
    assert_eq!(crc32(&[0x3433_3231]), 0x9BE3_E0A3);
}

#[test]
fn the_checksum_a_word_at_a_time_is_the_one_a_byte_at_a_time() {
    let words: Vec<u32> = (0..1_000u32).map(|n| n.wrapping_mul(0x9E37_79B9) ^ (n << 3)).collect();
    for length in [1, 2, 3, 7, 255, 1_000] {
        let bytes: Vec<u8> = words[..length].iter().flat_map(|word| word.to_le_bytes()).collect();
        assert_eq!(crc32(&words[..length]), crate::boot::crc32(&bytes), "{length} words");
    }
}

#[test]
fn an_empty_capture_is_one_empty_last_block() {
    let blocks = encode(Width::W8, []);
    assert_eq!(blocks.len(), 1);
    let (decoded, taken) = decode(Width::W8, &blocks);
    assert!(decoded.is_empty());
    assert_eq!(
        taken,
        [Taken {
            sequence: 0,
            first: 0,
            samples: 0,
            gap: None,
            last: true,
            trigger: false,
            start: Start::Known(0)
        }]
    );
}

#[test]
fn a_last_plain_sample_that_does_not_fit_the_runs_makes_the_block_plain() {
    // 250 runs fill the runs exactly with 499 samples; the 500th starts a run too many
    let mut samples: Vec<u32> = (0..499).map(|place| place * 250 / 499 + 1).collect();
    assert_eq!(samples.iter().collect::<std::collections::BTreeSet<_>>().len(), 250);
    samples.push(0);
    let blocks = encode(Width::W16, samples.iter().copied());
    assert_eq!(blocks.len(), 2);
    assert_eq!(blocks[0][0] & FLAG_RUNS, 0, "plain");
    assert_eq!(blocks[0][USED], 250 | (500 << 16));
    // one sample fewer, and the same samples are runs
    let blocks = encode(Width::W16, samples[..499].iter().copied());
    assert_eq!(blocks.len(), 1);
    assert_eq!(blocks[0][0] & FLAG_RUNS, FLAG_RUNS);
    assert_eq!(blocks[0][USED], 250);
}

#[test]
fn the_stream_pattern_stands_still_and_changes_in_turn() {
    assert_eq!(stream_pattern(0), 0);
    assert_eq!(stream_pattern(1_023), 0);
    assert_eq!(stream_pattern(1_024), 1_024);
    assert_eq!(stream_pattern(2_047), 2_047);
    assert_eq!(stream_pattern(2_048), 2_048);
    assert_eq!(stream_pattern(3_000), 2_048);
    assert_eq!(stream_pattern((1 << 32) + 1_500), 1_500, "the design keeps 32 bits");
}

#[test]
fn the_stream_check_takes_the_pattern_with_drops_and_lost_blocks() {
    let mut blocks = Vec::new();
    let mut encoder = Encoder::new(Width::W32);
    let mut index = 0u64;
    for round in 0..6 {
        for _ in 0..1_500 {
            encoder.push(stream_pattern(index), &mut |block| blocks.push(*block));
            index += 1;
        }
        // samples dropped by the analyser
        encoder.drop_samples(100 + round, &mut |block| blocks.push(*block));
        index += 100 + round;
    }
    encoder.finish(&mut |block| blocks.push(*block));

    let mut check = StreamCheck::new();
    for block in &blocks {
        check.take(block).unwrap();
    }
    assert_eq!(check.blocks, blocks.len() as u64);
    assert!(check.run_blocks > 0 && check.run_blocks < check.blocks, "both kinds of block");
    assert_eq!(check.samples, 9_000);
    assert_eq!(check.dropped, 6 * 100 + 15, "the last block says so of the last drop too");
    assert_eq!(check.lost_blocks, 0);

    // one block missing on the way: the check goes on
    let mut check = StreamCheck::new();
    for (place, block) in blocks.iter().enumerate() {
        if place != 3 {
            check.take(block).unwrap();
        }
    }
    assert_eq!(check.lost_blocks, 1);

    // a sample that is not the pattern's
    let mut wrong = Encoder::new(Width::W32);
    let mut bad = Vec::new();
    for index in 0..300 {
        let sample = if index == 1_100 - 1_000 { 7 } else { stream_pattern(index) };
        wrong.push(sample, &mut |block| bad.push(*block));
    }
    wrong.finish(&mut |block| bad.push(*block));
    let found = bad.iter().map(|block| StreamCheck::new().take(block)).find_map(Result::err);
    assert_eq!(found, Some(StreamWrong::Sample { index: 100, found: 7, expected: 0 }));

    // 16 channels: the pattern's low 16 bits, and a wrong bit among them is found
    let mut narrow = Encoder::new(Width::W16);
    let mut blocks = Vec::new();
    for index in 0..5_000u64 {
        let mut sample = stream_pattern(index) & 0xFFFF;
        if index == 4_321 {
            sample ^= 0x8000;
        }
        narrow.push(sample, &mut |block| blocks.push(*block));
    }
    narrow.finish(&mut |block| blocks.push(*block));
    let mut check = StreamCheck::with_width(Width::W16);
    let found = blocks.iter().map(|block| check.take(block)).find_map(Result::err);
    assert_eq!(
        found,
        Some(StreamWrong::Sample {
            index: 4_321,
            found: (stream_pattern(4_321) & 0xFFFF) ^ 0x8000,
            expected: stream_pattern(4_321) & 0xFFFF
        })
    );
    assert!(StreamCheck::new().take(&blocks[0]).is_err(), "a check of 32 channels refuses blocks of 16");
}

/// The fast design's folded modes (`fpga::fast_fold`): 2 channels as two sample times in each
/// 4-lane sample, 1 channel as four, the pattern counted in sample times.
#[test]
fn the_stream_check_takes_the_pattern_folded() {
    for (times, lines) in [(2u32, 2u32), (4, 1)] {
        let lane_mask = (1u32 << lines) - 1;
        let fold = |index: u64| {
            (0..times).fold(0u32, |value, time| {
                value
                    | (stream_pattern(index * u64::from(times) + u64::from(time)) & lane_mask)
                        << (time * lines)
            })
        };
        let mut encoder = Encoder::new(Width::W4);
        let mut blocks = Vec::new();
        for index in 0..5_000u64 {
            encoder.push(fold(index), &mut |block| blocks.push(*block));
        }
        encoder.drop_samples(2_000, &mut |block| blocks.push(*block));
        for index in 7_000..9_000u64 {
            encoder.push(fold(index), &mut |block| blocks.push(*block));
        }
        encoder.finish(&mut |block| blocks.push(*block));
        let mut check = StreamCheck::folded(Width::W4, times);
        for block in &blocks {
            check.take(block).unwrap();
        }
        assert_eq!(check.samples, 7_000, "{times} times: block samples");
        assert_eq!(check.dropped, 2_000);
        assert_eq!(folded_pattern(0, 0xF, times), fold(0));
        assert_eq!(folded_pattern(4_321, 0xF, times), fold(4_321));

        // a fold that begins at a sample time inside a block sample, as a triggered capture may
        let from = 3_001u64;
        let mut encoder = Encoder::new(Width::W4);
        let mut later = Vec::new();
        for index in 0..3_000u64 {
            let sample = (0..times).fold(0u32, |value, time| {
                let at = from + index * u64::from(times) + u64::from(time);
                value | (stream_pattern(at) & lane_mask) << (time * lines)
            });
            encoder.push(sample, &mut |block| later.push(*block));
        }
        encoder.finish(&mut |block| later.push(*block));
        let mut check = StreamCheck::folded(Width::W4, times).from_sample(from);
        for block in &later {
            check.take(block).unwrap();
        }
        assert_eq!(check.samples, 3_000);
        let found = later
            .iter()
            .map(|block| StreamCheck::folded(Width::W4, times).from_sample(from + 1).take(block))
            .find_map(Result::err);
        assert!(matches!(found, Some(StreamWrong::Sample { .. })), "{times} times, a sample time off");

        // the same blocks unfolded are not the pattern: the fold is read
        let found =
            blocks.iter().map(|block| StreamCheck::with_width(Width::W4).take(block)).find_map(Result::err);
        assert!(matches!(found, Some(StreamWrong::Sample { .. })), "{times} times");

        // a wrong sample time in a block sample
        let mut wrong = Encoder::new(Width::W4);
        let mut bad = Vec::new();
        for index in 0..3_000u64 {
            let mut sample = fold(index);
            if index == 2_345 {
                sample ^= 1 << lines; // the second sample time's first channel
            }
            wrong.push(sample, &mut |block| bad.push(*block));
        }
        wrong.finish(&mut |block| bad.push(*block));
        let mut check = StreamCheck::folded(Width::W4, times);
        let found = bad.iter().map(|block| check.take(block)).find_map(Result::err);
        assert_eq!(
            found,
            Some(StreamWrong::Sample {
                index: 2_345,
                found: fold(2_345) ^ 1 << lines,
                expected: fold(2_345)
            })
        );
    }
    // not folded: as with_width
    assert_eq!(folded_pattern(4_321, 0xFF, 1), stream_pattern(4_321) & 0xFF);
    assert_eq!(folded_pattern(4_321, u32::MAX, 3), stream_pattern(4_321), "3 times is 1");
}

/// A block with a valid checksum whose samples would run past the last index (found by
/// `tests/stream_fuzz.rs`, seed 641) is refused with a reason, not added up with overflow.
#[test]
fn samples_that_run_past_the_last_index_are_refused() {
    for width in [Width::W4, Width::W8, Width::W16, Width::W32] {
        let mut blocks = encode(width, [1, 1, 2]);
        let block = &mut blocks[0];
        block[2] = u32::MAX;
        block[3] = u32::MAX;
        block[255] = crc32(&block[..255]);
        let mut decoder = Decoder::new(width);
        let error =
            decoder.take(block, &mut |_| panic!("nothing is handed on from a refused block")).unwrap_err();
        assert!(matches!(error, PackedError::Malformed(why) if why.contains("last index")), "{error:?}");
        // and the decoder is as before
        assert_eq!(decoder.next_sample(), 0);
    }
}

// ------------------------------------------------------------------ the reader

/// Blocks of a signal that changes at every sample: 1,000 samples of 8 channels in each.
fn busy(blocks: usize) -> Vec<Block> {
    encode(Width::W8, (0..blocks as u32 * 1000 - 1).map(|n| n & 0xFF))
}

fn bytes_of(blocks: &[Block]) -> Vec<u8> {
    blocks.iter().flat_map(block_to_bytes).collect()
}

/// What a reader found of `pieces`: the blocks taken, the bytes skipped and the blocks refused.
#[derive(Default, Debug)]
struct Read {
    taken: Vec<Taken>,
    skipped: Vec<u64>,
    refused: Vec<PackedError>,
    samples: u64,
}

fn read(reader: &mut Reader, pieces: &[&[u8]]) -> (Read, Result<(), ReadError>) {
    let mut found = Read::default();
    let mut result = Ok(());
    for piece in pieces {
        result = reader.push(piece, &mut |item| match item {
            Item::Run(run) => found.samples += run.count,
            Item::Block(taken) => found.taken.push(taken),
            Item::Refused(error) => found.refused.push(error),
            Item::Skipped { bytes } => found.skipped.push(bytes),
            Item::About(about) => panic!("nothing asked for {about:?}"),
        });
        if result.is_err() {
            break;
        }
    }
    (found, result)
}

#[test]
fn a_block_cut_between_two_pieces_is_joined() {
    let blocks = busy(6);
    let bytes = bytes_of(&blocks);
    for cut in [1, 3, 4, 1000, 1023, 1024, 1025, 2500, 3 * 1024 + 7] {
        let mut reader = Reader::new(Width::W8);
        let (found, result) = read(&mut reader, &[&bytes[..cut], &bytes[cut..]]);
        assert_eq!(result, Ok(()));
        assert_eq!(found.taken.len(), 6, "cut at {cut}");
        assert!(found.taken.iter().all(|taken| taken.gap.is_none()));
        assert!(found.skipped.is_empty() && found.refused.is_empty());
        assert_eq!(found.samples, 5_999);
        assert_eq!(reader.held(), 0);
    }
    // a byte at a time
    let mut reader = Reader::new(Width::W8);
    let singles: Vec<&[u8]> = bytes.chunks(1).collect();
    let (found, result) = read(&mut reader, &singles);
    assert_eq!((result, found.taken.len(), found.samples), (Ok(()), 6, 5_999));
}

#[test]
fn garbage_of_any_length_between_blocks_is_skipped_and_the_blocks_after_it_are_taken() {
    let blocks = busy(6);
    for garbage in [1usize, 2, 3, 4, 5, 100, 1000, 1023, 1025, 2047, 3000] {
        let mut bytes = bytes_of(&blocks[..3]);
        bytes.extend((0..garbage).map(|n| (n * 7 + 1) as u8));
        bytes.extend(bytes_of(&blocks[3..]));
        let mut reader = Reader::new(Width::W8);
        // in pieces of 1,500 bytes, so that the cuts fall anywhere
        let pieces: Vec<&[u8]> = bytes.chunks(1500).collect();
        let (found, result) = read(&mut reader, &pieces);
        assert_eq!(result, Ok(()), "{garbage}");
        assert_eq!(found.taken.len(), 6, "garbage of {garbage}");
        assert_eq!(found.skipped.iter().sum::<u64>(), garbage as u64);
        assert!(found.taken.iter().all(|taken| taken.gap.is_none()), "no block was lost");
        assert_eq!(found.samples, 5_999);
    }
}

#[test]
fn a_damaged_block_in_the_middle_is_a_gap_by_its_number_and_reading_goes_on() {
    let blocks = busy(8);
    for damage in [0usize, 1, 3, 100, 255] {
        let mut damaged = blocks.clone();
        damaged[3][damage] ^= 0x0000_0100;
        let mut reader = Reader::new(Width::W8);
        let bytes = bytes_of(&damaged);
        let (found, result) = read(&mut reader, &[&bytes]);
        assert_eq!(result, Ok(()));
        let sequences: Vec<u32> = found.taken.iter().map(|taken| taken.sequence).collect();
        assert_eq!(sequences, [0, 1, 2, 4, 5, 6, 7], "word {damage}");
        let gap = found.taken[3].gap.unwrap();
        assert_eq!((gap.at, gap.samples, gap.blocks), (3_000, 1_000, 1));
        assert_eq!(found.skipped, [1024], "the damaged block was passed over");
    }
}

#[test]
fn a_mark_inside_the_payload_that_fails_its_checksum_is_not_a_block() {
    let blocks = busy(6);
    // a block's worth of bytes that begin like a block, in the middle of garbage and in the
    // middle of a damaged block
    let mut fake = [0u8; 300];
    fake[100..104].copy_from_slice(&((MAGIC << 16) | (VERSION << 8)).to_le_bytes());
    let mut bytes = bytes_of(&blocks[..2]);
    bytes.extend_from_slice(&fake);
    bytes.extend(bytes_of(&blocks[2..]));
    let mut damaged = blocks.clone();
    damaged[4][50] = (MAGIC << 16) | (VERSION << 8) | 0x01;
    let mut more = bytes_of(&damaged[..2]);
    more.extend_from_slice(&fake);
    more.extend(bytes_of(&damaged[2..]));
    for bytes in [bytes, more] {
        let mut reader = Reader::new(Width::W8);
        let pieces: Vec<&[u8]> = bytes.chunks(777).collect();
        let (found, result) = read(&mut reader, &pieces);
        assert_eq!(result, Ok(()));
        assert!(found.taken.iter().all(|taken| taken.samples >= 999), "only real blocks were taken");
        assert!(found.taken.len() >= 5);
        assert!(found.taken.iter().map(|taken| taken.sequence).is_sorted());
    }
}

#[test]
fn a_whole_block_that_the_decoder_refuses_is_passed_over_as_one_block() {
    let blocks = busy(5);
    let mut arrived = blocks.clone();
    arrived.insert(3, blocks[1]);
    let mut reader = Reader::new(Width::W8);
    let (found, result) = read(&mut reader, &[&bytes_of(&arrived)]);
    assert_eq!(result, Ok(()));
    assert_eq!(found.taken.len(), 5);
    assert!(matches!(found.refused.as_slice(), [PackedError::OutOfOrder { .. }]));
    assert!(found.skipped.is_empty());
}

#[test]
fn what_never_became_a_block_is_said_at_the_end() {
    let blocks = busy(2);
    let mut bytes = bytes_of(&blocks);
    bytes.extend_from_slice(&[1, 2, 3, 4, 5]);
    let mut reader = Reader::new(Width::W8);
    let (found, _) = read(&mut reader, &[&bytes]);
    assert_eq!((found.taken.len(), reader.held()), (2, 5));
    let mut said = Vec::new();
    reader.finish(&mut |item| said.push(item));
    assert_eq!(said, [Item::Skipped { bytes: 5 }]);
}

#[test]
fn a_stream_with_no_block_in_a_megabyte_ends_reading_and_stays_ended() {
    let mut reader = Reader::new(Width::W8);
    let junk = [0x55u8; 4096];
    let mut result = Ok(());
    let mut pushed = 0u64;
    while result.is_ok() && pushed < 4 * MOST_UNREAD_IN_A_ROW {
        result = reader.push(&junk, &mut |_| panic!("nothing in it is a block"));
        pushed += junk.len() as u64;
    }
    assert!(matches!(result, Err(ReadError::NoBlockFor { .. })), "{result:?}");
    assert!(pushed <= MOST_UNREAD_IN_A_ROW + 2 * junk.len() as u64, "it stopped soon after the limit");
    assert_eq!(reader.push(&bytes_of(&busy(1)), &mut |_| panic!("it stays ended")), result);
    assert!(result.unwrap_err().to_string().contains("in a row"));
}

#[test]
fn too_many_separate_stretches_end_reading() {
    let count = MOST_STRETCHES as usize + 10;
    let blocks = busy(count);
    let mut bytes = Vec::new();
    for block in &blocks {
        bytes.extend_from_slice(&block_to_bytes(block));
        bytes.push(0xEE);
    }
    let mut reader = Reader::new(Width::W8);
    let (found, result) = read(&mut reader, &[&bytes]);
    assert!(matches!(result, Err(ReadError::TooManyStretches { .. })), "{result:?}");
    assert!(found.taken.len() > 1000, "the blocks before the limit were taken");
}

// ------------------------------------------------------------------ where the capture begins

/// A capture with a trigger: `before` samples before the trigger's, `after` samples from it on,
/// beginning at index `start`. Returns the blocks and the trigger's index.
fn triggered(start: u64, before: u64, after: u64) -> (Vec<Block>, u64) {
    let mut blocks = Vec::new();
    let mut encoder = Encoder::new(Width::W8);
    encoder.skip(start, &mut |b| blocks.push(*b));
    for n in 0..before {
        encoder.push((n & 0xFF) as u32, &mut |b| blocks.push(*b));
    }
    encoder.trigger(&mut |b| blocks.push(*b));
    for n in 0..after {
        encoder.push((n & 0xFF) as u32, &mut |b| blocks.push(*b));
    }
    encoder.finish(&mut |b| blocks.push(*b));
    (blocks, start + before)
}

/// What a decoder with `rule` says of the blocks `kept`, one at a time.
fn starts(rule: StartRule, blocks: &[Block], kept: &[usize]) -> Vec<Taken> {
    let mut decoder = Decoder::with_start(Width::W8, rule);
    kept.iter().map(|&n| decoder.take(&blocks[n], &mut |_| {}).unwrap()).collect()
}

#[test]
fn block_0_says_where_the_capture_begins_whatever_the_rule() {
    let (blocks, _) = triggered(50_000, 600, 5_000);
    for rule in [StartRule::FromZero, StartRule::BeforeTrigger(600)] {
        let taken = starts(rule, &blocks, &[0, 1, 2]);
        assert!(taken.iter().all(|t| t.start == Start::Known(50_000)));
        assert_eq!(taken[0].gap, None);
    }
}

#[test]
fn without_a_trigger_a_capture_lost_from_block_0_begins_at_0_and_the_gap_is_from_0() {
    let blocks = encode(Width::W8, (0..10_000u32).map(|n| n & 0xFF));
    let taken = starts(StartRule::FromZero, &blocks, &[2, 3]);
    assert_eq!(taken[0].start, Start::Known(0));
    assert_eq!(taken[0].gap, Some(Gap { at: 0, samples: 2_000, blocks: 2, dropped: false }));
    assert_eq!(taken[1].gap, None);
}

#[test]
fn with_a_trigger_the_start_is_the_trigger_blocks_index_less_the_window_asked_for() {
    // 2,500 samples before the trigger: three blocks before the trigger's, which is the fourth
    let (blocks, at) = triggered(7_000, 2_500, 3_000);
    let trigger_block = blocks.iter().position(|b| b[0] & 0x20 != 0).unwrap();
    assert!(trigger_block >= 2);
    let rule = StartRule::BeforeTrigger(2_500);
    // block 0 and the blocks up to the trigger's are lost
    let taken = starts(rule, &blocks, &[trigger_block, trigger_block + 1]);
    assert!(taken[0].trigger);
    assert_eq!(taken[0].first, at);
    assert_eq!(taken[0].start, Start::Known(7_000));
    let gap = taken[0].gap.unwrap();
    assert_eq!((gap.at, gap.samples), (7_000, 2_500), "the whole window is missing, from its start");
    assert_eq!(gap.blocks as usize, trigger_block);
}

#[test]
fn blocks_before_the_trigger_wait_for_the_start_and_it_is_known_once_the_trigger_block_comes() {
    let (blocks, at) = triggered(7_000, 2_500, 3_000);
    let trigger_block = blocks.iter().position(|b| b[0] & 0x20 != 0).unwrap();
    // block 0 is lost; the one after it, before the trigger, comes, and then the trigger's
    let taken = starts(StartRule::BeforeTrigger(2_500), &blocks, &[1, trigger_block]);
    assert_eq!(taken[0].start, Start::Pending);
    assert_eq!(taken[0].gap, None, "nothing yet says where the capture began");
    assert_eq!(taken[1].start, Start::Known(at - 2_500));
    assert_eq!(taken[1].gap.map(|g| g.blocks as usize), Some(trigger_block - 2), "blocks between are lost");
}

#[test]
fn with_the_trigger_block_lost_too_the_start_is_not_known_and_not_guessed() {
    let (blocks, _) = triggered(7_000, 2_500, 30_000);
    let trigger_block = blocks.iter().position(|b| b[0] & 0x20 != 0).unwrap();
    // block 0 and the trigger's block are lost: what comes after is more than a window holds
    let kept: Vec<usize> = (trigger_block + 1..blocks.len()).collect();
    let taken = starts(StartRule::BeforeTrigger(2_500), &blocks, &kept);
    assert!(taken.iter().all(|t| t.start != Start::Known(0)));
    assert_eq!(taken.last().unwrap().start, Start::Unknown);
    assert_eq!(taken[0].gap, None, "no place is given to what is missing before the first block");
    // and it stays so, even if a trigger flag came afterwards
    let mut decoder = Decoder::with_start(Width::W8, StartRule::BeforeTrigger(2_500));
    for &n in &kept {
        decoder.take(&blocks[n], &mut |_| {}).unwrap();
    }
    assert_eq!(decoder.start(), Start::Unknown);
}

#[test]
fn a_block_taken_as_checked_gives_the_same_runs_taken_and_state_as_one_that_is_checked_here() {
    for (width, seed) in [(Width::W4, 4), (Width::W8, 1), (Width::W16, 2), (Width::W32, 3)] {
        let blocks = encode(width, mixed(width, 60_000, seed));
        let (mut checked, mut plain) = (Decoder::new(width), Decoder::new(width));
        for block in &blocks {
            let (mut a, mut b) = (Vec::new(), Vec::new());
            let one = plain.take(block, &mut |run| a.push(run));
            let two = checked.take_checked(block, &mut |run| b.push(run));
            assert_eq!(one, two, "{width:?}");
            assert_eq!(a, b, "{width:?}");
            assert_eq!(plain.next_sample(), checked.next_sample());
        }
        // a block after the capture's last one is refused on either path
        let last = blocks.last().unwrap();
        assert_eq!(checked.take_checked(last, &mut |_| {}), Err(PackedError::Ended));
    }
}
