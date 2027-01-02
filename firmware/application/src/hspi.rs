//! The link to the FPGA: receiving frames on the chip's HSPI block, for the bench.
//!
//! What the block needs is in `firmware/hspi-research.md`. Little of it has been tried on a
//! device, so the firmware decides as little as it can: the host names the two configuration
//! bytes, reads the block's registers as they are, may write the ones that cannot do harm, and
//! reads the receive buffers. What the firmware does itself is what needs its speed: give the
//! FPGA a credit, wait for the frame, and check it.
//!
//! The frames are those of our send design (`gateware/send`): the header's 26 free bits hold
//! the frame's count since the design was loaded, and payload word `i` of frame `n` is
//! `{n, i}`, 16 bits each. One change of the credit line asks for one frame.

use crate::Hardware;

/// A receive buffer holds the largest payload and the 16 bytes behind it that the block may
/// write as well (`hspi-research.md`, "Sizes and alignment").
pub const BUFFER_BYTES: u16 = 4_096 + 16;
/// The most payload words of a frame.
pub const MOST_WORDS: u16 = 1_024;
/// A frame is waited for at most this long, in milliseconds.
pub const MOST_WAIT_MS: u8 = 100;

/// `R8_HSPI_CFG`, bit 6: frames go to the two buffers in turn.
pub const CFG_RX_TOGGLE: u8 = 0x40;
/// `R8_HSPI_INT_FLAG`: a frame was received.
pub const FLAG_RECEIVED: u8 = 0x02;
/// `R8_HSPI_INT_FLAG`: a FIFO of the block overflowed.
pub const FLAG_OVERFLOW: u8 = 0x04;
/// `R8_HSPI_RTX_STATUS`: the frame's CRC was wrong.
pub const STATUS_CRC: u8 = 0x02;
/// `R8_HSPI_RTX_STATUS`: the frame's number was not the one expected.
pub const STATUS_NUMBER: u8 = 0x04;
/// The sequence registers: which buffer is next, and the number.
pub const SC_TOGGLE: u8 = 0x10;
pub const SC_NUMBER: u8 = 0x0F;
/// The free bits of a frame's header.
pub const USER_BITS: u32 = 0x03FF_FFFF;
/// The free bits of a data frame that hold its count (`fpga::COUNT_BITS` there). The bit above
/// says that a design sent the frame; designs up to firmware 0.1.1 count in it too.
pub const COUNT_BITS: u32 = 0x01FF_FFFF;

/// Whether the free bits `user` are those of the data frame after the one with `before`.
fn follows(before: u32, user: u32) -> bool {
    (user ^ before.wrapping_add(1)) & COUNT_BITS == 0
}
/// The free bits of a describe frame (`fpga::DESCRIBE` in `devices/fnirsi-dla/protocol`): a
/// capture design that reports itself answers it with its report as a frame of its own.
pub const DESCRIBE_FRAME: u32 = 3;
/// The first and the last kind of frame a capture design takes (`fpga::START` and
/// `settings::LIGHT` there): start, stop, describe, trigger table, outputs, light.
pub const START_FRAME: u32 = 1;
pub const LAST_DESIGN_FRAME: u32 = 6;
/// The free bits of a stop frame (`fpga::STOP` there): a capture design ends its capture on it.
pub const STOP_FRAME: u32 = 2;

/// The two bytes the host chooses when the block is switched on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Config {
    /// `R8_HSPI_CFG`.
    pub cfg: u8,
    /// `R8_HSPI_AUX`.
    pub aux: u8,
}

impl Config {
    /// The bytes without the bits the datasheet reserves.
    pub fn new(cfg: u8, aux: u8) -> Self {
        Self { cfg: cfg & 0xEF, aux: aux & 0x3F }
    }
}

/// A register of the block the host may write. The buffer addresses are not among them (the
/// block writes memory there), nor the interrupt enables (the firmware has no handler), nor
/// anything that only matters for sending.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Register {
    Cfg,
    Ctrl,
    Aux,
    RxLen0,
    RxLen1,
    Udf0,
    Udf1,
    IntFlag,
    RxSc,
}

impl Register {
    /// The register at this offset in the block, if it is one of those.
    pub fn parse(offset: u8) -> Option<Self> {
        Some(match offset {
            0x00 => Self::Cfg,
            0x01 => Self::Ctrl,
            0x03 => Self::Aux,
            0x16 => Self::RxLen0,
            0x1A => Self::RxLen1,
            0x20 => Self::Udf0,
            0x24 => Self::Udf1,
            0x28 => Self::IntFlag,
            0x2B => Self::RxSc,
            _ => return None,
        })
    }

    pub fn offset(self) -> u8 {
        match self {
            Self::Cfg => 0x00,
            Self::Ctrl => 0x01,
            Self::Aux => 0x03,
            Self::RxLen0 => 0x16,
            Self::RxLen1 => 0x1A,
            Self::Udf0 => 0x20,
            Self::Udf1 => 0x24,
            Self::IntFlag => 0x28,
            Self::RxSc => 0x2B,
        }
    }

    /// The value as it is written: without reserved bits, and for the control register
    /// without the bit that makes the chip send a frame, which nothing here has set up.
    pub fn clean(self, value: u32) -> u32 {
        value
            & match self {
                Self::Cfg => 0xEF,
                Self::Ctrl => 0x1B,
                Self::Aux => 0x3F,
                Self::RxLen0 | Self::RxLen1 => 0x0FFF,
                Self::Udf0 | Self::Udf1 => USER_BITS,
                Self::IntFlag => 0x0F,
                Self::RxSc => 0x1F,
            }
    }
}

