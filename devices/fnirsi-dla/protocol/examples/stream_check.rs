//! Checks the blocks the stream design sent in its simulation (`gateware/stream`): each must be
//! a good block of the packed stream, in order, and every sample in it the design's test
//! pattern ([`stream_pattern`](logica_fnirsi_dla_protocol::packed::stream_pattern)).
//!
//! ```text
//! cargo run -p logica-fnirsi-dla-protocol --example stream_check -- [changes] <blocks.hex> [times] [period <n>] [from <n>]
//! ```
//!
//! The file has one 32-bit word in hexadecimal in each line, 256 lines to a block. The first
//! block's flags say the lanes (4, 8, 16 or 32: the pattern's low bits). `times` (2 or 4) is
//! for the fast design's folded modes (`fpga::fast_fold`): each sample of the 4-lane blocks
//! holds that many of the pattern's samples, of 2 channels or 1. `period <n>` is for the fast
//! design's pattern that changes every n samples (`packed::period_pattern`, a start's word 9).
//! `from <n>` is for a capture that waited for a trigger: its first sample is the pattern's
//! sample n (folded, in sample times). `changes` is for a test build that sends blocks of changes
//! (issue #250), which are refused without it; their count goes to the error output. It prints "PASS" and what the blocks held, or "FAIL" and the first thing that is wrong.

use std::process::ExitCode;

use logica_fnirsi_dla_protocol::packed::{BLOCK_WORDS, Block, StreamCheck, Width};

fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let (mut arguments, mut period, mut from) = (arguments.as_slice(), None, 0);
    let changes = arguments.first().is_some_and(|word| word == "changes");
    if changes {
        arguments = &arguments[1..];
    }
    if let [rest @ .., word, value] = arguments
        && word == "from"
        && let Ok(value) = value.parse::<u64>()
    {
        from = value;
        arguments = rest;
    }
    if let [rest @ .., word, value] = arguments
        && word == "period"
        && let Ok(value) = value.parse::<u32>()
    {
        period = Some(value);
        arguments = rest;
    }
    let (path, times) = match arguments {
        [path] => (path, 1),
        [path, times] if matches!(times.as_str(), "1" | "2" | "4") => (path, times.parse().unwrap_or(1)),
        _ => {
            eprintln!(
                "usage: stream_check [changes] <blocks.hex> [times: 1, 2 or 4] [period <n>] [from <n>]"
            );
            return ExitCode::from(2);
        }
    };
    match check(path, times, period, from, changes) {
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

fn check(path: &str, times: u32, period: Option<u32>, from: u64, changes: bool) -> Result<String, String> {
    let text = std::fs::read_to_string(path).map_err(|error| format!("{path} cannot be read: {error}"))?;
    let words = text
        .lines()
        .map(|line| u32::from_str_radix(line.trim(), 16).map_err(|_| format!("{line:?} is not a word")))
        .collect::<Result<Vec<u32>, String>>()?;
    if words.is_empty() || !words.len().is_multiple_of(BLOCK_WORDS) {
        return Err(format!("{} words are not whole blocks of {BLOCK_WORDS}", words.len()));
    }
    let width = Width::from_code(words[0]);
    let mut check = match period {
        Some(period) if period != 0 => StreamCheck::with_period(width, period),
        _ => StreamCheck::folded(width, times),
    }
    .from_sample(from)
    .reading_changes(changes);
    let (blocks, _) = words.as_chunks::<BLOCK_WORDS>();
    for (place, block) in blocks.iter().enumerate() {
        let block: &Block = block;
        check.take(block).map_err(|wrong| format!("block {place}: {wrong}"))?;
    }
    if check.lost_blocks != 0 {
        return Err(format!("{} blocks are missing between the ones that came", check.lost_blocks));
    }
    if changes {
        eprintln!("{} blocks of changes", check.change_blocks);
    }
    let window = match (check.first, check.trigger) {
        (Some(first), Some(trigger)) => format!(", from sample {first}, the trigger at {trigger}"),
        (Some(first), None) if first != 0 => format!(", from sample {first}"),
        _ => String::new(),
    };
    let channels =
        if width == Width::W32 { String::new() } else { format!(", {} channels", width.bits() / times) };
    Ok(format!(
        "{} blocks ({} of them runs), {} samples, {} dropped by the design and said so{window}{channels}",
        check.blocks, check.run_blocks, check.samples, check.dropped
    ))
}
