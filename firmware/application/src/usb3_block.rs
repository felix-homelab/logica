//! The CH569's USB 3 block, as far as a first try of the link needs it: switching it on and
//! off, and doing what the link asks of firmware while it trains. Polled; the block's two
//! interrupts stay off in the interrupt controller.
//!
//! WCH does not document the block. Where the registers are, what is written to start and
//! stop it and what each flag asks for are the facts collected in `firmware/usb3-research.md`
//! (sections 1 and 3) from Apache-2.0 and MIT example code; the code is written new from that
//! note. Nothing answers on any endpoint: this is the link only.
//!
//! The stream endpoint sends a test pattern, or relays the frames that come from the FPGA
//! over the HSPI block: the block writes each frame's payload into the next 1,024 bytes of a
//! ring in RAMX, and the endpoint sends its bursts out of the same ring, so that nothing is
//! copied. The FPGA sends a frame for every credit; a credit is given only when the block
//! has been pointed at the frame's place and that place is free.

use core::ptr::{read_volatile, write_volatile};
use logica_dla_firmware::stall::{Look, NUDGE_MS, Patience};

use logica_dla_bootloader::usb::{COMMAND_ENDPOINT, REPLY_ENDPOINT};
use logica_dla_firmware::commands::{DuringRelay, REPLY_BYTES, during_relay, refuse_relaying};
use logica_dla_firmware::events::{Aside, Event, LOOK_US, Late, TRANSACTION, moved};
use logica_dla_firmware::hspi::{SC_NUMBER, SC_TOGGLE};
use logica_dla_firmware::link::{Host, Seen};
use logica_dla_firmware::ring::Ring;
use logica_dla_firmware::serial::Answer;
use logica_dla_firmware::usb3::{
    ADDRESSED, CONFIGURED, DESCRIPTOR_EVENT, EVENTS_CROSSED, EVENTS_LATE, HOST_PRESENT, LINK_DISABLED,
    LINK_READY, RECORD_LAST, RECORD_SURVEY, REQUEST_EVENT, SET_UP, STAGE_DATA_OUT, STAGE_IN_TAKEN,
    STAGE_STATUS, STAGE_UNEXPECTED, START_ADDRESSED, START_READY, START_RECOVERY, START_RESET, START_SET_UP,
    STAYED_BUSY, STREAM_AWAY_TICKS, STREAM_BUSY_TICKS, STREAM_ENDED, STREAM_GIVEN_UP, STREAM_MISCOUNTED,
    STREAM_NUDGED, STREAM_RESET, STREAM_STARVED, STREAM_TROUBLE, STREAM_UNSETTLED, StreamTest, Survey, TRIED,
    Trial, USB_STATUS_EVENT,
};
use logica_dla_firmware::usb3_control::{BULK_BYTES, Control, EP0_BYTES, STREAM_ENDPOINT, control};

use crate::ch569::{Reg, TICKS_PER_MS, feed_watchdog, now, relay, ticks_since, wait_ms};

const fn register(offset: usize) -> Reg<u32> {
    Reg::at(0x4000_8000 + offset)
}

const LINK_CFG: Reg<u32> = register(0x00);
const LINK_CTRL: Reg<u32> = register(0x04);
const LINK_INT_CTRL: Reg<u32> = register(0x08);
const LINK_INT_FLAG: Reg<u32> = register(0x0C);
const LINK_STATUS: Reg<u32> = register(0x10);
const USB_CONTROL: Reg<u32> = register(0x20);
const USB_STATUS: Reg<u32> = register(0x24);
const USB_FC_CTRL: Reg<u32> = register(0x44);
const LMP_TX_DATA0: Reg<u32> = register(0x48);
const LMP_TX_DATA1: Reg<u32> = register(0x4C);
const LMP_TX_DATA2: Reg<u32> = register(0x50);
const LMP_RX_DATA0: Reg<u32> = register(0x58);
const UEP_CFG: Reg<u32> = register(0x70);
const UEP0_DMA: Reg<u32> = register(0x74);
const UEP0_RX_CTRL: Reg<u32> = register(0x78);
const UEP0_TX_CTRL: Reg<u32> = register(0x7C);
const UEP1_TX_DMA: Reg<u32> = register(0x80);
const UEP1_TX_CTRL: Reg<u32> = register(0x8C);
// Endpoint 2 has its receive buffer's register before its send buffer's, unlike the others.
const UEP2_RX_DMA: Reg<u32> = register(0x90);
const UEP2_TX_DMA: Reg<u32> = register(0x94);
const UEP2_RX_CTRL: Reg<u32> = register(0x98);
const UEP2_TX_CTRL: Reg<u32> = register(0x9C);

/// The buffer of endpoint 0 in RAMX, 512 bytes between the USB 2 buffers and the loader's
/// ring, for both directions.
const EP0_BUFFER: u32 = 0x2002_0800;

/// Endpoint 0's control registers take whole values: acknowledge one packet, send one packet
/// (its length is added), stall.
const EP0_TAKE_ONE: u32 = 0x0401_0000;
const EP0_SEND_ONE: u32 = 0x1401_0000;
const EP0_STALL: u32 = 0x0801_0000;
/// "Ready" for endpoint 0: the host may go on with the request.
const EP0_READY: u32 = 0x41;
/// The reply's length as the register takes it.
#[allow(clippy::cast_possible_truncation)]
const REPLY_PACKET: u32 = REPLY_BYTES as u32;
const EP0_IS_SETUP: u32 = 1 << 30;
const EP0_IS_STATUS: u32 = 1 << 29;

/// The command endpoint's buffer, one 1,024-byte packet, and the reply's, in RAMX beside the
/// others.
const COMMAND_BUFFER: u32 = 0x2002_0400;
const REPLY_BUFFER: u32 = 0x2002_0A00;
/// The part of an endpoint's control register that holds its sequence number: kept when the
/// rest is cleared.
const SEQUENCE: u32 = 0x03E0_0000;
/// The sequence number in an endpoint's control register.
#[inline(always)]
fn sequence(control: u32) -> u32 {
    (control & SEQUENCE) >> 21
}
const BULK_TAKE_ONE: u32 = (1 << 26) | (1 << 16);
/// One packet to send; its length is added.
const BULK_SEND_ONE: u32 = (1 << 28) | (1 << 26) | (1 << 16);
/// "Ready" for one packet on endpoint 2, out and in.
const COMMAND_READY: u32 = 0x49;
const REPLY_READY: u32 = 0x4B;

/// Lets the host send one command. With `tell` the host is told so; at the start it is not,
/// since it has not been turned away yet. Gives the sequence number the endpoint is armed with.
fn take_command(tell: bool) -> u32 {
    UEP2_RX_DMA.write(COMMAND_BUFFER);
    let kept = UEP2_RX_CTRL.read() & SEQUENCE;
    UEP2_RX_CTRL.write(kept | BULK_TAKE_ONE);
    if tell {
        USB_FC_CTRL.write(COMMAND_READY);
    }
    sequence(kept)
}

