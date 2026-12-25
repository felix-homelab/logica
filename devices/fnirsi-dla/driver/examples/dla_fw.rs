//! A bench tool for our own MCU firmware (`firmware/application`). It is **not an engine command
//! and is not reachable through MCP**: it is a tool for the maintainer, for finding out on the
//! bench how the MCU and the FPGA are wired (`gateware/listen/README.md`). It has run
//! against the firmware on a DLA-32 Plus (2026-12-14).
//!
//! ```text
//! cargo run -p logica-fnirsi-dla --example dla_fw -- describe
//! cargo run -p logica-fnirsi-dla --example dla_fw -- design
//! cargo run -p logica-fnirsi-dla --example dla_fw -- supply on|off|reload
//! cargo run -p logica-fnirsi-dla --example dla_fw -- ports
//! cargo run -p logica-fnirsi-dla --example dla_fw -- line PA18 float|down|up|low|high
//! cargo run -p logica-fnirsi-dla --example dla_fw -- scan
//! cargo run -p logica-fnirsi-dla --example dla_fw -- map
//! cargo run -p logica-fnirsi-dla --example dla_fw -- sent [frames] [words]
//! cargo run -p logica-fnirsi-dla --example dla_fw -- flash id|sleep|wake
//! cargo run -p logica-fnirsi-dla --example dla_fw -- listen
//! cargo run -p logica-fnirsi-dla --example dla_fw -- load <image.bin> [counter|keep|both]
//! cargo run -p logica-fnirsi-dla --example dla_fw -- usb3
//! cargo run -p logica-fnirsi-dla --example dla_fw -- usb3 try [seconds]
//! cargo run -p logica-fnirsi-dla --example dla_fw -- usb3 enumerate
//! cargo run -p logica-fnirsi-dla --example dla_fw -- usb3 stay
//! cargo run -p logica-fnirsi-dla --example dla_fw -- usb3 leave
//! cargo run -p logica-fnirsi-dla --example dla_fw -- usb3 away
//! cargo run -p logica-fnirsi-dla --example dla_fw -- usb3 last
//! cargo run -p logica-fnirsi-dla --example dla_fw -- usb3 failure [now|forget]
//! cargo run -p logica-fnirsi-dla --example dla_fw -- usb3 behaviour [usual|<name>...]
//! cargo run -p logica-fnirsi-dla --example dla_fw -- usb3 relay [blocks] [packets] [rate] [counted]
//! cargo run -p logica-fnirsi-dla --example dla_fw -- usb3 inputs <sweep|plain> [blocks] [rate] [duty] [sign]
//! cargo run -p logica-fnirsi-dla --example dla_fw -- usb3 fast [blocks] [rate] [duty] [sign] [lanes <list>|channels <n>]
//! cargo run -p logica-fnirsi-dla --example dla_fw -- recover [all]
//! cargo run -p logica-fnirsi-dla --example dla_fw -- usb3 threshold <file> <input>=<volts>... [runs <n>]
//! cargo run -p logica-fnirsi-dla --example dla_fw -- threshold fit <file>...
//! cargo run -p logica-fnirsi-dla --example dla_fw -- hspi
//! cargo run -p logica-fnirsi-dla --example dla_fw -- hspi on [cfg] [aux]
//! cargo run -p logica-fnirsi-dla --example dla_fw -- hspi frames [count] [words] [ms]
//! cargo run -p logica-fnirsi-dla --example dla_fw -- hspi burst [credits] [ms]
//! cargo run -p logica-fnirsi-dla --example dla_fw -- hspi blocks [count]
//! cargo run -p logica-fnirsi-dla --example dla_fw -- hspi echo [count]
//! cargo run -p logica-fnirsi-dla --example dla_fw -- hspi send [words]
//! cargo run -p logica-fnirsi-dla --example dla_fw -- hspi buffer [0|1] [offset] [bytes]
//! cargo run -p logica-fnirsi-dla --example dla_fw -- hspi set <offset> <value>
//! cargo run -p logica-fnirsi-dla --example dla_fw -- hspi off
//! cargo run -p logica-fnirsi-dla --example dla_fw -- bootloader
//! ```
//!
//! `LOGICA_READS_WAITING=<n>` keeps `n` reads of a stream waiting, 1 to 1,024, instead of the
//! driver's own number (256 on macOS, 4 elsewhere; on Linux the system limits how much they may
//! hold together). The minute line and the end of `usb3 relay` say how many gaps between pieces
//! were longer than the waiting reads last at the relay's best rate (#255).
//!
//! It finds `1a86:5537`, asks `0x81` and `0xD0`, and goes on only if that is our firmware (byte
//! 9 of the version reply is 3 and the protocol version is 1). Nothing it does is kept: the
//! supply and the lines are as the firmware sets them again after the next restart. Which lines
//! may be pulled or driven is the firmware's decision, not this program's; a refusal is printed
//! with its reason. On Windows the device needs WinUSB, as for the other examples.

use std::process::ExitCode;
use std::time::{Duration, Instant};

mod threshold;

use logica_device::{DeviceError, Transport};
use logica_fnirsi_dla::boot::{Link, READS_WAITING, UsbLink};
use logica_fnirsi_dla::failure::{self, FailureError, Which};
use logica_fnirsi_dla::find;
use logica_fnirsi_dla::gaps::Gaps;
use logica_fnirsi_dla::ours::{DESIGN_ANSWERS_WITHIN_MS, Firmware, FirmwareError};
use logica_fnirsi_dla::ours_wire::{
    CAN_ASK_DESIGN, CAN_HSPI, CAN_LOAD_FPGA, CAN_RELAY, CAN_RELAY_SHORT_PATH, CAN_RELAY_UNTIL_STOPPED,
    CAN_SEND_TO_FPGA, CAN_SET_LINES, CAN_SWITCH_FPGA_SUPPLY, Description, Flash, HSPI_AUX_PLAIN,
    HSPI_BUFFER_BYTES, HSPI_CFG_PLAIN, HSPI_CFG_TOGGLE, HSPI_SEND_WORDS, HSPI_WRONG_COUNT, HSPI_WRONG_CRC,
    HSPI_WRONG_NUMBER, HSPI_WRONG_OVERFLOW, HSPI_WRONG_WORD, Heard, HspiFrames, HspiRegisters,
    LOAD_KEEP_COUNTER, LOAD_SET_COUNTER, Loaded, Mode, Port, Ports, Supply, TICKS_PER_MS, TRIAL_ADDRESSED,
    TRIAL_CONFIGURED, TRIAL_DESCRIPTOR_EVENT, TRIAL_HOST_PRESENT, TRIAL_LINK_DISABLED, TRIAL_LINK_READY,
    TRIAL_REQUEST_EVENT, TRIAL_SET_UP, TRIAL_STAYED_BUSY, TRIAL_USB_STATUS_EVENT, Usb3Trial, link_flag_name,
};
use logica_fnirsi_dla::recover::{self, Asked};
use logica_fnirsi_dla::{failure_wire, fpga_wire, sent, tell};
use logica_fnirsi_dla_protocol::packed::{
    BLOCK_BYTES, Decoder, Run, StreamCheck, Width, block_from_bytes, holds_runs,
};

