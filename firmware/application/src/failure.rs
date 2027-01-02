//! What the firmware keeps of a failure of its USB 3 link, for the host to read afterwards (#300).
//!
//! While the link runs, the last [`STEPS`] steps on the command's endpoints and of the link are
//! noted with their time ([`Recorder::step`]); a burst of the stream is not one, so that the
//! stream's usual path costs nothing. At the first sign of trouble ([`Reason`]) the steps, the
//! block's registers and what the firmware believes of the endpoints ([`State`]) are copied into a
//! record that nothing later overwrites, until the host has it forgotten. Two signs can turn out
//! to have been a slow computer ([`Reason::ToldAgain`], [`Reason::ReplyLeft`]): when it goes on
//! after all, the record is let go and only counted.
//!
//! The record is read over endpoint 0 ([`asked`]), which can work while the command endpoints do
//! not, and with a command (`0xDD`, `commands.rs`): **after a stream, not beside one**, as any
//! transfer beside a stream can break it (bench, 2026-12-25). When endpoint 0 is silent too, a
//! reset over USB comes first; nothing of that touches the record. It lies in RAMX that neither the bootloader nor
//! this firmware uses for anything else, so a restart of the chip can leave it there; the mark and
//! the checksum say whether it did. Losing the supply clears it.
//!
//! Here is also which of the firmware's behaviours on that link the host has switched
//! ([`NO_SEARCH`] and the others), for comparing them on the bench. None is, after a start.

/// The host has the firmware not look for events that never came (`events.rs`). One that came and
/// was held for a second report is still looked after, as nothing else would.
pub const NO_SEARCH: u8 = 0x01;
/// Events of endpoint 0 and of the command's and the reply's endpoint are handled, and those
/// endpoints armed and told, only while no burst of a stream is out.
pub const BETWEEN_BURSTS: u8 = 0x02;
/// At least [`READY_GAP_US`] pass between two "ready"s, whichever endpoints they are for.
pub const SPACED_READY: u8 = 0x04;
/// An event of the command's or the reply's endpoint that is held for a second report is looked at
/// again: it counts as a real one when the block has no buffer left there, and the host is told
/// again when it has (`events.rs`, `Again`).
pub const HELD_LOOKS_AGAIN: u8 = 0x08;
/// The firmware starts its USB 3 block again when something waits for the host and nothing was
/// heard on any endpoint for [`crate::stall::SILENT_MS`].
pub const RESTARTS_SILENT: u8 = 0x10;
/// A relay that has frames in reserve looks at nothing but its burst when that is about to end, with
/// the next one worked out before ([`crate::events::Burst::chase`], #532).
pub const QUICK_RELAY: u8 = 0x20;
/// The stream's endpoint is announced with bursts of this many packets, which is what a stream is then
/// to use, and not with [`crate::usb3_control::STREAM_BURST`]. The host reads that when USB 3 starts.
pub const ANNOUNCES_4: u8 = 0x40;
pub const ANNOUNCES_5: u8 = 0x80;
/// Every behaviour there is.
pub const BEHAVIOURS: u8 = NO_SEARCH
    | BETWEEN_BURSTS
    | SPACED_READY
    | HELD_LOOKS_AGAIN
    | RESTARTS_SILENT
    | QUICK_RELAY
    | ANNOUNCES_4
    | ANNOUNCES_5;
pub const READY_GAP_US: u32 = 2;
/// With [`BETWEEN_BURSTS`], an event waits this long at most: a burst nobody takes would
/// otherwise keep out the command that ends its stream.
pub const LATER_US: u32 = 1_000;