/// The packet that waits on the command endpoint.
fn command_packet() -> &'static [u8] {
    let length = ((UEP2_RX_CTRL.read() & 0xFFFF) as usize).min(BULK_BYTES);
    // SAFETY: RAMX set aside for the command; the block writes it only while the endpoint is
    // armed, which it is not once a packet has come, until the command is handled.
    unsafe { core::slice::from_raw_parts(COMMAND_BUFFER as *const u8, length) }
}

/// Acknowledges an endpoint's event. A handler first makes the endpoint quiet, then calls
/// this, and only then arms the endpoint again: an event that follows the arming is then
/// neither wiped by this write nor is the one being handled reported a second time.
///
/// Another endpoint's event can come at any moment, and the write would wipe that one: so it is
/// made only while the register names `event`. Returns whether `event` may be reported again
/// (`events.rs`).
#[inline(always)]
fn acknowledge(event: Event) -> bool {
    let before = USB_STATUS.read();
    if event.is_named_by(before) {
        USB_STATUS.write(TRANSACTION);
    }
    event.may_repeat(before, USB_STATUS.read())
}

/// What the control endpoint remembers between the stages of a request.
#[derive(Default)]
struct Ep0 {
    configuration: u8,
    /// An address the host has set, taken over when the request is finished.
    pending_address: Option<u8>,
    stage: Stage,
    /// The host started the stream's endpoint again; a running stream ends.
    stream_reset: bool,
    /// The host started the command's or the reply's endpoint again.
    commands_reset: bool,
    /// What the host has done to set the device up.
    host: Host,
}

impl Ep0 {
    /// The host reset the link: it starts from the beginning.
    fn reset(&mut self) {
        *self = Self::default();
        self.host.reset();
    }
}

/// What the control endpoint waits for.
#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum Stage {
    #[default]
    Idle,
    /// The host is to take the data that is armed.
    DataIn,
    /// The host is to send data.
    DataOut,
    /// The host is to end the request.
    Status,
}

/// Handles one event on endpoint 0 (`usb3-research.md`, section 4). Every answer is one
/// packet: nothing this device says is longer than 512 bytes.
fn endpoint0(state: &mut Ep0, in_taken: bool, bulk: bool, trial: &mut Trial, ms: u32) {
    if in_taken {
        if state.stage != Stage::DataIn {
            acknowledge(Event::CONTROL_IN);
            trial.note_last(STAGE_UNEXPECTED, ms);
            return;
        }
        UEP0_TX_CTRL.write(0);
        acknowledge(Event::CONTROL_IN);
        state.stage = Stage::Status;
        trial.note_last(STAGE_IN_TAKEN, ms);
        // the data has gone: take the host's status stage
        USB_FC_CTRL.write(EP0_READY);
        UEP0_RX_CTRL.write(EP0_TAKE_ONE);
        UEP0_TX_CTRL.write(EP0_SEND_ONE);
        return;
    }
    let event = UEP0_RX_CTRL.read();
    if event & EP0_IS_SETUP != 0 {
        let mut setup = [0u8; 8];
        for (index, byte) in setup.iter_mut().enumerate() {
            // SAFETY: the endpoint's buffer, which the block has filled.
            *byte = unsafe { read_volatile((EP0_BUFFER as *const u8).add(index)) };
        }
        UEP0_RX_CTRL.write(0);
        acknowledge(Event::CONTROL_OUT);
        state.host.request(&setup);
        let kind = if setup[0] & 0x60 == 0 && setup[1] == 6 {
            REQUEST_EVENT | DESCRIPTOR_EVENT | (setup[3] & 0x3F)
        } else {
            REQUEST_EVENT | (setup[1] & 0x3F)
        };
        trial.note_last(kind, ms);
        state.stage = Stage::Status;
        let answer = match crate::serial().usb3(&setup) {
            Answer::Data(data) => Control::Data(data),
            Answer::Stall => Control::Stall,
            Answer::Other => control(&setup, state.configuration),
        };
        match answer {
            Control::Data(data) => {
                let data = &data[..data.len().min(EP0_BYTES)];
                for (index, &byte) in data.iter().enumerate() {
                    // SAFETY: at most 512 bytes into the 512-byte buffer.
                    unsafe { write_volatile((EP0_BUFFER as *mut u8).add(index), byte) };
                }
                state.stage = Stage::DataIn;
                USB_FC_CTRL.write(EP0_READY);
                UEP0_TX_CTRL.write(EP0_SEND_ONE | u32::try_from(data.len()).unwrap_or(0));
                return;
            }
            Control::Stall => {
                state.stage = Stage::Idle;
                USB_FC_CTRL.write(EP0_READY);
                if setup[0] & 0x80 != 0 {
                    UEP0_TX_CTRL.write(EP0_STALL);
                } else {
                    UEP0_RX_CTRL.write(EP0_STALL);
                }
                return;
            }
            Control::SetAddress(address) => state.pending_address = Some(address),
            Control::SetConfiguration(value) => {
                state.configuration = value;
                if value != 0 {
                    trial.ended |= SET_UP;
                }
                if bulk {
                    // both endpoints start their sequence again; commands may come
                    (state.stream_reset, state.commands_reset) = (true, true);
                    UEP1_TX_CTRL.write(0);
                    UEP2_RX_CTRL.write(0);
                    UEP2_TX_CTRL.write(0);
                    take_command(false);
                }
            }
            Control::ClearHalt(COMMAND_ENDPOINT) if bulk => {
                state.commands_reset = true;
                UEP2_RX_CTRL.write(0);
                take_command(true);
            }
            Control::ClearHalt(REPLY_ENDPOINT) if bulk => {
                state.commands_reset = true;
                UEP2_TX_CTRL.write(0);
            }
            Control::ClearHalt(STREAM_ENDPOINT) if bulk => {
                state.stream_reset = true;
                UEP1_TX_CTRL.write(0);
            }
            Control::TakeData => state.stage = Stage::DataOut,
            Control::ClearHalt(_) | Control::Acknowledge => {}
        }
        // no data, or data from the host: one arming takes whichever comes
        USB_FC_CTRL.write(EP0_READY);
        UEP0_RX_CTRL.write(EP0_TAKE_ONE);
    } else if event & EP0_IS_STATUS != 0 {
        state.stage = Stage::Idle;
        trial.note_last(STAGE_STATUS, ms);
        if let Some(address) = state.pending_address.take() {
            USB_CONTROL.write((USB_CONTROL.read() & 0x00FF_FFFF) | (u32::from(address) << 24));
            trial.ended |= ADDRESSED;
            state.host.addressed();
        }
        UEP0_RX_CTRL.write(0);
        UEP0_TX_CTRL.write(0);
        acknowledge(Event::CONTROL_OUT);
    } else if state.stage != Stage::DataOut {
        acknowledge(Event::CONTROL_OUT);
        // an event without a setup packet, a status stage or awaited data in it: a second
        // report of one that has been handled
        trial.note_last(STAGE_UNEXPECTED, ms);
    } else {
        UEP0_RX_CTRL.write(0);
        acknowledge(Event::CONTROL_OUT);
        state.stage = Stage::Status;
        trial.note_last(STAGE_DATA_OUT, ms);
        // data from the host: now its status stage
        USB_FC_CTRL.write(EP0_READY);
        UEP0_RX_CTRL.write(EP0_TAKE_ONE);
    }
}

