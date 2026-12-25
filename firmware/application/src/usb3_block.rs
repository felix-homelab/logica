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
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use logica_dla_firmware::stall::{Look, NUDGE_MS, Patience, Rests, SILENT_MS, Silence};

use logica_dla_bootloader::usb::{COMMAND_ENDPOINT, REPLY_ENDPOINT};
use logica_dla_firmware::commands::{DuringRelay, REPLY_BYTES, during_relay, refuse_relaying};
use logica_dla_firmware::events::{
    Again, Aside, Block, Burst, Event, LOOK_US, Later, NEVER_UNSURE, NO_RECORD, QUIET_FIRST, SEQUENCE,
    SETTLE_TICKS, TICKS_PER_US, TRACED, TRANSACTION, acknowledge,
};
use logica_dla_firmware::failure::{
    self, ARMS_AGAIN, Asked, BETWEEN_BURSTS, HEAD_WORDS, HELD_LOOKS_AGAIN, LAST_WENT, NO_SEARCH,
    READY_GAP_US, REPLY_LEFT_MS, RESTARTS_SILENT, Reason, SPACED_READY, SideState, State, Step, StreamMet,
    StreamState, UNARMED_MS,
};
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

use crate::ch569::{Reg, TICKS_PER_MS, failures, feed_watchdog, now, relay, ticks_since, wait_ms};

const fn register(offset: usize) -> Reg<u32> {
    Reg::at(0x4000_8000 + offset)
}

const LINK_CFG: Reg<u32> = register(0x00);
const LINK_CTRL: Reg<u32> = register(0x04);
const LINK_INT_CTRL: Reg<u32> = register(0x08);
const LINK_INT_FLAG: Reg<u32> = register(0x0C);
const LINK_STATUS: Reg<u32> = register(0x10);
const LINK_ERR_CNT: Reg<u32> = register(0x1C);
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
const _: () = assert!(TICKS_PER_US * 1000 == TICKS_PER_MS, "events.rs counts in the timer's ticks");

/// Whether two "ready"s are kept apart ([`SPACED_READY`]), and when the last one went.
static SPACED: AtomicBool = AtomicBool::new(false);
static TOLD: AtomicU32 = AtomicU32::new(0);

/// Sends the host a "ready". The only place that does.
#[inline(always)]
fn tell_host(value: u32) {
    if SPACED.load(Relaxed) {
        wait_to_tell();
    }
    USB_FC_CTRL.write(value);
}

#[cold]
#[inline(never)]
fn wait_to_tell() {
    while ticks_since(TOLD.load(Relaxed)) < READY_GAP_US * TICKS_PER_US {}
    TOLD.store(now(), Relaxed);
}

/// The block's registers, as the handling of events reaches them (`events.rs`).
struct Registers;

impl Registers {
    #[inline(always)]
    fn control_of(event: Event) -> Reg<u32> {
        match event {
            Event::STREAM => UEP1_TX_CTRL,
            Event::COMMAND => UEP2_RX_CTRL,
            Event::REPLY => UEP2_TX_CTRL,
            Event::CONTROL_IN => UEP0_TX_CTRL,
            _ => UEP0_RX_CTRL,
        }
    }
}

impl Block for Registers {
    #[inline(always)]
    fn status(&mut self) -> u32 {
        USB_STATUS.read()
    }
    #[inline(always)]
    fn clear(&mut self) {
        USB_STATUS.write(TRANSACTION);
    }
    #[inline(always)]
    fn control(&mut self, event: Event) -> u32 {
        Self::control_of(event).read()
    }
    #[inline(always)]
    fn set_control(&mut self, event: Event, value: u32) {
        Self::control_of(event).write(value);
    }
    #[inline(always)]
    fn point(&mut self, event: Event, address: u32) {
        match event {
            Event::STREAM => UEP1_TX_DMA.write(address),
            Event::COMMAND => UEP2_RX_DMA.write(address),
            Event::REPLY => UEP2_TX_DMA.write(address),
            _ => UEP0_DMA.write(address),
        }
    }
    #[inline(always)]
    fn tell(&mut self, value: u32) {
        tell_host(value);
    }
    #[inline(always)]
    fn now(&mut self) -> u32 {
        now()
    }
    #[inline(always)]
    fn since(&mut self, start: u32) -> u32 {
        ticks_since(start)
    }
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
        tell_host(COMMAND_READY);
    }
    kept >> 21
}

/// Lets the host take the reply in its buffer. Gives the sequence number it is armed with.
fn send_reply() -> u32 {
    UEP2_TX_DMA.write(REPLY_BUFFER);
    let kept = UEP2_TX_CTRL.read() & SEQUENCE;
    UEP2_TX_CTRL.write(kept | BULK_SEND_ONE | REPLY_PACKET);
    tell_host(REPLY_READY);
    kept >> 21
}

/// The sequence number in an endpoint's control register.
fn sequence(control: u32) -> u8 {
    ((control & SEQUENCE) >> 21).to_le_bytes()[0]
}

