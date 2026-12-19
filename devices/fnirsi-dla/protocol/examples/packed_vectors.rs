//! Writes what the gateware's packer is checked against (`gateware/packer`): a row of samples
//! and commands, and the blocks the reference encoder makes of them.
//!
//! ```text
//! cargo run -p logica-fnirsi-dla-protocol --example packed_vectors -- <4|8|16|32> <folder>
//! ```
//!
//! It writes `ops.hex` (a line is a kind: 0 sample, 1 drop, 2 finish, 3 flush, 4 skip,
//! 5 trigger, f the end; and 64 bits)
//! and `blocks.hex` (a line is a word), and prints the number of words.

use std::fmt::Write as _;
use std::process::ExitCode;

use logica_fnirsi_dla_protocol::packed::{Block, Encoder, Width};

fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let (width, folder) = match arguments.as_slice() {
        [width, folder] => match width.as_str() {
            "4" => (Width::W4, folder),
            "8" => (Width::W8, folder),
            "16" => (Width::W16, folder),
            "32" => (Width::W32, folder),
            _ => return usage(),
        },
        _ => return usage(),
    };

    let (mut ops, mut blocks) = (String::new(), String::new());
    let mut words = 0;
    let mut encoder = Encoder::new(width);
    let mut out = |block: &Block| {
        for word in block {
            let _ = writeln!(blocks, "{word:08x}");
        }
        words += block.len();
    };

    let mut state = 0x2026_1214_u32 ^ width.bits();
    let mut next = move || {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        state >> 8
    };
    let mask = u32::MAX >> (32 - width.bits());
    let sample = |value: u32, ops: &mut String, encoder: &mut Encoder, out: &mut dyn FnMut(&Block)| {
        let _ = writeln!(ops, "0{:016x}", value & mask);
        encoder.push(value, out);
    };

    // The capture begins at a sample other than 0, as a trigger's window does.
    let _ = writeln!(ops, "4{:016x}", 12_345);
    encoder.skip(12_345, &mut out);

    // The first block: runs that fill their buffer exactly with the last sample but one, and a
    // last sample that then does not fit. The block must go out plain.
    let tokens = 250 / if width == Width::W32 { 2 } else { 1 };
    let plain = width.plain_samples();
    for place in 0..plain - 1 {
        #[allow(clippy::cast_possible_truncation)]
        let run = (place * tokens / (plain - 1)) as u32;
        sample(run + 1, &mut ops, &mut encoder, &mut out);
    }
    sample(0, &mut ops, &mut encoder, &mut out);

    // Three captures: each ends with a finish, after which the numbering goes on.
    for capture in 0..3 {
        if capture == 2 {
            // a capture that begins later, right after the one before ended
            let _ = writeln!(ops, "4{:016x}", 0x1_0000_0007_u64);
            encoder.skip(0x1_0000_0007, &mut out);
        }
        for stretch in 0..120 {
            let length = next() % 2500 + 1;
            match next() % 4 {
                // changing at every sample
                0 => {
                    for _ in 0..length {
                        sample(next(), &mut ops, &mut encoder, &mut out);
                    }
                }
                // changing now and then
                1 => {
                    let mut value = next();
                    for _ in 0..length {
                        if next() % 7 == 0 {
                            value = next();
                        }
                        sample(value, &mut ops, &mut encoder, &mut out);
                    }
                }
                // standing still
                _ => {
                    let value = next();
                    for _ in 0..length {
                        sample(value, &mut ops, &mut encoder, &mut out);
                    }
                }
            }
            if stretch % 37 == 36 {
                let count = u64::from(next() % 3) * (u64::from(next()) << 16 | 1);
                let _ = writeln!(ops, "1{count:016x}");
                encoder.drop_samples(count, &mut out);
            }
            // a trigger now and then, in the middle of a block or right after one ended
            if stretch % 29 == 13 || stretch % 37 == 36 {
                let _ = writeln!(ops, "5{:016x}", 0);
                encoder.trigger(&mut out);
            }
            // a flush now and then: in a plain stretch, in runs, after a drop, twice in a row
            if stretch % 11 == 5 || stretch % 37 == 36 {
                let _ = writeln!(ops, "3{:016x}", 0);
                encoder.flush(&mut out);
                if stretch % 22 == 5 {
                    let _ = writeln!(ops, "3{:016x}", 0);
                    encoder.flush(&mut out);
                }
            }
        }
        if capture == 1 {
            // a run longer than one token of 16 channels holds
            for _ in 0..70_000 {
                sample(0x5A5A_5A5A, &mut ops, &mut encoder, &mut out);
            }
            // a drop right after a block's end, and two in a row
            let _ = writeln!(ops, "1{:016x}\n1{:016x}", 5, 0x1_0000_0000_u64);
            encoder.drop_samples(5, &mut out);
            encoder.drop_samples(0x1_0000_0000, &mut out);
        }
        let _ = writeln!(ops, "2{:016x}", 0);
        encoder.finish(&mut out);
    }
    // a flush and a trigger with nothing in work, then a finish with nothing in work but the
    // trigger's mark
    let _ = writeln!(ops, "3{:016x}", 0);
    encoder.flush(&mut out);
    let _ = writeln!(ops, "5{:016x}", 0);
    encoder.trigger(&mut out);
    let _ = writeln!(ops, "2{:016x}", 0);
    encoder.finish(&mut out);
    let _ = writeln!(ops, "f{:016x}", 0);

    for (name, text) in [("ops.hex", &ops), ("blocks.hex", &blocks)] {
        let path = std::path::Path::new(folder).join(name);
        if let Err(error) = std::fs::write(&path, text) {
            eprintln!("{} could not be written: {error}", path.display());
            return ExitCode::FAILURE;
        }
    }
    println!("{words}");
    ExitCode::SUCCESS
}

fn usage() -> ExitCode {
    eprintln!("usage: packed_vectors <4|8|16|32> <folder>");
    ExitCode::FAILURE
}