// Link flags, by bit.
const READY: u32 = 1 << 0;
const RECOVERY: u32 = 1 << 1;
const INACTIVE: u32 = 1 << 2;
const DISABLED: u32 = 1 << 3;
const GO_U3: u32 = 1 << 4;
const GO_U2: u32 = 1 << 5;
const GO_U1: u32 = 1 << 6;
const TERMINATION: u32 = 1 << 10;
const EQUALISATION: u32 = 1 << 11;
const LEAVE_LOW_POWER: u32 = 1 << 12;
const WARM_RESET: u32 = 1 << 13;
const HOT_RESET: u32 = 1 << 15;
const RECEIVER_DETECT: u32 = 1 << 20;
/// Equalisation on and the transmitter's de-emphasis at -3.5 dB, as the examples start.
const LINK_CFG_USUAL: u32 = 0x140;
/// The flags the examples enable.
const LINK_ENABLES: u32 = 0x0010_BC7D;

const STATUS_PARTNER_PRESENT: u32 = 1 << 0;
const STATUS_WARM_RESET: u32 = 1 << 1;
const STATUS_BUSY: u32 = 1 << 2;
const CTRL_POLLING: u32 = 1 << 12;
const CTRL_WARM_RESET: u32 = 1 << 8;

const USB_LINK_PACKET: u32 = 1 << 1;
const USB_TIMESTAMP: u32 = 1 << 3;

/// The block is given this long to finish a change of its power state.
const BUSY_MS: u32 = 50;

/// Waits for the block not to be busy. `false` when it stays busy.
fn settled() -> bool {
    let started = now();
    while LINK_STATUS.read() & STATUS_BUSY != 0 {
        if ticks_since(started) > BUSY_MS * TICKS_PER_MS {
            return false;
        }
    }
    true
}

/// Sets the PHY's power state, 0 to 3.
fn power(state: u32, trial: &mut Trial) {
    if !settled() {
        trial.ended |= STAYED_BUSY;
    }
    LINK_CTRL.write((LINK_CTRL.read() & !3) | state);
}

fn start(trial: &mut Trial, serve: Serve, link_cfg: u32) {
    LINK_CFG.write(link_cfg);
    LINK_CTRL.write(0x12);
    if !settled() {
        trial.ended |= STAYED_BUSY;
    }
    for endpoint in 0..8 {
        register(0x78 + 16 * endpoint).write(0);
        register(0x7C + 16 * endpoint).write(0);
    }
    USB_STATUS.write(0x13);
    USB_CONTROL.write(0x0003_0021);
    // receiving in the low byte, sending in the next: endpoint 0, and endpoint 2
    UEP_CFG.write(match serve {
        Serve::Link => 0,
        Serve::Control => 0x0101,
        // endpoint 1 sends as well: the stream
        Serve::Commands => 0x0705,
    });
    UEP0_DMA.write(EP0_BUFFER);
    LINK_CFG.write(LINK_CFG.read() | 0x2);
    LINK_INT_CTRL.write(LINK_ENABLES);
    LINK_CTRL.write(0x2);
}

fn stop(trial: &mut Trial) {
    power(2, trial);
    LINK_CFG.write(0x28);
    LINK_CTRL.write(0x13);
    LINK_INT_CTRL.write(0);
    USB_CONTROL.write(0x6);
}

/// What the block answers.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Serve {
    /// The link only: no endpoint.
    Link,
    /// The control endpoint as well, so that a host can enumerate the device.
    Control,
    /// The command and reply endpoints as well.
    Commands,
}

/// The block switched on, and what has been seen of the link since.
pub struct Port {
    serve: Serve,
    link_cfg: u32,
    /// When the Polling handshake was done and when the link was first ready, and what went
    /// wrong after that ([`START_RECOVERY`], [`START_RESET`]).
    polled_ms: Option<u32>,
    ready_ms: Option<u32>,
    recovery_ms: Option<u32>,
    unclean: u8,
    trial: Trial,
    ep0: Ep0,
    capability_due: bool,
    status_seen: u32,
    flags_seen: u32,
    started: u32,
    partner_left: bool,
    stream: Option<Stream>,
    /// A command ended a relay and the design has not been told to stop yet.
    orphaned: bool,
    /// The command endpoint and the reply's, followed while a stream runs, and until the
    /// command that ended one is taken.
    command: Aside,
    reply: Aside,
    ended_by_command: bool,
    /// When they were last looked at for an event that was lost.
    looked: u32,
}

/// A stream on its way: the packets in a burst, the bursts still to send (`None` for a relay
/// that runs until the host stops it) and the number of the next one, which wraps.
struct Stream {
    packets: u32,
    left: Option<u32>,
    number: u32,
    /// Where the burst that waits starts.
    base: u32,
    /// The FPGA's frames, when they are what is sent.
    relay: Option<Relay>,
    /// When the burst that waits was armed.
    armed: u32,
    /// The packets of the burst that have not gone, and the sequence number the next of
    /// them has.
    waiting: u32,
    sequence: u32,
    /// How often the host stopped a burst.
    stops: u32,
    /// The burst the host was last told of again.
    nudged: u32,
    /// How long the armed burst has stood where it is.
    patience: Patience,
    /// How often a burst looked cut short and was whole a moment later.
    settled: u32,
    /// Timer ticks from an arming to the event that followed, and from an event to the
    /// arming that answered it, summed; and the number of events.
    away: u32,
    busy: u32,
    events: u32,
    /// The least ticks from noticing a burst's end to the relay's short-path arming.
    arm_ticks: u32,
    /// Its last event may be reported again; a burst that ended without one (`events.rs`).
    repeats: bool,
    late: Late,
    /// How often two endpoints' events met, and how often one was lost by it, commands' and
    /// replies' with them.
    crossed: u32,
    lost: u32,
}

/// The FPGA's frames on their way through the ring. Frame k (from 0) goes to the slot the
/// ring's counts give it ([`Ring`]), and to the block's buffer register `(k + first) % 2`: the
/// block takes the two in turn, from the one it was at when the relay started.
struct Relay {
    /// The frames that came, were pointed for and were taken, counted from the relay's start in
    /// 32 bits that wrap.
    ring: Ring,
    first: u32,
    /// The receive number at the last look.
    number: u8,
    /// How often the block reported trouble, and how often a burst waited for frames.
    trouble: u32,
    starved: u32,
}

