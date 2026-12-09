//! I2C EEPROM (24-series): what is written to and read from the memory, read from an I2C decoder
//! (a stacked decoder, `docs/architecture.md`).
//!
//! A write to the EEPROM starts with the memory address (one or two bytes; small chips keep the
//! highest address bits in the device address) and goes on with the data. A read returns bytes
//! from the address the EEPROM has got to, which a write of only an address sets first. While it
//! stores a write the EEPROM does not answer; the master asks until it does.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use logica_core::Sample;

use crate::bytes::low_byte;
use crate::format::{self, char_of, hex, hex2};
use crate::num;
use crate::protocol::{Protocol, ProtocolInfo, symptoms};
use crate::stack::{Layer, Recognised, StackSetup, StackedDecoder, decoder, read_all};
use crate::stream::{NewFrame, Out};
use crate::types::*;

/// The kinds of chip: (setting value, label, address bytes, address bits in the device address).
const MEMORIES: &[(&str, &str, u32, u32)] = &[
    ("24c02", "Up to 2 kbit (24C01, 24C02): one address byte", 1, 0),
    ("24c04", "4 kbit (24C04): one address byte and 1 bit of the device address", 1, 1),
    ("24c08", "8 kbit (24C08): one address byte and 2 bits of the device address", 1, 2),
    ("24c16", "16 kbit (24C16): one address byte and 3 bits of the device address", 1, 3),
    ("24c32", "32 to 512 kbit (24C32 to 24C512): two address bytes", 2, 0),
    ("24cm01", "1 Mbit (24CM01): two address bytes and 1 bit of the device address", 2, 1),
    ("24cm02", "2 Mbit (24CM02): two address bytes and 2 bits of the device address", 2, 2),
];

/// 24C32 and larger: the most common kind.
const DEFAULT_MEMORY: usize = 4;

/// What the layer remembers of one EEPROM.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Device {
    /// The memory address the next read starts at, once a write has set it.
    pointer: Option<u64>,
    /// The end of a write the EEPROM may still be storing.
    writing: Option<Sample>,
    /// Times it did not answer since that write.
    asked: u64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct I2cEeprom {
    rate: f64,
    address_bytes: u32,
    block_bits: u32,
    /// The device address to take, or any of 0x50 to 0x57.
    only: Option<u8>,
    page: u64,
    devices: BTreeMap<u8, Device>,
    writes: u64,
    written: u64,
    reads: u64,
    read: u64,
    /// Reads whose address was set before the capture began.
    unplaced: u64,
    /// The longest the EEPROM was busy after a write, in samples, and how often it did not answer.
    busy: Sample,
    refused: u64,
}

/// One transfer of a transaction: an address byte and what followed it.
struct Transfer<'a> {
    head: &'a Frame,
    device: u8,
    read: bool,
    acked: bool,
    /// Data bytes with whether each was acknowledged.
    data: Vec<(&'a Frame, bool)>,
}

fn transfers(frames: &[Frame]) -> Vec<Transfer<'_>> {
    let mut all: Vec<Transfer<'_>> = Vec::new();
    // whether the next acknowledge bit belongs to the address
    let mut after_address = false;
    for f in frames {
        match f.kind {
            FrameKind::Address => {
                let wire = low_byte(num::to_u64(f.value.unwrap_or(0.0)));
                all.push(Transfer {
                    head: f,
                    device: wire >> 1,
                    read: wire & 1 == 1,
                    acked: false,
                    data: vec![],
                });
                after_address = true;
            }
            FrameKind::Data => {
                if let Some(t) = all.last_mut() {
                    t.data.push((f, false));
                }
                after_address = false;
            }
            FrameKind::Ack => {
                if let Some(t) = all.last_mut() {
                    match t.data.last_mut() {
                        Some(last) if !after_address => last.1 = true,
                        _ => t.acked = true,
                    }
                }
            }
            _ => {}
        }
    }
    all
}

fn value(f: &Frame) -> u8 {
    low_byte(num::to_u64(f.value.unwrap_or(0.0)))
}

fn bytes_text(n: usize) -> String {
    format!("{n} byte{}", format::s(n as u64))
}

impl I2cEeprom {
    /// Hex digits of a memory address.
    fn width(&self) -> usize {
        (8 * self.address_bytes + self.block_bits).div_ceil(4) as usize
    }