/// The steps that are kept.
pub const STEPS: usize = 32;
const STEP_WORDS: usize = 3;
/// The words before the steps, and the whole record's.
pub const HEAD_WORDS: usize = 32;
pub const WORDS: usize = HEAD_WORDS + STEPS * STEP_WORDS;
pub const RECORD_BYTES: usize = 4 * WORDS;
/// Where the checksum is: the last word of the head.
const CHECK: usize = HEAD_WORDS - 1;
/// Where the detail is: of a restart where the loop was and the panic's line, of the link its
/// flags, of an endpoint started again which, of a stop the time.
const DETAIL: usize = 3;
const RECORD_MARK: u32 = u32::from_le_bytes(*b"LGFR");
const BEAT_MARK: u32 = u32::from_le_bytes(*b"LGBT");
/// The layout of the record. Another layout gets another number.
pub const FORMAT: u8 = 1;

/// The vendor request on endpoint 0 (to the host, for the device) that reads: value 0 the record,
/// [`RECORD_BYTES`] long; value 1 the head of one made at that moment.
pub const REQUEST: u8 = 0x4C;

/// What the host asks for on endpoint 0.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Asked {
    Held,
    Now,
}

/// Whether a setup packet asks for the record.
pub fn asked(setup: &[u8; 8]) -> Option<Asked> {
    match *setup {
        [0xC0, REQUEST, 0, 0, 0, 0, _, _] => Some(Asked::Held),
        [0xC0, REQUEST, 1, 0, 0, 0, _, _] => Some(Asked::Now),
        _ => None,
    }
}

/// Why the record was made.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Reason {
    /// Made because the host asked for the state of now.
    Now = 0,
    /// The host started the stream's endpoint again while a stream ran. Every stop does that, so
    /// anything else replaces it, and the next stop too.
    HostStopped = 1,
    /// The host reset the link after it had set the device up.
    LinkReset = 2,
    /// Nothing of a burst was taken for 5 ms, and the host was told of it again.
    ToldAgain = 3,
    /// A reply was not taken for [`REPLY_LEFT_MS`] while a stream ran.
    ReplyLeft = 4,
    /// The command endpoint was not armed for [`UNARMED_MS`].
    CommandUnarmed = 5,
    /// The host started the command's or the reply's endpoint again, which it does after a transfer
    /// there failed.
    HaltCleared = 6,
    /// The link was reset or went down under a stream.
    LinkLost = 7,
    /// The chip started again without the firmware having asked for it.
    Restarted = 8,
    /// Something waited for the host and nothing was heard on any endpoint; the firmware starts its
    /// block again ([`RESTARTS_SILENT`]).
    Silent = 9,
}

impl Reason {
    /// What the host does about a transfer that failed.
    fn is_the_hosts_answer(self) -> bool {
        matches!(self, Self::HaltCleared | Self::LinkReset | Self::LinkLost)
    }
}

/// Which record replaces which: a higher one the lower. A burst that waited until the host stopped
/// the stream counts as a stop: a program that stops to read does just that.
fn rank(reason: u8, flags: u8) -> u8 {
    if reason == Reason::ToldAgain as u8 && flags & STOPPED != 0 { 1 } else { reason.min(3) }
}

pub const REPLY_LEFT_MS: u32 = 10;
pub const UNARMED_MS: u32 = 10;
/// A host whose transfer failed starts the stream's endpoint first and then the others: a record
/// of the stop is the failure's when it is no older than this, or when no reply was taken since.
const SAME_FAILURE_MS: u32 = 2_000;

/// The record's flags: what the host did next says that this was a failure; the stream was given
/// up later; the record is from before the chip's last start; the stream was stopped before the
/// burst was taken; the firmware then started its block again.
pub const CONFIRMED: u8 = 0x01;
pub const GIVEN_UP: u8 = 0x02;
pub const SURVIVED: u8 = 0x04;
pub const STOPPED: u8 = 0x08;
pub const BLOCK_RESTARTED: u8 = 0x10;