/// The ring the FPGA's frames pass through: up to 48 slots of 1,024 bytes in RAMX, where the
/// test pattern's buffer, the loader's ring and the HSPI commands' buffers are, none of which
/// is in use meanwhile. The block writes 16 bytes behind a payload; those of the last slot
/// fall behind the ring, before 0x2002_D010, which nothing uses.
const RING: u32 = 0x2002_1000;

/// Where slot `slot` of the ring is.
#[inline(always)]
fn slot_address(slot: u32) -> u32 {
    #[allow(clippy::cast_possible_truncation)]
    const SLOT: u32 = BULK_BYTES as u32;
    RING + slot * SLOT
}

/// Looks at the HSPI block: counts the frames that came, points the block's free buffer
/// register at the next place that is free, and gives a credit for every frame it was
/// pointed for. At most two frames are on their way, one for each register.
#[unsafe(link_section = ".data.stream")]
#[inline(never)]
fn relay_look(relay: &mut Relay) {
    let number = relay::sequence() & SC_NUMBER;
    relay.ring.received(u32::from(number.wrapping_sub(relay.number) & SC_NUMBER));
    relay.number = number;
    if relay::trouble() {
        relay.trouble = relay.trouble.wrapping_add(1);
    }
    // Frame j's register is free once frame j - 2 has come; its slot, and the next one that
    // the 16 bytes behind its payload reach, once the host has taken what was there.
    while let Some((frame, slot)) = relay.ring.point() {
        relay::point(frame.wrapping_add(relay.first), slot_address(slot));
        relay::credit();
    }
}

/// Full packets to send, with the bit the examples set whenever data is armed.
#[allow(clippy::cast_possible_truncation)]
const STREAM_SEND: u32 = (1 << 28) | (1 << 26) | BULK_BYTES as u32;

/// In the control register: answer with a STALL (`usb3-research.md`, section 5.4).
const STREAM_STALL: u32 = 2 << 26;

/// How long the block is given to finish counting when a burst looks cut short: 3 µs.
const SETTLE_TICKS: u32 = 3 * TICKS_PER_MS / 1000;

/// How often the stream's endpoint is looked at before the loop looks at the rest: some tens
/// of microseconds.
const STREAM_LOOKS: u32 = 64;

/// The stream's buffer: one burst of sixteen packets, in RAMX where the FPGA loader has its
/// ring on USB 2.
const STREAM_BUFFER: u32 = 0x2002_1000;

/// Arms `packets` full packets on the stream endpoint and tells the host that they wait.
#[inline(always)]
fn arm_stream(packets: u32) {
    #[allow(clippy::cast_possible_truncation)]
    const FULL: u32 = BULK_BYTES as u32;
    UEP1_TX_CTRL.write((UEP1_TX_CTRL.read() & SEQUENCE) | (1 << 28) | (1 << 26) | (packets << 16) | FULL);
    // "ready" for endpoint 1 in, with the number of packets
    USB_FC_CTRL.write(0x7 | (packets << 6));
}

impl Port {
    /// Switches the block on. The USB 2 device must be off.
    pub fn start(serve: Serve) -> Self {
        Self::start_with(serve, LINK_CFG_USUAL)
    }

    /// The same, with another link configuration than the usual one.
    pub fn start_with(serve: Serve, link_cfg: u32) -> Self {
        let mut trial = Trial::new();
        if serve != Serve::Link {
            trial.survey = RECORD_LAST;
        }
        start(&mut trial, serve, link_cfg);
        Self {
            serve,
            link_cfg,
            polled_ms: None,
            ready_ms: None,
            recovery_ms: None,
            unclean: 0,
            trial,
            ep0: Ep0::default(),
            capability_due: false,
            status_seen: 0,
            flags_seen: 0,
            started: now(),
            partner_left: false,
            stream: None,
            orphaned: false,
            command: Aside::default(),
            reply: Aside::default(),
            ended_by_command: false,
            looked: now(),
        }
    }

    /// Starts sending on the stream endpoint: a test pattern, or the frames that come from
    /// the FPGA. The link must be set up; for a relay the HSPI block must be on, with its two
    /// buffers in turn.
    pub fn stream(&mut self, test: StreamTest) {
        let packets = u32::from(test.packets);
        let relay = if test.relay {
            let sequence = relay::sequence();
            // no bursts: until the host stops it
            let frames = (test.bursts != 0).then(|| packets.saturating_mul(test.bursts));
            let mut relay = Relay {
                ring: Ring::new(packets, frames),
                first: u32::from(sequence & SC_TOGGLE != 0),
                number: sequence & SC_NUMBER,
                trouble: 0,
                starved: 0,
            };
            let _ = relay::trouble();
            relay_look(&mut relay);
            Some(relay)
        } else {
            let words = usize::from(test.packets) * BULK_BYTES / 4;
            for word in 1..words {
                // SAFETY: within the 16 KiB of RAMX set aside for the stream; the block reads
                // them only while a burst is armed, which none is here.
                #[allow(clippy::cast_possible_truncation)]
                unsafe {
                    write_volatile((STREAM_BUFFER as *mut u32).add(word), word as u32);
                }
            }
            None
        };
        UEP1_TX_CTRL.write(UEP1_TX_CTRL.read() & SEQUENCE);
        self.stream = Some(Stream {
            packets,
            left: (test.bursts != 0 || !test.relay).then_some(test.bursts),
            number: 0,
            base: STREAM_BUFFER,
            relay,
            armed: now(),
            waiting: 0,
            sequence: 0,
            stops: 0,
            nudged: u32::MAX,
            patience: Patience::default(),
            settled: 0,
            away: 0,
            busy: 0,
            events: 0,
            arm_ticks: test.arm_ticks(TICKS_PER_MS),
            repeats: false,
            late: Late::default(),
            crossed: 0,
            lost: 0,
        });
        self.send_burst();
    }

    /// Arms the next burst of the stream and tells the host. In a relay, only once all its
    /// frames have come; until then no burst waits.
    #[inline(always)]
    fn send_burst(&mut self) {
        let Some(stream) = &mut self.stream else { return };
        if let Some(relay) = &stream.relay {
            if !relay.ring.burst_ready() {
                stream.waiting = 0;
                return;
            }
            stream.base = slot_address(relay.ring.burst_slot());
        } else {
            // SAFETY: the first word of the stream's buffer; no burst is armed.
            unsafe { write_volatile(STREAM_BUFFER as *mut u32, stream.number) };
        }
        UEP1_TX_DMA.write(stream.base);
        stream.waiting = stream.packets;
        stream.sequence = (UEP1_TX_CTRL.read() >> 21) & 0x1F;
        arm_stream(stream.packets);
        stream.armed = now();
    }

