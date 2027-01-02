//! Blocks of changes (ADR 0021): the decoder against the reference encoder on
//! any signal, cut, dropped and flushed anywhere, and against a second reader written from the
//! document alone on payloads that no encoder makes.

use logica_fnirsi_dla_protocol::packed::{ChangesEncoder, FLAG_CHANGES};

use super::*;

/// The blocks' width and the bits between two samples compared: every width, and the folds.
pub const MODES: [(Width, u32); 6] =
    [(Width::W4, 4), (Width::W8, 8), (Width::W16, 16), (Width::W32, 32), (Width::W4, 2), (Width::W4, 1)];

fn encoder((width, apart): (Width, u32), flush: u64) -> ChangesEncoder {
    if apart == width.bits() {
        ChangesEncoder::new(width, flush)
    } else {
        ChangesEncoder::folded(4 / apart, flush)
    }
}

/// `word` as its samples, the first one's index `index`, added to `spans`.
fn add_word(spans: &mut Vec<Span>, index: u64, width: Width, word: u32) {
    for place in 0..32 / width.bits() {
        add_span(spans, index + u64::from(place), 1, word >> (place * width.bits()) & width.mask());
    }
}

/// The word that follows `before` with this `change` (each sample xor the one `apart` bits before
/// it), a bit at a time.
fn changed(before: u32, change: u32, apart: u32) -> u32 {
    (0..32).fold(0, |word, bit| {
        let earlier = if bit < apart { before >> (32 - apart + bit) } else { word >> (bit - apart) };
        word | ((earlier ^ change >> bit) & 1) << bit
    })
}

/// A capture through the encoder, and what a decoder must find in its blocks.
fn capture(rng: &mut Rng, mode: (Width, u32), words: u64) -> (Vec<Block>, Truth) {
    let (width, apart) = mode;
    let samples = u64::from(32 / width.bits());
    let flush = [u64::MAX, 1 << 17, 4096, 300, 1][rng.below(5) as usize];
    // the link keeps up in some stretches, where a block goes out plain sooner
    let plain_from = [1920, 512, 128, 8][rng.below(4) as usize];
    let mut encoder = encoder(mode, flush).plain_when_easy(plain_from);
    let (mut blocks, mut truth) = (Vec::new(), Truth::default());
    let mut out = |block: &Block| blocks.push(*block);
    let (mut word, mut index, mut clock, mut after_drop) = (rng.next() as u32, 0, 0, false);
    let mut again = [1u32, 1 << 31];
    let mut left = words;
    while left > 0 {
        let stretch = rng.range(1, 1_500).min(left);
        left -= stretch;
        let (kind, density) = (rng.below(6), rng.range(1, 40));
        encoder.link_keeps_up(rng.chance(2));
        for _ in 0..stretch {
            let change = match kind {
                0 => 0,
                1 => rng.next() as u32,
                2 => again[rng.below(2) as usize],
                3 if rng.below(density) == 0 => 1 << rng.below(32),
                4 if rng.below(density) == 0 => (rng.next() & rng.next()) as u32,
                5 => (rng.next() & rng.next() & rng.next()) as u32,
                _ => 0,
            };
            if change != 0 {
                again = [change, again[0]];
            }
            word = changed(word, change, apart);
            encoder.push(word, clock, &mut out);
            add_word(&mut truth.spans, index, width, word);
            index += samples;
            clock += 1 + if rng.chance(2) { rng.below(400) } else { 0 };
            after_drop = false;
        }
        if rng.chance(8) {
            let count = rng.range(1, 5_000);
            encoder.drop_words(count, &mut out);
            match truth.gaps.last_mut() {
                Some(last) if after_drop => last.1 += count * samples,
                _ => truth.gaps.push((index, count * samples)),
            }
            index += count * samples;
            after_drop = true;
        }
        if left > 0 && truth.trigger.is_none() && rng.chance(20) {
            encoder.cut(&mut out);
            truth.trigger = Some(index);
        }
    }
    encoder.finish(&mut out);
    (blocks, truth)
}

fn found(width: Width, blocks: &[Block]) -> Found {
    let mut decoder = Decoder::new(width).reading_changes(true);
    let mut found = Found { spans: Vec::new(), taken: Vec::new() };
    for block in blocks {
        let mut before: Option<Run> = None;
        let taken = decoder
            .take(block, &mut |run: Run| {
                if block[0] & FLAG_CHANGES != 0 {
                    assert!(before.is_none_or(|before| before.value != run.value), "a run is whole");
                }
                before = Some(run);
                add_span(&mut found.spans, run.index, run.count, run.value);
            })
            .expect("a block of the encoder is taken");
        found.taken.push(taken);
    }
    found
}