/// What a step was. Its detail is in the comment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Step {
    /// A command came: its command byte.
    Command = 1,
    /// Its reply and the command endpoint were armed and told: the reply's sequence number.
    Answered = 2,
    /// The host took the reply: the sequence number.
    ReplyTaken = 3,
    /// An event was held for a second report: 1 the stream's, 2 the command's, 3 the reply's. The
    /// stream's are only counted.
    Held = 4,
    /// An endpoint's packets had gone without an event: 2 the command's, 3 the reply's.
    Lost = 5,
    /// The host was told of a burst again: the packets that wait.
    ToldAgain = 6,
    /// A stream began: the packets in a burst. It ended: why, as `usb3.rs` has it.
    StreamStarted = 7,
    StreamEnded = 8,
    /// The host started an endpoint again: its address.
    HaltCleared = 9,
    /// The host set the configuration: which.
    Configured = 10,
    /// The link reported something: the flag's bit.
    Link = 11,
    /// So long went by before the next step that the time of the ones before is not known.
    Pause = 12,
    /// An event was kept until no burst is out: 2 the command's, 3 the reply's.
    Later = 13,
    /// The processor stopped on an exception: the low bits of `mcause`. In place of the burst it
    /// has the address, `mepc`.
    Trap = 14,
}

/// The timer wraps after 286 s; a longer pause between two steps is noted as one.
const PAUSE_MS: u32 = 200_000;

/// Where the loop is, for a record made after a restart nobody asked for.
pub const PLACE_START: u32 = 0;
pub const PLACE_USB3: u32 = 1;
pub const PLACE_USB2: u32 = 2;
/// Telling the design something, or asking it (`Commands::follow`).
pub const PLACE_FOLLOW: u32 = 3;
pub const PLACE_BETWEEN: u32 = 4;
/// The firmware restarts the chip itself.
pub const PLACE_RESTART: u32 = 5;
pub const PLACE_PANIC: u32 = 6;
/// Handling a command; its command byte is added.
pub const PLACE_COMMAND: u32 = 0x100;

/// The block's registers, in the record's order.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[repr(C)]
pub struct Registers {
    pub usb_status: u32,
    pub usb_control: u32,
    pub link_status: u32,
    pub link_ctrl: u32,
    pub link_flags: u32,
    pub uep_cfg: u32,
    pub link_err_count: u32,
    pub stream_ctrl: u32,
    pub command_ctrl: u32,
    pub reply_ctrl: u32,
    pub control_rx: u32,
    pub control_tx: u32,
}

/// What the firmware believes of a stream that runs.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct StreamState {
    /// The next burst's number, its packets that have not gone (0: none is armed) and the sequence
    /// number the first of them has.
    pub number: u32,
    pub waiting: u8,
    pub sequence: u8,
    pub packets: u8,
    pub relay: bool,
    /// An event from before the arming may still come.
    pub repeats: bool,
    /// Ticks since it was armed or told again.
    pub armed_for: u32,
    /// Frames from the FPGA that wait in the ring.
    pub frames: u16,
    pub starved: u32,
    pub trouble: u32,
    pub stops: u32,
    pub crossed: u32,
    pub lost: u32,
    pub held: u32,
}

/// What the firmware believes of the command's or the reply's endpoint.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SideState {
    /// The sequence number it was armed with, when it is.
    pub armed: Option<u8>,
    pub repeats: bool,
    pub counts: bool,
    /// Its event was kept for later.
    pub later: bool,
}

impl SideState {
    fn bits(self) -> u32 {
        u32::from(self.armed.unwrap_or(0xFF))
            | u32::from(self.repeats) << 8
            | u32::from(self.counts) << 9
            | u32::from(self.later) << 10
    }
}

/// The state of the link at one moment.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct State {
    pub registers: Registers,
    pub stream: Option<StreamState>,
    pub command: SideState,
    pub reply: SideState,
}

/// The low 16 bits of two counts, or their most.
fn pair(low: u32, high: u32) -> u32 {
    low.min(0xFFFF) | high.min(0xFFFF) << 16
}

