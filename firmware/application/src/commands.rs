//! The commands the firmware answers.
//!
//! A command starts with `0x0A` and a command byte, as for the bootloader and FNIRSI's
//! application. The reply is 64 bytes: `0x0A`, the command byte, 1 (done), and the result from
//! byte 3. A command of ours with an argument it does not know is refused: 0 in place of the 1.
//! Anything else gets no reply at all.
//!
//! | Command | Arguments | Result |
//! |---|---|---|
//! | `0x81` version | | byte 3: `0x62` when the bootloader was asked for at the next restart, else `0x61`; bytes 4 and 5: the firmware's version, major and minor; byte 6: 1; byte 9: 3, this firmware |
//! | `0x89` boot selection | byte 2: 1 asks for the bootloader at the next restart, 0 takes that back | |
//! | `0x90` restart | | no reply |
//! | `0xD0` describe | | byte 4: protocol version; 5 to 7: the firmware's version; 8: the model byte; 9: the USB link (2 or 3); 10: what it can do, bit 0: switch the FPGA's supply, bit 1: set single lines, bit 2: the flash's bus, bit 3: load an FPGA image, bit 4: read the USB 3 block, bit 5: try the USB 3 link, bit 6: receive frames from the FPGA, bit 7: relay them; 11: 1 while the FPGA's supply is on; 12: more it can do, bit 0: send frames to the FPGA, bit 1: relay until stopped, bit 2: ask the design for its report, bit 3: the relay's short path and its arming time, bit 4: set the light and switch outputs off when the host goes, bit 5: bytes 13 and 14 mean something; 13: what is known of the design, 0 no supply, 1 starting, 2 a report of interface 1, 3 silent, 4 another interface, 5 not a report, 6 no supply because the model is not known, 7 no supply because the design is made for another model; 14: why it is on USB 2, 0 it is not, 1 nothing answered on USB 3, 2 the link did not hold, 3 told to; 15: 1 when the last relay ended because a frame from the FPGA came damaged, until the next stream starts |
//! | `0xD1` restart into the bootloader | | no reply |
//! | `0xD2` FPGA supply | byte 2: 0 off, 1 on, 2 off and on again | byte 3: 1 while the supply is on |
//! | `0xD3` read the ports | | byte 4: the levels at port A's pins; 8: at port B's; 12: which pins of port A the MCU drives; 16: of port B |
//! | `0xD5` talk to the flash U38 | byte 2: 0 read its ID, 1 deep power-down, 2 release | byte 4 to 6: the ID it gives afterwards. Refused with byte 3: 1 malformed, 4 while the FPGA has its supply |
//! | `0xD6` listen while the FPGA starts | | the supply goes off and on; byte 4: 1 if the flash was selected; 5, 6: bits recorded after the first and second select; 7: pauses; 8: selects; 12: clock edges; 16: timer ticks to the first select; 20: ticks from there to the last release; 24: 16 bytes to the flash after the first select; 40: 16 bytes from it; 56: 8 bytes to the flash after the second select |
//! | `0xD7` load an FPGA image over USB | byte 2: flags ([`crate::load`]); 4: the image's length. The image follows on the same endpoint | when it is over; byte 4: how it ended; 8: bytes received; 12: bytes the FPGA took; 16: the least the ring was ahead; 20: timer ticks; 24: the SPI block's counter, flags and state; 28: how often the FPGA selected; 29 to 63: what was seen at the first release and the second select ([`crate::load::Outcome`]). Refused at once with byte 3: 1 for a length of 0 or above 16 MiB |
//! | `0xD4` set a line to the FPGA | byte 2: port, 0 A or 1 B; 3: pin; 4: 0 input, 1 pulled down, 2 pulled up, 3 driven low, 4 driven high | refused with byte 3: 1 malformed, 2 not a line to the FPGA or not one to drive, 3 the supply is off |
//! | `0xD8` read the USB 3 block | | from byte 4, four bytes each: link configuration, link control, link interrupt enables, link interrupt flags, link status, USB control, USB status, the endpoint enables |
//! | `0xD9` try the USB 3 link | byte 2: how long, in tenths of a second (1 to 50); 3: what to do ([`crate::usb3::MODE_LINK`] and the others; 0 if not sent); for a survey 4: how many starts, 5: the time off between them in tenths, 6, 7: the link configuration | the reply goes out before the device leaves the link. Refused with byte 3: 1 malformed, 6 for leaving USB 3 while on USB 2, or anything else while on USB 3 |
//! | `0xDA` what the last try saw | | byte 4: how it ended; 5: events seen; 6: how the firmware came back; 7: which events are kept; 8: link status; 12: link configuration; from 16: 16 events, a kind and two bytes of time each ([`crate::usb3::Trial`]). Refused with byte 3: 5 while nothing was tried |
//! | `0xDB` send on the stream endpoint ([`STREAM_TEST`]) | byte 2: packets in a burst (1 to 16); 3: 0 a test pattern, 1 relay the FPGA's frames; 4 to 7: bursts (0 for a relay without a count); 8, if sent: the relay's arming time in tenths of a microsecond | the reply comes at once. Refused with byte 3: 1 malformed, 6 on USB 2, 7 for a relay while the HSPI block is off or receives into one buffer only, 10 for a relay of a design made for another model |
//! | `0xDC` the link to the FPGA | byte 2: 0 read the HSPI block's registers; 1 switch the block on to receive, with `R8_HSPI_CFG` in byte 3 and `R8_HSPI_AUX` in byte 4; 2 switch it off; 3 take frames: byte 3 how many, 4 and 5 the payload words to check in each, 6 the milliseconds to wait for each; 4 read a receive buffer: byte 3 which, 4 and 5 from where; 5 write a register: byte 3 its offset, 4 to 7 the value; 6 take frames back to back: byte 3 how many credits to give at once, 4 the milliseconds without a frame after which to stop; 7 send a frame to the FPGA: byte 3 the payload words (1 to 14), 4 to 7 the free bits of its header, the words from byte 8; 8 put words into the send buffer: byte 3 how many (1 to 14), 4 and 5 the word they go to (the buffer has 256), the words from byte 8; 9 send what was put: 4 to 7 the free bits, 8 and 9 the words (1 to 256); 10 ask the design: byte 3 the milliseconds to wait for its answer (1 to 100). A frame that does not go within 10 ms switches the block off and on again | 0, 1, 2 and 5: the registers ([`crate::hspi::Registers`]); 3: the count of the frames ([`crate::hspi::Tally`]); 4: 56 bytes of the buffer from byte 8; 6: the count of the frames ([`crate::hspi::Burst`]); 7 and 9: what the block did ([`crate::hspi::Sent`]); 10: byte 4 0 answered, 1 no answer in time, 2 the describe frame did not go; 5 the buffer the answer went to; 6 and 7 the block's flags and status; 56 bytes of the answer from byte 8 ([`ask_design`]). Refused with byte 3: 1 malformed, 3 while the FPGA has no supply, 7 while the block is off |
//! | `0xDD` the record of a failure on USB 3 ([`crate::failure`]) | byte 2: 0 read: 4 and 5 from where; 1 forget it; 2 switch behaviours on, byte 3: exactly these ([`crate::failure::BEHAVIOURS`]; 0 is as after a start) | byte 3: 1 while one is held; 4 and 5: from where; 6: the behaviours that are on; 56 bytes of the record from byte 8, zeros without one. Refused with byte 3: 1 malformed. On USB 3 endpoint 0 gives the whole record too, also while a relay runs and while the command endpoints are dead: vendor request `0x4C` to the host for the device, value 0; value 1 gives the head of one of that moment |
//!
//! While a relay runs, a command that shows that a new program has begun or that this one is
//! leaving ends it ([`ENDS_A_RELAY`], and `0xD9` asking to leave USB 3), the design's stop and
//! its outputs are passed on, and every other command is refused with 8 in byte 3
//! ([`during_relay`]). A bench build (feature `bench-hang`) has `0xDF` as well, with which it hangs.
//!
//! `0x81`, `0x89` and `0x90` are the three commands FNIRSI's application and both bootloaders
//! take, so a host that knows only those can find out what answers and send it into the
//! bootloader. Unlike FNIRSI's application this firmware does not store the boot selection in
//! the flash: it remembers it until the restart and then leaves the bootloader's stay mark in
//! the byte that survives a reset. A power cut in between forgets it.
//!
//! `0x10`, the request for the model name that FNIRSI's software sends, is not answered on
//! purpose: a host that got `DL32` back would take this for a working analyser and start a
//! capture. The model is in the describe reply.
//!
//! On an analyser whose model byte is neither the DLA-32 Plus's nor the DLA-16 Plus's the FPGA
//! gets no supply and no line of the board is driven. `0xD2` other than off, `0xD4`, `0xD5`, `0xD6`
//! and `0xD7` are then refused with 9 in byte 3 ([`REFUSED_MODEL`]); the rest is answered, the way
//! into the bootloader too.
//!
//! The FPGA's supply is switched on when the firmware starts, as FNIRSI's firmware does, so the
//! FPGA loads the image in its flash and its JTAG port answers. `0xD2` with 2 makes it load
//! that image anew, for example after the bootloader has written another one ([`crate::fpga`]).

use logica_dla_bootloader::boot::STAY_MARK;

use crate::Hardware;
use crate::bus::{self, Heard};
use crate::design::OUTPUTS_FRAME;
use crate::fpga::Fpga;
use crate::hspi::{self, Ask, Config, Register};
use crate::identity::{VERSION as FIRMWARE_VERSION, is_known};
use crate::lines::{Refusal, Setting};
use crate::load::{self, Outcome, Request};
use crate::usb3::{MODE_LEAVE, MODE_SURVEY, StreamTest, Survey, Trial};
use crate::usb3_control::STREAM_BURST;

/// A command is refused with this while a relay runs, which goes on.
pub const REFUSED_RELAYING: u8 = 8;

/// A command that would drive a line on the board is refused with this while the analyser's model
/// is not known.
pub const REFUSED_MODEL: u8 = 9;

/// A relay is refused with this: the design is made for another model than the analyser's.
pub const REFUSED_DESIGN: u8 = 10;

/// The commands that show that a new program has begun, or that this one is leaving: they end a
/// relay. Identifying the analyser (its version, its description), a new stream, loading a
/// design, and a restart. `0xD9` ends it too when it asks to leave USB 3 ([`during_relay`]).
pub const ENDS_A_RELAY: [u8; 6] = [VERSION, DESCRIBE, STREAM_TEST, LOAD, RESTART, ENTER_BOOTLOADER];

/// What a command that arrives while a relay runs does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DuringRelay {
    /// The relay is ended, then the command is handled.
    EndsIt,
    /// The command is handled and the relay runs on: the design's stop, its outputs
    /// ([`CAN_SET_OUTPUTS_RELAYING`]), and packets that are no command. Unless the frame does
    /// not go ([`lost_the_relay`]).
    Passes,
    /// The command is refused ([`refuse_relaying`]) and the relay runs on. So are the other
    /// frames to the design: it takes no trigger table while it captures, and its report would go
    /// to the host as a part of the stream.
    Refused,
}

/// What `command` does to a relay that runs.
pub fn during_relay(command: &[u8]) -> DuringRelay {
    let Some(&[MARK, code]) = command.first_chunk::<2>() else {
        return DuringRelay::Passes;
    };
    if ENDS_A_RELAY.contains(&code) || (code == TRY_USB3 && command.get(3) == Some(&MODE_LEAVE)) {
        return DuringRelay::EndsIt;
    }
    let passes = code == HSPI
        && command.get(2) == Some(&HSPI_SEND)
        && command.get(4..8).is_some_and(|user| {
            let user = user.iter().rev().fold(0, |all, &byte| all << 8 | u32::from(byte));
            matches!(user & hspi::USER_BITS, hspi::STOP_FRAME | OUTPUTS_FRAME)
        });
    if passes { DuringRelay::Passes } else { DuringRelay::Refused }
}

/// Whether `reply` is that to a frame which did not go to the design: the HSPI block was switched
/// off and on again for it ([`send_frame`]). A relay that ran on it has lost its place, as the
/// block's numbers and buffers begin anew, and would pass on what is not from the design.
pub fn lost_the_relay(reply: &Reply) -> bool {
    matches!(reply, [MARK, HSPI, 1, _, 0, _, _, _, _, 1, ..])
}

/// The reply to a command that is refused because a relay runs.
pub fn refuse_relaying(command: &[u8], reply: &mut Reply) -> bool {
    refuse(command, reply, REFUSED_RELAYING)
}

fn refuse(command: &[u8], reply: &mut Reply, why: u8) -> bool {
    *reply = [0; REPLY_BYTES];
    reply[0] = MARK;
    reply[1] = command.get(1).copied().unwrap_or(0);
    reply[3] = why;
    true
}

/// Whether a command would switch the FPGA's supply on, load a design, or drive a line to the FPGA
/// or its flash. The link to the FPGA (`0xDC`) needs the supply and is refused without it.
fn drives_the_board(command: &[u8]) -> bool {
    match command.get(1) {
        Some(&FPGA_SUPPLY) => command.get(2) != Some(&SUPPLY_OFF),
        Some(&(SET_LINE | FLASH | LISTEN | LOAD)) => true,
        _ => false,
    }
}

