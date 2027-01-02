//! What the firmware meets outside the core: the memories, the timer, the USB 3 block with a
//! host behind it, and the HSPI block with a design behind it. Only what a stream and a relay
//! need is modelled, from the registers' description in `firmware/usb3-research.md`; every other
//! register keeps what was written to it.
//!
//! The times are the ones measured on the analyser (`firmware/usb3-research.md`): what a register
//! access costs, how long after the "ready" a burst's end is told, how fast frames come.

use std::cmp::Ordering;
use std::collections::VecDeque;

/// The core's clock.
pub const CYCLES_PER_US: u64 = 120;
const PACKET_BYTES: u32 = 1024;

/// What a register access costs beyond the instruction itself.
const USB_READ: u64 = 8;
const USB_WRITE: u64 = 4;
const OTHER_READ: u64 = 3;
const OTHER_WRITE: u64 = 2;
/// Code in the slower part of the memory takes one more cycle for four instructions.
const SLOW_CODE: u64 = 4;

/// The image starts here, as the bootloader would call it.
pub const IMAGE: u32 = 0x1000;
const CODE_BYTES: usize = 1 << 20;
const RAM: u32 = 0x2000_0000;
const RAM_BYTES: usize = 1 << 14;
const RAMX: u32 = 0x2002_0000;
const RAMX_BYTES: usize = 0x1_8000;
const BLOCKS: u32 = 0x4000_0000;
const BLOCKS_BYTES: usize = 0x1_0000;
const TIMER: u32 = 0xE000_F000;
const TIMER_COUNT: u32 = TIMER + 4;

/// Where the firmware has its buffers in RAMX: the commands, the control endpoint and the relay's
/// ring of one packet each.
const COMMAND_BUFFER: usize = 0x400;
const REPLY_BUFFER: usize = 0xA00;
const CONTROL_BUFFER: usize = 0x800;
const RING: u32 = RAMX + 0x1000;
/// The record of a failure and the last steps.
const FAILURES: u32 = RAMX + 0x0C40;
const RING_SLOTS: u32 = 48;

/// Registers, from the blocks' start.
const CREDIT_PORT: u32 = 0x1068;
const CREDIT_LINE: u32 = 1 << 23;
const PIN_LEVELS: u32 = 0x4006;
/// Port A's levels, and there the two lines that are high while the design sends.
const PORT_A: u32 = 0x1044;
const INCOMING: u32 = 1 << 6 | 1 << 18;
const HSPI: u32 = 0x6000;
const HSPI_CTRL: u32 = HSPI + 0x01;
const HSPI_FROM: u32 = HSPI + 0x04;
const HSPI_LENGTH: u32 = HSPI + 0x14;
const HSPI_USER: u32 = HSPI + 0x20;
const HSPI_FLAGS: u32 = HSPI + 0x28;
const HSPI_STATUS: u32 = HSPI + 0x29;
const HSPI_COUNTER: u32 = HSPI + 0x2B;
const USB: u32 = 0x8000;
const LINK_CTRL: u32 = USB + 0x04;
const LINK_INT_CTRL: u32 = USB + 0x08;
const LINK_FLAGS: u32 = USB + 0x0C;
const LINK_STATUS: u32 = USB + 0x10;
const USB_STATUS: u32 = USB + 0x24;
const USB_READY: u32 = USB + 0x44;
const CONTROL: u32 = USB + 0x78;
const CONTROL_IN: u32 = USB + 0x7C;
const STREAM_ADDRESS: u32 = USB + 0x80;
const STREAM: u32 = USB + 0x8C;
const COMMANDS: u32 = USB + 0x98;
const REPLIES: u32 = USB + 0x9C;

/// The block's control bit "send a frame", and its flags.
const SEND: u8 = 0x04;
const SENT: u8 = 0x01;
const RECEIVED: u8 = 0x02;
/// The kinds of three frames to the design.
const STOP_FRAME: u32 = 2;
const DESCRIBE_FRAME: u32 = 3;
const OUTPUTS_FRAME: u32 = 5;
const OUTPUTS_WORDS: u32 = 9;
/// Around a frame's words: the request, the header, the CRC (`gateware/fast` in simulation).
const AROUND_A_FRAME: u64 = 30;

const TRANSACTION: u32 = 1;
const TO_HOST: u32 = 1 << 12;
const STREAM_EVENT: u32 = TRANSACTION | 1 << 8 | TO_HOST;
const COMMAND_EVENT: u32 = TRANSACTION | 2 << 8;
const REPLY_EVENT: u32 = COMMAND_EVENT | TO_HOST;

const LINK_READY: u32 = 1 << 0;
const TERMINATION: u32 = 1 << 10;
/// A flag that no source names and the analyser sets.
const UNNAMED: u32 = 1 << 16;
const HOT_RESET: u32 = 1 << 15;
/// At this packet of a relay the link is reset or set up again.
const RESET_AT: u64 = 2000;

