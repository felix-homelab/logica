//! Capturing with our own firmware (`firmware/application/`) and a capture design in the FPGA
//! (`gateware/inputs`): the design samples the inputs, packs them into blocks of the packed
//! stream (`docs/packed-stream.md`) and sends them to the MCU, whose relay passes them on over
//! USB 3. Here the blocks are decoded and handed to the engine as each channel's edges.
//!
//! The design has to be in the FPGA already, and the analyser on USB 3: today the bench tool
//! loads it (`dla_fw load`, `dla_fw usb3 stay`). A start that the FPGA does not take says so.
//! Stream only: the samples come as they are taken, from the trigger's window on when a
//! trigger is set. What the link cannot carry is dropped in the analyser and reported with its
//! place; the levels are held across it.

use std::hash::{BuildHasher, RandomState};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use logica_core::Sample;
use logica_core::capture::{ChannelInfo, Note, NoteLevel};
use logica_core::store::Level;
use logica_device::{
    Block, BlockSink, Capabilities, CaptureConfig, CaptureMode, Device, DeviceError, DeviceInfo, Output,
    OutputQueue, RateLimit, RunOutcome, StopSignal, Trigger, TriggerKind,
};

pub mod flow;
pub mod stages;

use flow::Bench;

use super::boot::Link;
use super::design::{Plan, Report, capabilities_from, plan};
use super::fpga_wire::{self, InputsSetting, LinkLevels};
use super::ours::{DESIGN_ANSWERS_WITHIN_MS, DESIGN_ASKS, Firmware, FirmwareError, HELD_UP};
use super::ours_wire::{CAN_RELAY, CAN_SEND_TO_FPGA, HOST_SILENT_MS, HSPI_AUX_PLAIN, HSPI_CFG_TOGGLE};
use super::outputs::{self, KEEP_EVERY, Keeper, Live, Outputs, lock, of_design};
use super::sent;
use super::threshold::{self, Threshold, volts_of};
use logica_fnirsi_dla_protocol::design::status::{Status, TriggerState};
use logica_fnirsi_dla_protocol::design::{ThresholdCaps, ThresholdSetting};
use logica_fnirsi_dla_protocol::packed::{
    Gap, Item, PackedError, Reader, Run, Sequencer, Start, StartRule, Taken, Width, runs_of_words,
};
use logica_fnirsi_dla_protocol::settings::{self, StartSettings, TriggerTable};

/// The rates offered: 100 MHz divided by a whole number.
const RATES_HZ: [f64; 18] =
    [100e6, 50e6, 25e6, 20e6, 10e6, 5e6, 4e6, 2e6, 1e6, 500e3, 200e3, 100e3, 50e3, 20e3, 10e3, 5e3, 2e3, 1e3];
/// The longest capture on this path: the capture store's ceiling (2^53 samples, one fewer here so
/// that the count is a safe integer in the window). Nothing on the wire or in the design counts
/// samples: the start command carries no count and the index in a block is 64 bits, so the stock
/// protocol's five-byte count (2^40 - 1) does not apply. It is what "until stopped" asks for.
pub const MAX_SAMPLES: u64 = logica_core::store::MAX_SAMPLES - 1;
/// Packets in a burst of the relay.
const PACKETS: u8 = 4;
/// Bursts one relay is asked for on firmware whose relay has a count (the firmware installed
/// before the relay until stopped, `Firmware::relays_until_stopped`): the most whole bursts
/// whose packets it counts in 32 bits. That relay is one command and ends after them (2^32 - 4
/// packets of 1 KiB: about 4.9 h of blocks at the link's rate, longer when the signals are quiet
/// and the blocks hold runs). Firmware that relays until stopped is asked for no count, and only
/// the capture's end or the person's stop ends its relay.
const RELAY_BURSTS: u32 = u32::MAX / PACKETS as u32;
/// Edges gathered before they go to the engine, so that a busy signal is not a message a block.
const EDGES_AT_ONCE: usize = 16_384;
/// Samples gathered before they go to the engine as bits (a word for 64 samples of a channel).
const WORDS_AT_ONCE: usize = 16_384;
/// Words of two samples of 16 lines that are taken apart at once.
const PAIRS_AT_ONCE: usize = 256;
/// The bytes written at once of a run of samples, over its end: so many that how many stores a
/// busy signal's next run takes can be guessed, which costs less than the bytes do.
const AT_A_STORE: usize = 32;
/// A block with an edge in fewer than this many levels (a sample of one line) goes to the engine
/// as bits of each channel that changes in it, not as edges: writing a level down, moving its bit
/// and storing it cost about this much less than an edge does. A quiet signal costs nothing per
/// sample as edges.
const LEVELS_PER_EDGE_AS_BITS: u64 = 32;
/// So many times fewer edges are enough while samples of 16 or 32 channels are gathered already.
const STAYS_AS_BITS: u64 = 16;
/// How long a read waits before the stop signal is looked at again.
const LOOK: Duration = Duration::from_millis(250);
/// Once the samples come, a design sends a block at least every 1.3 ms: this long without one
/// and the capture has failed. Before a trigger fires nothing comes, for as long as it takes.
const SILENCE: Duration = Duration::from_secs(3);
/// The same for the look for held inputs, during which the person waits with the engine.
const LOOK_SILENCE: Duration = Duration::from_secs(1);

/// Whether the firmware described can capture with a design: on USB 3, relaying, and sending
/// the design its start.
pub fn can_capture(link: u8, capabilities: u8, more_capabilities: u8) -> bool {
    link == 3 && capabilities & CAN_RELAY != 0 && more_capabilities & CAN_SEND_TO_FPGA != 0
}

/// What a capture design offers for an analyser of `channels` inputs.
pub fn capabilities(channels: u32) -> Capabilities {
    Capabilities {
        channels: (0..channels).collect(),
        channel_names: Vec::new(),
        rates_hz: RATES_HZ.to_vec(),
        limits: vec![RateLimit {
            max_channels: channels,
            max_rate_hz: 100e6,
            modes: Vec::new(),
            max_samples: None,
        }],
        max_samples: Some(MAX_SAMPLES),
        modes: vec![CaptureMode::Stream],
        threshold: None,
        outputs: 0,
        trigger_levels: 1,
    }
}

/// The packed width that holds the enabled channels: the first 8, 16 or all 32 inputs.
pub fn width_for(channels: &[u32]) -> Width {
    match channels.iter().max() {
        Some(&highest) if highest < 8 => Width::W8,
        Some(&highest) if highest < 16 => Width::W16,
        _ => Width::W32,
    }
}

/// The design's trigger for the engine's: one level, each condition a line's level or edge.
/// The design fires on the first sample that has the levels asked for and, with edges, differs
/// on one of the edge lines from the sample before; so a level may have one edge at most (or
/// changes on several lines, any of which will do). `samples` and the position say how many
/// samples are kept before it.
pub fn design_trigger(trigger: &Trigger, samples: Sample) -> Result<fpga_wire::Trigger, DeviceError> {
    design_trigger_on(trigger, samples, |channel| (channel < 32).then_some(channel))
}

/// The same for a design that reads lanes: `lane_of` gives the lane that carries an input, or
/// `None` for an input that is not captured, which a trigger cannot wait on.
pub fn design_trigger_on(
    trigger: &Trigger,
    samples: Sample,
    lane_of: impl Fn(u32) -> Option<u32>,
) -> Result<fpga_wire::Trigger, DeviceError> {
    let [level] = trigger.levels.as_slice() else {
        return Err(DeviceError::new(
            "Logica's capture design waits for one trigger level; remove the others.",
        ));
    };
    if level.count != 1 || level.continuous {
        return Err(DeviceError::new(
            "Logica's capture design fires on the first match; set the level's count to 1 and turn off continuous.",
        ));
    }
    let (mut mask, mut value, mut edge) = (0u32, 0u32, 0u32);
    let (mut edges, mut changes) = (0, 0);
    for condition in &level.conditions {
        let Some(lane) = lane_of(condition.channel) else {
            return Err(DeviceError::new(if condition.channel >= 32 {
                format!("There is no input {} to trigger on.", condition.channel)
            } else {
                format!(
                    "The trigger waits on input {}, which this capture does not read; enable that channel or trigger on one that is enabled.",
                    condition.channel
                )
            }));
        };
        let bit = 1u32 << lane;
        match condition.kind {
            TriggerKind::Low => mask |= bit,
            TriggerKind::High => {
                mask |= bit;
                value |= bit;
            }
            TriggerKind::Rising => {
                mask |= bit;
                value |= bit;
                edge |= bit;
                edges += 1;
            }
            TriggerKind::Falling => {
                mask |= bit;
                edge |= bit;
                edges += 1;
            }
            TriggerKind::Change => {
                edge |= bit;
                changes += 1;
            }
        }
    }
    if edges > 1 || (edges == 1 && changes > 0) {
        return Err(DeviceError::new(
            "Logica's capture design waits for one rising or falling edge in a level (or a change on any of several lines); keep one.",
        ));
    }
    if mask == 0 && edge == 0 {
        return Err(DeviceError::new("The trigger level has no condition; add one or remove the trigger."));
    }
    let percent = trigger.position_percent.unwrap_or(1.0).clamp(0.0, 100.0);
    // The percentage of a count of samples: within u16 once clamped to MOST_BEFORE.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, clippy::cast_precision_loss)]
    let before = ((samples as f64) * percent / 100.0).round().min(f64::from(fpga_wire::MOST_BEFORE)) as u16;
    Ok(fpga_wire::Trigger { mask, value, edge, before })
}

/// Turns the decoded samples into each channel's edges for the engine. Sample 0 is the
/// capture's first: the window's first sample when a trigger is set.
pub struct Feeder {
    /// The line of each enabled channel in the samples (its input, or its lane when the design
    /// was given a lane map), in the order of the slots.
    lines: Vec<u32>,
    /// The enabled inputs as bits, and each one's slot.
    enabled: u32,
    slot_of: [usize; 32],
    infos: Vec<ChannelInfo>,
    rate_hz: f64,
    wanted: Sample,
    /// The index of the capture's first sample, once it came.
    base: Option<u64>,
    last: u32,
    /// Each slot's edges since they last went.
    edges: Vec<Vec<Sample>>,
    gathered: usize,
    /// Every channel is known up to here.
    end: Sample,
    sent_end: Sample,
    pub dropped: u64,
    pub drops: u32,
    /// Where the first samples were dropped, in the capture's samples.
    pub first_drop: Option<Sample>,
    /// What the stream lost on the way to the computer: blocks that did not arrive and bytes
    /// that could not be read (not what the analyser dropped itself).
    pub lost: Losses,
    /// What is missing that the sink has not been told, as the first sample time in the stream and
    /// the count: it has to begin first.
    unsaid: Vec<(u64, u64)>,
    /// The capture's start is the decoder's to say (`start`), not the first run's: the runs wait
    /// until it does.
    awaits_start: bool,
    pending: Vec<Run>,
    /// The start, once the decoder said it.
    settled: Option<Start>,
    /// Blocks came before the start was known, the first with this number.
    held_since: Option<u32>,
    /// Busy blocks may go as bits: every enabled line is one of the low eight, so a sample is
    /// a byte (4 and 8 channels).
    in_bytes: bool,
    /// The samples gathered as bytes, not yet sent, with room for a store after them.
    samples: Vec<u8>,
    /// Busy blocks may go as bits, but a sample needs a whole word (16 and 32 channels).
    in_words: bool,
    /// The same as `samples`, a word each, for `in_words`.
    words: Vec<u32>,
    held: usize,
    /// The capture's sample the first gathered one is, and the sample before it.
    held_at: Sample,
    held_after: u32,
    scratch: Vec<u64>,
    /// Sample times before the capture's first that the stream holds and the capture does not
    /// keep: the design sends more from before a trigger than is kept.
    skip: u64,
    /// The sink has been told the capture's first levels.
    begun: bool,
    /// Sample times in each sample of the stream: 1, or 2 or 4 when the design folds 2 or 1
    /// channels into 4-lane samples (`fpga::fast_fold`). Every index and count the decoder gives
    /// is in samples of the stream; the capture's are in sample times.
    times: u64,
    /// The runs of a plain block that must go a run at a time.
    plain_runs: Vec<(u32, u32)>,
    /// A folded block's runs, unfolded.
    unfolded: Vec<(u32, u32)>,
    /// For each value of a folded sample: its sample times as bytes (the enabled lines of each,
    /// the earliest first) repeated to fill eight, the last of its times, and whether its times
    /// are all the same.
    fold_words: [u64; 16],
    fold_last: [u32; 16],
    fold_uniform: [bool; 16],
}