const USAGE: &str = "\
usage: dla_fw <subcommand>
  describe                              what the firmware is and whether the FPGA has its supply
  design                                ask the loaded design for its report (what it offers), on firmware that can; a design from before the report does not answer, and the analyser then keeps the fixed capabilities
  supply <on|off|reload>                switch the FPGA's supply; reload is off and on again, so the FPGA loads its image anew
  ports                                 the levels at the MCU's pins and which of them it drives
  line <pin> <float|down|up|low|high>   make one line to the FPGA an input, pull it, or drive it (pin: PA0 to PB23)
  scan                                  pull every line the MCU does not drive down and up, and say which follow
  map                                   with the tell design loaded (gateware/tell): set each line to the FPGA high alone and say which pin of the FPGA saw it
  sent [frames] [words]                 with a slow build of the send design loaded (gateware/send, its link clock at a few hertz): ask for that many frames (3) by hand, read each off the MCU's pins and check its header, its payload words (4) and its CRC
  hspi lines                            the levels of the link's 32 data lines, read on the MCU's pins, as one word
  hspi echo [count]                     with the hear design freshly loaded (gateware/hear): send that many frames (100) of 1 to 256 words to the FPGA, each followed by a credit, and check the frame that comes back: the same words, and the CRC, number, length and free bits the FPGA saw
  hspi send [words]                     send one frame of that many words (4, at most 256) to the FPGA, whatever design is loaded, and say what the block did: whether it went, and whether the firmware switched the block off and on because it did not
  hspi blocks [count]                   with the stream design loaded (gateware/stream): switch the HSPI block on, take that many blocks (20) one frame at a time, read each from the MCU's buffer and check it and every sample in it; then 255 frames back to back, and one more block read and checked
  flash <id|sleep|wake>                 ask the flash with the FPGA image for its ID; before that, send it into deep power-down or wake it (FPGA supply off only)
  listen                                switch the FPGA's supply off and on and say what crosses the flash's bus while the FPGA starts
  load <image.bin> [counter|keep|both]  load an FPGA image over USB without writing the flash: the flash is sent to sleep and the MCU answers the FPGA in its place. The flash's own image loads again after supply reload or unplugging. The last word tries the SPI block with its byte counter written once, kept written, or both
  usb3                                  registers of the MCU's USB 3 block as they read; nothing is changed
  usb3 try [seconds]                    leave USB 2, try the USB 3 link for that long (2 s unless given, at most 5), come back on USB 2 and say what the link reported. No endpoint answers on USB 3, so the computer may say that a device did not work
  usb3 enumerate                        the same for 3 s, and the control endpoint answers: says whether the computer enumerated the analyser on USB 3 and which requests it sent
  usb3 stay                             go to USB 3 and take the commands there: every subcommand then works over USB 3. The analyser goes back to USB 2 after usb3 leave, or when the computer does not set it up on USB 3 or the link is lost and does not come back. Firmware from #240 on starts on USB 3 by itself, so before a load comes usb3 leave; older firmware starts on USB 2 and also goes back when no first command came within 10 s. Unplugged, the FPGA has the image from its flash again: load and stay again
  usb3 survey [cfg] [starts] [on] [off]  bring the USB 3 link up again and again and say how each start went. cfg is the link configuration register's start value in hexadecimal (0 for the usual 0x140), then the number of starts (16 are kept) and the tenths of a second on and off (16, 5 and 3)
  usb3 stream [megabytes] [packets]     on USB 3: have a test pattern sent on the stream endpoint (256 MB in bursts of 4 packets), check it and say how fast it came
  usb3 inputs <sweep|plain> [blocks] [rate] [duty] [sign]
                                        on USB 3, with the inputs design loaded (gateware/inputs): start it at rate samples per second (5,000,000) with the threshold's duty (384, of 2,048) and sign (0) and the test signals on the PWM outputs 0 to 3 on, relay that many blocks (65,536) and say how each input behaved; sweep: for each threshold setting the design steps through, plain: for the whole run. Then stop it
  usb3 fast [blocks] [rate] [duty] [sign]
                                        on USB 3, with the fast design's inputs build loaded (gateware/fast, fast_top or fast_memory_top): start it with the threshold's duty (384, of 2,048) and sign (0) and the lane map, WITHOUT the test outputs: PWM0 to PWM3 stay off. Relay that many blocks (65,536) and say how each channel's input behaved. Channels: the first 8 inputs, or `... lanes 5,31,0,17,9,2,24,12` (1, 2, 4, 8 or 16 inputs, each once, lane 0 first) or `... channels 1|2|4|8|16|32` for the first that many. The build with the modes (fast_memory_top) takes the mode from the start: 1 and 2 channels at 1 GS/s (folded into blocks of 4 lanes), 4 at 500 MS/s, 8 at 250, 16 at 125, 32 at 62.5, and since its version 0.2.0 each width also slower (any rate 1 GS/s divided by a whole number, such as 200,000,000 or 1,000,000); rate (the mode's top unless given) may ask for more than USB carries, as 1,000,000,000 for 4 channels or 100,000,000 for 32, which drops whole blocks, said. The one-mode builds sample 8 at 250 MS/s whatever is asked. For the test pattern (fast_pattern_top, fast_pattern_memory_top) use usb3 relay with channels
  usb3 threshold <file> <input>=<volts>... [runs <n>]
                                        on USB 3, with an inputs build of the fast design loaded (gateware/fast) and a voltage you measured on each input named (16=1.650 for IN16): find the duty at which each input flips, at both signs of the threshold, with the duty rising and falling, n times each (3), and how long an input takes to follow a jump. Prints a table and writes the file for threshold fit. No output is switched on, and it does not begin while one is on. The procedure is in devices/fnirsi-dla/bench/threshold.md
  threshold fit <file>...               needs no analyser: from the files of usb3 threshold, the volts of every duty and sign, how far each point is from its line, and the values for the design's report; refuses what is not good enough and says why
  ... channels <1|2|4|8|16|32>          after usb3 relay, usb3 inputs or usb3 fast: only the first 4, 8 or 16 inputs go in a sample, so a block holds 8, 4 or 2 times as many (all 32). 1 and 2 are the fast design's: its blocks of 4 lanes hold 4 or 2 sample times of them
  ... trigger <mask> <value> <edge> <before>
                                        after usb3 relay or usb3 inputs: wait for the first sample that has value on the lines of mask and, if edge has a line, changes on one of those; keep about before samples from before it (at most 4,088). Numbers may be 0x hexadecimal
  usb3 relay [blocks] [packets] [rate]  on USB 3, with the stream design loaded (gateware/stream): switch the HSPI block on, start the design (at rate samples per second if given), have the firmware pass the FPGA's blocks on to the stream endpoint in bursts of 4 packets, check every block and sample, stop after that many (16,384) and say how fast they came. Firmware that relays until stopped is asked for no count and stopped by this program, so a run may pass 2^32 blocks; on firmware that cannot, the relay has a count and a run takes at most 4,294,967,295 packets. A line a minute says how far a long run is. The first wrong block ends the run. A design without settings has to be freshly loaded instead. With LOGICA_DUMP=<file>, a wrong block and the one before it are written there. With LOGICA_RELAY_ARM=<tenths of a µs>, firmware with the relay's short path arms the next burst no sooner than that after a burst's end (at least 0.3 µs, its own)
  ... counted                           after usb3 relay: ask for the relay with a count even of firmware that relays until stopped
  ... period <n>                        after usb3 relay, with the fast design's test pattern build with the memory (fast_pattern_memory_top, packed): the pattern changes every n samples (1: at every sample, the worst case; at least the samples in a word otherwise) instead of the stream pattern, and is checked a run at a time
  ... seconds <s>                       after usb3 relay: stop after that long, however many blocks came (a pattern that packs makes few)
  ... fast                              after usb3 relay: the rate is the fast design's (1 GS/s divided by a whole number), as 200,000,000 or 1,000,000 for any width, or for 32 channels 100,000,000 and 4 at 1,000,000,000, more than USB carries; without a rate each mode runs at its top
  usb3 leave                            go back to USB 2, and say what the link reported while on USB 3
  usb3 away [engine|chip]               leave USB 2 for a second and come back, without touching the USB 3 block: tells a failure of the way back from one of the block. engine resets the USB 2 block's engine meanwhile; chip comes back by a reset of the chip
  usb3 last                             what the last such try reported
  usb3 failure [now|forget]             what the firmware kept of the first failure of its USB 3 link, in words (#300). It is read over endpoint 0, which can work when the analyser answers no command, and with a command where that fails. now says how the link stands at the moment; forget has the firmware drop the record, so that the next failure makes one. Read it after the stream, never beside one: that breaks it. If the analyser answers nothing at all, reset it over USB first, which the record outlasts. Read it before unplugging: losing the supply clears it
  usb3 behaviour [usual|<name>...]      which behaviours of the firmware's USB 3 side are switched on for comparing them (#300), or switch exactly these on until it starts again: no-search, between-bursts, spaced-ready, held-looks-again, restarts-silent. usual switches all of them off, as after every start
  recover [all]                         for an analyser that is on USB and answers no command (#300): ask it on endpoint 0 and with a command, clear the halts of the stream's endpoint and then of the command's and the reply's, then reset it over USB, asking again after each and stopping at the first that helps. Nothing is written to it. An FPGA image loaded over USB stays. With all, every step is taken even while it answers
  hspi                                  registers of the MCU's HSPI block, the link to the FPGA, as they read; nothing is changed
  hspi on [cfg] [aux]                   switch the block on to receive, with these values for R8_HSPI_CFG and R8_HSPI_AUX in hexadecimal (0b and 21 unless given: 32 bits, no acknowledge, one buffer). The MCU then drives its clock towards the FPGA
  hspi frames [count] [words] [ms]      with the send design loaded (gateware/send) and the block on: ask for that many frames (16), one credit each, and check them: what the block says of each, that their counts follow, and that many payload words (256; 0 looks at none). A frame is waited for that many milliseconds (20)
  hspi burst [credits] [ms]             the same back to back: give that many credits at once (16, at most 255) and count the frames as the block reports them, until all came or none came for that many milliseconds (5). Says how fast they came. The payload is not looked at
  hspi buffer [0|1] [offset] [bytes]    what the block wrote into a receive buffer last (buffer 0 from its start, 64 bytes)
  hspi set <offset> <value>             write one register of the block, both in hexadecimal; the firmware takes only those that cannot do harm, and only while the block is on
  hspi off                              switch the block off
  bootloader                            restart into the bootloader and stay there";

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}

fn failed(error: FirmwareError) -> String {
    error.to_string()
}

/// Reads a pin name: `PA9`, `pb23`.
fn pin(text: &str) -> Result<(Port, u8), String> {
    let wrong = || format!("{text} is not a pin: write PA0 to PA31 or PB0 to PB31.");
    let upper = text.to_ascii_uppercase();
    let (port, number) = match (upper.strip_prefix("PA"), upper.strip_prefix("PB")) {
        (Some(number), _) => (Port::A, number),
        (_, Some(number)) => (Port::B, number),
        _ => return Err(wrong()),
    };
    match number.parse::<u8>() {
        Ok(number) if number < 32 => Ok((port, number)),
        _ => Err(wrong()),
    }
}

fn mode(text: &str) -> Result<Mode, String> {
    Ok(match text {
        "float" => Mode::Float,
        "down" => Mode::PullDown,
        "up" => Mode::PullUp,
        "low" => Mode::DriveLow,
        "high" => Mode::DriveHigh,
        other => return Err(format!("{other} is not a setting: use float, down, up, low or high.")),
    })
}

fn pin_name(port: Port, pin: u8) -> String {
    format!("P{}{pin}", if port == Port::A { 'A' } else { 'B' })
}

/// The pins of a port whose bits are set, as names.
fn names(port: Port, bits: u32) -> String {
    let names: Vec<String> =
        (0..32).filter(|pin| bits & (1 << pin) != 0).map(|pin| pin_name(port, pin)).collect();
    if names.is_empty() { "none".to_string() } else { names.join(" ") }
}

fn show(description: &Description) {
    let [major, minor, patch] = description.version;
    let model = description.model_name().map_or_else(
        || format!("an unknown model (byte {:#04x})", description.model),
        |(name, _)| name.to_string(),
    );
    println!("Logica's firmware {major}.{minor}.{patch} on {model}, on USB {}.", description.link);
    println!("The FPGA's supply is {}.", if description.fpga_supply_on { "on" } else { "off" });
    if let Some(design) = description.design {
        println!("The design: {design:?}.");
    }
    if let Some(why) = description.usb2_why {
        println!("On USB 2 because: {why:?}.");
    }
    let can = |bit: u8, what: &str| {
        if description.capabilities & bit == 0 {
            println!("This firmware cannot {what}.");
        }
    };
    can(CAN_SWITCH_FPGA_SUPPLY, "switch the FPGA's supply");
    can(CAN_SET_LINES, "read its ports or set lines");
    if description.capabilities & CAN_RELAY != 0 {
        if description.more_capabilities & CAN_RELAY_UNTIL_STOPPED != 0 {
            println!("Its relay runs until it is stopped.");
        } else {
            println!("Its relay has a count: at most 4,294,967,295 packets in one run.");
        }
        if description.more_capabilities & CAN_RELAY_SHORT_PATH != 0 {
            println!("Its relay arms the next burst at once when its frames are all there (the short path).");
        }
    }
    if description.more_capabilities & CAN_ASK_DESIGN != 0 {
        println!("It asks the design for its report.");
    } else if description.more_capabilities & CAN_SEND_TO_FPGA != 0 {
        println!("It cannot ask the design for its report: the analyser keeps the fixed capabilities.");
    }
}

/// Reads the firmware's record of a failure and says what it shows. Endpoint 0 is asked first and
/// nothing else before it, as an analyser with a dead command endpoint answers nothing there.
fn show_failure(which: Which) -> Result<(), String> {
    let device =
        find::only().map_err(|error| error.0)?.ok_or("No FNIRSI DLA (USB ID 1a86:5537) is connected.")?;
    if find::is_fnirsis(device.manufacturer(), device.product()) {
        return Err(
            "The analyser runs FNIRSI's firmware, which keeps no such record. Nothing was sent to it.".into(),
        );
    }
    let mut transport = device.open().map_err(|error| error.0)?;
    let record = match (failure::over_endpoint0(&mut transport, which), which) {
        (Ok(record), _) => record,
        (Err(error @ FailureError::Unreadable(_)), _) => return Err(error.to_string()),
        (Err(error), Which::Now) => {
            return Err(format!(
                "{error} The state of now is given over endpoint 0, on USB 3 and by a firmware that keeps a record only."
            ));
        }
        (Err(error), Which::Held) => {
            println!("Endpoint 0 gave no record: {error}");
            println!(
                "That is so on USB 2, and with a firmware from before the record. Asking with a command."
            );
            let mut firmware = Firmware::identify(UsbLink::new(transport)).map_err(failed)?;
            firmware.failure().map_err(|error| error.to_string())?
        }
    };
    match record {
        Some(record) => print!("{}", failure::explain(&record)),
        None => println!("The firmware has kept no failure since it started or was told to forget the last."),
    }
    Ok(())
}

fn show_ports(ports: &Ports) {
    for (index, port) in [Port::A, Port::B].into_iter().enumerate() {
        let letter = if port == Port::A { 'A' } else { 'B' };
        println!("port {letter}: levels {:#010x}, driven {:#010x}", ports.levels[index], ports.driven[index]);
        println!("  high:   {}", names(port, ports.levels[index]));
        println!("  driven: {}", names(port, ports.driven[index]));
    }
}

fn show_asked(when: &str, asked: &Asked) {
    let said = |result: &Result<(), DeviceError>| match result {
        Ok(()) => "answers".to_string(),
        Err(error) => format!("does not answer ({})", error.0),
    };
    println!("{when}: endpoint 0 {}; the commands: {}", said(&asked.control), said(&asked.command));
}

/// Tries to bring back an analyser that answers no command, one step after another. It is not
/// identified first, as that needs an answer.
fn recover(all: bool) -> Result<(), String> {
    const NONE: &str = "No analyser with USB ID 1a86:5537 that can be a DLA is connected.";
    let mut usb = find::open_only().map_err(|error| error.0)?.ok_or(NONE)?;
    println!("Open at {}, {}.", usb.location(), usb.link_speed().unwrap_or_default());
    let asked = recover::ask(&mut usb);
    show_asked("before", &asked);
    if asked.answers() && !all {
        println!("It answers: nothing was changed.");
        return Ok(());
    }
    for step in recover::clear_halts(&mut usb, all) {
        let names: Vec<String> = step.endpoints.iter().map(|endpoint| format!("{endpoint:#04x}")).collect();
        let how =
            step.cleared.as_ref().map_or_else(|error| format!("failed: {}", error.0), |()| "done".into());
        let what = format!("halt of {} cleared ({how})", names.join(" and "));
        show_asked(&what, &step.asked);
        if step.asked.answers() && !all {
            println!("That step helped.");
            return Ok(());
        }
    }
    let from = Instant::now();
    usb.reset().map_err(|error| format!("{} What is left is to unplug it.", error.0))?;
    println!("Reset over USB.");
    // it leaves the computer's list and comes back
    let mut last = NONE.to_string();
    while from.elapsed() < Duration::from_secs(20) {
        std::thread::sleep(Duration::from_millis(500));
        let mut usb = match find::open_only() {
            Ok(Some(usb)) => usb,
            Ok(None) => continue,
            Err(error) => {
                last = error.0;
                continue;
            }
        };
        let asked = recover::ask(&mut usb);
        let when = format!(
            "{:.1} s after the reset, {}",
            from.elapsed().as_secs_f64(),
            usb.link_speed().unwrap_or_default()
        );
        show_asked(&when, &asked);
        if asked.answers() {
            println!("It answers after the reset.");
            return Ok(());
        }
        last = "It answers nothing after the reset either.".into();
    }
    Err(format!("{last} What is left is to unplug it."))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect::<Vec<_>>().join(" ")
}

fn show_heard(heard: &Heard) {
    if !heard.selected {
        println!("The FPGA did not select the flash within a second of getting its supply.");
        return;
    }
    let ms = |ticks: u32| f64::from(ticks) / f64::from(TICKS_PER_MS);
    println!("The FPGA selected the flash {:.2} ms after its supply came on.", ms(heard.ticks_to_select));
    println!(
        "Selected {} time(s); {:.1} ms from the first select to the last release; {} clock edges counted (a lower bound), {} pause(s).",
        heard.selects,
        ms(heard.ticks_selected),
        heard.edges,
        heard.pauses
    );
    if heard.ticks_selected != 0 {
        println!(
            "That is {:.0} kHz if no edge was missed.",
            f64::from(heard.edges) / ms(heard.ticks_selected)
        );
    }
    println!("After the first select, {} bits:", heard.first_bits);
    println!("  to the flash:   {}", hex(&heard.to_flash));
    println!("  from the flash: {}", hex(&heard.from_flash));
    if heard.second_bits != 0 {
        println!(
            "After the second select, {} bits to the flash: {}",
            heard.second_bits,
            hex(&heard.second_to_flash)
        );
    }
}

fn show_loaded(loaded: &Loaded, image: usize) {
    println!("The load ended after {} ms: {}.", loaded.ticks / TICKS_PER_MS, loaded.how());
    println!(
        "The firmware took {} of the image's {image} bytes; the FPGA clocked out {} bytes (5 of them before the image).",
        loaded.received, loaded.sent
    );
    println!(
        "While the image came in, the firmware was at least {} bytes ahead of the FPGA.",
        loaded.least_ahead
    );
    println!(
        "The SPI block at the end: counter {}, flags {:#04x}, state {:#04x}.",
        loaded.counter, loaded.spi_flags, loaded.spi_state
    );
    println!("After the first select the MCU put out {}.", hex(&loaded.first_from));
    println!(
        "The FPGA selected the flash {} time(s). At the first release {} bytes had gone out and {} waited in the SPI block.",
        loaded.selects, loaded.sent_first, loaded.waiting
    );
    if loaded.selects > 1 {
        println!(
            "It selected again {} us later and sent {}; the MCU put out {}.",
            u64::from(loaded.gap_ticks) * 1000 / u64::from(TICKS_PER_MS),
            hex(&loaded.second_to),
            hex(&loaded.second_from)
        );
    }
    if loaded.taken() {
        println!("Whether the design runs is for you to see on the analyser: the firmware cannot tell.");
        println!(
            "The flash still holds its own image. Unplug the analyser, or use supply reload, and the FPGA loads that again."
        );
    }
}

fn show_trial(trial: &Usb3Trial) {
    println!(
        "{}",
        match trial.came_back {
            1 => "The firmware came back by starting USB 2 again.",
            2 =>
                "After USB 2 was started again the computer did not speak to the analyser for 3 s, so the firmware reset the chip.",
            3 => "The firmware came back by a reset of the chip, as asked.",
            _ => "How the firmware came back was not noted.",
        }
    );
    if trial.ended == 0 {
        println!("The USB 3 block was not touched.");
        return;
    }
    let has = |bit: u8| trial.ended & bit != 0;
    println!(
        "{}",
        if has(TRIAL_LINK_READY) {
            "The USB 3 link came up: the block reported it ready."
        } else if has(TRIAL_LINK_DISABLED) {
            "The USB 3 link did not come up: training ended in SS.Disabled."
        } else if has(TRIAL_HOST_PRESENT) {
            "A USB 3 partner was found, but the link did not report ready in the time."
        } else {
            "No USB 3 partner was found: this port or cable may be USB 2 only."
        }
    );
    if has(TRIAL_ADDRESSED) {
        println!("The host gave the analyser an address on USB 3.");
    }
    if has(TRIAL_SET_UP) {
        println!("The host set the configuration: the analyser was enumerated on USB 3.");
    }
    if has(TRIAL_CONFIGURED) {
        println!("The host's port configuration arrived and was answered.");
    }
    if has(TRIAL_STAYED_BUSY) {
        println!("The block stayed busy at a change of its power state.");
    }
    println!("At the end: LINK_STATUS {:#010x}, LINK_CFG {:#010x}.", trial.link_status, trial.link_cfg);
    if trial.survey {
        let mut clean = 0;
        for &(kind, ms) in &trial.events {
            let ready = (ms >> 12) * 4;
            let recovery = match ms & 0xFFF {
                0xFFF => "no Recovery".to_string(),
                units => format!("Recovery at about {} ms", units * 4),
            };
            let went = if kind & 0x1B == 0x09 {
                clean += 1;
                "clean: ready and enumerated"
            } else if kind & 0x01 == 0 {
                "the link was never ready"
            } else if kind & 0x08 != 0 {
                "enumerated, after the link fell back first"
            } else {
                "not enumerated: the link fell back"
            };
            println!("  ready at about {ready:>2} ms, {recovery}, flags {kind:#04x}: {went}");
        }
        println!("{clean} of {} starts were clean.", trial.events.len());
        return;
    }
    println!(
        "{} events, the {} {}:",
        trial.count,
        if trial.last { "last" } else { "first" },
        trial.events.len()
    );
    for &(kind, ms) in &trial.events {
        if trial.last && (0x20..0x40).contains(&kind) {
            println!(
                "  a stopped burst: the block counted {} packets unsent, the sequence number says {ms}",
                kind & 0x1F
            );
        } else if kind == 0x76 || kind == 0x77 {
            let what =
                if kind == 0x76 { "from an arming to its event" } else { "from an event to the arming" };
            println!("  {what}, on average: {:.1} µs", f64::from(ms) / 15.0);
        } else if kind == 0x78 {
            println!("  {ms} times a burst looked cut short at its event and was whole a moment later");
        } else if kind == 0x75 {
            println!("  the stream's last burst went; the host stopped a burst {ms} times");
        } else if kind == 0x79 {
            println!("  burst {ms:>5}: the host took nothing for two seconds; the stream was given up");
        } else if kind == 0x7A {
            println!("  burst {ms:>5}: the host started the stream's endpoint again, which ended the stream");
        } else if kind == 0x7B {
            println!("  the HSPI block reported a bad frame or an overflow {ms} times during the relay");
        } else if kind == 0x7C {
            println!("  {ms} times a burst of the relay could have gone before its frames had all come");
        } else if kind == 0x7D {
            println!("  {ms} times another endpoint's event came while one was being acknowledged");
        } else if kind == 0x7E {
            println!(
                "  {ms} events were lost behind another endpoint's and found by the packets that had gone"
            );
        } else if kind == 0x74 {
            println!("  burst {ms:>5}: nothing was taken for a while; the host was told again");
        } else if let 0x70..=0x73 = kind {
            let what = [
                "the host took the data",
                "the host ended the request",
                "the host's data arrived",
                "an event nothing was waiting for",
            ];
            println!("  {ms:>5} ms    {}", what[usize::from(kind - 0x70)]);
        } else if kind >= TRIAL_REQUEST_EVENT | TRIAL_DESCRIPTOR_EVENT {
            println!("  {ms:>5} ms  request for descriptor type {:#04x}", kind & 0x3F);
        } else if kind >= TRIAL_REQUEST_EVENT {
            println!("  {ms:>5} ms  request {:#04x}", kind & 0x3F);
        } else if kind >= TRIAL_USB_STATUS_EVENT {
            println!("  {ms:>5} ms  USB status bit {}", kind - TRIAL_USB_STATUS_EVENT);
        } else {
            println!("  {ms:>5} ms  link flag {kind:>2}: {}", link_flag_name(kind));
        }
    }
}

/// What a line did when it was pulled down and then up.
fn show_hspi(r: &HspiRegisters) {
    println!("The HSPI block is {}. Its registers, as they read:", if r.is_on() { "on" } else { "off" });
    println!(
        "  CFG        {:#04x}   CTRL     {:#04x}   INT_EN {:#04x}   AUX   {:#04x}",
        r.cfg, r.ctrl, r.int_en, r.aux
    );
    println!(
        "  INT_FLAG   {:#04x}   STATUS   {:#04x}   TX_SC  {:#04x}   RX_SC {:#04x}",
        r.int_flag, r.status, r.tx_sc, r.rx_sc
    );
    println!("  RX_ADDR0   {:#010x}   RX_ADDR1 {:#010x}", r.rx_addr[0], r.rx_addr[1]);
    println!("  RX_LEN0    {:<10}   RX_LEN1  {}", r.rx_len[0], r.rx_len[1]);
    println!("  UDF0       {:#010x}   UDF1     {:#010x}", r.udf[0], r.udf[1]);
}

/// What was wrong with a frame, in words.
fn wrong(what: u8) -> String {
    [
        (HSPI_WRONG_CRC, "the block says its CRC was wrong"),
        (HSPI_WRONG_NUMBER, "the block says its number was not the one expected"),
        (HSPI_WRONG_OVERFLOW, "a FIFO of the block overflowed"),
        (HSPI_WRONG_COUNT, "its count does not follow the count of the frame before"),
        (HSPI_WRONG_WORD, "a payload word is not the send design's"),
    ]
    .iter()
    .filter(|(bit, _)| what & bit != 0)
    .map(|(_, text)| *text)
    .collect::<Vec<_>>()
    .join(", and ")
}

/// Asks for `count` frames in as many commands as that takes, and says how they were.
fn hspi_frames<L: Link>(
    firmware: &mut Firmware<L>,
    count: u32,
    words: u16,
    within_ms: u8,
) -> Result<(), String> {
    let (mut asked, mut arrived, mut good) = (0u32, 0u32, 0u32);
    let (mut crc, mut number, mut overflow, mut wrong_words, mut wrong_counts) =
        (0u32, 0u32, 0u32, 0u32, 0u32);
    let (mut slowest, mut fastest) = (0u32, u32::MAX);
    let mut first_bad: Option<(u32, HspiFrames)> = None;
    let mut first_user = None;
    let mut last: Option<HspiFrames> = None;
    let started = std::time::Instant::now();
    while asked < count {
        let batch = u8::try_from((count - asked).min(255)).unwrap_or(u8::MAX);
        let frames = firmware.hspi_frames(batch, words, within_ms).map_err(failed)?;
        if frames.bad.is_some() && first_bad.is_none() {
            first_bad = Some((asked, frames));
        }
        if frames.arrived != 0 {
            first_user.get_or_insert(frames.first_user);
            slowest = slowest.max(frames.slowest);
            fastest = fastest.min(frames.fastest);
        }
        asked += u32::from(frames.asked);
        arrived += u32::from(frames.arrived);
        good += u32::from(frames.good);
        crc += u32::from(frames.crc_errors);
        number += u32::from(frames.number_errors);
        overflow += u32::from(frames.overflows);
        wrong_words += u32::from(frames.wrong_words);
        wrong_counts += u32::from(frames.wrong_counts);
        last = Some(frames);
        if frames.timed_out {
            break;
        }
    }
    let seconds = started.elapsed().as_secs_f64();
    let Some(last) = last else {
        return Err("No frames were asked for.".into());
    };
    println!("{arrived} of {count} frames arrived, {good} of them with nothing wrong, in {seconds:.2} s.");
    if arrived != 0 {
        println!(
            "Their counts run from {} to {}. From the credit to the block's flag: {:.0} to {:.0} us.",
            first_user.unwrap_or(0),
            last.last_user,
            f64::from(fastest) * 1000.0 / f64::from(TICKS_PER_MS),
            f64::from(slowest) * 1000.0 / f64::from(TICKS_PER_MS)
        );
    }
    if arrived != good {
        println!(
            "Wrong: {crc} with a CRC error, {number} with a number mismatch, {overflow} with an overflow, {wrong_counts} whose count does not follow, {wrong_words} with a wrong payload word."
        );
    }
    if let Some((before, frames)) = first_bad
        && let Some(bad) = frames.bad
    {
        println!(
            "The first wrong frame is frame {} of this run: {}.",
            before + u32::from(bad.frame),
            wrong(bad.what)
        );
        if bad.what & HSPI_WRONG_WORD != 0 {
            println!(
                "  Its word {} reads {:#010x}; the send design sends {:#010x}.",
                bad.index, bad.got, bad.expected
            );
        }
    }
    if last.timed_out {
        println!(
            "A frame did not come within {within_ms} ms, and the firmware stopped asking. Is the send design loaded (load send_top.bin), and the block on (hspi on)?"
        );
    }
    println!(
        "After the last one: INT_FLAG {:#04x} (before it was cleared), STATUS {:#04x}, RX_SC {:#04x} (before the credit {:#04x}), RX_LEN {} and {}, UDF {:#010x} and {:#010x}.",
        last.flags,
        last.status,
        last.sc_after,
        last.sc_before,
        last.rx_len[0],
        last.rx_len[1],
        last.udf[0],
        last.udf[1]
    );
    Ok(())
}

fn hex_u32(text: &str) -> Result<u32, String> {
    u32::from_str_radix(text.trim_start_matches("0x"), 16)
        .map_err(|_| format!("{text} is not a hexadecimal number."))
}

fn hex_u8(text: &str) -> Result<u8, String> {
    u8::try_from(hex_u32(text)?).map_err(|_| format!("{text} does not fit a byte."))
}

fn verdict(low: bool, high: bool) -> &'static str {
    match (low, high) {
        (false, true) => "follows the pull: nothing drives it",
        (false, false) => "stays low: something holds it low, or pulls it down harder",
        (true, true) => "stays high: something holds it high, or pulls it up harder",
        (true, false) => "reads the opposite of the pull: it is changing by itself",
    }
}