    fn mask(&self) -> u64 {
        (1u64 << (8 * self.address_bytes + self.block_bits)) - 1
    }

    /// The chip a device address belongs to (its address without the memory address bits), if
    /// it is one this decoder takes.
    fn chip(&self, device: u8) -> Option<u8> {
        let base = device >> self.block_bits << self.block_bits;
        match self.only {
            Some(only) => (base == only >> self.block_bits << self.block_bits).then_some(base),
            None => (0x50..=0x57).contains(&device).then_some(base),
        }
    }

    fn data_frame(&self, f: &Frame, place: Option<u64>) -> NewFrame {
        let v = value(f);
        let what = format!("{} = {v} = '{}'", hex2(u64::from(v)), char_of(v));
        NewFrame::new(f.start, f.end, f.lane, FrameKind::Data, hex2(u64::from(v))).value(f64::from(v)).detail(
            match place {
                Some(a) => format!("{}: {what}", hex(a, self.width())),
                None => format!("{what}, at an address set before the capture began"),
            },
        )
    }

    /// No answer to the address: the EEPROM is storing a write, or is not there. Returns what the
    /// packet's title says.
    fn unanswered(&mut self, t: &Transfer<'_>, chip: u8, out: &mut Out) -> String {
        let dev = self.devices.entry(chip).or_default();
        let (h, lane) = (t.head, t.head.lane);
        if let Some(since) = dev.writing {
            dev.asked += 1;
            self.refused += 1;
            let waited = h.start.saturating_sub(since) as f64 / self.rate;
            out.add(NewFrame::new(h.start, h.end, lane, FrameKind::Info, "busy").detail(format!(
                "The EEPROM does not answer while it stores what was written, {} after the write. The master asks again until it does.",
                format::time(waited)
            )));
            return "Busy".into();
        }
        let at = hex(u64::from(t.device), 2);
        out.add(
            NewFrame::new(h.start, h.end, lane, FrameKind::Info, "no answer").problem(problem(
                ProblemCode::Protocol,
                format!(
                    "No EEPROM answered at {at}. Check its address pins, its power and the address this decoder is set to."
                ),
            )),
        );
        format!("No answer at {at}")
    }

    /// The EEPROM answered: a write before it is stored now.
    fn answered(&mut self, t: &Transfer<'_>, chip: u8, out: &mut Out) {
        let dev = self.devices.entry(chip).or_default();
        let Some(since) = dev.writing.take() else { return };
        let asked = std::mem::take(&mut dev.asked);
        if asked == 0 {
            return;
        }
        let took = t.head.start.saturating_sub(since);
        self.busy = self.busy.max(took);
        out.add(NewFrame::new(t.head.start, t.head.end, t.head.lane, FrameKind::Info, "ready").detail(
            format!(
                "The EEPROM answers again {} after the write; it did not answer {asked} time{} before.",
                format::time(took as f64 / self.rate),
                format::s(asked)
            ),
        ));
    }

