// SPDX-License-Identifier: Apache-2.0

//! The fast design's report (`design::fast`), for the design's sources and its simulation.
//!
//! `design_report verilog`: gateware/fast/rtl/fast_report.v, the words of both builds' reports,
//! memory calibrated and not.
//! `design_report verilog release`: gateware/fast/rtl/fast_release_report.v, the same of the
//! first release's builds (`design::fast_release`).
//! `design_report verilog changes`: gateware/fast/rtl/fast_changes_report.v, the same of the test
//! builds with blocks of changes (`design::fast_changes`; issue #250).
//! `design_report verilog needed`: gateware/fast/rtl/fast_needed_report.v, the same of the builds
//! that send them only when needed (`design::fast_needed`).
//! `design_report verilog dla16`: gateware/fast/dla16/dla16_report.v, the same of that design for the
//! DLA-16 Plus (`design::fast_dla16`; issue #454), under the module name of the one before.
//! `design_report check <file> <pattern 0|1> <calibrated 0|1>`: reads the words a simulation
//! wrote (one hexadecimal word a line, the frame's words in order) with the reader the driver
//! uses, says what it found and whether it is the report expected.

use std::process::ExitCode;

use logica_fnirsi_dla_protocol::design::{self, Report};

/// What a generated module is: its name, the report it holds and the lines that say so.
struct Module {
    name: &'static str,
    report: fn(bool, bool) -> Report,
    about: &'static [&'static str],
}

const FAST: Module = Module {
    name: "fast_report",
    report: design::fast,
    about: &[
        "// The fast design's report (devices/fnirsi-dla/protocol, design::fast), written by",
        "// `cargo run -p logica-fnirsi-dla-protocol --example design_report verilog`: do not edit.",
    ],
};

const RELEASE: Module = Module {
    name: "fast_release_report",
    report: design::fast_release,
    about: &[
        "// The release builds' report (devices/fnirsi-dla/protocol, design::fast_release), written by",
        "// `cargo run -p logica-fnirsi-dla-protocol --example design_report verilog release`: do not",
        "// edit. What the first release offers (gateware/fast/README.md, \"The release build\"): as fast_report.v",
        "// but for the name, the version, the trigger (tag 9), the outputs (tag 11), the model (tag 16), 32 lanes at",
        "// divide 20 (50 MS/s) at the least, no rates that pack (tag 8) and the stock analyser's rates",
        "// (tag 13). This is the only place that holds the release to those rates: the design takes",
        "// every rate it can (rtl/fast_modes.v).",
    ],
};

const CHANGES: Module = Module {
    name: "fast_changes_report",
    report: design::fast_changes,
    about: &[
        "// The report of the builds with blocks of changes (devices/fnirsi-dla/protocol,",
        "// design::fast_changes; issue #250), written by",
        "// `cargo run -p logica-fnirsi-dla-protocol --example design_report verilog changes`: do not",
        "// edit. As fast_release_report.v but for the name, the blocks it sends (tag 15), by which Logica",
        "// knows how to read it, and the interface (tag 14), by which an older one refuses it.",
    ],
};

const NEEDED: Module = Module {
    name: "fast_needed_report",
    report: design::fast_needed,
    about: &[
        "// The report of the builds that send blocks of changes when needed (devices/fnirsi-dla/protocol,",
        "// design::fast_needed; issue #250), written by",
        "// `cargo run -p logica-fnirsi-dla-protocol --example design_report verilog needed`: do not",
        "// edit. As fast_changes_report.v but for the name, the version and the faster rates that are",
        "// gap-free only while the signal packs (tag 8).",
    ],
};

const DLA16: Module = Module {
    name: "fast_needed_report",
    report: design::fast_dla16,
    about: &[
        "// The report of the release design for the DLA-16 Plus (devices/fnirsi-dla/protocol,",
        "// design::fast_dla16; issue #454), written by",
        "// `cargo run -p logica-fnirsi-dla-protocol --example design_report verilog dla16`: do not",
        "// edit. As rtl/fast_needed_report.v but for the name, 16 inputs, no 32 lanes and the model. It has",
        "// that module's name, so that rtl/fast_design.v stays the same: a build takes one of the two.",
    ],
};