/// The block's registers as they read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Registers {
    pub cfg: u8,
    pub ctrl: u8,
    pub int_en: u8,
    pub aux: u8,
    pub rx_addr: [u32; 2],
    pub rx_len: [u16; 2],
    pub udf: [u32; 2],
    pub int_flag: u8,
    pub status: u8,
    pub tx_sc: u8,
    pub rx_sc: u8,
}

impl Registers {
    /// Into a reply, from byte 4.
    pub fn write(&self, reply: &mut [u8; 64]) {
        reply[4] = self.cfg;
        reply[5] = self.ctrl;
        reply[6] = self.int_en;
        reply[7] = self.aux;
        reply[8..12].copy_from_slice(&self.rx_addr[0].to_le_bytes());
        reply[12..16].copy_from_slice(&self.rx_addr[1].to_le_bytes());
        reply[16..18].copy_from_slice(&self.rx_len[0].to_le_bytes());
        reply[18..20].copy_from_slice(&self.rx_len[1].to_le_bytes());
        reply[20..24].copy_from_slice(&self.udf[0].to_le_bytes());
        reply[24..28].copy_from_slice(&self.udf[1].to_le_bytes());
        reply[28] = self.int_flag;
        reply[29] = self.status;
        reply[30] = self.tx_sc;
        reply[31] = self.rx_sc;
    }
}

/// The most words one command puts into the send buffer: what fits behind its eight bytes.
pub const MOST_PUT_WORDS: usize = 14;
/// The send buffer's length in words, and so the longest frame to the FPGA.
pub const SEND_BUFFER_WORDS: usize = 256;
/// A frame to the FPGA is waited for at most this long, in milliseconds.
pub const SEND_WAIT_MS: u32 = 10;
/// `R8_HSPI_INT_FLAG`: a frame was sent.
pub const FLAG_SENT: u8 = 0x01;

/// What sending one frame to the FPGA did: whether the block said it was sent before the time
/// was up, its flags and status then, and its send sequence register before and after.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Sent {
    pub done: bool,
    pub flags: u8,
    pub status: u8,
    pub sc_before: u8,
    pub sc_after: u8,
    /// From the start to the block's flag, in ticks of the system timer.
    pub ticks: u32,
    /// The frame did not go, and the block was switched off and on again.
    pub reset: bool,
    /// A frame came in while this one went out, so it may have gone as another kind.
    pub crossed: bool,
}

impl Sent {
    /// Into a reply, from byte 4.
    pub fn write(&self, reply: &mut [u8; 64]) {
        reply[4] = u8::from(self.done);
        reply[5] = self.flags;
        reply[6] = self.status;
        reply[7] = self.sc_before;
        reply[8] = self.sc_after;
        reply[9] = u8::from(self.reset);
        reply[12..16].copy_from_slice(&self.ticks.to_le_bytes());
    }
}

/// What the chip saw of one frame: the registers before the credit and after the frame, as
/// they read. Nothing in it is interpreted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Frame {
    /// The block said that a frame was received before the time was up.
    pub arrived: bool,
    /// `R8_HSPI_INT_FLAG` when the wait ended, before it was cleared.
    pub flags: u8,
    /// `R8_HSPI_RTX_STATUS` after the frame.
    pub status: u8,
    /// `R8_HSPI_RX_SC` before the credit and after the frame.
    pub sc_before: u8,
    pub sc_after: u8,
    pub udf: [u32; 2],
    pub rx_len: [u16; 2],
    /// From the credit to the block's flag, in ticks of the system timer.
    pub ticks: u32,
}

/// What the host asks for with one command: this many frames, each checked for this many
/// payload words (0: the payload is not looked at), each waited for this long.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ask {
    pub frames: u8,
    pub words: u16,
    pub within_ms: u8,
}

impl Ask {
    /// The request, if it asks for something possible.
    pub fn parse(frames: u8, words: u16, within_ms: u8) -> Option<Self> {
        (frames != 0 && words <= MOST_WORDS && (1..=MOST_WAIT_MS).contains(&within_ms)).then_some(Self {
            frames,
            words,
            within_ms,
        })
    }
}

/// What was wrong with a frame, as bits.
pub const WRONG_CRC: u8 = 0x01;
pub const WRONG_NUMBER: u8 = 0x02;
pub const WRONG_WORD: u8 = 0x04;
/// The frame's count is not the one after the count of the frame before.
pub const WRONG_COUNT: u8 = 0x08;
pub const WRONG_OVERFLOW: u8 = 0x10;

/// No frame was wrong.
pub const NONE: u8 = 0xFF;