    /// A write: the memory address, then data. Returns the title and the address it set, if it
    /// carried no data.
    fn write(&mut self, t: &Transfer<'_>, chip: u8, end: Sample, out: &mut Out) -> (String, Option<u64>) {
        let n = self.address_bytes as usize;
        let lane = t.head.lane;
        if t.data.is_empty() {
            return ("Answered, no data".into(), None);
        }
        if t.data.len() < n {
            let (a, b) = (t.data[0].0, t.data[t.data.len() - 1].0);
            out.add(
                NewFrame::new(a.start, b.end, lane, FrameKind::Info, "address cut short").problem(problem(
                    ProblemCode::Incomplete,
                    format!(
                        "The write ended after {} of {n} address bytes, so the EEPROM's address is not known from here on. If the chip has one address byte, choose a smaller memory size.",
                        t.data.len()
                    ),
                )),
            );
            self.devices.entry(chip).or_default().pointer = None;
            return ("Address cut short".into(), None);
        }
        let block = u64::from(t.device & !chip);
        let start = t.data[..n].iter().fold(block, |a, (f, _)| a << 8 | u64::from(value(f)));
        let text = hex(start, self.width());
        let mut head =
            NewFrame::new(t.data[0].0.start, t.data[n - 1].0.end, lane, FrameKind::Address, text.clone())
                .value(start as f64)
                .detail(format!("Memory address {text}"));
        if t.data[..n].iter().any(|(_, acked)| !acked) {
            head = head.problem(problem(
                ProblemCode::Protocol,
                "The EEPROM did not acknowledge its memory address, so it takes nothing of this write.",
            ));
        }
        out.add(head);
        let data = &t.data[n..];
        let (page, mask) = (self.page, self.mask());
        let base = if page > 0 { start - start % page } else { start };
        let place =
            move |i: u64| if page > 0 { base + (start % page + i) % page } else { (start + i) & mask };
        let label = format!("Written to {}", hex(u64::from(chip), 2));
        for ((f, acked), i) in data.iter().zip(0u64..) {
            let mut d = self.data_frame(f, Some(place(i)));
            if page > 0 && start % page + i == page {
                d = d.problem(problem(
                    ProblemCode::Protocol,
                    format!(
                        "This byte is past the end of the {page}-byte page that starts at {}. The EEPROM wraps to the start of the page and writes it to {}, over what was there.",
                        hex(base, self.width()),
                        hex(place(i), self.width())
                    ),
                ));
            }
            if !acked {
                d = d.problem(problem(
                    ProblemCode::Protocol,
                    "The EEPROM did not acknowledge this byte: it is write-protected (the WP pin) or does not take more.",
                ));
            }
            out.add(d);
            out.byte(&label, lane, value(f), f.end);
        }
        let dev = self.devices.entry(chip).or_default();
        dev.pointer = Some(place(data.len() as u64));
        if data.is_empty() {
            return (format!("Set address {text}"), Some(start));
        }
        dev.writing = Some(end);
        dev.asked = 0;
        self.writes += 1;
        self.written += data.len() as u64;
        (format!("Write {} to {text}", bytes_text(data.len())), None)
    }

    /// A read: bytes from the address the EEPROM has got to.
    fn read(&mut self, t: &Transfer<'_>, chip: u8, out: &mut Out) -> String {
        let from = self.devices.entry(chip).or_default().pointer;
        let label = format!("Read from {}", hex(u64::from(chip), 2));
        for ((f, _), i) in t.data.iter().zip(0u64..) {
            out.add(self.data_frame(f, from.map(|a| (a + i) & self.mask())));
            out.byte(&label, f.lane, value(f), f.end);
        }
        let n = t.data.len();
        self.reads += 1;
        self.read += n as u64;
        let mask = self.mask();
        let width = self.width();
        let dev = self.devices.entry(chip).or_default();
        match from {
            Some(a) => {
                dev.pointer = Some((a + n as u64) & mask);
                format!("Read {} from {}", bytes_text(n), hex(a, width))
            }
            None => {
                self.unplaced += 1;
                format!("Read {} (address not known)", bytes_text(n))
            }
        }
    }
}

/// What the transfers to EEPROM addresses look like, to recognise an EEPROM by.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct Shape {
    /// The device addresses from 0x50 to 0x57 that answered.
    answered: BTreeSet<u8>,
    /// Those that were only asked.
    silent: BTreeSet<u8>,
    writes: u64,
    reads: u64,
    /// Bytes of each write that a read of the same device follows directly: the memory address.
    address_bytes: BTreeSet<usize>,
}

impl Layer for Shape {
    fn transaction(&mut self, _: &Packet, frames: &[Frame], _: &mut Out) {
        let all = transfers(frames);
        for (i, t) in all.iter().enumerate() {
            if !(0x50..=0x57).contains(&t.device) {
                continue;
            }
            if !t.acked {
                self.silent.insert(t.device);
                continue;
            }
            self.answered.insert(t.device);
            if t.read {
                self.reads += 1;
                continue;
            }
            self.writes += 1;
            if all.get(i + 1).is_some_and(|next| next.read && next.device == t.device) {
                self.address_bytes.insert(t.data.len());
            }
        }
    }
}

impl Layer for I2cEeprom {
    fn transaction(&mut self, p: &Packet, frames: &[Frame], out: &mut Out) {
        let all = transfers(frames);
        if !all.iter().any(|t| self.chip(t.device).is_some()) {
            return;
        }
        out.open_packet(p.start, "");
        let mut titles: Vec<String> = Vec::new();
        // a write of only an address belongs to the read that follows it
        let mut set: Option<usize> = None;
        for t in &all {
            let Some(chip) = self.chip(t.device) else { continue };
            if !t.acked {
                titles.push(self.unanswered(t, chip, out));
                set = None;
                continue;
            }
            self.answered(t, chip, out);
            if t.read {
                let title = self.read(t, chip, out);
                match set.take() {
                    Some(i) => titles[i] = title,
                    None => titles.push(title),
                }
            } else {
                let (title, address) = self.write(t, chip, p.end, out);
                set = address.map(|_| titles.len());
                titles.push(title);
            }
        }
        out.set_title(titles.join(", "));
        out.close_packet(p.end);
    }