/// The flash controller's word that was read last: here always the factory block's.
const FLASH_WORD: usize = 0x1014;
/// Which pins of a port the MCU drives.
const DIRECTIONS: [u32; 2] = [0x1040, 0x1060];
/// What a run without bursts asks: describe, the supply on, the link to the FPGA on.
const ASKS: [&[u8]; 3] = [&[0x0A, 0xD0], &[0x0A, 0xD2, 1], &[0x0A, 0xDC, 1, 0x4B, 0x21]];

/// How the computer falls silent with an output on: its program is frozen or killed, or only slow.
#[derive(Clone, Copy, PartialEq)]
pub enum Silent {
    /// In the middle of a stream: the burst that is armed is not taken.
    Streaming,
    /// While the design sends nothing, as before a trigger.
    Waiting,
    /// It still takes every burst, but [`SLOW`] cycles late.
    Slow,
}

/// Just within the 2 s after which the firmware gives a stream up, and so many bursts of it take
/// longer than the outputs stay on without a word.
const SLOW: u64 = 1_900_000 * CYCLES_PER_US;
const SLOW_BURSTS: u32 = 4;

/// How long a capture with nothing to send is watched after the computer's last word, to see that
/// it goes on: longer than any time the firmware counts.
const KEPT: u64 = 8_000_000 * CYCLES_PER_US;

/// How many bursts go before the silence, from the reply to the command that set the outputs.
const BEFORE_SILENCE: u32 = 20;
/// The HSPI block's status of the last frame.
const WRONG_CRC: u8 = 2;
const WRONG_NUMBER: u8 = 4;
/// How the link drops a relay without the computer asking. It then sets the device up again and
/// reads no more.
#[derive(Clone, Copy, PartialEq)]
pub enum Reset {
    /// A hot reset, then the configuration. A warm reset is not modelled.
    Hot,
    /// The configuration alone.
    SetUp,
}

/// What the stream's endpoint answers with when it is halted.
const STALLED: u32 = 2;

/// Bursts before anything is counted.
const WARM_UP: u32 = 200;

/// Which part of the receive sequence register moves first when a good frame comes in, and how many
/// cycles before the other and the flag.
///
/// On a DLA-32 Plus the buffer moves first (#484). How much earlier was not measured, and the number
/// first is there for the firmware not to depend on the order.
#[derive(Clone, Copy)]
pub enum MovesFirst {
    Buffer(u64),
    Number(u64),
}

/// How a stream is asked for and what the host and the design do.
#[derive(Clone, Copy)]
pub struct Setup {
    /// The FPGA's frames; else the firmware's test stream.
    pub relay: bool,
    /// The packets in a burst.
    pub packets: u32,
    /// The firmware's behaviours that are switched on first (`failure.rs`).
    pub behaviour: u8,
    /// From a "ready" to the event at the burst's end.
    pub event_cycles: u64,
    /// The time one frame of 1,024 bytes takes on the link from the FPGA.
    pub frame_cycles: u64,
    /// How long the design has nothing to send after each frame, as at a lower sample rate.
    pub gap_cycles: u64,
    /// Of a thousand bursts, how many the host stops part-way.
    pub stops: u32,
    /// The link raises a flag that needs no answer this long after each "ready".
    pub flag_after: Option<u64>,
    /// Every how many bursts the host sends a command.
    pub ask_every: Option<u32>,
    /// That command sets the design's outputs, and the host has taken its reads back for so
    /// many cycles; else it is one that is refused beside a relay.
    pub outputs_in: Option<u64>,
    /// The design takes no frame.
    pub deaf: bool,
    /// At every so many frames to it the design asks to send its next block in the same moment.
    pub both_ask: Option<u32>,
    /// The computer falls silent after the first command that set the outputs.
    pub silent: Option<Silent>,
    /// The link drops the relay once it has run for a while.
    pub reset: Option<Reset>,
    /// Which frame of the relay, from 0, comes with a wrong CRC. The run then ends when the host has
    /// found the stream's endpoint halted and asked why.
    pub damaged: Option<u64>,
    /// Every so many frames of the relay one is reported as damaged first and then comes, as after
    /// both ends asked to send at once.
    pub again: Option<u64>,
    /// A frame that is reported as damaged turns the buffer that takes the next one, as a good one
    /// does. The CH569 did that for a wrong number; for a wrong CRC it is not known.
    /// With [`Setup::again`] the first such frame is also the design's last for now.
    pub turns: bool,
    /// Else the number and the buffer move together, with the flag.
    pub moves_first: Option<MovesFirst>,
    /// How many bursts are counted. With none the run ends when [`ASKS`] are answered.
    pub bursts: u32,
    /// What the factory block holds for the model, as the firmware reads it.
    pub model: [u8; 2],
}

