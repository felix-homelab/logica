//! SPI NOR flash: the commands a serial flash is spoken to with, read from an SPI decoder
//! (a stacked decoder, `docs/architecture.md`).
//!
//! Every chip-select frame is one command: an opcode on MOSI, then, as the command asks, an
//! address, dummy bytes and data to the flash (MOSI) or from it (MISO). The command set is the
//! one nearly all 25-series flashes share (the names are the datasheets' own).

use serde::{Deserialize, Serialize};

use logica_core::Sample;

use crate::bytes::low_byte;
use crate::format::{self, char_of, hex, hex2};
use crate::num;
use crate::protocol::{Protocol, ProtocolInfo, symptoms};
use crate::stack::{Layer, Recognised, StackSetup, StackedDecoder, decoder, read_all};
use crate::stream::{NewFrame, Out};
use crate::types::*;

/// The address a command takes.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Addr {
    None,
    /// Three bytes, or four in 4-byte address mode.
    Mode,
    Three,
    Four,
}

/// What follows the address and dummy bytes.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Data {
    None,
    /// Memory contents from the flash, on MISO.
    Read,
    /// Memory contents to the flash, on MOSI.
    Program,
    /// Status register 1 from the flash.
    Status,
    /// Another register or an identifier, from the flash (`true`) or to it.
    Bytes(bool, &'static str),
    /// The JEDEC ID: manufacturer, memory type, capacity.
    Jedec,
    /// Manufacturer and device ID.
    MakerDevice,
    /// Sent on this many lines at once, which an SPI decoder cannot read.
    Lines(u8),
}

struct Command {
    op: u8,
    name: &'static str,
    addr: Addr,
    dummy: usize,
    data: Data,
    /// Ignored by the flash unless write enable came before.
    write: bool,
    help: &'static str,
}

const fn cmd(op: u8, name: &'static str, help: &'static str) -> Command {
    Command { op, name, addr: Addr::None, dummy: 0, data: Data::None, write: false, help }
}

const fn at(c: Command, addr: Addr, dummy: usize, data: Data) -> Command {
    Command { addr, dummy, data, ..c }
}

const fn write(c: Command) -> Command {
    Command { write: true, ..c }
}

const READ: &str = "The flash sends its contents from the address on, for as long as it is clocked.";
const FAST: &str = "As Read data, with a dummy byte after the address so the clock can be faster.";
const PROGRAM: &str = "Writes the bytes that follow, within one page; bits can only go from 1 to 0.";
const ERASE: &str = "Sets every byte of the stretch that holds the address to FF.";

