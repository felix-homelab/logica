// SPDX-License-Identifier: Apache-2.0

//! Makes a firmware package (`devices/fnirsi-dla/docs/package.md`) and says what is in one. It
//! works on files only and never talks to a device.
//!
//! `package write <folder> <application.bin> <design.bin> version=X.Y.Z interface=N [options]`:
//! writes `logica-dla32-X.Y.Z.fw` into the folder, over an older one. `interface` is the number
//! the design's report gives (1 when it gives none); another one than the firmware's is refused.
//! Options: `design=<name>` (the name in the design's report), `commit=<40 hex digits>` (what both
//! images were built from), `model=dla16` (dla32 when not said), `test` (a package no analyser is
//! to get). A package for a model our firmware has never run on is marked so by itself.
//!
//! `package show <file>`: checks a package and lists what is in it.

use std::path::Path;
use std::process::ExitCode;

use logica_fnirsi_dla_protocol::boot::{PROTOCOL_VERSION, crc32};
use logica_fnirsi_dla_protocol::ours::{MODEL_DLA16, MODEL_DLA32, model_name};
use logica_fnirsi_dla_protocol::package::{MOST_BYTES, Package, RAN_ON};

const USAGE: &str = "usage: package write <folder> <application.bin> <design.bin> version=X.Y.Z interface=N \
                     [design=<name>] [commit=<40 hex digits>] [model=dla16|dla32] [test]\n       \
                     package show <file>";
/// What the build gives for the PGL22G today. Another size is allowed and said: the suite's
/// `.sbit` differs from its `.bin`, which is the one that goes into the flash.
const USUAL_FPGA_BYTES: usize = 763_724;

fn read(path: &str) -> Result<Vec<u8>, String> {
    let said = |error| format!("{path}: {error}");
    let length = std::fs::metadata(path).map_err(said)?.len();
    if length > MOST_BYTES as u64 {
        return Err(format!("{path} is {length} bytes, more than a package or an image can be."));
    }
    std::fs::read(path).map_err(said)
}

fn version(text: &str) -> Result<[u8; 3], String> {
    let parts: Option<Vec<u8>> = text.split('.').map(|part| part.parse().ok()).collect();
    parts
        .and_then(|parts| parts.try_into().ok())
        .ok_or_else(|| format!("{text} is not a version: three numbers up to 255, such as 0.1.0."))
}

fn commit(text: &str) -> Result<[u8; 20], String> {
    let wrong = || format!("{text} is not a commit: 40 hexadecimal digits.");
    if text.len() != 40 || !text.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(wrong());
    }
    let mut commit = [0; 20];
    for (at, byte) in commit.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&text[2 * at..2 * at + 2], 16).map_err(|_| wrong())?;
    }
    Ok(commit)
}

fn show(package: &Package<'_>) {
    let [major, minor, patch] = package.version;
    let model = model_name(package.model).map_or("unknown model", |(name, _)| name);
    println!("Firmware {major}.{minor}.{patch} for the {model} (model byte {:#04x})", package.model);
    if package.test {
        println!("  A TEST package: not for an analyser");
    }
    if package.never_ran() {
        println!("  EXPERIMENTAL: Logica's firmware has never run on this model");
    }
    for (what, bytes) in [("MCU firmware", package.application), ("FPGA image", package.fpga)] {
        println!("  {what}: {} bytes, CRC-32 {:#010x}", bytes.len(), crc32(bytes));
    }
    println!("  design: {}, interface {}", package.design.unwrap_or("not named"), package.interface);
    println!("  bootloader protocol: {} or later", package.bootloader_protocol);
    match package.commit {
        Some(commit) => {
            let hex: String = commit.iter().map(|byte| format!("{byte:02x}")).collect();
            println!("  built from commit {hex}");
        }
        None => println!("  built from: not said"),
    }
}

fn write(folder: &str, application: &str, fpga: &str, options: &[String]) -> Result<(), String> {
    let (application, fpga) = (read(application)?, read(fpga)?);
    let (mut said_version, mut interface) = (None, None);
    let mut package = Package {
        model: MODEL_DLA32,
        version: [0; 3],
        bootloader_protocol: PROTOCOL_VERSION,
        interface: 0,
        application: &application,
        fpga: &fpga,
        design: None,
        commit: None,
        test: false,
        marked_never_ran: false,
    };
    for option in options {
        match option.split_once('=').unwrap_or((option, "")) {
            ("version", text) => said_version = Some(version(text)?),
            ("interface", text) => {
                interface = Some(text.parse().map_err(|_| format!("{text} is not an interface number."))?);
            }
            ("design", name) => package.design = Some(name),
            ("commit", text) => package.commit = Some(commit(text)?),
            ("model", "dla32") => package.model = MODEL_DLA32,
            ("model", "dla16") => package.model = MODEL_DLA16,
            ("test", "") => package.test = true,
            _ => return Err(format!("{option} is not an option.\n{USAGE}")),
        }
    }
    package.version = said_version.ok_or("Say the package's version: version=X.Y.Z.")?;
    package.interface = interface.ok_or("Say the design's interface number: interface=N.")?;
    package.marked_never_ran = !RAN_ON.contains(&package.model);
    let file = package.encode().map_err(|error| error.to_string())?;
    let path = Path::new(folder).join(package.file_name());
    std::fs::write(&path, &file).map_err(|error| format!("{}: {error}", path.display()))?;
    println!("Wrote {}, {} bytes.", path.display(), file.len());
    show(&package);
    if fpga.len() != USUAL_FPGA_BYTES {
        println!(
            "Note: the FPGA image is not {USUAL_FPGA_BYTES} bytes, as our builds give it. It has to be the .bin of the build, not the .sbit."
        );
    }
    Ok(())
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let done = match args.as_slice() {
        [verb, folder, application, fpga, options @ ..] if verb == "write" => {
            write(folder, application, fpga, options)
        }
        [verb, path] if verb == "show" => read(path).and_then(|file| {
            Package::decode(&file).map(|package| show(&package)).map_err(|error| error.to_string())
        }),
        _ => Err(USAGE.to_string()),
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("{why}");
            ExitCode::FAILURE
        }
    }
}
