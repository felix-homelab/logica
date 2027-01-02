// SPDX-License-Identifier: Apache-2.0

//! The settings our capture designs take from the MCU (gateware/stream/rtl/stream_core.v):
//! frames that go to the FPGA over the HSPI link, through our firmware's send command
//! ([`crate::ours::hspi_send`]). The frame's 26 free header bits say what it is; its payload
//! words carry the values. A frame with a wrong CRC, or of a kind the design does not know,
//! changes nothing.
//!
//! - [`START`]: word 0 the clocks of [`CLOCK_HZ`] per sample (0: the design's own), word 1 the
//!   word for the design's top ([`InputsSetting`] for gateware/inputs), and for a [`Trigger`]
//!   words 2 to 5. Everything starts
//!   again: nothing owed, the count of frames and the frames' numbers at 0, both buffers empty,
//!   the sample index at 0. Sampling begins at the next credit. The MCU's HSPI block must be
//!   switched on before it, as that puts its number back to 0 too.
//!   A start may carry a lane map in words 6 to 8 ([`LaneMap`]): which input each lane of the
//!   sample is. The trigger's words then name lanes, not inputs. A start without them (2 or 6
//!   words) is what every design takes today: lane i is input i.
//! - [`DESCRIBE`]: the design answers with a report ([`crate::design`]) as a frame of its own.
//! - [`STOP`]: no more samples; the block in work goes out as the capture's last.

/// The free bits of a start frame.
pub const START: u32 = 1;
/// The free bits of a stop frame.
pub const STOP: u32 = 2;
/// The free bits of a describe frame: the design answers with its report
/// ([`crate::design::Report`]) and ignores the payload, which our firmware sends as one word 0
/// (`0xDC` with 10, [`crate::ours::hspi_ask`]). A design that does not know it changes nothing
/// and does not answer, which is how the host tells a design from before the report.
pub const DESCRIBE: u32 = 3;
/// Set in the free bits of every frame a capture design sends, so that none of them is a
/// command's (#492): the MCU's block keeps the free bits it sends and those it receives in the
/// same registers, and a frame that comes in while one goes out can change them. Designs of the
/// DLA firmware 0.1.0 and 0.1.1 do not set it.
pub const FROM_DESIGN: u32 = 1 << 25;
/// The free bits that hold a data frame's count: the count goes round after 2^25 frames.
pub const COUNT_BITS: u32 = FROM_DESIGN - 1;

/// The free bits of the data frame that is the `count`th after a start, from 0.
#[must_use]
pub const fn data_frame_bits(count: u32) -> u32 {
    FROM_DESIGN | (count & COUNT_BITS)
}
/// The clock the designs sample on: 100 MHz, made by the FPGA's PLL from the board's 50 MHz
/// oscillator (gateware/stream/rtl/sample_clock.v).
pub const CLOCK_HZ: u32 = 100_000_000;
/// The fastest rate is the clock: a sample in every clock (the window before the packer takes
/// one in every clock, with the drops before it).
pub const LEAST_DIVIDE: u32 = 1;
/// The most clocks per sample the design's divider holds (24 bits): about 6 samples a second.
pub const MOST_DIVIDE: u32 = (1 << 24) - 1;

/// The clocks per sample for a rate in samples per second: `None` unless the rate divides the
/// clock into [`LEAST_DIVIDE`] to [`MOST_DIVIDE`] clocks exactly.
pub fn divide(rate_hz: u32) -> Option<u32> {
    divide_at(CLOCK_HZ, rate_hz)
}

/// The same for a design that counts in `base_rate_hz` (1 GS/s for the fast designs, whose
/// start word then counts samples times of 1 ns, not clocks of 10 ns).
pub fn divide_at(base_rate_hz: u32, rate_hz: u32) -> Option<u32> {
    if rate_hz == 0 || base_rate_hz == 0 || !base_rate_hz.is_multiple_of(rate_hz) {
        return None;
    }
    Some(base_rate_hz / rate_hz).filter(|divide| (LEAST_DIVIDE..=MOST_DIVIDE).contains(divide))
}

/// A start's payload: the clocks per sample (0 for the design's own) and the top's word.
pub fn start(divide: u32, top: u32) -> [u32; 2] {
    [divide, top]
}

/// A start's word 0: the clocks per sample (bits 23:0) and the channels in a sample (bits
/// 25:24: 0 all 32, 1 the first 16, 2 the first 8, 3 the first 4, or the lanes the lane map
/// names). With fewer channels a block holds more
/// samples, so the link carries a faster rate of signals that do not make runs.
pub fn rate_word(divide: u32, width: crate::packed::Width) -> u32 {
    let channels = match width {
        crate::packed::Width::W4 => 3,
        crate::packed::Width::W32 => 0,
        crate::packed::Width::W16 => 1,
        crate::packed::Width::W8 => 2,
    };
    (divide & MOST_DIVIDE) | channels << 24
}

/// Where a start's word 0 says how many sample times a sample of 4 lanes holds (bits 27:26,
/// [`fast_rate_word`]). Designs before the fast design's modes do not read these bits.
pub const TIMES_SHIFT: u32 = 26;