/// What did not come through of the stream, and why, for the note at the end.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Losses {
    /// Samples in the blocks that did not arrive.
    pub samples: u64,
    /// Places in the capture where blocks are missing.
    pub places: u32,
    /// Blocks that did not arrive.
    pub blocks: u64,
    /// Where the first loss was, in the capture's samples.
    pub first: Option<Sample>,
    /// The numbers of the first blocks that did not arrive, as first and last of each stretch.
    pub numbers: Vec<(u32, u32)>,
    /// Bytes of the stream that were not a block and were passed over.
    pub skipped_bytes: u64,
    /// Whole blocks that were refused, with the first reasons.
    pub refused: u32,
    pub reasons: Vec<String>,
}

/// How many stretches of missing block numbers and reasons for refusals a note names.
const NAMED: usize = 3;

impl Feeder {
    pub fn new(lines: Vec<u32>, infos: Vec<ChannelInfo>, rate_hz: f64, wanted: Sample) -> Self {
        let slots = lines.len();
        let in_bytes = !lines.is_empty() && lines.iter().all(|&line| line < 8);
        let mut slot_of = [0; 32];
        let mut enabled = 0;
        for (slot, &line) in lines.iter().enumerate() {
            if line < 32 {
                slot_of[line as usize] = slot;
                enabled |= 1 << line;
            }
        }
        Self {
            lines,
            enabled,
            slot_of,
            infos,
            rate_hz,
            wanted,
            base: None,
            last: 0,
            edges: vec![Vec::new(); slots],
            gathered: 0,
            end: 0,
            sent_end: 0,
            dropped: 0,
            drops: 0,
            first_drop: None,
            lost: Losses::default(),
            unsaid: Vec::new(),
            awaits_start: false,
            pending: Vec::new(),
            settled: None,
            held_since: None,
            in_bytes,
            samples: Vec::new(),
            in_words: !in_bytes,
            words: Vec::new(),
            held: 0,
            held_at: 0,
            held_after: 0,
            scratch: Vec::new(),
            skip: 0,
            begun: false,
            times: 1,
            plain_runs: Vec::new(),
            unfolded: Vec::new(),
            fold_words: [0; 16],
            fold_last: [0; 16],
            fold_uniform: [true; 16],
        }
    }

    /// The samples of the stream are folded: each holds `times` sample times (2 or 4, anything
    /// else is 1) of `4 / times` channels, the earliest in the lowest bits. `lines` then name
    /// the channels' lanes of one sample time, from 0. The decoder's indices, counts and gaps
    /// are turned into sample times here; what the engine gets is the unfolded stream.
    // the values are of 4 bits and the times 2 or 4
    #[allow(clippy::cast_possible_truncation)]
    #[must_use]
    pub fn folded(mut self, times: u32) -> Self {
        self.times = if matches!(times, 2 | 4) { u64::from(times) } else { 1 };
        if self.times > 1 {
            let times = times as usize;
            let (lines, mask) = (4 / times, (1usize << (4 / times)) - 1);
            for value in 0..16usize {
                let part = |time: usize| (value >> (time * lines)) & mask;
                let mut bytes = [0u8; 8];
                for (at, byte) in bytes.iter_mut().enumerate() {
                    *byte = (part(at % times) as u32 & self.enabled) as u8;
                }
                self.fold_words[value] = u64::from_ne_bytes(bytes);
                self.fold_last[value] = part(times - 1) as u32;
                self.fold_uniform[value] = (1..times).all(|time| part(time) == part(0));
            }
        }
        self
    }

    /// The capture begins `samples` sample times after the stream does.
    #[must_use]
    pub fn skipping(mut self, samples: u64) -> Self {
        self.skip = samples;
        self
    }

    /// The trigger's block begins with stream sample `first`, the trigger's. A design that fired
    /// before its window was full has fewer samples before that one, so a capture that keeps
    /// fewer than those 32 would begin behind it: it begins with it instead (#491). To be told
    /// before the block's samples are fed.
    pub fn trigger_block(&mut self, first: u64) {
        let at = first.saturating_mul(self.times);
        // nothing is handed on yet then: what came before is all before `skip`
        if !self.begun && at < self.skip {
            self.skip = at;
            self.base = self.base.map(|base| base.min(at));
        }
    }

    /// Every run goes as edges, as it did before busy blocks could go as bits: the reference
    /// that the tests compare the other way to.
    #[must_use]
    pub fn edges_only(mut self) -> Self {
        self.in_bytes = false;
        self.in_words = false;
        self
    }

    /// The capture's start comes from the decoder (`start`) and not from the first run: with
    /// block 0 lost the first run is not the first sample. Runs are held until it is known.
    #[must_use]
    pub fn awaiting_start(mut self) -> Self {
        self.awaits_start = true;
        self
    }

    /// Whether the capture began at a sample that is not known: the samples that came are
    /// placed by their indices from the first one, and the trigger has no place.
    pub fn start_unknown(&self) -> bool {
        self.settled == Some(Start::Unknown)
    }

    /// What the decoder says of the capture's start after block `taken`. Hands on the runs that
    /// waited for it.
    pub fn start(&mut self, taken: &Taken, sink: &mut dyn BlockSink) -> Result<(), DeviceError> {
        if !self.awaits_start || self.base.is_some() {
            return Ok(());
        }
        if taken.start == Start::Pending {
            self.held_since.get_or_insert(taken.sequence);
        }
        self.settled = Some(taken.start);
        let times = self.times;
        let base = match taken.start {
            Start::Known(start) => Some(start * times + self.skip),
            Start::Unknown => self.pending.first().map(|run| run.index),
            Start::Pending => None,
        };
        let Some(base) = base else { return Ok(()) };
        // blocks before the one that said it came first: what is missing before them is a loss
        // that no block's gap reports
        if let (Start::Known(start), Some(first), Some(held)) =
            (taken.start, self.pending.first(), self.held_since)
            && first.index > start * times
        {
            let (at, samples) = (start * times, first.index - start * times);
            self.lose(at, samples, held, held);
            self.unsaid.push((at, samples));
        }
        self.settle(base, sink)
    }

    /// Hands on the runs that waited, from `base` on.
    fn settle(&mut self, base: u64, sink: &mut dyn BlockSink) -> Result<(), DeviceError> {
        self.base = Some(base);
        let runs = std::mem::take(&mut self.pending);
        for run in runs {
            self.place(run, base, sink)?;
        }
        Ok(())
    }

    fn begin(&mut self, run: &Run, sink: &mut dyn BlockSink) -> Result<(), DeviceError> {
        let initial: Vec<Level> = self
            .lines
            .iter()
            .map(|&line| if run.value >> line & 1 != 0 { Level::High } else { Level::Low })
            .collect();
        sink.begin(&self.infos, &initial, self.rate_hz)?;
        self.begun = true;
        self.last = run.value;
        self.say_gaps(sink);
        Ok(())
    }

    /// Tells the sink what is missing before block `taken`. To be called before the block's samples
    /// are fed, as they may go on at once, and with them that every channel is known across the gap.
    pub fn gap_before(&mut self, taken: &Taken, sink: &mut dyn BlockSink) {
        if let Some(gap) = gap_of(taken) {
            self.unsaid.push((gap.at * self.times, gap.samples * self.times));
            if self.begun {
                self.say_gaps(sink);
            }
        }
    }

    /// The gaps not said yet, in order, as far as they are in the capture.
    fn say_gaps(&mut self, sink: &mut dyn BlockSink) {
        let mut gaps = std::mem::take(&mut self.unsaid);
        // what is missing at the start is found last
        gaps.sort_unstable();
        for (at, samples) in gaps {
            if let Some((place, samples)) = self.kept_of(at, samples).filter(|&(_, samples)| samples > 0) {
                sink.gap(place, samples);
            }
        }
    }

    /// Whether every sample asked for came.
    pub fn done(&self) -> bool {
        self.end >= self.wanted
    }

    /// The samples every channel is known for.
    pub fn samples(&self) -> Sample {
        self.end
    }

    /// The first sample index the capture has: its sample 0.
    pub fn base(&self) -> Option<u64> {
        self.base
    }

    /// The samples of a plain block that was taken, as they are in `words`. The samples of up to
    /// 8 lines go into the byte buffer many at a time, and wider ones into the buffer of words; no
    /// run is made of them. What the engine gets is what the block's runs would give.
    pub fn words(
        &mut self,
        width: Width,
        taken: &Taken,
        words: &[u32],
        sink: &mut dyn BlockSink,
    ) -> Result<(), DeviceError> {
        // a block of no samples says nothing of the gap before it: the end stays where it was
        if words.is_empty() {
            return Ok(());
        }
        let whole = words.len() as u64 * u64::from(32 / width.bits()) == taken.samples;
        // where it begins in the capture, if it is all in it (an index can be anything there is)
        let kept = |base: u64| {
            let at = taken.first.checked_mul(self.times)?.checked_sub(base)?;
            (at.checked_add(taken.samples * self.times)? <= self.wanted).then_some(at)
        };
        match self.base.filter(|_| self.begun && whole).and_then(kept) {
            Some(at) if self.in_bytes => self.plain_bytes(width, at, words, sink),
            Some(at) if self.in_words && width == Width::W32 => self.gather_words(at, words, sink),
            Some(mut at) if self.in_words && width == Width::W16 => {
                for part in words.chunks(PAIRS_AT_ONCE) {
                    let mut samples = [0; 2 * PAIRS_AT_ONCE];
                    for (pair, word) in samples.as_chunks_mut::<2>().0.iter_mut().zip(part) {
                        *pair = [word & 0xFFFF, word >> 16];
                    }
                    self.gather_words(at, &samples[..2 * part.len()], sink)?;
                    at += 2 * part.len() as u64;
                }
                Ok(())
            }
            Some(at) if matches!(width, Width::W16 | Width::W32) => self.plain_edges(width, at, words, sink),
            // the capture's start or its end is near, or not known: a run at a time
            _ => {
                let mut runs = std::mem::take(&mut self.plain_runs);
                runs.clear();
                // a block's count of samples is far below 2^32
                #[allow(clippy::cast_possible_truncation)]
                runs_of_words(width, words, taken.samples as usize, 0, &mut |run| {
                    runs.push((run.value, (run.count - 1) as u32));
                });
                let result = self.block(taken.first, &runs, sink);
                self.plain_runs = runs;
                result
            }
        }
    }

