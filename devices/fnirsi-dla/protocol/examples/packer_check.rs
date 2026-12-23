//! Checks the blocks the packer at a word a clock (`gateware/packer/rtl/word_packer.v`) wrote in
//! its simulation against the words that went in:
//!
//! ```text
//! cargo run -p logica-fnirsi-dla-protocol --example packer_check -- <words> <blocks> <flush clocks>
//! ```
//!
//! `<words>` has a line for each word that went in, "clock word" in hexadecimal, with a 1 after
//! them for a word that begins a block (the gateware's `in_cut`); `<blocks>` a
//! 32-bit word in hexadecimal a line, 256 lines to a block. Every block is decoded and every
//! sample compared with the word it came from; the drops the blocks say must be the words that
//! are missing. A block that says it is the trigger's must begin with a word that had the cut.
//! When nothing was dropped the blocks must also be the reference's
//! ([`WordEncoder`]), bit for bit. Prints "PASS" and what the blocks held, or "FAIL" and the
//! first thing that is wrong.

use std::process::ExitCode;

use logica_fnirsi_dla_protocol::packed::{BLOCK_WORDS, Block, Decoder, Width, WordEncoder, holds_runs};

fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let [words, blocks, flush] = arguments.as_slice() else {
        eprintln!("usage: packer_check <words> <blocks> <flush clocks>");
        return ExitCode::from(2);
    };
    let Ok(flush) = flush.parse::<u64>() else {
        eprintln!("the flush is a number of clocks");
        return ExitCode::from(2);
    };
    match check(words, blocks, flush) {
        Ok(text) => {
            println!("PASS: {text}");
            ExitCode::SUCCESS
        }
        Err(text) => {
            println!("FAIL: {text}");
            ExitCode::FAILURE
        }
    }
}

fn hex_lines(path: &str) -> Result<Vec<Vec<u64>>, String> {
    let text = std::fs::read_to_string(path).map_err(|error| format!("{path} cannot be read: {error}"))?;
    text.lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| {
            line.split_whitespace()
                .map(|field| {
                    u64::from_str_radix(field, 16).map_err(|_| format!("{line:?} is not hexadecimal"))
                })
                .collect()
        })
        .collect()
}

fn check(words_path: &str, blocks_path: &str, flush: u64) -> Result<String, String> {
    // clock, word, whether it begins a block
    let words: Vec<(u64, u32, bool)> = hex_lines(words_path)?
        .into_iter()
        .map(|fields| {
            let (clock, word, cut) = match *fields.as_slice() {
                [clock, word] => (clock, word, 0),
                [clock, word, cut] => (clock, word, cut),
                _ => return Err("a line of the words is not \"clock word\" or \"clock word cut\""),
            };
            if cut > 1 {
                return Err("a cut is 0 or 1");
            }
            Ok((clock, u32::try_from(word).map_err(|_| "a word of more than 32 bits")?, cut == 1))
        })
        .collect::<Result<_, _>>()?;
    let flat: Vec<u32> = hex_lines(blocks_path)?
        .into_iter()
        .map(|fields| {
            let word = fields.first().ok_or("an empty line")?;
            u32::try_from(*word).map_err(|_| "a block word of more than 32 bits")
        })
        .collect::<Result<_, _>>()?;
    if flat.is_empty() || !flat.len().is_multiple_of(BLOCK_WORDS) {
        return Err(format!("{} words are not whole blocks of {BLOCK_WORDS}", flat.len()));
    }
    let (blocks, _) = flat.as_chunks::<BLOCK_WORDS>();
    let width = Width::from_code(blocks[0][0]);
    let k = u64::from(32 / width.bits());
    let mask = width.mask();
    let sample = |index: u64| -> Option<u32> {
        let (word, place) = (index / k, index % k);
        let word = words.get(usize::try_from(word).ok()?)?.1;
        Some((word >> (u64::from(width.bits()) * place)) & mask)
    };

    // every sample decoded is the one that went in at its index
    let mut decoder = Decoder::new(width);
    let (mut samples, mut dropped, mut run_blocks) = (0u64, 0u64, 0u64);
    let mut wrong = None;
    for (place, block) in blocks.iter().enumerate() {
        let block: &Block = block;
        let taken = decoder
            .take(block, &mut |run| {
                if wrong.is_some() {
                    return;
                }
                for index in run.index..run.index + run.count {
                    if sample(index) != Some(run.value) {
                        wrong = Some(format!(
                            "block {place}: sample {index} is {:#x}; {:?} went in",
                            run.value,
                            sample(index)
                        ));
                        return;
                    }
                }
            })
            .map_err(|error| format!("block {place}: {error}"))?;
        if let Some(wrong) = wrong {
            return Err(wrong);
        }
        if let Some(gap) = taken.gap {
            if !gap.dropped {
                return Err(format!("block {place}: {} blocks are missing", gap.blocks));
            }
            dropped += gap.samples;
        }
        if taken.trigger {
            let cut = usize::try_from(taken.first / k).ok().and_then(|at| words.get(at)).is_some_and(|w| w.2);
            if !cut || !taken.first.is_multiple_of(k) {
                return Err(format!(
                    "block {place} says it is the trigger's; no word with a cut begins at {}",
                    taken.first
                ));
            }
        }
        samples += taken.samples;
        run_blocks += u64::from(holds_runs(block));
        if place + 1 == blocks.len() && !taken.last {
            return Err("the last block does not say that it is the last".into());
        }
    }
    let total = words.len() as u64 * k;
    if samples + dropped != total {
        return Err(format!("{samples} samples came and {dropped} were said dropped, of {total}"));
    }

    // with nothing dropped, the reference's blocks, bit for bit
    let mut exact = "";
    if dropped == 0 {
        let mut encoder = WordEncoder::new(width, flush);
        let mut reference = Vec::new();
        for &(clock, word, cut) in &words {
            if cut {
                encoder.cut(&mut |block| reference.push(*block));
            }
            encoder.push(word, clock, &mut |block| reference.push(*block));
        }
        encoder.finish(&mut |block| reference.push(*block));
        if reference.len() != blocks.len() {
            return Err(format!("{} blocks came; the reference makes {}", blocks.len(), reference.len()));
        }
        for (place, (ours, theirs)) in blocks.iter().zip(&reference).enumerate() {
            if let Some(at) = (0..BLOCK_WORDS).find(|&at| ours[at] != theirs[at]) {
                return Err(format!(
                    "block {place} word {at} is {:#010x}; the reference has {:#010x}",
                    ours[at], theirs[at]
                ));
            }
        }
        exact = ", each the reference's bit for bit";
    }
    Ok(format!(
        "{} blocks ({run_blocks} of them runs), {samples} samples of {} lanes, {dropped} dropped and said{exact}",
        blocks.len(),
        width.bits()
    ))
}