/// The frames of one command, counted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Tally {
    pub asked: u8,
    /// Frames the block reported.
    pub arrived: u8,
    /// Of those, the ones with nothing wrong.
    pub good: u8,
    pub crc_errors: u8,
    pub number_errors: u8,
    pub overflows: u8,
    /// Frames with a payload word that is not `{count, index}`.
    pub wrong_words: u8,
    /// Frames whose count does not follow the count of the frame before.
    pub wrong_counts: u8,
    /// A frame did not come in time; the frames after it were not asked for.
    pub timed_out: bool,
    /// The registers of the last frame, or of the wait that ran out.
    pub last: Frame,
    /// The free header bits of the first and the last frame that arrived.
    pub first_user: u32,
    pub last_user: u32,
    /// The first frame with something wrong: its place among the frames of this command
    /// ([`NONE`]: there was none), what was wrong, and for a wrong word its index, what was
    /// read and what was expected.
    pub bad_frame: u8,
    pub bad_what: u8,
    pub bad_index: u16,
    pub bad_got: u32,
    pub bad_expected: u32,
    /// The longest and the shortest time from the credit to the block's flag, in ticks.
    pub slowest: u32,
    pub fastest: u32,
}

impl Tally {
    fn new(asked: u8) -> Self {
        Self {
            asked,
            arrived: 0,
            good: 0,
            crc_errors: 0,
            number_errors: 0,
            overflows: 0,
            wrong_words: 0,
            wrong_counts: 0,
            timed_out: false,
            last: Frame::default(),
            first_user: 0,
            last_user: 0,
            bad_frame: NONE,
            bad_what: 0,
            bad_index: 0,
            bad_got: 0,
            bad_expected: 0,
            slowest: 0,
            fastest: u32::MAX,
        }
    }

    /// Into a reply, from byte 4.
    pub fn write(&self, reply: &mut [u8; 64]) {
        reply[4] = self.asked;
        reply[5] = self.arrived;
        reply[6] = self.good;
        reply[7] = self.crc_errors;
        reply[8] = self.number_errors;
        reply[9] = self.overflows;
        reply[10] = self.wrong_words;
        reply[11] = self.wrong_counts;
        reply[12] = u8::from(self.timed_out);
        reply[13] = self.last.flags;
        reply[14] = self.last.status;
        reply[15] = self.last.sc_after;
        reply[16..18].copy_from_slice(&self.last.rx_len[0].to_le_bytes());
        reply[18..20].copy_from_slice(&self.last.rx_len[1].to_le_bytes());
        reply[20..24].copy_from_slice(&self.first_user.to_le_bytes());
        reply[24..28].copy_from_slice(&self.last_user.to_le_bytes());
        reply[28] = self.bad_frame;
        reply[29] = self.bad_what;
        reply[30..32].copy_from_slice(&self.bad_index.to_le_bytes());
        reply[32..36].copy_from_slice(&self.bad_got.to_le_bytes());
        reply[36..40].copy_from_slice(&self.bad_expected.to_le_bytes());
        reply[40..44].copy_from_slice(&self.slowest.to_le_bytes());
        reply[44..48].copy_from_slice(&self.fastest.to_le_bytes());
        reply[48] = self.last.sc_before;
        reply[52..56].copy_from_slice(&self.last.udf[0].to_le_bytes());
        reply[56..60].copy_from_slice(&self.last.udf[1].to_le_bytes());
    }
}

/// Frames taken back to back: every credit given at once, and the frames counted as the
/// block reports them. The chip's loop does nothing but read the block and call
/// [`Burst::frame`]; the payload is not looked at, there is no time for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Burst {
    pub asked: u8,
    pub arrived: u8,
    /// Frames the block took and whose count follows the one before.
    pub good: u8,
    pub crc_errors: u8,
    pub number_errors: u8,
    pub overflows: u8,
    pub wrong_counts: u8,
    /// No frame came for the time allowed, and the chip stopped waiting.
    pub timed_out: bool,
    /// The block's flags and status at the last frame, or when the wait ran out.
    pub flags: u8,
    pub status: u8,
    /// `R8_HSPI_RX_SC` before the credits and at the end.
    pub sc_before: u8,
    pub sc_after: u8,
    pub first_user: u32,
    pub last_user: u32,
    /// From the first credit to the last frame's flag, and the longest time between two
    /// flags, in ticks of the system timer.
    pub ticks: u32,
    pub longest_gap: u32,
    before: Option<u32>,
}

impl Burst {
    pub fn new(asked: u8, sc_before: u8) -> Self {
        Self {
            asked,
            arrived: 0,
            good: 0,
            crc_errors: 0,
            number_errors: 0,
            overflows: 0,
            wrong_counts: 0,
            timed_out: false,
            flags: 0,
            status: 0,
            sc_before,
            sc_after: sc_before,
            first_user: 0,
            last_user: 0,
            ticks: 0,
            longest_gap: 0,
            before: None,
        }
    }

    /// Whether every frame that was asked for has been counted.
    pub fn full(&self) -> bool {
        self.arrived >= self.asked
    }

    /// Counts one frame: the block's flags and status, its sequence register after the
    /// frame, the two user fields, and the ticks since the first credit.
    pub fn frame(&mut self, flags: u8, status: u8, sc_after: u8, udf: [u32; 2], ticks: u32) {
        // the block keeps the free bits by the number the frame was expected with
        let user = udf[usize::from(self.sc_after & 1)] & USER_BITS;
        if self.arrived == 0 {
            self.first_user = user;
        }
        self.arrived = self.arrived.saturating_add(1);
        self.longest_gap = self.longest_gap.max(ticks.wrapping_sub(self.ticks));
        self.ticks = ticks;
        self.flags = flags;
        self.status = status;
        self.sc_after = sc_after;
        let mut wrong = false;
        if status & STATUS_CRC != 0 {
            self.crc_errors += 1;
            wrong = true;
        }
        if status & STATUS_NUMBER != 0 {
            self.number_errors += 1;
            wrong = true;
        }
        if flags & FLAG_OVERFLOW != 0 {
            self.overflows += 1;
            wrong = true;
        }
        if wrong {
            self.before = None;
            return;
        }
        self.last_user = user;
        if self.before.is_some_and(|before| !follows(before, user)) {
            self.wrong_counts += 1;
        } else {
            self.good += 1;
        }
        self.before = Some(user);
    }