const COMMANDS: &[Command] = &[
    cmd(
        0x06,
        "Write enable",
        "Sets the write enable latch; the next program, erase or status write needs it.",
    ),
    cmd(0x04, "Write disable", "Clears the write enable latch."),
    cmd(
        0x50,
        "Write enable for volatile status",
        "Lets the next status write change the volatile copy only.",
    ),
    at(
        cmd(0x05, "Read status register 1", "Busy and write-enable flags, and the block protection."),
        Addr::None,
        0,
        Data::Status,
    ),
    at(
        cmd(0x35, "Read status register 2", "On most chips: quad enable and more protection bits."),
        Addr::None,
        0,
        Data::Bytes(true, "Status register 2"),
    ),
    at(
        cmd(0x15, "Read status register 3", "On most chips: drive strength and address mode."),
        Addr::None,
        0,
        Data::Bytes(true, "Status register 3"),
    ),
    write(at(
        cmd(
            0x01,
            "Write status register 1",
            "Sets the block protection (and register 2, with a second byte).",
        ),
        Addr::None,
        0,
        Data::Bytes(false, "Status register"),
    )),
    write(at(
        cmd(0x31, "Write status register 2", "Sets register 2."),
        Addr::None,
        0,
        Data::Bytes(false, "Status register 2"),
    )),
    write(at(
        cmd(0x11, "Write status register 3", "Sets register 3."),
        Addr::None,
        0,
        Data::Bytes(false, "Status register 3"),
    )),
    at(cmd(0x03, "Read data", READ), Addr::Mode, 0, Data::Read),
    at(cmd(0x0B, "Fast read", FAST), Addr::Mode, 1, Data::Read),
    at(
        cmd(0x3B, "Fast read, dual output", "As Fast read, with the data on two lines."),
        Addr::Mode,
        1,
        Data::Lines(2),
    ),
    at(
        cmd(0x6B, "Fast read, quad output", "As Fast read, with the data on four lines."),
        Addr::Mode,
        1,
        Data::Lines(4),
    ),
    at(cmd(0xBB, "Fast read, dual I/O", "Address and data on two lines."), Addr::None, 0, Data::Lines(2)),
    at(cmd(0xEB, "Fast read, quad I/O", "Address and data on four lines."), Addr::None, 0, Data::Lines(4)),
    write(at(cmd(0x02, "Page program", PROGRAM), Addr::Mode, 0, Data::Program)),
    write(at(
        cmd(0x32, "Quad page program", "As Page program, with the data on four lines."),
        Addr::Mode,
        0,
        Data::Lines(4),
    )),
    write(at(cmd(0x20, "Sector erase (4 KB)", ERASE), Addr::Mode, 0, Data::None)),
    write(at(cmd(0x52, "Block erase (32 KB)", ERASE), Addr::Mode, 0, Data::None)),
    write(at(cmd(0xD8, "Block erase (64 KB)", ERASE), Addr::Mode, 0, Data::None)),
    write(cmd(0xC7, "Chip erase", "Sets every byte of the flash to FF.")),
    write(cmd(0x60, "Chip erase", "Sets every byte of the flash to FF.")),
    at(cmd(0x9F, "Read JEDEC ID", "Who made the flash, its type and its size."), Addr::None, 0, Data::Jedec),
    at(
        cmd(0x90, "Read manufacturer and device ID", "The older identification."),
        Addr::Three,
        0,
        Data::MakerDevice,
    ),
    at(
        cmd(0xAB, "Release power-down", "Wakes the flash; clocked on, it also sends its device ID."),
        Addr::None,
        3,
        Data::Bytes(true, "Device ID"),
    ),
    cmd(0xB9, "Power-down", "The flash ignores everything but Release power-down from here on."),
    at(
        cmd(0x4B, "Read unique ID", "A serial number set at the factory."),
        Addr::None,
        4,
        Data::Bytes(true, "Unique ID"),
    ),
    at(
        cmd(0x5A, "Read SFDP", "The flash's own description of its commands and sizes."),
        Addr::Three,
        1,
        Data::Bytes(true, "SFDP"),
    ),
    cmd(0x66, "Enable reset", "Must come right before Reset."),
    cmd(0x99, "Reset", "The flash stops what it does and starts as after power-up."),
    cmd(0x75, "Suspend", "Pauses an erase or program so that the flash can be read."),
    cmd(0x7A, "Resume", "Carries on with the paused erase or program."),
    cmd(0xB7, "Enter 4-byte address mode", "Addresses have four bytes from here on."),
    cmd(0xE9, "Exit 4-byte address mode", "Addresses have three bytes from here on."),
    at(cmd(0x13, "Read data (4-byte address)", READ), Addr::Four, 0, Data::Read),
    at(cmd(0x0C, "Fast read (4-byte address)", FAST), Addr::Four, 1, Data::Read),
    write(at(cmd(0x12, "Page program (4-byte address)", PROGRAM), Addr::Four, 0, Data::Program)),
    write(at(cmd(0x21, "Sector erase (4 KB, 4-byte address)", ERASE), Addr::Four, 0, Data::None)),
    write(at(cmd(0xDC, "Block erase (64 KB, 4-byte address)", ERASE), Addr::Four, 0, Data::None)),
    at(
        cmd(0x48, "Read security register", "A small area apart from the main memory."),
        Addr::Mode,
        1,
        Data::Bytes(true, "Security register"),
    ),
    write(at(
        cmd(0x42, "Program security register", "Writes the bytes that follow to it."),
        Addr::Mode,
        0,
        Data::Bytes(false, "Security register"),
    )),
    write(at(cmd(0x44, "Erase security register", "Sets it to FF."), Addr::Mode, 0, Data::None)),
    write(cmd(0x7E, "Global block lock", "Protects every block.")),
    write(cmd(0x98, "Global block unlock", "Removes the protection of every block.")),
];