#[test]
fn any_signal_comes_back_from_blocks_of_changes() {
    soak("changes::any_signal_comes_back_from_blocks_of_changes", |rng| {
        let mode = MODES[rng.below(6) as usize];
        let words = rng.range(0, 12_000);
        let (blocks, truth) = capture(rng, mode, words);
        check_against(&truth, &found(mode.0, &blocks), "blocks of changes");
        // a reader that is not told of them refuses each, and takes the plain ones
        for block in &blocks {
            let refused = Decoder::new(mode.0).take(block, &mut |_| {});
            if block[0] & FLAG_CHANGES != 0 {
                assert_eq!(refused, Err(PackedError::Unknown { flags: FLAG_CHANGES }));
            } else {
                assert!(refused.is_ok(), "{refused:?}");
            }
        }
    });
}

#[test]
fn damaged_and_lost_blocks_of_changes_are_gaps() {
    soak("changes::damaged_and_lost_blocks_of_changes_are_gaps", |rng| {
        let mode = MODES[rng.below(6) as usize];
        let (blocks, _) = loop {
            let words = rng.range(1_000, 12_000);
            let made = capture(rng, mode, words);
            if made.0.len() >= 3 {
                break made;
            }
        };
        let truth = found(mode.0, &blocks).taken;
        let victim = rng.below(blocks.len() as u64) as usize;
        let mut arrived = blocks.clone();
        arrived[victim][rng.below(BLOCK_WORDS as u64) as usize] ^= 1 << rng.below(32);
        if rng.chance(50) {
            arrived.remove(victim);
        }
        let mut reader = Reader::new(mode.0).reading_changes(true);
        let mut taken = Vec::new();
        for block in &arrived {
            reader
                .push(&block_to_bytes(block), &mut |item| match item {
                    Item::Block(block) => taken.push(block),
                    Item::Refused(error) => panic!("{error}"),
                    Item::Run(_) | Item::Skipped { .. } => {}
                    Item::About(about) => panic!("nothing asked for {about:?}"),
                })
                .unwrap();
        }
        let whole: Vec<u32> = truth.iter().map(|t| t.sequence).filter(|&n| n as usize != victim).collect();
        assert_eq!(taken.iter().map(|t| t.sequence).collect::<Vec<_>>(), whole);
        if let Some(after) = taken.iter().find(|t| t.sequence as usize == victim + 1) {
            let gap = after.gap.expect("the block that did not come is a gap");
            // (the design may have dropped samples right before the block that is missing)
            let end = victim.checked_sub(1).map_or(0, |n| truth[n].first + truth[n].samples);
            assert_eq!((gap.at, gap.blocks), (end, 1));
            assert_eq!(gap.samples, after.first - gap.at);
        }
    });
}

/// Reads the payload of a block of changes by the document alone, a group at a time; `None` for
/// anything the document does not allow.
fn by_the_document(block: &Block, width: Width) -> Option<Vec<u32>> {
    let (used, count) = ((block[254] & 0xFF) as usize, (block[254] >> 8 & 0xF_FFFF) as usize);
    let apart = 1u32.checked_shl(block[254] >> 28)?;
    let folds = width == Width::W4 && apart < 4;
    if used > 250 || count > 131_072 || (used == 0) != (count == 0) || !(folds || apart == width.bits()) {
        return None;
    }
    let mut groups =
        block[4..4 + used].iter().flat_map(|word| (0..8).map(move |g| word >> (4 * g) & 0xF)).skip(8);
    if count == 0 {
        return Some(Vec::new());
    }
    let (mut words, mut last, mut earlier) = (vec![block[4]], 0, 0);
    // which group comes next: the end must lie in the last word used
    let mut at = 8;
    loop {
        let here = at;
        let mut next = || {
            at += 1;
            groups.next()
        };
        let Some(code) = next() else { break };
        let mut number =
            |digits: u32| (0..digits).try_fold(0, |all, digit| Some(all | next()? << (4 * digit)));
        let end = |words: Vec<u32>, rest: u32| (rest == 0 && here > 8 * used - 8).then_some(words);
        let gap = match code {
            12 => 12 + number(1)?,
            13 => 28 + number(2)?,
            14 => 284 + number(4)?,
            15 => 65_820 + number(4)?,
            gap => gap,
        };
        let change = match number(1) {
            // the last group of all: only a 0 is no code
            None => return end(words, code).map(|words| padded(words, count, apart)),
            Some(0) if code == 0 => {
                let rest = groups.fold(0, |all, group| all | group);
                return end(words, rest).map(|words| padded(words, count, apart));
            }
            Some(1) => last,
            Some(2) => earlier,
            Some(3) => {
                let mask = number(2)?;
                let mut change = 0;
                for group in (0..8).filter(|group| mask >> group & 1 != 0) {
                    change |= number(1).filter(|&value| value != 0)? << (4 * group);
                }
                if mask.count_ones() < 2 {
                    return None;
                }
                change
            }
            Some(what @ 8..) => number(1)? << (4 * (what - 8)),
            Some(_) => return None,
        };
        if change == 0 {
            return None;
        }
        words = padded(words.clone(), words.len() + gap as usize, apart);
        words.push(changed(words[words.len() - 1], change, apart));
        if words.len() > count {
            return None;
        }
        (earlier, last) = (last, change);
    }
    Some(padded(words, count, apart))
}