    fn at_end(&mut self, _: Sample, out: &mut Out) {
        if self.devices.is_empty() {
            out.note(match self.only {
                Some(a) => format!(
                    "The I2C decoder has no transfer to {}. Check the address this decoder is set to.",
                    hex(u64::from(a), 2)
                ),
                None => "The I2C decoder has no transfer to an EEPROM address (0x50 to 0x57). If the EEPROM is somewhere else, set its address.".into(),
            });
            return;
        }
        let at: Vec<String> = self.devices.keys().map(|&d| hex(u64::from(d), 2)).collect();
        let count = |n: u64, what: &str, bytes: u64| {
            format!("{n} {what}{} ({} byte{})", format::s(n), format::int(bytes as f64), format::s(bytes))
        };
        out.note(format!(
            "{} and {} at {}.",
            count(self.writes, "write", self.written),
            count(self.reads, "read", self.read),
            at.join(" and ")
        ));
        if self.refused > 0 {
            out.note(format!(
                "After a write the EEPROM was busy for up to {} and did not answer {} time{}.",
                format::time(self.busy as f64 / self.rate),
                self.refused,
                format::s(self.refused)
            ));
        }
        if self.unplaced > 0 {
            out.note(format!(
                "{} read{} came before any address was written in this capture, so where in the memory {} from is not known.",
                self.unplaced,
                format::s(self.unplaced),
                if self.unplaced == 1 { "it is" } else { "they are" }
            ));
        }
    }
}

pub struct I2cEepromProtocol {
    settings: Vec<SettingSpec>,
    info: ProtocolInfo,
}

impl Default for I2cEepromProtocol {
    fn default() -> Self {
        let memories: Vec<(&str, &str)> = MEMORIES.iter().map(|m| (m.0, m.1)).collect();
        I2cEepromProtocol {
            settings: vec![
                SettingSpec::choice("memory", "Memory size", "24c32", &memories)
                    .help("How the chip is addressed. With the wrong size the first data byte is taken for an address byte, or the other way round."),
                SettingSpec::number("address", "Device address", -1.0)
                    .range(-1.0, 127.0, None, &[])
                    .help("The EEPROM's 7-bit address, such as 80 for 0x50; -1 takes every address from 0x50 to 0x57."),
                SettingSpec::number("pageSize", "Page size (bytes)", 0.0)
                    .range(0.0, 256.0, None, &[0.0, 8.0, 16.0, 32.0, 64.0, 128.0, 256.0])
                    .help("From the datasheet. A write that runs past the end of a page wraps to its start; with the size given such writes are marked. 0 does not check."),
            ],
            info: ProtocolInfo {
                what: "A serial EEPROM of the 24 series (24C02 to 24C512, 24LC, AT24C and the like) on I2C: a small memory for settings, calibration and serial numbers, at address 0x50 to 0x57.".into(),
                confirm: "A write to 0x50 to 0x57 starts with one or two address bytes. A read is a write of only the address, a repeated start, then the read. Right after a write the EEPROM does not answer for a few milliseconds.".into(),
                decoder_tips: "Add an I2C decoder first, then this decoder on it. Choose the memory size: chips up to 16 kbit use one address byte, larger ones two.".into(),
                lookalikes: "Many I2C chips have a register pointer written first (clocks, sensors); they are at other addresses. FRAM (FM24) is read and written the same way but is never busy.".into(),
                symptoms: symptoms(&[
                    ("The first data byte looks like part of the address", "The memory size is set too large", "Choose a size with one address byte."),
                    ("Addresses below 0x100 only, and the data starts with a stray byte", "The memory size is set too small", "Choose a size with two address bytes."),
                    ("No answer right after a write", "The EEPROM is storing the write, typically for up to 5 ms", "Normal when the master asks again; a firmware that does not wait loses the next write."),
                    ("The start of a page is overwritten", "A write ran past the end of a page and wrapped", "Split the write at page boundaries; give the page size to have such writes marked."),
                    ("A data byte of a write is not acknowledged", "Write protection (the WP pin is high)", "Check the WP pin."),
                    ("A read returns all FF", "The memory is empty there, or the address was not set", "Check that a write of the address comes before the read."),
                ]),
            },
        }
    }
}

