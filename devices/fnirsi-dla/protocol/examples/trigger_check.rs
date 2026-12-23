// SPDX-License-Identifier: Apache-2.0

//! Checks where the gateware's trigger fired in its simulation against the reference:
//!
//! ```text
//! cargo run -p logica-fnirsi-dla-protocol --example trigger_check -- <vectors> <fired>
//! ```
//!
//! `<vectors>` is a file of `trigger_vectors`; `<fired>` has a line for each of its cases, in
//! order: the index of the sample the design fired on in hexadecimal, `ffffffff` for none. The
//! reference runs again from the table and the samples. Prints "PASS" and how many cases fired,
//! or "FAIL" and the first case that differs.

use std::process::ExitCode;

use logica_fnirsi_dla_protocol::settings::TriggerTable;
use logica_fnirsi_dla_protocol::trigger::Trigger;

fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let [vectors, fired] = arguments.as_slice() else {
        eprintln!("usage: trigger_check <vectors> <fired>");
        return ExitCode::from(2);
    };
    match check(vectors, fired) {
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

fn read(path: &str) -> Result<String, String> {
    std::fs::read_to_string(path).map_err(|error| format!("{path} cannot be read: {error}"))
}

fn check(vectors: &str, fired: &str) -> Result<String, String> {
    let expected = reference(&read(vectors)?)?;
    let fired = read(fired)?;
    let found: Vec<u32> = fired
        .split_whitespace()
        .map(|line| u32::from_str_radix(line, 16).map_err(|_| format!("{line:?} is not an index")))
        .collect::<Result<_, _>>()?;
    let text = |at: u32| if at == u32::MAX { "nothing".to_owned() } else { format!("sample {at}") };
    if let Some(case) = expected.iter().zip(&found).position(|(ours, theirs)| ours != theirs) {
        return Err(format!(
            "case {case}: the design fired on {}, the reference on {}",
            text(found[case]),
            text(expected[case])
        ));
    }
    if found.len() != expected.len() {
        return Err(format!("{} cases were answered of {}", found.len(), expected.len()));
    }
    let some = expected.iter().filter(|&&at| at != u32::MAX).count();
    Ok(format!("{} cases, {some} of them fire", expected.len()))
}

/// Where the reference fires in each case of the vectors.
fn reference(vectors: &str) -> Result<Vec<u32>, String> {
    let (mut table, mut from, mut samples) = (Vec::new(), 0, Vec::new());
    let mut fired = Vec::new();
    for line in vectors.lines() {
        let number = u64::from_str_radix(line, 16).map_err(|_| format!("{line:?} is not hexadecimal"))?;
        #[allow(clippy::cast_possible_truncation)]
        let value = number as u32;
        match number >> 32 {
            1 => table.push(value),
            2 => from = value,
            3 => samples.push(value),
            4 => {
                let table_read = TriggerTable::from_words(&table).map_err(|error| error.to_string())?;
                let at = Trigger::find(&table_read, u64::from(from), samples.drain(..))
                    .map_err(|error| error.to_string())?;
                let at = at.map_or(u32::MAX, |at| u32::try_from(at).unwrap_or(u32::MAX));
                if at != value {
                    return Err(format!("the vectors' case {} does not hold its own answer", fired.len()));
                }
                fired.push(at);
                table.clear();
            }
            0xF => return Ok(fired),
            _ => return Err(format!("{line:?} has no kind of the vectors")),
        }
    }
    Err("the vectors end without their last line".into())
}