    /// The wait ran out with these flags and this status.
    pub fn gave_up(&mut self, flags: u8, status: u8) {
        self.timed_out = true;
        self.flags = flags;
        self.status = status;
    }

    /// Into a reply, from byte 4.
    pub fn write(&self, reply: &mut [u8; 64]) {
        reply[4] = self.asked;
        reply[5] = self.arrived;
        reply[6] = self.good;
        reply[7] = self.crc_errors;
        reply[8] = self.number_errors;
        reply[9] = self.overflows;
        reply[11] = self.wrong_counts;
        reply[12] = u8::from(self.timed_out);
        reply[13] = self.flags;
        reply[14] = self.status;
        reply[15] = self.sc_after;
        reply[20..24].copy_from_slice(&self.first_user.to_le_bytes());
        reply[24..28].copy_from_slice(&self.last_user.to_le_bytes());
        reply[40..44].copy_from_slice(&self.ticks.to_le_bytes());
        reply[44..48].copy_from_slice(&self.longest_gap.to_le_bytes());
        reply[48] = self.sc_before;
    }
}

/// Payload word `index` of the frame with this count, as the send design makes it.
pub fn word(count: u16, index: u16) -> u32 {
    (u32::from(count) << 16) | u32::from(index)
}

/// The first payload word of a frame that is not what the send design sends: its index and
/// what was read. The buffer is read in pieces, so that it need not be on the stack.
fn first_wrong_word<H: Hardware>(hardware: &mut H, buffer: u8, count: u16, words: u16) -> Option<(u16, u32)> {
    const PIECE: u16 = 16;
    let mut bytes = [0; 4 * PIECE as usize];
    let mut index = 0;
    while index < words {
        let piece = PIECE.min(words - index);
        let part = &mut bytes[..4 * usize::from(piece)];
        hardware.hspi_buffer(buffer, 4 * index, part);
        for (place, got) in (index..).zip(part.as_chunks::<4>().0) {
            let got = u32::from_le_bytes(*got);
            if got != word(count, place) {
                return Some((place, got));
            }
        }
        index += piece;
    }
    None
}