/// Pulls every line the MCU does not drive down and up, reads it each time, and lets go of it.
fn scan<L: Link>(firmware: &mut Firmware<L>) -> Result<(), String> {
    let before = firmware.ports().map_err(failed)?;
    println!("Lines the MCU drives are left alone. A line that is refused is no line to the FPGA.");
    for (index, port) in [Port::A, Port::B].into_iter().enumerate() {
        for number in 0..32 {
            let bit = 1u32 << number;
            if before.driven[index] & bit != 0 {
                continue;
            }
            // the firmware refuses what is no line to the FPGA; those are not listed
            if firmware.set_line(port, number, Mode::PullDown).is_err() {
                continue;
            }
            let low = firmware.ports().map_err(failed)?.levels[index] & bit != 0;
            firmware.set_line(port, number, Mode::PullUp).map_err(failed)?;
            let high = firmware.ports().map_err(failed)?.levels[index] & bit != 0;
            firmware.set_line(port, number, Mode::Float).map_err(failed)?;
            println!("{:<5} {}", pin_name(port, number), verdict(low, high));
        }
    }
    println!("Every line that was pulled is an input without a pull now.");
    Ok(())
}

/// What bit `index` of a frame of the tell design is: the port of its top module, the pin of the
/// FPGA by the DLA-16 Plus's list (`devices/fnirsi-dla/docs/pinout.md`), and that list's name.
fn told_line(index: usize) -> (String, &'static str, String) {
    const DATA: [&str; 32] = [
        "B11", "A11", "B12", "A12", "B14", "A14", "C15", "A15", "B16", "C10", "E11", "A16", "B17", "A17",
        "C17", "A18", "B18", "D17", "C18", "E15", "D18", "E17", "E18", "E16", "D11", "C11", "E12", "F12",
        "D10", "G12", "F11", "C13",
    ];
    const SENT: [(&str, &str); 5] = [
        ("D13", "hspi_clk_in"),
        ("D15", "hspi_request_in"),
        ("G11", "hspi_valid_in"),
        ("C6", "hspi_ready_in"),
        ("D6", "mcu_credit_in"),
    ];
    if index < 32 {
        (format!("mcu_data[{index}]"), DATA[index], format!("hspi_data[{index}]"))
    } else {
        let (pin, name) = SENT[index - 32];
        (format!("from_mcu[{}]", index - 32), pin, name.to_string())
    }
}

/// The MCU's pins as one number, port A in the low half, for `tell`.
fn reading(ports: &Ports) -> u64 {
    u64::from(ports.levels[0]) | u64::from(ports.levels[1]) << 32
}

fn bit_name(bit: u8) -> String {
    pin_name(if bit < 32 { Port::A } else { Port::B }, bit % 32)
}

/// Reads the MCU's pins again and again for that many seconds. Gives the readings, how many
/// were taken in a second, and the longest time between two of them in milliseconds.
fn read_for<L: Link>(firmware: &mut Firmware<L>, seconds: f64) -> Result<(Vec<u64>, f64, f64), String> {
    let start = std::time::Instant::now();
    let mut readings = Vec::new();
    let mut last = 0.0;
    let mut longest: f64 = 0.0;
    loop {
        let now = start.elapsed().as_secs_f64();
        if now >= seconds {
            break;
        }
        readings.push(reading(&firmware.ports().map_err(failed)?));
        if readings.len() > 1 {
            longest = longest.max(now - last);
        }
        last = now;
    }
    let rate = readings.len() as f64 / start.elapsed().as_secs_f64();
    Ok((readings, rate, longest * 1000.0))
}

/// The lines as the FPGA sees them now: a frame that began after this was called. The first
/// frame that is read may have begun before, so the second one counts.
fn told<L: Link>(firmware: &mut Firmware<L>, wires: &tell::Wires) -> Result<u64, String> {
    for _ in 0..3 {
        // three frames and a bit: two whole ones are in it wherever it starts
        let (readings, _, _) = read_for(firmware, 1.9)?;
        if let Some(&lines) = tell::frames(&readings, wires).get(1) {
            return Ok(lines);
        }
    }
    Err("The FPGA's frames stopped, or the readings came too slowly for them three times in a row.".into())
}

/// With the stream design loaded: takes `count` blocks one frame at a time, each read from
/// receive buffer 0 and checked with [`StreamCheck`], then a burst, then one more block.
fn read_stream<L: Link>(firmware: &mut Firmware<L>, count: u32) -> Result<(), String> {
    // No buffer toggle: every frame lands in buffer 0.
    firmware.hspi_start(HSPI_CFG_PLAIN, HSPI_AUX_PLAIN).map_err(failed)?;
    let mut check = StreamCheck::new();
    let one = |firmware: &mut Firmware<L>, check: &mut StreamCheck, place: u32| -> Result<(), String> {
        let burst = firmware.hspi_burst(1, 50).map_err(failed)?;
        if burst.arrived != 1 {
            return Err(format!("Frame {place} did not come (INT_FLAG {:#04x}).", burst.flags));
        }
        if burst.crc_errors != 0 || burst.overflows != 0 {
            return Err(format!("The block flagged frame {place}: STATUS {:#04x}.", burst.status));
        }
        if burst.number_errors != 0 {
            // The block's number started at 0 when it was switched on; the design's counts
            // from its load. The frame is stored all the same: go on with the design's.
            let number = (burst.first_user + 1) & 0xF;
            println!("  the block's frame number was not the design's; it is set to {number} now");
            firmware.hspi_write(0x2B, number).map_err(failed)?;
        }
        // a block is 1,024 bytes (BLOCK_BYTES)
        let bytes = firmware.hspi_buffer(0, 0, 1_024).map_err(failed)?;
        let bytes: &[u8; BLOCK_BYTES] =
            bytes.as_slice().try_into().map_err(|_| "The buffer was not read whole.")?;
        let block = block_from_bytes(bytes);
        let taken = check.take(&block).map_err(|wrong| format!("Block {place}: {wrong}"))?;
        let gap = match taken.gap {
            Some(gap) if gap.blocks != 0 => format!(", after {} blocks that were not read", gap.blocks),
            Some(gap) => format!(", {} samples dropped before it", gap.samples),
            None => String::new(),
        };
        println!(
            "  block {}: samples {} to {}, {}{gap}",
            taken.sequence,
            taken.first,
            taken.first + taken.samples - 1,
            if holds_runs(&block) { "runs" } else { "plain" },
        );
        Ok(())
    };
    for place in 0..count {
        one(firmware, &mut check, place)?;
    }
    let burst = firmware.hspi_burst(255, 20).map_err(failed)?;
    #[allow(clippy::cast_precision_loss)]
    let ms = f64::from(burst.ticks) / f64::from(TICKS_PER_MS);
    println!(
        "  then 255 credits at once: {} frames in {ms:.2} ms, {} with a CRC error",
        burst.arrived, burst.crc_errors
    );
    one(firmware, &mut check, count)?;
    firmware.hspi_stop().map_err(failed)?;
    println!(
        "{} blocks read and right, {} of them runs: {} samples, each the pattern's; {} samples the design says it dropped.",
        check.blocks, check.run_blocks, check.samples, check.dropped
    );
    Ok(())
}

/// With the hear design freshly loaded: sends `count` frames to the FPGA and checks each frame
/// it sends back (gateware/hear: the same payload; in the free bits whether the CRC was
/// right, the MCU's number, the length and the low 16 free bits).
fn echo<L: Link>(firmware: &mut Firmware<L>, count: u32) -> Result<(), String> {
    // every frame back lands in buffer 0
    firmware.hspi_start(HSPI_CFG_PLAIN, HSPI_AUX_PLAIN).map_err(failed)?;
    let mut seed = 0x1234_5678u32;
    let mut ticks = 0u64;
    let mut words_sent = 0usize;
    for round in 0..count {
        // mostly short frames, as settings are; every eighth a long one, up to the longest
        const LONG: [usize; 6] = [15, 64, 100, 200, 255, 256];
        let length =
            if round % 8 == 7 { LONG[(round / 8) as usize % LONG.len()] } else { 1 + (round % 14) as usize };
        let words: Vec<u32> = (0..length)
            .map(|_| {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                seed
            })
            .collect();
        let user = (round & 0xFFF) | 0x2A_0000;
        let sent = firmware.hspi_send(user, &words).map_err(failed)?;
        if !sent.done {
            return Err(format!(
                "Frame {round} was not sent within 10 ms (INT_FLAG {:#04x}){}. Is the hear design loaded?",
                sent.flags,
                if sent.reset { "; the firmware switched the block off and on again" } else { "" }
            ));
        }
        ticks += u64::from(sent.ticks);
        words_sent += length;
        let back = firmware.hspi_burst(1, 20).map_err(failed)?;
        if back.arrived != 1 {
            return Err(format!("Frame {round} did not come back (INT_FLAG {:#04x}).", back.flags));
        }
        if back.crc_errors != 0 || back.number_errors != 0 || back.overflows != 0 {
            return Err(format!("The block flagged the frame back of {round}: STATUS {:#04x}.", back.status));
        }
        let said = back.first_user;
        let (good, number, said_length, low) =
            (said >> 25 & 1, said >> 21 & 0xF, said >> 12 & 0x1FF, said & 0xFFF);
        if good != 1 {
            return Err(format!("The FPGA found the CRC of frame {round} wrong."));
        }
        if number != u32::from(sent.sc_before & 0xF) {
            return Err(format!(
                "Frame {round} went with number {}, the FPGA saw {number}.",
                sent.sc_before & 0xF
            ));
        }
        if said_length as usize != length || low != round & 0xFFF {
            return Err(format!(
                "Frame {round}: the FPGA saw {said_length} words and free bits {low:#05x}, not {length} and {:#05x}.",
                round & 0xFFF
            ));
        }
        let bytes = firmware.hspi_buffer(0, 0, u16::try_from(4 * length).unwrap_or(0)).map_err(failed)?;
        for (at, (four, word)) in bytes.chunks(4).zip(&words).enumerate() {
            let got = u32::from_le_bytes([four[0], four[1], four[2], four[3]]);
            if got != *word {
                return Err(format!("Frame {round}, word {at}: {word:#010x} went, {got:#010x} came back."));
            }
        }
    }
    firmware.hspi_stop().map_err(failed)?;
    #[allow(clippy::cast_precision_loss)]
    let average = ticks as f64 / f64::from(count) / f64::from(TICKS_PER_MS) * 1000.0;
    println!(
        "{count} frames went to the FPGA and came back, {words_sent} words, every one right; the FPGA found every CRC and number right. Sending took {average:.1} µs on average."
    );
    Ok(())
}

