// SPDX-License-Identifier: Apache-2.0

//! Reads the settings frames a simulation of the design took and refused
//! (gateware/fast/sim/settings_tb.v) with the readers of this crate, and checks that the design
//! agrees with them: which frames it takes, and what its status, trigger table, outputs and
//! light are after each.
//!
//! `settings_check <file> <takes>`: `takes` as the design's parameter TAKES (bit 0 trigger tables,
//! 1 outputs, 2 light; a frame for a part it leaves out is refused).

use std::process::ExitCode;

use logica_fnirsi_dla_protocol::design::Status;
use logica_fnirsi_dla_protocol::settings::{
    LIGHT, Light, OUTPUTS_FRAME, Outputs, TRIGGER_TABLE, TriggerTable, start_settings,
};

#[derive(Default)]
struct Design {
    status: Status,
    table: Vec<u32>,
    outputs: Outputs,
    light: Option<Light>,
}

impl Design {
    /// What a frame does to a design that takes frames as this crate reads them.
    fn frame(&mut self, user: u32, crc_right: bool, words: &[u32], takes: u32) {
        let has = |bit: u32| takes >> bit & 1 != 0;
        let taken = crc_right
            && match user {
                1 => {
                    self.status.start = start_settings(words).nonce;
                    true
                }
                2 | 3 => true,
                TRIGGER_TABLE if has(0) => TriggerTable::from_words(words).is_ok_and(|table| {
                    self.status.trigger_table = table.nonce;
                    self.table = words[..5 + 4 * table.levels.len()].to_vec();
                    true
                }),
                OUTPUTS_FRAME if has(1) => Outputs::from_words(words).is_ok_and(|outputs| {
                    self.status.outputs = outputs.nonce;
                    self.status.outputs_on =
                        outputs.outputs.iter().rev().fold(0, |on, output| on << 1 | u8::from(output.on));
                    self.outputs = outputs;
                    true
                }),
                LIGHT if has(2) => Light::from_words(words).is_ok_and(|(light, _)| {
                    self.light = Some(light);
                    true
                }),
                _ => false,
            };
        if !taken {
            self.status.refused += 1;
        }
    }

    /// The lines the simulation writes after a frame.
    fn lines(&self) -> [String; 4] {
        let hex = |words: &[u32]| words.iter().map(|word| format!(" {word:08x}")).collect::<String>();
        let outputs: String = self
            .outputs
            .outputs
            .iter()
            .map(|output| format!(" {:07x} {:07x}", output.period, output.high))
            .collect();
        [
            format!("status{}", hex(&self.status.encode())),
            format!("table{}", hex(&self.table)),
            format!("outputs {} {}{outputs}", self.status.outputs_on, u8::from(self.outputs.align)),
            format!("light {} {}", u8::from(self.light.is_some()), self.light.map_or(0, |light| light as u8)),
        ]
    }
}

fn check(file: &str, takes: u32) -> Result<String, String> {
    let text = std::fs::read_to_string(file).map_err(|error| format!("{file}: {error}"))?;
    let lines: Vec<&str> = text.lines().collect();
    let mut design = Design::default();
    let mut frames = 0;
    for five in lines.chunks(5) {
        let mut parts = five[0].split(' ');
        let header = (parts.next(), parts.next().and_then(|user| user.parse().ok()), parts.next());
        let (Some("frame"), Some(user), Some(crc_right)) = header else {
            return Err(format!("frame {frames}: not a frame: {}", five[0]));
        };
        let words: Vec<u32> = parts
            .map(|word| u32::from_str_radix(word, 16).map_err(|error| format!("{word}: {error}")))
            .collect::<Result<_, _>>()?;
        design.frame(user, crc_right == "1", &words, takes);
        let expected = design.lines();
        if five[1..] != expected {
            return Err(format!(
                "frame {frames}, {}: the design has {:?}, expected {expected:?}",
                five[0],
                &five[1..]
            ));
        }
        frames += 1;
    }
    if frames == 0 {
        return Err("no frames".to_string());
    }
    Ok(format!("{frames} frames, {} refused, as the protocol crate reads them", design.status.refused))
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (Some(file), Some(takes)) = (args.first(), args.get(1).and_then(|takes| takes.parse().ok())) else {
        eprintln!("usage: settings_check <file> <takes>");
        return ExitCode::FAILURE;
    };
    match check(file, takes) {
        Ok(line) => {
            println!("PASS: {line}");
            ExitCode::SUCCESS
        }
        Err(line) => {
            println!("FAIL: {line}");
            ExitCode::FAILURE
        }
    }
}