/// What goes on while the link runs, kept beside the record so that it can outlast a restart too.
#[derive(Clone, Copy)]
#[repr(C)]
struct Beat {
    mark: u32,
    /// The turns of the loop, and where it is.
    loops: u32,
    place: u32,
    line: u32,
    /// Milliseconds since the firmware started, and when the last step was.
    ms: u32,
    stepped_ms: u32,
    /// The steps that were written; the next one's place is that of the oldest.
    next: u32,
    longest_pass: u32,
    commands: u32,
    replies_taken: u32,
    crossed: u32,
    lost: u32,
    held: u32,
    told_again: u32,
    recovered: u32,
    behaviour: u32,
}

/// The record and what it is made of. Whole numbers only: at the start it holds whatever the
/// memory does, and [`Recorder::start`] sorts that out.
#[repr(C)]
pub struct Recorder {
    record: [u32; WORDS],
    steps: [[u32; STEP_WORDS]; STEPS],
    beat: Beat,
}

/// What it takes of the 960 bytes that are free.
pub const BYTES: usize = core::mem::size_of::<Recorder>();
const _: () = assert!(BYTES == 960);

impl Default for Recorder {
    fn default() -> Self {
        Self::new()
    }
}

impl Recorder {
    /// One that holds nothing, as after power-on. The chip's is where it is ([`Self::start`]).
    pub const fn new() -> Self {
        let mut beat = Beat::new();
        // nothing ran before
        beat.mark = 0;
        Self { record: [0; WORDS], steps: [[0; STEP_WORDS]; STEPS], beat }
    }

    /// The firmware starts. A whole record from before is kept and marked. Without one, a chip that
    /// was running and that the firmware did not restart itself leaves a record that says so.
    #[cold]
    #[inline(never)]
    pub fn start(&mut self) {
        let ran = self.beat.mark == BEAT_MARK
            && self.beat.place != PLACE_RESTART
            && (self.beat.place <= PLACE_PANIC || self.beat.place >> 8 == PLACE_COMMAND >> 8);
        let trapped = ran && self.steps[self.last()][2].to_le_bytes()[0] == Step::Trap as u8;
        // a crash of the firmware goes before a record of the link, which may be an ordinary stop's
        if self.is_whole() && !trapped {
            self.flag(SURVIVED);
        } else {
            self.record[0] = 0;
            if ran {
                let detail = self.beat.place | self.beat.line.min(0xFFFF) << 16;
                let now = self.steps[self.last()][0];
                self.make(Reason::Restarted, detail, &State::default(), now);
            }
        }
        self.steps = [[0; STEP_WORDS]; STEPS];
        self.beat = Beat::new();
    }

    fn is_whole(&self) -> bool {
        self.record[0] == RECORD_MARK && self.record[CHECK] == self.checksum()
    }

    fn checksum(&self) -> u32 {
        let words = self.record.iter().enumerate().filter(|&(at, _)| at != CHECK);
        words.fold(0x4C47, |sum: u32, (_, &word)| sum.rotate_left(5) ^ word)
    }

    /// Adds a flag to the record that is held.
    #[cold]
    #[inline(never)]
    fn flag(&mut self, flag: u8) {
        self.record[1] |= u32::from(flag) << 16;
        self.record[CHECK] = self.checksum();
    }

    fn reason(&self) -> Option<u8> {
        (self.record[0] == RECORD_MARK).then(|| self.record[1].to_le_bytes()[1])
    }

    fn flags(&self) -> u8 {
        self.record[1].to_le_bytes()[2]
    }

    /// Whether a record is held.
    pub fn is_held(&self) -> bool {
        self.reason().is_some()
    }

    /// The loop's turn: called at each.
    #[inline(always)]
    pub fn turn(&mut self) {
        self.beat.loops = self.beat.loops.wrapping_add(1);
    }

    /// The loop went away for this many ticks between two turns.
    #[inline(always)]
    pub fn pass(&mut self, ticks: u32) {
        if ticks > self.beat.longest_pass {
            self.beat.longest_pass = ticks;
        }
    }

    pub fn passed(&mut self, ms: u32) {
        self.beat.ms = self.beat.ms.wrapping_add(ms);
    }