/// What a start carries.
#[derive(Clone, Copy)]
enum Start<'a> {
    /// The clocks per sample (with the channels), the top's word and a trigger.
    Plain(u32, u32, Option<fpga_wire::Trigger>),
    /// For the fast design (`gateware/fast`): word 0 (its mode), the threshold's duty and sign,
    /// and the lane map. Nothing in it switches the PWM outputs on.
    Fast(u32, u16, bool, &'a fpga_wire::LaneMap),
    /// For the fast design's test pattern build: word 0 (its mode) and the period of the pattern
    /// (`packed::period_pattern`). Nothing in it switches an output on.
    Pattern(u32, u32),
}

/// Switches the HSPI block on and starts the capture design loaded: its count, frame numbers
/// and samples from 0. A design without settings does not take the start; it has to be freshly
/// loaded instead, and is said to be so.
fn start_design<L: Link>(firmware: &mut Firmware<L>, start: Start<'_>) -> Result<(), String> {
    firmware.hspi_start(HSPI_CFG_TOGGLE, HSPI_AUX_PLAIN).map_err(failed)?;
    if firmware.description().more_capabilities & CAN_SEND_TO_FPGA == 0 {
        println!(
            "This firmware cannot send settings: the design goes by what it was built with, and has to be freshly loaded."
        );
        return Ok(());
    }
    let started = match start {
        Start::Plain(divide, top, Some(trigger)) => firmware.fpga_start_triggered(divide, top, trigger),
        Start::Plain(divide, top, None) => firmware.fpga_start(divide, top),
        Start::Fast(word, duty, sign, map) => {
            firmware.fpga_start_mapped(word, fpga_wire::fast_top_word(duty, sign), None, map)
        }
        Start::Pattern(word, period) => firmware.fpga_start_pattern(word, period),
    };
    match started {
        Ok(_) => Ok(()),
        Err(FirmwareError::NotTaken) => {
            println!(
                "The design took no start: it goes by what it was built with, and has to be freshly loaded."
            );
            Ok(())
        }
        Err(error) => Err(failed(error)),
    }
}

/// Stops the capture design after a run; a design without settings needs nothing.
fn stop_design<L: Link>(firmware: &mut Firmware<L>) {
    if firmware.description().more_capabilities & CAN_SEND_TO_FPGA != 0
        && let Err(error) = firmware.fpga_stop()
        && error != FirmwareError::NotTaken
    {
        println!("The stop did not go: {error}");
    }
}

/// Writes the block before a wrong one and the wrong one to `path`, a 32-bit word a line in
/// hexadecimal (little-endian, as the link sends them), each after a line that says which.
fn dump_blocks(path: &std::ffi::OsStr, before: Option<&[u8; BLOCK_BYTES]>, wrong: &[u8; BLOCK_BYTES]) {
    use std::fmt::Write as _;
    let mut text = String::new();
    for (name, block) in [("before", before), ("wrong", Some(wrong))] {
        let Some(block) = block else { continue };
        let _ = writeln!(text, "# {name}");
        let (words, _) = block.as_chunks::<4>();
        for word in words {
            let _ = writeln!(text, "{:08x}", u32::from_le_bytes(*word));
        }
    }
    match std::fs::write(path, text) {
        Ok(()) => println!("The wrong block and the one before it are in {}.", path.to_string_lossy()),
        Err(error) => println!("The blocks could not be written to {}: {error}", path.to_string_lossy()),
    }
}

/// The fast design's base rate: its start's word 0 counts sample times of 1 ns.
const FAST_BASE_HZ: u32 = 1_000_000_000;

/// The rate of the fast design's mode for `channels` (gateware/fast/rtl/fast_modes.v): 2 Gbit/s
/// of samples, as stock streams, but 1 GS/s at most; `usb3 fast` asks for it unless told.
fn fast_rate(channels: u32) -> u32 {
    match channels {
        0..=2 => FAST_BASE_HZ,
        _ => 2_000_000_000 / channels,
    }
}

/// The most blocks `usb3 relay` takes: far more than a day at the link's rate.
const RELAY_MOST_BLOCKS: u64 = 1 << 48;

/// A long relay says how far it is this often.
const RELAY_REPORT: std::time::Duration = std::time::Duration::from_secs(60);

/// Asks the loaded design for its report and prints it.
fn design<L: Link>(firmware: &mut Firmware<L>) -> Result<(), String> {
    if !firmware.asks_design() {
        return Err(
            "This firmware cannot ask the design for its report; the analyser keeps the fixed capabilities."
                .into(),
        );
    }
    match firmware.design_report().map_err(failed)? {
        None => println!(
            "The design did not answer within {DESIGN_ANSWERS_WITHIN_MS} ms, or takes no settings: it is from before the report, and the analyser keeps the fixed capabilities."
        ),
        Some(Err(error)) => return Err(error.to_string()),
        Some(Ok(report)) => println!("The design reports itself:\n{report:#?}"),
    }
    Ok(())
}

/// How long a relay waits for a block before it says that the stream stopped.
const RELAY_QUIET: std::time::Duration = std::time::Duration::from_secs(3);

/// What `usb3 relay` is to do: the blocks to check, the packets in a burst, the design's rate,
/// and whether to ask for the relay with a count even of firmware that relays until stopped.
struct RelayRun {
    blocks: u64,
    packets: u8,
    rate: Option<u32>,
    counted: bool,
    /// The channels: the first that many inputs; 1 and 2 folded (`fpga::fast_fold`).
    channels: u32,
    /// The rate in the fast design's sample times of 1 ns (`... fast`), not clocks of 10 ns.
    fast_base: bool,
    /// The fast design's test pattern that changes every this many samples (`... period`).
    period: Option<u32>,
    /// Stop after this long instead of after `blocks` (`... seconds`).
    seconds: Option<f64>,
    /// The reads the link keeps waiting, for the gap counter.
    reads_waiting: usize,
}

/// On USB 3, with the stream design loaded: starts it and has the firmware pass the FPGA's
/// blocks on to the stream endpoint, checks every one with [`StreamCheck`] and stops after
/// `run.blocks`. Firmware that relays until stopped is asked for no count and stopped here; on
/// other firmware (or with `counted`) the relay has a count of about `run.blocks`.
fn relay<L: Link>(
    firmware: &mut Firmware<L>,
    run: RelayRun,
    trigger: Option<fpga_wire::Trigger>,
) -> Result<(), String> {
    let RelayRun { blocks, packets, rate, counted, channels, fast_base, period, seconds, reads_waiting } =
        run;
    let blocks = if seconds.is_some() { RELAY_MOST_BLOCKS } else { blocks };
    let (width, times) = fpga_wire::fast_fold(channels).ok_or("no such count of channels")?;
    if firmware.description().link != 3 {
        return Err("The relay runs on USB 3: load the design, then usb3 stay.".into());
    }
    if firmware.description().capabilities & CAN_RELAY == 0 {
        return Err("This firmware cannot pass the FPGA's frames on to its stream endpoint.".into());
    }
    let until_stopped = !counted && firmware.relays_until_stopped();
    let bursts = if until_stopped {
        None
    } else {
        // the firmware counts the relay's packets in 32 bits
        let most = u64::from(u32::MAX / u32::from(packets));
        let bursts = blocks.div_ceil(u64::from(packets));
        if bursts > most {
            return Err(format!(
                "A relay with a count passes on at most {} blocks in bursts of {packets}{}.",
                most * u64::from(packets),
                if counted { "" } else { ": this firmware cannot relay until stopped" }
            ));
        }
        Some(u32::try_from(bursts).unwrap_or(u32::MAX))
    };
    println!(
        "{}",
        match bursts {
            None => "The relay runs until this program stops it.".to_string(),
            Some(bursts) => format!("The relay has a count: {bursts} bursts of {packets} packets."),
        }
    );
    // The block's frame number starts at 0, as does the design's after a start.
    let divide = rate
        .and_then(
            |rate| if fast_base { fpga_wire::divide_at(FAST_BASE_HZ, rate) } else { fpga_wire::divide(rate) },
        )
        .unwrap_or(0);
    // the fast design's word 0: for 1 or 2 channels the sample times each sample holds too
    let word = fpga_wire::fast_rate_word(divide, channels).unwrap_or(fpga_wire::rate_word(divide, width));
    let start = match period {
        Some(period) => Start::Pattern(word, period),
        None => Start::Plain(word, 0, trigger),
    };
    start_design(firmware, start)?;
    let mut check = match period {
        Some(period) => StreamCheck::with_period(width, period),
        None => StreamCheck::folded(width, times),
    };
    let mut wrong: Option<String> = None;
    let mut quiet = false;
    let mut bytes = 0u64;
    // the block before, to be written out with a wrong one when LOGICA_DUMP names a file
    let mut before: Option<[u8; BLOCK_BYTES]> = None;
    let started = std::time::Instant::now();
    let (mut reported, mut reported_bytes) = (started, 0u64);
    let mut shape = RelayShape::new(width);
    let mut gaps = Gaps::new(reads_waiting);
    println!("Reads waiting: {reads_waiting}.");
    // without a rate the design samples at its own, 1 MS/s
    let per_second = least_blocks_per_second(rate.unwrap_or(1_000_000));
    let result = firmware.relay_until(packets, bursts, per_second, RELAY_QUIET, &mut |piece| {
        if piece.is_empty() {
            quiet = true;
            return false;
        }
        gaps.arrived(started.elapsed().as_secs_f64(), piece.len());
        bytes += piece.len() as u64;
        shape.arrived(started.elapsed().as_secs_f64(), bytes);
        shape.maybe_pause(started.elapsed().as_secs_f64(), bytes);
        for (place, packet) in piece.chunks(BLOCK_BYTES).enumerate() {
            let Ok(packet) = <&[u8; BLOCK_BYTES]>::try_from(packet) else {
                wrong = Some(format!("A packet of {} bytes came.", packet.len()));
                return false;
            };
            let block = block_from_bytes(packet);
            match check.take(&block) {
                Ok(taken) => shape.took(&taken, holds_runs(&block)),
                Err(error) => {
                    let at = check.blocks + check.lost_blocks;
                    wrong = Some(format!("The block after the {at} before it ({place} in its piece): {error}"));
                    if let Some(path) = std::env::var_os("LOGICA_DUMP") {
                        dump_blocks(&path, before.as_ref(), packet);
                    }
                    return false;
                }
            }
            before = Some(*packet);
        }
        if reported.elapsed() >= RELAY_REPORT {
            #[allow(clippy::cast_precision_loss)]
            let recent = (bytes - reported_bytes) as f64 / 1e6 / reported.elapsed().as_secs_f64();
            println!(
                "{:.0} min: {} blocks right, {} lost on the way, {} samples the design says it dropped; {recent:.1} MB/s in the last minute.",
                started.elapsed().as_secs_f64() / 60.0,
                check.blocks,
                check.lost_blocks,
                check.dropped * u64::from(times)
            );
            println!("  so far {gaps}.");
            (reported, reported_bytes) = (std::time::Instant::now(), bytes);
        }
        // a counted relay is read to its end; one without a count is stopped here
        bursts.is_some()
            || bytes / (BLOCK_BYTES as u64) < blocks
                && seconds.is_none_or(|seconds| started.elapsed().as_secs_f64() < seconds)
    });
    let seconds = started.elapsed().as_secs_f64();
    stop_design(firmware);
    let _ = firmware.hspi_stop();
    #[allow(clippy::cast_precision_loss)]
    let megabytes = bytes as f64 / 1e6;
    println!(
        "{} blocks, {megabytes:.1} MB in {seconds:.2} s in bursts of {packets}: {:.1} MB/s.",
        bytes / BLOCK_BYTES as u64,
        megabytes / seconds
    );
    // folded, a block's sample is `times` samples of the channels
    let per = u64::from(times);
    #[allow(clippy::cast_precision_loss)]
    let rate = (check.samples * per) as f64 / seconds / 1e6;
    println!(
        "{} blocks right, {} of them runs: {} samples of {channels} channels, each the pattern's ({rate:.1} MS/s arrived); {} the design says it dropped; {} blocks lost on the way.",
        check.blocks,
        check.run_blocks,
        check.samples * per,
        check.dropped * per,
        check.lost_blocks
    );
    println!("{gaps}.");
    shape.report();
    if trigger.is_some() {
        match (check.first, check.trigger) {
            (Some(first), Some(fired)) => println!(
                "The capture begins at sample {first}; the trigger fired at sample {fired}, {} samples later.",
                fired - first
            ),
            _ => println!("No block said that the trigger fired."),
        }
    }
    result.map_err(failed)?;
    if let Some(wrong) = wrong {
        return Err(wrong);
    }
    if quiet {
        return Err(format!("The stream stopped: nothing came for {} s.", RELAY_QUIET.as_secs()));
    }
    if bursts.is_none() {
        println!("This program stopped the relay once the blocks asked for had come.");
    }
    Ok(())
}

/// What a relay's blocks and their arrival say beyond right or wrong: where the analyser
/// dropped samples, plain blocks that came with fewer samples than a full one holds (a drop
/// that cut a block short costs the link as much as a full block), and how fast the start
/// came: when the first piece arrived, and the rate over the first 1 and 4 MB counted from
/// the first piece.
///
/// With `LOGICA_RELAY_PAUSE=<ms>@<MB>` the reading stops once for that many milliseconds after
/// that many megabytes (at most 1,900 ms: the firmware gives a stream up after 2 s without a
/// packet taken), as a host that is busy elsewhere would; the analyser has to hold what comes
/// meanwhile, and afterwards the rate of each second says how fast the relay catches up.
struct RelayShape {
    full: u64,
    pause: Option<(std::time::Duration, u64)>,
    /// When reading went on again, and the start of the second being counted, with the bytes.
    resumed: Option<(f64, u64)>,
    second: (f64, u64),
    seconds: Vec<f64>,
    drop_places: u64,
    short_blocks: u64,
    /// A plain block short of full that is not yet known not to be the capture's last but one.
    short_pending: bool,
    first_piece: Option<f64>,
    at_1mb: Option<f64>,
    at_4mb: Option<f64>,
}