/// Gives the FPGA one credit after the other and checks the frame each brings. Stops at the
/// first frame that does not come. `config` is what the block was switched on with.
pub fn take<H: Hardware>(hardware: &mut H, config: Config, ask: Ask) -> Tally {
    let mut tally = Tally::new(ask.frames);
    let mut before: Option<u32> = None;
    for place in 0..ask.frames {
        let frame = hardware.hspi_credit(u32::from(ask.within_ms));
        tally.last = frame;
        if !frame.arrived {
            tally.timed_out = true;
            break;
        }
        tally.arrived += 1;
        tally.slowest = tally.slowest.max(frame.ticks);
        tally.fastest = tally.fastest.min(frame.ticks);

        // The block keeps the free bits by the number the frame was expected with, and
        // fills the buffer its toggle pointed at before the frame.
        let odd = frame.sc_before & 1 != 0;
        let user = frame.udf[usize::from(odd)] & USER_BITS;
        let buffer = u8::from(config.cfg & CFG_RX_TOGGLE != 0 && frame.sc_before & SC_TOGGLE != 0);
        if tally.arrived == 1 {
            tally.first_user = user;
        }
        tally.last_user = user;

        let mut what = 0;
        let mut wrong = (0, 0, 0);
        if frame.status & STATUS_CRC != 0 {
            tally.crc_errors += 1;
            what |= WRONG_CRC;
        }
        if frame.status & STATUS_NUMBER != 0 {
            tally.number_errors += 1;
            what |= WRONG_NUMBER;
        }
        if frame.flags & FLAG_OVERFLOW != 0 {
            tally.overflows += 1;
            what |= WRONG_OVERFLOW;
        }
        if what == 0 {
            // The count and the words mean something only in a frame the block took.
            if before.is_some_and(|before| !follows(before, user)) {
                tally.wrong_counts += 1;
                what |= WRONG_COUNT;
            }
            // the count's low 16 bits are in every payload word
            let [low, high, ..] = user.to_le_bytes();
            let count = u16::from_le_bytes([low, high]);
            if let Some((index, got)) = first_wrong_word(hardware, buffer, count, ask.words) {
                tally.wrong_words += 1;
                what |= WRONG_WORD;
                wrong = (index, got, word(count, index));
            }
            before = Some(user);
        } else {
            before = None;
        }
        if what == 0 {
            tally.good += 1;
        } else if tally.bad_frame == NONE {
            tally.bad_frame = place;
            tally.bad_what = what;
            (tally.bad_index, tally.bad_got, tally.bad_expected) = wrong;
        }
    }
    if tally.arrived == 0 {
        tally.fastest = 0;
    }
    tally
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A block that receives the send design's frames, with what the tests make go wrong.
    #[derive(Default)]
    pub(crate) struct Link {
        pub on: Option<Config>,
        pub starts: u32,
        pub stops: u32,
        /// The FPGA's count of frames, and the block's number.
        pub count: u32,
        pub number: u8,
        pub toggle: bool,
        pub buffers: [Vec<u8>; 2],
        pub udf: [u32; 2],
        pub words: u16,
        /// The frame with this count does not come.
        pub silent_at: Option<u32>,
        /// The frame with this count fails its CRC; with this one the block's number is off.
        pub crc_at: Option<u32>,
        pub number_at: Option<u32>,
        pub overflow_at: Option<u32>,
        /// In the frame with this count the word at this index is wrong.
        pub wrong_word: Option<(u32, u16)>,
        /// After the frame with this count the FPGA skips one.
        pub skip_after: Option<u32>,
        pub written: Vec<(Register, u32)>,
        pub credits: u32,
        /// The send buffer, the frames sent to the FPGA (the free bits and the payload), and
        /// whether the FPGA takes none.
        pub put: Vec<u32>,
        pub sent: Vec<(u32, Vec<u32>)>,
        pub deaf: bool,
        /// It does not take the next one only.
        pub deaf_once: bool,
        /// A capture design that reports itself, in place of the send design's frames.
        pub design: Option<Design>,
        /// Credits the FPGA has left over: it answers a describe frame at once.
        pub owed: u32,
        /// The received flag, as a frame left it that nothing has waited for yet.
        pub waiting: bool,
        /// A block ends during each of the next sends, at this step of it.
        pub meanwhile: Vec<Step>,
    }

    /// Where in the sending of a frame a block of the FPGA's ends.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub(crate) enum Step {
        /// Before the user fields are written.
        Before,
        /// Between the user fields and the frame's header: the block's takes their place.
        UserFields,
        /// After the frame has gone.
        After,
    }

    /// As much of a capture design as the firmware talks to.
    #[derive(Default)]
    pub(crate) struct Design {
        /// The report's words, without the status.
        pub report: Vec<u32>,
        pub outputs_on: u8,
        /// The nonce of the outputs frame in force.
        pub outputs_nonce: u16,
        /// So many outputs frames are lost on the way: the block sends them, nothing changes.
        pub lost: u8,
        /// The light frames' states, in order.
        pub lights: Vec<u32>,
    }

    impl Design {
        #[allow(clippy::cast_possible_truncation)] // four bits, and a half word
        fn take(&mut self, user: u32, words: &[u32]) {
            match user {
                5 if self.lost > 0 => self.lost -= 1,
                5 => {
                    self.outputs_on = ((words[0] >> 8) & 0x0F) as u8;
                    self.outputs_nonce = (words[0] >> 16) as u16;
                }
                6 => self.lights.push(words[0] >> 8 & 0x0F),
                _ => {}
            }
        }

        /// The report and its status, as a frame carries them.
        fn answer(&self) -> Vec<u8> {
            let status = logica_fnirsi_dla_protocol::design::Status {
                outputs_on: self.outputs_on,
                outputs: self.outputs_nonce,
                ..Default::default()
            };
            self.report.iter().chain(&status.encode()).flat_map(|word| word.to_le_bytes()).collect()
        }
    }

    impl Link {
        pub fn sending(words: u16) -> Self {
            Self { words, buffers: [vec![0xEE; 4112], vec![0xEE; 4112]], ..Self::default() }
        }

        pub fn put(&mut self, at: u16, words: &[u32]) {
            self.put.resize(SEND_BUFFER_WORDS, 0);
            let at = usize::from(at);
            self.put[at..at + words.len()].copy_from_slice(words);
        }

        pub fn send(&mut self, user: u32, words: u16) -> Sent {
            #[allow(clippy::cast_possible_truncation)]
            let before = self.sent.len() as u8 & 0x0F;
            let once = core::mem::take(&mut self.deaf_once);
            if self.deaf || once {
                return Sent { sc_before: before, sc_after: before, ticks: 600_000, ..Sent::default() };
            }
            self.put.resize(SEND_BUFFER_WORDS, 0);
            let step = (!self.meanwhile.is_empty()).then(|| self.meanwhile.remove(0));
            let mut kind = user;
            let mut flags = FLAG_SENT;
            if let Some(step) = step {
                if step == Step::UserFields {
                    // the block's number in the capture, never the kind that was meant
                    kind = 0x100 + self.count;
                }
                flags |= self.deliver().flags;
            }
            self.sent.push((kind, self.put[..usize::from(words)].to_vec()));
            if let Some(design) = &mut self.design {
                design.take(kind, &self.put[..usize::from(words)]);
            }
            if user == DESCRIBE_FRAME && self.owed > 0 {
                self.owed -= 1;
                self.waiting = self.deliver().arrived;
            }
            let crossed = flags & FLAG_RECEIVED != 0;
            let sc_after = (before + 1) & 0x0F;
            Sent { done: true, flags, sc_before: before, sc_after, crossed, ..Sent::default() }
        }

        pub fn registers(&self) -> Registers {
            Registers {
                cfg: self.on.map_or(0x82, |config| config.cfg),
                ctrl: if self.on.is_some() { 0x03 } else { 0x18 },
                aux: self.on.map_or(0, |config| config.aux),
                rx_addr: [0x2002_8000, 0x2002_9040],
                udf: self.udf,
                rx_sc: self.number | (u8::from(self.toggle) << 4),
                ..Registers::default()
            }
        }

        pub fn credit(&mut self) -> Frame {
            self.credits += 1;
            // the flag of a frame that came already ends the wait at once, and the credit is
            // left over
            if core::mem::take(&mut self.waiting) {
                self.owed += 1;
                let sc = self.number | (u8::from(self.toggle) << 4);
                let (udf, flags) = (self.udf, FLAG_RECEIVED);
                return Frame { arrived: true, flags, sc_before: sc, sc_after: sc, udf, ..Frame::default() };
            }
            let asked = self.sent.last().is_some_and(|(user, _)| *user == DESCRIBE_FRAME);
            if let Some(design) = self.design.as_ref().filter(|_| asked) {
                let answer = design.answer();
                let toggled = self.on.is_some_and(|config| config.cfg & CFG_RX_TOGGLE != 0);
                let buffer = usize::from(toggled && self.toggle);
                self.buffers[buffer][..answer.len()].copy_from_slice(&answer);
                let sc_before = self.number | (u8::from(self.toggle) << 4);
                self.number = (self.number + 1) & SC_NUMBER;
                self.toggle ^= toggled;
                let sc_after = self.number | (u8::from(self.toggle) << 4);
                let flags = FLAG_RECEIVED;
                return Frame { arrived: true, flags, sc_before, sc_after, ..Frame::default() };
            }
            self.deliver()
        }

        /// The FPGA's next frame comes.
        pub fn deliver(&mut self) -> Frame {
            let sc_before = self.number | (u8::from(self.toggle) << 4);
            let count = self.count;
            let mut frame =
                Frame { sc_before, sc_after: sc_before, udf: self.udf, ticks: 700, ..Frame::default() };
            if self.silent_at == Some(count) {
                return frame;
            }
            self.count += if self.skip_after == Some(count) { 2 } else { 1 };
            frame.arrived = true;
            frame.flags = FLAG_RECEIVED;
            if self.overflow_at == Some(count) {
                frame.flags |= FLAG_OVERFLOW;
            }
            if self.crc_at == Some(count) {
                frame.status |= STATUS_CRC;
            }
            if self.number_at == Some(count) {
                frame.status |= STATUS_NUMBER;
            }
            if frame.status == 0 {
                let toggled = self.on.is_some_and(|config| config.cfg & CFG_RX_TOGGLE != 0);
                let buffer = usize::from(toggled && self.toggle);
                for index in 0..self.words {
                    let [low, high, ..] = count.to_le_bytes();
                    let mut value = word(u16::from_le_bytes([low, high]), index);
                    if self.wrong_word == Some((count, index)) {
                        value ^= 0x0100;
                    }
                    let at = 4 * usize::from(index);
                    self.buffers[buffer][at..at + 4].copy_from_slice(&value.to_le_bytes());
                }
                self.udf[usize::from(self.number & 1)] = count & USER_BITS;
                self.number = (self.number + 1) & SC_NUMBER;
                self.toggle ^= toggled;
            }
            frame.udf = self.udf;
            frame.sc_after = self.number | (u8::from(self.toggle) << 4);
            frame.rx_len = [5, 0];
            frame
        }

        /// As the chip's loop does it: all credits, then a frame for each until one is silent.
        pub fn burst(&mut self, credits: u8) -> Burst {
            let mut burst = Burst::new(credits, self.number | (u8::from(self.toggle) << 4));
            let mut ticks = 0;
            while !burst.full() {
                let frame = self.credit();
                if !frame.arrived {
                    burst.gave_up(frame.flags, frame.status);
                    break;
                }
                ticks += frame.ticks;
                burst.frame(frame.flags, frame.status, frame.sc_after, frame.udf, ticks);
            }
            burst
        }
    }

    /// A chip of which only the link matters.
    struct Chip(Link);

    impl Hardware for Chip {
        fn failures(&mut self) -> &mut crate::failure::Recorder {
            unreachable!("the link to the FPGA keeps none")
        }
        fn set_reset_keep(&mut self, _: u8) {}
        fn reset(&mut self) {}
        fn set_fpga_supply(&mut self, _: bool) {}
        fn wait_ms(&mut self, _: u32) {}
        fn read_ports(&mut self) -> [u32; 4] {
            [0; 4]
        }
        fn read_usb3(&mut self) -> [u32; 8] {
            [0; 8]
        }
        fn set_line(&mut self, _: crate::lines::Setting) {}
        fn flash_exchange(&mut self, _: &[u8], _: &mut [u8]) {}
        fn listen_while_fpga_starts(&mut self, _: &mut crate::bus::Heard) {}
        fn hspi_start(&mut self, config: Config) {
            self.0.on = Some(config);
        }
        fn hspi_stop(&mut self) {
            self.0.on = None;
        }
        fn hspi_registers(&mut self) -> Registers {
            self.0.registers()
        }
        fn hspi_write(&mut self, register: Register, value: u32) {
            if register == Register::IntFlag && value & u32::from(FLAG_RECEIVED) != 0 {
                self.0.waiting = false;
            }
            self.0.written.push((register, value));
        }
        fn hspi_credit(&mut self, _: u32) -> Frame {
            self.0.credit()
        }
        fn hspi_buffer(&mut self, buffer: u8, offset: u16, into: &mut [u8]) {
            let from = usize::from(offset);
            into.copy_from_slice(&self.0.buffers[usize::from(buffer)][from..from + into.len()]);
        }
        fn hspi_burst(&mut self, credits: u8, _: u32) -> Burst {
            self.0.burst(credits)
        }
        fn hspi_put(&mut self, at: u16, words: &[u32]) {
            self.0.put(at, words);
        }
        fn hspi_send(&mut self, user: u32, words: u16) -> Sent {
            self.0.send(user, words)
        }
    }

    const PLAIN: Config = Config { cfg: 0x0B, aux: 0x21 };
    const TOGGLED: Config = Config { cfg: 0x4B, aux: 0x21 };

    fn chip(config: Config, words: u16) -> Chip {
        let mut link = Link::sending(words);
        link.on = Some(config);
        Chip(link)
    }

    fn ask(frames: u8, words: u16) -> Ask {
        Ask::parse(frames, words, 10).unwrap()
    }

    #[test]
    fn frames_as_the_send_design_makes_them_are_all_good() {
        for config in [PLAIN, TOGGLED] {
            let mut chip = chip(config, 256);
            // more than sixteen, so the number wraps, and from a count that is not 0
            chip.0.count = 0x0001_FFF0;
            let tally = take(&mut chip, config, ask(40, 256));
            assert_eq!((tally.asked, tally.arrived, tally.good), (40, 40, 40), "{config:?}");
            assert_eq!((tally.first_user, tally.last_user), (0x0001_FFF0, 0x0002_0017));
            assert_eq!(tally.bad_frame, NONE);
            assert!(!tally.timed_out);
            assert_eq!((tally.slowest, tally.fastest), (700, 700));
            assert_eq!(chip.0.credits, 40, "one credit for each frame");
        }
    }

    #[test]
    fn a_frame_that_does_not_come_ends_the_command() {
        let mut chip = chip(PLAIN, 8);
        chip.0.silent_at = Some(3);
        let tally = take(&mut chip, PLAIN, ask(10, 8));
        assert_eq!((tally.arrived, tally.good), (3, 3));
        assert!(tally.timed_out);
        assert_eq!(chip.0.credits, 4, "no credit after the one that brought nothing");
        assert_eq!(tally.bad_frame, NONE, "a frame that did not come is not a wrong frame");
    }

    #[test]
    fn nothing_at_all_is_said_as_such() {
        let mut chip = chip(PLAIN, 8);
        chip.0.silent_at = Some(0);
        let tally = take(&mut chip, PLAIN, ask(5, 8));
        assert_eq!((tally.arrived, tally.good, tally.fastest, tally.slowest), (0, 0, 0, 0));
        assert!(tally.timed_out);
    }

    #[test]
    fn what_the_block_says_is_wrong_is_counted_and_the_first_is_named() {
        let mut chip = chip(PLAIN, 8);
        chip.0.crc_at = Some(2);
        chip.0.number_at = Some(4);
        chip.0.overflow_at = Some(5);
        let tally = take(&mut chip, PLAIN, ask(8, 8));
        assert_eq!(tally.arrived, 8);
        assert_eq!((tally.crc_errors, tally.number_errors, tally.overflows), (1, 1, 1));
        assert_eq!(tally.good, 5);
        assert_eq!((tally.bad_frame, tally.bad_what), (2, WRONG_CRC));
        assert_eq!(tally.wrong_counts, 0, "the frame after a bad one is not held against its count");
    }

    #[test]
    fn a_wrong_word_is_found_with_its_place() {
        for index in [0, 15, 16, 255] {
            let mut chip = chip(TOGGLED, 256);
            chip.0.wrong_word = Some((1, index));
            let tally = take(&mut chip, TOGGLED, ask(3, 256));
            assert_eq!((tally.arrived, tally.good, tally.wrong_words), (3, 2, 1), "word {index}");
            assert_eq!((tally.bad_frame, tally.bad_what, tally.bad_index), (1, WRONG_WORD, index));
            assert_eq!(tally.bad_expected, word(1, index));
            assert_eq!(tally.bad_got, word(1, index) ^ 0x0100);
        }
    }

    #[test]
    fn the_payload_is_left_alone_when_no_words_are_asked_for() {
        let mut chip = chip(PLAIN, 256);
        chip.0.wrong_word = Some((0, 7));
        let tally = take(&mut chip, PLAIN, ask(2, 0));
        assert_eq!((tally.good, tally.wrong_words), (2, 0));
    }

    #[test]
    fn a_frame_the_fpga_left_out_shows_in_the_count() {
        let mut chip = chip(PLAIN, 4);
        chip.0.skip_after = Some(1);
        let tally = take(&mut chip, PLAIN, ask(4, 4));
        assert_eq!((tally.arrived, tally.good, tally.wrong_counts), (4, 3, 1));
        assert_eq!((tally.bad_frame, tally.bad_what), (2, WRONG_COUNT));
    }

    #[test]
    fn a_count_goes_on_with_the_designs_mark_and_without_it() {
        use logica_fnirsi_dla_protocol::fpga::{COUNT_BITS as HOSTS, data_frame_bits};
        assert_eq!(COUNT_BITS, HOSTS);
        // a design that marks its frames: also where its count goes round
        for count in [0, 1, 0xFFFF, COUNT_BITS - 1, COUNT_BITS] {
            assert!(follows(data_frame_bits(count), data_frame_bits(count + 1)), "{count:#x}");
            assert!(!follows(data_frame_bits(count), data_frame_bits(count + 2)), "{count:#x}");
        }
        // a design up to firmware 0.1.1, whose count has all 26 bits
        for count in [0, COUNT_BITS, COUNT_BITS + 1, USER_BITS] {
            assert!(follows(count, (count + 1) & USER_BITS), "{count:#x}");
            assert!(!follows(count, count), "{count:#x}");
        }
    }

    #[test]
    fn frames_back_to_back_are_counted_by_what_the_block_says_and_by_their_counts() {
        let mut link = Link::sending(256);
        link.on = Some(TOGGLED);
        link.count = 0x03FF_FFF0; // the count wraps within the burst
        let burst = link.burst(40);
        assert_eq!((burst.asked, burst.arrived, burst.good), (40, 40, 40));
        assert_eq!((burst.first_user, burst.last_user), (0x03FF_FFF0, 0x17));
        assert_eq!((burst.ticks, burst.longest_gap), (40 * 700, 700));
        assert!(burst.full() && !burst.timed_out);
        assert_eq!((burst.sc_before, burst.sc_after), (0x00, 0x08), "40 frames on: number 8, buffer 0");

        // one with a CRC error, one the FPGA left out, and one that never comes
        link.crc_at = Some(0x0400_001A);
        link.skip_after = Some(0x0400_001C);
        link.silent_at = Some(0x0400_0022);
        let burst = link.burst(20);
        assert_eq!((burst.arrived, burst.crc_errors, burst.wrong_counts), (9, 1, 1));
        assert_eq!(burst.good, 7, "the frame after the bad one is not held against its count");
        assert!(burst.timed_out && !burst.full());

        let mut reply = [0; 64];
        burst.write(&mut reply);
        assert_eq!(reply[4..13], [20, 9, 7, 1, 0, 0, 0, 1, 1]);
    }

    #[test]
    fn the_most_frames_of_the_most_words_across_the_count_wrap_are_all_good() {
        for config in [PLAIN, TOGGLED] {
            let mut chip = chip(config, MOST_WORDS);
            chip.0.count = USER_BITS - 100;
            let tally = take(&mut chip, config, Ask::parse(255, MOST_WORDS, MOST_WAIT_MS).unwrap());
            assert_eq!((tally.arrived, tally.good, tally.wrong_words, tally.wrong_counts), (255, 255, 0, 0));
            assert_eq!(tally.last_user, (USER_BITS - 100 + 254) & USER_BITS);
        }
    }

    #[test]
    fn a_wrong_last_word_of_the_biggest_frame_is_found_and_so_is_one_in_the_last_piece() {
        for index in [MOST_WORDS - 1, MOST_WORDS - 15, MOST_WORDS - 16] {
            let mut chip = chip(TOGGLED, MOST_WORDS);
            chip.0.wrong_word = Some((0, index));
            let tally = take(&mut chip, TOGGLED, ask(1, MOST_WORDS));
            assert_eq!((tally.wrong_words, tally.bad_index), (1, index));
        }
    }

    #[test]
    fn a_burst_of_the_most_credits_counts_without_overflowing_when_every_frame_is_bad() {
        let mut burst = Burst::new(255, 0);
        for index in 0..255u32 {
            burst.frame(
                FLAG_RECEIVED | FLAG_OVERFLOW,
                STATUS_CRC | STATUS_NUMBER,
                0x1F,
                [index; 2],
                index * 700,
            );
        }
        assert_eq!((burst.arrived, burst.good, burst.crc_errors, burst.overflows), (255, 0, 255, 255));
        assert!(burst.full());
        let mut reply = [0; 64];
        burst.write(&mut reply);
        assert_eq!(reply[5..9], [255, 0, 255, 255]);
    }

    #[test]
    fn a_request_for_nothing_or_too_much_is_not_one() {
        assert!(Ask::parse(0, 8, 10).is_none());
        assert!(Ask::parse(1, MOST_WORDS + 1, 10).is_none());
        assert!(Ask::parse(1, 8, 0).is_none());
        assert!(Ask::parse(1, 8, MOST_WAIT_MS + 1).is_none());
        assert!(Ask::parse(255, MOST_WORDS, MOST_WAIT_MS).is_some());
    }

    #[test]
    fn only_harmless_registers_can_be_written_and_only_their_bits() {
        let writable = [0x00, 0x01, 0x03, 0x16, 0x1A, 0x20, 0x24, 0x28, 0x2B];
        for offset in 0..=0xFF {
            let register = Register::parse(offset);
            assert_eq!(register.is_some(), writable.contains(&offset), "offset {offset:#x}");
            if let Some(register) = register {
                assert_eq!(register.offset(), offset);
            }
        }
        // not the bit that sends a frame, and no interrupt enables at all
        assert_eq!(Register::Ctrl.clean(0xFF), 0x1B);
        assert!(Register::parse(0x02).is_none());
        // not the buffers' addresses
        assert!(Register::parse(0x0C).is_none() && Register::parse(0x10).is_none());
        assert_eq!(Register::Udf0.clean(u32::MAX), USER_BITS);
        assert_eq!(Config::new(0xFF, 0xFF), Config { cfg: 0xEF, aux: 0x3F });
    }
}
