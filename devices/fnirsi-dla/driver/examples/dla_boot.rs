//! A standalone flasher for our own bootloader (`firmware/bootloader`). It is **not an engine
//! command and is not reachable through MCP**: it is a tool for the maintainer. The app's
//! firmware update (ADR 0016) uses the same update logic, not this program. Its reading
//! commands, `install` and `restart` have run against a DLA-32 Plus; its other writing
//! commands were only run there through the app. `trial-sector`, `rewrite-u38` and `hang` are
//! the steps of `devices/fnirsi-dla/docs/first-flash-write.md`; none has run on a device.
//!
//! ```text
//! cargo run -p logica-fnirsi-dla --example dla_boot -- describe
//! cargo run -p logica-fnirsi-dla --example dla_boot -- check code 0x1000 0x100
//! cargo run -p logica-fnirsi-dla --example dla_boot -- check fpga 0 0x1000
//! cargo run -p logica-fnirsi-dla --example dla_boot -- verify application.bin
//! cargo run -p logica-fnirsi-dla --example dla_boot -- commit application.bin [--write] [--kind vendor|ours [--watchdog]]
//! cargo run -p logica-fnirsi-dla --example dla_boot -- install application.bin [--write] [--kind vendor|ours [--watchdog]]
//! cargo run -p logica-fnirsi-dla --example dla_boot -- fpga fpga.bin application.bin [--write] [--kind vendor|ours [--watchdog]]
//! cargo run -p logica-fnirsi-dla --example dla_boot -- stay [--write]
//! cargo run -p logica-fnirsi-dla --example dla_boot -- leave [--write]
//! cargo run -p logica-fnirsi-dla --example dla_boot -- restart [--write]
//! cargo run -p logica-fnirsi-dla --example dla_boot -- enter [--write]
//! cargo run -p logica-fnirsi-dla --example dla_boot -- replace bootloader.bin [--write]
//! cargo run -p logica-fnirsi-dla --example dla_boot -- trial-sector [--write]
//! cargo run -p logica-fnirsi-dla --example dla_boot -- rewrite-u38 firmware.bin [--write]
//! cargo run -p logica-fnirsi-dla --example dla_boot -- hang [--write]
//! ```
//!
//! It finds `1a86:5537`, asks `0x81` and `0xC0`, and goes on only if that is our bootloader
//! (byte 9 of the version reply is 2 and the protocol version is 1). Without `--write` every
//! command only reads: it says what it would do and what the flash holds now. With `--write` it
//! says what it is about to do and then does it. Inputs are plain binary images, or a firmware
//! file with both images (FNIRSI's), from which each command takes the one it needs; a package of
//! ours (`logica-dla32-X.Y.Z.fw`) is refused, it is for the app's update. The application is linked
//! at `0x1000`, and an image is filled with `0xFF` up to a multiple of 4 bytes.
//!
//! `--kind` says whose application it is (FNIRSI's without it) and with that what the record gets:
//! the watchdog is started only for ours, and only when `--watchdog` asks for it, because that
//! path has not run on a device yet. Nothing is taken over from the record before.
//!
//! The bootloader does not start an application that is not the committed one, so a stopped
//! update ends in the bootloader and can be repeated. On Windows the device needs WinUSB, as for
//! the other examples.

use std::io::Write as _;
use std::process::ExitCode;

use logica_device::usb::NusbTransport;
use logica_fnirsi_dla::boot::{
    BootError, Bootloader, Hang, Image, Kind, Link, Memory, Pair, Progress, Stage, TRIAL_SECTOR, UsbLink,
    Verification, hang, model_report, rewrite_refusal,
};
use logica_fnirsi_dla::boot_wire::{self as wire, Description, KIND_VENDOR};
use logica_fnirsi_dla::firmware::Package;
use logica_fnirsi_dla::mcu;

const USAGE: &str = "\
usage: dla_boot <subcommand> [--write] [--kind vendor|ours [--watchdog]]
  describe                                what the bootloader waits for and which record is in force
  check <code|fpga> <address> <length>    the CRC-32 of a range (multiples of 4)
  verify <application.bin>                compare the application with the flash (reads only)
  commit <application.bin>                commit what is in the flash already
  install <application.bin>               erase, program, check and commit the application
  fpga <image.bin> <application.bin>      write the FPGA image around the installed application
  stay | leave                            stay in the bootloader at the next start, or start the application
  restart                                 restart the analyser
  enter                                   send an analyser that runs its application into the bootloader
  replace <bootloader.bin>                replace the bootloader itself with a new one of ours
  trial-sector                            the first write of U38: the one sector at 0xfff000, erased again
  rewrite-u38 <firmware file>             write all of the file's FPGA image over the same one in U38
  hang                                    make a bench build of our firmware hang, to try the watchdog