/// `words` with words after them that stand still, `count` in all.
fn padded(mut words: Vec<u32>, count: usize, apart: u32) -> Vec<u32> {
    let still = changed(words[words.len() - 1], 0, apart);
    words.resize(count, still);
    words
}

/// Groups that look like changes, some of them wrong, of about `length` groups.
fn payload(rng: &mut Rng, length: usize, wrong: u64) -> Vec<u32> {
    let mut groups: Vec<u32> = (0..8).map(|_| rng.below(16) as u32).collect();
    let mut any = |groups: &mut Vec<u32>, count: usize, least: u64| {
        groups.extend((0..count).map(|_| rng.range(least, 15) as u32));
    };
    let mut changes = 0;
    while groups.len() < length {
        let mut one = Vec::new();
        any(&mut one, 3, 0);
        // mostly short gaps
        match one[0] {
            0 => groups.push(12),
            1 if one[1] < 4 => groups.push(13),
            2 if one[1] < 2 => groups.push(14 + one[2] % 2),
            _ => groups.push(one[1] % 12),
        }
        let more = [1, 2, 4, 4][groups[groups.len() - 1].saturating_sub(12) as usize % 4];
        if groups[groups.len() - 1] >= 12 {
            any(&mut groups, more, 0);
        }
        any(&mut one, 3, 0);
        match one[3] {
            0..=5 if changes > 1 => groups.push(1 + one[3] % 2),
            0..=9 => {
                groups.push(8 + one[4] % 8);
                any(&mut groups, 1, 1);
            }
            _ => {
                let mask = (one[4] | one[5] << 4) | 1 << (one[2] % 4) | 0x10 << (one[2] / 4);
                groups.extend([3, mask & 0xF, mask >> 4]);
                any(&mut groups, mask.count_ones() as usize, 1);
            }
        }
        changes += 1;
    }
    for _ in 0..wrong {
        let at = rng.below(groups.len() as u64) as usize;
        groups[at] = rng.below(16) as u32;
    }
    groups.truncate(2_000);
    groups
}

#[test]
fn hostile_blocks_of_changes_are_read_as_the_document_says_or_refused() {
    let (taken, refused) = (std::cell::Cell::new(0u32), std::cell::Cell::new(0u32));
    soak("changes::hostile_blocks_of_changes_are_read_as_the_document_says_or_refused", |rng| {
        for _ in 0..50 {
            let (width, apart) = MODES[rng.below(6) as usize];
            let mut block: Block = [0; BLOCK_WORDS];
            block[0] = 0x4C50_0100 | FLAG_CHANGES | width.code();
            let (length, wrong) = (rng.range(8, 2_010) as usize, rng.below(3) * rng.below(3));
            let groups = payload(rng, length, wrong);
            for (at, group) in groups.iter().enumerate() {
                block[4 + at / 8] |= group << (4 * (at % 8));
            }
            let used = groups.len().div_ceil(8) as u32;
            let count = rng.range(1, 131_072) as u32;
            block[254] = used | count << 8 | apart.trailing_zeros() << 28;
            match rng.below(12) {
                0 => block[254] = rng.next() as u32,
                1 => block[254] = block[254] & !0xFF | rng.below(256) as u32,
                2 => block[254] ^= 1 << rng.below(32),
                3 => {
                    for word in &mut block[4..254] {
                        *word = rng.next() as u32;
                    }
                }
                _ => {}
            }
            block[255] = crc32(&block[..255]);

            let mut spans = Vec::new();
            let mut decoder = Decoder::new(width).reading_changes(true);
            let mut runs = 0;
            let result = decoder.take(&block, &mut |run: Run| {
                runs += 1;
                add_span(&mut spans, run.index, run.count, run.value);
            });
            match (by_the_document(&block, width), result) {
                (Some(words), Ok(said)) => {
                    taken.set(taken.get() + 1);
                    assert_eq!(said.samples, words.len() as u64 * u64::from(32 / width.bits()));
                    let mut expected = Vec::new();
                    for (place, &word) in words.iter().enumerate() {
                        add_word(&mut expected, place as u64 * u64::from(32 / width.bits()), width, word);
                    }
                    assert_eq!(spans, expected);
                    assert_eq!(runs, spans.len());
                }
                (None, Err(PackedError::Malformed(why))) => {
                    refused.set(refused.get() + 1);
                    assert!(!why.is_empty());
                    assert_eq!(runs, 0, "a refused block gave no samples");
                    assert_eq!(decoder.next_sample(), 0);
                }
                (words, result) => {
                    panic!("the document: {:?} words, the decoder: {result:?}", words.map(|w| w.len()))
                }
            }
        }
    });
    let (taken, refused) = (taken.get(), refused.get());
    assert!(taken + refused < 1_000 || taken.min(refused) > 200, "{taken} taken, {refused} refused");
}