/// Every reply is this long.
pub const REPLY_BYTES: usize = 64;
/// The version of the commands from `0xD0` on.
pub const PROTOCOL_VERSION: u8 = 1;
/// Byte 9 of the version reply. FNIRSI's bootloader answers 0 there, the open project's 1 and
/// our bootloader 2.
pub const FIRMWARE_KIND: u8 = 3;
/// The describe reply's byte for a USB 2 link.
pub const LINK_USB2: u8 = 2;
pub const LINK_USB3: u8 = 3;

pub const MARK: u8 = 0x0A;
pub const VERSION: u8 = 0x81;
pub const BOOT_SELECT: u8 = 0x89;
pub const RESTART: u8 = 0x90;
pub const DESCRIBE: u8 = 0xD0;
pub const ENTER_BOOTLOADER: u8 = 0xD1;
pub const FPGA_SUPPLY: u8 = 0xD2;
pub const READ_PORTS: u8 = 0xD3;
pub const SET_LINE: u8 = 0xD4;
pub const FLASH: u8 = 0xD5;
pub const LISTEN: u8 = 0xD6;
pub const LOAD: u8 = 0xD7;
pub const READ_USB3: u8 = 0xD8;
pub const TRY_USB3: u8 = 0xD9;
pub const READ_USB3_TRIAL: u8 = 0xDA;
/// Send on the stream endpoint: byte 2 the packets in a burst (1 to 16), byte 3 what
/// ([`STREAM_PATTERN`] or [`STREAM_RELAY`]), bytes 4 to 7 the number of bursts. For a relay, 0
/// bursts is a relay without a count, which runs until the host stops it
/// ([`CAN_RELAY_UNTIL_STOPPED`]); a test pattern needs a count. Either ends when the host starts
/// the stream endpoint again (a cleared halt), or takes nothing of it for two seconds. On USB 3
/// only. The reply comes at once. Byte 8, if sent: the least time from a burst's end to the
/// relay's arming of the next in its short path, in tenths of a microsecond; 0 or less than 3 is
/// the firmware's own 0.3 µs ([`CAN_RELAY_SHORT_PATH`]).
pub const STREAM_TEST: u8 = 0xDB;
/// `0xDB`, byte 3: a test pattern made in the firmware.
pub const STREAM_PATTERN: u8 = 0;
/// `0xDB`, byte 3: the frames that come from the FPGA over the HSPI block, one 1,024-byte
/// payload in each packet, as they came. The block has to be on with the two buffers in turn
/// ([`crate::hspi::CFG_RX_TOGGLE`]), or the command is refused with [`REFUSED_HSPI_OFF`].
pub const STREAM_RELAY: u8 = 1;
/// The link to the FPGA: the HSPI block, receiving.
pub const HSPI: u8 = 0xDC;

/// The record of a failure of the USB 3 link, and the behaviours that are compared
/// ([`crate::failure`]): byte 2 is one of the three below.
pub const FAILURE: u8 = 0xDD;
pub const FAILURE_READ: u8 = 0;
pub const FAILURE_FORGET: u8 = 1;
pub const FAILURE_BEHAVE: u8 = 2;

/// `0xD5`, byte 2.
pub const FLASH_ID: u8 = 0;
pub const FLASH_SLEEP: u8 = 1;
pub const FLASH_WAKE: u8 = 2;
/// `0xD5` refused, byte 3: the FPGA has its supply, and the bus may be its.
pub const REFUSED_SUPPLY_ON: u8 = 4;
/// The flash needs 20 µs after a release; a millisecond is the shortest wait there is.
const WAKE_MS: u32 = 1;

/// Describe, byte 10: the firmware switches the FPGA's supply.
pub const CAN_SWITCH_FPGA_SUPPLY: u8 = 0x01;
/// Describe, byte 10: the firmware reads its ports and sets single lines to the FPGA.
pub const CAN_SET_LINES: u8 = 0x02;
/// Describe, byte 10: the firmware talks to the flash U38 and listens on its bus.
pub const CAN_TRY_FLASH_BUS: u8 = 0x04;
/// Describe, byte 10: the firmware loads an FPGA image over USB.
pub const CAN_LOAD_FPGA: u8 = 0x08;
/// Describe, byte 10: the firmware reads out registers of the USB 3 block.
pub const CAN_READ_USB3: u8 = 0x10;
/// Describe, byte 10: the firmware can try the USB 3 link.
pub const CAN_TRY_USB3: u8 = 0x20;
/// Describe, byte 10: the firmware can receive frames from the FPGA on the HSPI block.
pub const CAN_HSPI: u8 = 0x40;
/// Describe, byte 10: the firmware can pass the FPGA's frames on to its stream endpoint
/// ([`STREAM_RELAY`]).
pub const CAN_RELAY: u8 = 0x80;
/// In byte 12 of the reply to `0xD0`: frames go to the FPGA (`0xDC` with 7 to 9).
pub const CAN_SEND_TO_FPGA: u8 = 0x01;
/// In byte 12 of the reply to `0xD0`: a relay of 0 bursts runs until the host stops it, past
/// any count ([`STREAM_TEST`]). Firmware without it refuses 0 bursts as malformed, and its relay
/// passes on at most 2^32 - 1 packets in one command.
pub const CAN_RELAY_UNTIL_STOPPED: u8 = 0x02;
/// In byte 12 of the reply to `0xD0`: the firmware asks the design for its report (`0xDC` with
/// [`HSPI_ASK`]).
pub const CAN_ASK_DESIGN: u8 = 0x04;
/// In byte 12 of the reply to `0xD0`: the relay arms the next burst at once when its frames are
/// all there (its short path), and takes the least time from a burst's end to that arming in
/// byte 8 of [`STREAM_TEST`].
pub const CAN_RELAY_SHORT_PATH: u8 = 0x08;
/// The same byte: the firmware sets the design's light, and switches its outputs off when the
/// host goes away (`watch.rs`).
pub const CAN_GUARD_OUTPUTS: u8 = 0x10;
/// Describe, byte 12: bytes 13 and 14 say the design's state and why the firmware is on USB 2
/// (`health.rs`).
pub const CAN_SAY_STATE: u8 = 0x20;
/// The same byte: the firmware keeps a record of a failure of the USB 3 link ([`FAILURE`]).
pub const CAN_RECORD_FAILURE: u8 = 0x40;
/// The same byte: an outputs frame goes to the design while a relay runs ([`during_relay`]).
pub const CAN_SET_OUTPUTS_RELAYING: u8 = 0x80;
/// `0xDC`, byte 2.
pub const HSPI_READ: u8 = 0;
pub const HSPI_START: u8 = 1;
pub const HSPI_STOP: u8 = 2;
pub const HSPI_FRAMES: u8 = 3;
pub const HSPI_BUFFER: u8 = 4;
pub const HSPI_WRITE: u8 = 5;
pub const HSPI_BURST: u8 = 6;
pub const HSPI_SEND: u8 = 7;
pub const HSPI_PUT: u8 = 8;
pub const HSPI_SEND_PUT: u8 = 9;
pub const HSPI_ASK: u8 = 10;
/// `0xDC` with 10, byte 4: the design answered with a frame; it did not within the time; the
/// describe frame did not go, and the block was switched off and on again.
pub const ASKED_ANSWERED: u8 = 0;
pub const ASKED_SILENT: u8 = 1;
pub const ASKED_NOT_TAKEN: u8 = 2;
/// `0xDC` is refused with this while the FPGA has no supply.
pub const REFUSED_SUPPLY_OFF: u8 = 3;
/// `0xDC` is refused with this while the HSPI block is off.
pub const REFUSED_HSPI_OFF: u8 = 7;
/// `0xDC` with 4 gives this many bytes of a receive buffer.
pub const HSPI_BUFFER_BYTES: u16 = 56;
/// A try of the USB 3 link lasts at most this many tenths of a second.
pub const USB3_TRIAL_MOST: u8 = 50;
/// `0xDA` is refused with this while nothing was tried since the firmware started.
pub const REFUSED_NOT_TRIED: u8 = 5;
/// The command is not for the USB link the firmware is on: a try of USB 3 and a load are for
/// USB 2 only, leaving USB 3 for USB 3 only.
pub const REFUSED_WRONG_LINK: u8 = 6;
/// `0xD2`, byte 2.
pub const SUPPLY_OFF: u8 = 0;
pub const SUPPLY_ON: u8 = 1;
pub const SUPPLY_OFF_AND_ON: u8 = 2;

type Reply = [u8; REPLY_BYTES];

mod free;
pub use free::{ASKS, FIRST_ASK_MS, HIGH_MS, HIGHEST_THRESHOLD, LINK_LEFT_MS};
mod health;
pub use health::{LOAD_MS, SILENT_TRIES, UNKNOWN_MODEL};
mod watch;
pub use watch::{HOST_SILENT_MS, LIGHT_AGAIN_MS, OFF_AGAIN_MS, TRIES};

/// The command handler.
#[derive(Debug)]
pub struct Commands {
    model: u8,
    link: u8,
    /// Whether the next restart is to end in the bootloader.
    stay: bool,
    fpga: Fpga,
    /// A load that was asked for and is the chip's to do next ([`Commands::take_load`]).
    load: Option<Request>,
    /// A try of the USB 3 link that was asked for, in milliseconds, and the last one done.
    usb3_trial: Option<(u32, u8)>,
    usb3_tried: Option<Trial>,
    /// What the last survey command asked for.
    usb3_survey: Survey,
    /// A test of the stream endpoint that was asked for and not started yet.
    stream: Option<StreamTest>,
    /// Whether the last relay ended because a frame from the FPGA came damaged.
    damaged: bool,
    /// What the HSPI block was switched on with, while it is on.
    hspi: Option<Config>,
    /// What the design is still to be told (`watch.rs`).
    watch: watch::Watch,
    /// What is known of the design and of the link (`health.rs`).
    health: health::Health,
}

/// How often at most a frame is sent because frames came in while it went out. A relay has
/// two credits out, so two blocks can still come after it.
const SENDS: u32 = 8;

/// Sends the first `words` words of the send buffer to the FPGA. A frame the block did not
/// get out in time leaves it asking the FPGA for ever (a design that does not receive never
/// answers), so the block is then switched off and on again with its configuration, which
/// also brings its receive side back to number 0 and buffer 0.
///
/// The user field, which says what kind of frame it is, shares its registers with that of a
/// frame that comes in: a block that ends meanwhile can send ours out as another kind, which the
/// design refuses without a word. So the chip waits for the link to be quiet first
/// ([`Hardware::hspi_send`]), and a capture design's frame is sent again when a frame came in all
/// the same, [`SENDS`] times at most; a second copy of one that arrived does no harm. When each
/// of them was crossed nobody knows whether one arrived, so it is not said to have gone. The
/// block is left alone then, and with it a relay.
fn send_frame<H: Hardware>(hardware: &mut H, config: Config, user: u32, words: u16) -> hspi::Sent {
    let kinds = hspi::START_FRAME..=hspi::LAST_DESIGN_FRAME;
    let mut sent = hspi::Sent::default();
    for _ in 0..SENDS {
        hardware.hspi_write(Register::IntFlag, u32::from(hspi::FLAG_RECEIVED));
        sent = hardware.hspi_send(user, words);
        if !sent.done {
            hardware.hspi_stop();
            hardware.hspi_start(config);
            sent.reset = true;
            return sent;
        }
        if !sent.crossed || !kinds.contains(&(user & hspi::USER_BITS)) {
            return sent;
        }
    }
    sent.done = false;
    sent
}

/// `0xDC` with 10: sends the design a describe frame ([`hspi::DESCRIBE_FRAME`], one payload word
/// 0, as the stop has: a frame of no words has not been tried on the block), gives it one credit and waits at most
/// `within_ms` for the frame that answers. Writes from byte 4 what happened ([`ASKED_ANSWERED`]
/// and the others), the receive buffer the frame went to, the block's flags and status after it,
/// and from byte 8 the frame's first bytes; the host reads the rest of a longer report from that
/// buffer (`0xDC` with 4). A design from before the report takes the frame and sends nothing.
///
/// A design that is still owed a credit, as after a capture whose relay gave credits ahead,
/// answers as soon as it has the describe frame, before this gives its own. So the buffer is
/// not told from the block's toggle before the credit, but from the toggle after the last frame.
fn ask_design<H: Hardware>(hardware: &mut H, config: Config, within_ms: u8, result: &mut Reply) {
    hardware.hspi_put(0, &[0]);
    // a frame that came before this one is not the answer to it
    hardware.hspi_write(Register::IntFlag, u32::from(hspi::FLAG_RECEIVED));
    if !send_frame(hardware, config, hspi::DESCRIBE_FRAME, 1).done {
        result[4] = ASKED_NOT_TAKEN;
        return;
    }
    let frame = hardware.hspi_credit(u32::from(within_ms));
    if !frame.arrived {
        result[4] = ASKED_SILENT;
        return;
    }
    // the toggle has moved on past the buffer of the last frame, unless its CRC was wrong
    let flipped = frame.status & hspi::STATUS_CRC == 0;
    let buffer =
        u8::from(config.cfg & hspi::CFG_RX_TOGGLE != 0 && (frame.sc_after & hspi::SC_TOGGLE != 0) != flipped);
    result[4] = ASKED_ANSWERED;
    result[5] = buffer;
    result[6] = frame.flags;
    result[7] = frame.status;
    hardware.hspi_buffer(buffer, 0, &mut result[8..]);
}