/// What a run showed.
#[derive(Default, Clone, Copy)]
pub struct Seen {
    pub bursts: u32,
    pub cycles: u64,
    /// Cycles from the end of a burst that went whole to the next "ready", one entry a class of
    /// a quarter of a microsecond, the last one for everything above.
    answers: [u32; 32],
    /// The same cycles summed.
    answering: u64,
    /// Bursts armed with another packet than the next one.
    pub wrong: u32,
    /// How often the host was told of the control endpoint before that was armed.
    pub unready: u32,
    pub asked: u32,
    pub answered: u32,
    /// Outputs frames the design took right, each number once; frames that went out as another
    /// kind, as a block ended meanwhile; and the stops the firmware tried to send.
    pub set: u32,
    pub misread: u32,
    /// Blocks that gave way to a frame that was sent in the same moment.
    pub gave_way: u32,
    pub stops: u32,
    /// How long after the computer's last word the firmware began to switch the outputs off.
    pub off_after: Option<u64>,
    /// Cycles from the computer's last command to the first stop sent to the design.
    pub stopped_after: Option<u64>,
    /// Bursts that a slow computer took.
    pub late: u32,
    /// The packets the host had taken when it found the stream's endpoint halted.
    pub halted_after: Option<u64>,
    /// Byte 15 of the last reply: why describe says the relay ended.
    pub why: u8,
    /// Every reply the host took, and whether the MCU ever drove a pin of its two ports.
    pub replies: usize,
    pub drove: bool,
    /// The longest time in which nobody looked at the USB block.
    pub longest: u64,
}

impl Seen {
    /// The share of whole bursts whose end was answered within `quarters` of a microsecond.
    pub fn within(&self, quarters: usize) -> f64 {
        let all: u32 = self.answers.iter().sum();
        f64::from(self.answers.iter().take(quarters).sum::<u32>()) / f64::from(all.max(1))
    }

    /// The same time on average, in microseconds: the firmware's part of a burst.
    #[allow(clippy::cast_precision_loss)]
    pub fn answer_us(&self) -> f64 {
        let all: u32 = self.answers.iter().sum();
        self.answering as f64 / f64::from(all.max(1)) / CYCLES_PER_US as f64
    }

    #[allow(clippy::cast_precision_loss)]
    pub fn rate_mb(&self, packets: u32) -> f64 {
        let bytes = f64::from(self.bursts) * f64::from(packets * PACKET_BYTES);
        bytes * CYCLES_PER_US as f64 / self.cycles.max(1) as f64
    }
}

/// Something that happens at a cycle.
#[derive(Clone, Copy, PartialEq)]
enum Happens {
    Link,
    Request(usize),
    ControlTaken(usize),
    BurstTaken,
    ReplyTaken,
    Command,
    Flag,
    /// A frame to the design has gone.
    Sent,
}

pub struct Chip {
    pub cycles: u64,
    setup: Setup,
    code: Vec<u8>,
    ram: Vec<u8>,
    ramx: Vec<u8>,
    blocks: Vec<u8>,
    /// Instructions from the slower memory since the last extra cycle.
    slow: u64,
    planned: Vec<(u64, Happens)>,
    /// The events the USB block holds; the first one stands in its status.
    events: VecDeque<u32>,
    link_flags: u32,
    /// Commands the host still sends, in order.
    commands: VecDeque<Vec<u8>>,
    /// The next stage of the host's enumeration, as far as the firmware needs one.
    stage: usize,
    /// When each frame under way will have come.
    frames: VecDeque<u64>,
    last_frame: u64,
    /// The frames that have come.
    came: u64,
    /// The frames the MCU sent.
    sends: u32,
    /// The next one was reported as damaged and comes again.
    reported: bool,
    random: u32,
    /// The number of the last block that came: it takes the place of a user field.
    block: u32,
    /// When the design that takes no frame was sent one.
    unheard: Option<u64>,
    /// Bursts left until the computer is silent, and when it last took anything.
    until_silent: Option<u32>,
    heard: u64,
    /// Packets of the running burst, and all that the host has taken.
    burst: u32,
    taken: u64,
    /// When the last whole burst ended, until the next "ready".
    ended: Option<u64>,
    readies: u32,
    looked: u64,
    counted_from: u64,
    pub seen: Seen,
}