impl RelayShape {
    fn new(width: Width) -> Self {
        let pause = std::env::var("LOGICA_RELAY_PAUSE").ok().and_then(|text| {
            let (ms, megabytes) = text.split_once('@')?;
            let ms = ms.trim().parse::<u64>().ok()?.min(1_900);
            let megabytes = megabytes.trim().parse::<u64>().ok()?;
            Some((std::time::Duration::from_millis(ms), megabytes * 1_000_000))
        });
        Self {
            full: 250 * u64::from(32 / width.bits()),
            pause,
            resumed: None,
            second: (0.0, 0),
            seconds: Vec::new(),
            drop_places: 0,
            short_blocks: 0,
            short_pending: false,
            first_piece: None,
            at_1mb: None,
            at_4mb: None,
        }
    }

    fn arrived(&mut self, seconds: f64, bytes: u64) {
        self.first_piece.get_or_insert(seconds);
        if bytes >= 1_000_000 {
            self.at_1mb.get_or_insert(seconds);
        }
        if bytes >= 4_000_000 {
            self.at_4mb.get_or_insert(seconds);
        }
    }

    fn maybe_pause(&mut self, seconds: f64, bytes: u64) {
        if let Some((ms, after)) = self.pause
            && bytes >= after
        {
            self.pause = None;
            std::thread::sleep(ms);
            let now = seconds + ms.as_secs_f64();
            self.resumed = Some((now, bytes));
            self.second = (now, bytes);
            return;
        }
        // the first ten seconds after the pause, a rate each
        if self.resumed.is_some() && self.seconds.len() < 10 && seconds - self.second.0 >= 1.0 {
            #[allow(clippy::cast_precision_loss)]
            let rate = (bytes - self.second.1) as f64 / 1e6 / (seconds - self.second.0);
            self.seconds.push(rate);
            self.second = (seconds, bytes);
        }
    }

    fn took(&mut self, taken: &logica_fnirsi_dla_protocol::packed::Taken, runs: bool) {
        if taken.gap.is_some_and(|gap| gap.dropped) {
            self.drop_places += 1;
        }
        // the block a stop ends is short and comes right before the last
        if self.short_pending && !taken.last {
            self.short_blocks += 1;
        }
        self.short_pending = !runs && !taken.last && taken.samples < self.full;
    }

    fn report(&self) {
        let Some(first) = self.first_piece else { return };
        let rate = |at: Option<f64>, megabytes: f64| {
            at.map_or("-".to_string(), |at| {
                if at > first { format!("{:.1}", megabytes / (at - first)) } else { "-".to_string() }
            })
        };
        println!(
            "The design dropped samples in {} places; {} plain blocks came short of {} samples, not counting the one a stop ends. The first piece came {:.2} ms after the start; from it, the first MB at {} MB/s, the first 4 MB at {} MB/s.",
            self.drop_places,
            self.short_blocks,
            self.full,
            first * 1e3,
            rate(self.at_1mb, 1.0),
            rate(self.at_4mb, 4.0),
        );
        if let Some((at, bytes)) = self.resumed {
            let each: Vec<String> = self.seconds.iter().map(|rate| format!("{rate:.1}")).collect();
            #[allow(clippy::cast_precision_loss)]
            let megabytes = bytes as f64 / 1e6;
            println!(
                "Reading paused after {megabytes:.0} MB and went on at {at:.2} s; then each second: {} MB/s.",
                each.join(", ")
            );
        }
    }
}

/// The fewest blocks a second a capture design sends at `rate`: one at least every 1.3 ms
/// (its flush), or one with each sample when they come slower.
fn least_blocks_per_second(rate: u32) -> u32 {
    rate.clamp(1, 700)
}

/// How the bits of a capture behaved: samples, samples high and changes, per bit.
#[derive(Default, Clone)]
struct BitCount {
    samples: u64,
    high: [u64; 32],
    changes: [u64; 32],
}

impl BitCount {
    /// Counts `count` samples of a block with `value` and returns the last sample time's
    /// channels; `before` is the one counted before, for the changes. Folded (`times` 2 or 4,
    /// `fpga::fast_fold`), each sample holds `times` sample times of `lines` channels, the
    /// earliest lowest, which are counted one by one: `count` of them in a row repeat the same
    /// `times` values, so the changes between them repeat too.
    fn count_run(&mut self, before: Option<u32>, value: u32, count: u64, times: u32, lines: usize) -> u32 {
        let each: Vec<u32> = fpga_wire::unfold(value, times).collect();
        let last = *each.last().unwrap_or(&value);
        self.samples += count * each.len() as u64;
        for bit in 0..lines {
            let high = each.iter().filter(|time| *time >> bit & 1 != 0).count() as u64;
            self.high[bit] += high * count;
            let mut changes = 0;
            let mut previous = before;
            for time in &each {
                if previous.is_some_and(|previous| (previous ^ time) >> bit & 1 != 0) {
                    changes += 1;
                }
                previous = Some(*time);
            }
            // each further sample: from the last time of the one before round to the last
            let round = (0..each.len())
                .filter(|&at| (each[at] ^ each[(at + 1) % each.len()]) >> bit & 1 != 0)
                .count();
            self.changes[bit] += changes + (count - 1) * round as u64;
        }
        last
    }

    /// One bit as the bench reads it: low, high, or the frequency it changes at.
    fn say(&self, bit: usize, rate: u32) -> String {
        if self.samples == 0 {
            return "-".into();
        }
        #[allow(clippy::cast_precision_loss)]
        let (changes, high, samples) = (self.changes[bit] as f64, self.high[bit] as f64, self.samples as f64);
        if changes < 4.0 {
            return if high > samples / 2.0 { "high".into() } else { "low".into() };
        }
        let hertz = changes / 2.0 / (samples / f64::from(rate));
        format!("{:.0}k/{:.0}%", hertz / 1e3, 100.0 * high / samples)
    }
}

/// On USB 3, with the inputs design loaded: starts it with this setting at `rate`, relays
/// `blocks` blocks and says how each input behaved. In a sweep the samples carry the threshold
/// setting in bits 16 to 27, and each setting is counted on its own, from 20 ms after it began.
fn inputs<L: Link>(
    firmware: &mut Firmware<L>,
    setting: fpga_wire::InputsSetting,
    blocks: u32,
    rate: u32,
    (width, times): (Width, u32),
    trigger: Option<fpga_wire::Trigger>,
    // the fast design: its lane map and its start's word 0
    fast: Option<(&fpga_wire::LaneMap, u32)>,
) -> Result<(), String> {
    let map = fast.map(|(map, _)| map);
    if firmware.description().link != 3 || firmware.description().capabilities & CAN_RELAY == 0 {
        return Err("This runs on USB 3 with firmware that relays: load the design, then usb3 stay.".into());
    }
    let sweep = setting.sweep;
    if sweep && width != Width::W32 {
        return Err(
            "sweep carries its setting in bits 16 to 27 of each sample: it needs all 32 channels.".into()
        );
    }
    let divide = fpga_wire::divide(rate).unwrap_or(0);
    match fast {
        Some((map, word)) => start_design(firmware, Start::Fast(word, setting.duty, setting.sign, map))?,
        None => start_design(
            firmware,
            Start::Plain(fpga_wire::rate_word(divide, width), setting.word(), trigger),
        )?,
    }
    let mut decoder = Decoder::new(width);
    // the channels: folded, a sample of the block holds `times` sample times of fewer
    let lines = (width.bits() / times.max(1)) as usize;
    let per = u64::from(times.max(1));
    // the input each bit of a sample is: the lane map's, or the bit's own number
    let input_of =
        |bit: usize| map.and_then(|map| map.inputs().get(bit)).map_or(bit, |input| usize::from(*input));
    let settle = u64::from(rate) / 50;
    let mut counts: std::collections::BTreeMap<u32, BitCount> = std::collections::BTreeMap::new();
    // the setting being counted, where it began, and the value before
    let (mut setting, mut began) = (u32::MAX, 0u64);
    let before = std::cell::Cell::new(None::<u32>);
    let (mut wrong, mut dropped, mut samples) = (None::<String>, 0u64, 0u64);
    // the block's first value, for the trigger's sample
    let first_value = std::cell::Cell::new(None::<u32>);
    let (mut window, mut fired) = (None::<u64>, None::<(u64, Option<u32>, Option<u32>)>);
    let mut gaps = Vec::<(u64, u64)>::new();
    let mut count = |run: Run| {
        if first_value.get().is_none() {
            first_value.set(Some(run.value));
        }
        let key = if sweep { run.value >> 16 & 0xFFF } else { 0 };
        if key != setting {
            (setting, began) = (key, run.index);
            before.set(None);
        }
        let from = run.index.max(began + if sweep { settle } else { 0 });
        let end = run.index + run.count;
        if end <= from {
            before.set(fpga_wire::unfold(run.value, times).last());
            return;
        }
        let entry = counts.entry(key).or_default();
        before.set(Some(entry.count_run(before.get(), run.value, end - from, times, lines)));
    };
    let started = std::time::Instant::now();
    let result = firmware.stream_relay(4, blocks.div_ceil(4), least_blocks_per_second(rate), &mut |piece| {
        if wrong.is_some() {
            return;
        }
        for packet in piece.chunks(BLOCK_BYTES) {
            let Ok(packet) = <&[u8; BLOCK_BYTES]>::try_from(packet) else {
                wrong = Some(format!("A packet of {} bytes came.", packet.len()));
                return;
            };
            let value_before = before.get();
            first_value.set(None);
            match decoder.take(&block_from_bytes(packet), &mut count) {
                Ok(taken) => {
                    window.get_or_insert(taken.first);
                    if taken.trigger && fired.is_none() {
                        fired = Some((taken.first, value_before, first_value.get()));
                    }
                    samples += taken.samples;
                    if let Some(gap) = taken.gap {
                        dropped += gap.samples;
                        gaps.push((gap.at, gap.samples));
                        before.set(None);
                    }
                }
                Err(error) => {
                    wrong = Some(format!("A block could not be decoded: {error:?}"));
                    return;
                }
            }
        }
    });
    let seconds = started.elapsed().as_secs_f64();
    stop_design(firmware);
    let _ = firmware.hspi_stop();
    result.map_err(failed)?;
    if let Some(wrong) = wrong {
        return Err(wrong);
    }
    // folded, counted in sample times of the channels
    let (samples, dropped) = (samples * per, dropped * per);
    #[allow(clippy::cast_precision_loss)]
    let length = samples as f64 / f64::from(rate);
    println!(
        "{samples} samples of {lines} channels ({length:.2} s of signal) in {seconds:.2} s; {dropped} dropped by the design."
    );
    if let (Some(first), Some(last)) = (gaps.first(), gaps.last()) {
        println!(
            "Dropped in {} places: the first {} at sample {}, the last {} at sample {}.",
            gaps.len(),
            first.1 * per,
            first.0 * per,
            last.1 * per,
            last.0 * per
        );
    }
    if trigger.is_some() {
        let hex = |value: Option<u32>| value.map_or("-".to_string(), |value| format!("{value:08x}"));
        match (window, fired) {
            (Some(first), Some((at, was, is))) => println!(
                "The capture begins at sample {first}; the trigger fired at sample {at}, {} samples later: the inputs were {} before it and {} at it.",
                at - first,
                hex(was),
                hex(is)
            ),
            _ => println!("No block said that the trigger fired."),
        }
    }
    if sweep {
        println!(
            "sign duty  IN0a      IN1a      IN2a      IN3a      | IN0b      IN1b      IN2b      IN3b      | IN4a-IN11a high"
        );
        for (key, entry) in &counts {
            let line: Vec<String> = (0..8).map(|bit| format!("{:<9}", entry.say(bit, rate))).collect();
            let high: String =
                (8..16).map(|bit| if entry.high[bit] * 2 > entry.samples { '1' } else { '0' }).collect();
            println!(
                "{:>4} {:>4}  {} | {} | {high}",
                key >> 11 & 1,
                key & 0x7FF,
                line[..4].join(" "),
                line[4..].join(" ")
            );
        }
    } else if let Some(entry) = counts.get(&0) {
        for row in 0..lines.div_ceil(8) {
            let line: Vec<String> = (row * 8..(row * 8 + 8).min(lines))
                .map(|bit| format!("IN{:<2} {:<10}", input_of(bit), entry.say(bit, rate)))
                .collect();
            println!("{}", line.join(" "));
        }
    }
    Ok(())
}

/// With a slow build of the send design loaded: gives it a credit and the MCU's ready by hand,
/// reads the frame off the pins and checks it, `count` times.
fn read_sent<L: Link>(firmware: &mut Firmware<L>, count: u32, words: usize) -> Result<(), String> {
    let high =
        |ports: &Ports, port: Port, pin: u8| ports.levels[usize::from(port == Port::B)] >> pin & 1 != 0;
    let line = |firmware: &mut Firmware<L>, port, pin, on: bool| {
        firmware.set_line(port, pin, if on { Mode::DriveHigh } else { Mode::DriveLow }).map_err(failed)
    };
    // The MCU's ready low, and time for a frame that was under way to end.
    line(firmware, Port::A, 10, false)?;

    // How fast is the link's clock, and how often do the readings come?
    let (readings, rate, _) = read_for(firmware, 1.0)?;
    let turns = readings.windows(2).filter(|pair| (pair[0] ^ pair[1]) >> sent::CLOCK & 1 != 0).count();
    if turns < 4 {
        return Err("The link's clock (PA19) does not move: is a build of the send design loaded?".into());
    }
    #[allow(clippy::cast_precision_loss)]
    let half = 1.0 / turns as f64;
    let per_half = rate * half;
    println!(
        "The link's clock: about {:.1} Hz. {rate:.0} readings a second, {per_half:.0} in each half period.",
        0.5 / half
    );
    if per_half < 4.0 {
        return Err("That is too fast to read off the pins. This needs a build of the send design with a slow link clock (gateware/send/README.md).".into());
    }
    let period = 2.0 * half;

    let mut before: Option<sent::Header> = None;
    for place in 0..count {
        let ports = firmware.ports().map_err(failed)?;
        if high(&ports, Port::A, sent::REQUEST) {
            return Err("The FPGA's request (PA18) is high before a credit was given: a frame is owed from before. Load the design anew.".into());
        }
        // one credit: the other level on PB23
        line(firmware, Port::B, 23, !high(&ports, Port::B, 23))?;
        let (waiting, _, _) = read_for(firmware, 3.0 * period)?;
        if !waiting.iter().any(|&reading| reading >> sent::REQUEST & 1 != 0) {
            return Err("The FPGA did not raise its request (PA18) after the credit.".into());
        }
        line(firmware, Port::A, 10, true)?;
        // seven periods of waiting, the header, the payload, the CRC, and the end
        #[allow(clippy::cast_precision_loss)]
        let (readings, _, _) = read_for(firmware, (7.0 + words as f64 + 2.0 + 5.0) * period)?;
        line(firmware, Port::A, 10, false)?;
        let frames = sent::frames(&readings);
        let [frame] = frames.as_slice() else {
            return Err(format!("{} frames were read where one was asked for.", frames.len()));
        };
        let text = frame.iter().map(|word| format!("{word:08x}")).collect::<Vec<_>>().join(" ");
        println!("Frame {place}: {text}");
        match sent::check(frame, words) {
            Ok(header) => {
                println!(
                    "  right: number {}, count {}, the payload and the CRC as they should be.",
                    header.number, header.count
                );
                if let Some(before) = before
                    && (header.number != (before.number + 1) % 16 || header.count != before.count + 1)
                {
                    return Err(format!(
                        "It does not follow the frame before, which had number {} and count {}.",
                        before.number, before.count
                    ));
                }
                before = Some(header);
            }
            Err(sent::Wrong::Words(read)) => {
                return Err(format!(
                    "{read} words were read; a frame has a header, {words} payload words and a CRC."
                ));
            }
            Err(sent::Wrong::Top(header)) => {
                return Err(format!("The header {header:#010x} has one of its two top bits set."));
            }
            Err(sent::Wrong::Payload(index, got)) => {
                return Err(format!(
                    "Payload word {index} reads {got:#010x}, which is not the frame's count and the word's index."
                ));
            }
            Err(sent::Wrong::Crc(got, made)) => {
                return Err(format!(
                    "The last word is {got:#010x}; the CRC of the words before it is {made:#010x}."
                ));
            }
        }
        // the design takes its request back and waits for the ready to be low
        read_for(firmware, 2.0 * period)?;
    }
    println!("{count} frames read off the pins, each as the send design should send it.");
    Ok(())
}