fn command(op: u8) -> Option<&'static Command> {
    COMMANDS.iter().find(|c| c.op == op)
}

/// The maker behind a JEDEC manufacturer ID (the one-byte ids serial flashes use).
pub fn manufacturer(id: u8) -> Option<&'static str> {
    Some(match id {
        0x01 => "Spansion (Infineon)",
        0x0B => "XTX",
        0x1C => "Eon",
        0x1F => "Adesto (Atmel, Renesas)",
        0x20 => "Micron (ST, Numonyx) or XMC",
        0x37 => "AMIC",
        0x5E => "Zbit",
        0x68 => "Boya",
        0x85 => "Puya",
        0x8C => "ESMT",
        0x9D => "ISSI",
        0xA1 => "Fudan",
        0xBF => "Microchip (SST)",
        0xC2 => "Macronix",
        0xC8 => "GigaDevice",
        0xEF => "Winbond",
        _ => return None,
    })
}

/// The size most makers mean by a capacity code: 2^code bytes, written in bits as on the package.
pub fn capacity(code: u8) -> Option<String> {
    match code {
        0x11..=0x19 => Some(format!("{} Mbit", 1u32 << (code - 0x11))),
        0x0A..=0x10 => Some(format!("{} kbit", 8u32 << (code - 0x0A))),
        _ => None,
    }
}

/// What status register 1 says: "ready, write enabled".
pub fn status_text(v: u8) -> String {
    let mut parts = vec![if v & 1 == 1 { "busy" } else { "ready" }.to_string()];
    if v & 2 != 0 {
        parts.push("write enabled".into());
    }
    let bp = v >> 2 & 7;
    if bp != 0 {
        parts.push(format!("block protection {bp:03b}"));
    }
    if v & 0x80 != 0 {
        parts.push("status register protected".into());
    }
    parts.join(", ")
}

/// One byte of the SPI decoder below.
#[derive(Clone, Copy)]
struct Byte {
    start: Sample,
    end: Sample,
    value: u8,
}

fn bytes_on(frames: &[Frame], lane: u32) -> Vec<Byte> {
    frames
        .iter()
        .filter(|f| f.kind == FrameKind::Data && f.lane == lane && f.row == 0)
        .map(|f| Byte { start: f.start, end: f.end, value: low_byte(num::to_u64(f.value.unwrap_or(0.0))) })
        .collect()
}