impl Chip {
    pub fn new(image: &[u8], setup: Setup) -> Result<Self, String> {
        let start = IMAGE as usize;
        let mut code = vec![0; CODE_BYTES];
        code.get_mut(start..start + image.len()).ok_or("the image is too long")?.copy_from_slice(image);
        let mut blocks = vec![0; BLOCKS_BYTES];
        blocks[FLASH_WORD..FLASH_WORD + 2].copy_from_slice(&setup.model);
        let [packets, ..] = setup.packets.to_le_bytes();
        let stream = [0x0A, 0xDB, packets, u8::from(setup.relay), 0, 0, 0x10, 0];
        Ok(Self {
            cycles: 0,
            setup,
            code,
            ram: vec![0; RAM_BYTES],
            ramx: vec![0; RAMX_BYTES],
            blocks,
            slow: 0,
            planned: Vec::new(),
            events: VecDeque::new(),
            link_flags: 0,
            // the HSPI block is set up for the design first
            commands: if setup.bursts == 0 {
                ASKS.map(<[u8]>::to_vec).into()
            } else {
                let behave = vec![0x0A, 0xDD, 2, setup.behaviour];
                let first = (setup.behaviour != 0).then_some(behave);
                first.into_iter().chain([vec![0x0A, 0xDC, 1, 0x4B, 0x21], stream.to_vec()]).collect()
            },
            stage: 0,
            frames: VecDeque::new(),
            last_frame: 0,
            came: 0,
            sends: 0,
            reported: false,
            random: 99,
            block: 0,
            unheard: None,
            until_silent: None,
            heard: 0,
            burst: 0,
            taken: 0,
            ended: None,
            readies: 0,
            looked: 0,
            counted_from: 0,
            seen: Seen::default(),
        })
    }

    fn is_silent(&self) -> bool {
        self.until_silent == Some(0)
    }

    pub fn is_done(&self) -> bool {
        if self.setup.reset.is_some() {
            return self.seen.stopped_after.is_some();
        }
        // with no output on, there is nothing to wait for but the capture's end, or its not ending
        if self.setup.outputs_in.is_none() {
            match self.setup.silent {
                Some(Silent::Streaming) => return self.seen.stopped_after.is_some(),
                Some(Silent::Waiting) => return self.is_silent() && self.cycles > self.heard + KEPT,
                _ => {}
            }
        }
        if self.setup.silent.is_some() {
            return self.seen.off_after.is_some() || self.seen.late == SLOW_BURSTS;
        }
        if self.setup.deaf {
            // long enough to see that the stream does not go on
            return self.unheard.is_some_and(|at| self.cycles > at + 40_000 * CYCLES_PER_US);
        }
        if self.setup.damaged.is_some() || self.setup.turns {
            return self.seen.halted_after.is_some() && self.seen.asked == self.seen.answered;
        }
        self.seen.bursts >= self.setup.bursts && (self.setup.bursts != 0 || self.seen.replies >= ASKS.len())
    }

    /// Whether the firmware's record of a failure has these two words one after the other.
    pub fn notes(&mut self, words: [u32; 2]) -> bool {
        (FAILURES..RING).step_by(4).any(|at| {
            [at, at + 4].map(|at| self.memory(at, 4).map(|bytes| value_of(bytes))) == words.map(Some)
        })
    }

    /// Lets cycles go by.
    pub fn pass(&mut self, cycles: u64) {
        self.cycles += cycles;
        while let Some(place) =
            self.planned.iter().position(|&(at, what)| at <= self.cycles && self.can(what))
        {
            let (_, what) = self.planned.swap_remove(place);
            self.happen(what);
        }
        while self.frames.front().is_some_and(|&at| at <= self.cycles) {
            if self.setup.again.is_some_and(|every| self.came % every == every - 1) && !self.reported {
                self.reported = true;
                self.frames.iter_mut().for_each(|at| *at += self.setup.frame_cycles);
                self.last_frame += self.setup.frame_cycles;
                self.blocks[HSPI_STATUS as usize] = WRONG_CRC;
                self.blocks[HSPI_FLAGS as usize] |= RECEIVED;
                self.blocks[HSPI_COUNTER as usize] ^= u8::from(self.setup.turns) << 4;
                continue;
            }
            self.reported = false;
            self.frames.pop_front();
            // the frame's number counts to 16, and each frame turns the register that takes it
            let counter = self.blocks[HSPI_COUNTER as usize];
            // from a damaged frame on the number stands, and each later frame has a wrong one
            let status = self.setup.damaged.map_or(0, |bad| match self.came.cmp(&bad) {
                Ordering::Less => 0,
                Ordering::Equal => WRONG_CRC,
                Ordering::Greater => WRONG_NUMBER,
            });
            let number = if status == 0 { counter.wrapping_add(1) } else { counter };
            self.came += 1;
            self.blocks[HSPI_STATUS as usize] = status;
            let turn = u8::from(status == 0 || self.setup.turns) << 4;
            self.blocks[HSPI_COUNTER as usize] = (number & 0x0F) | ((counter ^ turn) & 0x10);
            self.blocks[HSPI_FLAGS as usize] |= RECEIVED;
            self.block = self.block.wrapping_add(1);
            // far from every kind of frame to the design
            self.set(HSPI_USER, 0x1000 + self.block);
            self.set(HSPI_USER + 4, 0x1000 + self.block);
            if self.has_no_more() {
                self.frames.clear();
            }
        }
    }