/// With the tell design loaded: finds the four wires it sends on, then sets every other line
/// to the FPGA high alone, all others low, and says which of the FPGA's pins saw it.
fn map<L: Link>(firmware: &mut Firmware<L>) -> Result<(), String> {
    let before = firmware.ports().map_err(failed)?;
    // Every line the firmware lets us pull is a line to the FPGA; pull them all down, so that
    // none floats while another is tried.
    let mut pulled: Vec<(Port, u8)> = Vec::new();
    let mut driven: Vec<(Port, u8)> = Vec::new();
    for (index, port) in [Port::A, Port::B].into_iter().enumerate() {
        for number in 0..32 {
            if before.driven[index] & (1 << number) != 0 {
                // the supply's switch and other pins that are no line to the FPGA are refused
                if firmware.set_line(port, number, Mode::DriveLow).is_ok() {
                    driven.push((port, number));
                }
            } else if firmware.set_line(port, number, Mode::PullDown).is_ok() {
                pulled.push((port, number));
            }
        }
    }
    let result = map_lines(firmware, &pulled, &driven);
    // Leave the lines as they were found, whatever happened: inputs without a pull, and the
    // lines the MCU drives low.
    for &(port, number) in &pulled {
        firmware.set_line(port, number, Mode::Float).map_err(failed)?;
    }
    for &(port, number) in &driven {
        firmware.set_line(port, number, Mode::DriveLow).map_err(failed)?;
    }
    println!(
        "Every line that was pulled is an input without a pull again, and the lines the MCU drives are low."
    );
    result
}

fn map_lines<L: Link>(
    firmware: &mut Firmware<L>,
    pulled: &[(Port, u8)],
    driven: &[(Port, u8)],
) -> Result<(), String> {
    let (readings, rate, longest) = read_for(firmware, 2.5)?;
    println!(
        "{rate:.0} readings of the pins a second, the longest wait between two {longest:.1} ms; a bit of the design's frame lasts 10.5 ms."
    );
    let wires = match tell::find_wires(&readings) {
        Ok(wires) => wires,
        Err(tell::WiresError::NotFour(bits)) => {
            let names: Vec<String> = bits.iter().map(|&bit| bit_name(bit)).collect();
            return Err(format!(
                "The tell design sends on four lines, and {} of the MCU's pins changed{}{}. Is the design loaded (dla_fw load)?",
                bits.len(),
                if names.is_empty() { "" } else { ": " },
                names.join(" ")
            ));
        }
        Err(tell::WiresError::NoFrames(bits)) => {
            let names: Vec<String> = bits.iter().map(|&bit| bit_name(bit)).collect();
            return Err(format!(
                "{} change, but not as the tell design's frames. Is that design loaded, and do the readings come fast enough?",
                names.join(" ")
            ));
        }
    };
    println!("The four lines the FPGA sends on (its pins by the DLA-16 Plus's list):");
    for (bit, pin, what) in [
        (wires.number, "E7", "to_mcu[0], hspi_clk_out: changes at every bit"),
        (wires.first, "B10", "to_mcu[1], hspi_request_out: high in a frame's first bit"),
        (wires.bit, "A10", "to_mcu[2], hspi_valid_out: the bit"),
        (wires.inverse, "E8", "to_mcu[3], hspi_ready_out: the bit, inverted"),
    ] {
        println!("  {:<5} {pin:<4} {what}", bit_name(bit));
    }
    let is_wire = |port: Port, number: u8| {
        let bit = number + if port == Port::B { 32 } else { 0 };
        [wires.number, wires.first, wires.bit, wires.inverse].contains(&bit)
    };

    let rest = told(firmware, &wires)?;
    if rest == 0 {
        println!("With every line low the FPGA sees every line low.");
    } else {
        let high: Vec<String> =
            (0..tell::LINES).filter(|&line| rest >> line & 1 != 0).map(|line| told_line(line).0).collect();
        println!(
            "With every line low the FPGA still sees high: {}. No MCU pin we can set holds these low.",
            high.join(" ")
        );
    }

    println!("Each line set high alone, and what the FPGA saw go high with it:");
    let mut seen_by: Vec<Vec<String>> = vec![Vec::new(); tell::LINES];
    let lines = pulled.iter().map(|&line| (line, Mode::PullUp, Mode::PullDown, "pulled"));
    let lines = lines.chain(driven.iter().map(|&line| (line, Mode::DriveHigh, Mode::DriveLow, "driven")));
    for ((port, number), high, low, how) in lines {
        if is_wire(port, number) {
            continue;
        }
        firmware.set_line(port, number, high).map_err(failed)?;
        let frame = told(firmware, &wires);
        firmware.set_line(port, number, low).map_err(failed)?;
        let rose = frame? & !rest;
        let name = pin_name(port, number);
        let saw: Vec<String> = (0..tell::LINES)
            .filter(|&line| rose >> line & 1 != 0)
            .map(|line| {
                seen_by[line].push(name.clone());
                let (port, pin, list_name) = told_line(line);
                format!("{port} ({pin}, {list_name})")
            })
            .collect();
        let saw = if saw.is_empty() {
            "nothing: it reaches no pin of the FPGA that the design reads".to_string()
        } else {
            saw.join(" and ")
        };
        println!("  {name:<5} {how}  {saw}");
    }
    for (line, pins) in seen_by.iter().enumerate() {
        let (port, pin, _) = told_line(line);
        match pins.len() {
            1 => {}
            0 => println!("No MCU pin moved {port} ({pin})."),
            _ => println!("{port} ({pin}) followed more than one MCU pin: {}.", pins.join(" ")),
        }
    }
    Ok(())
}