/// The packet that waits on the command endpoint.
fn command_packet() -> &'static [u8] {
    let length = ((UEP2_RX_CTRL.read() & 0xFFFF) as usize).min(BULK_BYTES);
    // SAFETY: RAMX set aside for the command; the block writes it only while the endpoint is
    // armed, which it is not once a packet has come, until the command is handled.
    unsafe { core::slice::from_raw_parts(COMMAND_BUFFER as *const u8, length) }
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
    /// The host started the command's endpoint again, and it was armed; and the reply's.
    commands_reset: bool,
    replies_reset: bool,
    /// The host started this endpoint again with a request of its own.
    halt_cleared: Option<u8>,
    /// The request reads the record of a failure and leaves no trace in what is kept.
    unnoted: bool,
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
/// packet: nothing this device says is longer than 512 bytes. `now` gives the state of the link.
/// `kept` is the control register of an event that was acknowledged before and waited ([`Later`]).
#[inline(never)]
fn endpoint0(
    state: &mut Ep0,
    in_taken: bool,
    kept: Option<u32>,
    bulk: bool,
    trial: &mut Trial,
    ms: u32,
    now: &dyn Fn() -> State,
) {
    // a second write would clear an event that has come since
    let acknowledge = |event: Event| {
        if kept.is_none() {
            acknowledge(&mut Registers, event);
        }
    };
    if in_taken {
        if state.stage != Stage::DataIn {
            acknowledge(Event::CONTROL_IN);
            trial.note_last(STAGE_UNEXPECTED, ms);
            return;
        }
        UEP0_TX_CTRL.write(0);
        acknowledge(Event::CONTROL_IN);
        state.stage = Stage::Status;
        if !state.unnoted {
            trial.note_last(STAGE_IN_TAKEN, ms);
        }
        // the data has gone: take the host's status stage
        tell_host(EP0_READY);
        UEP0_RX_CTRL.write(EP0_TAKE_ONE);
        UEP0_TX_CTRL.write(EP0_SEND_ONE);
        return;
    }
    let event = kept.unwrap_or_else(|| UEP0_RX_CTRL.read());
    if event & EP0_IS_SETUP != 0 {
        let mut setup = [0u8; 8];
        for (index, byte) in setup.iter_mut().enumerate() {
            // SAFETY: the endpoint's buffer, which the block has filled.
            *byte = unsafe { read_volatile((EP0_BUFFER as *const u8).add(index)) };
        }
        UEP0_RX_CTRL.write(0);
        acknowledge(Event::CONTROL_OUT);
        state.host.request(&setup);
        let asked = failure::asked(&setup);
        state.unnoted = asked.is_some();
        if let Some(asked) = asked {
            let length = usize::from(u16::from_le_bytes([setup[6], setup[7]]));
            put_record(asked, now);
            let bytes = if asked == Asked::Held { failure::RECORD_BYTES } else { 4 * HEAD_WORDS };
            state.stage = Stage::DataIn;
            tell_host(EP0_READY);
            UEP0_TX_CTRL.write(EP0_SEND_ONE | u32::try_from(bytes.min(length)).unwrap_or(0));
            return;
        }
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
                tell_host(EP0_READY);
                UEP0_TX_CTRL.write(EP0_SEND_ONE | u32::try_from(data.len()).unwrap_or(0));
                return;
            }
            Control::Stall => {
                state.stage = Stage::Idle;
                tell_host(EP0_READY);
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
                    (state.stream_reset, state.commands_reset, state.replies_reset) = (true, true, true);
                    UEP1_TX_CTRL.write(0);
                    UEP2_RX_CTRL.write(0);
                    UEP2_TX_CTRL.write(0);
                    take_command(false);
                }
            }
            Control::ClearHalt(COMMAND_ENDPOINT) if bulk => {
                state.halt_cleared = Some(COMMAND_ENDPOINT);
                state.commands_reset = true;
                UEP2_RX_CTRL.write(0);
                take_command(true);
            }
            Control::ClearHalt(REPLY_ENDPOINT) if bulk => {
                state.halt_cleared = Some(REPLY_ENDPOINT);
                state.replies_reset = true;
                UEP2_TX_CTRL.write(0);
            }
            Control::ClearHalt(STREAM_ENDPOINT) if bulk => {
                state.halt_cleared = Some(STREAM_ENDPOINT);
                state.stream_reset = true;
                UEP1_TX_CTRL.write(0);
            }
            Control::TakeData => state.stage = Stage::DataOut,
            Control::ClearHalt(_) | Control::Acknowledge => {}
        }
        // no data, or data from the host: one arming takes whichever comes
        tell_host(EP0_READY);
        UEP0_RX_CTRL.write(EP0_TAKE_ONE);
    } else if event & EP0_IS_STATUS != 0 {
        state.stage = Stage::Idle;
        if !state.unnoted {
            trial.note_last(STAGE_STATUS, ms);
        }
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
        tell_host(EP0_READY);
        UEP0_RX_CTRL.write(EP0_TAKE_ONE);
    }
}