    /// Whether the design's last frame for now has come.
    fn has_no_more(&self) -> bool {
        self.setup.turns && self.setup.again.is_some_and(|last| self.came >= last)
    }

    /// The receive sequence register, also while a good frame comes in.
    fn counter(&self) -> u8 {
        let rest = self.blocks[HSPI_COUNTER as usize];
        let good = self.setup.damaged.is_none_or(|bad| self.came < bad);
        let Some(&at) = self.frames.front().filter(|_| good) else { return rest };
        match self.setup.moves_first {
            Some(MovesFirst::Buffer(ahead)) if at <= self.cycles + ahead => rest ^ 0x10,
            Some(MovesFirst::Number(ahead)) if at <= self.cycles + ahead => {
                rest & 0x10 | rest.wrapping_add(1) & 0x0F
            }
            _ => rest,
        }
    }

    fn can(&self, what: Happens) -> bool {
        match what {
            Happens::Request(_) | Happens::ControlTaken(_) => self.events.is_empty(),
            // the endpoint is armed for a packet
            Happens::Command => self.register(COMMANDS) & (1 << 26 | 0x1F << 16) == (1 << 26 | 1 << 16),
            _ => true,
        }
    }

    fn plan(&mut self, after: u64, what: Happens) {
        self.planned.push((self.cycles + after, what));
    }

    fn happen(&mut self, what: Happens) {
        match what {
            Happens::Link if self.register(LINK_CTRL) & (1 << 12) != 0 => {
                self.link_flags |= LINK_READY;
                if self.stage == 0 {
                    self.stage = 1;
                    self.plan(240_000, Happens::Request(0));
                }
            }
            Happens::Link => self.link_flags |= TERMINATION,
            Happens::Request(which) => {
                // SET_ADDRESS 5, the configuration descriptor, SET_CONFIGURATION 1
                let request =
                    [[0, 5, 5, 0, 0, 0, 0, 0], [0x80, 6, 0, 2, 0, 0, 9, 0], [0, 9, 1, 0, 0, 0, 0, 0]][which];
                self.ramx[CONTROL_BUFFER..CONTROL_BUFFER + 8].copy_from_slice(&request);
                self.set(CONTROL, 0x4000_0008);
                self.stage = 2 + which;
                if which == 1 {
                    // the host leaves the answer and goes on, which a new request may do
                    self.stage = 1;
                    self.plan(120_000, Happens::Request(2));
                }
                self.events.push_back(TRANSACTION);
            }
            Happens::ControlTaken(which) => {
                self.set(CONTROL, 0x2000_0000);
                self.events.push_back(TRANSACTION);
                let next = if which == 0 { Happens::Request(1) } else { Happens::Command };
                self.plan(120_000, next);
            }
            Happens::BurstTaken => {
                self.heard = self.cycles;
                if let Some(reset) = self.setup.reset
                    && self.taken >= RESET_AT
                {
                    if reset == Reset::Hot {
                        self.link_flags |= HOT_RESET;
                    }
                    // SET_CONFIGURATION, and no burst is read from here on
                    self.plan(240_000, Happens::Request(2));
                    return;
                }
                self.seen.late += u32::from(self.is_silent() && self.setup.silent == Some(Silent::Slow));
                self.until_silent = self.until_silent.map(|left| left.saturating_sub(1));
                let mut taken = self.burst;
                if self.burst > 1 && self.below(1000) < self.setup.stops {
                    taken = 1 + self.below(self.burst - 1);
                }
                self.taken += u64::from(taken);
                self.move_on(STREAM, taken, self.burst - taken);
                self.events.push_back(STREAM_EVENT);
                self.ended = (taken == self.burst).then_some(self.cycles);
            }
            Happens::ReplyTaken => {
                self.move_on(REPLIES, 1, 0);
                self.events.push_back(REPLY_EVENT);
                self.seen.answered += u32::from(self.seen.asked != 0);
                self.seen.replies += 1;
                self.seen.why = self.ramx[REPLY_BUFFER + 15];
                if self.setup.silent.is_some() && self.seen.answered == 1 {
                    // before a trigger the design has nothing to send from here on
                    let left = if self.setup.silent == Some(Silent::Waiting) { 0 } else { BEFORE_SILENCE };
                    self.until_silent.get_or_insert(left);
                }
                if !self.commands.is_empty() {
                    self.plan(3000, Happens::Command);
                }
            }
            Happens::Command => {
                let Some(command) = self.commands.pop_front() else { return };
                self.ramx[COMMAND_BUFFER..COMMAND_BUFFER + 16].fill(0);
                self.ramx[COMMAND_BUFFER..COMMAND_BUFFER + command.len()].copy_from_slice(&command);
                let old = self.register(COMMANDS);
                let number = (old >> 21).wrapping_add(1) & 0x1F;
                let length = u32::try_from(command.len()).unwrap_or(0);
                self.set(COMMANDS, old & !0x03FF_FFFF | number << 21 | length);
                self.events.push_back(COMMAND_EVENT);
            }
            Happens::Flag => self.link_flags |= UNNAMED,
            Happens::Sent => self.sent(),
        }
    }