/// How the fast design (`gateware/fast`, its modes taken from the start) carries `channels`
/// channels: the width of its blocks and the sample times each sample of a block holds. There
/// is no width under 4 lanes, so 1 and 2 channels ride in blocks of 4 lanes, **folded**: a
/// sample of the block holds 4 sample times of the one channel, or 2 of the two, the earliest
/// in the lowest bits (lane `c + t * channels` is channel `c` at time `t`). The block's index,
/// count and drops then count its 4-lane samples, each `times` sample times long. Folded, 1 GS/s
/// on 2 channels is 250 MB/s in blocks and on 1 channel 125, where 4 lanes at 1 GS/s with lanes
/// unused would be 500. `None` for a count of channels the design has no mode for.
pub const fn fast_fold(channels: u32) -> Option<(crate::packed::Width, u32)> {
    use crate::packed::Width;
    match channels {
        1 => Some((Width::W4, 4)),
        2 => Some((Width::W4, 2)),
        4 => Some((Width::W4, 1)),
        8 => Some((Width::W8, 1)),
        16 => Some((Width::W16, 1)),
        32 => Some((Width::W32, 1)),
        _ => None,
    }
}

/// A start's word 0 for the fast design: [`rate_word`] for the width that carries `channels`
/// and, in bits 27:26, the sample times in a sample: 0 for one, 1 for two (2 channels), 2 for
/// four (1 channel). `divide` counts base clocks of 1 ns; 0 asks for the width's own rate.
pub fn fast_rate_word(divide: u32, channels: u32) -> Option<u32> {
    let (width, times) = fast_fold(channels)?;
    let times_code = match times {
        2 => 1,
        4 => 2,
        _ => 0,
    };
    Some(rate_word(divide, width) | times_code << TIMES_SHIFT)
}

/// The width of the blocks a start's word 0 asks for: its channels code (bits 25:24: 0 for 32
/// lanes, 1 for 16, 2 for 8, 3 for 4), which is not the block's width code.
pub const fn width_of(word: u32) -> crate::packed::Width {
    use crate::packed::Width;
    match (word >> 24) & 3 {
        0 => Width::W32,
        1 => Width::W16,
        2 => Width::W8,
        _ => Width::W4,
    }
}

/// The sample times a fast start's word 0 asks each sample to hold (1, 2 or 4).
pub const fn times_of(word: u32) -> u32 {
    match (word >> TIMES_SHIFT) & 3 {
        1 => 2,
        2 => 4,
        _ => 1,
    }
}

/// The 4-lane sample `value` of a folded block, unfolded: its `times` sample times of
/// `4 / times` channels each, the earliest first. With `times` other than 2 or 4 the sample is
/// not folded, and comes as it is, of whatever width.
pub fn unfold(value: u32, times: u32) -> impl Iterator<Item = u32> {
    let (times, channels, mask) = match times {
        2 => (2, 2, 0b11),
        4 => (4, 1, 0b1),
        _ => (1, 0, u32::MAX),
    };
    (0..times).map(move |time| (value >> (time * channels)) & mask)
}

/// What a capture waits for (gateware/stream/rtl/sample_window.v): the first sample that has
/// `value` on the lines of `mask`, if `edge` has a line differs on one of those from the
/// sample before, and has `before` samples before it (a match sooner after the start is passed
/// over). The capture then holds those `before` samples and everything after; the block that starts with the trigger's sample says so (`packed::Taken::trigger`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Trigger {
    pub mask: u32,
    pub value: u32,
    pub edge: u32,
    /// Samples kept from before the trigger's: at most [`MOST_BEFORE`].
    pub before: u16,
}

/// The most samples a capture design keeps from before its trigger: its window of 4,096
/// samples, less a few for the samples that come while it is read.
pub const MOST_BEFORE: u16 = 4088;

impl Trigger {
    /// A rising edge on one line.
    pub const fn rising(line: u8, before: u16) -> Self {
        let bit = 1 << (line & 31);
        Self { mask: bit, value: bit, edge: bit, before }
    }

    /// A falling edge on one line.
    pub const fn falling(line: u8, before: u16) -> Self {
        let bit = 1 << (line & 31);
        Self { mask: bit, value: 0, edge: bit, before }
    }

    /// Whether it waits for anything: with no line in the mask or the edge it fires at once.
    pub const fn waits(&self) -> bool {
        self.mask != 0 || self.edge != 0
    }
}

/// A start's payload with a trigger.
pub fn start_triggered(divide: u32, top: u32, trigger: Trigger) -> [u32; 6] {
    [divide, top, trigger.mask, trigger.value, trigger.edge, u32::from(trigger.before.min(MOST_BEFORE))]
}

/// The longest period of the fast design's test pattern that changes every so many samples
/// (`gateware/fast/rtl/fast_divide.v`, the start's word 9 bits 23:0).
pub const MOST_PERIOD: u32 = (1 << 24) - 1;