    /// Tells the host again that the stream waits, when nothing was taken for a while: a
    /// "ready" can be lost while the link is not in U0.
    fn nudge_stream(&mut self) {
        let Some(stream) = &mut self.stream else { return };
        if ticks_since(stream.armed) < NUDGE_MS * TICKS_PER_MS {
            return;
        }
        stream.armed = now();
        let armed = (stream.waiting != 0).then_some((stream.number << 5) | stream.waiting);
        match stream.patience.look(armed) {
            Look::Leave => {}
            // A host that takes nothing for two seconds has given the stream up. Going on
            // telling it would leave the endpoint armed under whatever the host does next.
            // A program that is still there, frozen for those two seconds, would wait for
            // ever: the endpoint is halted, so that its read fails. Starting the endpoint
            // again, or the next stream, clears it.
            Look::GiveUp => self.halt_stream(STREAM_GIVEN_UP),
            Look::TellAgain => {
                USB_FC_CTRL.write(0x7 | (stream.waiting << 6));
                // noted once for a burst, however long the host stays away
                if stream.nudged != stream.number {
                    stream.nudged = stream.number;
                    self.trial.note_last(STREAM_NUDGED, stream.number);
                }
            }
        }
    }

    /// Ends a stream the host is not going to finish, leaves its endpoint quiet and notes why.
    fn drop_stream(&mut self, why: u8) {
        if let Some(stream) = self.end_stream() {
            UEP1_TX_CTRL.write(UEP1_TX_CTRL.read() & SEQUENCE);
            self.trial.note_last(why, stream.number);
        }
    }

    /// Ends the stream, and a relay with it: the HSPI block's buffers are pointed back where
    /// the commands read them. Frames still on their way go there.
    fn end_stream(&mut self) -> Option<Stream> {
        let stream = self.stream.take();
        if stream.as_ref().is_some_and(|stream| stream.relay.is_some()) {
            relay::done();
        }
        if let Some(stream) = &stream {
            for (kind, times) in [(EVENTS_CROSSED, stream.crossed), (EVENTS_LATE, stream.lost)] {
                if times != 0 {
                    self.trial.note_last(kind, times);
                }
            }
        }
        stream
    }

    /// While a stream runs, its endpoint is looked at many times for each look at everything
    /// else: the time from a burst's end to the next one's arming is what limits the rate.
    /// The endpoint comes first, so that a burst's end is seen as soon as it can be; when it
    /// has none, a relay's HSPI block is looked at, and a burst whose frames have all come is
    /// armed. Gives way as soon as anything else has happened.
    #[unsafe(link_section = ".data.stream")]
    #[inline(never)]
    fn serve_stream(&mut self) {
        for _ in 0..STREAM_LOOKS {
            if self.stream.is_none() {
                return;
            }
            let status = USB_STATUS.read();
            if Event::STREAM.is_named_by(status) {
                self.stream_event();
                continue;
            }
            if let Some(stream) = &mut self.stream
                && let Some(relay) = &mut stream.relay
            {
                relay_look(relay);
                if stream.waiting == 0 && relay.ring.burst_ready() {
                    self.send_burst();
                }
            }
            if status & (TRANSACTION | USB_LINK_PACKET) != 0 || LINK_INT_FLAG.read() != 0 {
                return;
            }
        }
    }