impl Commands {
    /// `model` is the model byte from the factory block and `link` the USB link the host is on.
    pub const fn new(model: u8, link: u8) -> Self {
        Self {
            model,
            link,
            stay: false,
            fpga: Fpga::new(is_known(model)),
            load: None,
            usb3_trial: None,
            usb3_tried: None,
            usb3_survey: Survey { starts: 0, on_ms: 0, off_ms: 0, link_cfg: 0 },
            stream: None,
            damaged: false,
            hspi: None,
            watch: watch::Watch::new(),
            health: health::Health::new(),
        }
    }

    /// Restarts the chip, into the bootloader when `stay`. An output the host switched on goes
    /// off first, as the bootloader tells a design nothing; then the FPGA loses its supply and
    /// the flash is woken ([`Fpga::leave`]).
    fn restart<H: Hardware>(&mut self, hardware: &mut H, stay: bool) {
        if self.watch.outputs {
            self.host_left();
            self.tell(hardware);
        }
        self.stop_hspi(hardware);
        self.fpga.leave(hardware);
        if stay {
            hardware.set_reset_keep(STAY_MARK);
        }
        hardware.reset();
    }

    /// Restarts into the bootloader, as `0xD1` does: the last way out of a link that no computer
    /// can enumerate ([`crate::link::Go::Bootloader`]).
    pub fn enter_bootloader<H: Hardware>(&mut self, hardware: &mut H) {
        self.restart(hardware, true);
    }

    /// Switches the HSPI block off if it is on. Before the FPGA loses its supply: the block
    /// drives lines into it.
    fn stop_hspi<H: Hardware>(&mut self, hardware: &mut H) {
        if self.hspi.take().is_some() {
            hardware.hspi_stop();
        }
    }

    /// A frame from the FPGA came with a wrong CRC or number, which ended the relay: describe says
    /// so until the next stream starts.
    pub fn relay_damaged(&mut self) {
        self.damaged = true;
    }

    /// A relay ended without the computer asking: it took nothing of it ([`crate::stall`]), a
    /// frame was lost, "all outputs off" is due, or the link was reset or set up again. No
    /// read gets anything more of this capture, so the design is told to stop and its light
    /// goes back to the MCU's. The outputs are the watch's (`watch.rs`): a program whose stream
    /// was given up may still be there.
    ///
    /// A stop that is not taken is sent once more, at once: the block was just switched off and
    /// on, which can be what lets it through, and nobody else is going to send one. A design
    /// that takes neither does not receive.
    pub fn relay_halted<H: Hardware>(&mut self, hardware: &mut H) {
        if let Some(config) = self.hspi {
            for _ in 0..2 {
                hardware.hspi_put(0, &[0]);
                if send_frame(hardware, config, hspi::STOP_FRAME, 1).done {
                    break;
                }
            }
        }
    }

    /// A command came while a relay was on: the program that started it is gone, or has given
    /// it up. Its design may still be waiting for a trigger and would take no new trigger
    /// table, so it is told to stop. A frame the block does not get out is left at that.
    pub fn relay_left<H: Hardware>(&mut self, hardware: &mut H) {
        if let Some(config) = self.hspi {
            hardware.hspi_put(0, &[0]);
            let _ = send_frame(hardware, config, hspi::STOP_FRAME, 1);
        }
        // the program that may have switched an output on is gone
        if self.watch.outputs {
            self.watch.off_due();
        }
    }

    /// Notes the USB link the host is on now, [`LINK_USB2`] or [`LINK_USB3`].
    pub fn set_link(&mut self, link: u8) {
        self.link = link;
    }

    /// The try of the USB 3 link the host asked for, once, in milliseconds. The chip leaves
    /// USB 2 for it and hands back what it saw with [`Commands::usb3_tried`].
    ///
    /// The second value is what to do, [`crate::usb3::MODE_LINK`] and the others.
    pub fn take_usb3_trial(&mut self) -> Option<(u32, u8)> {
        self.usb3_trial.take()
    }

    /// The test of the stream endpoint the host asked for, once.
    pub fn take_stream(&mut self) -> Option<StreamTest> {
        self.stream.take()
    }

    /// What the survey that was asked for is to do.
    pub fn usb3_survey(&self) -> Survey {
        self.usb3_survey
    }

    pub fn usb3_tried(&mut self, trial: Trial) {
        self.usb3_tried = Some(trial);
    }

    /// The load the host asked for, once. The chip does it and ends it with
    /// [`Commands::load_done`]; until then the command has no reply.
    pub fn take_load(&mut self) -> Option<Request> {
        self.load.take()
    }

    /// Writes the reply to a load that is over. The chip has switched the FPGA's supply on.
    pub fn load_done(&mut self, outcome: &Outcome, reply: &mut [u8; REPLY_BYTES]) {
        self.fpga.was_loaded();
        self.watch.outputs = false;
        self.watch.light_due();
        *reply = [0; REPLY_BYTES];
        outcome.write(reply);
        reply[0] = MARK;
        reply[1] = LOAD;
        reply[2] = 1;
    }

    /// What the firmware does once when it starts: it switches the FPGA's supply on, on a model it
    /// knows. Before this it has driven nothing on the board.
    pub fn start<H: Hardware>(&mut self, hardware: &mut H) {
        // A restart of the chip alone leaves the flash as it was, and after a load over USB
        // it is asleep: the FPGA would ask it for an image without end.
        self.fpga.wake_flash(hardware);
        self.fpga.switch(hardware, true);
    }