/// Puts the record of a failure into endpoint 0's buffer, or the head of one of now. Zeros say
/// that none is held.
#[cold]
#[inline(never)]
fn put_record(asked: Asked, now: &dyn Fn() -> State) {
    const _: () = assert!(failure::RECORD_BYTES <= EP0_BYTES);
    let put = |at: usize, word: u32| {
        // SAFETY: at most 512 bytes into the 512-byte buffer.
        unsafe { write_volatile((EP0_BUFFER as *mut u32).add(at), word) };
    };
    match asked {
        Asked::Now => {
            let head = failures().head(Reason::Now, 0, &now());
            head.iter().enumerate().for_each(|(at, &word)| put(at, word));
        }
        Asked::Held => match failures().held() {
            Some(record) => record.iter().enumerate().for_each(|(at, &word)| put(at, word)),
            None => (0..failure::WORDS).for_each(|at| put(at, 0)),
        },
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
#[inline(never)]
fn power(state: u32, trial: &mut Trial) {
    if !settled() {
        trial.ended |= STAYED_BUSY;
    }
    LINK_CTRL.write((LINK_CTRL.read() & !3) | state);
}

#[inline(never)]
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

#[inline(never)]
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
    /// The command endpoint and the reply's, and what was armed there.
    command: Aside,
    reply: Aside,
    /// When they were last looked at for an event that was lost.
    looked: u32,
    /// Which behaviours the host has switched ([`failure`]), and the events that wait for the end
    /// of a burst.
    behaviour: u8,
    later: Later,
    /// How long nothing was heard, whether something was since the last look, and whether that has
    /// lasted so long that the block is to be started again.
    silence: Silence,
    heard: bool,
    silent: bool,
    /// When the last reply was armed, for how long no command could come, and when the loop last
    /// came by.
    replied: u32,
    unarmed_ms: u32,
    /// How long no command has come, for [`ARMS_AGAIN`].
    rests: Rests,
    turned: u32,
    /// When the stream's looks were left, 0 when they were not (#356).
    away_from: u32,
}

/// A stream on its way: the packets in a burst, the bursts still to send (`None` for a relay
/// that runs until the host stops it) and the number of the next one, which wraps.
struct Stream {
    packets: u32,
    left: Option<u32>,
    number: u32,
    /// The burst that waits, and what its events say of it.
    burst: Burst,
    /// The FPGA's frames, when they are what is sent.
    relay: Option<Relay>,
    /// How often the host stopped a burst.
    stops: u32,
    /// The burst the host was last told of again.
    nudged: u32,
    /// How long the armed burst has stood where it is.
    patience: Patience,
    /// Timer ticks from an arming to the event that followed, and from an event to the
    /// arming that answered it, summed; and the number of events.
    away: u32,
    busy: u32,
    events: u32,
    /// The least ticks from noticing a burst's end to the relay's short-path arming.
    arm_ticks: u32,
    /// How often a command's or a reply's event met another, and how often one was lost.
    crossed: u32,
    lost: u32,
    /// The bench's variant, and the looks since the last event (#356).
    order: u8,
    fresh: usize,
}

impl Stream {
    /// The next burst was armed at once; the one before was armed at `armed` and seen to have gone
    /// at `noticed`. The timer counts down.
    #[inline(always)]
    fn followed(&mut self, armed: u32, noticed: u32) {
        self.away = self.away.wrapping_add(armed.wrapping_sub(noticed));
        self.busy = self.busy.wrapping_add(noticed.wrapping_sub(self.burst.armed));
        self.events = self.events.wrapping_add(1);
        self.left = self.left.map(|left| left - 1);
        self.number = self.number.wrapping_add(1);
    }
}

impl Stream {
    /// The burst as a step meets it, at the timer's reading `at`.
    fn met(&self, at: u32) -> StreamMet {
        StreamMet {
            number: self.number,
            armed_for: if self.burst.waiting == 0 { u32::MAX } else { self.burst.armed.wrapping_sub(at) },
            crossed: self.burst.crossed.to_le_bytes()[0],
            lost: self.burst.lost.to_le_bytes()[0],
        }
    }

    fn state(&self) -> StreamState {
        let (sequence, repeats) = self.burst.stands();
        let relay = self.relay.as_ref();
        let (received, _, taken) = relay.map_or((0, 0, 0), |relay| relay.ring.counts());
        let byte = |value: u32| value.to_le_bytes()[0];
        StreamState {
            number: self.number,
            waiting: byte(self.burst.waiting),
            sequence: byte(sequence),
            packets: byte(self.packets),
            relay: relay.is_some(),
            repeats,
            armed_for: ticks_since(self.burst.armed),
            frames: u16::try_from(received.wrapping_sub(taken)).unwrap_or(u16::MAX),
            starved: relay.map_or(0, |relay| relay.starved),
            trouble: relay.map_or(0, |relay| relay.trouble),
            stops: self.stops,
            crossed: self.burst.crossed,
            lost: self.burst.lost,
            held: self.burst.holds,
        }
    }
}

/// The control registers of the stream's, the command's and the reply's endpoint.
fn bulk_controls() -> [u32; 3] {
    [UEP1_TX_CTRL.read(), UEP2_RX_CTRL.read(), UEP2_TX_CTRL.read()]
}

/// The state of the link, with the endpoints' control registers as they were read.
#[inline(never)]
fn state_of(
    stream: Option<&Stream>,
    sides: [&Aside; 2],
    later: &Later,
    [stream_ctrl, command_ctrl, reply_ctrl]: [u32; 3],
) -> State {
    let side = |side: &Aside, event: Event| {
        let (armed, repeats, counts) = side.stands();
        SideState {
            armed: armed.map(|armed| armed.to_le_bytes()[0]),
            repeats,
            counts,
            later: later.has(event),
        }
    };
    State {
        registers: failure::Registers {
            usb_status: USB_STATUS.read(),
            usb_control: USB_CONTROL.read(),
            link_status: LINK_STATUS.read(),
            link_ctrl: LINK_CTRL.read(),
            link_flags: LINK_INT_FLAG.read(),
            uep_cfg: UEP_CFG.read(),
            link_err_count: LINK_ERR_CNT.read(),
            stream_ctrl,
            command_ctrl,
            reply_ctrl,
            control_rx: UEP0_RX_CTRL.read(),
            control_tx: UEP0_TX_CTRL.read(),
        },
        stream: stream.map(Stream::state),
        command: side(sides[0], Event::COMMAND),
        reply: side(sides[1], Event::REPLY),
    }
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

/// In the control register: answer with a STALL (`usb3-research.md`, section 5.4).
const STREAM_STALL: u32 = 2 << 26;

/// What a traced stream counted and summed, by the places `dla_fw usb3 trace` names (#356).
static TRACE: [AtomicU32; 75] = [const { AtomicU32::new(0) }; 75];

#[inline(always)]
fn count(at: usize, more: u32) {
    if let Some(place) = TRACE.get(at) {
        place.store(place.load(Relaxed).wrapping_add(more), Relaxed);
    }
}

/// What one event of a traced stream was.
struct Traced {
    went: u32,
    unsent: u32,
    frames_missing: bool,
    stands: bool,
    readings: u32,
    there: bool,
    settled: u32,
    times: [u32; 7],
    path: usize,
    noticed: u32,
    armed: u32,
}

/// Fifteen of the counts.
pub fn trace_page(page: u8) -> [u32; 15] {
    core::array::from_fn(|index| {
        TRACE.get(usize::from(page) * 15 + index).map_or(0, |place| place.load(Relaxed))
    })
}

/// How often the stream's endpoint is looked at before the loop looks at the rest: some tens
/// of microseconds.
const STREAM_LOOKS: u32 = 64;
/// At every so many of these looks a burst that stands without an event is looked for.
const LOST_EVERY: u32 = 8;

/// The stream's buffer: one burst of sixteen packets, in RAMX where the FPGA loader has its
/// ring on USB 2.
const STREAM_BUFFER: u32 = 0x2002_1000;

impl Port {
    /// Switches the block on. The USB 2 device must be off.
    #[inline(never)]
    pub fn start(serve: Serve) -> Self {
        Self::start_with(serve, LINK_CFG_USUAL)
    }

    /// The same, with another link configuration than the usual one.
    #[inline(never)]
    pub fn start_with(serve: Serve, link_cfg: u32) -> Self {
        let mut trial = Trial::new();
        if serve != Serve::Link {
            trial.survey = RECORD_LAST;
        }
        start(&mut trial, serve, link_cfg);
        let behaviour = failures().behaviour();
        SPACED.store(behaviour & SPACED_READY != 0, Relaxed);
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
            looked: now(),
            behaviour,
            later: Later::default(),
            silence: Silence::default(),
            heard: false,
            silent: false,
            replied: now(),
            unarmed_ms: 0,
            rests: Rests::default(),
            turned: now(),
            away_from: 0,
        }
    }

    /// Notes a step for the record of a failure.
    #[cold]
    #[inline(never)]
    fn step(&self, step: Step, detail: u8, at: u32) {
        let met = self.stream.as_ref().map(|stream| stream.met(at));
        failures().step(step, detail, at, met.as_ref());
    }

    /// Something went wrong: has the record made, with the endpoints' control registers as they
    /// were read, unless one is held already.
    #[cold]
    #[inline(never)]
    fn trouble(&self, reason: Reason, detail: u32, controls: [u32; 3]) {
        let state = state_of(self.stream.as_ref(), [&self.command, &self.reply], &self.later, controls);
        failures().trouble(reason, detail, &state, now());
    }

    /// The link was reset or went down.
    #[cold]
    #[inline(never)]
    fn link_trouble(&self, flags: u32) {
        self.stream_moved();
        if self.stream.is_some() {
            self.trouble(Reason::LinkLost, flags, bulk_controls());
        } else if self.ep0.configuration != 0 {
            self.trouble(Reason::LinkReset, flags, bulk_controls());
        }
    }

    /// Whether the stream that runs asks for nothing of the record in the loop (#356).
    #[inline(always)]
    pub fn spares_record(&self) -> bool {
        self.stream.as_ref().is_some_and(|stream| stream.order & NO_RECORD != 0)
    }

    /// Whether the burst that was told of again has been taken since, which lets its record go.
    fn stream_moved(&self) {
        if let Some(stream) = &self.stream {
            failures().stream_at(stream.number, stream.burst.waiting);
        }
    }

    /// Looks for what no event says: a reply the host does not take while a stream runs, and a
    /// command endpoint that is not armed. Once in a millisecond or less often.
    #[inline(never)]
    pub fn watch(&mut self, passed_ms: u32) {
        if self.spares_record() {
            return;
        }
        self.stream_moved();
        if self.stream.is_some()
            && self.reply.stands().0.is_some()
            && !self.later.has(Event::REPLY)
            && ticks_since(self.replied) > REPLY_LEFT_MS * TICKS_PER_MS
        {
            self.trouble(Reason::ReplyLeft, 0, bulk_controls());
        }
        let unarmed = self.ep0.configuration != 0 && self.command.stands().0.is_none();
        let before = self.unarmed_ms;
        self.unarmed_ms = if unarmed { before.saturating_add(passed_ms) } else { 0 };
        if before < UNARMED_MS && self.unarmed_ms >= UNARMED_MS {
            self.trouble(Reason::CommandUnarmed, 0, bulk_controls());
        }
        if self.behaviour & ARMS_AGAIN != 0
            && self.stream.is_some()
            && !self.later.has(Event::COMMAND)
            && self.rests.is_due(passed_ms, self.command.stands().0)
            && self.command.again(&mut Registers, Event::COMMAND)
        {
            self.command.arm(take_command(true));
        }
        if self.behaviour & LAST_WENT != 0
            && let Some(stream) = &mut self.stream
            && stream.burst.waiting < stream.packets
            && ticks_since(stream.burst.armed) >= TICKS_PER_MS
            && stream.burst.last_went(&mut Registers)
        {
            self.burst_gone(now(), !self.later.any());
        }
        let burst = self.stream.as_ref().filter(|stream| stream.burst.waiting != 0);
        let reply = self.reply.stands().0.map(|armed| (u32::MAX, armed));
        let waits = burst.map(|stream| (stream.number, stream.burst.waiting)).or(reply);
        let heard = core::mem::take(&mut self.heard);
        if self.silence.lasts(passed_ms, waits, heard)
            && self.behaviour & RESTARTS_SILENT != 0
            && !self.silent
        {
            // the loop outside takes the link for lost and starts it afresh (`link.rs`)
            self.silent = true;
            let sides = [&self.command, &self.reply];
            let state = state_of(self.stream.as_ref(), sides, &self.later, bulk_controls());
            failures().silent(SILENT_MS, &state, now());
        }
    }

    /// Starts sending on the stream endpoint: a test pattern, or the frames that come from
    /// the FPGA. The link must be set up; for a relay the HSPI block must be on, with its two
    /// buffers in turn.
    #[inline(never)]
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
            burst: Burst::new(now()),
            relay,
            stops: 0,
            nudged: u32::MAX,
            patience: Patience::default(),
            away: 0,
            busy: 0,
            events: 0,
            arm_ticks: test.arm_ticks(TICKS_PER_MS),
            crossed: 0,
            lost: 0,
            order: test.order,
            fresh: 3,
        });
        self.away_from = 0;
        for place in &TRACE {
            place.store(0, Relaxed);
        }
        self.step(Step::StreamStarted, test.packets, now());
        self.send_burst();
    }

    /// Arms the next burst of the stream and tells the host. In a relay, only once all its
    /// frames have come; until then no burst waits.
    #[inline(always)]
    fn send_burst(&mut self) {
        let Some(stream) = &mut self.stream else { return };
        let base = if let Some(relay) = &stream.relay {
            if !relay.ring.burst_ready() {
                stream.burst.waiting = 0;
                return;
            }
            slot_address(relay.ring.burst_slot())
        } else {
            // SAFETY: the first word of the stream's buffer; no burst is armed.
            unsafe { write_volatile(STREAM_BUFFER as *mut u32, stream.number) };
            STREAM_BUFFER
        };
        stream.burst.start(&mut Registers, base, stream.packets);
    }

    /// Tells the host again that the stream waits, when nothing was taken for a while: a
    /// "ready" can be lost while the link is not in U0.
    #[inline(never)]
    fn nudge_stream(&mut self) {
        let Some(stream) = &mut self.stream else { return };
        if ticks_since(stream.burst.armed) < NUDGE_MS * TICKS_PER_MS {
            return;
        }
        stream.burst.armed = now();
        let waiting = stream.burst.waiting;
        let armed = (waiting != 0).then_some((stream.number << 5) | waiting);
        match stream.patience.look(armed) {
            Look::Leave => {}
            // A host that takes nothing for two seconds has given the stream up. Going on
            // telling it would leave the endpoint armed under whatever the host does next.
            // A program that is still there, frozen for those two seconds, would wait for
            // ever: the endpoint is halted, so that its read fails. Starting the endpoint
            // again, or the next stream, clears it.
            Look::GiveUp => {
                failures().given_up();
                self.halt_stream(STREAM_GIVEN_UP);
            }
            Look::TellAgain => {
                // noted once for a burst, however long the host stays away
                if stream.nudged != stream.number {
                    let number = stream.number;
                    stream.nudged = number;
                    self.trial.note_last(STREAM_NUDGED, number);
                    self.step(Step::ToldAgain, waiting.to_le_bytes()[0], now());
                    self.trouble(Reason::ToldAgain, 0, bulk_controls());
                }
                let again = self.behaviour & ARMS_AGAIN != 0
                    && self
                        .stream
                        .as_mut()
                        .is_some_and(|stream| stream.burst.again(&mut Registers, stream.packets));
                if !again {
                    tell_host(0x7 | (waiting << 6));
                }
            }
        }
    }

    /// Ends a stream the host is not going to finish, leaves its endpoint quiet and notes why.
    fn drop_stream(&mut self, why: u8) {
        if let Some(stream) = self.end_stream() {
            UEP1_TX_CTRL.write(UEP1_TX_CTRL.read() & SEQUENCE);
            self.trial.note_last(why, stream.number);
            failures().stream_ends();
            failures().step(Step::StreamEnded, why, now(), Some(&stream.met(now())));
        }
    }

    /// Ends the stream, and a relay with it: the HSPI block's buffers are pointed back where
    /// the commands read them. Frames still on their way go there.
    #[inline(never)]
    fn end_stream(&mut self) -> Option<Stream> {
        let stream = self.stream.take();
        if stream.as_ref().is_some_and(|stream| stream.relay.is_some()) {
            relay::done();
        }
        if let Some(stream) = &stream {
            let crossed = stream.crossed.wrapping_add(stream.burst.crossed);
            let lost = stream.lost.wrapping_add(stream.burst.lost);
            for (kind, times) in [(EVENTS_CROSSED, crossed), (EVENTS_LATE, lost)] {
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
    fn serve_stream(&mut self) {
        if self.stream.as_ref().is_some_and(|stream| stream.order != 0) {
            self.serve_variant();
        } else {
            self.serve_usual();
        }
    }

    /// [`Self::serve_usual`] for the bench's variants (#356), timed and counted when asked for.
    #[unsafe(link_section = ".data.stream")]
    #[inline(never)]
    fn serve_variant(&mut self) {
        let Some(stream) = &self.stream else { return };
        let order = stream.order;
        let traced = order & TRACED != 0;
        let search = self.behaviour & NO_SEARCH == 0 && order & NEVER_UNSURE == 0;
        if traced && self.away_from != 0 {
            let away = self.away_from.wrapping_sub(now());
            count(72, 1);
            count(73, away);
            TRACE[74].store(TRACE[74].load(Relaxed).max(away), Relaxed);
        }
        self.away_from = 0;
        for look in 0..STREAM_LOOKS {
            let Some(stream) = &mut self.stream else { return };
            let status = USB_STATUS.read();
            if traced && stream.fresh < 3 {
                if stream.fresh == 0 {
                    count(71, ticks_since(stream.burst.armed));
                }
                if status & TRANSACTION != 0 {
                    count(68 + stream.fresh, 1);
                }
                stream.fresh += 1;
            }
            if Event::STREAM.is_named_by(status) {
                self.variant_event(false);
                if self.later.any() {
                    break;
                }
                continue;
            }
            if order & NEVER_UNSURE == 0
                && (look % LOST_EVERY == 0 || stream.burst.is_unsure())
                && status & TRANSACTION == 0
                && stream.burst.finds(&mut Registers, search)
            {
                self.variant_event(true);
                if self.later.any() {
                    break;
                }
                continue;
            }
            if let Some(stream) = &mut self.stream
                && let Some(relay) = &mut stream.relay
            {
                relay_look(relay);
                if stream.burst.waiting == 0 && relay.ring.burst_ready() {
                    self.send_burst();
                }
            }
            if status & (TRANSACTION | USB_LINK_PACKET) != 0 || LINK_INT_FLAG.read() != 0 {
                break;
            }
        }
        if traced {
            self.away_from = now() | 1;
        }
    }

    /// [`Self::stream_event`] in a variant.
    #[unsafe(link_section = ".data.stream")]
    #[inline(never)]
    fn variant_event(&mut self, late: bool) {
        let block = &mut Registers;
        let noticed = now();
        let Some(stream) = &mut self.stream else { return };
        let order = stream.order;
        let traced = order & TRACED != 0;
        if order & NEVER_UNSURE != 0 {
            stream.burst.sure();
        }
        let first = block.control(Event::STREAM);
        let mut times = [noticed; 7];
        let mut mark = |step: usize| {
            if traced && let Some(time) = times.get_mut(step) {
                *time = now();
            }
        };
        mark(0);
        let went = stream.burst.went(first);
        let settled = stream.burst.settled;
        let Some(mut event) = stream.burst.ended_from(block, late, first) else {
            if traced {
                count(1, 1);
            }
            return;
        };
        mark(1);
        let armed = stream.burst.armed;
        let mut readings = 0;
        let mut stands = true;
        let mut there = false;
        let path;
        let at_once = !self.later.any();
        let fast = at_once && stream.burst.is_whole(event) && stream.left.is_none_or(|left| left > 1);
        let mut base = None;
        let waits_for_frames = fast;
        if fast {
            if let Some(relay) = &mut stream.relay {
                if let Some(slot) = relay.ring.burst_after_ready() {
                    stands = loop {
                        let control = block.control(Event::STREAM);
                        let waited = ticks_since(noticed);
                        readings += 1;
                        if control == event && waited >= stream.arm_ticks {
                            break true;
                        }
                        if waited >= stream.arm_ticks + SETTLE_TICKS {
                            break false;
                        }
                        event = control;
                    };
                    if stands && stream.burst.is_whole(event) {
                        base = Some(slot_address(slot));
                    } else {
                        event = UEP1_TX_CTRL.read();
                    }
                }
            } else {
                let number = stream.number.wrapping_add(1);
                // SAFETY: the first word of the stream's buffer; the burst has gone.
                unsafe { write_volatile(STREAM_BUFFER as *mut u32, number) };
                base = Some(STREAM_BUFFER);
            }
        }
        mark(2);
        if let Some(base) = base {
            there = stream.burst.follow_as(block, (event, base, stream.packets), order, &mut mark);
            if let Some(relay) = &mut stream.relay {
                relay.ring.burst_taken();
            }
            stream.followed(armed, noticed);
            path = 0;
        } else {
            stream.burst.take_as(block, event, order);
            stream.away = stream.away.wrapping_add(ticks_since(armed));
            stream.events = stream.events.wrapping_add(1);
            let waiting = stream.burst.waiting;
            let unsent = (event >> 16) & 0x1F;
            if unsent != waiting {
                #[allow(clippy::cast_possible_truncation)]
                self.trial.note_last(STREAM_MISCOUNTED | (unsent as u8 & 0x1F), waiting);
            }
            if waiting != 0 {
                stream.stops = stream.stops.wrapping_add(1);
                stream.burst.rest(block, stream.packets);
                stream.busy = stream.busy.wrapping_add(ticks_since(noticed));
                path = 3;
            } else {
                self.variant_gone(noticed, at_once);
                path =
                    if self.stream.as_ref().is_some_and(|stream| stream.burst.waiting == 0) { 2 } else { 1 };
            }
        }
        if traced {
            let seen = Traced {
                went,
                unsent: (first >> 16) & 0x1F,
                frames_missing: path != 0 && stands && at_once && waits_for_frames,
                stands,
                readings,
                there,
                settled,
                times,
                path: if late { 4 } else { path },
                noticed,
                armed,
            };
            self.sum_up(&seen);
        }
    }

    #[inline(never)]
    fn sum_up(&mut self, seen: &Traced) {
        let Some(stream) = &mut self.stream else { return };
        let (noticed, times) = (seen.noticed, &seen.times);
        count(0, 1);
        count(8 + seen.went.min(5) as usize, 1);
        count(14 + seen.unsent.min(4) as usize, 1);
        count(2, u32::from(seen.frames_missing));
        count(3, u32::from(!seen.stands));
        count(4, seen.readings);
        count(5, u32::from(seen.there));
        let gone_after = times[0].wrapping_sub(times[1]);
        if gone_after > 6 || stream.burst.settled != seen.settled {
            count(6, 1);
            count(7, gone_after);
        }
        const USUAL: [usize; 7] = [0, 1, 2, 3, 4, 5, 6];
        const QUIET: [usize; 7] = [0, 1, 2, 4, 5, 3, 6];
        let steps = if stream.order & QUIET_FIRST == 0 { &USUAL } else { &QUIET };
        let mut last = noticed;
        for &step in steps.iter().take(if seen.path == 0 { 7 } else { 3 }) {
            let time = times.get(step).copied().unwrap_or(last);
            count(19 + step, last.wrapping_sub(time));
            last = time;
        }
        let busy = if stream.burst.waiting != 0 {
            noticed.wrapping_sub(stream.burst.armed)
        } else {
            ticks_since(noticed)
        };
        count(26 + seen.path, 1);
        count(31 + seen.path, busy);
        count(36 + (busy * 2 / TICKS_PER_US).min(15) as usize, 1);
        let away = seen.armed.wrapping_sub(noticed) / TICKS_PER_US;
        count(52 + away.clamp(8, 23) as usize - 8, 1);
        stream.fresh = 0;
    }

    /// [`Self::burst_gone`], once more only where it is called for a variant.
    #[inline(never)]
    fn variant_gone(&mut self, noticed: u32, at_once: bool) {
        self.burst_gone(noticed, at_once);
    }

    /// While a stream runs, its endpoint is looked at (see [`Self::serve_stream`]).
    #[unsafe(link_section = ".data.stream")]
    #[inline(never)]
    fn serve_usual(&mut self) {
        let search = self.behaviour & NO_SEARCH == 0;
        for look in 0..STREAM_LOOKS {
            let Some(stream) = &mut self.stream else { return };
            let status = USB_STATUS.read();
            if Event::STREAM.is_named_by(status) {
                self.stream_event(false);
                if self.later.any() {
                    return;
                }
                continue;
            }
            if (look % LOST_EVERY == 0 || stream.burst.is_unsure())
                && status & TRANSACTION == 0
                && stream.burst.finds(&mut Registers, search)
            {
                self.stream_event(true);
                if self.later.any() {
                    return;
                }
                continue;
            }
            if let Some(stream) = &mut self.stream
                && let Some(relay) = &mut stream.relay
            {
                relay_look(relay);
                if stream.burst.waiting == 0 && relay.ring.burst_ready() {
                    self.send_burst();
                }
            }
            if status & (TRANSACTION | USB_LINK_PACKET) != 0 || LINK_INT_FLAG.read() != 0 {
                return;
            }
        }
    }

    /// The host took packets of the stream; `late` when their event was lost.
    #[unsafe(link_section = ".data.stream")]
    #[inline(never)]
    fn stream_event(&mut self, late: bool) {
        // What the block says of the burst, then the endpoint is made quiet and the event
        // acknowledged, and only then is anything armed again.
        let block = &mut Registers;
        let noticed = now();
        let Some(stream) = &mut self.stream else {
            UEP1_TX_CTRL.write(UEP1_TX_CTRL.read() & SEQUENCE);
            acknowledge(block, Event::STREAM);
            return;
        };
        let Some(mut event) = stream.burst.ended(block, late) else { return };
        let armed = stream.burst.armed;
        // The usual case first and with as little as can be before the host is told: the
        // burst has gone whole and another follows. Events that wait for this end come first.
        let at_once = !self.later.any();
        if at_once
            && stream.burst.is_whole(event)
            && let Some(left) = stream.left
            && left > 1
            && stream.relay.is_none()
        {
            let number = stream.number.wrapping_add(1);
            // SAFETY: the first word of the stream's buffer; the burst has gone.
            unsafe { write_volatile(STREAM_BUFFER as *mut u32, number) };
            stream.burst.follow(block, event, STREAM_BUFFER, stream.packets);
            stream.followed(armed, noticed);
            return;
        }
        // The relay's usual case: the burst has gone whole, another follows and its frames are
        // all in the ring. Right at its event the block's registers are not final, and an
        // address written in the first 0.3 µs is at times taken bursts later
        // (firmware/usb3-research.md): so the register is read until two readings agree and the
        // least time has passed, and only then is the next burst armed, before any bookkeeping.
        if at_once
            && stream.burst.is_whole(event)
            && stream.left.is_none_or(|left| left > 1)
            && let Some(relay) = &mut stream.relay
            && let Some(slot) = relay.ring.burst_after_ready()
        {
            let steady = stream.burst.steady(block, event, noticed, stream.arm_ticks);
            if let Some(control) = steady
                && stream.burst.is_whole(control)
            {
                stream.burst.follow(block, control, slot_address(slot), stream.packets);
                relay.ring.burst_taken();
                stream.followed(armed, noticed);
                return;
            }
            event = UEP1_TX_CTRL.read();
        }
        stream.burst.take(block, event);
        stream.away = stream.away.wrapping_add(ticks_since(armed));
        stream.events = stream.events.wrapping_add(1);
        // The block's own count of unsent packets is at times one too high after the host
        // stopped a burst: resuming by it sent one packet twice.
        let waiting = stream.burst.waiting;
        let unsent = (event >> 16) & 0x1F;
        if unsent != waiting {
            #[allow(clippy::cast_possible_truncation)]
            self.trial.note_last(STREAM_MISCOUNTED | (unsent as u8 & 0x1F), waiting);
        }
        if waiting != 0 {
            // The host stopped in the middle of the burst.
            stream.stops = stream.stops.wrapping_add(1);
            stream.burst.rest(block, stream.packets);
            stream.busy = stream.busy.wrapping_add(ticks_since(noticed));
            return;
        }
        self.burst_gone(noticed, at_once);
    }

    /// The burst has gone whole and its endpoint is quiet: counts it, and arms the next with
    /// `at_once` when its frames are there.
    #[inline(always)]
    fn burst_gone(&mut self, noticed: u32, at_once: bool) {
        let Some(stream) = &mut self.stream else { return };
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
            let (stops, events, settled) = (stream.stops, stream.events.max(1), stream.burst.settled);
            let (away, busy) = (stream.away / events, stream.busy / events);
            let relayed = stream.relay.as_ref().map(|relay| (relay.trouble, relay.starved));
            self.end_stream();
            // all of it was taken
            failures().stream_at(u32::MAX, 0);
            self.trial.note_last(STREAM_ENDED, stops);
            failures().step(Step::StreamEnded, STREAM_ENDED, now(), None);
            self.trial.note_last(STREAM_UNSETTLED, settled);
            self.trial.note_last(STREAM_AWAY_TICKS, away);
            self.trial.note_last(STREAM_BUSY_TICKS, busy);
            if let Some((trouble, starved)) = relayed {
                self.trial.note_last(STREAM_TROUBLE, trouble);
                self.trial.note_last(STREAM_STARVED, starved);
            }
        } else if at_once {
            self.send_burst();
            if let Some(stream) = &mut self.stream
                && stream.burst.waiting == 0
                && let Some(relay) = &mut stream.relay
            {
                relay.starved = relay.starved.wrapping_add(1);
            }
            if let Some(stream) = &mut self.stream {
                stream.busy = stream.busy.wrapping_add(ticks_since(noticed));
            }
        }
    }

    /// Handles one event on the command or the reply endpoint (`usb3-research.md`, section 5);
    /// `late` when it was lost. Returns whether a command arrived. What is noted of it is noted
    /// after the host has been told.
    fn bulk_event(
        &mut self,
        event: Event,
        late: bool,
        put_off: bool,
        command: &mut dyn FnMut(&[u8], &mut [u8; REPLY_BYTES]) -> bool,
    ) -> bool {
        let block = &mut Registers;
        let noticed = now();
        self.heard = true;
        let reply_taken = event == Event::REPLY;
        let which = if reply_taken { 3 } else { 2 };
        let side = if reply_taken { &mut self.reply } else { &mut self.command };
        let ended = side.ended(block, event, late);
        // one that was put off or held has been acknowledged already
        let acknowledged = put_off || ended.is_none();
        let Some(control) = ended.or_else(|| self.held(event, which, noticed)) else { return false };
        let packet = command_packet();
        let code = packet.get(1).copied().unwrap_or(0);
        let relaying = self.stream.as_ref().is_some_and(|stream| stream.relay.is_some());
        let during = (relaying && !reply_taken).then(|| during_relay(packet));
        if during == Some(DuringRelay::EndsIt) {
            self.stream_moved();
            self.drop_stream(STREAM_RESET);
            if acknowledged {
                // the next turn takes it from here again
                self.later.put(event, noticed);
            }
            // the design is stopped first; the next turn takes the command, whose event stays
            // unacknowledged until then, or which is found again without one
            self.orphaned = true;
            return false;
        }
        let side = if reply_taken { &mut self.reply } else { &mut self.command };
        // what is there after one that was acknowledged before has not crossed it
        let crossed = side.take(block, event, control) && !acknowledged;
        if let Some(stream) = &mut self.stream {
            stream.crossed = stream.crossed.wrapping_add(u32::from(crossed));
            stream.lost = stream.lost.wrapping_add(u32::from(late));
        }
        if crossed {
            failures().crossed();
        }
        if late {
            self.step(Step::Lost, which, noticed);
        }
        if reply_taken {
            // the reply has gone: nothing more to send until the next one
            self.step(Step::ReplyTaken, sequence(control), noticed);
            failures().reply_taken();
            return false;
        }
        // SAFETY: RAMX set aside for the reply; the block reads it only while it is armed, which
        // it is not here.
        let reply = unsafe { &mut *(REPLY_BUFFER as *mut [u8; REPLY_BYTES]) };
        let answered = match during {
            Some(DuringRelay::Refused) => refuse_relaying(packet, reply),
            _ => command(packet, reply),
        };
        // a command may have switched it; the packet itself is gone once the endpoint is armed
        self.behaviour = failures().behaviour();
        SPACED.store(self.behaviour & SPACED_READY != 0, Relaxed);
        if answered {
            self.replied = now();
            self.reply.arm(send_reply());
        }
        self.command.arm(take_command(true));
        self.step(Step::Command, code, noticed);
        if answered {
            self.step(
                Step::Answered,
                self.reply.stands().0.map_or(0xFF, |armed| armed.to_le_bytes()[0]),
                now(),
            );
        }
        true
    }

    /// An event of the command's or the reply's endpoint was held for a second report: with
    /// [`HELD_LOOKS_AGAIN`], whether it was a real one after all.
    #[cold]
    #[inline(never)]
    fn held(&mut self, event: Event, which: u8, noticed: u32) -> Option<u32> {
        self.step(Step::Held, which, noticed);
        if self.behaviour & HELD_LOOKS_AGAIN == 0 {
            return None;
        }
        let reply = event == Event::REPLY;
        let side = if reply { &self.reply } else { &self.command };
        match side.look_again(&mut Registers, event) {
            Again::Nothing => None,
            Again::Tell => {
                tell_host(if reply { REPLY_READY } else { COMMAND_READY });
                None
            }
            Again::Real(control) => Some(control),
        }
    }

    /// Handles the events that waited for the end of a burst, and then arms the next one.
    #[cold]
    #[inline(never)]
    fn serve_later(&mut self, command: &mut dyn FnMut(&[u8], &mut [u8; REPLY_BYTES]) -> bool) -> bool {
        let burst_out = self.stream.as_ref().is_some_and(|stream| stream.burst.waiting != 0);
        if !self.later.is_due(&mut Registers, burst_out) {
            return false;
        }
        let mut arrived = false;
        if let Some((event, control)) = self.later.take_control() {
            self.control_event(event, Some(control));
        }
        for event in self.later.take() {
            arrived |= self.bulk_event(event, false, true, command);
        }
        if !burst_out {
            self.send_burst();
        }
        arrived
    }

    /// Looks for a command or a reply taken whose event was lost (`events.rs`), with a stream or
    /// without: nothing else would arm the endpoint again before the link comes up anew. Called
    /// while no event waits. Returns whether a command arrived.
    fn look_for_lost(&mut self, command: &mut dyn FnMut(&[u8], &mut [u8; REPLY_BYTES]) -> bool) -> bool {
        if ticks_since(self.looked) < LOOK_US * TICKS_PER_US {
            return false;
        }
        self.looked = now();
        let search = self.behaviour & NO_SEARCH == 0;
        // one that waits for the end of a burst is not lost
        if !self.later.has(Event::REPLY) && self.reply.finds(&mut Registers, Event::REPLY, search) {
            self.bulk_event(Event::REPLY, true, false, command);
        }
        !self.later.has(Event::COMMAND)
            && self.command.finds(&mut Registers, Event::COMMAND, search)
            && self.bulk_event(Event::COMMAND, true, false, command)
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
    #[inline(never)]
    fn halt_stream(&mut self, why: u8) {
        if self.stream.is_none() {
            return;
        }
        self.drop_stream(why);
        UEP1_TX_CTRL.write((UEP1_TX_CTRL.read() & SEQUENCE) | STREAM_STALL);
        tell_host(0x7 | (1 << 6));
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

    /// Whether training failed, the partner went away or the block went silent.
    pub fn lost(&self) -> bool {
        self.trial.ended & LINK_DISABLED != 0 || self.partner_left || self.silent
    }

    /// Does what the link and the endpoints ask for since the last call. `command` gets a
    /// packet that arrived on the command endpoint and says whether the reply it wrote is to
    /// be sent. Returns whether a command arrived. With an endpoint served, only the link's
    /// larger events and each kind of request are noted.
    pub fn turn(&mut self, command: &mut dyn FnMut(&[u8], &mut [u8; REPLY_BYTES]) -> bool) -> bool {
        const LARGER: u32 = READY | INACTIVE | DISABLED | WARM_RESET | HOT_RESET;
        self.serve_stream();
        let turned = now();
        if !self.spares_record() {
            failures().turn();
            failures().pass(self.turned.wrapping_sub(turned));
        }
        self.turned = turned;
        let mut arrived = self.later.any() && self.serve_later(command);
        let enumerate = self.serve != Serve::Link;
        let ms = self.ms();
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
                    self.link_trouble(flags);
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
        // the link's larger events and its recoveries; the others come at every start or are the
        // host's saving of power
        for (flag, bit) in [(READY, 0), (RECOVERY, 1), (INACTIVE, 2), (WARM_RESET, 13), (HOT_RESET, 15)] {
            if flags & flag != 0 {
                failures().link_step(bit, now());
            }
        }
        if flags & (INACTIVE | DISABLED | WARM_RESET | HOT_RESET) != 0 && self.serve == Serve::Commands {
            self.link_trouble(flags);
        }
        if flags & (WARM_RESET | HOT_RESET) != 0 {
            self.later.clear();
            self.drop_stream(STREAM_RESET);
            // the sequence numbers start again, and nothing is armed until the host sets it up
            self.command.disarm();
            self.reply.disarm();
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
            let burst_out = self.stream.as_ref().is_some_and(|stream| stream.burst.waiting != 0);
            let waits = self.behaviour & BETWEEN_BURSTS != 0 && burst_out;
            match event {
                Event::CONTROL_OUT | Event::CONTROL_IN if waits => {
                    self.heard = true;
                    self.later.put_control(&mut Registers, event);
                }
                Event::CONTROL_OUT | Event::CONTROL_IN => self.control_event(event, None),
                Event::STREAM if commands && self.stream.as_ref().is_some_and(|stream| stream.order != 0) => {
                    self.variant_event(false);
                }
                Event::STREAM if commands => self.stream_event(false),
                Event::COMMAND | Event::REPLY if commands => {
                    if waits {
                        let reply = event == Event::REPLY;
                        let side = if reply { &mut self.reply } else { &mut self.command };
                        if side.put_off(&mut Registers, event) {
                            failures().crossed();
                        }
                        self.later.put(event, now());
                        self.step(Step::Later, if reply { 3 } else { 2 }, now());
                    } else {
                        arrived |= self.bulk_event(event, false, false, command);
                    }
                }
                // an endpoint that is not served
                event => {
                    acknowledge(&mut Registers, event);
                }
            }
        } else if self.serve == Serve::Commands {
            arrived |= self.look_for_lost(command);
        }
        self.nudge_stream();
        arrived
    }

    /// Handles one event of endpoint 0, and what it asks for of the other endpoints. `kept` as
    /// [`endpoint0`] has it.
    #[inline(never)]
    fn control_event(&mut self, event: Event, kept: Option<u32>) {
        self.heard = true;
        let commands = self.serve == Serve::Commands;
        let ms = self.ms();
        // what the request is about to clear
        let before = bulk_controls();
        let now_state = || state_of(self.stream.as_ref(), [&self.command, &self.reply], &self.later, before);
        let configured = self.ep0.configuration;
        let taken = event == Event::CONTROL_IN;
        endpoint0(&mut self.ep0, taken, kept, commands, &mut self.trial, ms, &now_state);
        self.note_control(configured, before);
        if core::mem::take(&mut self.ep0.stream_reset) {
            self.drop_stream(STREAM_RESET);
        }
        if core::mem::take(&mut self.ep0.commands_reset) {
            self.later.clear();
            // both cases have just written it with the number 0
            self.command.arm(0);
        }
        if core::mem::take(&mut self.ep0.replies_reset) {
            self.reply.disarm();
        }
    }

    /// Notes what a request on endpoint 0 did to the other endpoints, whose control registers read
    /// `before` until then. A stop of a stream is a sign of trouble only if more follows.
    #[cold]
    #[inline(never)]
    fn note_control(&mut self, configured: u8, before: [u32; 3]) {
        if self.ep0.configuration != configured {
            self.step(Step::Configured, self.ep0.configuration, now());
        }
        let Some(endpoint) = self.ep0.halt_cleared.take() else { return };
        self.step(Step::HaltCleared, endpoint, now());
        if endpoint != STREAM_ENDPOINT {
            self.trouble(Reason::HaltCleared, endpoint.into(), before);
        } else if self.stream.is_some() {
            self.stream_moved();
            self.trouble(Reason::HostStopped, 0, before);
        }
    }

    /// Switches the block off and gives what was seen.
    #[inline(never)]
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
#[inline(never)]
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
#[inline(never)]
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
