// sample counts and indices in these tests are far below any integer's limit
#![allow(clippy::cast_possible_truncation)]

use super::super::{
    Encoder, Gap, Item, Reader, Start, StartRule, Taken, Width, block_to_bytes, holds_changes,
};
use super::*;

const NONCE: u16 = 0xA55A;

const WAITING: About = About {
    number: 2,
    sampled: 0x1234_5678,
    hold: Hold::Waiting,
    steps: 1,
    matches_left: 250,
    nonce: NONCE,
    sixteenths: 7,
    held: 12,
    first_block: 0,
};

const FIRED: About = About {
    number: 5,
    sampled: 0x1_89AB_CDEF,
    hold: Hold::Fired { at: 0x1_89AB_C123 },
    steps: 3,
    matches_left: 0,
    nonce: NONCE,
    sixteenths: 16,
    held: 393_216,
    first_block: 0x8000_0001,
};

/// `block` with another word, and the checksum that fits it.
fn with(block: &Block, at: usize, word: u32) -> Block {
    let mut block = *block;
    block[at] = word;
    block[CRC] = crc32(&block[..CRC]);
    block
}

/// The blocks of packed-stream.md, whose checksums were worked out by another program.
#[test]
fn the_blocks_are_the_words_of_the_document() {
    for (about, words, crc) in [
        (WAITING, [0x4C50_0144, 2, 0x1234_5678, 0, 0x00FA_0101, 0x0007_A55A, 12, 0, 0, 0], 0xD16D_2903),
        (
            FIRED,
            [0x4C50_0144, 5, 0x89AB_CDEF, 1, 0x0302, 0x0010_A55A, 0x0006_0000, 0x8000_0001, 0x89AB_C123, 1],
            0x2C27_4047,
        ),
    ] {
        let block = about.block();
        assert_eq!(block[..10], words);
        assert!(block[10..USED].iter().all(|&word| word == 0));
        assert_eq!(block[USED..], [6, crc]);
        assert!(is_about(&block) && !holds_changes(&block));
        assert_eq!(About::read(&block), Ok(about));
    }
}

#[test]
fn a_block_about_the_capture_that_is_not_as_the_document_says_is_refused() {
    let block = FIRED.block();
    let read = |at, word| About::read(&with(&block, at, word));
    for flag in [1, 1 << 3, 1 << 4, 1 << 5, 1 << 7] {
        assert_eq!(read(0, block[0] | flag), Err(PackedError::Unknown { flags: flag }));
    }
    for (at, word) in
        [(4, 0x0300), (4, 17 << 8 | 2), (5, 17 << 16), (USED, 5), (USED, 251), (USED, 1 << 16 | 6)]
    {
        assert!(matches!(read(at, word), Err(PackedError::Malformed(_))), "word {at}: {word:#x}");
    }
    // what a later design may add is not looked at
    let mut later = with(&block, 4, block[4] | 0xFF00_E0FC);
    later[5] |= 0xFFE0_0000;
    later[10] = 77;
    assert_eq!(About::read(&with(&later, USED, 7)), Ok(FIRED));
    // one that does not fire has no sample, whatever its words say
    assert_eq!(About::read(&with(&block, 4, 3)).map(|about| about.hold), Ok(Hold::Stopped));
}

/// What a Logica from before does, and one whose start did not ask.
#[test]
fn a_reader_that_did_not_ask_refuses_the_block_and_goes_on() {
    for changes in [false, true] {
        let mut reader = Reader::new(Width::W8).reading_changes(changes);
        let (mut refused, mut taken) = (Vec::new(), Vec::new());
        let mut samples = Encoder::new(Width::W8);
        let mut blocks = vec![FIRED.block()];
        samples.push(7, &mut |block| blocks.push(*block));
        samples.finish(&mut |block| blocks.push(*block));
        for block in &blocks {
            reader
                .push(&block_to_bytes(block), &mut |item| match item {
                    Item::Refused(error) => refused.push(error),
                    Item::Block(block) => taken.push(block),
                    Item::Run(_) => {}
                    other => panic!("{other:?}"),
                })
                .unwrap();
        }
        assert_eq!(taken.len(), 1, "the block of samples behind it is read as ever");
        match refused[..] {
            [PackedError::Unknown { flags: 0x40 }] => assert!(!changes),
            [PackedError::Malformed(why)] => assert!(changes && why.contains("runs and changes"), "{why}"),
            _ => panic!("{refused:?}"),
        }
    }
}

/// A capture of `count` blocks of 1,000 samples each, numbered from `from` on, the first sample's index
/// `from * 1000`. Each but the last is plain.
fn blocks(from: u32, count: u32) -> Vec<Block> {
    let mut blocks = Vec::new();
    let mut encoder = Encoder::new(Width::W8);
    for sample in 0..count * 1_000 {
        encoder.push(sample, &mut |block| blocks.push(*block));
    }
    encoder.finish(&mut |block| blocks.push(*block));
    for block in &mut blocks {
        block[SEQUENCE] = block[SEQUENCE].wrapping_add(from);
        let first = u64::from(block[FIRST_LOW]) + u64::from(from) * 1_000;
        (block[FIRST_LOW], block[FIRST_HIGH]) = (first as u32, (first >> 32) as u32);
        block[CRC] = crc32(&block[..CRC]);
    }
    blocks
}