    /// Handles one command. Returns whether `reply` is to be sent.
    pub fn handle<H: Hardware>(&mut self, hardware: &mut H, command: &[u8], reply: &mut Reply) -> bool {
        let Some(&[MARK, code]) = command.first_chunk::<2>() else {
            return false;
        };
        self.watch.heard();
        self.note_start();
        if !self.fpga.is_known() && drives_the_board(command) {
            return refuse(command, reply, REFUSED_MODEL);
        }
        self.host_takes_the_fpga(hardware, command);
        let [major, minor, patch] = FIRMWARE_VERSION;
        let mut result = [0; REPLY_BYTES];
        let mut done = true;
        match code {
            VERSION => {
                result[3] = if self.stay { 0x62 } else { 0x61 };
                result[4] = major;
                result[5] = minor;
                result[6] = 1;
                result[9] = FIRMWARE_KIND;
            }
            BOOT_SELECT => self.stay = command.get(2).is_some_and(|&value| value != 0),
            RESTART => {
                self.restart(hardware, self.stay);
                return false;
            }
            DESCRIBE => {
                result[4] = PROTOCOL_VERSION;
                result[5] = major;
                result[6] = minor;
                result[7] = patch;
                result[8] = self.model;
                result[9] = self.link;
                result[10] = CAN_SWITCH_FPGA_SUPPLY
                    | CAN_SET_LINES
                    | CAN_TRY_FLASH_BUS
                    | CAN_LOAD_FPGA
                    | CAN_READ_USB3
                    | CAN_TRY_USB3
                    | CAN_HSPI
                    | CAN_RELAY;
                result[11] = u8::from(self.fpga.is_on());
                result[12] = CAN_SEND_TO_FPGA
                    | CAN_RELAY_UNTIL_STOPPED
                    | CAN_ASK_DESIGN
                    | CAN_RELAY_SHORT_PATH
                    | CAN_GUARD_OUTPUTS
                    | CAN_SAY_STATE
                    | CAN_RECORD_FAILURE
                    | CAN_SET_OUTPUTS_RELAYING;
                result[13] = self.health.design_byte(&self.fpga, self.host_works());
                result[14] = self.health.usb2_byte(self.link);
                result[15] = u8::from(self.damaged);
            }
            ENTER_BOOTLOADER => {
                self.enter_bootloader(hardware);
                return false;
            }
            FPGA_SUPPLY => {
                match command.get(2) {
                    Some(&SUPPLY_OFF) => {
                        self.stop_hspi(hardware);
                        self.fpga.switch(hardware, false);
                    }
                    Some(&SUPPLY_ON) => self.fpga.switch(hardware, true),
                    Some(&SUPPLY_OFF_AND_ON) => {
                        self.stop_hspi(hardware);
                        self.fpga.reload(hardware);
                    }
                    _ => done = false,
                }
                if done {
                    // the design starts anew, with its own light and every output off, or
                    // has no supply
                    self.watch.outputs &= command.get(2) == Some(&SUPPLY_ON);
                    self.watch.light_due();
                }
                result[3] = u8::from(self.fpga.is_on());
            }
            READ_PORTS => {
                for (index, word) in hardware.read_ports().iter().enumerate() {
                    let at = 4 + 4 * index;
                    result[at..at + 4].copy_from_slice(&word.to_le_bytes());
                }
            }
            TRY_USB3 => match command.get(2) {
                Some(&tenths)
                    if (1..=USB3_TRIAL_MOST).contains(&tenths)
                        && command.get(3).is_none_or(|&mode| mode <= MODE_SURVEY) =>
                {
                    let mode = command.get(3).copied().unwrap_or(crate::usb3::MODE_LINK);
                    if (mode == MODE_LEAVE) == (self.link == LINK_USB3) {
                        self.usb3_trial = Some((u32::from(tenths) * 100, mode));
                        if let Some(&[starts, off, low, high]) = command.get(4..8) {
                            self.usb3_survey = Survey {
                                starts,
                                on_ms: u32::from(tenths) * 100,
                                off_ms: u32::from(off) * 100,
                                link_cfg: u16::from_le_bytes([low, high]),
                            };
                        }
                    } else {
                        done = false;
                        result[3] = REFUSED_WRONG_LINK;
                    }
                }
                _ => {
                    done = false;
                    result[3] = 1;
                }
            },
            READ_USB3_TRIAL => match &self.usb3_tried {
                Some(trial) => trial.write(&mut result),
                None => {
                    done = false;
                    result[3] = REFUSED_NOT_TRIED;
                }
            },
            STREAM_TEST => {
                let bursts = command
                    .get(4..8)
                    .map_or(0, |bytes| u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]));
                let relay = match command.get(3) {
                    Some(&STREAM_PATTERN) => Some(false),
                    Some(&STREAM_RELAY) => Some(true),
                    _ => None,
                };
                match (command.get(2), relay) {
                    // A counted stream counts packets in 32 bits: a count of bursts that wraps them
                    // is no stream. A relay without a count (0 bursts) runs until it is stopped.
                    (Some(&packets), Some(relay))
                        if (1..=STREAM_BURST).contains(&packets)
                            && (bursts != 0 || relay)
                            && u32::from(packets).checked_mul(bursts).is_some() =>
                    {
                        let toggled = self.hspi.is_some_and(|config| config.cfg & hspi::CFG_RX_TOGGLE != 0);
                        if self.link != LINK_USB3 {
                            done = false;
                            result[3] = REFUSED_WRONG_LINK;
                        } else if relay && self.has_another_models_design() {
                            done = false;
                            result[3] = REFUSED_DESIGN;
                        } else if relay && !toggled {
                            done = false;
                            result[3] = REFUSED_HSPI_OFF;
                        } else {
                            let arm_tenths = command.get(8).copied().unwrap_or(0);
                            self.stream = Some(StreamTest { packets, bursts, relay, arm_tenths });
                            self.damaged = false;
                        }
                    }
                    _ => {
                        done = false;
                        result[3] = 1;
                    }
                }
            }
            READ_USB3 => {
                for (index, word) in hardware.read_usb3().iter().enumerate() {
                    let at = 4 + 4 * index;
                    result[at..at + 4].copy_from_slice(&word.to_le_bytes());
                }
            }
            SET_LINE => {
                let set = match command.get(2..5) {
                    Some(&[port, pin, mode]) => Setting::parse(port, pin, mode),
                    _ => Err(Refusal::Malformed),
                }
                .and_then(|setting| setting.check(self.fpga.is_on()).map(|()| setting));
                match set {
                    Ok(setting) => hardware.set_line(setting),
                    Err(refusal) => {
                        done = false;
                        result[3] = refusal as u8;
                    }
                }
            }
            FLASH => {
                let command = match command.get(2) {
                    Some(&FLASH_ID) => Some(None),
                    Some(&FLASH_SLEEP) => Some(Some(bus::DEEP_POWER_DOWN)),
                    Some(&FLASH_WAKE) => Some(Some(bus::RELEASE)),
                    _ => None,
                };
                match command {
                    None => {
                        done = false;
                        result[3] = 1;
                    }
                    Some(_) if self.fpga.is_on() => {
                        done = false;
                        result[3] = REFUSED_SUPPLY_ON;
                    }
                    Some(command) => {
                        if let Some(command) = command {
                            hardware.flash_exchange(&[command], &mut []);
                            hardware.wait_ms(WAKE_MS);
                        }
                        let mut id = [0; 3];
                        hardware.flash_exchange(&[bus::READ_ID], &mut id);
                        result[4..7].copy_from_slice(&id);
                    }
                }
            }
            LOAD => {
                let bytes = match command.get(4..8) {
                    Some(&[a, b, c, d]) => u32::from_le_bytes([a, b, c, d]),
                    _ => 0,
                };
                if bytes == 0 || bytes > load::MOST_BYTES {
                    done = false;
                    result[3] = 1;
                } else if self.link != LINK_USB2 {
                    // the loader takes the image from the USB 2 device only, so far
                    done = false;
                    result[3] = REFUSED_WRONG_LINK;
                } else {
                    // no reply now: the image follows, and the reply says how the load ended
                    self.stop_hspi(hardware);
                    self.load = Some(Request { bytes, flags: command[2] });
                    return false;
                }
            }
            HSPI => {
                let refusal = self.hspi_command(hardware, command, &mut result);
                if refusal != 0 {
                    done = false;
                    result[3] = refusal;
                }
            }
            FAILURE => {
                let failures = hardware.failures();
                let offset = command.get(4..6).map_or(0, |at| u16::from_le_bytes([at[0], at[1]]));
                done = match (command.get(2), command.get(3)) {
                    (Some(&FAILURE_READ), _) => usize::from(offset) < crate::failure::RECORD_BYTES,
                    (Some(&FAILURE_FORGET), _) => {
                        failures.forget();
                        true
                    }
                    (Some(&FAILURE_BEHAVE), Some(&behaviour)) => failures.set_behaviour(behaviour),
                    _ => false,
                };
                if done {
                    result[3] = u8::from(failures.is_held());
                    result[4..6].copy_from_slice(&offset.to_le_bytes());
                    result[6] = failures.behaviour();
                    failures.read(offset.into(), &mut result[8..]);
                } else {
                    result[3] = 1;
                }
            }
            LISTEN => {
                self.stop_hspi(hardware);
                let mut heard = Heard::nothing();
                self.fpga.restart_and_listen(hardware, &mut heard);
                result[4] = u8::from(heard.selects != 0);
                result[5] = heard.first_count;
                result[6] = heard.second_count;
                result[7] = u8::try_from(heard.pauses).unwrap_or(u8::MAX);
                result[8..10].copy_from_slice(&heard.selects.to_le_bytes());
                result[12..16].copy_from_slice(&heard.edges.to_le_bytes());
                result[16..20].copy_from_slice(&heard.ticks_to_select.to_le_bytes());
                result[20..24].copy_from_slice(&heard.ticks_selected.to_le_bytes());
                let first = &heard.first;
                result[24..40].copy_from_slice(&bus::bytes::<16>(
                    first,
                    heard.first_count,
                    bus::SAMPLE_TO_FLASH,
                ));
                result[40..56].copy_from_slice(&bus::bytes::<16>(
                    first,
                    heard.first_count,
                    bus::SAMPLE_FROM_FLASH,
                ));
                result[56..64].copy_from_slice(&bus::bytes::<8>(
                    &heard.second,
                    heard.second_count,
                    bus::SAMPLE_TO_FLASH,
                ));
            }
            // no reply: nothing goes on after it
            #[cfg(feature = "bench-hang")]
            crate::bench::HANG if crate::bench::asks_to_hang(command) => {
                hardware.hang();
                return false;
            }
            _ => return false,
        }
        result[0] = MARK;
        result[1] = code;
        result[2] = u8::from(done);
        *reply = result;
        true
    }

    /// `0xDC`. Writes the result from byte 4; gives 0, or why the command is refused.
    fn hspi_command<H: Hardware>(&mut self, hardware: &mut H, command: &[u8], result: &mut Reply) -> u8 {
        const MALFORMED: u8 = 1;
        match command.get(2) {
            Some(&HSPI_READ) => {}
            Some(&HSPI_START) => {
                let Some(&[cfg, aux]) = command.get(3..5) else {
                    return MALFORMED;
                };
                if !self.fpga.is_on() {
                    return REFUSED_SUPPLY_OFF;
                }
                let config = Config::new(cfg, aux);
                hardware.hspi_start(config);
                self.hspi = Some(config);
            }
            Some(&HSPI_STOP) => self.stop_hspi(hardware),
            Some(&HSPI_FRAMES) => {
                let ask = match command.get(3..7) {
                    Some(&[frames, low, high, within_ms]) => {
                        Ask::parse(frames, u16::from_le_bytes([low, high]), within_ms)
                    }
                    _ => None,
                };
                let Some(ask) = ask else {
                    return MALFORMED;
                };
                let Some(config) = self.hspi else {
                    return REFUSED_HSPI_OFF;
                };
                hspi::take(hardware, config, ask).write(result);
                return 0;
            }
            Some(&HSPI_BURST) => {
                let Some(&[credits, within_ms]) = command.get(3..5) else {
                    return MALFORMED;
                };
                if credits == 0 || !(1..=hspi::MOST_WAIT_MS).contains(&within_ms) {
                    return MALFORMED;
                }
                if self.hspi.is_none() {
                    return REFUSED_HSPI_OFF;
                }
                hardware.hspi_burst(credits, u32::from(within_ms)).write(result);
                return 0;
            }
            Some(&(HSPI_SEND | HSPI_PUT)) => {
                // the words in the command, and where they go in the send buffer
                let Some(&[count, a, b, c, d]) = command.get(3..8) else {
                    return MALFORMED;
                };
                let count = usize::from(count);
                let Some(bytes) = command.get(8..8 + 4 * count) else {
                    return MALFORMED;
                };
                let sending = command[2] == HSPI_SEND;
                let at = if sending { 0 } else { usize::from(u16::from_le_bytes([a, b])) };
                if !(1..=hspi::MOST_PUT_WORDS).contains(&count) || at + count > hspi::SEND_BUFFER_WORDS {
                    return MALFORMED;
                }
                let Some(config) = self.hspi else {
                    return REFUSED_HSPI_OFF;
                };
                let mut words = [0u32; hspi::MOST_PUT_WORDS];
                for (word, four) in words.iter_mut().zip(bytes.as_chunks::<4>().0) {
                    *word = u32::from_le_bytes(*four);
                }
                #[allow(clippy::cast_possible_truncation)]
                hardware.hspi_put(at as u16, &words[..count]);
                if sending {
                    let user = u32::from_le_bytes([a, b, c, d]) & hspi::USER_BITS;
                    self.watch.frame_sent(user, Some(words[0]));
                    #[allow(clippy::cast_possible_truncation)]
                    send_frame(hardware, config, user, count as u16).write(result);
                }
                return 0;
            }
            Some(&HSPI_SEND_PUT) => {
                let Some(&[_, a, b, c, d, low, high]) = command.get(3..10) else {
                    return MALFORMED;
                };
                let count = u16::from_le_bytes([low, high]);
                if !(1..=hspi::SEND_BUFFER_WORDS).contains(&usize::from(count)) {
                    return MALFORMED;
                }
                let Some(config) = self.hspi else {
                    return REFUSED_HSPI_OFF;
                };
                let user = u32::from_le_bytes([a, b, c, d]) & hspi::USER_BITS;
                // what was put into the send buffer is not looked at
                self.watch.frame_sent(user, None);
                send_frame(hardware, config, user, count).write(result);
                return 0;
            }
            Some(&HSPI_ASK) => {
                let Some(&within_ms) = command.get(3) else {
                    return MALFORMED;
                };
                if !(1..=hspi::MOST_WAIT_MS).contains(&within_ms) {
                    return MALFORMED;
                }
                let Some(config) = self.hspi else {
                    return REFUSED_HSPI_OFF;
                };
                ask_design(hardware, config, within_ms, result);
                self.host_read_the_design(hardware, result);
                return 0;
            }
            Some(&HSPI_BUFFER) => {
                let Some(&[buffer, low, high]) = command.get(3..6) else {
                    return MALFORMED;
                };
                let offset = u16::from_le_bytes([low, high]);
                if buffer > 1 || offset > hspi::BUFFER_BYTES - HSPI_BUFFER_BYTES {
                    return MALFORMED;
                }
                result[4] = buffer;
                result[6..8].copy_from_slice(&offset.to_le_bytes());
                hardware.hspi_buffer(buffer, offset, &mut result[8..]);
                return 0;
            }
            Some(&HSPI_WRITE) => {
                let Some(&[offset, a, b, c, d]) = command.get(3..8) else {
                    return MALFORMED;
                };
                let Some(register) = Register::parse(offset) else {
                    return MALFORMED;
                };
                // an off block is not switched on by a write: its pins are not set up
                if self.hspi.is_none() {
                    return REFUSED_HSPI_OFF;
                }
                hardware.hspi_write(register, register.clean(u32::from_le_bytes([a, b, c, d])));
            }
            _ => return MALFORMED,
        }
        hardware.hspi_registers().write(result);
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hspi::tests::Link;
    use crate::hspi::{Frame, Registers};
    use crate::identity::MODEL_DLA32;

    mod ask;
    mod bench;
    mod edges;
    mod failure;
    mod free;
    mod health;
    mod link;
    mod model;
    mod relay;
    mod send;
    mod watch;

    /// The chip as far as the commands see it: the byte that survives a reset, and how often
    /// the chip was restarted.
    #[derive(Default)]
    struct Chip {
        failures: crate::failure::Recorder,
        reset_keep: u8,
        resets: u32,
        /// What was done to the FPGA's supply, in order.
        supply: Vec<Supply>,
        /// The lines that were set, in order.
        lines: Vec<Setting>,
        /// What was sent to the flash, in order.
        flash: Vec<Vec<u8>>,
        /// Whether the flash is in deep power-down, and whether it was at the last restart.
        asleep: bool,
        restarted_asleep: bool,
        /// The HSPI block, receiving the send design's frames.
        link: Link,
        /// How often a bench build was told to hang.
        #[cfg(feature = "bench-hang")]
        hangs: u32,
    }

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum Supply {
        On,
        Off,
        Wait(u32),
    }

    impl Hardware for Chip {
        fn failures(&mut self) -> &mut crate::failure::Recorder {
            &mut self.failures
        }
        #[cfg(feature = "bench-hang")]
        fn hang(&mut self) {
            self.hangs += 1;
        }

        fn set_reset_keep(&mut self, value: u8) {
            self.reset_keep = value;
        }

        fn reset(&mut self) {
            self.resets += 1;
            self.restarted_asleep = self.asleep;
        }

        fn set_fpga_supply(&mut self, on: bool) {
            self.supply.push(if on { Supply::On } else { Supply::Off });
        }

        fn wait_ms(&mut self, milliseconds: u32) {
            self.supply.push(Supply::Wait(milliseconds));
        }

        fn read_ports(&mut self) -> [u32; 4] {
            [0x1122_3344, 0x5566_7788, 0x0020_0E00, 0x01C0_0000]
        }
        fn read_usb3(&mut self) -> [u32; 8] {
            [0x1000, 0x1001, 0x1002, 0x1003, 0x1004, 0x1005, 0x1006, 0x1007]
        }

        fn set_line(&mut self, setting: Setting) {
            self.lines.push(setting);
        }

        fn flash_exchange(&mut self, out: &[u8], into: &mut [u8]) {
            let supply = self.supply.iter().rev().find(|&&step| !matches!(step, Supply::Wait(_)));
            assert_ne!(supply, Some(&Supply::On), "the flash's bus is the FPGA's");
            self.flash.push(out.to_vec());
            match out {
                [bus::DEEP_POWER_DOWN] => self.asleep = true,
                [bus::RELEASE] => self.asleep = false,
                // an ID as a flash gives it, and nothing but the idle line from one that sleeps
                [bus::READ_ID] => {
                    into.copy_from_slice(if self.asleep { &[0xFF; 3] } else { &[0x85, 0x20, 0x18] })
                }
                _ => {}
            }
        }

        fn listen_while_fpga_starts(&mut self, heard: &mut Heard) {
            self.supply.push(Supply::On);
            heard.selects = 2;
            heard.pauses = 1;
            heard.edges = 0x0058_0000;
            heard.ticks_to_select = 0x0001_0203;
            heard.ticks_selected = 0x0405_0607;
            // fast read from address 0, and the flash answering 0xFF
            let to = [0x0B, 0, 0, 0, 0xFF];
            for (index, sample) in heard.first.iter_mut().enumerate() {
                let bit = to.get(index / 8).is_some_and(|byte| byte & (0x80 >> (index % 8)) != 0);
                *sample = (u8::from(bit) * bus::SAMPLE_TO_FLASH) | bus::SAMPLE_FROM_FLASH;
            }
            heard.first_count = 128;
            heard.second[..8].copy_from_slice(&[0, 0, 0, 0, 4, 4, 0, 4]);
            heard.second_count = 8;
        }

        fn hspi_start(&mut self, config: Config) {
            self.link.on = Some(config);
            self.link.starts += 1;
        }

        fn hspi_stop(&mut self) {
            self.link.on = None;
            self.link.stops += 1;
        }

        fn hspi_registers(&mut self) -> Registers {
            self.link.registers()
        }

        fn hspi_write(&mut self, register: Register, value: u32) {
            if register == Register::IntFlag && value & u32::from(hspi::FLAG_RECEIVED) != 0 {
                self.link.waiting = false;
            }
            self.link.written.push((register, value));
        }

        fn hspi_credit(&mut self, _: u32) -> Frame {
            self.link.credit()
        }

        fn hspi_buffer(&mut self, buffer: u8, offset: u16, into: &mut [u8]) {
            let from = usize::from(offset);
            into.copy_from_slice(&self.link.buffers[usize::from(buffer)][from..from + into.len()]);
        }

        fn hspi_burst(&mut self, credits: u8, _: u32) -> hspi::Burst {
            self.link.burst(credits)
        }

        fn hspi_put(&mut self, at: u16, words: &[u32]) {
            self.link.put(at, words);
        }

        fn hspi_send(&mut self, user: u32, words: u16) -> hspi::Sent {
            self.link.send(user, words)
        }
    }

    const UNTOUCHED: Reply = [0xEE; REPLY_BYTES];

    fn firmware() -> (Commands, Chip) {
        (Commands::new(MODEL_DLA32, LINK_USB2), Chip { link: Link::sending(256), ..Chip::default() })
    }

    /// Sends one command; the reply, when there is one.
    fn send(commands: &mut Commands, chip: &mut Chip, command: &[u8]) -> Option<Reply> {
        let mut reply = UNTOUCHED;
        if commands.handle(chip, command, &mut reply) {
            Some(reply)
        } else {
            assert_eq!(reply, UNTOUCHED, "no reply is sent, so none is written");
            None
        }
    }

    #[test]
    fn the_version_reply_says_that_this_is_our_firmware() {
        let (mut commands, mut chip) = firmware();
        let reply = send(&mut commands, &mut chip, &[MARK, VERSION, 0, 0]).unwrap();
        let [major, minor, _] = FIRMWARE_VERSION;
        assert_eq!(reply[..10], [MARK, VERSION, 1, 0x61, major, minor, 1, 0, 0, FIRMWARE_KIND]);
        assert!(reply[10..].iter().all(|&byte| byte == 0));
        // not what our bootloader answers there, so a host does not start an update against it
        assert_ne!(reply[9], logica_dla_bootloader::commands::BOOTLOADER_KIND);
    }

    #[test]
    fn a_request_as_long_as_the_hosts_packet_is_answered_too() {
        // FNIRSI's software and our driver send 512 bytes, zero after the command.
        let (mut commands, mut chip) = firmware();
        let mut packet = [0u8; 512];
        packet[..2].copy_from_slice(&[MARK, VERSION]);
        assert!(send(&mut commands, &mut chip, &packet).is_some());
    }

    #[test]
    fn a_relay_left_behind_tells_the_design_to_stop() {
        let (mut commands, mut chip) = firmware();
        commands.relay_left(&mut chip);
        assert!(chip.link.sent.is_empty(), "the block is off");
        send(&mut commands, &mut chip, &[MARK, FPGA_SUPPLY, 1]).unwrap();
        send(&mut commands, &mut chip, &[MARK, HSPI, HSPI_START, 0x4B, 0x21]).unwrap();
        commands.relay_left(&mut chip);
        assert_eq!(chip.link.sent, [(hspi::STOP_FRAME, vec![0])]);
    }

    #[test]
    fn a_relay_the_firmware_halted_tells_the_design_to_stop() {
        let (mut commands, mut chip) = firmware();
        commands.relay_halted(&mut chip);
        assert!(chip.link.sent.is_empty(), "the block is off");
        send(&mut commands, &mut chip, &[MARK, FPGA_SUPPLY, 1]).unwrap();
        send(&mut commands, &mut chip, &[MARK, HSPI, HSPI_START, 0x4B, 0x21]).unwrap();
        // one that does not go resets the block, which stays on for a driver that comes back
        chip.link.deaf = true;
        let starts = chip.link.starts;
        commands.relay_halted(&mut chip);
        assert_eq!(chip.link.starts - starts, 2, "tried twice, and no more");
        assert_eq!(chip.link.on, Some(Config { cfg: 0x4B, aux: 0x21 }));
        chip.link.deaf = false;
        // one that is taken at the second try arrives
        chip.link.deaf_once = true;
        chip.link.sent.clear();
        commands.relay_halted(&mut chip);
        assert_eq!(chip.link.starts - starts, 3);
        assert_eq!(chip.link.sent.last(), Some(&(hspi::STOP_FRAME, vec![0])));
        chip.link.sent.clear();
        commands.relay_halted(&mut chip);
        assert_eq!(chip.link.sent, [(hspi::STOP_FRAME, vec![0])]);
    }

    #[test]
    fn describe_says_that_a_damaged_frame_ended_the_relay_until_the_next_stream() {
        let (mut commands, mut chip) = firmware();
        commands.set_link(LINK_USB3);
        commands.relay_damaged();
        for _ in 0..2 {
            assert_eq!(send(&mut commands, &mut chip, &[MARK, DESCRIBE]).unwrap()[15], 1);
        }
        // one that is refused is no stream
        for (packets, after) in [(0, 1), (4, 0)] {
            send(&mut commands, &mut chip, &[MARK, STREAM_TEST, packets, 0, 1, 0, 0, 0]);
            assert_eq!(send(&mut commands, &mut chip, &[MARK, DESCRIBE]).unwrap()[15], after);
        }
    }

    #[test]
    fn describe_gives_the_version_the_model_and_the_link() {
        let (mut commands, mut chip) = firmware();
        let reply = send(&mut commands, &mut chip, &[MARK, DESCRIBE]).unwrap();
        let [major, minor, patch] = FIRMWARE_VERSION;
        assert_eq!(
            reply[..11],
            [
                MARK,
                DESCRIBE,
                1,
                0,
                PROTOCOL_VERSION,
                major,
                minor,
                patch,
                MODEL_DLA32,
                LINK_USB2,
                CAN_SWITCH_FPGA_SUPPLY
                    | CAN_SET_LINES
                    | CAN_TRY_FLASH_BUS
                    | CAN_LOAD_FPGA
                    | CAN_READ_USB3
                    | CAN_TRY_USB3
                    | CAN_HSPI
                    | CAN_RELAY
            ]
        );
        assert_eq!(reply[11], 0, "the supply is off until the firmware starts");
        assert_eq!(
            reply[12],
            CAN_SEND_TO_FPGA
                | CAN_RELAY_UNTIL_STOPPED
                | CAN_ASK_DESIGN
                | CAN_RELAY_SHORT_PATH
                | CAN_GUARD_OUTPUTS
                | CAN_SAY_STATE
                | CAN_RECORD_FAILURE
                | CAN_SET_OUTPUTS_RELAYING
        );
        assert!(reply[13..].iter().all(|&byte| byte == 0), "no supply, and no reason said");

        let mut unknown = Commands::new(0xFF, LINK_USB2);
        let reply = send(&mut unknown, &mut chip, &[MARK, DESCRIBE]).unwrap();
        assert_eq!(reply[8], 0xFF, "a model it does not know is passed on, not guessed");
    }

    #[test]
    fn a_restart_starts_the_firmware_again() {
        let (mut commands, mut chip) = firmware();
        assert_eq!(send(&mut commands, &mut chip, &[MARK, RESTART]), None);
        assert_eq!(chip.resets, 1);
        assert_eq!(chip.reset_keep, 0, "nothing asks for the bootloader");
    }

    #[test]
    fn boot_selection_and_restart_end_in_the_bootloader() {
        let (mut commands, mut chip) = firmware();
        let reply = send(&mut commands, &mut chip, &[MARK, BOOT_SELECT, 1, 0]).unwrap();
        assert_eq!(reply[..3], [MARK, BOOT_SELECT, 1]);
        assert_eq!((chip.resets, chip.reset_keep), (0, 0), "nothing happens before the restart");
        assert_eq!(send(&mut commands, &mut chip, &[MARK, VERSION]).unwrap()[3], 0x62);

        assert_eq!(send(&mut commands, &mut chip, &[MARK, RESTART]), None);
        assert_eq!((chip.resets, chip.reset_keep), (1, STAY_MARK));
    }

    #[test]
    fn a_boot_selection_can_be_taken_back() {
        let (mut commands, mut chip) = firmware();
        send(&mut commands, &mut chip, &[MARK, BOOT_SELECT, 1]).unwrap();
        send(&mut commands, &mut chip, &[MARK, BOOT_SELECT, 0]).unwrap();
        assert_eq!(send(&mut commands, &mut chip, &[MARK, VERSION]).unwrap()[3], 0x61);
        send(&mut commands, &mut chip, &[MARK, RESTART]);
        assert_eq!((chip.resets, chip.reset_keep), (1, 0));

        // a selection without its byte is "start the firmware", as for the bootloader
        send(&mut commands, &mut chip, &[MARK, BOOT_SELECT, 1]).unwrap();
        send(&mut commands, &mut chip, &[MARK, BOOT_SELECT]).unwrap();
        assert_eq!(send(&mut commands, &mut chip, &[MARK, VERSION]).unwrap()[3], 0x61);
    }

    #[test]
    fn restart_into_the_bootloader_needs_no_selection() {
        let (mut commands, mut chip) = firmware();
        assert_eq!(send(&mut commands, &mut chip, &[MARK, ENTER_BOOTLOADER]), None);
        assert_eq!((chip.resets, chip.reset_keep), (1, STAY_MARK));
    }

    #[test]
    fn the_flash_is_woken_before_every_restart() {
        type Restarts = fn(&mut Commands, &mut Chip);
        let ways: [(&str, Restarts); 4] = [
            ("0xD1", |commands, chip| assert!(send(commands, chip, &[MARK, ENTER_BOOTLOADER]).is_none())),
            ("0x89 and 0x90", |commands, chip| {
                send(commands, chip, &[MARK, BOOT_SELECT, 1]).unwrap();
                assert!(send(commands, chip, &[MARK, RESTART]).is_none());
            }),
            ("0x90 alone", |commands, chip| assert!(send(commands, chip, &[MARK, RESTART]).is_none())),
            ("no computer could enumerate it", |commands, chip| commands.enter_bootloader(chip)),
        ];
        for (what, restart) in ways {
            // after a load over USB, for which the chip sent the flash to sleep
            let (mut commands, mut chip) = firmware();
            commands.start(&mut chip);
            send(&mut commands, &mut chip, &[MARK, HSPI, HSPI_START, 0x4B, 0x21]).unwrap();
            commands.load_done(&Outcome::default(), &mut [0; REPLY_BYTES]);
            chip.asleep = true;
            chip.supply.clear();
            restart(&mut commands, &mut chip);
            assert_eq!((chip.resets, chip.restarted_asleep), (1, false), "{what}");
            assert_eq!(chip.supply[..2], [Supply::Off, Supply::Wait(crate::fpga::OFF_MS)], "{what}");
            assert!(chip.link.on.is_none(), "{what}: nothing drives into an FPGA without supply");
            assert_eq!(chip.reset_keep, if what == "0x90 alone" { 0 } else { STAY_MARK }, "{what}");
        }
    }

    #[test]
    fn the_stay_mark_is_one_the_bootloader_acts_on() {
        use logica_dla_bootloader::boot::{Start, Wait, decide};
        use logica_dla_bootloader::sim::Sim;
        use logica_dla_bootloader::{Hardware as _, ResetCause};

        let (mut commands, mut chip) = firmware();
        send(&mut commands, &mut chip, &[MARK, ENTER_BOOTLOADER]);

        let mut flash = Sim::new();
        flash.cause = ResetCause::Software;
        flash.set_reset_keep(chip.reset_keep);
        assert_eq!(decide(&mut flash), Start::Wait(Wait::StayMark));
    }

    #[test]
    fn the_fpga_gets_its_supply_when_the_firmware_starts() {
        let (mut commands, mut chip) = firmware();
        commands.start(&mut chip);
        // the flash is woken first: after a load over USB and a restart it is still asleep
        assert_eq!(chip.flash, [vec![0xAB]]);
        assert_eq!(chip.supply, [Supply::Wait(crate::fpga::WAKE_MS), Supply::On]);
        assert_eq!(send(&mut commands, &mut chip, &[MARK, DESCRIBE]).unwrap()[11], 1);
    }

    #[test]
    fn the_supply_is_switched_and_the_reply_says_what_it_is() {
        let (mut commands, mut chip) = firmware();
        commands.start(&mut chip);
        chip.supply.clear();

        let reply = send(&mut commands, &mut chip, &[MARK, FPGA_SUPPLY, SUPPLY_OFF]).unwrap();
        assert_eq!(reply[..4], [MARK, FPGA_SUPPLY, 1, 0]);
        assert_eq!(send(&mut commands, &mut chip, &[MARK, DESCRIBE]).unwrap()[11], 0);
        let reply = send(&mut commands, &mut chip, &[MARK, FPGA_SUPPLY, SUPPLY_ON]).unwrap();
        assert_eq!(reply[..4], [MARK, FPGA_SUPPLY, 1, 1]);
        assert_eq!(chip.supply, [Supply::Off, Supply::On]);
    }

    #[test]
    fn switching_the_supply_to_what_it_is_leaves_the_fpga_alone() {
        let (mut commands, mut chip) = firmware();
        commands.start(&mut chip);
        chip.supply.clear();
        let reply = send(&mut commands, &mut chip, &[MARK, FPGA_SUPPLY, SUPPLY_ON]).unwrap();
        assert_eq!(reply[..4], [MARK, FPGA_SUPPLY, 1, 1]);
        assert_eq!(chip.supply, [], "a running FPGA keeps its design");
    }

    #[test]
    fn off_and_on_again_waits_in_between_so_the_fpga_loads_anew() {
        use crate::fpga::OFF_MS;

        let (mut commands, mut chip) = firmware();
        commands.start(&mut chip);
        chip.supply.clear();
        let reply = send(&mut commands, &mut chip, &[MARK, FPGA_SUPPLY, SUPPLY_OFF_AND_ON]).unwrap();
        assert_eq!(reply[..4], [MARK, FPGA_SUPPLY, 1, 1]);
        assert_eq!(chip.supply, [Supply::Off, Supply::Wait(OFF_MS), Supply::On]);

        // from off, there is nothing to switch off first, and the wait stays
        send(&mut commands, &mut chip, &[MARK, FPGA_SUPPLY, SUPPLY_OFF]).unwrap();
        chip.supply.clear();
        send(&mut commands, &mut chip, &[MARK, FPGA_SUPPLY, SUPPLY_OFF_AND_ON]).unwrap();
        assert_eq!(chip.supply, [Supply::Wait(OFF_MS), Supply::On]);
    }

    #[test]
    fn a_supply_command_it_does_not_know_is_refused_and_changes_nothing() {
        let (mut commands, mut chip) = firmware();
        commands.start(&mut chip);
        chip.supply.clear();
        for command in [&[MARK, FPGA_SUPPLY][..], &[MARK, FPGA_SUPPLY, 3], &[MARK, FPGA_SUPPLY, 0xFF]] {
            let reply = send(&mut commands, &mut chip, command).unwrap();
            assert_eq!(reply[..4], [MARK, FPGA_SUPPLY, 0, 1], "{command:02x?}: refused, the supply still on");
        }
        assert_eq!(chip.supply, []);
    }

    #[test]
    fn the_ports_are_read_as_four_numbers() {
        let (mut commands, mut chip) = firmware();
        let reply = send(&mut commands, &mut chip, &[MARK, READ_PORTS]).unwrap();
        assert_eq!(reply[..4], [MARK, READ_PORTS, 1, 0]);
        assert_eq!(reply[4..8], 0x1122_3344u32.to_le_bytes());
        assert_eq!(reply[8..12], 0x5566_7788u32.to_le_bytes());
        assert_eq!(reply[12..16], 0x0020_0E00u32.to_le_bytes());
        assert_eq!(reply[16..20], 0x01C0_0000u32.to_le_bytes());
        assert!(reply[20..].iter().all(|&byte| byte == 0));
    }

    #[test]
    fn the_usb_3_registers_are_read_as_eight_numbers() {
        let (mut commands, mut chip) = firmware();
        let reply = send(&mut commands, &mut chip, &[MARK, READ_USB3]).unwrap();
        assert_eq!(reply[..4], [MARK, READ_USB3, 1, 0]);
        for index in 0..8u32 {
            let at = 4 + 4 * index as usize;
            assert_eq!(reply[at..at + 4], (0x1000 + index).to_le_bytes());
        }
        assert!(reply[36..].iter().all(|&byte| byte == 0));
    }

    #[test]
    fn a_try_of_the_usb_3_link_is_answered_first_and_read_afterwards() {
        use crate::usb3::{LINK_READY, TRIED};

        let (mut commands, mut chip) = firmware();
        let reply = send(&mut commands, &mut chip, &[MARK, READ_USB3_TRIAL]).unwrap();
        assert_eq!(reply[..4], [MARK, READ_USB3_TRIAL, 0, REFUSED_NOT_TRIED]);
        for wrong in [&[MARK, TRY_USB3][..], &[MARK, TRY_USB3, 0], &[MARK, TRY_USB3, USB3_TRIAL_MOST + 1]] {
            assert_eq!(send(&mut commands, &mut chip, wrong).unwrap()[..4], [MARK, TRY_USB3, 0, 1]);
        }
        assert_eq!(commands.take_usb3_trial(), None);

        let reply = send(&mut commands, &mut chip, &[MARK, TRY_USB3, 20]).unwrap();
        assert_eq!(reply[..4], [MARK, TRY_USB3, 1, 0], "answered before the device leaves USB 2");
        assert_eq!(commands.take_usb3_trial(), Some((2_000, 0)));
        send(&mut commands, &mut chip, &[MARK, TRY_USB3, 5, 3]).unwrap();
        assert_eq!(commands.take_usb3_trial(), Some((500, 3)), "away from USB 2 only");
        assert_eq!(
            send(&mut commands, &mut chip, &[MARK, TRY_USB3, 5, 8]).unwrap()[..4],
            [MARK, TRY_USB3, 0, 1]
        );
        assert_eq!(commands.take_usb3_trial(), None, "once");

        let mut trial = Trial::new();
        trial.ended = TRIED | LINK_READY;
        trial.note(20, 3);
        commands.usb3_tried(trial);
        let reply = send(&mut commands, &mut chip, &[MARK, READ_USB3_TRIAL]).unwrap();
        assert_eq!(reply[..6], [MARK, READ_USB3_TRIAL, 1, 0, TRIED | LINK_READY, 1]);
        assert_eq!(reply[16..19], [20, 3, 0]);
    }

    #[test]
    fn a_stream_test_is_taken_on_usb_3_only() {
        let (mut commands, mut chip) = firmware();
        let ask = |packets: u8, bursts: u32| {
            let mut command = vec![MARK, STREAM_TEST, packets, 0];
            command.extend_from_slice(&bursts.to_le_bytes());
            command
        };
        assert_eq!(
            send(&mut commands, &mut chip, &ask(16, 100)).unwrap()[..4],
            [MARK, STREAM_TEST, 0, REFUSED_WRONG_LINK]
        );
        commands.set_link(LINK_USB3);
        for bad in [ask(0, 100), ask(17, 100), ask(16, 0), vec![MARK, STREAM_TEST, 16]] {
            assert_eq!(send(&mut commands, &mut chip, &bad).unwrap()[..4], [MARK, STREAM_TEST, 0, 1]);
        }
        assert_eq!(commands.take_stream(), None);
        assert_eq!(send(&mut commands, &mut chip, &ask(16, 100)).unwrap()[..4], [MARK, STREAM_TEST, 1, 0]);
        assert_eq!(
            commands.take_stream(),
            Some(StreamTest { packets: 16, bursts: 100, relay: false, arm_tenths: 0 })
        );
        assert_eq!(commands.take_stream(), None, "once");
        let mut unknown = ask(16, 100);
        unknown[3] = 2;
        assert_eq!(send(&mut commands, &mut chip, &unknown).unwrap()[..4], [MARK, STREAM_TEST, 0, 1]);
    }

    #[test]
    fn a_frame_is_sent_to_the_fpga_with_its_free_bits_and_words() {
        let (mut commands, mut chip) = firmware();
        let frame = |words: &[u32], user: u32| {
            let mut command = vec![MARK, HSPI, HSPI_SEND, u8::try_from(words.len()).unwrap()];
            command.extend_from_slice(&user.to_le_bytes());
            for word in words {
                command.extend_from_slice(&word.to_le_bytes());
            }
            command
        };
        let refused = [MARK, HSPI, 0, REFUSED_HSPI_OFF];
        assert_eq!(
            send(&mut commands, &mut chip, &frame(&[1], 5)).unwrap()[..4],
            refused,
            "the block is off"
        );
        send(&mut commands, &mut chip, &[MARK, FPGA_SUPPLY, 1]).unwrap();
        send(&mut commands, &mut chip, &[MARK, HSPI, HSPI_START, 0x4B, 0x21]).unwrap();
        let reply =
            send(&mut commands, &mut chip, &frame(&[0x1122_3344, 7, 0xFFFF_FFFF], 0xFC00_0042)).unwrap();
        assert_eq!(reply[..9], [MARK, HSPI, 1, 0, 1, hspi::FLAG_SENT, 0, 0, 1]);
        assert_eq!(chip.link.sent, [(0x42, vec![0x1122_3344, 7, 0xFFFF_FFFF])], "the free bits are 26");
        let most = [9; hspi::MOST_PUT_WORDS];
        assert_eq!(send(&mut commands, &mut chip, &frame(&most, 1)).unwrap()[2], 1);
        let malformed = [MARK, HSPI, 0, 1];
        let mut short = frame(&[1, 2], 0);
        short.pop();
        for bad in [frame(&[], 0), short, vec![MARK, HSPI, HSPI_SEND, 1, 0, 0]] {
            assert_eq!(send(&mut commands, &mut chip, &bad).unwrap()[..4], malformed);
        }
        let mut too_many = frame(&most, 0);
        too_many[3] = 15;
        assert_eq!(send(&mut commands, &mut chip, &too_many).unwrap()[..4], malformed, "15 words do not fit");
        assert_eq!(chip.link.sent.len(), 2);

        // A long frame: put in pieces, then sent.
        let put = |at: u16, words: &[u32]| {
            let mut command = vec![MARK, HSPI, HSPI_PUT, u8::try_from(words.len()).unwrap()];
            command.extend_from_slice(&at.to_le_bytes());
            command.extend_from_slice(&[0, 0]);
            for word in words {
                command.extend_from_slice(&word.to_le_bytes());
            }
            command
        };
        let send_put = |user: u32, words: u16| {
            let mut command = vec![MARK, HSPI, HSPI_SEND_PUT, 0];
            command.extend_from_slice(&user.to_le_bytes());
            command.extend_from_slice(&words.to_le_bytes());
            command
        };
        let long: Vec<u32> = (0..256).map(|word| word * 3 + 1).collect();
        for (piece, words) in long.chunks(hspi::MOST_PUT_WORDS).enumerate() {
            let at = u16::try_from(piece * hspi::MOST_PUT_WORDS).unwrap();
            assert_eq!(send(&mut commands, &mut chip, &put(at, words)).unwrap()[2], 1);
        }
        assert_eq!(send(&mut commands, &mut chip, &send_put(9, 256)).unwrap()[..5], [MARK, HSPI, 1, 0, 1]);
        assert_eq!(chip.link.sent[2], (9, long.clone()));
        send(&mut commands, &mut chip, &send_put(10, 3)).unwrap();
        assert_eq!(chip.link.sent[3], (10, long[..3].to_vec()), "what was put stays");
        for bad in [
            put(250, &[0; 7]),
            put(0, &[]),
            send_put(0, 0),
            send_put(0, 257),
            vec![MARK, HSPI, HSPI_SEND_PUT, 0, 0],
        ] {
            assert_eq!(send(&mut commands, &mut chip, &bad).unwrap()[..4], malformed);
        }
        assert_eq!(
            send(&mut commands, &mut chip, &put(242, &[1; 14])).unwrap()[2],
            1,
            "up to the buffer's end"
        );

        // A design that takes no frame: the block is switched off and on, and stays on.
        chip.link.deaf = true;
        let starts = chip.link.starts;
        let reply = send(&mut commands, &mut chip, &frame(&[1], 0)).unwrap();
        assert_eq!((reply[2], reply[4], reply[9]), (1, 0, 1), "not done, reset");
        assert_eq!((chip.link.stops, chip.link.starts - starts), (1, 1));
        assert_eq!(chip.link.on, Some(Config { cfg: 0x4B, aux: 0x21 }));
        assert_eq!(send(&mut commands, &mut chip, &send_put(0, 1)).unwrap()[9], 1);
        chip.link.deaf = false;
        assert_eq!(send(&mut commands, &mut chip, &send_put(0, 1)).unwrap()[9], 0);

        send(&mut commands, &mut chip, &[MARK, HSPI, HSPI_STOP]).unwrap();
        let refused = [MARK, HSPI, 0, REFUSED_HSPI_OFF];
        assert_eq!(send(&mut commands, &mut chip, &put(0, &[1])).unwrap()[..4], refused);
        assert_eq!(send(&mut commands, &mut chip, &send_put(0, 1)).unwrap()[..4], refused);
    }

    #[test]
    fn a_relay_needs_the_hspi_block_on_with_both_buffers() {
        let (mut commands, mut chip) = firmware();
        let relay = |bursts: u32| {
            let mut command = vec![MARK, STREAM_TEST, 16, STREAM_RELAY];
            command.extend_from_slice(&bursts.to_le_bytes());
            command
        };
        commands.set_link(LINK_USB3);
        let refused = [MARK, STREAM_TEST, 0, REFUSED_HSPI_OFF];
        assert_eq!(send(&mut commands, &mut chip, &relay(4)).unwrap()[..4], refused, "the block is off");
        send(&mut commands, &mut chip, &[MARK, FPGA_SUPPLY, 1]).unwrap();
        send(&mut commands, &mut chip, &[MARK, HSPI, HSPI_START, 0x0B, 0x21]).unwrap();
        assert_eq!(send(&mut commands, &mut chip, &relay(4)).unwrap()[..4], refused, "one buffer only");
        send(&mut commands, &mut chip, &[MARK, HSPI, HSPI_START, 0x4B, 0x21]).unwrap();
        assert_eq!(send(&mut commands, &mut chip, &relay(4)).unwrap()[..4], [MARK, STREAM_TEST, 1, 0]);
        assert_eq!(
            commands.take_stream(),
            Some(StreamTest { packets: 16, bursts: 4, relay: true, arm_tenths: 0 })
        );
    }

    #[test]
    fn a_relay_of_no_bursts_runs_until_stopped_and_a_pattern_needs_a_count() {
        let (mut commands, mut chip) = firmware();
        let ask = |packets: u8, what: u8, bursts: u32| {
            let mut command = vec![MARK, STREAM_TEST, packets, what];
            command.extend_from_slice(&bursts.to_le_bytes());
            command
        };
        commands.set_link(LINK_USB3);
        // the block off: refused as any relay is, not as malformed
        assert_eq!(
            send(&mut commands, &mut chip, &ask(4, STREAM_RELAY, 0)).unwrap()[..4],
            [MARK, STREAM_TEST, 0, REFUSED_HSPI_OFF]
        );
        send(&mut commands, &mut chip, &[MARK, FPGA_SUPPLY, 1]).unwrap();
        send(&mut commands, &mut chip, &[MARK, HSPI, HSPI_START, 0x4B, 0x21]).unwrap();
        for packets in [1, 4, 16] {
            assert_eq!(
                send(&mut commands, &mut chip, &ask(packets, STREAM_RELAY, 0)).unwrap()[..4],
                [MARK, STREAM_TEST, 1, 0]
            );
            assert_eq!(
                commands.take_stream(),
                Some(StreamTest { packets, bursts: 0, relay: true, arm_tenths: 0 })
            );
        }
        assert_eq!(
            send(&mut commands, &mut chip, &ask(4, STREAM_PATTERN, 0)).unwrap()[..4],
            [MARK, STREAM_TEST, 0, 1],
            "a test pattern has a count"
        );
        assert_eq!(commands.take_stream(), None);
        // after a relay the next command is taken as ever: a counted relay, then describe
        assert_eq!(
            send(&mut commands, &mut chip, &ask(4, STREAM_RELAY, 16)).unwrap()[..4],
            [MARK, STREAM_TEST, 1, 0]
        );
        assert_eq!(
            commands.take_stream(),
            Some(StreamTest { packets: 4, bursts: 16, relay: true, arm_tenths: 0 })
        );
        let reply = send(&mut commands, &mut chip, &[MARK, DESCRIBE]).unwrap();
        assert_eq!(reply[12] & CAN_RELAY_UNTIL_STOPPED, CAN_RELAY_UNTIL_STOPPED);
    }

    #[test]
    fn a_survey_is_asked_for_with_its_numbers() {
        let (mut commands, mut chip) = firmware();
        let reply =
            send(&mut commands, &mut chip, &[MARK, TRY_USB3, 4, MODE_SURVEY, 12, 3, 0x40, 0x02]).unwrap();
        assert_eq!(reply[..4], [MARK, TRY_USB3, 1, 0]);
        assert_eq!(commands.take_usb3_trial(), Some((400, MODE_SURVEY)));
        assert_eq!(commands.usb3_survey(), Survey { starts: 12, on_ms: 400, off_ms: 300, link_cfg: 0x0240 });
    }

    #[test]
    fn on_usb_3_only_leaving_is_taken_and_on_usb_2_everything_but() {
        use crate::usb3::{MODE_LEAVE, MODE_STAY};

        let (mut commands, mut chip) = firmware();
        let refused = [MARK, TRY_USB3, 0, REFUSED_WRONG_LINK];
        assert_eq!(send(&mut commands, &mut chip, &[MARK, TRY_USB3, 1, MODE_LEAVE]).unwrap()[..4], refused);
        assert_eq!(
            send(&mut commands, &mut chip, &[MARK, TRY_USB3, 1, MODE_STAY]).unwrap()[..4],
            [MARK, TRY_USB3, 1, 0]
        );
        assert_eq!(commands.take_usb3_trial(), Some((100, MODE_STAY)));

        commands.set_link(LINK_USB3);
        assert_eq!(send(&mut commands, &mut chip, &[MARK, DESCRIBE]).unwrap()[9], LINK_USB3);
        assert_eq!(send(&mut commands, &mut chip, &[MARK, TRY_USB3, 1, MODE_STAY]).unwrap()[..4], refused);
        assert_eq!(send(&mut commands, &mut chip, &[MARK, TRY_USB3, 20]).unwrap()[..4], refused);
        let mut load = vec![MARK, LOAD, 0, 0];
        load.extend_from_slice(&1000u32.to_le_bytes());
        assert_eq!(send(&mut commands, &mut chip, &load).unwrap()[..4], [MARK, LOAD, 0, REFUSED_WRONG_LINK]);
        assert_eq!(commands.take_usb3_trial(), None);
        assert_eq!(commands.take_load(), None);
        assert_eq!(
            send(&mut commands, &mut chip, &[MARK, TRY_USB3, 1, MODE_LEAVE]).unwrap()[..4],
            [MARK, TRY_USB3, 1, 0]
        );
        assert_eq!(commands.take_usb3_trial(), Some((100, MODE_LEAVE)));
    }

    #[test]
    fn a_line_is_pulled_and_a_line_towards_the_fpga_is_driven() {
        use crate::lines::{Mode, Port};

        let (mut commands, mut chip) = firmware();
        commands.start(&mut chip);
        let reply = send(&mut commands, &mut chip, &[MARK, SET_LINE, 1, 5, 2]).unwrap();
        assert_eq!(reply[..4], [MARK, SET_LINE, 1, 0]);
        let reply = send(&mut commands, &mut chip, &[MARK, SET_LINE, 0, 9, 4]).unwrap();
        assert_eq!(reply[..4], [MARK, SET_LINE, 1, 0]);
        assert_eq!(
            chip.lines,
            [
                Setting { port: Port::B, pin: 5, mode: Mode::PullUp },
                Setting { port: Port::A, pin: 9, mode: Mode::DriveHigh }
            ]
        );
    }

    #[test]
    fn a_line_that_may_not_be_set_is_refused_with_the_reason() {
        let (mut commands, mut chip) = firmware();
        // the supply is still off: nothing is driven
        let reply = send(&mut commands, &mut chip, &[MARK, SET_LINE, 0, 9, 4]).unwrap();
        assert_eq!(reply[..4], [MARK, SET_LINE, 0, Refusal::SupplyOff as u8]);
        commands.start(&mut chip);
        for (command, reason) in [
            (&[MARK, SET_LINE][..], Refusal::Malformed),
            (&[MARK, SET_LINE, 0, 9], Refusal::Malformed),
            (&[MARK, SET_LINE, 2, 9, 1], Refusal::Malformed),
            (&[MARK, SET_LINE, 0, 9, 9], Refusal::Malformed),
            (&[MARK, SET_LINE, 0, 13, 2], Refusal::NotALine), // the download pin
            (&[MARK, SET_LINE, 1, 24, 3], Refusal::NotALine), // the supply's switch
            (&[MARK, SET_LINE, 0, 18, 4], Refusal::NotALine), // a line the FPGA drives
            (&[MARK, SET_LINE, 1, 0, 4], Refusal::NotALine),  // a data line
        ] {
            let reply = send(&mut commands, &mut chip, command).unwrap();
            assert_eq!(reply[..4], [MARK, SET_LINE, 0, reason as u8], "{command:02x?}");
        }
        assert_eq!(chip.lines, []);
    }

    #[test]
    fn the_flash_is_asked_sent_to_sleep_and_woken_only_while_the_fpga_is_off() {
        let (mut commands, mut chip) = firmware();
        // the supply is off before the firmware starts it
        let reply = send(&mut commands, &mut chip, &[MARK, FLASH, FLASH_ID]).unwrap();
        assert_eq!(reply[..7], [MARK, FLASH, 1, 0, 0x85, 0x20, 0x18]);
        let reply = send(&mut commands, &mut chip, &[MARK, FLASH, FLASH_SLEEP]).unwrap();
        assert_eq!(reply[..7], [MARK, FLASH, 1, 0, 0xFF, 0xFF, 0xFF], "asleep, it gives no ID");
        let reply = send(&mut commands, &mut chip, &[MARK, FLASH, FLASH_WAKE]).unwrap();
        assert_eq!(reply[..7], [MARK, FLASH, 1, 0, 0x85, 0x20, 0x18]);
        assert_eq!(chip.flash, [vec![0x9F], vec![0xB9], vec![0x9F], vec![0xAB], vec![0x9F]]);

        commands.start(&mut chip);
        chip.flash.clear();
        for what in [FLASH_ID, FLASH_SLEEP, FLASH_WAKE] {
            let reply = send(&mut commands, &mut chip, &[MARK, FLASH, what]).unwrap();
            assert_eq!(reply[..4], [MARK, FLASH, 0, REFUSED_SUPPLY_ON]);
        }
        let reply = send(&mut commands, &mut chip, &[MARK, FLASH, 3]).unwrap();
        assert_eq!(reply[..4], [MARK, FLASH, 0, 1]);
        let reply = send(&mut commands, &mut chip, &[MARK, FLASH]).unwrap();
        assert_eq!(reply[..4], [MARK, FLASH, 0, 1]);
        assert_eq!(chip.flash, Vec::<Vec<u8>>::new(), "nothing reached the flash");
    }

    #[test]
    fn listening_takes_the_supply_off_and_on_and_reports_what_was_heard() {
        use crate::fpga::OFF_MS;

        let (mut commands, mut chip) = firmware();
        commands.start(&mut chip);
        chip.supply.clear();
        let reply = send(&mut commands, &mut chip, &[MARK, LISTEN]).unwrap();
        assert_eq!(chip.supply, [Supply::Off, Supply::Wait(OFF_MS), Supply::On]);
        assert_eq!(reply[..10], [MARK, LISTEN, 1, 0, 1, 128, 8, 1, 2, 0]);
        assert_eq!(reply[12..16], 0x0058_0000u32.to_le_bytes());
        assert_eq!(reply[16..20], 0x0001_0203u32.to_le_bytes());
        assert_eq!(reply[20..24], 0x0405_0607u32.to_le_bytes());
        assert_eq!(reply[24..40], [0x0B, 0, 0, 0, 0xFF, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        assert_eq!(reply[40..56], [0xFF; 16]);
        assert_eq!(reply[56..64], [0x0D, 0, 0, 0, 0, 0, 0, 0]);
        // the supply is on afterwards, and the firmware knows it
        assert_eq!(send(&mut commands, &mut chip, &[MARK, DESCRIBE]).unwrap()[11], 1);
    }

    #[test]
    fn a_load_is_handed_to_the_chip_and_answered_when_it_is_over() {
        let (mut commands, mut chip) = firmware();
        commands.start(&mut chip);
        assert_eq!(commands.take_load(), None);
        let mut command = vec![MARK, LOAD, load::KEEP_COUNTER, 0];
        command.extend_from_slice(&763_724u32.to_le_bytes());
        assert_eq!(send(&mut commands, &mut chip, &command), None, "the reply comes after the image");
        assert_eq!(commands.take_load(), Some(Request { bytes: 763_724, flags: load::KEEP_COUNTER }));
        assert_eq!(commands.take_load(), None, "once");

        let outcome =
            Outcome { ended: load::ENDED_RELEASED, received: 763_724, sent: 763_800, ..Outcome::default() };
        let mut reply = [0xEE; REPLY_BYTES];
        commands.load_done(&outcome, &mut reply);
        assert_eq!(reply[..5], [MARK, LOAD, 1, 0, load::ENDED_RELEASED]);
        assert_eq!(reply[8..12], 763_724u32.to_le_bytes());
        assert_eq!(send(&mut commands, &mut chip, &[MARK, DESCRIBE]).unwrap()[11], 1, "the supply is on");

        // The flash was left asleep: it is woken before the FPGA next gets its supply, once.
        chip.flash.clear();
        chip.supply.clear();
        for _ in 0..2 {
            send(&mut commands, &mut chip, &[MARK, FPGA_SUPPLY, 2]).unwrap();
        }
        assert_eq!(chip.flash, [vec![0xAB]]);
        assert_eq!(
            chip.supply[..4],
            [Supply::Off, Supply::Wait(crate::fpga::OFF_MS), Supply::Wait(1), Supply::On]
        );
    }

    #[test]
    fn a_load_of_no_length_or_more_than_the_flash_holds_is_refused_at_once() {
        let (mut commands, mut chip) = firmware();
        for bytes in [0u32, load::MOST_BYTES + 1] {
            let mut command = vec![MARK, LOAD, 0, 0];
            command.extend_from_slice(&bytes.to_le_bytes());
            assert_eq!(send(&mut commands, &mut chip, &command).unwrap()[..4], [MARK, LOAD, 0, 1]);
        }
        assert_eq!(send(&mut commands, &mut chip, &[MARK, LOAD, 0]).unwrap()[..4], [MARK, LOAD, 0, 1]);
        assert_eq!(commands.take_load(), None);
    }

    /// The firmware started, so the FPGA has its supply, and the HSPI block switched on.
    fn linked() -> (Commands, Chip) {
        let (mut commands, mut chip) = firmware();
        commands.start(&mut chip);
        let reply = send(&mut commands, &mut chip, &[MARK, HSPI, HSPI_START, 0x0B, 0x21]).unwrap();
        assert_eq!(reply[..4], [MARK, HSPI, 1, 0]);
        (commands, chip)
    }

    #[test]
    fn the_link_is_switched_on_with_the_hosts_two_bytes_and_off_again() {
        let (mut commands, mut chip) = firmware();
        commands.start(&mut chip);
        // off, the registers read as after a reset
        let reply = send(&mut commands, &mut chip, &[MARK, HSPI, HSPI_READ]).unwrap();
        assert_eq!(reply[..8], [MARK, HSPI, 1, 0, 0x82, 0x18, 0, 0]);
        assert_eq!(chip.link.starts, 0, "reading switches nothing");

        // reserved bits of the two bytes are not written
        let reply = send(&mut commands, &mut chip, &[MARK, HSPI, HSPI_START, 0x1B, 0xE1]).unwrap();
        assert_eq!(chip.link.on, Some(Config { cfg: 0x0B, aux: 0x21 }));
        assert_eq!(
            reply[..8],
            [MARK, HSPI, 1, 0, 0x0B, 0x03, 0, 0x21],
            "the reply is the registers afterwards"
        );
        assert_eq!(reply[8..16], [0x00, 0x80, 0x02, 0x20, 0x40, 0x90, 0x02, 0x20], "the two buffers");

        let reply = send(&mut commands, &mut chip, &[MARK, HSPI, HSPI_STOP]).unwrap();
        assert_eq!(reply[..6], [MARK, HSPI, 1, 0, 0x82, 0x18]);
        assert_eq!((chip.link.on, chip.link.starts, chip.link.stops), (None, 1, 1));
        // off twice is off
        send(&mut commands, &mut chip, &[MARK, HSPI, HSPI_STOP]).unwrap();
        assert_eq!(chip.link.stops, 1);
    }

    #[test]
    fn the_link_is_not_switched_on_into_an_fpga_without_supply() {
        let (mut commands, mut chip) = firmware();
        let reply = send(&mut commands, &mut chip, &[MARK, HSPI, HSPI_START, 0x0B, 0x21]).unwrap();
        assert_eq!(reply[..4], [MARK, HSPI, 0, REFUSED_SUPPLY_OFF]);
        assert_eq!(chip.link.starts, 0);
    }

    #[test]
    fn the_link_goes_off_before_the_fpga_loses_its_supply() {
        for command in [
            &[MARK, FPGA_SUPPLY, SUPPLY_OFF][..],
            &[MARK, FPGA_SUPPLY, SUPPLY_OFF_AND_ON],
            &[MARK, LISTEN],
            &[MARK, LOAD, 0, 0, 0, 0x10, 0, 0],
        ] {
            let (mut commands, mut chip) = linked();
            chip.supply.clear();
            send(&mut commands, &mut chip, command);
            assert_eq!((chip.link.on, chip.link.stops), (None, 1), "{command:02x?}");
            // and it stays off: frames are refused until it is switched on anew
            let reply = send(&mut commands, &mut chip, &[MARK, HSPI, HSPI_FRAMES, 1, 0, 0, 10]).unwrap();
            assert_eq!(reply[..4], [MARK, HSPI, 0, REFUSED_HSPI_OFF], "{command:02x?}");
        }
        // switching the supply on when it is on leaves the link alone
        let (mut commands, mut chip) = linked();
        send(&mut commands, &mut chip, &[MARK, FPGA_SUPPLY, SUPPLY_ON]).unwrap();
        assert_eq!(chip.link.stops, 0);
    }

    #[test]
    fn frames_are_taken_checked_and_counted() {
        let (mut commands, mut chip) = linked();
        let reply = send(&mut commands, &mut chip, &[MARK, HSPI, HSPI_FRAMES, 20, 0, 1, 10]).unwrap();
        assert_eq!(reply[..4], [MARK, HSPI, 1, 0]);
        // asked, arrived, good, then nothing wrong and no timeout
        assert_eq!(reply[4..13], [20, 20, 20, 0, 0, 0, 0, 0, 0]);
        assert_eq!(reply[20..28], [0, 0, 0, 0, 19, 0, 0, 0], "the counts of the first and the last frame");
        assert_eq!(reply[28], hspi::NONE);
        assert_eq!(chip.link.credits, 20);

        // the next command goes on where this one ended, and a wrong word is named
        chip.link.wrong_word = Some((21, 0x00FF));
        let reply = send(&mut commands, &mut chip, &[MARK, HSPI, HSPI_FRAMES, 3, 0, 1, 10]).unwrap();
        assert_eq!(reply[4..13], [3, 3, 2, 0, 0, 0, 1, 0, 0]);
        assert_eq!(reply[28..32], [1, hspi::WRONG_WORD, 0xFF, 0x00], "frame 1 of the three, word 255");
        assert_eq!(reply[32..40], [0xFF, 0x01, 21, 0, 0xFF, 0x00, 21, 0], "read, and expected");

        // a frame that does not come
        chip.link.silent_at = Some(24);
        let reply = send(&mut commands, &mut chip, &[MARK, HSPI, HSPI_FRAMES, 5, 0, 1, 10]).unwrap();
        assert_eq!(reply[4..7], [5, 1, 1]);
        assert_eq!(reply[12], 1, "timed out");
    }

    #[test]
    fn frames_are_taken_back_to_back() {
        let (mut commands, mut chip) = linked();
        let reply = send(&mut commands, &mut chip, &[MARK, HSPI, HSPI_BURST, 200, 5]).unwrap();
        assert_eq!(reply[..4], [MARK, HSPI, 1, 0]);
        assert_eq!(reply[4..13], [200, 200, 200, 0, 0, 0, 0, 0, 0]);
        assert_eq!(reply[20..28], [0, 0, 0, 0, 199, 0, 0, 0]);
        assert_eq!(reply[40..44], (200u32 * 700).to_le_bytes(), "from the first credit to the last frame");
        for command in [
            &[MARK, HSPI, HSPI_BURST, 0, 5][..],
            &[MARK, HSPI, HSPI_BURST, 10, 0],
            &[MARK, HSPI, HSPI_BURST, 10, 101],
            &[MARK, HSPI, HSPI_BURST, 10],
        ] {
            assert_eq!(send(&mut commands, &mut chip, command).unwrap()[..4], [MARK, HSPI, 0, 1]);
        }
        send(&mut commands, &mut chip, &[MARK, HSPI, HSPI_STOP]).unwrap();
        let reply = send(&mut commands, &mut chip, &[MARK, HSPI, HSPI_BURST, 10, 5]).unwrap();
        assert_eq!(reply[..4], [MARK, HSPI, 0, REFUSED_HSPI_OFF]);
    }

    #[test]
    fn a_request_for_frames_that_makes_no_sense_is_refused() {
        let (mut commands, mut chip) = linked();
        for command in [
            &[MARK, HSPI, HSPI_FRAMES][..],
            &[MARK, HSPI, HSPI_FRAMES, 0, 0, 1, 10],
            &[MARK, HSPI, HSPI_FRAMES, 1, 1, 4, 10],
            &[MARK, HSPI, HSPI_FRAMES, 1, 0, 1, 0],
            &[MARK, HSPI, HSPI_FRAMES, 1, 0, 1, 101],
            &[MARK, HSPI],
            &[MARK, HSPI, 6],
            &[MARK, HSPI, HSPI_START, 0x0B],
        ] {
            let reply = send(&mut commands, &mut chip, command).unwrap();
            assert_eq!(reply[..4], [MARK, HSPI, 0, 1], "{command:02x?}");
        }
        assert_eq!(chip.link.credits, 0);
    }

    #[test]
    fn a_receive_buffer_is_read_in_pieces_and_not_past_its_end() {
        let (mut commands, mut chip) = linked();
        send(&mut commands, &mut chip, &[MARK, HSPI, HSPI_FRAMES, 1, 0, 1, 10]).unwrap();
        let reply = send(&mut commands, &mut chip, &[MARK, HSPI, HSPI_BUFFER, 0, 8, 0]).unwrap();
        assert_eq!(reply[..8], [MARK, HSPI, 1, 0, 0, 0, 8, 0]);
        assert_eq!(reply[8..20], [2, 0, 0, 0, 3, 0, 0, 0, 4, 0, 0, 0], "words 2, 3 and 4 of frame 0");
        // the last 56 bytes, which nothing has written
        let reply = send(&mut commands, &mut chip, &[MARK, HSPI, HSPI_BUFFER, 1, 0xD8, 0x0F]).unwrap();
        assert_eq!(reply[8..], [0xEE; 56]);
        for command in [
            &[MARK, HSPI, HSPI_BUFFER, 1, 0xD9, 0x0F][..],
            &[MARK, HSPI, HSPI_BUFFER, 2, 0, 0],
            &[MARK, HSPI, HSPI_BUFFER, 0, 0],
        ] {
            assert_eq!(send(&mut commands, &mut chip, command).unwrap()[..4], [MARK, HSPI, 0, 1]);
        }
    }

    #[test]
    fn a_register_is_written_only_if_it_is_harmless_and_the_link_is_on() {
        let (mut commands, mut chip) = linked();
        // the control register, without the bit that would send a frame
        let reply = send(&mut commands, &mut chip, &[MARK, HSPI, HSPI_WRITE, 0x01, 0xFF, 0, 0, 0]).unwrap();
        assert_eq!(reply[..4], [MARK, HSPI, 1, 0]);
        send(&mut commands, &mut chip, &[MARK, HSPI, HSPI_WRITE, 0x2B, 0x05, 0, 0, 0]).unwrap();
        assert_eq!(chip.link.written, [(Register::Ctrl, 0x1B), (Register::RxSc, 0x05)]);
        // interrupt enables, a buffer's address, the send side, and a command cut short
        for command in [
            &[MARK, HSPI, HSPI_WRITE, 0x02, 0x0F, 0, 0, 0][..],
            &[MARK, HSPI, HSPI_WRITE, 0x0C, 0, 0, 0, 0x20],
            &[MARK, HSPI, HSPI_WRITE, 0x04, 0, 0, 0, 0x20],
            &[MARK, HSPI, HSPI_WRITE, 0x01, 0xFF],
        ] {
            assert_eq!(send(&mut commands, &mut chip, command).unwrap()[..4], [MARK, HSPI, 0, 1]);
        }
        assert_eq!(chip.link.written.len(), 2);

        send(&mut commands, &mut chip, &[MARK, HSPI, HSPI_STOP]).unwrap();
        let reply = send(&mut commands, &mut chip, &[MARK, HSPI, HSPI_WRITE, 0x01, 0x03, 0, 0, 0]).unwrap();
        assert_eq!(reply[..4], [MARK, HSPI, 0, REFUSED_HSPI_OFF], "a write does not switch the block on");
        assert_eq!(chip.link.written.len(), 2);
    }

    #[test]
    fn what_is_not_a_command_of_ours_gets_no_reply() {
        let (mut commands, mut chip) = firmware();
        for command in [
            &[][..],
            &[MARK],
            &[0x0B, VERSION],
            &[0x00, 0x00, 0x00, 0x00],
            // FNIRSI's identification: flush and the model name
            &[MARK, 0x0B, 0, 0],
            &[MARK, 0x10, 0, 0],
            // FNIRSI's status light, and the bootloader's commands
            &[MARK, 0x87, 1, 0],
            &[MARK, 0xC0],
            &[MARK, 0xC1, 0, 0, 0, 0x10, 0, 0, 0, 0, 0, 0],
            &[MARK, 0xC4, 2, 1, 0, 0, 0, 0, 0, 0, 0, 0],
            &[MARK, 0xC5, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
            &[MARK, 0xFF],
        ] {
            assert_eq!(send(&mut commands, &mut chip, command), None, "{command:02x?}");
        }
        assert_eq!((chip.resets, chip.reset_keep), (0, 0));
        assert_eq!(chip.supply, []);
    }
}