    /// Whole words of samples from the capture's sample `at` on, all of which it keeps, into the
    /// byte buffer.
    #[allow(clippy::cast_possible_truncation)] // the lines are of a byte
    fn plain_bytes(
        &mut self,
        width: Width,
        mut at: Sample,
        mut words: &[u32],
        sink: &mut dyn BlockSink,
    ) -> Result<(), DeviceError> {
        // what was gathered as edges goes first: a channel's bits must follow its edges
        if self.gathered > 0 {
            self.send(sink)?;
        }
        if self.samples.is_empty() {
            self.samples = vec![0; WORDS_AT_ONCE + AT_A_STORE];
        }
        // the samples must follow the ones held (a gap in the stream ends them)
        if self.held > 0 && at != self.held_at + self.held as u64 {
            self.send_samples(sink)?;
        }
        // the lines of a sample time, and its bytes in a word
        let lines = width.bits() / self.times as u32;
        let in_word = 32 / lines as usize;
        while !words.is_empty() {
            let room = (WORDS_AT_ONCE - self.held) / in_word;
            if room == 0 {
                self.send_samples(sink)?;
                continue;
            }
            let (now, rest) = words.split_at(room.min(words.len()));
            words = rest;
            if self.held == 0 {
                self.held_at = at;
                self.held_after = self.last & self.enabled;
            }
            let count = now.len() * in_word;
            bytes_of(now, lines, self.enabled as u8, &mut self.samples[self.held..self.held + count]);
            self.held += count;
            at += count as u64;
            self.last = now[now.len() - 1] >> (32 - lines);
            self.end = at;
        }
        Ok(())
    }

    /// Samples of up to 32 lines from the capture's sample `at` on, all of which it keeps, into the
    /// buffer of words.
    fn gather_words(
        &mut self,
        mut at: Sample,
        mut samples: &[u32],
        sink: &mut dyn BlockSink,
    ) -> Result<(), DeviceError> {
        self.before_words(at, sink)?;
        while !samples.is_empty() {
            self.room_for_words(at, sink)?;
            let (now, rest) = samples.split_at(samples.len().min(WORDS_AT_ONCE - self.held));
            self.words[self.held..self.held + now.len()].copy_from_slice(now);
            self.held += now.len();
            at += now.len() as u64;
            self.last = now[now.len() - 1];
            self.end = at;
            samples = rest;
        }
        Ok(())
    }

    /// The runs of a busy block (a value and its count less one) from the capture's sample `at` on
    /// into the buffer of words, as far as the capture goes.
    fn gather_runs(
        &mut self,
        mut at: Sample,
        runs: &[(u32, u32)],
        sink: &mut dyn BlockSink,
    ) -> Result<(), DeviceError> {
        self.before_words(at, sink)?;
        for &(value, less_one) in runs {
            let mut left = (u64::from(less_one) + 1).min(self.wanted.saturating_sub(at));
            while left > 0 {
                self.room_for_words(at, sink)?;
                // no more than the buffer holds
                let now = usize::try_from(left).unwrap_or(usize::MAX).min(WORDS_AT_ONCE - self.held);
                self.words[self.held..self.held + now].fill(value);
                self.held += now;
                at += now as u64;
                left -= now as u64;
                self.last = value;
            }
        }
        // (a block after a gap can begin behind the capture's end)
        self.end = at.min(self.wanted);
        Ok(())
    }

    /// Makes the buffer of words ready for samples from the capture's sample `at` on.
    fn before_words(&mut self, at: Sample, sink: &mut dyn BlockSink) -> Result<(), DeviceError> {
        // what was gathered as edges goes first: a channel's bits must follow its edges
        if self.gathered > 0 {
            self.send(sink)?;
        }
        if self.words.is_empty() {
            self.words = vec![0; WORDS_AT_ONCE];
        }
        // the samples must follow the ones held (a gap in the stream ends them)
        if self.held > 0 && at != self.held_at + self.held as u64 {
            self.send_samples(sink)?;
        }
        Ok(())
    }

    /// Room for a sample at least in the buffer of words, the next of which is the capture's `at`.
    fn room_for_words(&mut self, at: Sample, sink: &mut dyn BlockSink) -> Result<(), DeviceError> {
        if self.held == WORDS_AT_ONCE {
            self.send_samples(sink)?;
        }
        if self.held == 0 {
            self.held_at = at;
            self.held_after = self.last & self.enabled;
        }
        Ok(())
    }

    /// Whole words of samples of 16 or 32 lines from the capture's sample `at` on, all of which
    /// it keeps, as edges.
    fn plain_edges(
        &mut self,
        width: Width,
        mut at: Sample,
        words: &[u32],
        sink: &mut dyn BlockSink,
    ) -> Result<(), DeviceError> {
        for &word in words {
            let samples = if width == Width::W16 { &[word & 0xFFFF, word >> 16][..] } else { &[word] };
            for &sample in samples {
                self.edges_to(sample, at);
                at += 1;
            }
        }
        self.end = at;
        if self.gathered >= EDGES_AT_ONCE {
            self.send(sink)?;
        }
        Ok(())
    }

    /// One run of equal samples, as the decoder gives them.
    pub fn run(&mut self, run: Run, sink: &mut dyn BlockSink) -> Result<(), DeviceError> {
        let base = match self.base {
            Some(base) => base,
            None => {
                let base = match self.settled {
                    Some(Start::Known(start)) => start * self.times + self.skip,
                    Some(Start::Unknown) => run.index,
                    _ if self.awaits_start => {
                        self.pending.push(run);
                        return Ok(());
                    }
                    _ => run.index,
                };
                self.base = Some(base);
                base
            }
        };
        self.place(run, base, sink)
    }

    /// The runs of one block that was taken, as the decoder gave them (a value and its count
    /// less one), `first` the index of the first sample. A block with many edges (a busy signal)
    /// goes to the engine as the bits of each channel that changes in it, many samples a step;
    /// one with few as edges.
    // a sample is a byte here (`in_bytes`: every line is below 8), and a count in the buffer is small
    #[allow(clippy::cast_possible_truncation)]
    pub fn block(
        &mut self,
        first: u64,
        runs: &[(u32, u32)],
        sink: &mut dyn BlockSink,
    ) -> Result<(), DeviceError> {
        if self.times == 1 {
            return self.block_of_times(first, runs, false, sink);
        }
        let first = first * self.times;
        // a busy block goes into the byte buffer as it is; for the rest (and until the capture
        // has its start) the runs are unfolded
        if self.begun && self.base.is_some_and(|base| first >= base) && self.in_bytes {
            let (mut samples, mut unfolded_runs) = (0u64, 0u64);
            for &(value, less_one) in runs {
                let count = (u64::from(less_one) + 1) * self.times;
                samples += count;
                unfolded_runs += if self.fold_uniform[value as usize & 15] { 1 } else { count };
            }
            // a run ends with an edge at least
            if samples * u64::from(self.enabled.count_ones()) < LEVELS_PER_EDGE_AS_BITS * unfolded_runs {
                return self.block_of_times(first, runs, true, sink);
            }
        }
        let mut unfolded = std::mem::take(&mut self.unfolded);
        self.unfold(runs, &mut unfolded);
        let result = self.block_of_times(first, &unfolded, false, sink);
        self.unfolded = unfolded;
        result
    }

    /// `runs` of folded samples as runs of sample times, in `out`. A run of one value repeats
    /// its sample's times, so a value whose times differ makes a run for each of them, as many
    /// as the capture can still take (a run may be 2^32 samples long) and no more.
    // `times` is 2 or 4
    #[allow(clippy::cast_possible_truncation)]
    fn unfold(&self, runs: &[(u32, u32)], out: &mut Vec<(u32, u32)>) {
        out.clear();
        let times = self.times as u32;
        let (lines, mask) = (4 / times, (1u32 << (4 / times)) - 1);
        let mut room = self.wanted.saturating_add(self.skip).saturating_add(times.into());
        for &(value, less_one) in runs {
            if room == 0 {
                break;
            }
            let count = u64::from(less_one) + 1;
            let first = value & mask;
            if (1..times).all(|time| (value >> (time * lines)) & mask == first) {
                push_run(out, first, count * u64::from(times));
                room = room.saturating_sub(count * u64::from(times));
                continue;
            }
            // the sample's times differ: they repeat `count` times
            let repeats = count.min(room.div_ceil(u64::from(times)));
            if repeats == 1 {
                // the common case, a busy signal: a run for each time, joined when equal
                for time in 0..times {
                    let part = (value >> (time * lines)) & mask;
                    match out.last_mut() {
                        Some(last) if last.0 == part && last.1 < u32::MAX => last.1 += 1,
                        _ => out.push((part, 0)),
                    }
                }
            } else {
                for _ in 0..repeats {
                    for time in 0..times {
                        push_run(out, (value >> (time * lines)) & mask, 1);
                    }
                }
            }
            room = room.saturating_sub(repeats * u64::from(times));
        }
    }

