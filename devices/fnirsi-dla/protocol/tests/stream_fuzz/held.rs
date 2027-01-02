//! Blocks held before the trigger (ADR 0028): the reference of the ring against a plain list of every
//! block and word, what a reader makes of the blocks it keeps, and the block about the capture against a
//! second reader written from the document alone.

use logica_fnirsi_dla_protocol::packed::{About, ChangesEncoder, FLAGS_ABOUT, Hold, Ring, is_about};

use super::changes::MODES;
use super::*;

/// A capture as a list of everything, nothing dropped for its age.
struct All {
    /// Every word of samples in order, `None` for one the analyser left out.
    words: Vec<Option<u32>>,
    /// The blocks that were whole once so many words had been taken, one entry more than words.
    whole: Vec<usize>,
    blocks: Vec<Block>,
}

/// A signal through the encoder, and a ring that runs beside it until `trigger` words have been taken.
fn run(rng: &mut Rng, encoder: &mut ChangesEncoder, ring: &mut Ring, words: usize, trigger: usize) -> All {
    let mut all = All { words: Vec::new(), whole: vec![0], blocks: Vec::new() };
    let (mut word, mut clock, mut density, mut drop) = (rng.next() as u32, 0, 1, 0);
    while all.words.len() < words {
        if rng.below(700) == 0 {
            density = [1, 1, 3, 20, 400][rng.below(5) as usize];
        }
        if drop == 0 && rng.below(2_000) == 0 {
            drop = rng.range(1, 300);
        }
        let before = all.blocks.len();
        if drop > 0 {
            encoder.drop_words(1, &mut |block| all.blocks.push(*block));
            drop -= 1;
            all.words.push(None);
        } else {
            if rng.below(density) == 0 {
                word = rng.next() as u32;
            }
            encoder.push(word, clock, &mut |block| all.blocks.push(*block));
            all.words.push(Some(word));
        }
        clock += 1;
        all.whole.push(all.blocks.len());
        if all.words.len() <= trigger {
            (before..all.blocks.len()).for_each(|_| ring.block());
            ring.word();
        }
    }
    encoder.finish(&mut |block| all.blocks.push(*block));
    all
}