impl Protocol for I2cEepromProtocol {
    fn id(&self) -> &str {
        "i2c-eeprom"
    }
    fn name(&self) -> &str {
        "I2C EEPROM"
    }
    fn group(&self) -> &str {
        "I2C"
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
        let m = MEMORIES.iter().find(|m| m.0 == s.text("memory")).unwrap_or(&MEMORIES[4]);
        format!("{} address byte{}", m.2, format::s(u64::from(m.2)))
    }
    fn has_decoder(&self) -> bool {
        true
    }
    fn stacks_on(&self) -> &[&str] {
        &["i2c"]
    }
    fn stacked(
        &self,
        setup: &StackSetup,
        snapshot: Option<serde_json::Value>,
    ) -> Result<Box<dyn StackedDecoder>, String> {
        let s = &setup.settings;
        let m = MEMORIES.iter().find(|m| m.0 == s.text("memory")).unwrap_or(&MEMORIES[DEFAULT_MEMORY]);
        let address = s.num("address");
        decoder(
            I2cEeprom {
                rate: setup.sample_rate_hz,
                address_bytes: m.2,
                block_bits: m.3,
                only: (address >= 0.0).then(|| low_byte(num::to_u64(address)) & 0x7f),
                page: num::to_u64(s.num("pageSize")),
                ..I2cEeprom::default()
            },
            snapshot,
        )
    }
    fn recognise(&self, _: &StackSetup, below: &DecodeResult) -> Option<Recognised> {
        let shape = read_all(Shape::default(), below);
        let list =
            |set: &BTreeSet<u8>| set.iter().map(|&d| hex(u64::from(d), 2)).collect::<Vec<_>>().join(" and ");
        if shape.answered.is_empty() {
            return Some(Recognised::not(if shape.silent.is_empty() {
                "No transfer is to an address from 0x50 to 0x57, where 24-series EEPROMs answer.".to_string()
            } else {
                format!(
                    "Nothing answered at {}, so there is no EEPROM transfer to read.",
                    list(&shape.silent)
                )
            }));
        }
        let count = |n: u64, what: &str| format!("{} {what}{}", format::int(n as f64), format::s(n));
        let mut because = format!(
            "{} answered {} and {}; 0x50 to 0x57 is where 24-series EEPROMs answer.",
            list(&shape.answered),
            count(shape.writes, "write"),
            count(shape.reads, "read"),
        );
        let mut settings = Settings::new();
        // a write that only sets the address shows how long the address is
        let bytes: Vec<usize> = shape.address_bytes.iter().copied().collect();
        match bytes[..] {
            [1] => {
                settings.insert("memory".into(), MEMORIES[0].0.into());
                because += " The address before each read is one byte, so the memory size is set to a small chip; for a 24C04 to 24C16 choose that size.";
            }
            [2] => {
                settings.insert("memory".into(), MEMORIES[DEFAULT_MEMORY].0.into());
                because += " The address before each read is two bytes, as for a 24C32 and larger.";
            }
            _ => {
                because += " No read comes right after its address, so the memory size is a guess: check it."
            }
        }
        Some(Recognised { found: true, because, settings })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_chip_is_its_device_address_without_the_memory_address_bits() {
        let of = |block_bits, only| I2cEeprom { address_bytes: 1, block_bits, only, ..I2cEeprom::default() };
        // a 24C16 answers at all of 0x50 to 0x57: one chip
        let e = of(3, None);
        assert_eq!((e.chip(0x50), e.chip(0x57), e.chip(0x48)), (Some(0x50), Some(0x50), None));
        assert_eq!((e.width(), e.mask()), (3, 0x7ff));
        // two 24C04 at 0x50 and 0x52, and only the second one wanted
        let e = of(1, Some(0x52));
        assert_eq!((e.chip(0x52), e.chip(0x53), e.chip(0x50)), (Some(0x52), Some(0x52), None));
        // an EEPROM somewhere else is taken when its address is given
        assert_eq!(of(0, Some(0x20)).chip(0x20), Some(0x20));
        assert_eq!(of(0, None).chip(0x20), None);
    }
}
