// SPDX-License-Identifier: Apache-2.0

//! Writes what the gateware's trigger is checked against: cases of a trigger table, the samples
//! and the sample the reference ([`Trigger`]) fires on.
//!
//! ```text
//! cargo run -p logica-fnirsi-dla-protocol --example trigger_vectors -- <folder> [random cases] [seed]
//! ```
//!
//! It writes `vectors.hex`, a line of which is one 36-bit number for `$readmemh`, the kind in the
//! top 4 bits and a value in the other 32 (`docs/packed-stream.md`, "The trigger"), and prints
//! the number of lines and of cases.

use std::fmt::Write as _;
use std::process::ExitCode;

use logica_fnirsi_dla_protocol::settings::{Condition, Level, TriggerTable};
use logica_fnirsi_dla_protocol::trigger::Trigger;

use Condition::{Change, Falling, High, Low, Off, Rising};

fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let number = |at: usize, otherwise: u32| arguments.get(at).map_or(Some(otherwise), |a| a.parse().ok());
    let (Some(folder), Some(random), Some(seed), true) =
        (arguments.first(), number(1, 200), number(2, 0x2026_1223), arguments.len() <= 3)
    else {
        eprintln!("usage: trigger_vectors <folder> [random cases] [seed]");
        return ExitCode::from(2);
    };

    let mut cases = directed();
    cases.extend(random_cases(random, seed));
    let (mut text, mut fired) = (String::new(), 0);
    for case in &cases {
        let words = case.table.words().expect("a case's table is one a frame holds");
        for word in words {
            let _ = writeln!(text, "1{word:08x}");
        }
        let _ = writeln!(text, "2{:08x}", case.from);
        for sample in &case.samples {
            let _ = writeln!(text, "3{sample:08x}");
        }
        let found = Trigger::find(&case.table, u64::from(case.from), case.samples.iter().copied())
            .expect("the table was taken above");
        fired += u32::from(found.is_some());
        let found = found.map_or(u32::MAX, |at| u32::try_from(at).expect("a case is short"));
        let _ = writeln!(text, "4{found:08x}");
    }
    text.push_str("f00000000\n");

    if let Err(error) = std::fs::write(format!("{folder}/vectors.hex"), &text) {
        eprintln!("the vectors cannot be written: {error}");
        return ExitCode::FAILURE;
    }
    println!("{} lines, {} cases, {fired} of them fire", text.lines().count(), cases.len());
    ExitCode::SUCCESS
}

struct Case {
    table: TriggerTable,
    from: u32,
    samples: Vec<u32>,
}

fn level(conditions: &[(usize, Condition)], count: u8) -> Level {
    let mut inputs = [Off; 32];
    for &(input, condition) in conditions {
        inputs[input] = condition;
    }
    Level { inputs, count }
}

fn case(levels: Vec<Level>, from: u32, samples: Vec<u32>) -> Case {
    Case { table: TriggerTable { levels, nonce: 1 }, from, samples }
}

/// The cases that have to be met, whatever the random ones hit.
fn directed() -> Vec<Case> {
    let toggling: Vec<u32> = (0..600).map(|n| n & 1).collect();
    let step = |at: u32| (0..300).map(|n| u32::from(n >= at)).collect::<Vec<_>>();
    let mut cases = Vec::new();
    // a match at each of 8 places, and one sample too early to count
    for place in 0..8 {
        cases.push(case(vec![level(&[(0, Rising)], 1)], 250, step(250 + place)));
    }
    cases.push(case(vec![level(&[(0, Rising)], 1)], 250, step(249)));
    // 16 levels completed back to back, and the most a level counts
    cases.push(case(vec![level(&[(0, Change)], 1); 16], 250, toggling.clone()));
    cases.push(case(vec![level(&[(0, Rising)], 255)], 0, toggling.clone()));
    // levels only: true at once, then each time it becomes true; no condition at all
    cases.push(case(vec![level(&[(0, High)], 3)], 251, toggling.clone()));
    cases.push(case(vec![level(&[], 1), level(&[], 1)], 250, toggling.clone()));
    cases.push(case(vec![level(&[], 2)], 250, toggling.clone()));
    // every code at once on inputs far apart, with the last input among them
    let codes = [(0, Low), (7, High), (15, Rising), (16, Falling), (31, Change)];
    let mut samples = vec![1 << 16; 300];
    samples[270..].fill(1 << 7 | 1 << 15 | 1 << 31);
    cases.push(case(vec![level(&codes, 1)], 250, samples));
    cases
}

fn random_cases(how_many: u32, seed: u32) -> Vec<Case> {
    let mut state = seed;
    let mut next = move |below: u32| {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (state >> 8) % below
    };
    (0..how_many)
        .map(|_| {
            // a few inputs carry the conditions and the changes, so that tables do fire
            let used = [next(8), 8 + next(8), 16 + next(8), 24 + next(8)].map(|input| input as usize);
            let most = if next(8) == 0 { 16 } else { 3 };
            let levels = (0..=next(most))
                .map(|_| {
                    let conditions: Vec<(usize, Condition)> = (0..next(3))
                        .map(|_| {
                            let condition = [Low, High, Off, Rising, Falling, Change][next(6) as usize];
                            (used[next(4) as usize], condition)
                        })
                        .collect();
                    level(&conditions, 1 + u8::try_from(next(3)).expect("under 3"))
                })
                .collect();
            // busy and quiet inputs
            let often = [2, 3, 9, 40][next(4) as usize];
            let mut sample = 0;
            let samples = (0..1200)
                .map(|_| {
                    if next(often) == 0 {
                        sample ^= 1 << used[next(4) as usize];
                    }
                    sample
                })
                .collect();
            case(levels, next(300), samples)
        })
        .collect()
}