/// A start for the fast design's test pattern build (`gateware/fast`, `fast_pattern_memory_top`)
/// with the pattern that changes every `period` samples (`packed::period_pattern`): word 0 (the
/// mode), no top word (the build reads none; no output is switched on), no trigger, no lane map
/// (words 6 to 8 are 0), and the period in word 9. A period of 0 asks for the stream pattern; one
/// longer than [`MOST_PERIOD`] is cut to it. The design changes at most once in the samples of a
/// clock, so a period must be 1 or at least the samples in a word (`fast_divide.v`).
pub fn start_pattern(word: u32, period: u32) -> [u32; 10] {
    [word, 0, 0, 0, 0, 0, 0, 0, 0, period.min(MOST_PERIOD)]
}

/// The most lanes a lane map names: a sample of 4, 8 or 16 lanes, each one of the 32 inputs.
pub const MOST_LANES: usize = 16;

/// Which input each lane of a sample carries. Lane i is bit i of a sample and of the trigger's
/// words; `inputs[i]` is the input it is read from (0 to 31, each at most once). With 32 lanes
/// there is nothing to choose and no map is sent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LaneMap {
    inputs: Vec<u8>,
}

/// Why a set of inputs is not a lane map.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LaneMapError {
    /// The map has this many lanes, not 4, 8 or 16.
    Lanes(usize),
    /// The input is not one of the 32.
    NoSuchInput(u8),
    /// The input is named for two lanes.
    Twice(u8),
    /// Bits 31:30 of a map word are set, or words are set for lanes past the last.
    Stray,
}

impl core::fmt::Display for LaneMapError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Lanes(count) => {
                write!(f, "A lane map has 4, 8 or 16 lanes; this one has {count}.")
            }
            Self::NoSuchInput(input) => write!(f, "There is no input {input}; the inputs are 0 to 31."),
            Self::Twice(input) => write!(f, "Input {input} is named for two lanes; each input is read once."),
            Self::Stray => write!(f, "A lane map has bits set where it has none."),
        }
    }
}

impl LaneMap {
    /// A map of `inputs`, one for each lane, in lane order.
    pub fn new(inputs: &[u8]) -> Result<Self, LaneMapError> {
        if !matches!(inputs.len(), 4 | 8 | 16) {
            return Err(LaneMapError::Lanes(inputs.len()));
        }
        let mut seen = 0u32;
        for &input in inputs {
            if input >= 32 {
                return Err(LaneMapError::NoSuchInput(input));
            }
            if seen & (1 << input) != 0 {
                return Err(LaneMapError::Twice(input));
            }
            seen |= 1 << input;
        }
        Ok(Self { inputs: inputs.to_vec() })
    }

    /// The map for a folded mode of the fast design ([`fast_fold`]): the 1 or 2 inputs
    /// chosen on the first lanes, the rest of the 4 lanes the lowest inputs not chosen, which
    /// the design samples and the host does not read. 4 or more inputs as [`LaneMap::new`].
    pub fn folded(inputs: &[u8]) -> Result<Self, LaneMapError> {
        if !matches!(inputs.len(), 1 | 2) {
            return Self::new(inputs);
        }
        let mut lanes = inputs.to_vec();
        for spare in 0..32u8 {
            if lanes.len() == 4 {
                break;
            }
            if !inputs.contains(&spare) {
                lanes.push(spare);
            }
        }
        Self::new(&lanes)
    }

    /// The input of each lane.
    pub fn inputs(&self) -> &[u8] {
        &self.inputs
    }

    /// The lane that reads `input`, if one does.
    pub fn lane_of(&self, input: u8) -> Option<usize> {
        self.inputs.iter().position(|&of| of == input)
    }

    /// The width of a sample of this map's lanes.
    pub fn width(&self) -> crate::packed::Width {
        match self.inputs.len() {
            4 => crate::packed::Width::W4,
            8 => crate::packed::Width::W8,
            _ => crate::packed::Width::W16,
        }
    }

    /// Whether lane i is input i: what a start without a map means.
    pub fn is_first(&self) -> bool {
        self.inputs.iter().enumerate().all(|(lane, &input)| usize::from(input) == lane)
    }

    /// The three words of a start: lane i in bits `5 * (i % 6) + 4 : 5 * (i % 6)` of word
    /// `i / 6`, so no lane straddles a word. Lanes past the last are 0, and bits 31:30 are 0.
    pub fn words(&self) -> [u32; 3] {
        let mut words = [0u32; 3];
        for (lane, &input) in self.inputs.iter().enumerate() {
            words[lane / 6] |= u32::from(input) << (5 * (lane % 6));
        }
        words
    }

    /// The map the words of a start say for `lanes` lanes.
    pub fn from_words(words: [u32; 3], lanes: usize) -> Result<Self, LaneMapError> {
        if !matches!(lanes, 4 | 8 | 16) {
            return Err(LaneMapError::Lanes(lanes));
        }
        let inputs: Vec<u8> =
            (0..lanes).map(|lane| ((words[lane / 6] >> (5 * (lane % 6))) & 0x1F) as u8).collect();
        let map = Self::new(&inputs)?;
        if map.words() != words {
            return Err(LaneMapError::Stray);
        }
        Ok(map)
    }
}