    /// `block` for `runs` that are of sample times, or (`folded`) of folded samples that the
    /// capture has its start for and that are to go as bits. `first` is a sample time's index.
    // as `block`: a sample is a byte, and a count in the buffer is small
    #[allow(clippy::too_many_lines, clippy::cast_possible_truncation)]
    fn block_of_times(
        &mut self,
        first: u64,
        runs: &[(u32, u32)],
        folded: bool,
        sink: &mut dyn BlockSink,
    ) -> Result<(), DeviceError> {
        let mut index = first;
        let mut rest = runs;
        // until the capture has its start and has reached it, a run is placed or held the plain way
        while !self.begun || self.base.is_some_and(|base| index < base) {
            let Some((&(value, less_one), tail)) = rest.split_first() else { return Ok(()) };
            let count = u64::from(less_one) + 1;
            self.run(Run { index, value, count }, sink)?;
            index += count;
            rest = tail;
        }
        let Some(base) = self.base else { return Ok(()) };
        // once samples are gathered as words, a block that is only somewhat quieter joins them: going
        // back and forth from block to block would cost many small deliveries
        let levels_per_edge =
            LEVELS_PER_EDGE_AS_BITS * if self.in_words && self.held > 0 { STAYS_AS_BITS } else { 1 };
        let busy = || {
            let (mut samples, mut edges, mut last) = (0, 0, self.last);
            for &(value, less_one) in rest {
                samples += u64::from(less_one) + 1;
                edges += u64::from(((value ^ last) & self.enabled).count_ones());
                last = value;
            }
            samples * u64::from(self.enabled.count_ones()) < levels_per_edge * edges
        };
        if self.in_words && busy() {
            return self.gather_runs(index.saturating_sub(base), rest, sink);
        }
        if !folded && !(self.in_bytes && busy()) {
            // as `place` does it for each run
            self.send_samples(sink)?;
            let mut at = index.saturating_sub(base);
            for &(value, less_one) in rest {
                if at >= self.wanted {
                    // (a block after a gap can begin behind the capture's end)
                    self.end = self.wanted;
                    break;
                }
                self.edges_to(value, at);
                at += u64::from(less_one) + 1;
                self.end = at.min(self.wanted);
            }
            return if self.gathered >= EDGES_AT_ONCE { self.send(sink) } else { Ok(()) };
        }
        // what was gathered as edges goes first: a channel's bits must follow its edges
        if self.gathered > 0 {
            self.send(sink)?;
        }
        if self.samples.is_empty() {
            self.samples = vec![0; WORDS_AT_ONCE + AT_A_STORE];
        }
        let mut at = index.saturating_sub(base);
        // the samples must follow the ones held (a gap in the stream ends them)
        if self.held > 0 && at != self.held_at + self.held as u64 {
            self.send_samples(sink)?;
        }
        if self.held == 0 {
            self.held_at = at;
            self.held_after = self.last & self.enabled;
        }
        let (enabled, wanted) = (u64::from(self.enabled), self.wanted);
        let (mut put, mut last) = (self.held, self.last);
        let (fold_words, fold_last, times) = (self.fold_words, self.fold_last, self.times);
        for &(value, less_one) in rest {
            // a folded value stands for `times` bytes, its sample times, and is as many samples
            let (count, word, after) = if folded {
                let value = value as usize & 15;
                ((u64::from(less_one) + 1) * times, fold_words[value].to_ne_bytes(), fold_last[value])
            } else {
                let word = ((u64::from(value) & enabled) * 0x0101_0101_0101_0101).to_ne_bytes();
                (u64::from(less_one) + 1, word, value)
            };
            let end = put + count as usize;
            if end > WORDS_AT_ONCE || at + count > wanted {
                // the buffer fills, or the capture's length is reached: the careful way
                self.held = put;
                self.last = last;
                self.end = at;
                if at >= wanted {
                    self.end = wanted;
                    return Ok(());
                }
                if folded {
                    // one run of sample times at a time
                    let mut pieces = std::mem::take(&mut self.unfolded);
                    self.unfold(&[(value, less_one)], &mut pieces);
                    for &(part, part_less_one) in &pieces {
                        let part_count = u64::from(part_less_one) + 1;
                        if at >= wanted {
                            break;
                        }
                        self.gather(at, part, part_count.min(wanted - at), sink)?;
                        at += part_count;
                    }
                    self.unfolded = pieces;
                } else {
                    self.gather(at, value, count.min(wanted - at), sink)?;
                    at += count;
                }
                (put, last) = (self.held, after);
                if self.done() {
                    return Ok(());
                }
                if self.held == 0 {
                    self.held_at = at;
                    self.held_after = after & self.enabled;
                }
                continue;
            }
            // over the end, into the room after the samples
            let mut from = put;
            loop {
                self.samples[from..from + AT_A_STORE].copy_from_slice([word; AT_A_STORE / 8].as_flattened());
                from += AT_A_STORE;
                if from >= end {
                    break;
                }
            }
            (put, last, at) = (end, after, at + count);
        }
        self.held = put;
        self.last = last;
        self.end = at.min(wanted);
        Ok(())
    }

    /// `count` samples of `value` from the capture's sample `at`, kept as bytes until there are
    /// enough to send.
    #[allow(clippy::cast_possible_truncation)]
    fn gather(
        &mut self,
        at: Sample,
        value: u32,
        count: u64,
        sink: &mut dyn BlockSink,
    ) -> Result<(), DeviceError> {
        if self.samples.is_empty() {
            self.samples = vec![0; WORDS_AT_ONCE + AT_A_STORE];
        }
        // the samples must follow the ones held (a gap in the stream ends them). A buffer that is
        // full already (`block_of_times` may fill it to the brim) goes first too, so that the
        // sample before the next buffer's first is still the last one held.
        if self.held == WORDS_AT_ONCE || (self.held > 0 && at != self.held_at + self.held as u64) {
            self.send_samples(sink)?;
        }
        let byte = (value & self.enabled) as u8;
        let before = (self.last & self.enabled) as u8;
        let word = u64::from(byte) * 0x0101_0101_0101_0101;
        let (mut at, mut left) = (at, count);
        let mut previous = before;
        while left > 0 {
            if self.held == 0 {
                self.held_at = at;
                self.held_after = previous.into();
            }
            // `room` is below WORDS_AT_ONCE, a count of this block's samples is not
            let room = (WORDS_AT_ONCE - self.held) as u64;
            let take = left.min(room);
            // eight bytes a store, over the end by up to seven (the room after the samples)
            let mut put = self.held;
            let end = put + take as usize;
            while put < end {
                self.samples[put..put + 8].copy_from_slice(&word.to_ne_bytes());
                put += 8;
            }
            self.held = end;
            previous = byte;
            at += take;
            left -= take;
            if self.held == WORDS_AT_ONCE {
                self.last = value;
                self.end = at;
                self.send_samples(sink)?;
            }
        }
        self.last = value;
        self.end = (at).min(self.wanted);
        Ok(())
    }

    /// Hands the samples kept as bytes or words to the engine: the bits of each channel that changes in
    /// them (the others stand still), and then that every channel is known to their end.
    fn send_samples(&mut self, sink: &mut dyn BlockSink) -> Result<(), DeviceError> {
        let n = self.held;
        if n == 0 {
            return Ok(());
        }
        let changed = if self.in_words {
            changes_in(&self.words[..n]) | self.words[0] ^ self.held_after
        } else {
            u32::from(changes_in(&self.samples[..n])) | u32::from(self.samples[0]) ^ self.held_after
        };
        let mut changed = changed & self.enabled;
        let start = self.held_at;
        // up to where the samples begin, the levels are held
        if start > self.sent_end {
            sink.block(Block::Advance { end: start })?;
        }
        // the bits of the 32 lines, one line after the other
        let stride = n.div_ceil(64);
        if self.in_words && changed != 0 {
            planes_of(&self.words[..n], &mut self.scratch);
        }
        while changed != 0 {
            let line = changed.trailing_zeros();
            let slot = self.slot_of[line as usize];
            changed &= changed - 1;
            let words = if self.in_words {
                &self.scratch[line as usize * stride..][..stride]
            } else {
                bits_of(&self.samples[..n], line, &mut self.scratch);
                &self.scratch[..]
            };
            sink.block(Block::Bits { slot, start, words, count: n as u64 })?;
        }
        let end = start + n as u64;
        sink.block(Block::Advance { end })?;
        self.sent_end = end;
        self.held = 0;
        Ok(())
    }

    fn place(&mut self, mut run: Run, base: u64, sink: &mut dyn BlockSink) -> Result<(), DeviceError> {
        // what is before the capture is not kept; a run that reaches into it begins at its start
        let end = run.index.saturating_add(run.count);
        if end <= base && self.skip > 0 {
            return Ok(());
        }
        if run.index < base {
            (run.index, run.count) = (base, end.saturating_sub(base));
        }
        if !self.begun {
            self.begin(&run, sink)?;
        }
        // edges follow the samples kept before them
        self.send_samples(sink)?;
        let at = run.index.saturating_sub(base);
        if at >= self.wanted {
            self.end = self.wanted;
            return Ok(());
        }
        self.edges_to(run.value, at);
        self.end = (at + run.count).min(self.wanted);
        if self.gathered >= EDGES_AT_ONCE {
            self.send(sink)?;
        }
        Ok(())
    }

    /// The edges of the lines that change to `value` at the capture's sample `at`.
    #[inline]
    fn edges_to(&mut self, value: u32, at: Sample) {
        let mut changed = (value ^ self.last) & self.enabled;
        self.last = value;
        while changed != 0 {
            let line = changed.trailing_zeros() as usize;
            changed &= changed - 1;
            self.edges[self.slot_of[line]].push(at);
            self.gathered += 1;
        }
    }

    /// `samples` the analyser dropped from `at` on (an index of the stream): the levels are
    /// held across them.
    pub fn dropped(&mut self, at: u64, samples: u64) {
        let Some((place, samples)) = self.kept_of(at * self.times, samples * self.times) else {
            return;
        };
        self.dropped += samples;
        self.drops += 1;
        self.first_drop.get_or_insert(place);
    }

    /// Blocks that did not arrive: `gap` is what the decoder says is missing before block
    /// `sequence`. The levels are held across them.
    pub fn lost(&mut self, gap: &Gap, sequence: u32) {
        self.lose(gap.at * self.times, gap.samples * self.times, gap.blocks, sequence);
    }

    /// Of `samples` missing from sample time `at` on, what the capture keeps: its place in the
    /// capture and the count. `None` when all of it was before the capture or after its end.
    fn kept_of(&self, at: u64, samples: u64) -> Option<(u64, u64)> {
        let Some(base) = self.base else { return Some((0, samples)) };
        let before = base.saturating_sub(at);
        if self.skip > 0 && before >= samples {
            return None;
        }
        let place = at.saturating_sub(base);
        // what is missing after the capture's end is not of the capture
        let room = self.wanted.checked_sub(place).filter(|&room| room > 0)?;
        Some((place, (if self.skip > 0 { samples - before } else { samples }).min(room)))
    }

    /// The same with the place and the count in sample times.
    fn lose(&mut self, at: u64, samples: u64, blocks: u32, sequence: u32) {
        let Some((place, samples)) = self.kept_of(at, samples) else { return };
        let lost = &mut self.lost;
        lost.samples += samples;
        lost.places += 1;
        lost.blocks += u64::from(blocks);
        lost.first.get_or_insert(place);
        if lost.numbers.len() < NAMED {
            lost.numbers.push((sequence.wrapping_sub(blocks), sequence.wrapping_sub(1)));
        }
    }

    /// Where a trigger in the block that starts at stream sample `first` falls in the capture:
    /// its first sample time. `None` before the capture has its start.
    pub fn trigger_place(&self, first: u64) -> Option<Sample> {
        let base = self.base?;
        Some((first * self.times).saturating_sub(base))
    }

    /// `bytes` of the stream were not a block and were passed over.
    pub fn skipped(&mut self, bytes: u64) {
        self.lost.skipped_bytes += bytes;
    }

    /// A whole block was refused.
    pub fn refused(&mut self, error: &PackedError) {
        self.lost.refused += 1;
        if self.lost.reasons.len() < NAMED {
            self.lost.reasons.push(error.to_string());
        }
    }