    /// The host took packets of the stream.
    #[unsafe(link_section = ".data.stream")]
    #[inline(never)]
    fn stream_event(&mut self) {
        // What the block says of the burst, then the endpoint is made quiet and the event
        // acknowledged, and only then is anything armed again.
        let noticed = now();
        let mut event = UEP1_TX_CTRL.read();
        let Some(stream) = &mut self.stream else {
            UEP1_TX_CTRL.write(event & SEQUENCE);
            acknowledge(Event::STREAM);
            return;
        };
        // The usual case first and with as little as can be before the host is told: the
        // burst has gone whole and another follows. One write arms it; the event is
        // acknowledged before the "ready", which is what the host answers.
        let mut went = moved(event >> 21, stream.sequence);
        if went == 0 && (stream.repeats || stream.waiting == 0) {
            // the last burst's event once more: what is armed now stays as it is
            stream.repeats = acknowledge(Event::STREAM);
            return;
        }
        if went != stream.waiting {
            // The burst looks cut short. The event can come before the block has counted
            // its last packet, so the register is read until it says the burst
            // has gone, or for 3 µs.
            let from = now();
            while went != stream.waiting && ticks_since(from) < SETTLE_TICKS {
                event = UEP1_TX_CTRL.read();
                went = moved(event >> 21, stream.sequence);
            }
            if went == stream.waiting {
                stream.settled = stream.settled.wrapping_add(1);
            }
        }
        if went == stream.waiting
            && let Some(left) = stream.left
            && left > 1
            && stream.relay.is_none()
        {
            let number = stream.number.wrapping_add(1);
            // SAFETY: the first word of the stream's buffer; the burst has gone.
            unsafe { write_volatile(STREAM_BUFFER as *mut u32, number) };
            UEP1_TX_DMA.write(STREAM_BUFFER);
            UEP1_TX_CTRL.write((event & SEQUENCE) | STREAM_SEND | (stream.packets << 16));
            stream.repeats = acknowledge(Event::STREAM);
            USB_FC_CTRL.write(0x7 | (stream.packets << 6));
            let armed = now();
            // the timer counts down
            stream.away = stream.away.wrapping_add(stream.armed.wrapping_sub(noticed));
            stream.busy = stream.busy.wrapping_add(noticed.wrapping_sub(armed));
            stream.events = stream.events.wrapping_add(1);
            stream.armed = armed;
            stream.sequence = (event >> 21) & 0x1F;
            stream.waiting = stream.packets;
            stream.left = Some(left - 1);
            stream.number = number;
            return;
        }
        // The relay's usual case: the burst has gone whole, another follows and its frames are
        // all in the ring. Right at its event the block's registers are not final, and an
        // address written in the first 0.3 µs is at times taken bursts later
        // (firmware/usb3-research.md): so the register is read until two readings agree and the
        // least time has passed, and only then is the next burst armed, before any bookkeeping.
        if went == stream.waiting
            && stream.left.is_none_or(|left| left > 1)
            && let Some(relay) = &mut stream.relay
            && let Some(slot) = relay.ring.burst_after_ready()
        {
            let mut last = event;
            let agreed = loop {
                event = UEP1_TX_CTRL.read();
                let waited = ticks_since(noticed);
                if event == last && waited >= stream.arm_ticks {
                    break true;
                }
                if waited >= stream.arm_ticks + SETTLE_TICKS {
                    break false;
                }
                last = event;
            };
            went = moved(event >> 21, stream.sequence);
            if agreed && went == stream.waiting {
                let base = slot_address(slot);
                UEP1_TX_DMA.write(base);
                UEP1_TX_CTRL.write((event & SEQUENCE) | STREAM_SEND | (stream.packets << 16));
                stream.repeats = acknowledge(Event::STREAM);
                USB_FC_CTRL.write(0x7 | (stream.packets << 6));
                let armed = now();
                relay.ring.burst_taken();
                // the timer counts down
                stream.away = stream.away.wrapping_add(stream.armed.wrapping_sub(noticed));
                stream.busy = stream.busy.wrapping_add(noticed.wrapping_sub(armed));
                stream.events = stream.events.wrapping_add(1);
                stream.crossed = stream.crossed.wrapping_add(u32::from(stream.repeats));
                stream.armed = armed;
                stream.base = base;
                stream.sequence = (event >> 21) & 0x1F;
                stream.waiting = stream.packets;
                stream.left = stream.left.map(|left| left - 1);
                stream.number = stream.number.wrapping_add(1);
                return;
            }
        }
        UEP1_TX_CTRL.write(event & SEQUENCE);
        stream.repeats = acknowledge(Event::STREAM);
        stream.crossed = stream.crossed.wrapping_add(u32::from(stream.repeats));
        stream.away = stream.away.wrapping_add(ticks_since(stream.armed));
        stream.events = stream.events.wrapping_add(1);
        // How many packets went is taken from the sequence number, which the host has
        // followed. The block's own count of unsent packets is at times one too high after
        // the host stopped a burst: resuming by it sent one packet twice.
        let sequence = (event >> 21) & 0x1F;
        let sent = sequence.wrapping_sub(stream.sequence) & 0x1F;
        stream.sequence = sequence;
        let unsent = (event >> 16) & 0x1F;
        stream.waiting = stream.waiting.saturating_sub(sent);
        if unsent != stream.waiting {
            #[allow(clippy::cast_possible_truncation)]
            self.trial.note_last(STREAM_MISCOUNTED | (unsent as u8 & 0x1F), stream.waiting);
        }
        if stream.waiting != 0 {
            // The host stopped in the middle of the burst. The rest is armed from its own
            // place in the buffer.
            stream.stops = stream.stops.wrapping_add(1);
            let done = stream.packets - stream.waiting;
            #[allow(clippy::cast_possible_truncation)]
            UEP1_TX_DMA.write(stream.base + done * BULK_BYTES as u32);
            arm_stream(stream.waiting);
            stream.armed = now();
            stream.busy = stream.busy.wrapping_add(ticks_since(noticed));
            return;
        }
        if let Some(left) = &mut stream.left {
            *left -= 1;
        }
        stream.number = stream.number.wrapping_add(1);
        if let Some(relay) = &mut stream.relay {
            relay.ring.burst_taken();
            // the block was not looked at before this event: frames may have come since
            if !relay.ring.burst_ready() {
                relay_look(relay);
            }
        }
        if stream.left == Some(0) {
            let (stops, events, settled) = (stream.stops, stream.events.max(1), stream.settled);
            let (away, busy) = (stream.away / events, stream.busy / events);
            let relayed = stream.relay.as_ref().map(|relay| (relay.trouble, relay.starved));
            self.end_stream();
            self.trial.note_last(STREAM_ENDED, stops);
            self.trial.note_last(STREAM_UNSETTLED, settled);
            self.trial.note_last(STREAM_AWAY_TICKS, away);
            self.trial.note_last(STREAM_BUSY_TICKS, busy);
            if let Some((trouble, starved)) = relayed {
                self.trial.note_last(STREAM_TROUBLE, trouble);
                self.trial.note_last(STREAM_STARVED, starved);
            }
        } else {
            self.send_burst();
            if let Some(stream) = &mut self.stream
                && stream.waiting == 0
                && let Some(relay) = &mut stream.relay
            {
                relay.starved = relay.starved.wrapping_add(1);
            }
            if let Some(stream) = &mut self.stream {
                stream.busy = stream.busy.wrapping_add(ticks_since(noticed));
            }
        }
    }

    /// Handles one event on the command or the reply endpoint (`usb3-research.md`, section 5).
    /// Returns whether a command arrived.
    fn bulk_event(
        &mut self,
        event: Event,
        command: &mut dyn FnMut(&[u8], &mut [u8; REPLY_BYTES]) -> bool,
    ) -> bool {
        let reply_taken = event == Event::REPLY;
        let (side, control) = if reply_taken {
            (&mut self.reply, UEP2_TX_CTRL.read())
        } else {
            (&mut self.command, UEP2_RX_CTRL.read())
        };
        if side.is_repeated(sequence(control)) {
            side.acknowledged(acknowledge(event));
            return false;
        }
        let packet = command_packet();
        let relaying = self.stream.as_ref().is_some_and(|stream| stream.relay.is_some());
        let during = (relaying && !reply_taken).then(|| during_relay(packet));
        if during == Some(DuringRelay::EndsIt) {
            self.drop_stream(STREAM_RESET);
            // the design is stopped first; the next turn takes the command, whose event stays
            // unacknowledged until then
            (self.orphaned, self.ended_by_command) = (true, true);
            return false;
        }
        // the endpoint is quiet, and the host turned away, while the event is handled
        if reply_taken {
            UEP2_TX_CTRL.write(control & SEQUENCE);
        } else {
            UEP2_RX_CTRL.write(control & SEQUENCE);
        }
        let repeats = acknowledge(event);
        if let Some(stream) = &mut self.stream {
            stream.crossed = stream.crossed.wrapping_add(u32::from(repeats));
        }
        if reply_taken {
            // the reply has gone: nothing more to send until the next one
            self.reply.disarm();
            self.reply.acknowledged(repeats);
            return false;
        }
        self.command.acknowledged(repeats);
        self.ended_by_command = false;
        // SAFETY: RAMX set aside for the reply; the block reads it only while it is armed, which
        // it is not here.
        let reply = unsafe { &mut *(REPLY_BUFFER as *mut [u8; REPLY_BYTES]) };
        let answered = match during {
            Some(DuringRelay::Refused) => refuse_relaying(packet, reply),
            _ => command(packet, reply),
        };
        if answered {
            UEP2_TX_DMA.write(REPLY_BUFFER);
            let kept = UEP2_TX_CTRL.read() & SEQUENCE;
            self.reply.arm(sequence(kept));
            UEP2_TX_CTRL.write(kept | BULK_SEND_ONE | REPLY_PACKET);
            USB_FC_CTRL.write(REPLY_READY);
        }
        self.command.arm(take_command(true));
        true
    }