    /// Notes where the loop is; gives where it was.
    #[inline(always)]
    pub fn place(&mut self, place: u32) -> u32 {
        core::mem::replace(&mut self.beat.place, place)
    }

    pub fn panicked(&mut self, line: u32) {
        (self.beat.place, self.beat.line) = (PLACE_PANIC, line);
    }

    /// The processor stopped on an exception. The loop's place stays as it was.
    pub fn trapped(&mut self, cause: u32, address: u32, at: u32) {
        let [cause, ..] = cause.to_le_bytes();
        self.put([at, address, u32::from_le_bytes([Step::Trap as u8, cause, 0, 0])]);
    }

    /// The behaviours the host has switched on.
    pub fn behaviour(&self) -> u8 {
        self.beat.behaviour.to_le_bytes()[0] & BEHAVIOURS
    }

    /// Switches exactly these on. `false`, and nothing changes, when two of them exclude each other.
    pub fn set_behaviour(&mut self, behaviour: u8) -> bool {
        let both = ANNOUNCES_4 | ANNOUNCES_5;
        let fits = behaviour & both != both;
        if fits {
            self.beat.behaviour = behaviour.into();
        }
        fits
    }

    fn last(&self) -> usize {
        self.beat.next.wrapping_sub(1) as usize % STEPS
    }

    /// Notes a step at the timer's reading `at`, with the stream's burst it met.
    #[cold]
    #[inline(never)]
    pub fn step(&mut self, step: Step, detail: u8, at: u32, stream: Option<&StreamMet>) {
        if self.beat.ms.wrapping_sub(self.beat.stepped_ms) > PAUSE_MS {
            self.put([at, 0xFFFF << 16, Step::Pause as u32]);
        }
        let met =
            stream.copied().unwrap_or(StreamMet { number: 0, armed_for: u32::MAX, crossed: 0, lost: 0 });
        let burst = met.number & 0xFFFF | met.armed_for.min(0xFFFF) << 16;
        self.put([at, burst, u32::from_le_bytes([step as u8, detail, met.crossed, met.lost])]);
        match step {
            Step::Command => self.beat.commands = self.beat.commands.wrapping_add(1),
            Step::ReplyTaken => self.beat.replies_taken = self.beat.replies_taken.wrapping_add(1),
            Step::Held => self.beat.held = self.beat.held.wrapping_add(1),
            Step::Lost => self.beat.lost = self.beat.lost.wrapping_add(1),
            Step::ToldAgain => self.beat.told_again = self.beat.told_again.wrapping_add(1),
            _ => {}
        }
    }

    /// The link reported this flag. The same one again and again takes one place.
    #[cold]
    #[inline(never)]
    pub fn link_step(&mut self, bit: u8, at: u32) {
        let last = self.last();
        let word = u32::from_le_bytes([Step::Link as u8, bit, 0, 0]);
        if self.steps[last][2] == word {
            self.steps[last][0] = at;
            self.beat.stepped_ms = self.beat.ms;
        } else {
            self.step(Step::Link, bit, at, None);
        }
    }

    fn put(&mut self, words: [u32; STEP_WORDS]) {
        self.steps[self.beat.next as usize % STEPS] = words;
        self.beat.next = self.beat.next.wrapping_add(1);
        self.beat.stepped_ms = self.beat.ms;
    }

    /// Another event was there after one of the command's or the reply's was acknowledged.
    pub fn crossed(&mut self) {
        self.beat.crossed = self.beat.crossed.wrapping_add(1);
    }

    /// Something went wrong: makes the record, unless one is held that this does not replace.
    /// `now` is the timer's reading.
    #[cold]
    #[inline(never)]
    pub fn trouble(&mut self, reason: Reason, detail: u32, state: &State, now: u32) {
        if reason.is_the_hosts_answer() && self.is_of_this_failure(reason) {
            // that record is of the moment itself, and this is what the host did about it
            self.flag(CONFIRMED);
            return;
        }
        let replaces = match self.reason() {
            None => true,
            Some(_) if self.flags() & CONFIRMED != 0 => false,
            // A reset is also how a person gets a silent analyser back to read what is held, long
            // after the stop. It does not make that a failure either: a sleeping computer resets.
            Some(_) if reason == Reason::LinkReset => false,
            Some(held) => {
                let (new, old) = (rank(reason as u8, 0), rank(held, self.flags()));
                new > old || new == old && reason == Reason::HostStopped
            }
        };
        if replaces {
            self.make(reason, detail, state, now);
        }
    }