    /// What the person is told of what the stream lost, if it lost anything: where, which
    /// blocks, how much could not be read and why.
    pub fn loss_note(&self) -> Option<String> {
        let lost = &self.lost;
        if self.start_unknown() {
            return Some(
                "The capture's start is not known: block 0 and the block with the trigger did not come, so what came is placed by its own sample numbers from the first block, the trigger has no place, and no samples before the first block are counted as lost.".to_string(),
            );
        }
        if lost.places == 0 && lost.skipped_bytes == 0 && lost.refused == 0 {
            return None;
        }
        let mut note = String::from("Part of the stream did not come through");
        if lost.places > 0 {
            // seconds for the person: precision is not needed
            #[allow(clippy::cast_precision_loss)]
            let milliseconds = lost.first.unwrap_or(0) as f64 / self.rate_hz * 1e3;
            let numbers: Vec<String> = lost
                .numbers
                .iter()
                .map(
                    |&(first, last)| {
                        if first == last { first.to_string() } else { format!("{first} to {last}") }
                    },
                )
                .collect();
            let more = if lost.places as usize > lost.numbers.len() { " and more" } else { "" };
            note += &format!(
                ": {} samples in {} place{}, the first {milliseconds:.3} ms into the capture. Blocks {}{more} did not arrive",
                lost.samples,
                lost.places,
                if lost.places == 1 { "" } else { "s" },
                numbers.join(", ")
            );
        }
        if lost.skipped_bytes > 0 {
            note += &format!(
                ". {} bytes were not a block and were passed over to find the next one",
                lost.skipped_bytes
            );
        }
        if lost.refused > 0 {
            note += &format!(
                ". {} whole block{} refused ({})",
                lost.refused,
                if lost.refused == 1 { " was" } else { "s were" },
                lost.reasons.join("; ")
            );
        }
        note += if lost.places > 0 { "; the levels are held across each." } else { "." };
        Some(note)
    }

    /// What the person is told of the drops, if there were any.
    pub fn drop_note(&self) -> Option<String> {
        let first = self.first_drop?;
        let places = if self.drops == 1 { "one place".to_string() } else { format!("{} places", self.drops) };
        // seconds for the person: precision is not needed
        #[allow(clippy::cast_precision_loss)]
        let milliseconds = first as f64 / self.rate_hz * 1e3;
        let after = if self.drops == 1 { "" } else { "the first " };
        Some(format!(
            "The analyser dropped {} samples in {places}, {after}{milliseconds:.3} ms into the capture, because they came faster than the link and the computer took them; the levels are held across each.",
            self.dropped
        ))
    }

    /// Hands what was gathered to the engine.
    pub fn send(&mut self, sink: &mut dyn BlockSink) -> Result<(), DeviceError> {
        self.send_samples(sink)?;
        for (slot, edges) in self.edges.iter_mut().enumerate() {
            if !edges.is_empty() {
                sink.block(Block::Transitions { slot, edges })?;
                edges.clear();
            }
        }
        self.gathered = 0;
        if self.end > self.sent_end {
            sink.block(Block::Advance { end: self.end })?;
            self.sent_end = self.end;
        }
        Ok(())
    }
}

/// `count` samples of `value` after `out`'s runs: joined to the last run when it is the same
/// value, and in runs of at most 2^32 (what a run's count less one holds).
fn push_run(out: &mut Vec<(u32, u32)>, value: u32, mut count: u64) {
    if let Some(last) = out.last_mut()
        && last.0 == value
    {
        let add = count.min(u64::from(u32::MAX - last.1));
        // within u32: at most what was left of it
        #[allow(clippy::cast_possible_truncation)]
        {
            last.1 += add as u32;
        }
        count -= add;
    }
    while count > 0 {
        let part = count.min(1 << 32);
        #[allow(clippy::cast_possible_truncation)]
        out.push((value, (part - 1) as u32));
        count -= part;
    }
}

/// The samples in `words`, of 1, 2, 4, 8, 16 or 32 `lines`, as a byte each: those of the first
/// eight lines that are `enabled`. `bytes` has room for just as many.
#[allow(clippy::cast_possible_truncation)] // the first eight lines are what is meant
fn bytes_of(words: &[u32], lines: u32, enabled: u8, bytes: &mut [u8]) {
    let keep = u64::from(enabled) * 0x0101_0101_0101_0101;
    match lines {
        1 => eights_of::<1, 4>(words, keep, bytes),
        2 => eights_of::<2, 2>(words, keep, bytes),
        4 => eights_of::<4, 1>(words, keep, bytes),
        8 => {
            for (four, word) in bytes.as_chunks_mut::<4>().0.iter_mut().zip(words) {
                *four = (word & keep as u32).to_le_bytes();
            }
        }
        _ => {
            let in_word = 32 / lines as usize;
            for (samples, word) in bytes.chunks_exact_mut(in_word).zip(words) {
                for (place, byte) in samples.iter_mut().enumerate() {
                    *byte = (word >> (16 * place)) as u8 & enabled;
                }
            }
        }
    }
}

/// [`bytes_of`] for samples of `LINES` lines, 1, 2 or 4: a word holds `EIGHTS` times eight of them.
fn eights_of<const LINES: u32, const EIGHTS: usize>(words: &[u32], keep: u64, bytes: &mut [u8]) {
    let (bytes, _) = bytes.as_chunks_mut::<8>();
    for (eights, &word) in bytes.as_chunks_mut::<EIGHTS>().0.iter_mut().zip(words) {
        for (place, eight) in (0..).zip(eights) {
            // eight samples side by side, then halves of them moved apart three times
            let side_by_side = u64::from(word >> (8 * LINES * place)) & ((1 << (8 * LINES)) - 1);
            let four = (side_by_side | side_by_side << (32 - 4 * LINES))
                & (((1 << (4 * LINES)) - 1) * 0x1_0000_0001);
            let two = (four | four << (16 - 2 * LINES)) & (((1 << (2 * LINES)) - 1) * 0x0001_0001_0001_0001);
            let one = (two | two << (8 - LINES)) & (((1 << LINES) - 1) * 0x0101_0101_0101_0101);
            *eight = (one & keep).to_le_bytes();
        }
    }
}

/// The bits that are not the same in all of `samples`.
fn changes_in<T: Copy + Default + std::ops::BitXor<Output = T> + std::ops::BitOr<Output = T>>(
    samples: &[T],
) -> T {
    samples.windows(2).fold(T::default(), |all, pair| all | (pair[0] ^ pair[1]))
}

/// The bits of each of the 32 lines in `samples`, as [`bits_of`] has them of one: line k begins at
/// word k * `samples.len().div_ceil(64)` of `planes`.
fn planes_of(samples: &[u32], planes: &mut Vec<u64>) {
    let stride = samples.len().div_ceil(64);
    planes.clear();
    planes.resize(32 * stride, 0);
    for (at, part) in samples.chunks(32).enumerate() {
        let mut square = [0u32; 32];
        square[..part.len()].copy_from_slice(part);
        // 32 samples of 32 lines turned about their diagonal: halves of a side of 32 change
        // places, then those of 16, down to 1
        let (mut side, mut mask) = (16, 0x0000_FFFFu32);
        while side != 0 {
            let mut k = 0;
            while k < 32 {
                let swap = ((square[k] >> side) ^ square[k + side]) & mask;
                square[k] ^= swap << side;
                square[k + side] ^= swap;
                k = (k + side + 1) & !side;
            }
            side >>= 1;
            mask ^= mask << side;
        }
        for (line, bits) in square.into_iter().enumerate() {
            planes[line * stride + at / 2] |= u64::from(bits) << (32 * (at % 2));
        }
    }
}

/// The bit of `line` of every sample as a bit of `words` (sample k in bit k % 64 of word k / 64),
/// the last word padded with zeros.
fn bits_of(samples: &[u8], line: u32, words: &mut Vec<u64>) {
    words.clear();
    for block in samples.chunks(64) {
        let (eights, rest) = block.as_chunks::<8>();
        let mut word = 0u64;
        for (k, eight) in eights.iter().enumerate() {
            // the line's bit of eight samples in a word, and a multiplication moves the eight
            // bits next to each other
            let ones = (u64::from_le_bytes(*eight) >> line) & 0x0101_0101_0101_0101;
            word |= (ones.wrapping_mul(0x0102_0408_1020_4080) >> 56) << (8 * k);
        }
        for (k, &byte) in rest.iter().enumerate() {
            word |= u64::from((byte >> line) & 1) << (8 * eights.len() + k);
        }
        words.push(word);
    }
}

/// The stream from the analyser into the engine's edges: the bytes as they come, in pieces of
/// any length, through the reader and the decoder into the feeder.
pub struct Intake {
    reader: Reader,
    pub feeder: Feeder,
    fired: bool,
    /// The runs of the block being read, as a value and a count less one.
    runs: Vec<(u32, u32)>,
}

impl Intake {
    /// `rule` says where the capture begins if block 0 does not come (`StartRule`).
    pub fn new(width: Width, rule: StartRule, feeder: Feeder) -> Self {
        Self {
            reader: Reader::with_start(width, rule),
            feeder: feeder.awaiting_start(),
            fired: false,
            runs: Vec::new(),
        }
    }

    /// Whether blocks of changes are taken: `packed::Decoder::reading_changes`.
    #[must_use]
    pub fn reading_changes(mut self, reads: bool) -> Self {
        self.reader = self.reader.reading_changes(reads);
        self
    }

    /// Whether the trigger's block came.
    pub fn fired(&self) -> bool {
        self.fired
    }

    /// Takes one piece of the stream. What cannot be read is passed over and noted; the capture
    /// goes on until the reader gives up (`Reader`'s limits) or the engine's sink fails.
    pub fn push(&mut self, piece: &[u8], sink: &mut dyn BlockSink) -> Result<(), DeviceError> {
        let mut failed = None;
        let (feeder, fired, runs) = (&mut self.feeder, &mut self.fired, &mut self.runs);
        let result = self.reader.push(piece, &mut |item| {
            if failed.is_some() || feeder.done() {
                runs.clear();
                return;
            }
            match item {
                // a count is at most 2^32, so that less one fits
                #[allow(clippy::cast_possible_truncation)]
                Item::Run(run) => runs.push((run.value, (run.count - 1) as u32)),
                Item::Block(taken) => {
                    if taken.trigger && !*fired {
                        feeder.trigger_block(taken.first);
                    }
                    feeder.gap_before(&taken, sink);
                    failed = feeder.block(taken.first, runs, sink).err();
                    runs.clear();
                    // also of a block that completed the capture: samples dropped before it may be in it
                    if failed.is_none() {
                        failed = take(feeder, fired, &taken, sink).err();
                    }
                }
                Item::Skipped { bytes } => feeder.skipped(bytes),
                Item::Refused(error) => feeder.refused(&error),
                // no start asks for them yet (#509)
                Item::About(_) => {}
            }
        });
        if let Some(error) = failed {
            let _ = self.feeder.send(sink);
            return Err(error);
        }
        if let Err(error) = result {
            // what was read before it is kept
            let _ = self.feeder.send(sink);
            return Err(DeviceError::new(format!(
                "The stream from the analyser could not be read on: {error}"
            )));
        }
        self.feeder.send(sink)
    }
}

