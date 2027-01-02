//! Checks the blocks of a simulated packer of blocks of changes that dropped words
//! (`gateware/packer/sim/check_changes.sh`; issue #250): tells the reference
//! (`packed::ChangesEncoder`) the same words and drops, and compares every block bit for bit.
//!
//! ```text
//! cargo run -p logica-fnirsi-dla-protocol --example changes_check -- <4|8|16|32|2|1> <flush> <went> <came>
//!     [plain from]
//! ```
//!
//! The channels and the flush are those of `changes_vectors`; `<went>` is its `ops.hex` with kind 4
//! for a word that was dropped; `[plain from]` is the packer's PLAIN_FROM when it is told that the link
//! keeps up. `<came>` a word of the blocks in hexadecimal a line; a line of kind 5 says that the packer
//! was restarted, and how many captures had begun by then: what had not come of their blocks will not.
//! Prints "PASS" and what there was, or "FAIL" and the first thing that is wrong.

use std::process::ExitCode;

use logica_fnirsi_dla_protocol::packed::{
    BLOCK_WORDS, Block, ChangesEncoder, FLAG_CHANGES, SAVES_LITTLE, Width,
};

fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let (required, more) = arguments.split_at(arguments.len().min(4));
    let [lanes, flush, went, came] = required else { return usage() };
    let easy_from = match more {
        [] => Some(SAVES_LITTLE),
        [groups] => groups.parse().ok(),
        _ => None,
    };
    let Some(easy_from) = easy_from else { return usage() };
    let (Ok(lanes @ (1 | 2 | 4 | 8 | 16 | 32)), Ok(flush @ 1..=17)) = (lanes.parse(), flush.parse::<u32>())
    else {
        return usage();
    };
    match check(lanes, 1 << flush, easy_from, went, came) {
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

fn check(lanes: u32, flush: u64, easy_from: usize, went: &str, came: &str) -> Result<String, String> {
    let new = || {
        match Width::for_lanes(lanes) {
            Some(width) if lanes >= 4 => ChangesEncoder::new(width, flush),
            _ => ChangesEncoder::folded(4 / lanes, flush),
        }
        .plain_when_easy(easy_from)
    };
    let mut expected: Vec<Block> = Vec::new();
    let (mut encoder, mut clock) = (new(), 0);
    let (mut words, mut dropped) = (0, 0);
    // where each capture's blocks begin
    let mut captures: Vec<usize> = Vec::new();
    for line in hex_lines(went)? {
        let (kind, clocks) = (line >> 48, line >> 32 & 0xFFFF);
        #[allow(clippy::cast_possible_truncation)]
        let word = line as u32;
        clock += clocks;
        if kind == 2 {
            captures.push(expected.len());
        }
        let mut out = |block: &Block| expected.push(*block);
        match kind {
            0 | 1 | 8 | 9 => {
                encoder.link_keeps_up(kind >= 8);
                if kind & 1 != 0 {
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
        if matches!(kind, 0 | 1 | 4 | 8 | 9) {
            clock += 1;
        }
    }
    let all = expected.as_flattened();
    let (mut at, mut plain, mut thrown_away) = (0, 0, 0);
    for found in hex_lines(came)? {
        if found >> 48 == 5 {
            let begun = usize::try_from(found & 0xFFFF_FFFF).map_err(|error| error.to_string())?;
            let next = captures.get(begun).map_or(all.len(), |first| first * BLOCK_WORDS);
            if next < at {
                return Err(format!("{at} words came, the captures before the restart have {next}"));
            }
            thrown_away += (next - at).div_ceil(BLOCK_WORDS);
            at = next;
            continue;
        }
        let (block, place) = (at / BLOCK_WORDS, at % BLOCK_WORDS);
        match all.get(at) {
            Some(&expected) if found == u64::from(expected) => {
                plain += usize::from(place == 0 && expected & FLAG_CHANGES == 0);
                at += 1;
            }
            Some(expected) => {
                return Err(format!(
                    "word {place} of block {block} is {found:08x}, the reference has {expected:08x}"
                ));
            }
            None => return Err(format!("more words came than the reference's {block} blocks")),
        }
    }
    if at != all.len() {
        return Err(format!("{at} words came, the reference has {} blocks", expected.len()));
    }
    let mut said = format!(
        "{} blocks bit for bit, {plain} of them plain, {words} words taken, {dropped} dropped and said",
        expected.len() - thrown_away
    );
    if thrown_away != 0 {
        said += &format!(", {thrown_away} blocks thrown away by a restart");
    }
    Ok(said)
}

fn usage() -> ExitCode {
    eprintln!("usage: changes_check <4|8|16|32|2|1> <flush, 1 to 17> <went> <came> [plain from]");
    ExitCode::FAILURE
}