/// A start's payload with a lane map: the trigger's four words as for [`start_triggered`] (a
/// trigger that waits for nothing when there is none, which fires at once) and the map's three.
/// The trigger's mask, value and edge then name lanes.
pub fn start_mapped(divide: u32, top: u32, trigger: Option<Trigger>, map: &LaneMap) -> [u32; 9] {
    let trigger = trigger.unwrap_or(Trigger { mask: 0, value: 0, edge: 0, before: 0 });
    let [a, b, c, d, e, f] = start_triggered(divide, top, trigger);
    let [m0, m1, m2] = map.words();
    [a, b, c, d, e, f, m0, m1, m2]
}

/// The top's word of a start of the fast design (gateware/fast): the threshold's duty (bits
/// 10:0) and sign (bit 11), and nothing else. The design reads no other bit but those of
/// [`LinkLevels`], and neither sets bit 12, the inputs design's test outputs: **the PWM outputs stay
/// off**.
pub fn fast_top_word(duty: u16, sign: bool) -> u32 {
    u32::from(duty & 0x7FF) | u32::from(sign) << 11
}

/// Levels for one capture with a design that sends blocks of changes only when needed
/// (gateware/fast, "Changes when needed"), in place of those it was built with: the bench's, which
/// looks for the best ones, or those the rate asks for ([`LinkLevels::for_rate`]). They go into the
/// start's word 1, on top of [`fast_top_word`], and only to a design that says it takes them
/// (`design::Features::takes_levels`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LinkLevels {
    /// While the link keeps up, a block goes out plain from this many groups of 4 bits in its first
    /// 250 words: a multiple of 128 up to 1,920, which means that changes are always sent.
    pub plain_from: Option<u32>,
    /// The link counts as behind from this many MiB held in the design's memory, a power of two ...
    pub pressed_mib: Option<u32>,
    /// ... until fewer than this many are held.
    pub eased_mib: Option<u32>,
}

impl LinkLevels {
    /// The levels the designs are built with (`fast_needed_top.v`).
    pub const PRESSED_MIB: u32 = 32;
    pub const EASED_MIB: u32 = 4;
    /// [`LinkLevels::plain_from`] for changes wherever they save something, however the link does.
    pub const ALWAYS_CHANGES: u32 = 1_920;
    /// The most bytes of samples a second that go out plain without a drop: the release's top
    /// rates. Of twice that plain blocks come faster than the design hands them on, however empty
    /// its memory is (bench, 2026-12-27).
    pub const PLAIN_BYTES_A_SECOND: f64 = 250e6;

    /// The levels a capture needs in which each sample has `bits` bits: those the design was built
    /// with up to [`Self::PLAIN_BYTES_A_SECOND`], and always changes above.
    pub fn for_rate(samples_a_second: f64, bits: u32) -> Self {
        let fits = samples_a_second * f64::from(bits) / 8.0 <= Self::PLAIN_BYTES_A_SECOND;
        Self { plain_from: (!fits).then_some(Self::ALWAYS_CHANGES), ..Self::default() }
    }

    /// Bits 27:14 of the start's word 1. A field that is 0 leaves the design's own level.
    pub fn bits(self) -> Result<u32, &'static str> {
        let plain = self.plain_from.unwrap_or(0);
        if self.plain_from.is_some_and(|from| from == 0 || from % 128 != 0 || from > 1_920) {
            return Err("The level for plain blocks is a multiple of 128 from 128 to 1,920.");
        }
        // the memory has 512 MiB; the design counts words of 16 bytes
        let log = |mib: Option<u32>| match mib {
            None => Ok(0),
            Some(mib) if mib.is_power_of_two() && mib <= 256 => Ok(16 + mib.trailing_zeros()),
            Some(_) => Err("The memory's levels are powers of two from 1 to 256 MiB."),
        };
        let (pressed, eased) = (log(self.pressed_mib)?, log(self.eased_mib)?);
        if self.eased_mib.unwrap_or(Self::EASED_MIB) > self.pressed_mib.unwrap_or(Self::PRESSED_MIB) {
            return Err("The lower level of the memory is above the upper one.");
        }
        Ok((plain / 128) << 14 | pressed << 18 | eased << 23)
    }
}

/// A start for the fast design (`gateware/fast`, `fast_top`): the threshold and the lane map,
/// no trigger (words 2 to 5 are 0, which fires at once) and no test outputs. Word 0 carries no
/// divider (the build fixes its rate) and the channels of the map's lanes, which the design
/// does not read but a host that checks the blocks does.
pub fn start_fast(duty: u16, sign: bool, map: &LaneMap) -> [u32; 9] {
    start_mapped(rate_word(0, map.width()), fast_top_word(duty, sign), None, map)
}

/// What the inputs design (gateware/inputs) does after a start: its word for the top.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InputsSetting {
    /// The threshold's PWM, of 2,048 (11 bits).
    pub duty: u16,
    /// The threshold's sign line.
    pub sign: bool,
    /// Square waves of 1 MHz, 500 kHz, 250 kHz and 125 kHz on the PWM outputs 0 to 3: a
    /// hardware output, off unless the person at the bench asked for it.
    pub test_outputs: bool,
    /// Step the threshold through 64 settings instead and put the setting into each sample.
    pub sweep: bool,
}

