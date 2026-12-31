//! What the firmware reads of a capture design's report, and the frames it sends the design
//! itself: the light's state and "all outputs off". The report and the frames are defined in
//! `devices/fnirsi-dla/protocol` (`design.rs`, `settings.rs`), which needs a heap; this is the
//! little of it that the firmware needs, and the tests hold the two against each other.

use logica_dla_bootloader::flash::crc32_step;

use crate::identity::MODEL_DLA32;

/// The most words of a report with its status: one frame.
pub const MOST_WORDS: usize = 64;
/// The free bits of an outputs frame and of a light frame.
pub const OUTPUTS_FRAME: u32 = 5;
pub const LIGHT_FRAME: u32 = 6;
/// The settings version whose frames this firmware writes.
const SETTINGS_VERSION: u32 = 1;
/// "DR" and layout 1, the first word of a report; "DS", that of its status.
const REPORT_HEAD: u32 = 0x4452_0100;
const STATUS_HEAD: u32 = 0x4453_0000;
const TAG_WIDTHS: u32 = 4;
const TAG_MEMORY: u32 = 7;
const TAG_SETTINGS: u32 = 12;
const TAG_INTERFACE: u32 = 14;
const TAG_MODEL: u32 = 16;
/// The design interface this firmware is made for (`design::INTERFACE` of the protocol crate).
/// A report that does not say is of the first one.
pub const INTERFACE: u32 = 1;
/// The newest interface whose start frame this firmware knows (`design::INTERFACE_CHANGES`). The
/// release design has it. The host works with such a design by itself; what the firmware sends to
/// it is the same as for interface 1.
pub const NEWEST_INTERFACE: u32 = 2;
const STATUS_WORDS: u32 = 6;
const MEMORY_PRESENT: u32 = 0x01;
const MEMORY_CALIBRATED: u32 = 0x02;
const WIDTH_NEEDS_MEMORY: u32 = 0x01 << 8;

/// The light's state, as the MCU sets it (`settings::Light`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Light {
    Ready = 1,
    Usb2 = 2,
    Fault = 3,
}

/// The payload of a light frame.
pub fn light_frame(light: Light) -> [u32; 1] {
    [SETTINGS_VERSION | (light as u32) << 8]
}

/// Whether an outputs frame with this first word leaves every output off, and its nonce.
#[allow(clippy::cast_possible_truncation)] // the upper half
pub fn outputs_off(word: u32) -> Option<u16> {
    (word >> 8 & 0x0F == 0).then_some((word >> 16) as u16)
}

/// The payload of an outputs frame that switches every output off.
pub const OUTPUTS_OFF: [u32; 9] = [SETTINGS_VERSION, 0, 0, 0, 0, 0, 0, 0, 0];

/// What a report says, as far as the firmware needs it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Design {
    /// It reports tag 12 with our settings version: only then is it sent a frame.
    pub takes_settings: bool,
    /// The memory did not calibrate, or no width is left that it can offer.
    pub fault: bool,
    /// The outputs its status says are on; `None` when it sent no status that reads.
    pub outputs_on: Option<u8>,
    /// The nonce of the outputs frame in force, from the same status; 0 without one.
    pub outputs_nonce: u16,
    /// Its interface number is [`INTERFACE`].
    pub fits: bool,
    /// The model byte it is made for; that of a DLA-32 Plus when it does not say, as every design
    /// from before the field is.
    pub model: u32,
    /// Its start frame has the threshold where this firmware puts it: interfaces 1 and 2.
    pub start_known: bool,
}

fn crc(words: &[u32]) -> u32 {
    !words.iter().fold(!0, |crc, word| crc32_step(crc, &word.to_le_bytes()))
}

/// Reads a report and the status behind it. `None` for anything that is no whole, undamaged
/// report of the layout this firmware knows.
pub fn read(words: &[u32; MOST_WORDS]) -> Option<Design> {
    let count = usize::try_from(words[1]).ok().filter(|&count| count <= MOST_WORDS - 3)?;
    let end = 2 + count;
    if words[0] != REPORT_HEAD || words[end] != crc(&words[..end]) {
        return None;
    }
    let (mut settings, mut memory, mut widths) = (None, 0, &words[..0]);
    let (mut interface, mut model) = (INTERFACE, u32::from(MODEL_DLA32));
    let mut at = 2;
    while at < end {
        let (tag, length) = (words[at] >> 16, (words[at] & 0xFFFF) as usize);
        let body = words[..end].get(at + 1..at + 1 + length)?;
        match (tag, body) {
            (TAG_WIDTHS, _) => widths = body,
            (TAG_MEMORY, [flags, ..]) => memory = *flags,
            (TAG_SETTINGS, &[version, status_words, _, ..]) => settings = Some((version, status_words)),
            (TAG_INTERFACE, [number, ..]) => interface = *number,
            (TAG_MODEL, [byte, ..]) => model = *byte,
            _ => {}
        }
        at += 1 + length;
    }
    let present = memory & MEMORY_PRESENT != 0;
    let usable = present && memory & MEMORY_CALIBRATED != 0;
    let offers = widths.iter().any(|width| usable || width & WIDTH_NEEDS_MEMORY == 0);
    let status_words = settings.filter(|&(version, _)| version == SETTINGS_VERSION).map(|(_, n)| n);
    let outputs = status_words.and_then(|n| outputs(&words[end + 1..], n));
    Some(Design {
        takes_settings: status_words.is_some(),
        fault: (present && !usable) || !offers,
        outputs_on: outputs.map(|(on, _)| on),
        outputs_nonce: outputs.map_or(0, |(_, nonce)| nonce),
        fits: interface == INTERFACE,
        model,
        start_known: (INTERFACE..=NEWEST_INTERFACE).contains(&interface),
    })
}

/// The outputs that are on and the nonce of the frame that said so.
#[allow(clippy::cast_possible_truncation)] // four bits, and the lower half
fn outputs(after: &[u32], status_words: u32) -> Option<(u8, u16)> {
    if status_words < STATUS_WORDS {
        return None;
    }
    let status = after.get(..usize::try_from(status_words).ok()?)?;
    let (check, rest) = status.split_last()?;
    let whole = status[0] == STATUS_HEAD && rest.iter().fold(0, |xor, word| xor ^ word) == *check;
    whole.then(|| (((status[2] >> 16) & 0x0F) as u8, status[2] as u16))
}