    /// Whether a record is held of a burst that waits still, or of a stream that ended a moment ago
    /// without it being known yet whether that was a failure.
    fn is_of_this_failure(&self, answer: Reason) -> bool {
        if self.flags() & (CONFIRMED | GIVEN_UP | SURVIVED | BLOCK_RESTARTED) != 0 {
            return false;
        }
        let ended = self.reason() == Some(Reason::HostStopped as u8) || self.flags() & STOPPED != 0;
        if ended {
            self.beat.ms.wrapping_sub(self.record[DETAIL]) <= SAME_FAILURE_MS
                || answer == Reason::HaltCleared && self.record[REPLIES_TAKEN] == self.beat.replies_taken
        } else {
            self.reason() == Some(Reason::ToldAgain as u8)
        }
    }

    /// The stream ends before the host took all of it.
    pub fn stream_ends(&mut self) {
        if self.reason() == Some(Reason::ToldAgain as u8) && self.flags() == 0 {
            self.record[DETAIL] = self.beat.ms;
            self.flag(STOPPED);
        }
    }

    /// The stream was given up: the record of its burst says so.
    pub fn given_up(&mut self) {
        if self.reason() == Some(Reason::ToldAgain as u8) {
            self.flag(GIVEN_UP);
        }
    }

    /// Nothing was heard for `ms` and the firmware is about to start its block again. The record of
    /// the first sign of this silence says so, or one made now.
    #[cold]
    #[inline(never)]
    pub fn silent(&mut self, ms: u32, state: &State, now: u32) {
        self.trouble(Reason::Silent, ms, state, now);
        let signs = [Reason::ToldAgain, Reason::ReplyLeft, Reason::Silent];
        if self.flags() == 0 && signs.iter().any(|&sign| self.reason() == Some(sign as u8)) {
            self.flag(BLOCK_RESTARTED);
        }
    }

    /// Where the stream is, by its next burst's number and the packets of it that wait: when the
    /// host has taken something since a record was made because it did not, that is let go.
    pub fn stream_at(&mut self, number: u32, waiting: u32) {
        let same = self.record[STREAM] == number && self.record[STREAM + 1] & 0xFF == waiting;
        if self.reason() == Some(Reason::ToldAgain as u8) && !same {
            self.let_go();
        }
    }

    /// The host took a reply: a record made because it did not is let go.
    pub fn reply_taken(&mut self) {
        if self.reason() == Some(Reason::ReplyLeft as u8) {
            self.let_go();
        }
    }

    fn let_go(&mut self) {
        // one from before a restart, or that ended in a stream given up, is a failure
        if self.flags() == 0 {
            self.record[0] = 0;
            self.beat.recovered = self.beat.recovered.wrapping_add(1);
        }
    }

    /// Forgets the record, the steps and the counts. The behaviours stay.
    pub fn forget(&mut self) {
        self.record[0] = 0;
        self.steps = [[0; STEP_WORDS]; STEPS];
        let beat = &mut self.beat;
        (beat.longest_pass, beat.commands, beat.replies_taken) = (0, 0, 0);
        (beat.crossed, beat.lost, beat.held) = (0, 0, 0);
        (beat.told_again, beat.recovered) = (0, 0);
    }