impl InputsSetting {
    /// A threshold of about 1.6 V, as FNIRSI's firmware has when none is chosen, and the outputs
    /// off. The setting that [`BOARD_THRESHOLD`](crate::design::BOARD_THRESHOLD) gives for it.
    pub const AT_1V6: Self = Self { duty: 226, sign: false, test_outputs: false, sweep: false };
    /// What Logica set on every model up to 0.3, and still does where no voltage was measured. On
    /// a DLA-32 Plus it is about 0.91 V.
    pub const UNMEASURED: Self = Self { duty: 384, ..Self::AT_1V6 };

    /// The word: duty in bits 10 to 0, the sign in 11, the outputs in 12, sweep in 13.
    pub fn word(&self) -> u32 {
        u32::from(self.duty & 0x7FF)
            | u32::from(self.sign) << 11
            | u32::from(self.test_outputs) << 12
            | u32::from(self.sweep) << 13
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rate_is_whole_clocks_per_sample() {
        assert_eq!(divide(50_000_000), Some(2));
        assert_eq!(divide(25_000_000), Some(4));
        assert_eq!(divide(1_000_000), Some(100));
        assert_eq!(divide(1_000), Some(100_000));
        assert_eq!(divide(10), Some(10_000_000));
        assert_eq!(divide(100_000_000), Some(1), "a sample in every clock");
        assert_eq!(divide(200_000_000), None, "faster than the clock");
        assert_eq!(divide(3_000_000), None, "not a whole number of clocks");
        assert_eq!(divide(5), None, "more clocks than 24 bits hold");
        assert_eq!(divide(0), None);
    }

    #[test]
    fn a_pattern_start_carries_the_period_in_word_9_and_switches_nothing_on() {
        let word = fast_rate_word(1, 4).unwrap();
        let start = start_pattern(word, 16);
        assert_eq!(start[0], word);
        assert_eq!(start[9], 16);
        // word 1 is the top word: no threshold change, and above all no test outputs (bit 12)
        assert!(start[1..9].iter().all(|&word| word == 0), "{start:?}");
        assert_eq!(start_pattern(word, u32::MAX)[9], MOST_PERIOD, "cut to 24 bits");
        assert_eq!(start_pattern(word, 0)[9], 0, "the stream pattern");
    }

    #[test]
    fn the_preset_is_the_boards_setting_for_1_6_volts() {
        let preset = InputsSetting::AT_1V6;
        let nearest = crate::design::BOARD_THRESHOLD.setting(1_600_000).unwrap();
        assert_eq!((preset.duty, preset.sign), (nearest.duty, nearest.sign));
        assert!((nearest.uv - 1_600_000).abs() < 5_000, "{nearest:?}");
        // what was measured: the mean of rising and falling, in microvolts
        for (duty, uv) in [(0, 2_586_000), (128, 2_029_500), (226, 1_600_750), (384, 905_500), (512, 346_000)]
        {
            let line = crate::design::BOARD_THRESHOLD.signs[0];
            let says = line.at_zero_uv + duty * line.per_step_uv;
            assert!((says - uv).abs() < 3_000, "duty {duty}: {says} for {uv}");
        }
    }

    #[test]
    fn the_inputs_word_has_its_bits_where_the_design_reads_them() {
        assert_eq!(InputsSetting::AT_1V6.word(), u32::from(InputsSetting::AT_1V6.duty), "sign 0, all off");
        let all = InputsSetting { duty: 0xFFFF, sign: true, test_outputs: true, sweep: true };
        assert_eq!(all.word(), 0x3FFF, "the duty is 11 bits");
        assert_eq!(InputsSetting { duty: 1500, sign: true, test_outputs: true, sweep: false }.word(), 0x1DDC);
        assert_eq!(start(5, 0xABC), [5, 0xABC]);
    }

    #[test]
    fn the_channels_go_above_the_divider() {
        use crate::packed::Width;
        assert_eq!(rate_word(4, Width::W32), 4);
        assert_eq!(rate_word(1, Width::W4), 0x0300_0001);
        assert_eq!(rate_word(4, Width::W16), 0x0100_0004);
        assert_eq!(rate_word(MOST_DIVIDE, Width::W8), 0x02FF_FFFF);
        assert_eq!(
            rate_word(1 << 24, Width::W8),
            0x0200_0000,
            "a divider too large does not reach the channels"
        );
    }

    #[test]
    fn a_trigger_goes_as_words_2_to_5() {
        let rising = Trigger::rising(3, 100);
        assert_eq!(rising, Trigger { mask: 8, value: 8, edge: 8, before: 100 });
        assert!(rising.waits());
        assert_eq!(
            Trigger::falling(35, 0),
            Trigger { mask: 8, value: 0, edge: 8, before: 0 },
            "line 35 is 3"
        );
        assert_eq!(start_triggered(4, 0x180, rising), [4, 0x180, 8, 8, 8, 100]);
        let all = Trigger { mask: 0xF, value: 0x5, edge: 0, before: 60_000 };
        assert_eq!(start_triggered(2, 0, all)[5], u32::from(MOST_BEFORE), "the window holds no more");
        assert!(!Trigger { mask: 0, value: 7, edge: 0, before: 9 }.waits());
    }

    #[test]
    fn a_design_that_counts_in_nanoseconds_divides_a_gigahertz() {
        assert_eq!(divide_at(1_000_000_000, 1_000_000_000), Some(1));
        assert_eq!(divide_at(1_000_000_000, 125_000_000), Some(8));
        assert_eq!(divide_at(1_000_000_000, 200_000_000), Some(5));
        assert_eq!(divide_at(1_000_000_000, 100_000_000), Some(10));
        assert_eq!(divide_at(1_000_000_000, 1_000), Some(1_000_000));
        assert_eq!(divide_at(1_000_000_000, 3_000_000), None, "not whole");
        assert_eq!(divide_at(1_000_000_000, 10), None, "more than 24 bits");
        assert_eq!(divide_at(1_000_000_000, 0), None);
        assert_eq!(divide_at(0, 5), None);
        assert_eq!(divide_at(CLOCK_HZ, 50_000_000), divide(50_000_000));
    }

    #[test]
    fn a_lane_map_packs_six_lanes_to_a_word_and_reads_back() {
        let inputs: Vec<u8> = (0..16).map(|lane| 31 - lane).collect();
        let map = LaneMap::new(&inputs).unwrap();
        let words = map.words();
        assert_eq!(words[0] & 0x1F, 31, "lane 0 is the lowest five bits");
        assert_eq!((words[0] >> 25) & 0x1F, 26, "lane 5 is the last in word 0");
        assert_eq!(words[1] & 0x1F, 25, "lane 6 starts word 1");
        assert_eq!(words[2] & 0x1F, 19, "lane 12 starts word 2");
        assert_eq!(words[0] >> 30, 0);
        assert_eq!(words[2] >> 20, 0, "lanes past the 16th are 0");
        assert_eq!(LaneMap::from_words(words, 16), Ok(map.clone()));
        assert_eq!(map.lane_of(31), Some(0));
        assert_eq!(map.lane_of(16), Some(15));
        assert_eq!(map.lane_of(3), None);
        assert!(!map.is_first());

        for lanes in [4, 8, 16] {
            let first: Vec<u8> = (0..lanes).collect();
            let map = LaneMap::new(&first).unwrap();
            assert!(map.is_first());
            assert_eq!(LaneMap::from_words(map.words(), usize::from(lanes)), Ok(map));
        }
        // any 4 inputs, in any order
        let four = LaneMap::new(&[20, 3, 31, 0]).unwrap();
        assert_eq!(four.words(), [20 | 3 << 5 | 31 << 10, 0, 0]);
    }

    #[test]
    fn what_is_not_a_lane_map_is_refused_and_says_why() {
        assert_eq!(LaneMap::new(&[0, 1, 2]), Err(LaneMapError::Lanes(3)));
        assert_eq!(LaneMap::new(&[]), Err(LaneMapError::Lanes(0)));
        assert_eq!(LaneMap::new(&[0; 32]), Err(LaneMapError::Lanes(32)));
        assert_eq!(LaneMap::new(&[0, 1, 2, 32]), Err(LaneMapError::NoSuchInput(32)));
        assert_eq!(LaneMap::new(&[0, 1, 2, 1]), Err(LaneMapError::Twice(1)));
        assert_eq!(LaneMap::from_words([0, 0, 0], 4), Err(LaneMapError::Twice(0)));
        assert_eq!(LaneMap::from_words([1 << 30, 0, 0], 4), Err(LaneMapError::Twice(0)));
        let good = LaneMap::new(&[4, 5, 6, 7]).unwrap().words();
        assert_eq!(LaneMap::from_words([good[0] | 1 << 31, 0, 0], 4), Err(LaneMapError::Stray));
        assert_eq!(LaneMap::from_words([good[0], 1, 0], 4), Err(LaneMapError::Stray));
        assert_eq!(LaneMap::from_words(good, 5), Err(LaneMapError::Lanes(5)));
        for error in [
            LaneMapError::Lanes(3),
            LaneMapError::NoSuchInput(40),
            LaneMapError::Twice(2),
            LaneMapError::Stray,
        ] {
            assert!(error.to_string().ends_with('.'));
        }
    }

    #[test]
    fn a_mapped_start_is_the_triggered_start_and_three_words() {
        let map = LaneMap::new(&[9, 8, 7, 6]).unwrap();
        let [m0, m1, m2] = map.words();
        let rising = Trigger::rising(2, 100);
        assert_eq!(start_mapped(4, 0x180, Some(rising), &map), [4, 0x180, 4, 4, 4, 100, m0, m1, m2]);
        let none = start_mapped(4, 0x180, None, &map);
        assert_eq!(&none[2..6], &[0, 0, 0, 0], "a trigger that waits for nothing fires at once");
        assert!(!Trigger { mask: none[2], value: none[3], edge: none[4], before: 0 }.waits());
        assert_eq!(&start_triggered(4, 0x180, rising)[..], &start_mapped(4, 0x180, Some(rising), &map)[..6]);
    }

    #[test]
    fn a_fast_start_has_the_threshold_the_lane_map_and_the_outputs_off() {
        // the build 105 test's map: both banks, in no order
        let map = LaneMap::new(&[5, 31, 0, 17, 9, 2, 24, 12]).unwrap();
        let start = start_fast(384, false, &map);
        assert_eq!(start[0], 0x0200_0000, "no divider, 8 channels");
        assert_eq!(start[1], 384);
        assert_eq!(&start[2..6], &[0, 0, 0, 0], "no trigger");
        assert_eq!(
            &start[6..],
            &[0x0498_83E5, 0x198, 0],
            "words 6 to 8, as the design's testbench packs them"
        );
        assert_eq!(&start[6..], &map.words());
    }

    #[test]
    fn a_fast_start_never_switches_the_test_outputs_on() {
        // whatever the duty, sign and map: bit 12 (the outputs) and 13 (sweep) of word 1 stay 0,
        // and nothing above bit 11 is set
        for duty in [0, 1, 384, 1500, 2047, 2048, 0x1000, 0x2000, u16::MAX] {
            for sign in [false, true] {
                let word = fast_top_word(duty, sign);
                assert_eq!(word >> 12, 0, "duty {duty:#x}, sign {sign}");
                assert_eq!(word & 0x7FF, u32::from(duty & 0x7FF));
                assert_eq!(word >> 11 & 1, u32::from(sign));
                let map = LaneMap::new(&[3, 2, 1, 0]).unwrap();
                assert_eq!(start_fast(duty, sign, &map)[1] >> 12, 0);
            }
        }
        assert_eq!(fast_top_word(InputsSetting::AT_1V6.duty, false), InputsSetting::AT_1V6.word());
        assert_eq!(fast_top_word(2047, true), 0xFFF);
    }

    #[test]
    fn levels_for_the_link_stay_clear_of_the_threshold_and_the_test_outputs() {
        let levels = |plain_from, pressed_mib, eased_mib| LinkLevels { plain_from, pressed_mib, eased_mib };
        assert_eq!(LinkLevels::default().bits(), Ok(0), "as built");
        // the release's top rates go by the built levels, the doubled ones always send changes
        for (rate, bits) in [(500e6, 4), (250e6, 8), (125e6, 16), (62.5e6, 32), (1e6, 32)] {
            assert_eq!(LinkLevels::for_rate(rate, bits), LinkLevels::default(), "{rate} {bits}");
        }
        for (rate, bits) in [(1e9, 4), (500e6, 8), (333.3e6, 8), (250e6, 16), (125e6, 32)] {
            assert_eq!(LinkLevels::for_rate(rate, bits).bits(), Ok(15 << 14), "{rate} {bits}");
        }
        // the levels the design is built with, as the start says them: 2^21 and 2^18 words of 16 bytes
        assert_eq!(levels(Some(1_024), Some(32), Some(4)).bits(), Ok(8 << 14 | 21 << 18 | 18 << 23));
        for plain in (128..=1_920).step_by(128) {
            for (pressed, eased) in (0..=8).flat_map(|p| (0..=p).map(move |e| (1 << p, 1 << e))) {
                let bits = levels(Some(plain), Some(pressed), Some(eased)).bits().unwrap();
                assert_eq!(bits & !(0x3FFF << 14), 0, "{plain} {pressed} {eased}");
                assert_eq!(16 << (bits >> 18 & 31), u64::from(pressed) << 20);
                assert_eq!(16 << (bits >> 23 & 31), u64::from(eased) << 20);
            }
        }
        for wrong in [
            levels(Some(0), None, None),
            levels(Some(1_000), None, None),
            levels(Some(2_048), None, None),
            levels(None, Some(0), None),
            levels(None, Some(3), None),
            levels(None, Some(512), None),
            levels(None, Some(8), Some(16)),
            // against the level the design was built with
            levels(None, Some(2), None),
            levels(None, None, Some(64)),
        ] {
            assert!(wrong.bits().is_err(), "{wrong:?}");
        }
    }

    #[test]
    fn a_fast_start_names_the_width_of_its_lanes() {
        use crate::packed::Width;
        for (lanes, width, channels) in [(4usize, Width::W4, 3u32), (8, Width::W8, 2), (16, Width::W16, 1)] {
            let inputs: Vec<u8> = (0..=31u8).rev().take(lanes).collect();
            let map = LaneMap::new(&inputs).unwrap();
            assert_eq!(map.width(), width);
            let start = start_fast(0, true, &map);
            assert_eq!(start[0] >> 24, channels);
            assert_eq!(start[0] & MOST_DIVIDE, 0);
            assert_eq!(start[1], 0x800, "the sign alone");
            assert_eq!(LaneMap::from_words([start[6], start[7], start[8]], lanes), Ok(map));
        }
    }

    #[test]
    fn a_fast_mode_says_its_width_and_how_many_times_a_sample_holds() {
        use crate::packed::Width;
        // what the design's testbench (gateware/fast/sim/fast_tb.v) sends for each mode
        assert_eq!(fast_rate_word(0, 8), Some(0x0200_0000));
        assert_eq!(fast_rate_word(0, 16), Some(0x0100_0000));
        assert_eq!(fast_rate_word(0, 32), Some(0));
        assert_eq!(fast_rate_word(8, 32), Some(8), "32 channels at 125 MS/s");
        for (channels, width) in [
            (1, Width::W4),
            (2, Width::W4),
            (4, Width::W4),
            (8, Width::W8),
            (16, Width::W16),
            (32, Width::W32),
        ] {
            assert_eq!(width_of(fast_rate_word(4, channels).unwrap()), width, "{channels} channels");
        }
        assert_eq!(fast_rate_word(0, 4), Some(0x0300_0000));
        assert_eq!(fast_rate_word(1, 4), Some(0x0300_0001), "4 channels at 1 GS/s");
        assert_eq!(fast_rate_word(0, 2), Some(0x0700_0000), "two times of 2 channels");
        assert_eq!(fast_rate_word(0, 1), Some(0x0B00_0000), "four times of 1 channel");
        for channels in [0, 3, 5, 12, 33] {
            assert_eq!(fast_rate_word(0, channels), None, "{channels} channels");
        }
        for channels in [1, 2, 4, 8, 16, 32] {
            let (width, times) = fast_fold(channels).unwrap();
            assert_eq!(width.bits(), channels * times, "{channels} channels fill their lanes");
            let word = fast_rate_word(5, channels).unwrap();
            assert_eq!(times_of(word), times);
            assert_eq!(word & MOST_DIVIDE, 5);
            assert_eq!(word >> 24 & 3, rate_word(0, width) >> 24, "the width code as before");
        }
        assert_eq!(fast_fold(2), Some((Width::W4, 2)));
        assert_eq!(times_of(rate_word(7, Width::W8)), 1, "a word from before the modes");
    }

    #[test]
    fn a_folded_sample_unfolds_earliest_first() {
        // 2 channels: lanes 0 and 1 the first time, lanes 2 and 3 the second
        assert_eq!(unfold(0b10_01, 2).collect::<Vec<_>>(), vec![0b01, 0b10]);
        // 1 channel: a lane a time
        assert_eq!(unfold(0b0110, 4).collect::<Vec<_>>(), vec![0, 1, 1, 0]);
        // not folded: the sample as it is
        assert_eq!(unfold(0b1011, 1).collect::<Vec<_>>(), vec![0b1011]);
        assert_eq!(unfold(0xDEAD_BEEF, 1).collect::<Vec<_>>(), vec![0xDEAD_BEEF], "of any width");
        assert_eq!(unfold(0xDEAD_BEEF, 3).collect::<Vec<_>>(), vec![0xDEAD_BEEF]);
        // bits above the 4 lanes are not read
        assert_eq!(unfold(0xF0, 4).collect::<Vec<_>>(), vec![0, 0, 0, 0]);
    }

    #[test]
    fn a_folded_map_fills_its_four_lanes_with_inputs_not_chosen() {
        assert_eq!(LaneMap::folded(&[5, 31]).unwrap().inputs(), &[5, 31, 0, 1]);
        assert_eq!(LaneMap::folded(&[0]).unwrap().inputs(), &[0, 1, 2, 3]);
        assert_eq!(LaneMap::folded(&[2]).unwrap().inputs(), &[2, 0, 1, 3]);
        assert_eq!(LaneMap::folded(&[1, 0]).unwrap().inputs(), &[1, 0, 2, 3]);
        assert_eq!(LaneMap::folded(&[7, 7]), Err(LaneMapError::Twice(7)));
        assert_eq!(LaneMap::folded(&[40]), Err(LaneMapError::NoSuchInput(40)));
        assert_eq!(LaneMap::folded(&[]), Err(LaneMapError::Lanes(0)));
        assert_eq!(LaneMap::folded(&[1, 2, 3]), Err(LaneMapError::Lanes(3)));
        let eight = [5, 31, 0, 17, 9, 2, 24, 12];
        assert_eq!(LaneMap::folded(&eight), LaneMap::new(&eight));
    }

    #[test]
    fn a_data_frame_never_reads_as_a_command() {
        use crate::settings::{LIGHT, OUTPUTS_FRAME, TRIGGER_TABLE};
        let commands = [START, STOP, DESCRIBE, TRIGGER_TABLE, OUTPUTS_FRAME, LIGHT];
        // the first counts, those about where the count goes round, and the last of 32 bits
        let counts = (0..64).chain(COUNT_BITS - 32..=COUNT_BITS + 64).chain(u32::MAX - 8..=u32::MAX);
        for count in counts {
            let bits = data_frame_bits(count);
            assert!(!commands.contains(&bits), "{count}: {bits:#x}");
            assert_eq!(bits >> 25, 1, "{count}: the mark is set and nothing above the 26 bits");
        }
        assert!(commands.iter().all(|&command| command & FROM_DESIGN == 0));
        assert_eq!(data_frame_bits(COUNT_BITS), 0x03FF_FFFF);
        assert_eq!(data_frame_bits(COUNT_BITS + 1), FROM_DESIGN, "round to 0, still marked");
    }
}