/// What is missing before a block that was taken. With no sample after it, the capture ended before a
/// drop.
fn gap_of(taken: &Taken) -> Option<&Gap> {
    taken.gap.as_ref().filter(|gap| gap.blocks > 0 || !(taken.last && taken.samples == 0))
}

/// What a block that was taken tells: its gap and its trigger.
fn take(
    feeder: &mut Feeder,
    fired: &mut bool,
    taken: &Taken,
    sink: &mut dyn BlockSink,
) -> Result<(), DeviceError> {
    feeder.start(taken, sink)?;
    if let Some(gap) = gap_of(taken) {
        if gap.blocks > 0 {
            feeder.lost(gap, taken.sequence);
        } else {
            feeder.dropped(gap.at, gap.samples);
        }
    }
    if taken.trigger && !*fired {
        *fired = true;
        if !feeder.start_unknown()
            && let Some(place) = feeder.trigger_place(taken.first)
        {
            sink.trigger(place);
        }
    }
    Ok(())
}

/// An analyser that runs our firmware, on USB 3, with a capture design in its FPGA.
pub struct OurAnalyser<L: Link + Send> {
    /// Shared with the outputs' [`Keeper`].
    firmware: Arc<Mutex<Firmware<L>>>,
    /// The design's outputs, once [`Self::with_outputs`] has switched them off.
    outputs: Option<Outputs>,
    /// Changes of them for a capture that runs, with firmware that takes some then.
    queue: Option<OutputQueue>,
    keeper: Option<Keeper>,
    info: DeviceInfo,
    capabilities: Capabilities,
    config: Option<CaptureConfig>,
    setting: InputsSetting,
    /// What the loaded design reported about itself, when it did.
    report: Option<Report>,
    /// Why no report is used, said with the first capture.
    unread_report: Option<String>,
    /// The firmware can ask the design and no report came: whether it waits for a trigger is
    /// not known, so none is taken.
    design_unknown: bool,
    /// The nonce of the last trigger table sent.
    nonce: u16,
    /// What the threshold's settings give on this model's board, where that was measured.
    board: Option<ThresholdCaps>,
    /// The threshold's duty and sign of the last start the design took; not known after opening.
    threshold_set: Option<(u16, bool)>,
    /// The capture that runs is a look for held inputs, at the highest threshold (`held.rs`).
    looking: bool,
    /// The threshold was set without the wait for the inputs to follow: the next capture waits.
    unsettled: bool,
    /// Waits for a new threshold to settle; the tests count what it is asked for.
    pause: fn(Duration),
    /// Where a bench program reads how the stages did.
    bench: Bench,
}

/// The most bytes the design's memory held since the start, as the designs with the memory show it on
/// the data lines while nothing is sent (`gateware/fast/README.md`). `None` when the lines show
/// something else: two readings must agree, with the word's mark and a memory that is calibrated.
fn most_held<L: Link>(firmware: &mut Firmware<L>) -> Option<u64> {
    let mut read = || {
        let [a, b] = firmware.ports().ok()?.levels;
        Some(sent::word(u64::from(a) | u64::from(b) << 32))
    };
    let word = read()?;
    if read()? == word { held_at_most(word) } else { None }
}

/// What that word says: bit 31 a calibrated memory, bits 29:26 its mark, bits 25:0 words of 16 bytes.
fn held_at_most(word: u32) -> Option<u64> {
    (word >> 31 == 1 && word >> 26 & 0xF == 0b1010).then(|| u64::from(word & 0x03FF_FFFF) * 16)
}

impl<L: Link + Send> OurAnalyser<L> {
    /// An analyser whose design has not reported itself: the fixed capabilities of the designs
    /// from before the report ([`capabilities`]).
    pub fn new(firmware: Firmware<L>, info: DeviceInfo) -> Self {
        let capabilities = capabilities(info.channels);
        let board = threshold::board(firmware.description().model);
        Self {
            board,
            firmware: Arc::new(Mutex::new(firmware)),
            outputs: None,
            queue: None,
            keeper: None,
            info,
            capabilities,
            config: None,
            setting: if board.is_some() { InputsSetting::AT_1V6 } else { InputsSetting::UNMEASURED },
            report: None,
            unread_report: None,
            design_unknown: false,
            // not where the last program that had the analyser began, as far as that can be
            // helped: the design may still hold its nonce
            #[allow(clippy::cast_possible_truncation)]
            nonce: RandomState::new().hash_one(0u8) as u16,
            threshold_set: None,
            looking: false,
            unsettled: false,
            pause: std::thread::sleep,
            bench: Bench::default(),
        }
    }

    /// The levels for a capture at `rate_hz`, as bits of the start's word 1: those a bench program
    /// asked for ([`Bench::watching`]), else those the rate needs ([`LinkLevels::for_rate`]). 0 for
    /// a design that takes none.
    fn levels(&self, plan: &Plan, rate_hz: f64) -> Result<u32, DeviceError> {
        let asked = self.bench.levels;
        if !self.report.as_ref().is_some_and(|report| report.features.takes_levels) {
            return if asked == LinkLevels::default() {
                Ok(0)
            } else {
                Err(DeviceError::new(
                    "This capture design takes no levels: they are for one that sends blocks of changes only when needed.",
                ))
            };
        }
        // a folded sample has the bits of several sample times
        let needed = LinkLevels::for_rate(rate_hz / f64::from(plan.times), plan.width.bits());
        LinkLevels { plain_from: asked.plain_from.or(needed.plain_from), ..asked }
            .bits()
            .map_err(DeviceError::new)
    }

    /// The same, saying to `bench` how the stages of each capture did.
    #[must_use]
    pub fn for_bench(self, bench: &Bench) -> Self {
        Self { bench: bench.clone(), ..self }
    }

    /// An analyser as it is opened: firmware that can ask the design for its report
    /// ([`Firmware::design_report`]) does, and what it offers comes from that report. Firmware
    /// that cannot leaves the fixed capabilities. So does firmware that can when no report
    /// comes (a design that does not answer, as those from before the report, or a report that
    /// cannot be read); that is said with the first capture, and a trigger is then refused,
    /// as a design that does not know the start's trigger would capture at once.
    pub fn opened(mut firmware: Firmware<L>, info: DeviceInfo) -> Self {
        let asks = firmware.asks_design();
        let asked = firmware.design_report();
        let mut analyser = Self::new(firmware, info);
        match asked {
            Ok(Some(Ok(report))) => analyser = analyser.with_report(report),
            Ok(Some(Err(error))) => {
                analyser.unread_report = Some(format!(
                    "The capture design's report could not be read, so the analyser offers what designs from before the report offer: {error}"
                ));
            }
            Ok(None) if asks => {
                analyser.unread_report = Some(
                    "The capture design did not report itself, so the analyser offers what designs from before the report offer, without a trigger. If a current capture design is meant to be loaded, load it again.".to_string(),
                );
            }
            Ok(None) => {}
            Err(error) => {
                analyser.unread_report = Some(format!(
                    "The capture design could not be asked for its report, so the analyser offers what designs from before the report offer: {error}"
                ));
            }
        }
        analyser.design_unknown = asks && analyser.report.is_none();
        analyser
    }

    /// Why this analyser must not capture with its design: that is made for another model
    /// ([`Report::wrong_for`]).
    pub fn design_is_for_another_model(&self) -> Option<String> {
        let model = lock(&self.firmware).description().model;
        self.report.as_ref().and_then(|report| report.wrong_for(model))
    }

    /// An analyser whose design reported itself: what it offers comes from the report, nothing
    /// is remembered from before ([`capabilities_from`]). A report that offers nothing usable
    /// leaves the fixed capabilities.
    #[must_use]
    pub fn with_report(mut self, report: Report) -> Self {
        if let Some(capabilities) = capabilities_from(&report, self.info.channels) {
            self.capabilities = capabilities;
            self.report = Some(report);
            self.capabilities.threshold = self.threshold().map(|threshold| threshold.range());
        }
        self
    }

    /// The threshold it offers, `None` where nobody knows the voltages.
    fn threshold(&self) -> Option<Threshold> {
        self.report.as_ref().and_then(|report| Threshold::of(report, self.board))
    }

    /// What a start for `config` sets, and the threshold's voltage where it is known.
    fn setting_for(
        &self,
        config: &CaptureConfig,
    ) -> Result<(InputsSetting, Option<ThresholdSetting>), DeviceError> {
        let level = self.threshold().map(|offered| offered.setting(config.threshold_volts)).transpose()?;
        let mut setting = self.setting;
        if let Some(level) = level {
            (setting.duty, setting.sign) = (level.duty, level.sign);
        }
        if self.looking {
            (setting.duty, setting.sign) = held::HIGHEST;
        }
        Ok((setting, level))
    }

    /// How long the inputs take to follow a start with `setting`: the board's time where the design
    /// does not say it, and none when the design has that threshold already.
    fn settling(&self, setting: InputsSetting) -> Option<Duration> {
        (self.unsettled || self.threshold_set != Some((setting.duty, setting.sign)))
            .then(|| self.threshold().map_or_else(threshold::board_settles, |offered| offered.settle()))
    }

    /// The design's PWM outputs, when it has them: every one is switched off first, and it is an
    /// error when the design does not confirm that. They are offered only with firmware that
    /// switches them off when the computer goes away.
    pub fn with_outputs(self) -> Result<Self, DeviceError>
    where
        L: 'static,
    {
        self.with_outputs_kept_every(KEEP_EVERY)
    }

    fn with_outputs_kept_every(mut self, every: Duration) -> Result<Self, DeviceError>
    where
        L: 'static,
    {
        let Some(caps) = self.report.as_ref().and_then(of_design) else {
            return Ok(self);
        };
        let mut outputs = Outputs::new(caps);
        let (guards, relaying) = {
            let mut firmware = lock(&self.firmware);
            outputs.off(&mut firmware)?;
            (firmware.guards_outputs(), firmware.sets_outputs_relaying())
        };
        if guards {
            self.queue = relaying.then(|| outputs::queue(caps));
            self.keeper = Some(Keeper::start(Arc::clone(&self.firmware), caps, every)?);
            self.capabilities.outputs = outputs.count();
        }
        self.outputs = Some(outputs);
        Ok(self)
    }

    /// Takes what is queued for a running capture and was not sent.
    fn left_over(&self) -> Vec<Output> {
        self.queue.as_ref().map(OutputQueue::take).unwrap_or_default()
    }

    /// Switches every output off, when the design has any. What was still to be changed is
    /// forgotten.
    fn outputs_off(&mut self) -> Result<(), DeviceError> {
        self.left_over();
        let Some(outputs) = &mut self.outputs else {
            return Ok(());
        };
        let off = outputs.off(&mut lock(&self.firmware));
        self.tell_keeper();
        off
    }

    fn tell_keeper(&self) {
        if let (Some(keeper), Some(outputs)) = (&self.keeper, &self.outputs) {
            keeper.keep(outputs.keep());
        }
    }

    /// The design's threshold and test outputs, for the bench (`examples/dla_capture.rs`): the
    /// engine keeps the outputs off, and the threshold of this setting counts only where none is
    /// offered ([`Threshold::of`]).
    #[must_use]
    pub fn with_setting(mut self, setting: InputsSetting) -> Self {
        self.setting = setting;
        self
    }