<application.bin> and <image.bin> may be FNIRSI's firmware file with both images, not a package of Logica (.fw).
Everything that writes needs --write; without it the command only reads and says what it would do.";

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}

struct Options {
    write: bool,
    kind: Kind,
    words: Vec<String>,
}

fn options() -> Result<Options, String> {
    let mut options = Options { write: false, kind: Kind::Vendor, words: Vec::new() };
    let mut watchdog = false;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--write" => options.write = true,
            "--kind" => {
                options.kind = match args.next().as_deref() {
                    Some("vendor") => Kind::Vendor,
                    Some("ours") => Kind::Ours { watchdog: false },
                    _ => return Err("--kind is vendor (FNIRSI's application) or ours.".into()),
                };
            }
            "--watchdog" => watchdog = true,
            "-h" | "--help" => return Err(USAGE.into()),
            flag if flag.starts_with("--") => return Err(format!("Unknown option {flag}.\n{USAGE}")),
            _ => options.words.push(arg),
        }
    }
    if watchdog {
        if options.kind == Kind::Vendor {
            return Err("--watchdog goes with --kind ours: whether FNIRSI's application feeds the watchdog is not known, and if it does not, it is reset at every start.".into());
        }
        options.kind = Kind::Ours { watchdog };
    }
    Ok(options)
}

fn number(text: &str) -> Result<u32, String> {
    let parsed = match text.strip_prefix("0x") {
        Some(hex) => u32::from_str_radix(hex, 16),
        None => text.parse(),
    };
    parsed.map_err(|_| format!("{text} is not a number (decimal or 0x hex)."))
}

fn read(path: &str) -> Result<Vec<u8>, String> {
    std::fs::read(path).map_err(|error| format!("{path} could not be read: {error}."))
}