fn bytes_text(n: usize) -> String {
    format!("{n} byte{}", format::s(n as u64))
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SpiFlash {
    /// Whether addresses have four bytes now.
    four: bool,
    /// The write enable latch, once a command or a status read has told.
    wel: Option<bool>,
    /// Write enable for the volatile status register came before.
    volatile: bool,
    has_cs: bool,
    commands: u64,
    unknown: u64,
    cut: u64,
    read: u64,
    programmed: u64,
    erases: u64,
    on_lines: u64,
}

impl SpiFlash {
    /// The bytes of a payload as frames and packet bytes; returns what the title says about them.
    #[allow(clippy::too_many_arguments)]
    fn payload(
        &mut self,
        c: &Command,
        data: &[Byte],
        lane: u32,
        address: Option<u64>,
        width: usize,
        out: &mut Out,
    ) -> String {
        let memory = |out: &mut Out, label: &str| {
            for (b, a) in data.iter().zip(address.unwrap_or(0)..) {
                out.add(
                    NewFrame::new(b.start, b.end, lane, FrameKind::Data, hex2(u64::from(b.value)))
                        .value(f64::from(b.value))
                        .detail(format!(
                            "{}: {} = {} = '{}'",
                            hex(a, width),
                            hex2(u64::from(b.value)),
                            b.value,
                            char_of(b.value)
                        )),
                );
                out.byte(label, lane, b.value, b.end);
            }
        };
        let fields = |out: &mut Out, label: &str, what: &dyn Fn(usize, u8) -> String| {
            for (i, b) in data.iter().enumerate() {
                out.add(
                    NewFrame::new(b.start, b.end, lane, FrameKind::Field, hex2(u64::from(b.value)))
                        .value(f64::from(b.value))
                        .detail(what(i, b.value)),
                );
                out.byte(label, lane, b.value, b.end);
            }
        };
        let list = data.iter().map(|b| hex2(u64::from(b.value))).collect::<Vec<_>>().join(" ");
        let place = address.map_or(String::new(), |a| hex(a, width));
        match c.data {
            Data::Read => {
                memory(out, "Data read");
                self.read += data.len() as u64;
                format!(": {} from {place}", bytes_text(data.len()))
            }
            Data::Program => {
                memory(out, "Data written");
                self.programmed += data.len() as u64;
                format!(": {} to {place}", bytes_text(data.len()))
            }
            Data::Status => {
                fields(out, "Status", &|_, v| {
                    format!("Status register 1 = {}: {}.", hex(u64::from(v), 2), status_text(v))
                });
                match data.last() {
                    Some(b) => {
                        self.wel = Some(b.value & 2 != 0);
                        format!(": {} ({})", hex(u64::from(b.value), 2), status_text(b.value))
                    }
                    None => String::new(),
                }
            }
            Data::Jedec => {
                fields(out, "ID", &|i, v| match i {
                    0 => format!(
                        "Manufacturer {}: {}",
                        hex(u64::from(v), 2),
                        manufacturer(v).unwrap_or("not one this decoder knows")
                    ),
                    1 => format!("Memory type {}", hex(u64::from(v), 2)),
                    2 => format!(
                        "Capacity code {}{}",
                        hex(u64::from(v), 2),
                        capacity(v).map_or(String::new(), |c| format!(": usually {c}"))
                    ),
                    _ => format!("ID byte {}", hex(u64::from(v), 2)),
                });
                let who = data.first().and_then(|b| manufacturer(b.value));
                let size = data.get(2).and_then(|b| capacity(b.value));
                let known: Vec<String> = who.map(String::from).into_iter().chain(size).collect();
                match (data.is_empty(), known.is_empty()) {
                    (true, _) => String::new(),
                    (false, true) => format!(": {list}"),
                    (false, false) => format!(": {list} ({})", known.join(", ")),
                }
            }
            Data::MakerDevice => {
                fields(out, "ID", &|i, v| match i % 2 {
                    0 => format!(
                        "Manufacturer {}: {}",
                        hex(u64::from(v), 2),
                        manufacturer(v).unwrap_or("not one this decoder knows")
                    ),
                    _ => format!("Device ID {}", hex(u64::from(v), 2)),
                });
                if data.is_empty() { String::new() } else { format!(": {list}") }
            }
            Data::Bytes(_, what) => {
                fields(out, what, &|_, v| format!("{what} = {}", hex(u64::from(v), 2)));
                if data.is_empty() {
                    String::new()
                } else if data.len() <= 8 {
                    format!(": {list}")
                } else {
                    format!(": {}", bytes_text(data.len()))
                }
            }
            Data::None | Data::Lines(_) => String::new(),
        }
    }
}

impl Layer for SpiFlash {
    fn transaction(&mut self, p: &Packet, frames: &[Frame], out: &mut Out) {
        let Some(mosi_lane) = p.stream("MOSI").map(|s| s.lane) else { return };
        let mosi = bytes_on(frames, mosi_lane);
        let Some(&first) = mosi.first() else { return };
        let miso_lane = p.stream("MISO").map(|s| s.lane);
        let miso = miso_lane.map(|l| bytes_on(frames, l));
        let op = first.value;
        self.commands += 1;
        out.open_packet(p.start, "");
        let Some(c) = command(op) else {
            self.unknown += 1;
            out.add(
                NewFrame::new(first.start, first.end, mosi_lane, FrameKind::Command, format!("{} ?", hex2(u64::from(op))))
                    .value(f64::from(op))
                    .problem(problem(
                        ProblemCode::Protocol,
                        format!(
                            "{} is not a flash command this decoder knows. If most commands are unknown, the SPI mode or bit order is wrong, or this is not a flash.",
                            hex(u64::from(op), 2)
                        ),
                    )),
            );
            out.set_title(format!("Unknown command {}", hex(u64::from(op), 2)));
            out.close_packet(p.end);
            return;
        };
        let n_addr = match c.addr {
            Addr::None => 0,
            Addr::Three => 3,
            Addr::Four => 4,
            Addr::Mode if self.four => 4,
            Addr::Mode => 3,
        };
        let mut head = NewFrame::new(first.start, first.end, mosi_lane, FrameKind::Command, c.name)
            .value(f64::from(op))
            .detail(format!("{}: {}. {}", hex2(u64::from(op)), c.name, c.help));
        let cut = mosi.len() < 1 + n_addr;
        if cut {
            head = head.problem(problem(
                ProblemCode::Incomplete,
                format!(
                    "{} needs an address of {n_addr} bytes; the frame ended after {} of them, so the flash ignores it.",
                    c.name,
                    mosi.len() - 1
                ),
            ));
        } else if c.write {
            let allowed = self.wel != Some(false) || (self.volatile && op == 0x01);
            if !allowed {
                head = head.problem(problem(
                    ProblemCode::Protocol,
                    "No write enable (06) came before this, so the flash ignores it. Every program, erase and status write needs its own.",
                ));
            }
        }
        out.add(head);
        if cut {
            self.cut += 1;
            out.set_title(format!("{} (cut short)", c.name));
            out.close_packet(p.end);
            return;
        }
        // what the command does to what the decoder remembers
        match op {
            0x06 => self.wel = Some(true),
            0x04 | 0x99 => self.wel = Some(false),
            0x50 => self.volatile = true,
            0xB7 => self.four = true,
            0xE9 => self.four = false,
            _ if c.write => {
                self.wel = Some(false);
                self.volatile = false;
            }
            _ => {}
        }
        let width = 2 * n_addr.max(3);
        let address = (n_addr > 0).then(|| {
            let a = mosi[1..=n_addr].iter().fold(0u64, |a, b| a << 8 | u64::from(b.value));
            let text = hex(a, width);
            out.add(
                NewFrame::new(mosi[1].start, mosi[n_addr].end, mosi_lane, FrameKind::Address, text.clone())
                    .value(a as f64)
                    .detail(format!("Address {text}")),
            );
            a
        });
        let from = 1 + n_addr + c.dummy;
        let dummies = &mosi[(1 + n_addr).min(mosi.len())..from.min(mosi.len())];
        if let (Some(a), Some(b)) = (dummies.first(), dummies.last()) {
            out.add(NewFrame::new(a.start, b.end, mosi_lane, FrameKind::Info, "dummy").detail(format!(
                "{}: time for the flash to get the answer ready.",
                format::cap(&format!("{} dummy byte{}", dummies.len(), format::s(dummies.len() as u64)))
            )));
        }
        let rest = &mosi[from.min(mosi.len())..];
        let mut said = String::new();
        match c.data {
            Data::None => {
                if c.write && (c.addr != Addr::None || matches!(op, 0xC7 | 0x60)) {
                    self.erases += 1;
                }
                if let Some(a) = address {
                    said = format!(" at {}", hex(a, width));
                }
            }
            Data::Lines(n) => {
                self.on_lines += 1;
                if let (Some(a), Some(b)) = (rest.first(), rest.last()) {
                    out.add(
                        NewFrame::new(a.start, b.end, mosi_lane, FrameKind::Info, format!("{n} lines")).detail(
                            format!(
                                "What follows is sent on {} lines at once. An SPI decoder reads one line each way, so it is not decoded.",
                                if n == 2 { "two" } else { "four" }
                            ),
                        ),
                    );
                }
                if let Some(a) = address {
                    said = format!(" at {}", hex(a, width));
                }
            }
            Data::Program | Data::Bytes(false, _) => {
                said = self.payload(c, rest, mosi_lane, address, width, out);
            }
            Data::Read | Data::Status | Data::Jedec | Data::MakerDevice | Data::Bytes(true, _) => {
                match (&miso, miso_lane) {
                    (Some(m), Some(lane)) => {
                        let data = &m[from.min(m.len())..];
                        said = self.payload(c, data, lane, address, width, out);
                    }
                    _ => {
                        if let (Some(a), Some(b)) = (rest.first(), rest.last()) {
                            out.add(
                            NewFrame::new(a.start, b.end, mosi_lane, FrameKind::Info, bytes_text(rest.len()))
                                .problem(problem(
                                    ProblemCode::Incomplete,
                                    "The answer is on MISO, and the SPI decoder has no channel for MISO. Give it one to read the answer.",
                                )),
                        );
                        }
                        if let Some(a) = address {
                            said = format!(" from {}", hex(a, width));
                        }
                    }
                }
            }
        }
        out.set_title(format!("{}{said}", c.name));
        out.close_packet(p.end);
    }

    fn at_end(&mut self, _: Sample, out: &mut Out) {
        if self.commands == 0 {
            out.note("The SPI decoder has no frame with a byte on MOSI, so there is no command to read.");
            return;
        }
        let mut parts = Vec::new();
        for (n, what) in [(self.read, "read"), (self.programmed, "programmed")] {
            if n > 0 {
                parts.push(format!("{} byte{} {what}", format::int(n as f64), format::s(n)));
            }
        }
        if self.erases > 0 {
            parts.push(format!("{} erase{}", self.erases, format::s(self.erases)));
        }
        let commands = format!("{} command{}", format::int(self.commands as f64), format::s(self.commands));
        out.note(if parts.is_empty() {
            format!("{commands}.")
        } else {
            format!("{commands}: {}.", parts.join(", "))
        });
        if (self.unknown + self.cut) * 2 > self.commands {
            out.note(
                "Most commands are unknown or cut short. The SPI mode or bit order may be wrong, or the chip is not a NOR flash.",
            );
        }
        if self.on_lines > 0 {
            out.note(format!(
                "{} command{} sent data on two or four lines at once. An SPI decoder reads one line each way, so that data is not decoded.",
                self.on_lines,
                format::s(self.on_lines)
            ));
        }
        if !self.has_cs {
            out.note(
                "The SPI decoder has no chip select, so a command is whatever lies between two pauses of the clock. A pause inside a command splits it in two.",
            );
        }
    }
}

pub struct SpiFlashProtocol {
    settings: Vec<SettingSpec>,
    info: ProtocolInfo,
}

impl Default for SpiFlashProtocol {
    fn default() -> Self {
        SpiFlashProtocol {
            settings: vec![
                SettingSpec::choice("addressBytes", "Address bytes", "3", &[("3", "3 (up to 128 Mbit)"), ("4", "4 (larger flashes)")])
                    .help("Flashes up to 128 Mbit use three address bytes. Larger ones use four after the command B7, which the decoder follows; choose 4 when the capture starts after it."),
            ],
            info: ProtocolInfo {
                what: "The commands of a serial NOR flash (25-series: W25Q, MX25, GD25 and the like), spoken inside SPI frames: read, program, erase, status and identification.".into(),
                confirm: "Every chip-select frame starts with a command byte on MOSI. Look for 9F (read ID) answered with three bytes, 06 (write enable) on its own, and 03 or 0B followed by a three-byte address.".into(),
                decoder_tips: "Add an SPI decoder with chip select, MOSI and MISO first (mode 0 or 3, 8 bits, MSB first), then add this decoder on it. It follows the SPI decoder when its settings change.".into(),
                lookalikes: "SPI EEPROMs (25xx) share 03, 02, 05 and 06 but use one or two address bytes. SD cards in SPI mode start every command with 4x and end with a CRC.".into(),
                symptoms: symptoms(&[
                    ("Most commands are unknown or cut short", "The SPI mode or bit order is wrong, or the chip is not a NOR flash", "Fix the SPI decoder first: 9F should be answered with a known manufacturer."),
                    ("A program or erase without write enable", "The firmware forgot 06, or it came before the capture started", "Every program, erase and status write needs its own write enable."),
                    ("The data read is all FF", "The area is erased, or MISO is not connected", "Check the address and the wiring."),
                    ("The status keeps reading busy", "An erase or program is running; a chip erase takes many seconds", "Wait, or look for the command that started it."),
                    ("Addresses look shifted by a byte", "The flash is in 4-byte address mode", "Set the address bytes to 4."),
                    ("Data marked as on two or four lines", "A dual or quad command", "Its data cannot be read by an SPI decoder; capture a part of the dialogue that uses single-line commands."),
                ]),
            },
        }
    }
}

impl Protocol for SpiFlashProtocol {
    fn id(&self) -> &str {
        "spi-flash"
    }
    fn name(&self) -> &str {
        "SPI flash"
    }
    fn group(&self) -> &str {
        "SPI"
    }
    fn info(&self) -> &ProtocolInfo {
        &self.info
    }
    fn roles(&self) -> &[RoleSpec] {
        &[]
    }
    fn settings(&self) -> &[SettingSpec] {
        &self.settings
    }
    fn describe(&self, s: &Settings) -> String {
        format!("{}-byte addresses", s.text("addressBytes"))
    }
    fn has_decoder(&self) -> bool {
        true
    }
    fn stacks_on(&self) -> &[&str] {
        &["spi"]
    }
    fn stacked(
        &self,
        setup: &StackSetup,
        snapshot: Option<serde_json::Value>,
    ) -> Result<Box<dyn StackedDecoder>, String> {
        decoder(layer(setup)?, snapshot)
    }
    fn recognise(&self, setup: &StackSetup, below: &DecodeResult) -> Option<Recognised> {
        let l = match layer(setup) {
            Ok(l) => read_all(l, below),
            Err(why) => return Some(Recognised::not(why)),
        };
        let good = l.commands - l.unknown - l.cut;
        let transfers = format!("{} transfer{}", format::int(l.commands as f64), format::s(l.commands));
        Some(match l.commands {
            0 => Recognised::not("The SPI decoder has no byte on MOSI, so there is no command to look at."),
            1 => Recognised::not(
                "There is only one transfer, which is too little to tell a flash from another SPI chip.",
            ),
            // a few unknown ones are commands this decoder does not have; more is another chip
            n if good * 5 >= n * 4 => Recognised::found(if good == n {
                format!(
                    "All {transfers} start with a flash command (25-series) and have the bytes that command needs."
                )
            } else {
                format!(
                    "{} of {transfers} start with a flash command (25-series) and have the bytes that command needs.",
                    format::int(good as f64)
                )
            }),
            _ => Recognised::not(format!(
                "Only {} of {transfers} start with a flash command and have the bytes that command needs. If the chip is a flash, the SPI mode or bit order is wrong.",
                format::int(good as f64)
            )),
        })
    }
}

/// The layer for a setup, or what the SPI decoder needs first.
fn layer(setup: &StackSetup) -> Result<SpiFlash, String> {
    let below = &setup.below;
    if !below.roles.iter().any(|r| r == "mosi") {
        return Err("Flash commands are sent on MOSI. Give the SPI decoder a channel for MOSI.".into());
    }
    let word = below.settings.num("wordSize");
    if word != 8.0 {
        return Err(format!(
            "Flash commands are bytes. Set the SPI decoder to 8 bits per word; it has {word}."
        ));
    }
    Ok(SpiFlash {
        four: setup.settings.text("addressBytes") == "4",
        has_cs: below.roles.iter().any(|r| r == "cs"),
        ..SpiFlash::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opcodes_are_unique_and_explained() {
        let mut seen = std::collections::BTreeSet::new();
        for c in COMMANDS {
            assert!(seen.insert(c.op), "{:02X} twice", c.op);
            assert!(c.help.ends_with('.'), "{}", c.name);
        }
    }

    #[test]
    fn identification_and_status_in_words() {
        assert_eq!(manufacturer(0xEF), Some("Winbond"));
        assert_eq!(manufacturer(0x00), None);
        assert_eq!(capacity(0x18).as_deref(), Some("128 Mbit"));
        assert_eq!(capacity(0x11).as_deref(), Some("1 Mbit"));
        assert_eq!(capacity(0x10).as_deref(), Some("512 kbit"));
        assert_eq!(capacity(0x20), None);
        assert_eq!(status_text(0x02), "ready, write enabled");
        assert_eq!(status_text(0x9D), "busy, block protection 111, status register protected");
    }
}