fn verilog(module: &Module) {
    let words = |pattern, calibrated| -> Vec<u32> {
        (module.report)(pattern, calibrated).encode().expect("the design's report encodes")
    };
    println!("// SPDX-License-Identifier: Apache-2.0");
    println!("//");
    for line in module.about {
        println!("{line}");
    }
    println!("// Constants for stream_core.v (REPORT = 1), which sends them in answer to a describe frame:");
    println!("// two reports, the memory calibrated or not, which differ in the memory's flags and the");
    println!("// checksum; word 0 in the lowest bits. `last` is the index of the checksum.");
    println!();
    println!("`default_nettype none");
    println!();
    println!("module {} #(", module.name);
    println!("    parameter PATTERN = 0           // 1: the build that sends the test pattern");
    println!(") (");
    println!("    output wire [32*64-1:0] uncalibrated,");
    println!("    output wire [32*64-1:0] calibrated,");
    println!("    output wire [5:0]       last");
    println!(");");
    for pattern in [false, true] {
        let which = if pattern { "PATTERN" } else { "INPUTS" };
        for calibrated in [false, true] {
            let words = words(pattern, calibrated);
            let state = if calibrated { "CAL" } else { "UNCAL" };
            if !calibrated {
                println!("    localparam {which}_WORDS = {};", words.len());
            }
            let body: Vec<String> = words.iter().rev().map(|word| format!("32'h{word:08x}")).collect();
            println!("    localparam [32*{}-1:0] {which}_{state} = {{", words.len());
            for (at, chunk) in body.chunks(4).enumerate() {
                let end = if (at + 1) * 4 >= body.len() { "" } else { "," };
                println!("        {}{end}", chunk.join(", "));
            }
            println!("    }};");
        }
    }
    println!("    localparam WORDS = PATTERN != 0 ? PATTERN_WORDS : INPUTS_WORDS;");
    println!("    localparam [32*64-1:0] UNCAL = PATTERN != 0 ? PATTERN_UNCAL : INPUTS_UNCAL;");
    println!("    localparam [32*64-1:0] CAL = PATTERN != 0 ? PATTERN_CAL : INPUTS_CAL;");
    println!("    assign last = WORDS - 1;");
    println!("    assign uncalibrated = UNCAL;");
    println!("    assign calibrated = CAL;");
    println!("endmodule");
    println!();
    println!("`default_nettype wire");
}

fn check(file: &str, pattern: bool, calibrated: bool) -> Result<String, String> {
    let text = std::fs::read_to_string(file).map_err(|error| format!("{file}: {error}"))?;
    let words: Vec<u32> = text
        .split_whitespace()
        .map(|word| u32::from_str_radix(word, 16).map_err(|error| format!("{word}: {error}")))
        .collect::<Result<_, _>>()?;
    let report = Report::decode(&words).map_err(|error| error.to_string())?;
    // the status after it, as the driver will read it; the testbench knows what must be in it
    let status = Report::status(&words).map_err(|error| error.to_string())?;
    let expected = design::fast(pattern, calibrated);
    let modes: Vec<String> = report
        .modes
        .iter()
        .map(|mode| {
            format!(
                "{} lanes at {} MS/s{}{}",
                mode.lanes,
                f64::from(report.base_rate_hz) / f64::from(mode.least_divide) / 1e6,
                if mode.only_top {
                    " only".to_string()
                } else {
                    format!(
                        " down to {} MS/s",
                        f64::from(report.base_rate_hz) / f64::from(report.most_divide) / 1e6
                    )
                },
                if mode.folds { ", folds 2 and 1" } else { "" }
            )
        })
        .chain(report.packs.iter().map(|packs| {
            format!(
                "{} lanes up to {} MS/s where the signal packs",
                packs.lanes,
                f64::from(report.base_rate_hz) / f64::from(packs.least_divide) / 1e6
            )
        }))
        .collect();
    let said = format!(
        "\"{}\" {}.{}.{}: {}; {} inputs{}; memory {:?}; {} frames refused",
        report.name,
        report.version[0],
        report.version[1],
        report.version[2],
        modes.join(", "),
        report.inputs,
        if report.any_inputs { ", any" } else { "" },
        report.memory,
        status.refused
    );
    if report == expected {
        Ok(format!("{} words, read: {said}. PASS", words.len()))
    } else {
        Err(format!("read {said}, which is not the report expected: {expected:?}"))
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let flag = |at: usize| args.get(at).is_some_and(|arg| arg == "1");
    match args.first().map(String::as_str) {
        Some("verilog") => {
            verilog(match args.get(1).map(String::as_str) {
                Some("release") => &RELEASE,
                Some("changes") => &CHANGES,
                Some("needed") => &NEEDED,
                Some("dla16") => &DLA16,
                _ => &FAST,
            });
            ExitCode::SUCCESS
        }
        Some("check") if args.len() == 4 => match check(&args[1], flag(2), flag(3)) {
            Ok(line) => {
                println!("{line}");
                ExitCode::SUCCESS
            }
            Err(line) => {
                println!("FAIL: {line}");
                ExitCode::FAILURE
            }
        },
        _ => {
            eprintln!(
                "usage: design_report verilog [release|changes|needed|dla16] | design_report check <file> <pattern 0|1> <calibrated 0|1>"
            );
            ExitCode::FAILURE
        }
    }
}