/// The image a command needs from a file: of a firmware file the one with that name, else the
/// whole file.
fn image(path: &str, part: fn(Package<'_>) -> (String, Vec<u8>)) -> Result<Vec<u8>, String> {
    let file = read(path)?;
    Ok(match Package::recognise(&file)? {
        Some(package) => {
            let (label, bytes) = part(package);
            println!("{path} is a firmware file; taken from it: {label}.");
            bytes
        }
        None => file,
    })
}

fn application(path: &str) -> Result<Image, String> {
    let bytes = image(path, |package| (package.application.label, package.application.bytes.to_vec()))?;
    Image::application(&bytes).map_err(failed)
}

fn fpga(path: &str) -> Result<Image, String> {
    let bytes = image(path, |package| (package.fpga.label, package.fpga.bytes.to_vec()))?;
    Image::fpga(&bytes).map_err(failed)
}

fn failed(error: BootError) -> String {
    error.to_string()
}

fn run() -> Result<(), String> {
    let options = options()?;
    let words: Vec<&str> = options.words.iter().map(String::as_str).collect();
    let [command, rest @ ..] = words.as_slice() else {
        return Err(USAGE.into());
    };
    // Read the files first, so that a wrong path does not need the analyser.
    let plan = match (*command, rest) {
        ("describe", []) | ("stay", []) | ("leave", []) | ("restart", []) | ("trial-sector", []) => {
            Plan::Simple
        }
        ("hang", []) => Plan::Hang,
        ("rewrite-u38", [path]) => {
            if options.kind != Kind::Vendor {
                return Err("rewrite-u38 is for FNIRSI's file, which is never recorded as ours.".into());
            }
            let file = read(path)?;
            let package =
                Package::recognise(&file)?.ok_or("rewrite-u38 takes a firmware file with both images.")?;
            println!("{path}: {} and {}.", package.application.label, package.fpga.label);
            Plan::Rewrite(Pair {
                application: Image::application(package.application.bytes).map_err(failed)?,
                fpga: Image::fpga(package.fpga.bytes).map_err(failed)?,
                kind: Kind::Vendor,
            })
        }
        ("check", [memory, address, length]) => {
            let memory = match *memory {
                "code" => Memory::Code,
                "fpga" => Memory::Fpga,
                other => return Err(format!("{other} is not a memory: use code or fpga.")),
            };
            Plan::Check(memory, number(address)?, number(length)?)
        }
        ("verify" | "commit" | "install", [path]) => Plan::Application(application(path)?),
        ("enter", []) => Plan::Enter,
        ("replace", [path]) => Plan::Replace(read(path)?),
        ("fpga", [image, installed]) => Plan::Fpga(fpga(image)?, application(installed)?),
        _ => return Err(USAGE.into()),
    };

    let transport = NusbTransport::open(0x1a86, 0x5537)
        .map_err(|error| error.0)?
        .ok_or("No analyser with USB ID 1a86:5537 is connected.")?;
    if matches!(plan, Plan::Enter) {
        return enter(UsbLink::new(transport), &options);
    }
    if matches!(plan, Plan::Hang) {
        return make_hang(UsbLink::new(transport), &options);
    }
    let mut bootloader = Bootloader::identify(UsbLink::new(transport)).map_err(failed)?;
    let description = bootloader.describe().map_err(failed)?;
    show(&description);
    match bootloader.model_word() {
        Ok(word) => println!("{}", model_report(word)),
        Err(error) => println!("Factory word with the model byte: not read ({error})"),
    }

    match (*command, plan) {
        ("describe", _) => {}
        ("check", Plan::Check(memory, address, length)) => {
            let crc = bootloader.check(memory, address, length).map_err(failed)?;
            println!("CRC-32 of {length} bytes from {address:#x}: {crc:#010x}");
        }
        ("verify", Plan::Application(image)) => {
            let check = bootloader.verify(Memory::Code, wire::APPLICATION_START, &image).map_err(failed)?;
            show_verification("application", &image, &check);
        }
        ("commit", Plan::Application(image)) => {
            let check = bootloader.verify(Memory::Code, wire::APPLICATION_START, &image).map_err(failed)?;
            show_verification("application", &image, &check);
            if !check.matches() {
                return Err("The flash does not hold this file, so the bootloader would refuse the commit. Use install to write it.".into());
            }
            warn_of_fpga(&mut bootloader)?;
            if need_write(
                &options,
                "commit a record for this application (in the code flash at 0x64000; nothing else changes)",
            ) {
                bootloader.commit(&image, options.kind).map_err(failed)?;
                println!("Committed.");
            }
        }
        ("install", Plan::Application(image)) => {
            let check = bootloader.verify(Memory::Code, wire::APPLICATION_START, &image).map_err(failed)?;
            show_verification("application", &image, &check);
            println!(
                "Installing would erase {} sectors from {:#x} and program {} bytes in pages of 256, check the range, then commit.",
                image.sectors(),
                wire::APPLICATION_START,
                image.length()
            );
            warn_of_fpga(&mut bootloader)?;
            if need_write(
                &options,
                "erase and program the application from 0x1000, then commit it at 0x64000",
            ) {
                bootloader.install(&image, options.kind, &mut progress()).map_err(failed)?;
                println!("\nInstalled and committed. Use restart to start it.");
            }
        }
        ("fpga", Plan::Fpga(image, application)) => {
            let flash =
                bootloader.verify(Memory::Code, wire::APPLICATION_START, &application).map_err(failed)?;
            show_verification("application", &application, &flash);
            let u38 = bootloader.verify(Memory::Fpga, 0, &image).map_err(failed)?;
            show_verification("FPGA image in U38", &image, &u38);
            // the update below writes an application that differs too; this command is for U38 only
            if !flash.matches() {
                return Err("The application file is not what the flash holds, so the FPGA update would be refused. Install the application first.".into());
            }
            println!(
                "Updating would take \"FPGA image whole\" out of the record in force, erase {} sectors of U38 and program {} bytes, check them, then commit the application with the flag.",
                image.sectors(),
                image.length()
            );
            if need_write(&options, "write the FPGA image into U38 from address 0, and the record at 0x64000")
            {
                let pair = Pair { application, fpga: image, kind: options.kind };
                let mut held = bootloader.compare(&pair).map_err(failed)?;
                // written also when U38 holds it already: that is what the command is asked for
                held.fpga = false;
                let mut show = progress();
                bootloader
                    .update(&pair, &held, &mut |stage| match stage {
                        Stage::Mark => {}
                        Stage::Fpga(step) | Stage::Application(step) => show(step),
                        Stage::Commit => show(Progress::Commit),
                    })
                    .map_err(failed)?;
                println!("\nThe FPGA image is written, checked and committed.");
            }
        }
        ("stay" | "leave", _) => {
            let stay = *command == "stay";
            let now = bootloader.stays().map_err(failed)?;
            println!(
                "The boot selection now says to {}.",
                if now { "stay in the bootloader" } else { "start the application" }
            );
            if need_write(
                &options,
                if stay {
                    "store \"stay in the bootloader\" in the settings block at 0x66000"
                } else {
                    "store \"start the application\" in the settings block at 0x66000"
                },
            ) {
                bootloader.set_boot_selection(stay).map_err(failed)?;
                println!("Stored.");
            }
        }
        ("trial-sector", _) => {
            let look = bootloader.trial_look().map_err(failed)?;
            match look.refusal() {
                Some(why) => return Err(why),
                None => println!("The sector at {TRIAL_SECTOR:#08x} of U38 is erased."),
            }
            if need_write(
                &options,
                "erase the 4 KiB at 0xfff000 of U38 (the flash with the FPGA image), program them with a test pattern, compare, and erase them again. Nothing else is written",
            ) {
                bootloader.trial_sector(&mut progress()).map_err(failed)?;
                println!(
                    "\nThe trial sector was written, read back right, erased again and reads as erased."
                );
            }
        }
        ("rewrite-u38", Plan::Rewrite(pair)) => {
            let held = bootloader.compare(&pair).map_err(failed)?;
            let matches = |same| if same { "matches" } else { "differs from" };
            println!(
                "The FPGA image of the file {} U38 ({} bytes, CRC-32 {:#010x}).",
                matches(held.fpga),
                pair.fpga.length(),
                pair.fpga.crc()
            );
            println!("The application of the file {} the code flash.", matches(held.application));
            if let Some(why) = rewrite_refusal(&held) {
                return Err(why.to_string());
            }
            println!(
                "Writing would erase and program all {} sectors of U38 from address 0{}, then commit the application as FNIRSI's.",
                pair.fpga.sectors(),
                if held.application {
                    String::new()
                } else {
                    format!(", and {} sectors of the code flash from 0x1000", pair.application.sectors())
                }
            );
            if need_write(&options, "write the FPGA image of this file into U38") {
                let mut show = progress();
                bootloader
                    .rewrite_u38(&pair, &mut |stage| match stage {
                        Stage::Mark => {}
                        Stage::Fpga(step) | Stage::Application(step) => show(step),
                        Stage::Commit => show(Progress::Commit),
                    })
                    .map_err(failed)?;
                println!("\nU38 is written and reads back right, and the record is committed.");
            }
        }
        ("replace", Plan::Replace(new)) => {
            println!(
                "
The new bootloader is {} bytes, CRC-32 {:#010x}.",
                new.len(),
                wire::crc32(&new)
            );
            println!("In place now: CRC-32 {:#010x} over the same length.", {
                let length = u32::try_from(new.len().next_multiple_of(4)).unwrap_or(0);
                bootloader.check(Memory::Code, 0, length).map_err(failed)?
            });
            if need_write(
                &options,
                "program the new bootloader into the sector at 0x63000, check it, and have the bootloader replace itself with it. Keep the analyser plugged in: if the power goes while it replaces itself, the way back is SW4 and the factory bootloader",
            ) {
                bootloader.replace(&new, &mut progress()).map_err(failed)?;
                println!(
                    "
The new bootloader is in place and reads back right. It runs from the next start: use restart --write."
                );
            }
        }
        ("restart", _) => {
            if need_write(
                &options,
                "restart the analyser (the bootloader will answer no more until it is back)",
            ) {
                bootloader.restart().map_err(failed)?;
                println!("Restart sent. The analyser comes back on its own.");
            }
        }
        _ => return Err(USAGE.into()),
    }
    Ok(())
}

/// Sends an analyser that runs its application into the bootloader: the boot selection "stay"
/// (`0x89 01`), which the application stores in the settings block, then the reset (`0x90`).
/// Both are commands of FNIRSI's application (`devices/fnirsi-dla/docs/mcu-firmware.md`).
fn enter(mut link: impl Link, options: &Options) -> Result<(), String> {
    link.send(wire::version().as_bytes()).map_err(|error| error.0)?;
    let version = link
        .receive(std::time::Duration::from_secs(2))
        .map_err(|error| error.0)?
        .and_then(|raw| wire::parse_version(&raw).ok())
        .ok_or("The analyser did not answer the version command.")?;
    if version.is_ours() {
        println!("The analyser is in our bootloader already.");
        return Ok(());
    }
    println!("The analyser runs its application.");
    if need_write(
        options,
        "store \"stay in the bootloader\" in the settings block and restart the analyser. It then waits in the bootloader until leave --write and restart --write",
    ) {
        link.send(&mcu::request(wire::BOOT_SELECT, 1)).map_err(|error| error.0)?;
        // the application answers; what it answers is not needed
        let _ = link.receive(std::time::Duration::from_secs(3)).map_err(|error| error.0)?;
        link.send(&mcu::request(wire::RESTART, 0)).map_err(|error| error.0)?;
        println!("Sent. The analyser restarts into the bootloader; describe shows it in a few seconds.");
    }
    Ok(())
}

/// Sends the hang command of a bench build (`devices/fnirsi-dla/docs/first-flash-write.md`,
/// step 3).
fn make_hang(mut link: impl Link, options: &Options) -> Result<(), String> {
    if need_write(
        options,
        "tell our firmware to hang. Nothing is written to any flash. With the watchdog on the chip restarts into the bootloader; without it, unplug the analyser",
    ) {
        match hang(&mut link).map_err(failed)? {
            Hang::Hung => println!(
                "The firmware answers no more. describe shows within seconds whether the bootloader waits."
            ),
            Hang::NotInThisBuild => {
                return Err("The firmware still answers: it was not built with --features bench-hang.".into());
            }
        }
    }
    Ok(())
}

enum Plan {
    Simple,
    Enter,
    Hang,
    Rewrite(Pair),
    Replace(Vec<u8>),
    Check(Memory, u32, u32),
    Application(Image),
    Fpga(Image, Image),
}

/// Says what is about to be done; true if `--write` was given, else says it is a dry run.
fn need_write(options: &Options, what: &str) -> bool {
    if options.write {
        println!("About to {what}.");
    } else {
        println!("Dry run: nothing was changed. With --write it would {what}.");
    }
    options.write
}

fn show(description: &Description) {
    println!("Our bootloader, protocol version {}.", description.protocol);
    println!("It is waiting because {}.", description.waiting.reason());
    match description.record {
        Some(record) => println!(
            "Record in force: {} application, {} bytes, CRC-32 {:#010x}, FPGA image {}, watchdog {}.",
            if record.kind == KIND_VENDOR { "FNIRSI's" } else { "our" },
            record.length,
            record.crc,
            if record.fpga_whole() { "whole" } else { "not whole" },
            if record.flags & wire::WATCHDOG != 0 { "on" } else { "off" },
        ),
        None => println!("No record is in force."),
    }
}

/// `install` and `commit` do not look at U38; this says when nothing vouches for what is in it.
fn warn_of_fpga<L: Link>(bootloader: &mut Bootloader<L>) -> Result<(), String> {
    if bootloader.fpga_unproven().map_err(failed)? {
        println!(
            "Warning: the new record will say that the FPGA image is whole, but no record vouches for it. If an update stopped before, U38 may be half written: compare it with check fpga, or write both images again from the app."
        );
    }
    Ok(())
}

fn show_verification(what: &str, image: &Image, check: &Verification) {
    let note = if image.given() == usize::try_from(image.length()).unwrap_or(0) {
        String::new()
    } else {
        format!(" ({} bytes given, filled with 0xFF to {})", image.given(), image.length())
    };
    if check.matches() {
        println!("The {what} matches the flash: {} bytes, CRC-32 {:#010x}{note}.", check.length, check.flash);
    } else {
        println!(
            "The {what} differs from the flash: the file has CRC-32 {:#010x} over {} bytes{note}, the flash {:#010x}.",
            check.expected, check.length, check.flash
        );
    }
}

fn progress() -> impl FnMut(Progress) {
    let mut last = 0;
    move |step| {
        match step {
            Progress::Erase { address } => print!("\r  erasing {address:#08x}          "),
            Progress::Program { done, total } if done - last >= 0x4000 || done == total => {
                last = done;
                print!("\r  programmed {done} of {total} bytes");
            }
            Progress::Check => print!("\r  checking what was written ...          "),
            Progress::Commit => print!("\r  committing ...                          "),
            Progress::Program { .. } => {}
        }
        let _ = std::io::stdout().flush();
    }
}