fn run() -> Result<(), String> {
    let words: Vec<String> = std::env::args().skip(1).collect();
    let mut words: Vec<&str> = words.iter().map(String::as_str).collect();
    match words.as_slice() {
        ["recover"] => return recover(false),
        ["recover", "all"] => return recover(true),
        _ => {}
    }
    if let ["threshold", "fit", paths @ ..] = &words[..]
        && !paths.is_empty()
    {
        return threshold::fit::run(paths);
    }
    // `... channels <1|2|4|8|16|32>` at the end of usb3 relay, inputs or fast (before a trigger);
    // 1 and 2 are the fast design's folded modes, in blocks of 4 lanes
    let channels_given = words.contains(&"channels");
    let channels = match words.iter().position(|word| *word == "channels") {
        Some(at) => {
            let channels = words
                .get(at + 1)
                .and_then(|text| text.parse::<u32>().ok())
                .filter(|channels| fpga_wire::fast_fold(*channels).is_some())
                .ok_or("channels takes 1, 2, 4, 8, 16 or 32: the first that many inputs go in a sample (1 and 2 only on the fast design).")?;
            words.drain(at..at + 2);
            channels
        }
        None => 32,
    };
    let (width, times) = fpga_wire::fast_fold(channels).unwrap_or((Width::W32, 1));
    if times > 1 && words.starts_with(&["usb3", "inputs"]) {
        return Err("channels 1 and 2 are the fast design's: the inputs design takes 4, 8, 16 or 32.".into());
    }
    // `... lanes <input,input,...>` at the end of usb3 fast: the input of each lane, in order
    let lanes = match words.iter().position(|word| *word == "lanes") {
        Some(at) => {
            let list =
                words.get(at + 1).copied().ok_or("lanes takes the input of each lane, such as 5,31,0,17.")?;
            let inputs: Result<Vec<u8>, _> = list.split(',').map(str::parse::<u8>).collect();
            let inputs = inputs.map_err(|_| "lanes takes the input of each lane, such as 5,31,0,17: numbers 0 to 31 with commas between.")?;
            words.drain(at..at + 2);
            Some(inputs)
        }
        None => None,
    };
    if lanes.is_some() && !words.starts_with(&["usb3", "fast"]) {
        return Err(
            "lanes belongs to usb3 fast: the other subcommands take the first inputs (channels).".into()
        );
    }
    // `... trigger <mask> <value> <edge> <before>` at the end of usb3 relay or usb3 inputs
    let trigger = match words.iter().position(|word| *word == "trigger") {
        Some(at) => {
            let number = |text: &str| match text.strip_prefix("0x") {
                Some(hex) => u32::from_str_radix(hex, 16).ok(),
                None => text.parse().ok(),
            };
            let given: Vec<Option<u32>> = words[at + 1..].iter().map(|text| number(text)).collect();
            let [Some(mask), Some(value), Some(edge), Some(before)] = given.as_slice() else {
                return Err("trigger takes the lines that must match, their values, the lines of which one must change (each a number, 0x for hexadecimal) and the samples kept from before it.".into());
            };
            words.truncate(at);
            let before = u16::try_from(*before).unwrap_or(u16::MAX).min(fpga_wire::MOST_BEFORE);
            Some(fpga_wire::Trigger { mask: *mask, value: *value, edge: *edge, before })
        }
        None => None,
    };
    // `... counted` at the end of usb3 relay: the relay with a count, even where it need not be
    let counted = match words.iter().position(|word| *word == "counted") {
        Some(at) => {
            words.remove(at);
            true
        }
        None => false,
    };
    // `... period <n>` with usb3 relay: the fast design's test pattern that changes every n samples
    let period = match words.iter().position(|word| *word == "period") {
        Some(at) if words.starts_with(&["usb3", "relay"]) => {
            let samples_a_word = 32 / width.bits();
            let period = words
                .get(at + 1)
                .and_then(|text| text.parse::<u32>().ok())
                .filter(|period| (1..=fpga_wire::MOST_PERIOD).contains(period))
                .ok_or("period takes the samples between two changes of the fast design's test pattern, 1 to 16,777,215.")?;
            if times > 1 {
                return Err(
                    "period is for 4, 8, 16 or 32 channels: the folded modes send the stream pattern.".into(),
                );
            }
            if period != 1 && period < samples_a_word {
                return Err(format!(
                    "With {} channels the pattern changes at every sample (period 1) or at most once in {samples_a_word} samples (period {samples_a_word} or more).",
                    width.bits()
                ));
            }
            words.drain(at..at + 2);
            Some(period)
        }
        Some(_) => {
            return Err("period belongs to usb3 relay, with the fast design's test pattern build.".into());
        }
        None => None,
    };
    // `... seconds <s>` with usb3 relay: stop after that long, however many blocks came
    let seconds = match words.iter().position(|word| *word == "seconds") {
        Some(at) if words.starts_with(&["usb3", "relay"]) => {
            let seconds = words
                .get(at + 1)
                .and_then(|text| text.parse::<f64>().ok())
                .filter(|seconds| *seconds > 0.0 && seconds.is_finite())
                .ok_or("seconds takes how long the relay runs, more than 0.")?;
            words.drain(at..at + 2);
            Some(seconds)
        }
        Some(_) => return Err("seconds belongs to usb3 relay.".into()),
        None => None,
    };
    // `... fast` at the end of usb3 relay: the rate counts the fast design's 1 ns, not 10 ns
    let fast_base = match words.iter().position(|word| *word == "fast") {
        Some(at) if words.starts_with(&["usb3", "relay"]) => {
            words.remove(at);
            true
        }
        _ => false,
    };
    // Read the words first, so that a wrong one does not need the analyser.
    enum Plan {
        Describe,
        Design,
        Supply(Supply),
        Ports,
        Line(Port, u8, Mode),
        Scan,
        Map,
        Flash(Flash),
        Listen,
        Load(Vec<u8>, u8),
        Usb3,
        /// Tenths of a second, the mode, and for a survey the starts, the tenths off and the link
        /// configuration.
        Usb3Try(u8, u8, Option<(u8, u8, u16)>),
        Failure(Which),
        FailureForget,
        /// Switch exactly these on, or only say which are.
        Behaviour(Option<u8>),
        Usb3Last,
        /// Megabytes and the packets in a burst.
        Stream(u32, u8),
        Relay(u64, u8, Option<u32>),
        Inputs(bool, u32, u32, u16, bool),
        /// The fast design: blocks, the rate, duty, sign, lane map and the start's word 0 (the mode).
        Fast(u32, u32, u16, bool, fpga_wire::LaneMap, u32),
        Hspi,
        HspiOn(u8, u8),
        HspiOff,
        /// How many, the payload words to check, and the milliseconds to wait for each.
        HspiFrames(u32, u16, u8),
        /// The buffer, from where, and how many bytes.
        HspiBuffer(u8, u16, u16),
        HspiSet(u8, u32),
        /// Credits at once, and the milliseconds without a frame after which to stop.
        HspiBurst(u8, u8),
        /// Frames, and the payload words of each.
        Sent(u32, usize),
        /// Blocks to read one at a time.
        HspiBlocks(u32),
        HspiEcho(u32),
        HspiSend(u16),
        HspiLines,
        Bootloader,
        /// The file to write, the inputs with their millivolts, and the runs each way.
        Threshold(String, Vec<(u8, i32)>, u32),
    }
    let plan = match words.as_slice() {
        ["describe"] => Plan::Describe,
        ["design"] => Plan::Design,
        ["supply", "on"] => Plan::Supply(Supply::On),
        ["supply", "off"] => Plan::Supply(Supply::Off),
        ["supply", "reload"] => Plan::Supply(Supply::OffAndOn),
        ["ports"] => Plan::Ports,
        ["line", name, setting] => {
            let (port, number) = pin(name)?;
            Plan::Line(port, number, mode(setting)?)
        }
        ["scan"] => Plan::Scan,
        ["map"] => Plan::Map,
        ["flash", "id"] => Plan::Flash(Flash::Id),
        ["flash", "sleep"] => Plan::Flash(Flash::Sleep),
        ["flash", "wake"] => Plan::Flash(Flash::Wake),
        ["listen"] => Plan::Listen,
        ["load", path, rest @ ..] => {
            let flags = match rest {
                [] => 0,
                ["counter"] => LOAD_SET_COUNTER,
                ["keep"] => LOAD_KEEP_COUNTER,
                ["both"] => LOAD_SET_COUNTER | LOAD_KEEP_COUNTER,
                _ => return Err(USAGE.into()),
            };
            let image = std::fs::read(path).map_err(|error| format!("{path} cannot be read: {error}."))?;
            Plan::Load(image, flags)
        }
        ["usb3"] => Plan::Usb3,
        ["usb3", "try"] => Plan::Usb3Try(20, 0, None),
        ["usb3", "enumerate"] => Plan::Usb3Try(30, 4, None),
        ["usb3", "stay"] => Plan::Usb3Try(1, 5, None),
        ["usb3", "stream"] => Plan::Stream(256, 4),
        ["usb3", "stream", megabytes, rest @ ..] if rest.len() <= 1 => {
            let megabytes = megabytes.parse().ok().filter(|count| (1..=2048).contains(count));
            let packets = match rest.first() {
                Some(text) => text.parse().ok().filter(|count| (1..=16).contains(count)),
                None => Some(16),
            };
            match (megabytes, packets) {
                (Some(megabytes), Some(packets)) => Plan::Stream(megabytes, packets),
                _ => return Err("usb3 stream takes the megabytes to send, 1 to 2048, and the packets in a burst, 1 to 16.".into()),
            }
        }
        ["usb3", "relay"] => Plan::Relay(16_384, 4, None),
        ["usb3", "inputs", kind, rest @ ..] if rest.len() <= 4 && (*kind == "sweep" || *kind == "plain") => {
            let blocks = rest.first().map_or(Some(65_536), |text| {
                text.parse().ok().filter(|count| (1..=16_777_216).contains(count))
            });
            let rate = rest.get(1).map_or(Some(5_000_000), |text| {
                text.parse().ok().filter(|rate| fpga_wire::divide(*rate).is_some())
            });
            let duty = rest.get(2).map_or(Some(384), |text| text.parse().ok().filter(|duty| *duty < 2048));
            let sign = rest.get(3).map_or(Some(false), |text| match *text {
                "0" => Some(false),
                "1" => Some(true),
                _ => None,
            });
            match (blocks, rate, duty, sign) {
                (Some(blocks), Some(rate), Some(duty), Some(sign)) => {
                    Plan::Inputs(*kind == "sweep", blocks, rate, duty, sign)
                }
                _ => return Err("usb3 inputs takes sweep or plain, the blocks to pass on, the sample rate in samples per second (100 MHz divided by 1 to 16,777,215), the threshold's duty (0 to 2,047) and its sign (0 or 1).".into()),
            }
        }
        ["usb3", "fast", rest @ ..] if rest.len() <= 4 => {
            let blocks = rest.first().map_or(Some(65_536), |text| {
                text.parse().ok().filter(|count| (1..=16_777_216).contains(count))
            });
            // the rate: the mode's own for the channels unless given
            let fast_channels = match (&lanes, channels_given) {
                (Some(inputs), false) => u32::try_from(inputs.len()).unwrap_or(0),
                (_, true) => channels,
                (None, false) => 8,
            };
            let rate = rest.get(1).map_or(Some(fast_rate(fast_channels)), |text| {
                text.parse().ok().filter(|rate| fpga_wire::divide_at(FAST_BASE_HZ, *rate).is_some())
            });
            let duty = rest.get(2).map_or(Some(384), |text| text.parse().ok().filter(|duty| *duty < 2048));
            let sign = rest.get(3).map_or(Some(false), |text| match *text {
                "0" => Some(false),
                "1" => Some(true),
                _ => None,
            });
            let (Some(blocks), Some(rate), Some(duty), Some(sign)) = (blocks, rate, duty, sign) else {
                return Err("usb3 fast takes the blocks to pass on, the sample rate (1 GS/s divided by a whole number; the mode's own unless given), the threshold's duty (0 to 2,047) and its sign (0 or 1).".into());
            };
            if trigger.is_some() {
                return Err("The fast design reads no trigger: leave trigger out.".into());
            }
            let first = |count: u32| (0..=31u8).take(count as usize).collect::<Vec<u8>>();
            let inputs = match (&lanes, channels_given) {
                (Some(inputs), true) if inputs.len() != channels as usize => {
                    return Err(format!(
                        "channels {channels} and {} lanes do not go together: a sample has one lane for each channel.",
                        inputs.len()
                    ));
                }
                (Some(inputs), _) => inputs.clone(),
                (None, _) => first(fast_channels),
            };
            if fpga_wire::fast_fold(fast_channels).is_none() {
                return Err("lanes takes 1, 2, 4, 8 or 16 inputs, each once, lane 0 first.".into());
            }
            // 32 channels take every input and no map; the design ignores one, and the start
            // carries the first 16 as any start must
            let map_inputs = if fast_channels == 32 { first(16) } else { inputs };
            let map = fpga_wire::LaneMap::folded(&map_inputs).map_err(|error| error.to_string())?;
            let divide = fpga_wire::divide_at(FAST_BASE_HZ, rate).unwrap_or(0);
            let word = fpga_wire::fast_rate_word(divide, fast_channels).ok_or("no such mode")?;
            Plan::Fast(blocks, rate, duty, sign, map, word)
        }
        ["usb3", "relay", blocks, rest @ ..] if rest.len() <= 2 => {
            let blocks = blocks.parse().ok().filter(|count| (1..=RELAY_MOST_BLOCKS).contains(count));
            let packets = match rest.first() {
                Some(text) => text.parse().ok().filter(|count| (1..=16).contains(count)),
                None => Some(4),
            };
            let rate = match rest.get(1) {
                Some(text) => text
                    .parse()
                    .ok()
                    .filter(|rate| {
                        if fast_base {
                            fpga_wire::divide_at(FAST_BASE_HZ, *rate).is_some()
                        } else {
                            fpga_wire::divide(*rate).is_some()
                        }
                    })
                    .map(Some),
                None => Some(None),
            };
            match (blocks, packets, rate) {
                (Some(blocks), Some(packets), Some(rate)) => Plan::Relay(blocks, packets, rate),
                _ => return Err("usb3 relay takes the blocks to pass on, 1 to 2^48, the packets in a burst, 1 to 16, and the sample rate (100 MHz divided by 1 to 16,777,215).".into()),
            }
        }
        ["usb3", "survey", numbers @ ..] if numbers.len() <= 4 => {
            // the link configuration in hexadecimal, then starts, tenths on and tenths off
            let mut values = [0u16, 16, 5, 3];
            for (index, (value, text)) in values.iter_mut().zip(numbers).enumerate() {
                let parsed = if index == 0 {
                    u16::from_str_radix(text.trim_start_matches("0x"), 16).ok()
                } else {
                    text.parse().ok().filter(|count| (1..=50).contains(count))
                };
                *value = parsed.ok_or("usb3 survey takes the link configuration in hexadecimal (0 for the usual one), then the starts, the tenths of a second on and off, each 1 to 50.")?;
            }
            let [link_cfg, starts, on, off] = values;
            let byte = |value: u16| u8::try_from(value).unwrap_or(u8::MAX);
            Plan::Usb3Try(byte(on), 7, Some((byte(starts), byte(off), link_cfg)))
        }
        ["usb3", "threshold", path, rest @ ..] => {
            let (inputs, runs) = match rest {
                [inputs @ .., "runs", runs] => {
                    (inputs, runs.parse().ok().filter(|runs| (1..=20).contains(runs)))
                }
                inputs => (inputs, Some(3)),
            };
            let runs = runs.ok_or("runs takes how often to go over each flip in each direction, 1 to 20.")?;
            if path.contains('=') {
                return Err("usb3 threshold takes the file to write first, then the inputs.".into());
            }
            // before the analyser is opened: a session's file is not written over
            if std::path::Path::new(path).exists() {
                return Err(format!("{path} is there already; name another file."));
            }
            Plan::Threshold((*path).to_string(), threshold::named(inputs)?, runs)
        }
        ["usb3", "leave"] => Plan::Usb3Try(1, 6, None),
        ["usb3", "away"] => Plan::Usb3Try(10, 1, None),
        ["usb3", "away", "engine"] => Plan::Usb3Try(10, 2, None),
        ["usb3", "away", "chip"] => Plan::Usb3Try(10, 3, None),
        ["usb3", "try", seconds] => match seconds.parse::<u8>() {
            Ok(seconds) if (1..=5).contains(&seconds) => Plan::Usb3Try(seconds * 10, 0, None),
            _ => return Err("A try lasts 1 to 5 whole seconds.".into()),
        },
        ["usb3", "last"] => Plan::Usb3Last,
        ["usb3", "failure"] => Plan::Failure(Which::Held),
        ["usb3", "failure", "now"] => Plan::Failure(Which::Now),
        ["usb3", "failure", "forget"] => Plan::FailureForget,
        ["usb3", "behaviour"] => Plan::Behaviour(None),
        ["usb3", "behaviour", names @ ..] => Plan::Behaviour(Some(failure::behaviours_named(names)?)),
        ["hspi"] => Plan::Hspi,
        ["hspi", "off"] => Plan::HspiOff,
        ["hspi", "on", bytes @ ..] if bytes.len() <= 2 => Plan::HspiOn(
            bytes.first().map_or(Ok(HSPI_CFG_PLAIN), |text| hex_u8(text))?,
            bytes.get(1).map_or(Ok(HSPI_AUX_PLAIN), |text| hex_u8(text))?,
        ),
        ["hspi", "frames", numbers @ ..] if numbers.len() <= 3 => {
            let number = |at: usize, default: u32, most: u32, what: &str| match numbers.get(at) {
                None => Ok(default),
                Some(text) => text
                    .parse::<u32>()
                    .ok()
                    .filter(|&value| value <= most)
                    .ok_or(format!("{text} is not {what}.")),
            };
            let count = number(0, 16, 10_000_000, "a number of frames up to 10,000,000")?;
            let words =
                number(1, u32::from(HSPI_SEND_WORDS), 1_024, "a number of payload words up to 1,024")?;
            let within = number(2, 20, 100, "a number of milliseconds from 1 to 100")?;
            if count == 0 || within == 0 {
                return Err("Ask for at least one frame and wait at least 1 ms.".into());
            }
            Plan::HspiFrames(count, u16::try_from(words).unwrap_or(0), u8::try_from(within).unwrap_or(20))
        }
        ["hspi", "burst", numbers @ ..] if numbers.len() <= 2 => {
            let number = |at: usize, default: u8, most: u8| match numbers.get(at) {
                None => Ok(default),
                Some(text) => text
                    .parse::<u8>()
                    .ok()
                    .filter(|value| (1..=most).contains(value))
                    .ok_or(format!("{text} is not a number from 1 to {most}.")),
            };
            Plan::HspiBurst(number(0, 16, 255)?, number(1, 5, 100)?)
        }
        ["hspi", "buffer", numbers @ ..] if numbers.len() <= 3 => {
            let number = |at: usize, default: u16| match numbers.get(at) {
                None => Ok(default),
                Some(text) => text.parse::<u16>().map_err(|_| format!("{text} is not a number.")),
            };
            let (buffer, offset, bytes) = (number(0, 0)?, number(1, 0)?, number(2, 64)?);
            if buffer > 1 || offset >= HSPI_BUFFER_BYTES {
                return Err(format!("There are buffers 0 and 1, of {HSPI_BUFFER_BYTES} bytes each."));
            }
            Plan::HspiBuffer(u8::from(buffer == 1), offset, bytes)
        }
        ["hspi", "set", offset, value] => Plan::HspiSet(hex_u8(offset)?, hex_u32(value)?),
        ["hspi", "lines"] => Plan::HspiLines,
        ["hspi", "blocks"] => Plan::HspiBlocks(20),
        ["hspi", "echo"] => Plan::HspiEcho(100),
        ["hspi", "send"] => Plan::HspiSend(4),
        ["hspi", "send", words] => Plan::HspiSend(
            words
                .parse()
                .ok()
                .filter(|words| (1..=256).contains(words))
                .ok_or("hspi send takes 1 to 256 words.")?,
        ),
        ["hspi", "echo", count] => Plan::HspiEcho(
            count.parse().ok().filter(|count| *count != 0).ok_or("hspi echo takes the number of frames.")?,
        ),
        ["hspi", "blocks", number] => Plan::HspiBlocks(
            number
                .parse::<u32>()
                .ok()
                .filter(|value| (1..=10_000).contains(value))
                .ok_or(format!("{number} is not a number of blocks from 1 to 10,000."))?,
        ),
        ["sent", numbers @ ..] if numbers.len() <= 2 => {
            let number = |at: usize, default: u16| match numbers.get(at) {
                None => Ok(default),
                Some(text) => text
                    .parse::<u16>()
                    .ok()
                    .filter(|value| (1..=1_024).contains(value))
                    .ok_or(format!("{text} is not a number from 1 to 1,024.")),
            };
            Plan::Sent(u32::from(number(0, 3)?), usize::from(number(1, 4)?))
        }
        ["bootloader"] => Plan::Bootloader,
        _ => return Err(USAGE.into()),
    };

    // read before the analyser is opened, so that a wrong value does not need it
    let reads_waiting = match std::env::var("LOGICA_READS_WAITING") {
        Ok(text) => text
            .parse()
            .ok()
            .filter(|reads| (1..=1024).contains(reads))
            .ok_or(format!("LOGICA_READS_WAITING={text}: give the reads to keep waiting, 1 to 1,024."))?,
        Err(_) => READS_WAITING,
    };

    if let Plan::Failure(which) = plan {
        return show_failure(which);
    }
    let transport = find::open_only()
        .map_err(|error| error.0)?
        .ok_or("No FNIRSI DLA (USB ID 1a86:5537) is connected.")?;
    let link = UsbLink::new(transport).with_reads_waiting(reads_waiting);
    let mut firmware = Firmware::identify(link).map_err(failed)?;
    show(firmware.description());
    if let Ok(text) = std::env::var("LOGICA_RELAY_ARM") {
        let tenths: u8 = text
            .parse()
            .map_err(|_| format!("LOGICA_RELAY_ARM={text}: give tenths of a microsecond, 0 to 255."))?;
        if firmware.set_relay_arming(tenths) {
            println!(
                "The relay arms the next burst no sooner than {:.1} µs after a burst's end.",
                f64::from(tenths.max(3)) / 10.0
            );
        } else {
            println!("This firmware's relay has no short path: LOGICA_RELAY_ARM is not sent.");
        }
    }

    if std::env::var_os("LOGICA_TRACE").is_some() {
        show_trace(&firmware.trace().map_err(failed)?);
    }
    let order = std::env::var("LOGICA_ORDER").ok().map(|text| {
        u8::from_str_radix(text.trim_start_matches("0x"), 16)
            .map_err(|_| format!("LOGICA_ORDER={text}: give the bits in hexadecimal."))
    });
    let order = order.transpose()?.unwrap_or(0);
    firmware.set_order(order);
    if order != 0 {
        println!("Variant {order:#04x} of the stream's steps (#356).");
    }

    match plan {
        Plan::Describe => {}
        Plan::Design => design(&mut firmware)?,
        Plan::Supply(supply) => {
            let on = firmware.fpga_supply(supply).map_err(failed)?;
            println!("The FPGA's supply is {} now.", if on { "on" } else { "off" });
            if on && supply != Supply::Off {
                println!("The FPGA takes about 2 s to load its image from the flash.");
            }
        }
        Plan::Ports => show_ports(&firmware.ports().map_err(failed)?),
        Plan::Map => map(&mut firmware)?,
        Plan::Line(port, number, mode) => {
            firmware.set_line(port, number, mode).map_err(failed)?;
            let ports = firmware.ports().map_err(failed)?;
            let index = usize::from(port == Port::B);
            let level = ports.levels[index] & (1 << number) != 0;
            println!("{} is set and reads {}.", pin_name(port, number), if level { "high" } else { "low" });
        }
        Plan::Scan => scan(&mut firmware)?,
        Plan::Flash(what) => {
            let id = firmware.flash(what).map_err(failed)?;
            println!("The flash answers the ID request with {:02x} {:02x} {:02x}.", id[0], id[1], id[2]);
            if id.iter().all(|&byte| byte == id[0]) && (id[0] == 0xFF || id[0] == 0) {
                println!("That is an idle line, not an ID: the flash is asleep or does not answer.");
            }
        }
        Plan::Listen => show_heard(&firmware.listen().map_err(failed)?),
        Plan::Load(image, flags) => {
            if firmware.description().capabilities & CAN_LOAD_FPGA == 0 {
                return Err("This firmware cannot load an FPGA image over USB.".into());
            }
            println!("Sending {} bytes. Nothing is written to the flash.", image.len());
            show_loaded(&firmware.load_fpga(&image, flags).map_err(failed)?, image.len());
        }
        Plan::Usb3 => {
            let r = firmware.usb3_registers().map_err(failed)?;
            println!("The USB 3 block's registers, as they read (the firmware does not use the block):");
            for (name, value) in [
                ("LINK_CFG", r.link_cfg),
                ("LINK_CTRL", r.link_ctrl),
                ("LINK_INT_CTRL", r.link_int_ctrl),
                ("LINK_INT_FLAG", r.link_int_flag),
                ("LINK_STATUS", r.link_status),
                ("USB_CONTROL", r.usb_control),
                ("USB_STATUS", r.usb_status),
                ("UEP_CFG", r.uep_cfg),
            ] {
                println!("  {name:<14} {value:#010x}");
            }
        }
        Plan::Failure(_) => unreachable!("shown before the firmware is asked anything"),
        Plan::FailureForget => {
            firmware.forget_failure().map_err(|error| error.to_string())?;
            println!("The firmware holds no record now. The next failure makes one.");
        }
        Plan::Behaviour(change) => {
            let on = match change {
                Some(behaviours) => firmware.set_behaviours(behaviours),
                None => firmware.behaviours(),
            }
            .map_err(|error| error.to_string())?;
            println!(
                "The firmware's USB 3 side behaves {}, until it starts again.",
                failure::behaviour_names(on)
            );
            for (bit, name, does) in failure_wire::BEHAVIOURS {
                println!("  {} {name:<16} {does}", if on & bit != 0 { "on " } else { "off" });
            }
        }
        Plan::Usb3Last => show_trial(&firmware.usb3_trial().map_err(failed)?),
        Plan::Stream(megabytes, packets) => {
            if firmware.description().link != 3 {
                return Err("The stream test runs on USB 3: usb3 stay first.".into());
            }
            let burst = usize::from(packets) * 1024;
            let bursts = megabytes * 1024 * 1024 / u32::try_from(burst).unwrap_or(u32::MAX);
            let (mut number, mut bytes, mut wrong) = (0u32, 0usize, 0u32);
            let started = std::time::Instant::now();
            let result = firmware.stream_test(packets, bursts, &mut |piece| {
                for one in piece.chunks(burst) {
                    if let Some(place) = logica_fnirsi_dla_protocol::ours::check_stream_burst(one, number) {
                        wrong += 1;
                        let word = |at: usize| {
                            one.get(4 * at..4 * at + 4).map_or(0, |b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
                        };
                        if wrong <= 8 {
                            println!(
                                "Burst {number} is wrong from word {place} on: it has {:#x} there, and {:#x} as its number; its last word is {:#x}.",
                                word(place),
                                word(0),
                                word(burst / 4 - 1)
                            );
                        }
                        // go on from the number this burst says it has
                        if place == 0 {
                            number = word(0);
                        }
                    }
                    number = number.wrapping_add(1);
                }
                bytes += piece.len();
            });
            let seconds = started.elapsed().as_secs_f64();
            #[allow(clippy::cast_precision_loss)]
            let megabytes_got = bytes as f64 / (1024.0 * 1024.0);
            println!(
                "{megabytes_got:.1} MB in {seconds:.2} s in bursts of {packets}: {:.1} MB/s ({:.0} Mbit/s).",
                megabytes_got / seconds,
                megabytes_got / seconds * 8.0 * 1.048_576
            );
            if wrong == 0 {
                println!("Every word was as expected.");
            } else {
                println!("{wrong} bursts were not as expected.");
            }
            result.map_err(failed)?;
        }
        Plan::Relay(blocks, packets, rate) => {
            relay(
                &mut firmware,
                RelayRun {
                    blocks,
                    packets,
                    rate,
                    counted,
                    channels,
                    fast_base,
                    period,
                    seconds,
                    reads_waiting,
                },
                trigger,
            )?;
        }
        Plan::Inputs(sweep, blocks, rate, duty, sign) => {
            let setting = fpga_wire::InputsSetting { duty, sign, test_outputs: true, sweep };
            inputs(&mut firmware, setting, blocks, rate, (width, 1), trigger, None)?;
        }
        Plan::Fast(blocks, rate, duty, sign, map, word) => {
            // the threshold only: the test outputs stay off (this path never sets them)
            let setting = fpga_wire::InputsSetting { duty, sign, test_outputs: false, sweep: false };
            let fold = (fpga_wire::width_of(word), fpga_wire::times_of(word));
            inputs(&mut firmware, setting, blocks, rate, fold, None, Some((&map, word)))?;
        }
        Plan::Threshold(path, inputs, runs) => threshold::bench::run(&mut firmware, &inputs, runs, &path)?,
        Plan::Usb3Try(tenths, mode, survey) => {
            let away_only = mode != 0 && mode != 4;
            let mut away = u64::from(tenths) * 100;
            if let Some((starts, off, link_cfg)) = survey {
                firmware.survey_usb3(starts, tenths, off, link_cfg).map_err(failed)?;
                away = u64::from(starts) * (away + u64::from(off) * 100 + 50);
            } else {
                firmware.try_usb3(tenths, mode).map_err(failed)?;
            }
            match mode {
                5 => println!("The analyser leaves USB 2 and comes up on USB 3."),
                6 => println!("The analyser leaves USB 3 and comes back on USB 2."),
                7 => println!(
                    "The analyser leaves USB 2 and brings the USB 3 link up again and again, for {} s.",
                    away / 1000
                ),
                _ => println!(
                    "The analyser leaves USB 2 for {} s{}.",
                    f32::from(tenths) / 10.0,
                    if away_only { " and does nothing else" } else { " and tries the USB 3 link" }
                ),
            }
            std::thread::sleep(std::time::Duration::from_millis(away + 500));
            // it comes back as a new device: wait for it, then ask
            let mut found = None;
            for _ in 0..80 {
                std::thread::sleep(std::time::Duration::from_millis(250));
                if let Ok(Some(transport)) = find::open_only()
                    && let Ok(firmware) = Firmware::identify(UsbLink::new(transport))
                {
                    found = Some(firmware);
                    break;
                }
            }
            let mut firmware = found.ok_or("The analyser did not come back within 20 s. Unplug it and plug it in again; usb3 last then says nothing, the try is forgotten.")?;
            if mode == 5 {
                // the first commands over USB 3
                show(&firmware.describe().map_err(failed)?);
                show_ports(&firmware.ports().map_err(failed)?);
                if firmware.description().link == 3 {
                    println!("That was asked and answered over USB 3. usb3 leave goes back to USB 2.");
                } else {
                    println!(
                        "The analyser is on USB 2: it did not stay on USB 3. usb3 last says what the link reported."
                    );
                }
            } else {
                show_trial(&firmware.usb3_trial().map_err(failed)?);
            }
        }
        Plan::Hspi
        | Plan::HspiOn(..)
        | Plan::HspiOff
        | Plan::HspiFrames(..)
        | Plan::HspiBurst(..)
        | Plan::HspiBuffer(..)
        | Plan::HspiSet(..)
        | Plan::HspiBlocks(..)
            if firmware.description().capabilities & CAN_HSPI == 0 =>
        {
            return Err(
                "This firmware cannot receive from the FPGA: it has no command for the HSPI block.".into()
            );
        }
        Plan::HspiEcho(..) | Plan::HspiSend(..)
            if firmware.description().more_capabilities & CAN_SEND_TO_FPGA == 0 =>
        {
            return Err("This firmware cannot send to the FPGA: it is older than the send command.".into());
        }
        Plan::Hspi => show_hspi(&firmware.hspi_registers().map_err(failed)?),
        Plan::HspiOn(cfg, aux) => {
            show_hspi(&firmware.hspi_start(cfg, aux).map_err(failed)?);
            println!("The MCU now drives its clock towards the FPGA and answers a request with its ready.");
        }
        Plan::HspiOff => show_hspi(&firmware.hspi_stop().map_err(failed)?),
        Plan::HspiFrames(count, words, within) => hspi_frames(&mut firmware, count, words, within)?,
        Plan::HspiBurst(credits, within) => {
            let burst = firmware.hspi_burst(credits, within).map_err(failed)?;
            let ms = |ticks: u32| f64::from(ticks) / f64::from(TICKS_PER_MS);
            println!(
                "{} of {} frames arrived back to back, {} of them taken by the block with their counts in order.",
                burst.arrived, burst.asked, burst.good
            );
            if burst.arrived != 0 {
                println!(
                    "Their counts run from {} to {}. From the first credit to the last frame: {:.3} ms; the longest time between two: {:.3} ms.",
                    burst.first_user,
                    burst.last_user,
                    ms(burst.ticks),
                    ms(burst.longest_gap)
                );
                if burst.ticks != 0 {
                    let each = f64::from(burst.arrived) / (ms(burst.ticks) / 1000.0);
                    println!(
                        "That is {each:.0} frames a second: {:.1} MB/s if a frame has {HSPI_SEND_WORDS} payload words, {:.1} MB/s if it has 1,024.",
                        each * f64::from(HSPI_SEND_WORDS) * 4.0 / 1e6,
                        each * 4096.0 / 1e6
                    );
                }
            }
            if burst.arrived != burst.good {
                println!(
                    "Wrong: {} with a CRC error, {} with a number mismatch, {} with an overflow, {} whose count does not follow.",
                    burst.crc_errors, burst.number_errors, burst.overflows, burst.wrong_counts
                );
            }
            if burst.timed_out {
                println!("No frame came for {within} ms, and the firmware stopped waiting.");
            }
            println!(
                "At the end: INT_FLAG {:#04x}, STATUS {:#04x}, RX_SC {:#04x} (before the credits {:#04x}).",
                burst.flags, burst.status, burst.sc_after, burst.sc_before
            );
        }
        Plan::HspiBuffer(buffer, offset, bytes) => {
            let read = firmware.hspi_buffer(buffer, offset, bytes).map_err(failed)?;
            println!("Receive buffer {buffer} from byte {offset}:");
            for (row, line) in read.chunks(16).enumerate() {
                println!("  {:>4}  {}", usize::from(offset) + 16 * row, hex(line));
            }
        }
        Plan::HspiSet(offset, value) => show_hspi(&firmware.hspi_write(offset, value).map_err(failed)?),
        Plan::Sent(count, words) => read_sent(&mut firmware, count, words)?,
        Plan::HspiBlocks(count) => read_stream(&mut firmware, count)?,
        Plan::HspiEcho(count) => echo(&mut firmware, count)?,
        Plan::HspiSend(words) => {
            let words: Vec<u32> = (0..u32::from(words)).map(|word| 0x5EED_0000 | word).collect();
            let sent = firmware.hspi_send(0x123, &words).map_err(failed)?;
            println!(
                "{} words: {}; INT_FLAG {:#04x}, RTX_STATUS {:#04x}, TX_SC {:#04x} before and {:#04x} after, {:.1} µs.",
                words.len(),
                match (sent.done, sent.reset) {
                    (true, _) => "the block sent the frame",
                    (false, true) =>
                        "not sent within 10 ms; the firmware switched the block off and on again",
                    (false, false) => "not sent within 10 ms",
                },
                sent.flags,
                sent.status,
                sent.sc_before,
                sent.sc_after,
                f64::from(sent.ticks) / f64::from(TICKS_PER_MS) * 1000.0
            );
        }
        Plan::HspiLines => {
            let word = sent::word(reading(&firmware.ports().map_err(failed)?));
            println!("The 32 data lines read {word:#010x} (bit n is data line n).");
        }
        Plan::Bootloader => {
            firmware.enter_bootloader().map_err(failed)?;
            println!("Sent. The analyser restarts and waits in its bootloader; dla_boot talks to it there.");
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plain_run_counts_samples_highs_and_changes() {
        let mut count = BitCount::default();
        let last = count.count_run(None, 0b101, 10, 1, 8);
        assert_eq!(last, 0b101);
        assert_eq!(count.samples, 10);
        assert_eq!((count.high[0], count.high[1], count.high[2]), (10, 0, 10));
        assert_eq!(count.changes[0], 0, "nothing before it");
        count.count_run(Some(last), 0b100, 5, 1, 8);
        assert_eq!((count.changes[0], count.changes[2]), (1, 0));
        // 32 lanes: the top bit counts too
        let mut wide = BitCount::default();
        wide.count_run(Some(0), 1 << 31, 3, 1, 32);
        assert_eq!((wide.high[31], wide.changes[31]), (3, 1));
    }

    #[test]
    fn a_folded_run_counts_each_sample_time() {
        // 1 channel, four times a sample: 0,1,1,0 repeated three times is 12 sample times, 6
        // high, and changes 0>1 and 1>0 in each, and 0>0 between them: 6, plus none from before
        let mut count = BitCount::default();
        let last = count.count_run(Some(0), 0b0110, 3, 4, 1);
        assert_eq!(last, 0);
        assert_eq!((count.samples, count.high[0], count.changes[0]), (12, 6, 6));
        // 2 channels, two times: (ch0, ch1) = (1, 0) then (0, 1), twice; from (1, 0) before
        let mut two = BitCount::default();
        let last = two.count_run(Some(0b01), 0b10_01, 2, 2, 2);
        assert_eq!(last, 0b10);
        assert_eq!(two.samples, 4);
        assert_eq!((two.high[0], two.high[1]), (2, 2));
        // ch0: 1>1 (none), 1>0, then 0>1, 1>0: 3; ch1 likewise 3
        assert_eq!((two.changes[0], two.changes[1]), (3, 3));
        // a steady input folded: no changes, every time high
        let mut steady = BitCount::default();
        steady.count_run(Some(1), 0xF, 1_000, 4, 1);
        assert_eq!((steady.samples, steady.high[0], steady.changes[0]), (4_000, 4_000, 0));
    }

    #[test]
    fn each_mode_has_its_rate() {
        assert_eq!(fast_rate(1), 1_000_000_000);
        assert_eq!(fast_rate(2), 1_000_000_000);
        assert_eq!(fast_rate(4), 500_000_000);
        assert_eq!(fast_rate(8), 250_000_000);
        assert_eq!(fast_rate(16), 125_000_000);
        assert_eq!(fast_rate(32), 62_500_000);
        for channels in [1, 2, 4, 8, 16, 32] {
            let divide = fpga_wire::divide_at(FAST_BASE_HZ, fast_rate(channels));
            assert!(divide.is_some(), "{channels} channels: a whole number of nanoseconds");
        }
    }
}

/// What a traced stream counted (#356), by the places the firmware keeps it in.
fn show_trace(words: &[u32]) {
    let at = |index: usize| f64::from(words.get(index).copied().unwrap_or(0));
    let each = |sum: usize, times: f64| if times > 0.0 { at(sum) / 15.0 / times } else { 0.0 };
    let range = |from: usize, many: usize| words.get(from..from + many).unwrap_or_default();
    println!("trace: {} events, {} held for a second report", at(0), at(1));
    println!(
        "trace: not fast because the next frames were not there {}, the register did not stand {}; readings until it stood {:.2} an event",
        at(2),
        at(3),
        at(4) / at(26).max(1.0)
    );
    println!(
        "trace: packets gone at the first reading, 0 to 4 and more: {:?}; unsent by the block, 0 to 4: {:?}",
        range(8, 6),
        range(14, 5)
    );
    println!("trace: waited for the count {} times, {:.2} us each", at(6), each(7, at(6)));
    println!(
        "trace: an event named right after the clear {}, at the first, second, third look after the ready {:?}; the first look {:.2} us after the ready",
        at(5),
        range(68, 3),
        each(71, at(0))
    );
    for (step, name) in [
        "first reading",
        "gone or not",
        "settling",
        "address and control written",
        "name read and cleared",
        "looked after",
        "told",
    ]
    .iter()
    .enumerate()
    {
        let times = if step < 3 { at(0) } else { at(26) };
        println!("trace: step {name}: {:.3} us", each(19 + step, times));
    }
    for (path, name) in [
        "fast",
        "slow, sent at once",
        "slow, frames missing",
        "stopped by the host",
        "found without an event",
    ]
    .iter()
    .enumerate()
    {
        println!(
            "trace: path {name}: {} times, {:.2} us from the event to the ready",
            at(26 + path),
            each(31 + path, at(26 + path))
        );
    }
    println!("trace: event to ready, in half microseconds: {:?}", range(36, 16));
    println!("trace: arming to event, 8 us or less, 9, ... 23 or more: {:?}", range(52, 16));
    println!(
        "trace: the rest of the loop {} times, {:.2} us each, {:.2} at most",
        at(72),
        each(73, at(72)),
        at(74) / 15.0
    );
}