#[test]
fn a_ring_keeps_what_a_plain_list_has_of_the_time_asked_for() {
    soak("held::a_ring_keeps_what_a_plain_list_has_of_the_time_asked_for", |rng| {
        let (width, apart) = MODES[rng.below(6) as usize];
        let (samples, times) = (u64::from(32 / width.bits()), u64::from(width.bits() / apart));
        let flush = [1 << 17, 2_000, 300, 20][rng.below(4) as usize];
        let mut encoder = if times == 1 {
            ChangesEncoder::new(width, flush)
        } else {
            ChangesEncoder::folded(times as u32, flush)
        };
        let words = rng.range(1, 12_000) as usize;
        let trigger = rng.range(1, words as u64) as usize;
        let room = if rng.chance(50) { rng.range(1, 60) } else { 393_216 } as usize;
        let note = if rng.chance(10) { 0 } else { rng.range(1, 500) as usize };
        let mut ring = Ring::new(room as u32, note as u32);
        let all = run(rng, &mut encoder, &mut ring, words, trigger);

        // by the whole list: the blocks that were whole 16 notes ago are too old, and so is what has no room
        let (whole, notes) = (all.whole[trigger], trigger.checked_div(note).unwrap_or(0));
        let by_time = if notes >= 16 { all.whole[(notes - 16) * note] } else { 0 };
        let first = by_time.max(whole.saturating_sub(room));
        assert_eq!((ring.first_block() as usize, ring.held() as usize), (first, whole - first));
        let there = (0..=notes.min(16)).rev().find(|back| all.whole[(notes - back) * note] >= first);
        assert_eq!(usize::from(ring.sixteenths()), if note == 0 { 0 } else { there.unwrap_or(0) });

        // what the design sends then
        let (nonce, mut number) = (rng.next() as u16, 0);
        let mut about = |hold| {
            number += 1;
            About {
                number: number - 1,
                sampled: trigger as u64 * samples * times,
                hold,
                steps: 1,
                matches_left: 0,
                nonce,
                sixteenths: ring.sixteenths(),
                held: ring.held(),
                first_block: ring.first_block(),
            }
            .block()
        };
        let at = (trigger as u64 - 1) * samples * times;
        let fired = if rng.chance(80) { Hold::Fired { at } } else { Hold::Stopped };
        let mut sent: Vec<Block> = (0..rng.below(6)).map(|_| about(Hold::Waiting)).collect();
        sent.extend([about(fired); 4]);
        let told = sent.len();
        sent.extend(&all.blocks[first..]);
        sent.extend([about(fired); 4]);
        let lost = rng.chance(40).then(|| told + rng.below((all.blocks.len() - first) as u64) as usize);

        let mut reader =
            Reader::with_start(width, StartRule::Held).reading_changes(true).reading_about(nonce);
        let (mut taken, mut abouts, mut found) = (Vec::<Taken>::new(), 0, 0);
        let bytes: Vec<u8> = (0..sent.len())
            .filter(|&place| Some(place) != lost)
            .flat_map(|place| block_to_bytes(&sent[place]))
            .collect();
        let mut rest = &bytes[..];
        while !rest.is_empty() {
            let (piece, after) = rest.split_at(rest.len().min(rng.range(1, 9_000) as usize));
            rest = after;
            reader
                .push(piece, &mut |item| match item {
                    Item::Run(run) => {
                        for index in run.index..run.index + run.count {
                            let word =
                                all.words[(index / samples) as usize].expect("a sample that was taken");
                            let place = (index % samples) as u32 * width.bits();
                            assert_eq!(run.value, word >> place & width.mask(), "sample {index}");
                        }
                        found += run.count;
                    }
                    Item::Block(block) => taken.push(block),
                    Item::About(about) => {
                        abouts += 1;
                        assert_eq!(about.held as usize, whole - first);
                    }
                    Item::Refused(error) => panic!("{error}"),
                    Item::Skipped { bytes } => panic!("{bytes} bytes skipped"),
                })
                .unwrap();
        }
        assert_eq!((abouts, taken.len()), (told + 4, all.blocks.len() - first - usize::from(lost.is_some())));
        let missing: u32 = taken.iter().filter_map(|block| block.gap).map(|gap| gap.blocks).sum();
        // (the very last block has no block behind it that says it is missing)
        let said = lost.is_some_and(|place| place != told + all.blocks.len() - first - 1);
        assert_eq!(missing, u32::from(said));
        let Some(begin) = taken.first().map(|block| block.first).filter(|_| lost.is_none()) else { return };
        // every sample from the first one held on, and that is the time asked for if there was room
        let from = (begin / samples) as usize;
        assert_eq!(found, all.words[from..].iter().flatten().count() as u64 * samples);
        assert!(taken.iter().all(|block| block.start == Start::Known(begin)));
        if first == by_time && note != 0 {
            let asked = trigger.saturating_sub(16 * note);
            // (the capture may have begun with words the analyser left out)
            let missing = all.words.get(asked..from).unwrap_or_default();
            assert!(missing.iter().all(Option::is_none), "{from}: {asked} was asked for");
        }
    });
}

/// Reads a block about the capture by the document alone: its words 1 to 9 as they are, or `None`.
fn by_the_document(block: &Block) -> Option<[u32; 9]> {
    let state = block[4] % 4;
    let good = block[0] == 0x4C50_0144
        && state != 0
        && block[4] / 256 % 32 <= 16
        && block[5] / 65_536 % 32 <= 16
        && (6..=250).contains(&block[254]);
    // what has no meaning is not said: the bits between the fields, the sample when nothing fired
    good.then(|| {
        let mut words: [u32; 9] = block[1..10].try_into().unwrap();
        words[3] &= 0x00FF_1F03;
        words[4] &= 0x001F_FFFF;
        if state != 2 {
            words[7..].fill(0);
        }
        words
    })
}

#[test]
fn hostile_blocks_about_the_capture_are_read_as_the_document_says_or_refused() {
    soak("held::hostile_blocks_about_the_capture_are_read_as_the_document_says_or_refused", |rng| {
        let mut read = 0;
        for _ in 0..200 {
            let mut block: Block = [0; BLOCK_WORDS];
            for word in &mut block[1..10] {
                *word = rng.next() as u32 >> (rng.below(33) as u32).min(31);
            }
            block[0] = 0x4C50_0100 | FLAGS_ABOUT;
            block[254] = 6;
            match rng.below(8) {
                0 => block[0] ^= 1 << rng.below(8),
                1 => block[254] = rng.next() as u32 >> rng.below(32),
                2 => block[10 + rng.below(244) as usize] = rng.next() as u32,
                _ => {}
            }
            block[255] = crc32(&block[..255]);
            if !is_about(&block) {
                continue;
            }
            match (by_the_document(&block), About::read(&block)) {
                (Some(words), Ok(about)) => {
                    read += 1;
                    assert_eq!(about.block()[1..10], words);
                }
                (None, Err(error)) => assert!(!error.to_string().is_empty()),
                (document, result) => panic!("the document: {document:x?}, the reader: {result:?}"),
            }
        }
        assert!(read > 20, "only {read} of 200 are blocks as the document has them");
    });
}