    /// Whether a block is on its way.
    fn comes_in(&self) -> bool {
        self.frames.front().is_some_and(|&at| at < self.cycles + self.setup.frame_cycles)
    }

    /// The block was told to send. The design lets it when no block is on its way, and its own
    /// next one waits.
    fn send(&mut self) {
        if self.register(HSPI_USER) == STOP_FRAME {
            self.seen.stops += 1;
            self.seen.stopped_after.get_or_insert(self.cycles - self.heard);
        }
        if self.is_silent() && self.register(HSPI_USER) == DESCRIBE_FRAME {
            // it asks the design first, and then sends the frame that switches all off
            self.seen.off_after.get_or_insert(self.cycles - self.heard);
        }
        if self.setup.deaf {
            self.unheard.get_or_insert(self.cycles);
            return;
        }
        let words = u64::from((self.register(HSPI_LENGTH) & 0xFFFF).div_ceil(4));
        let own = words + AROUND_A_FRAME;
        let under_way = self.frames.front().filter(|&&at| at < self.cycles + self.setup.frame_cycles);
        let from = under_way.map_or(self.cycles, |&at| at.max(self.cycles));
        self.sends += 1;
        let meets = self.setup.both_ask.is_some_and(|every| self.sends.is_multiple_of(every));
        if meets && under_way.is_none() {
            self.give_way(from);
        }
        for at in self.frames.iter_mut().filter(|at| **at > from) {
            *at += own;
        }
        self.last_frame = self.last_frame.max(from) + own;
        self.plan(from + own - self.cycles, Happens::Sent);
    }

    /// The design asked for its next block in the moment in which the MCU asked. It takes its request
    /// back and sends the same block right after the MCU's frame, which goes from `from` on.
    ///
    /// That the MCU's block reports the request that went away as a damaged frame is assumed. A DLA-32
    /// Plus does report frames of which none is lost (#484), but why was not measured.
    fn give_way(&mut self, from: u64) {
        let Some(block) = self.frames.front_mut() else { return };
        *block = from + self.setup.frame_cycles;
        self.blocks[HSPI_FLAGS as usize] |= RECEIVED;
        self.blocks[HSPI_STATUS as usize] = WRONG_CRC;
        self.seen.gave_way += 1;
    }

    /// The frame has gone, as the kind that its user field said at the end of the block before.
    fn sent(&mut self) {
        self.blocks[HSPI_CTRL as usize] &= !SEND;
        self.blocks[HSPI_FLAGS as usize] |= SENT;
        if self.register(HSPI_USER) != OUTPUTS_FRAME {
            self.seen.misread += 1;
            return;
        }
        let from = self.register(HSPI_FROM);
        let right = self.register(HSPI_LENGTH) & 0xFFFF == OUTPUTS_WORDS * 4 - 1
            && (0..OUTPUTS_WORDS).all(|at| {
                let word = self.memory(from + 4 * at, 4).map(|bytes| value_of(bytes));
                word == Some(outputs_word(self.seen.set + 1, at))
            });
        // a second copy of the one before is right too, and is not counted
        self.seen.set += u32::from(right);
    }

    /// The command that sets the design's outputs, numbered in every word.
    fn outputs_command(&self) -> Vec<u8> {
        let mut command = vec![0x0A, 0xDC, 7, 9, 5, 0, 0, 0];
        for at in 0..OUTPUTS_WORDS {
            command.extend(outputs_word(self.seen.asked + 1, at).to_le_bytes());
        }
        command
    }

    /// The block counts packets that have gone on an endpoint, and how many are left.
    fn move_on(&mut self, endpoint: u32, gone: u32, left: u32) {
        let old = self.register(endpoint);
        let number = (old >> 21).wrapping_add(gone) & 0x1F;
        self.set(endpoint, old & !(0x3FF << 16) | number << 21 | left << 16);
    }