    #[cold]
    #[inline(never)]
    fn make(&mut self, reason: Reason, detail: u32, state: &State, now: u32) {
        // of a stop it is the time, as `stream_ends` has it
        let detail = if reason == Reason::HostStopped { self.beat.ms } else { detail };
        let head = self.head(reason, detail, state);
        self.record[..HEAD_WORDS].copy_from_slice(&head);
        let long_ago = self.beat.ms.wrapping_sub(self.beat.stepped_ms) > PAUSE_MS;
        let first = self.beat.next as usize;
        for (index, into) in self.record[HEAD_WORDS..].as_chunks_mut::<STEP_WORDS>().0.iter_mut().enumerate()
        {
            let [at, met, what] = self.steps[first.wrapping_add(index) % STEPS];
            // the timer counts down: how long before the record it was
            let before = if long_ago { u32::MAX } else { at.wrapping_sub(now) };
            *into = [before, met, what];
        }
        self.record[CHECK] = self.checksum();
    }

    /// The head of a record made now. Its checksum is not filled in.
    #[cold]
    #[inline(never)]
    pub fn head(&self, reason: Reason, detail: u32, state: &State) -> [u32; HEAD_WORDS] {
        let beat = &self.beat;
        let r = &state.registers;
        let stream = state.stream.unwrap_or_default();
        let mut head = [0; HEAD_WORDS];
        head[..STREAM].copy_from_slice(&[
            RECORD_MARK,
            u32::from_le_bytes([FORMAT, reason as u8, 0, self.behaviour()]),
            beat.ms,
            detail,
            beat.loops,
            beat.longest_pass,
            r.usb_status,
            r.usb_control,
            r.link_status,
            r.link_ctrl,
            r.link_flags,
            r.uep_cfg,
            r.link_err_count,
            r.stream_ctrl,
            r.command_ctrl,
            r.reply_ctrl,
            r.control_rx,
            r.control_tx,
        ]);
        let bits =
            u8::from(state.stream.is_some()) | u8::from(stream.relay) << 1 | u8::from(stream.repeats) << 2;
        head[STREAM..CHECK].copy_from_slice(&[
            stream.number,
            u32::from_le_bytes([stream.waiting, stream.sequence, stream.packets, bits]),
            stream.armed_for,
            pair(stream.frames.into(), stream.starved),
            pair(stream.trouble, stream.stops),
            state.command.bits() | state.reply.bits() << 16,
            beat.commands,
            beat.replies_taken,
            pair(stream.crossed, beat.crossed),
            pair(stream.lost, beat.lost),
            pair(stream.held, beat.held),
            pair(beat.told_again, beat.recovered),
            0,
        ]);
        head
    }

    /// The record, or `None`.
    pub fn held(&self) -> Option<&[u32; WORDS]> {
        self.is_held().then_some(&self.record)
    }

    /// Copies bytes of the record from `offset` on; zeros behind its end, or without a record.
    #[cold]
    #[inline(never)]
    pub fn read(&self, offset: usize, into: &mut [u8]) {
        for (index, byte) in into.iter_mut().enumerate() {
            let at = offset + index;
            let word = self.held().and_then(|record| record.get(at / 4)).copied().unwrap_or(0);
            *byte = word.to_le_bytes()[at % 4];
        }
    }
}

/// Where the stream's words begin in the head.
const STREAM: usize = 18;
/// Where the count of the replies the host took is.
const REPLIES_TAKEN: usize = STREAM + 7;

/// The burst a step met: its number, the ticks since it was armed (`u32::MAX`: none is out), and
/// the low bytes of the stream's counts of events that met and that were lost.
#[derive(Debug, Clone, Copy)]
pub struct StreamMet {
    pub number: u32,
    pub armed_for: u32,
    pub crossed: u8,
    pub lost: u8,
}

impl Beat {
    const fn new() -> Self {
        Self {
            mark: BEAT_MARK,
            loops: 0,
            place: PLACE_START,
            line: 0,
            ms: 0,
            stepped_ms: 0,
            next: 0,
            longest_pass: 0,
            commands: 0,
            replies_taken: 0,
            crossed: 0,
            lost: 0,
            held: 0,
            told_again: 0,
            recovered: 0,
            behaviour: 0,
        }
    }
}

#[cfg(test)]
mod tests;