    /// While a stream runs, an event can be lost behind another endpoint's (`events.rs`). An
    /// endpoint whose packets have gone and that has had no event for two looks is handled
    /// without one. Returns whether a command arrived.
    fn look_for_lost(&mut self, command: &mut dyn FnMut(&[u8], &mut [u8; REPLY_BYTES]) -> bool) -> bool {
        const LOOK_TICKS: u32 = LOOK_US * TICKS_PER_MS / 1000;
        if ticks_since(self.looked) < LOOK_TICKS {
            return false;
        }
        self.looked = now();
        // a burst that was armed just now is on its way
        let burst = self.stream.as_mut().is_some_and(|stream| {
            let place = (stream.waiting != 0 && ticks_since(stream.armed) >= LOOK_TICKS)
                .then(|| moved(UEP1_TX_CTRL.read() >> 21, stream.sequence))
                .filter(|&went| went != 0)
                .map(|went| (stream.number << 5) | went);
            stream.late.look(place)
        });
        let came = self.command.is_late(sequence(UEP2_RX_CTRL.read()));
        let taken = self.reply.is_late(sequence(UEP2_TX_CTRL.read()));
        if let Some(stream) = &mut self.stream {
            let lost = u32::from(burst) + u32::from(came) + u32::from(taken);
            stream.lost = stream.lost.wrapping_add(lost);
        }
        if burst {
            self.stream_event();
        }
        if taken {
            self.bulk_event(Event::REPLY, command);
        }
        came && self.bulk_event(Event::COMMAND, command)
    }

    /// The bursts the host has taken of the running stream, if one runs.
    pub fn stream_taken(&self) -> Option<u32> {
        self.stream.as_ref().map(|stream| stream.number)
    }

    /// Ends a running stream because the HSPI block is wanted for something else, and halts
    /// the endpoint: a host that is still reading learns that nothing more comes.
    pub fn stop_stream(&mut self) {
        self.halt_stream(STREAM_GIVEN_UP);
    }

    /// Ends a running stream and has the host's next read fail.
    fn halt_stream(&mut self, why: u8) {
        if self.stream.is_none() {
            return;
        }
        self.drop_stream(why);
        UEP1_TX_CTRL.write((UEP1_TX_CTRL.read() & SEQUENCE) | STREAM_STALL);
        USB_FC_CTRL.write(0x7 | (1 << 6));
    }

    /// Whether a command has ended a relay since the last call.
    pub fn take_orphaned(&mut self) -> bool {
        core::mem::take(&mut self.orphaned)
    }

    /// What was seen since the last call; `spoken` when a command came. The link is lost when
    /// training failed or the partner went away.
    pub fn seen(&mut self, spoken: bool) -> Seen {
        Seen {
            present: self.trial.ended & HOST_PRESENT != 0,
            tried: self.ep0.host.take_tried(),
            enumerated: self.ep0.host.enumerated(),
            spoken,
            lost: self.lost(),
        }
    }

    /// Milliseconds since the block was switched on.
    pub fn ms(&self) -> u32 {
        ticks_since(self.started) / TICKS_PER_MS
    }

    /// Whether training failed or the partner went away.
    pub fn lost(&self) -> bool {
        self.trial.ended & LINK_DISABLED != 0 || self.partner_left
    }