    /// Sets what the person changed too late for the capture that has just ended.
    fn set_left_over(&mut self, sink: &mut dyn BlockSink) {
        for output in self.left_over() {
            if let Err(error) = self.set_output(output) {
                sink.note(Note {
                    level: NoteLevel::Warning,
                    message: format!("Output {} was not set after the capture: {error}", output.index),
                });
            }
        }
    }

    /// Tells the design to stop (when `design`) and switches the HSPI block off, each as far as
    /// the link allows: this runs after a failure, whose reason is the one to report.
    fn stop_the_design(firmware: &mut Firmware<L>, design: bool) {
        if design {
            let _ = firmware.fpga_stop();
        }
        let _ = firmware.hspi_stop();
    }

    /// Sends the design the trigger table under a new nonce, and asks it whether it took it.
    /// Gives the nonce, which the start repeats.
    fn send_table(
        &mut self,
        firmware: &mut Firmware<L>,
        mut table: TriggerTable,
    ) -> Result<u16, DeviceError> {
        firmware.hspi_start(HSPI_CFG_TOGGLE, HSPI_AUX_PLAIN).map_err(failed)?;
        self.nonce = self.nonce.wrapping_add(1).max(1);
        table.nonce = self.nonce;
        let sent = (|| {
            let words = table.words().map_err(|error| DeviceError::new(error.to_string()))?;
            // A design refuses a table while a capture runs, and a stop sometimes does not end
            // one (#241): so a table that a design answers as not taken gets a stop and one
            // more try. Whatever else it was refused for, it is refused again.
            for again in [true, false] {
                firmware.fpga_trigger_table(&words).map_err(failed)?;
                let mut answered = false;
                let taken = design_status(firmware, |status| {
                    answered = true;
                    status.trigger_table == table.nonce
                })?;
                if taken.is_some() {
                    return Ok(table.nonce);
                }
                if !(again && answered) {
                    break;
                }
                firmware.counted.table_again();
                firmware.fpga_stop().map_err(failed)?;
            }
            Err(DeviceError::new(
                "The capture design did not take the trigger table, or did not say that it did, so nothing was captured: a capture now might not wait for the trigger asked for. Load the capture design again.",
            ))
        })();
        let stopped = firmware.hspi_stop();
        let nonce = sent?;
        stopped.map_err(failed)?;
        Ok(nonce)
    }

    fn capture(
        &mut self,
        config: &CaptureConfig,
        sink: &mut dyn BlockSink,
        stop: &StopSignal,
    ) -> Result<RunOutcome, DeviceError> {
        // The rate was checked in configure; the offered rates are whole clocks.
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let rate = config.sample_rate_hz.round() as u32;
        let plan = plan(&config.channels, config.sample_rate_hz, self.report.as_ref())?;
        let (width, divide) = (plan.width, plan.divide);
        let table = match (&config.trigger, plan.table) {
            (Some(trigger), Some(_)) => Some(plan.table(trigger, 0)?),
            _ => None,
        };
        let trigger = match (&config.trigger, plan.table) {
            (Some(trigger), None) => Some(plan.trigger(trigger, config.samples)?),
            _ => None,
        };
        // the samples of the stream in each word the design holds back before the trigger's
        let before = plan
            .table
            .filter(|_| table.is_some())
            .map_or(0, |caps| u64::from(caps.words_before) * u64::from(32 / width.bits()));
        let (setting, level) = self.setting_for(config)?;
        let kept = KEPT_BEFORE_TRIGGER.min(config.samples.saturating_sub(1));
        let skip = (before * u64::from(plan.times)).saturating_sub(kept);
        let infos: Vec<ChannelInfo> = config
            .channels
            .iter()
            .map(|&index| ChannelInfo {
                index,
                name: format!("CH{index}"),
                colour: None,
                enabled: true,
                threshold_volts: level.map(volts_of),
            })
            .collect();
        let lines: Vec<u32> = config.channels.iter().filter_map(|&channel| plan.lane_of(channel)).collect();
        let feeder = Feeder::new(lines, infos, config.sample_rate_hz, config.samples)
            .folded(plan.times)
            .skipping(skip);

        // held for the whole capture: the outputs' keeper leaves the link alone meanwhile
        let shared = Arc::clone(&self.firmware);
        let mut held = lock(&shared);
        let firmware = &mut *held;
        // the table goes before the start, and the capture only when the design says it has it
        let nonce = table.map(|table| self.send_table(firmware, table)).transpose()?;
        firmware.hspi_start(HSPI_CFG_TOGGLE, HSPI_AUX_PLAIN).map_err(failed)?;
        let word = if plan.times > 1 {
            fpga_wire::fast_rate_word(divide, 4 / plan.times).unwrap_or(fpga_wire::rate_word(divide, width))
        } else {
            fpga_wire::rate_word(divide, width)
        };
        let top = setting.word() | self.levels(&plan, config.sample_rate_hz)?;
        // words 10 and 11: the table to wait for, and the lanes in use for a design that takes them
        let settings = (nonce.is_some() || plan.in_use.is_some()).then(|| StartSettings {
            lanes: plan.in_use.unwrap_or(0),
            wait_for_table: nonce.is_some(),
            nonce: nonce.unwrap_or(0),
        });
        // a start that fails may have set the new threshold all the same
        let set = Some((setting.duty, setting.sign));
        let settle = self.settling(setting);
        self.threshold_set = None;
        let started = match (settings, &plan.map, trigger) {
            (Some(settings), map, trigger) => {
                let words = settings::start(word, top, trigger, map.as_ref(), 0, settings);
                firmware.fpga_start_settings(&words)
            }
            (None, Some(map), trigger) => firmware.fpga_start_mapped(word, top, trigger, map),
            (None, None, Some(trigger)) => firmware.fpga_start_triggered(word, top, trigger),
            (None, None, None) => firmware.fpga_start(word, top),
        };
        match started {
            Ok(_) => {}
            Err(FirmwareError::NotTaken) => {
                Self::stop_the_design(firmware, false);
                return Err(DeviceError::new(
                    "The FPGA did not take the start: it holds no capture design of Logica's. Load gateware/inputs with dla_fw load, then dla_fw usb3 stay.",
                ));
            }
            Err(error) => {
                // the design may have taken the start, and the block is on: stop both
                Self::stop_the_design(firmware, true);
                return Err(failed(error));
            }
        }
        self.threshold_set = set;
        self.unsettled = false;
        // The start sets the threshold at once, and sampling begins with the relay's first credit
        // (gateware/stream): waiting between them, no sample is taken at a level on its way.
        if let Some(settle) = settle {
            (self.pause)(settle);
        }

        // A design sends a block at least every 1.3 ms, or one for each sample when they come
        // slower: the reads are sized for that.
        let per_second = rate.clamp(1, 700);
        // where the capture begins if block 0 is lost: 0, or the trigger's window before it
        let rule = if nonce.is_some() {
            StartRule::BeforeTrigger(before)
        } else {
            trigger.map_or(StartRule::FromZero, |trigger| StartRule::BeforeTrigger(u64::from(trigger.before)))
        };
        // a design says that it sends blocks of changes (ADR 0021); from any other they are
        // refused, as blocks with a flag that is not known
        let changes = self.report.as_ref().is_some_and(|report| report.features.sends_changes);
        let mut wrong: Option<DeviceError> = None;
        let waits_for_trigger = config.trigger.is_some();
        let mut quiet = Duration::ZERO;
        let bursts = (!firmware.relays_until_stopped()).then_some(RELAY_BURSTS);
        // outputs on: a quiet relay is spoken to, or the firmware would end it after 5 s. Also
        // with none on, as an earlier off may still count in the firmware; never after an off
        // that was not confirmed.
        let speak = firmware.guards_outputs() && !self.outputs.as_ref().is_some_and(Outputs::unconfirmed);
        firmware.set_quiet_command(speak);
        // The stream goes through the intake's stages on threads of their own (`stages`); this
        // thread only reads the link and hands the pieces on.
        let sequencer = Sequencer::with_start(width, rule).reading_changes(changes);
        let silence = if self.looking { LOOK_SILENCE } else { SILENCE };
        let mut live = Live::new(self.outputs.as_mut(), self.queue.as_ref());
        let (read, outcome) = stages::run_with(sequencer, feeder, sink, |feed| {
            firmware.relay_beside(PACKETS, bursts, per_second, LOOK, &mut live, &mut |piece| {
                if feed.aborted() {
                    return false;
                }
                if piece.is_empty() {
                    // the link is quiet: see what the stages made of what came
                    feed.settle();
                    if feed.done() || feed.aborted() {
                        return false;
                    }
                    quiet += LOOK;
                    let waiting = waits_for_trigger && !feed.started();
                    if !waiting && quiet >= silence {
                        wrong = Some(DeviceError::new(format!(
                            "Nothing came from the analyser for {} s: the capture design stopped sending.",
                            silence.as_secs()
                        )));
                        return false;
                    }
                    return !stop.is_stopped();
                }
                quiet = Duration::ZERO;
                feed.push(piece) && !feed.done() && !stop.is_stopped()
            })
        });
        let mut flow = outcome.flow;
        let fired = outcome.fired;
        let feeder = outcome.feeder;
        // a look drops what a capture says, so this waits for the person's next one
        if !self.looking
            && let Some(message) = self.unread_report.take()
        {
            sink.note(Note { level: NoteLevel::Warning, message });
        }
        // Whatever happened, the design stops; a stop that does not go is not what the person
        // needs to hear about when the capture itself failed.
        let stopped_design = firmware.fpga_stop();
        // asked before the block goes off: the status holds until the next start
        // one from before the start would say how far an earlier capture's trigger was
        let got = nonce.filter(|_| !fired).and_then(|nonce| {
            design_status(firmware, |status| status.start == nonce && status.trigger_table == nonce)
                .ok()
                .flatten()
        });
        // after a failure every output is switched off anyway
        let changed = match &mut self.outputs {
            Some(outputs) if read.is_ok() => outputs.confirm(firmware),
            _ => Ok(()),
        };
        let block_off = firmware.hspi_stop();
        // the firmware ends the stream itself at a damaged frame, and says why when asked
        // or, when nothing came after the damaged frame, only that one was reported
        let damaged = (read.is_err() || wrong.is_some())
            && block_off.is_ok()
            && firmware.describe().is_ok_and(|now| now.damaged_frame);
        if let (Err(why), Some(outputs)) = (changed, &mut self.outputs) {
            let off = match outputs.off(firmware) {
                Ok(()) => "Every output was switched off.".to_string(),
                Err(off) => off.0,
            };
            sink.note(Note {
                level: NoteLevel::Warning,
                message: format!(
                    "Whether the outputs did what was last set during this capture is not known: {why} {off} The samples are not affected."
                ),
            });
        }
        flow.held = self.bench.watches.then(|| most_held(firmware)).flatten();
        self.bench.ran(flow);
        let held_up = firmware.held_up();
        // said also when the capture failed: what came before that is kept
        if let Some(message) = feeder.drop_note() {
            sink.note(Note { level: NoteLevel::Warning, message });
            if plan.packs {
                sink.note(Note {
                    level: NoteLevel::Info,
                    message: format!(
                        "{} MS/s is above what the {}-channel mode passes on for any signal: there it is gap-free only while the signal changes seldom enough to pack, and where it changed faster for longer than the analyser's memory takes up, the design dropped whole blocks. A lower rate, or fewer channels, keeps every sample.",
                        config.sample_rate_hz / 1e6,
                        width.bits()
                    ),
                });
            }
        }
        if let Some(message) = feeder.loss_note() {
            sink.note(Note { level: NoteLevel::Warning, message });
        }
        if let Some(error) = wrong {
            let error = if damaged { DeviceError::new(DAMAGED) } else { error };
            return Err(held_up.map_or(error, |held| lost_while_held_up(held, None)));
        }
        if let Some(error) = outcome.error {
            return Err(error);
        }
        let relay_ran_out = read.map_err(|error| match held_up {
            Some(held) => lost_while_held_up(held, Some(&error)),
            None if damaged => DeviceError::new(DAMAGED),
            None => failed(error),
        })?;
        if let Err(error) = stopped_design
            && error != FirmwareError::NotTaken
        {
            sink.note(Note {
                level: NoteLevel::Warning,
                message: format!("The design's stop did not go: {error}"),
            });
        }
        if waits_for_trigger && !fired {
            let levels = config.trigger.as_ref().map_or(0, |trigger| trigger.levels.len());
            sink.note(Note { level: NoteLevel::Info, message: not_fired(got, levels) });
        }
        if feeder.done() {
            let ceiling = (config.samples >= MAX_SAMPLES).then_some(
                "the most Logica's capture store holds; the analyser itself sets no limit, so start a new capture to go on",
            );
            sink.note(count_note(feeder.samples(), config.sample_rate_hz, ceiling));
        } else if relay_ran_out && bursts.is_some() && !stop.is_stopped() {
            sink.note(Note {
                level: NoteLevel::Warning,
                message: format!(
                    "The capture ended at {} samples ({}) because the analyser's relay passes on {} blocks at most in one run and they were all sent; the capture design went on sampling and what it sent after that was not kept.",
                    feeder.samples(),
                    lasted(feeder.samples(), config.sample_rate_hz),
                    u64::from(RELAY_BURSTS) * u64::from(PACKETS)
                ),
            });
        }
        Ok(RunOutcome { samples: feeder.samples(), stopped: !feeder.done() })
    }
}

