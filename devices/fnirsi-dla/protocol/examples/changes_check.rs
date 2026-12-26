//! Checks the blocks of a simulated packer of blocks of changes that dropped words
//! (`gateware/packer/sim/check_changes.sh`; issue #250): tells the reference
//! (`packed::ChangesEncoder`) the same words and drops, and compares every block bit for bit.
//!
//! ```text
//! cargo run -p logica-fnirsi-dla-protocol --example changes_check -- <4|8|16|32|2|1> <flush> <went> <came>
//! ```
//!
//! The channels and the flush are those of `changes_vectors`; `<went>` is its `ops.hex` with kind 4
//! for a word that was dropped, `<came>` a word of the blocks in hexadecimal a line. Prints "PASS"
//! and what there was, or "FAIL" and the first thing that is wrong.

use std::process::ExitCode;

use logica_fnirsi_dla_protocol::packed::{BLOCK_WORDS, Block, ChangesEncoder, Width};

fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let [lanes, flush, went, came] = arguments.as_slice() else { return usage() };
    let (Ok(lanes @ (1 | 2 | 4 | 8 | 16 | 32)), Ok(flush @ 1..=17)) = (lanes.parse(), flush.parse::<u32>())
    else {
        return usage();
    };
    match check(lanes, 1 << flush, went, came) {
        Ok(said) => {
            println!("PASS: {said}");
            ExitCode::SUCCESS
        }
        Err(wrong) => {
            println!("FAIL: {wrong}");
            ExitCode::FAILURE
        }
    }
}

fn hex_lines(path: &str) -> Result<Vec<u64>, String> {
    let text = std::fs::read_to_string(path).map_err(|error| format!("{path} could not be read: {error}"))?;
    text.lines()
        .map(|line| u64::from_str_radix(line, 16).map_err(|_| format!("{path}: \"{line}\" is no number")))
        .collect()
}

fn check(lanes: u32, flush: u64, went: &str, came: &str) -> Result<String, String> {
    let new = || match Width::for_lanes(lanes) {
        Some(width) if lanes >= 4 => ChangesEncoder::new(width, flush),
        _ => ChangesEncoder::folded(4 / lanes, flush),
    };
    let mut expected: Vec<Block> = Vec::new();
    let mut out = |block: &Block| expected.push(*block);
    let (mut encoder, mut clock) = (new(), 0);
    let (mut words, mut dropped) = (0, 0);
    for line in hex_lines(went)? {
        let (kind, clocks) = (line >> 48, line >> 32 & 0xFFFF);
        #[allow(clippy::cast_possible_truncation)]
        let word = line as u32;
        clock += clocks;
        match kind {
            0 | 1 => {
                if kind == 1 {
                    encoder.cut(&mut out);
                }
                encoder.push(word, clock, &mut out);
                words += 1;
            }
            2 => (encoder, clock) = (new(), 0),
            3 => encoder.finish(&mut out),
            4 => {
                encoder.drop_words(1, &mut out);
                dropped += 1;
            }
            _ => break,
        }
        if matches!(kind, 0 | 1 | 4) {
            clock += 1;
        }
    }
    let came = hex_lines(came)?;
    for (at, (&found, &expected)) in came.iter().zip(expected.as_flattened()).enumerate() {
        if found != u64::from(expected) {
            let (block, place) = (at / BLOCK_WORDS, at % BLOCK_WORDS);
            return Err(format!(
                "word {place} of block {block} is {found:08x}, the reference has {expected:08x}"
            ));
        }
    }
    if came.len() != expected.len() * BLOCK_WORDS {
        return Err(format!("{} words came, the reference has {} blocks", came.len(), expected.len()));
    }
    Ok(format!("{} blocks bit for bit, {words} words taken, {dropped} dropped and said", expected.len()))
}

fn usage() -> ExitCode {
    eprintln!("usage: changes_check <4|8|16|32|2|1> <flush, 1 to 17> <went> <came>");
    ExitCode::FAILURE
}