    /// Does what the link and the endpoints ask for since the last call. `command` gets a
    /// packet that arrived on the command endpoint and says whether the reply it wrote is to
    /// be sent. Returns whether a command arrived. With an endpoint served, only the link's
    /// larger events and each kind of request are noted.
    pub fn turn(&mut self, command: &mut dyn FnMut(&[u8], &mut [u8; REPLY_BYTES]) -> bool) -> bool {
        const LARGER: u32 = READY | INACTIVE | DISABLED | WARM_RESET | HOT_RESET;
        self.serve_stream();
        let enumerate = self.serve != Serve::Link;
        let ms = self.ms();
        let mut arrived = false;
        let flags = LINK_INT_FLAG.read();
        if flags != 0 {
            // with an endpoint served: the larger events always, every other flag once, and
            // the last events are the ones kept
            let noted = if enumerate { flags & (LARGER | !self.flags_seen) } else { flags };
            self.flags_seen |= flags;
            for bit in 0..32u8 {
                if noted & (1 << bit) != 0 {
                    if enumerate {
                        self.trial.note_last(bit, ms);
                    } else {
                        self.trial.note(bit, ms);
                    }
                }
            }
        }
        if flags & EQUALISATION != 0 && self.polled_ms.is_none() {
            self.polled_ms = Some(ms);
        }
        if self.ready_ms.is_some() {
            if flags & RECOVERY != 0 {
                self.unclean |= START_RECOVERY;
                self.recovery_ms.get_or_insert(ms);
            }
            if flags & (INACTIVE | WARM_RESET | HOT_RESET) != 0 {
                self.unclean |= START_RESET;
            }
        }
        if flags & READY != 0 && self.ready_ms.is_none() {
            self.ready_ms = Some(ms);
        }
        if flags & RECEIVER_DETECT != 0 {
            LINK_INT_FLAG.write(RECEIVER_DETECT);
            power(2, &mut self.trial);
        }
        if flags & TERMINATION != 0 {
            LINK_INT_FLAG.write(TERMINATION);
            if LINK_STATUS.read() & STATUS_PARTNER_PRESENT != 0 {
                self.trial.ended |= HOST_PRESENT;
                power(2, &mut self.trial);
                LINK_CTRL.write(LINK_CTRL.read() | CTRL_POLLING);
            } else {
                // The partner went away. While commands are served that ends the stay, unless
                // none was there yet; in a try the block is switched off and on again.
                if self.serve == Serve::Commands && self.trial.ended & HOST_PRESENT != 0 {
                    self.partner_left = true;
                    return false;
                }
                LINK_INT_CTRL.write(0);
                wait_ms(2);
                stop(&mut self.trial);
                wait_ms(20);
                start(&mut self.trial, self.serve, self.link_cfg);
            }
        }
        if flags & EQUALISATION != 0 {
            self.capability_due = true;
            LINK_INT_FLAG.write(EQUALISATION);
            power(0, &mut self.trial);
        }
        if flags & READY != 0 {
            LINK_INT_FLAG.write(READY);
            if self.capability_due {
                self.capability_due = false;
                // the port capability packet a device owes once the link is up
                LMP_TX_DATA0.write(0x280);
                LMP_TX_DATA1.write(0x0002_0004);
                LMP_TX_DATA2.write(0);
            }
            self.trial.ended |= LINK_READY;
        }
        if flags & INACTIVE != 0 {
            LINK_INT_FLAG.write(INACTIVE);
            self.ep0.host.gone();
            power(2, &mut self.trial);
        }
        if flags & DISABLED != 0 {
            LINK_INT_FLAG.write(DISABLED);
            self.trial.ended |= LINK_DISABLED;
        }
        if flags & GO_U1 != 0 {
            power(1, &mut self.trial);
            LINK_INT_FLAG.write(GO_U1);
        }
        if flags & (GO_U2 | GO_U3) != 0 {
            power(2, &mut self.trial);
            LINK_INT_FLAG.write(flags & (GO_U2 | GO_U3));
        }
        if flags & LEAVE_LOW_POWER != 0 {
            LINK_CFG.write(self.link_cfg | 0x2);
            power(0, &mut self.trial);
            LINK_INT_FLAG.write(LEAVE_LOW_POWER);
        }
        if flags & (WARM_RESET | HOT_RESET) != 0 {
            self.drop_stream(STREAM_RESET);
        }
        if flags & WARM_RESET != 0 {
            LINK_INT_FLAG.write(WARM_RESET);
            power(2, &mut self.trial);
            stop(&mut self.trial);
            wait_ms(20);
            start(&mut self.trial, self.serve, self.link_cfg);
            LINK_CTRL.write(LINK_CTRL.read() | CTRL_WARM_RESET);
            let waiting = now();
            while LINK_STATUS.read() & STATUS_WARM_RESET != 0 && ticks_since(waiting) < 200 * TICKS_PER_MS {
                feed_watchdog();
            }
            LINK_CTRL.write(LINK_CTRL.read() & !CTRL_WARM_RESET);
            self.ep0.reset();
        }
        if flags & HOT_RESET != 0 {
            USB_CONTROL.write(USB_CONTROL.read() | (1 << 31));
            LINK_INT_FLAG.write(HOT_RESET);
            for endpoint in 0..8 {
                register(0x78 + 16 * endpoint).write(0);
                register(0x7C + 16 * endpoint).write(0);
            }
            USB_CONTROL.write(USB_CONTROL.read() & 0x00FF_FFFF);
            LINK_CTRL.write(LINK_CTRL.read() & !(1 << 16));
            self.ep0.reset();
        }
        // What this code has no answer for is cleared, so that it is noted once.
        let rest = flags
            & !(RECEIVER_DETECT
                | TERMINATION
                | EQUALISATION
                | READY
                | INACTIVE
                | DISABLED
                | GO_U1
                | GO_U2
                | GO_U3
                | LEAVE_LOW_POWER
                | WARM_RESET
                | HOT_RESET);
        if rest != 0 {
            LINK_INT_FLAG.write(rest);
        }

        let status = USB_STATUS.read();
        let new = status & 0xFF & !self.status_seen;
        if new != 0 && !enumerate {
            for bit in 0..8u8 {
                if new & (1 << bit) != 0 {
                    self.trial.note(USB_STATUS_EVENT | bit, ms);
                }
            }
            self.status_seen |= new;
        }
        if status & USB_LINK_PACKET != 0 {
            // acknowledged first, for the same reason as a transaction below
            USB_STATUS.write(USB_LINK_PACKET);
            // a port configuration packet is answered with its response
            if LMP_RX_DATA0.read() & 0x1E0 == 0xA0 {
                LMP_TX_DATA0.write(0x2C0);
                LMP_TX_DATA1.write(0);
                LMP_TX_DATA2.write(0);
                self.trial.ended |= CONFIGURED;
            }
        }
        if status & USB_TIMESTAMP != 0 {
            USB_STATUS.write(USB_TIMESTAMP);
        }
        if enumerate && let Some(event) = Event::of(status) {
            let commands = self.serve == Serve::Commands;
            match event {
                Event::CONTROL_OUT | Event::CONTROL_IN => {
                    endpoint0(&mut self.ep0, event == Event::CONTROL_IN, commands, &mut self.trial, ms);
                    if core::mem::take(&mut self.ep0.stream_reset) {
                        self.drop_stream(STREAM_RESET);
                    }
                    if core::mem::take(&mut self.ep0.commands_reset) {
                        self.command.arm(sequence(UEP2_RX_CTRL.read()));
                        self.reply.disarm();
                    }
                }
                Event::STREAM if commands => self.stream_event(),
                Event::COMMAND | Event::REPLY if commands => arrived = self.bulk_event(event, command),
                // an endpoint that is not served
                event => {
                    acknowledge(event);
                }
            }
        } else if self.stream.is_some() || self.ended_by_command {
            arrived = self.look_for_lost(command);
        }
        self.nudge_stream();
        arrived
    }

    /// Switches the block off and gives what was seen.
    pub fn stop(mut self) -> Trial {
        // a relay leaves the HSPI block's buffers pointed at its ring
        self.drop_stream(STREAM_RESET);
        self.trial.link_status = LINK_STATUS.read();
        self.trial.link_cfg = LINK_CFG.read();
        stop(&mut self.trial);
        self.trial.ended |= TRIED;
        self.trial
    }
}

/// Switches the block on, serves the link for `milliseconds` and switches the block off. The
/// USB 2 device must be off meanwhile. With `enumerate` the control endpoint answers too.
pub fn try_link(milliseconds: u32, enumerate: bool) -> Trial {
    let mut port = Port::start(if enumerate { Serve::Control } else { Serve::Link });
    while port.ms() < milliseconds && port.trial.ended & LINK_DISABLED == 0 {
        feed_watchdog();
        port.turn(&mut |_, _| false);
    }
    port.stop()
}

/// Brings the link up `survey.starts` times, the control endpoint answering, and notes how
/// each start went. The USB 2 device must be off meanwhile.
pub fn survey(survey: Survey) -> Trial {
    let link_cfg = if survey.link_cfg == 0 { LINK_CFG_USUAL } else { u32::from(survey.link_cfg) };
    let mut result = Trial::new();
    result.survey = RECORD_SURVEY;
    for _ in 0..survey.starts {
        let mut port = Port::start_with(Serve::Control, link_cfg);
        while port.ms() < survey.on_ms && port.trial.ended & LINK_DISABLED == 0 {
            feed_watchdog();
            port.turn(&mut |_, _| false);
        }
        let mut kind = port.unclean;
        if port.ready_ms.is_some() {
            kind |= START_READY;
        }
        // when the link was ready, in units of 4 ms up to 60, and when it first went to
        // Recovery after that, in units of 4 ms
        let ready = port.ready_ms.map_or(15, |ms| (ms / 4).min(15));
        let recovery = port.recovery_ms.map_or(0xFFF, |ms| (ms / 4).min(0xFFE));
        let seen = port.stop();
        if seen.ended & ADDRESSED != 0 {
            kind |= START_ADDRESSED;
        }
        if seen.ended & SET_UP != 0 {
            kind |= START_SET_UP;
        }
        result.note(kind, recovery | (ready << 12));
        result.ended |= seen.ended;
        result.link_status = seen.link_status;
        result.link_cfg = seen.link_cfg;
        let off = now();
        while ticks_since(off) < survey.off_ms * TICKS_PER_MS {
            feed_watchdog();
        }
    }
    result
}