/// The design's status that `belongs` to what was sent, or `None` when no such answer came.
/// Firmware from before the fix of #276 often passes on an answer from before, and a block of an
/// earlier capture that was still on its way can come first, so it is asked a few times
/// ([`DESIGN_ASKS`]). The HSPI block must be on.
pub(crate) fn design_status<L: Link>(
    firmware: &mut Firmware<L>,
    mut belongs: impl FnMut(&Status) -> bool,
) -> Result<Option<Status>, DeviceError> {
    // the last answer's count: one before it can be from an earlier capture
    let mut refused = None;
    let mut found = None;
    for _ in 0..DESIGN_ASKS {
        let Some(words) = firmware.ask_design(DESIGN_ANSWERS_WITHIN_MS).map_err(failed)? else {
            continue;
        };
        if let Ok(status) = Report::status(&words) {
            refused = Some(status.refused);
            if belongs(&status) {
                found = Some(status);
                break;
            }
        }
    }
    if let Some(refused) = refused {
        firmware.counted.design_refused(refused);
    }
    Ok(found)
}

/// What is said when a frame from the FPGA reached the MCU with a wrong checksum or number.
const DAMAGED: &str = "The capture ended because a block of samples arrived damaged inside the analyser, on the way from its FPGA to its USB controller. Start the capture again; if this happens again, please report it.";

/// Why a capture is lost that this program took nothing of for `held`, with what the link said.
fn lost_while_held_up(held: Duration, link: Option<&FirmwareError>) -> DeviceError {
    let link = link.map_or(String::new(), |error| format!(" Detail: {error}"));
    DeviceError::new(format!(
        "The capture ended because Logica took nothing from the analyser for {:.1} s: the program was held up, or the computer slept. The analyser gives a capture up when its samples are not taken for {} s, or when it hears nothing for {} s while an output may be on. Start the capture again.{link}",
        held.as_secs_f64(),
        HELD_UP.as_secs(),
        HOST_SILENT_MS / 1000,
    ))
}

/// The samples before the trigger's that a capture keeps of those the design sends.
const KEPT_BEFORE_TRIGGER: u64 = 32;

/// What the person is told of a trigger that did not fire, with how far it got when the design
/// said.
fn not_fired(status: Option<Status>, levels: usize) -> String {
    match status {
        Some(Status { trigger: TriggerState::Waiting, level, .. }) if levels > 1 => format!(
            "The trigger did not fire: it was still waiting for level {} of {levels}.",
            usize::from(level) + 1
        ),
        Some(Status { trigger: TriggerState::Fired, .. }) => {
            "The trigger fired, but the capture was stopped before its samples came.".to_string()
        }
        _ => "The trigger did not fire.".to_string(),
    }
}

/// How long `samples` last at `rate_hz`, as people say it.
pub(crate) fn lasted(samples: u64, rate_hz: f64) -> String {
    // seconds for the person: precision is not needed
    #[allow(clippy::cast_precision_loss)]
    let seconds = samples as f64 / rate_hz;
    if seconds < 1.0 {
        format!("{:.3} ms", seconds * 1e3)
    } else if seconds < 120.0 {
        format!("{seconds:.1} s")
    } else if seconds < 7_200.0 {
        format!("{:.1} min", seconds / 60.0)
    } else if seconds < 172_800.0 {
        format!("{:.1} h", seconds / 3_600.0)
    } else if seconds < 86_400.0 * 730.0 {
        format!("{:.1} days", seconds / 86_400.0)
    } else {
        format!("{:.1} years", seconds / (86_400.0 * 365.25))
    }
}

/// The note for a capture that ended because its samples were all there: so no capture ends
/// without a reason. `ceiling` is why that count was the most there is, when it was.
pub(crate) fn count_note(samples: u64, rate_hz: f64, ceiling: Option<&str>) -> Note {
    let how_long = lasted(samples, rate_hz);
    let message = match ceiling {
        Some(why) => format!("The capture ended at {samples} samples ({how_long}), {why}."),
        None => format!("The capture ended at the {samples} samples asked for ({how_long})."),
    };
    Note { level: NoteLevel::Info, message }
}

pub(crate) fn failed(error: FirmwareError) -> DeviceError {
    DeviceError::new(error.to_string())
}

impl<L: Link + Send> Device for OurAnalyser<L> {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn capabilities(&self) -> &Capabilities {
        &self.capabilities
    }

    fn starts_after(&self) -> Duration {
        let setting = self.config.as_ref().and_then(|config| self.setting_for(config).ok());
        setting.and_then(|(setting, _)| self.settling(setting)).unwrap_or_default()
    }

    fn configure(&mut self, config: &CaptureConfig) -> Result<(), DeviceError> {
        // firmware that says what it finds has the list refuse it already
        if let Some(why) = self.report.as_ref().and_then(Report::too_new) {
            return Err(DeviceError::new(why));
        }
        self.capabilities.check(config)?;
        if config.mode != CaptureMode::Stream {
            return Err(DeviceError::new("Logica's capture design streams; choose Stream."));
        }
        let plan = plan(&config.channels, config.sample_rate_hz, self.report.as_ref())?;
        if config.trigger.is_some() && self.design_unknown {
            return Err(DeviceError::new(
                "The capture design did not report itself, so Logica cannot know whether it would wait for this trigger. Load the capture design again, then open the analyser anew, or remove the trigger.",
            ));
        }
        match (&config.trigger, plan.table) {
            (Some(trigger), Some(_)) => drop(plan.table(trigger, 0)?),
            (Some(trigger), None) => drop(plan.trigger(trigger, config.samples)?),
            (None, _) => {}
        }
        self.config = Some(config.clone());
        Ok(())
    }

    fn run(&mut self, sink: &mut dyn BlockSink, stop: &StopSignal) -> Result<RunOutcome, DeviceError> {
        let config =
            self.config.clone().ok_or_else(|| DeviceError::new("Configure the DLA before capturing."))?;
        // What is queued already is for this capture: a change can come as soon as the engine has
        // handed the analyser over. Nothing is left from the last one, whose end took it all.
        let result = self.capture(&config, sink, stop);
        self.tell_keeper();
        // after an error nothing is left driving; one that is gone has no power and takes no command
        let gone = result.is_err() && self.gone();
        match result {
            Err(error) if !gone && self.outputs.as_ref().is_some_and(Outputs::may_be_on) => {
                Err(match self.outputs_off() {
                    Ok(()) => DeviceError::new(format!("{error} Every output was switched off.")),
                    Err(off) => DeviceError::new(format!("{error} {off}")),
                })
            }
            Err(error) => {
                self.left_over();
                Err(error)
            }
            result => {
                self.set_left_over(sink);
                result
            }
        }
    }

    /// For a capture that runs, with firmware that passes an outputs frame on then.
    fn output_queue(&self) -> Option<OutputQueue> {
        self.queue.clone()
    }

    fn set_output(&mut self, output: Output) -> Result<(), DeviceError> {
        let Some(outputs) = self.outputs.as_mut().filter(|_| self.capabilities.outputs > 0) else {
            return Err(DeviceError::new(
                "This analyser's outputs cannot be set: it takes a capture design with outputs and firmware that switches them off when the computer goes away.",
            ));
        };
        let set = {
            let mut firmware = lock(&self.firmware);
            // first what a silence did, or the frame would switch those outputs on again
            outputs.look(&mut firmware);
            outputs.set(&mut firmware, output)
        };
        self.tell_keeper();
        set
    }

    fn held_inputs(&mut self) -> Result<Option<Vec<u32>>, DeviceError> {
        self.look()
    }

    fn can_reload(&self) -> bool {
        self.reloads()
    }

    fn reload_fpga(&mut self) -> Result<(), DeviceError> {
        self.reload()
    }

    fn output_state(&self, index: u32) -> Option<Output> {
        self.outputs.as_ref()?.state(index)
    }

    fn refresh_outputs(&mut self) {
        // one that came as a capture ended; the engine asks as soon as it has the analyser back
        for output in self.left_over() {
            let _ = self.set_output(output);
        }
        if let Some(outputs) = &mut self.outputs {
            outputs.look(&mut lock(&self.firmware));
        }
        self.tell_keeper();
    }

    fn gone(&mut self) -> bool {
        lock(&self.firmware).gone()
    }

    fn close(&mut self) {
        self.config = None;
        if self.gone() {
            if let Some(keeper) = &self.keeper {
                // it would switch them off at its end
                keeper.keep(false);
            }
            return;
        }
        // what was not confirmed stays in `output_state`, which the engine reads and reports
        let _ = self.outputs_off();
    }
}

mod held;

#[cfg(test)]
mod tests;