    /// The firmware told the host that packets wait on an endpoint.
    fn told(&mut self, ready: u32) {
        match ready & 0x3F {
            0x0B => self.plan(600, Happens::ReplyTaken),
            // the firmware has given the stream up: a read of it fails
            0x07 if self.register(STREAM) >> 26 & 3 == STALLED
                && self.setup.damaged.is_none()
                && !self.setup.turns => {}
            // told again, and nobody takes it
            0x07 if self.is_silent()
                && (self.setup.silent == Some(Silent::Streaming)
                    || self.planned.iter().any(|&(_, what)| what == Happens::BurstTaken)) => {}
            // the control endpoint: a host that asks at once must find it armed
            0x01 => {
                let armed = (self.register(CONTROL) | self.register(CONTROL_IN)) & 3 << 26 != 0;
                self.seen.unready += u32::from(!armed);
            }
            0x07 => {
                self.burst = ready >> 6 & 0x1F;
                // whole bursts only, as many as fit
                let slots = RING_SLOTS / self.setup.packets * self.setup.packets;
                let next = RING + u32::try_from(self.taken % u64::from(slots)).unwrap_or(0) * PACKET_BYTES;
                let armed = self.register(STREAM);
                if armed >> 26 & 3 == STALLED {
                    // the host's read fails, and it asks why
                    self.seen.halted_after = Some(self.taken);
                    self.seen.asked += 1;
                    self.commands.push_back(vec![0x0A, 0xD0]);
                    self.plan(20_000, Happens::Command);
                    return;
                }
                if self.setup.relay && self.register(STREAM_ADDRESS) != next
                    || armed & 1 << 26 == 0
                    || armed >> 16 & 0x1F != self.burst
                    // a relay that lost its place must not go on
                    || self.unheard.is_some()
                {
                    self.seen.wrong += 1;
                }
                self.count();
                let asks = self.setup.ask_every.is_some_and(|every| self.readies.is_multiple_of(every))
                    && self.readies > WARM_UP
                    && self.seen.asked == self.seen.answered
                    && self.until_silent.is_none();
                let away = self.setup.outputs_in.filter(|_| asks).unwrap_or(0);
                // the measured events spread over two microseconds
                let after = self.setup.event_cycles - 120 + u64::from(self.below(240));
                let slow = self.is_silent() && self.setup.silent == Some(Silent::Slow);
                self.plan(away + after + if slow { SLOW } else { 0 }, Happens::BurstTaken);
                if let Some(after) = self.setup.flag_after {
                    self.plan(after, Happens::Flag);
                }
                if asks {
                    // one that is answered beside the test stream, and refused beside a relay
                    let other = vec![0x0A, if self.setup.relay { 0xD4 } else { 0xD0 }];
                    let command = self.setup.outputs_in.map_or(other, |_| self.outputs_command());
                    self.commands.push_back(command);
                    self.seen.asked += 1;
                    let after = u64::from(self.below(2000));
                    self.plan(away * 3 / 4 + after, Happens::Command);
                }
            }
            _ => {}
        }
    }

    fn count(&mut self) {
        self.readies += 1;
        let ended = self.ended.take();
        if self.readies == WARM_UP {
            self.counted_from = self.cycles;
        } else if self.readies > WARM_UP {
            self.seen.bursts += 1;
            self.seen.cycles = self.cycles - self.counted_from;
            if let Some(ended) = ended {
                let class = usize::try_from((self.cycles - ended) * 4 / CYCLES_PER_US).unwrap_or(usize::MAX);
                self.seen.answers[class.min(self.seen.answers.len() - 1)] += 1;
                self.seen.answering += self.cycles - ended;
            }
        }
    }

    /// A number below `limit`, the same ones in every run.
    fn below(&mut self, limit: u32) -> u32 {
        self.random = self.random.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        (self.random >> 16 & 0x7FFF) % limit
    }

    fn register(&self, at: u32) -> u32 {
        let at = at as usize;
        u32::from_le_bytes([self.blocks[at], self.blocks[at + 1], self.blocks[at + 2], self.blocks[at + 3]])
    }

    fn set(&mut self, at: u32, value: u32) {
        let at = at as usize;
        self.blocks[at..at + 4].copy_from_slice(&value.to_le_bytes());
    }

    fn memory(&mut self, at: u32, bytes: usize) -> Option<&mut [u8]> {
        let (memory, from) = match at {
            RAMX..BLOCKS => (&mut self.ramx, RAMX),
            RAM..RAMX => (&mut self.ram, RAM),
            _ => (&mut self.code, 0),
        };
        let from = (at - from) as usize;
        memory.get_mut(from..from + bytes)
    }

    /// The instruction at `at`, with whatever follows a short one.
    pub fn fetch(&mut self, at: u32) -> Result<u32, String> {
        if at < RAM {
            self.slow += 1;
            if self.slow == SLOW_CODE {
                self.slow = 0;
                self.cycles += 1;
            }
        }
        let word = if at < BLOCKS { self.memory(at, 4) } else { None };
        word.map(|bytes| value_of(bytes)).ok_or_else(|| format!("no code at {at:#x}"))
    }