/// What a reader that asked with [`NONCE`] makes of `blocks`.
fn read(blocks: &[Block]) -> (Vec<Taken>, Vec<About>, Vec<PackedError>) {
    let mut reader = Reader::with_start(Width::W8, StartRule::Held).reading_about(NONCE);
    let (mut taken, mut about, mut refused) = (Vec::new(), Vec::new(), Vec::new());
    for block in blocks {
        reader
            .push(&block_to_bytes(block), &mut |item| match item {
                Item::Block(block) => taken.push(block),
                Item::About(said) => about.push(said),
                Item::Refused(error) => refused.push(error),
                Item::Run(_) => {}
                Item::Skipped { bytes } => panic!("{bytes} skipped"),
            })
            .unwrap();
    }
    (taken, about, refused)
}

fn fired(first_block: u32) -> Block {
    About { first_block, ..FIRED }.block()
}

#[test]
fn a_capture_may_begin_at_any_block() {
    // also past 2^31 blocks, 72 minutes at 512 MB/s, and where the numbers wrap
    for from in [0, 1, 393_216, (1 << 31) + 5, u32::MAX - 1] {
        let mut stream = vec![WAITING.block(), fired(from), fired(from)];
        stream.extend(blocks(from, 4));
        // it was full once, before what is held: that is not in the capture
        stream[3] = with(&stream[3], 0, stream[3][0] | 1 << 4);
        // and the blocks that push the last ones out, which say what would follow then
        stream.extend([fired(from.wrapping_add(5)); 4]);
        let (taken, about, refused) = read(&stream);
        assert_eq!((taken.len(), about.len(), refused.len()), (5, 7, 0), "from {from}: {refused:?}");
        let first = u64::from(from) * 1_000;
        for (block, number) in taken.iter().zip(0..) {
            assert_eq!(block.sequence, from.wrapping_add(number));
            assert_eq!((block.gap, block.start), (None, Start::Known(first)), "from {from}, {number}");
        }
        assert!(taken[4].last);
    }
}

#[test]
fn a_held_block_that_does_not_come_is_said() {
    let all = blocks(100, 5);
    // the oldest two: how many samples they held is not known, so the start is not either
    let (taken, ..) = read(&[&[fired(100)], &all[2..]].concat());
    let gap = Gap { at: 102_000, samples: 0, blocks: 2, dropped: false };
    assert_eq!((taken[0].gap, taken[0].start), (Some(gap), Start::Unknown));
    assert!(taken[1..].iter().all(|block| block.gap.is_none() && block.start == Start::Unknown));
    // one in the middle: as in every capture
    let (taken, ..) = read(&[&[fired(100)], &all[..1], &all[2..]].concat());
    let gap = Gap { at: 101_000, samples: 1_000, blocks: 1, dropped: false };
    assert_eq!((taken[1].gap, taken[1].start), (Some(gap), Start::Known(100_000)));
    // nothing said which block comes first: no loss can be told, and none is made up
    let (taken, ..) = read(&all);
    assert!(taken.iter().all(|block| block.gap.is_none() && block.start == Start::Unknown));
    // an earlier block than the one that was said
    let (taken, _, refused) = read(&[&[fired(101)], &all[..]].concat());
    assert_eq!(refused, [PackedError::OutOfOrder { expected: 101, found: 100 }]);
    assert_eq!(taken[0].start, Start::Known(101_000));
}

#[test]
fn a_stop_while_waiting_leaves_what_was_held() {
    let stopped = About { hold: Hold::Stopped, first_block: 7, ..WAITING }.block();
    let (taken, about, _) = read(&[&[WAITING.block(), stopped], &blocks(7, 2)[..]].concat());
    assert_eq!(about[1].hold, Hold::Stopped);
    assert_eq!((taken.len(), taken[0].start, taken[2].last), (3, Start::Known(7_000), true));
}

#[test]
fn a_block_about_another_start_is_refused_and_says_nothing_about_this_one() {
    let old = About { nonce: NONCE - 1, first_block: 9, ..FIRED }.block();
    let (taken, about, refused) = read(&[&[old, fired(3)], &blocks(3, 1)[..]].concat());
    assert_eq!(refused, [PackedError::OtherStart { expected: NONCE, found: NONCE - 1 }]);
    assert!(refused[0].to_string().contains("earlier capture"));
    assert_eq!((about.len(), taken[0].start), (1, Start::Known(3_000)));
}

#[test]
fn hours_of_waiting_are_not_a_stream_that_cannot_be_read() {
    // more of them than the bytes and stretches after which reading ends
    let (_, about, refused) = read(&vec![WAITING.block(); 3_000]);
    assert_eq!((about.len(), refused.len()), (3_000, 0));
}

#[test]
fn the_triggers_sample_has_the_counts_upper_bits_or_one_less() {
    for sample in [0u64, 1, 0xFFFF, 0x1_0000, 0x1_FFFF, 0xFFFF_FFFF, 0x1_0000_0000, (1 << 53) - 1] {
        for later in [0, 1, 7, 1_168, 0xFFFE, 0xFFFF] {
            assert_eq!(trigger_sample(sample + later, sample as u16), sample, "{later} later");
        }
        // the sample is too long ago: 65,536 too many
        assert_eq!(trigger_sample(sample + 0x1_0000, sample as u16), sample + 0x1_0000);
    }
}