    pub fn load(&mut self, at: u32, bytes: u32) -> Result<u32, String> {
        if at < BLOCKS {
            let found = self.memory(at, bytes as usize).map(|bytes| value_of(bytes));
            return found.ok_or_else(|| format!("nothing to read at {at:#x}"));
        }
        if at >= TIMER {
            if self.readies == 0 {
                // the waits while the link comes up are not what is looked at
                self.cycles += 24_000;
            }
            self.pass(0);
            // it counts down at an eighth of the clock
            #[allow(clippy::cast_possible_truncation)]
            return Ok(if at == TIMER_COUNT { ((self.cycles / 8) as u32).wrapping_neg() } else { 0 });
        }
        let at = at - BLOCKS;
        if at as usize + 4 > BLOCKS_BYTES {
            return Err(format!("no register at {at:#x}"));
        }
        if !(USB..USB + 0x1000).contains(&at) {
            self.pass(OTHER_READ);
            let from = at as usize;
            return Ok(match at {
                PIN_LEVELS => 0xFF,
                PORT_A if self.comes_in() => INCOMING,
                HSPI_COUNTER => self.counter().into(),
                _ => value_of(&self.blocks[from..from + bytes as usize]),
            });
        }
        self.pass(USB_READ);
        let word = match at & !3 {
            USB_STATUS => {
                if self.readies > WARM_UP {
                    self.seen.longest = self.seen.longest.max(self.cycles - self.looked);
                }
                self.looked = self.cycles;
                self.events.front().copied().unwrap_or(0)
            }
            LINK_FLAGS => self.link_flags,
            // a partner is there
            LINK_STATUS => 1,
            other => self.register(other),
        };
        let kept = if bytes == 4 { u32::MAX } else { (1 << (8 * bytes)) - 1 };
        Ok(word >> (8 * (at & 3)) & kept)
    }

    pub fn store(&mut self, at: u32, bytes: u32, value: u32) -> Result<(), String> {
        let written = &value.to_le_bytes()[..bytes as usize];
        if at < BLOCKS {
            let place =
                self.memory(at, bytes as usize).ok_or_else(|| format!("nothing to write at {at:#x}"))?;
            place.copy_from_slice(written);
            return Ok(());
        }
        if at >= TIMER {
            return Ok(());
        }
        let at = at - BLOCKS;
        if at as usize + 4 > BLOCKS_BYTES {
            return Err(format!("no register at {at:#x}"));
        }
        self.pass(if (USB..USB + 0x1000).contains(&at) { USB_WRITE } else { OTHER_WRITE });
        match at {
            USB_STATUS => {
                if value & TRANSACTION != 0 {
                    self.events.pop_front();
                }
                return Ok(());
            }
            LINK_FLAGS => {
                self.link_flags &= !value;
                return Ok(());
            }
            HSPI_FLAGS => {
                self.blocks[at as usize] &= !written[0];
                return Ok(());
            }
            USB_READY => self.told(value),
            _ if DIRECTIONS.contains(&at) => self.seen.drove |= value != 0,
            LINK_CTRL if value & 1 << 12 != 0 => self.plan(100_000, Happens::Link),
            LINK_INT_CTRL if value != 0 => self.plan(100_000, Happens::Link),
            CONTROL if value == 0x0401_0000 && self.stage >= 2 => {
                self.plan(600, Happens::ControlTaken(self.stage - 2));
            }
            CREDIT_PORT
                if (self.register(at) ^ value) & CREDIT_LINE != 0
                    && self.blocks[HSPI as usize + 1] != 0
                    && !(self.setup.silent == Some(Silent::Waiting) && self.until_silent.is_some())
                    && !self.has_no_more() =>
            {
                // the design sends as soon as it has a credit, one frame after the other
                let from = (self.last_frame + self.setup.gap_cycles).max(self.cycles + 200);
                self.last_frame = from + self.setup.frame_cycles;
                self.frames.push_back(self.last_frame);
            }
            _ => {}
        }
        let from = at as usize;
        self.blocks[from..from + bytes as usize].copy_from_slice(written);
        if at == HSPI_CTRL && written[0] & SEND != 0 {
            self.send();
        }
        Ok(())
    }
}

/// Word `at` of the outputs frame with this number: a frame of version 1 that has outputs on.
fn outputs_word(number: u32, at: u32) -> u32 {
    number << 16 | (at + 1) << 8 | 1
}

/// Up to four bytes as a number, the lowest first.
fn value_of(bytes: &[u8]) -> u32 {
    bytes.iter().rev().fold(0, |sum, &byte| sum << 8 | u32::from(byte))
}
