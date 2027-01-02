//! Captures with a trigger from an analyser that runs Logica's firmware with the fast design's
//! release pattern build (`gateware/fast`) in its FPGA, on USB 3, through the engine's driver
//! interface. The design samples a test pattern instead of the inputs, so each capture is
//! compared with what the protocol crate says it must hold: the sample the trigger fires on
//! ([`Reference`]) and every sample captured ([`stream_pattern`]). No output is switched on.
//! At the end it says how often the driver had to send a trigger table again and how many frames
//! the design refused (#300).
//!
//! ```text
//! cargo run --release -p logica-fnirsi-dla --example dla_trigger -- <channels> <MS/s> [seconds] [seed]
//! cargo run --release -p logica-fnirsi-dla --example dla_trigger -- never <channels> <MS/s> [seconds]
//! ```
//!
//! The first takes random triggers for `seconds` (60): every kind of condition, counts, chains
//! of up to 16 levels, inputs that are not captured, and captures without a trigger for
//! comparison. It stops after 12 wrong captures. The same `seed` gives the same triggers. The
//! second waits for triggers that never come, of 1, 3 and 16 levels, and stops each after
//! `seconds` (0.7); with a longer time the program can be frozen while it waits (`kill -STOP`,
//! `kill -CONT`). The pattern does not go through the lane map: the first channel captured
//! carries the pattern's bit 0, whatever input it is, while a trigger looks at the inputs' bits.
//! It exits with a failure when a capture was not as it must be.

mod common;

use std::collections::BTreeSet;
use std::process::ExitCode;
use std::time::Duration;

use logica_core::Sample;
use logica_core::store::Level;
use logica_device::{
    CaptureConfig, CaptureMode, Device, StopSignal, Trigger, TriggerCondition, TriggerKind, TriggerLevel,
    VirtualDriver,
};
use logica_fnirsi_dla::FnirsiDlaEngineDriver;
use logica_fnirsi_dla::find;
use logica_fnirsi_dla_protocol::design::fast_release;
use logica_fnirsi_dla_protocol::packed::stream_pattern;
use logica_fnirsi_dla_protocol::settings::{Condition, Level as TableLevel, TriggerTable};
use logica_fnirsi_dla_protocol::trigger::Trigger as Reference;

use common::Edges;

/// The samples before the trigger's that the driver keeps.
const KEPT_BEFORE: u64 = 32;
/// A trigger is one the pattern fires within this many samples.
const FIRES_WITHIN: u64 = 300_000;
const WRONG_AT_MOST: u32 = 12;

struct Rng(u64);

impl Rng {
    fn below(&mut self, most: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 16) % most
    }

    /// A number below `most`, as an input or a count.
    #[allow(clippy::cast_possible_truncation)]
    fn small(&mut self, most: u64) -> u32 {
        self.below(most) as u32
    }
}

fn level(conditions: Vec<(u32, TriggerKind)>, count: u32) -> TriggerLevel {
    TriggerLevel {
        conditions: conditions
            .into_iter()
            .map(|(channel, kind)| TriggerCondition { channel, kind })
            .collect(),
        count: u8::try_from(count).unwrap_or(u8::MAX),
        continuous: false,
    }
}

/// The table the reference takes for the engine's levels.
fn table(levels: &[TriggerLevel]) -> TriggerTable {
    let levels = levels.iter().map(|level| {
        let mut inputs = [Condition::Off; 32];
        for condition in &level.conditions {
            inputs[condition.channel as usize] = match condition.kind {
                TriggerKind::Low => Condition::Low,
                TriggerKind::High => Condition::High,
                TriggerKind::Rising => Condition::Rising,
                TriggerKind::Falling => Condition::Falling,
                TriggerKind::Change => Condition::Change,
            };
        }
        TableLevel { inputs, count: level.count }
    });
    TriggerTable { levels: levels.collect(), nonce: 1 }
}

/// How `channels` are captured at `rate_hz`: the sample times before the trigger's that the
/// design holds, and the sample times in one of its words.
fn window(channels: usize, rate_hz: u64) -> (u64, u64) {
    let width = [4, 8, 16, 32].into_iter().find(|&width| width >= channels as u64).unwrap_or(32);
    let folded = if rate_hz == 1_000_000_000 && channels <= 2 { 4 / channels as u64 } else { 1 };
    let word = 32 / width * folded;
    let before = fast_release(true, true).features.trigger.map_or(0, |caps| u64::from(caps.words_before));
    (before * word, word)
}

/// The sample `table` fires on in the pattern, looking from where the design begins to: the first
/// of the samples kept before the window's end (designs after the DLA firmware 0.1.1).
fn fires_at(levels: &[TriggerLevel], from: u64) -> Option<u64> {
    let from = from.saturating_sub(KEPT_BEFORE);
    Reference::find(&table(levels), from, (0..FIRES_WITHIN).map(stream_pattern)).ok().flatten()
}

/// The pattern's sample that a capture of `samples` begins with when its trigger fires on sample
/// `at`, and where in the capture the mark is. `from` and `word` are what [`window`] says.
///
/// From the window's end on, up to [`KEPT_BEFORE`] samples come before the trigger's. Before it
/// the capture has fewer words: it begins at the trigger's place in a word, and the mark is that
/// much sooner. In a very short capture that beginning can lie behind the trigger's sample; the
/// driver then begins with the trigger's sample (#510), so that it is never missing.
fn begins(at: u64, from: u64, word: u64, samples: u64) -> (u64, u64) {
    let kept = KEPT_BEFORE.min(samples - 1);
    let first = if at < from { (from - kept + at % word).min(at) } else { at - kept };
    (first, at - first)
}

const KINDS: [TriggerKind; 5] =
    [TriggerKind::Low, TriggerKind::High, TriggerKind::Rising, TriggerKind::Falling, TriggerKind::Change];

/// The sorts of trigger, taken in turn; the last is no trigger.
const SORTS: [&str; 13] = [
    "low",
    "high",
    "rising",
    "falling",
    "any edge",
    "two on a level",
    "count",
    "place in a word",
    "chain of 3",
    "chain of 16",
    "16 in a row",
    "not captured",
    "none",
];

/// A trigger of this sort on the lower inputs, whose levels change often enough in the pattern.
/// `place` walks the places the trigger's sample can have in a word.
fn some_trigger(rng: &mut Rng, sort: &str, channels: &[u32], place: u64) -> Vec<TriggerLevel> {
    let one = |rng: &mut Rng, inputs| (rng.small(inputs), KINDS[rng.small(5) as usize]);
    let single = |kind, rng: &mut Rng| vec![level(vec![(rng.small(14), kind)], 1)];
    match sort {
        "low" => single(TriggerKind::Low, rng),
        "high" => single(TriggerKind::High, rng),
        "rising" => single(TriggerKind::Rising, rng),
        "falling" => single(TriggerKind::Falling, rng),
        "any edge" => single(TriggerKind::Change, rng),
        "two on a level" => {
            let first = one(rng, 14);
            let mut second = one(rng, 14);
            while second.0 == first.0 {
                second = one(rng, 14);
            }
            vec![level(vec![first, second], 1)]
        }
        "count" => {
            let count = if rng.below(4) == 0 { 255 } else { 2 + rng.small(254) };
            vec![level(vec![one(rng, 11)], count)]
        }
        "place in a word" => {
            let mut conditions: Vec<_> = (0..5)
                .map(|bit| (bit, if place >> bit & 1 == 1 { TriggerKind::High } else { TriggerKind::Low }))
                .collect();
            conditions.push((10, TriggerKind::High));
            vec![level(conditions, 1 + rng.small(9))]
        }
        "chain of 3" => (0..3).map(|_| level(vec![one(rng, 13)], 1 + rng.small(5))).collect(),
        "chain of 16" => (0..16).map(|_| level(vec![one(rng, 11)], 1 + rng.small(3))).collect(),
        // a level on each of 16 samples in a row
        "16 in a row" => std::iter::once(level(vec![(10, TriggerKind::Rising)], 1))
            .chain((1..16).map(|at| {
                let turn = if at % 2 == 1 { TriggerKind::Rising } else { TriggerKind::Falling };
                let kind = if rng.below(2) == 0 { TriggerKind::Change } else { turn };
                level(vec![(0, kind)], 1)
            }))
            .collect(),
        "not captured" => loop {
            let condition = one(rng, 14);
            if !channels.contains(&condition.0) {
                return vec![level(vec![condition], 1 + rng.small(3))];
            }
        },
        _ => Vec::new(),
    }
}

/// Each of the `wanted` samples of the capture that began at the pattern's sample `first`:
/// the first that is not what the pattern holds. The pattern build puts bit 0 on the first lane,
/// so a channel is compared by its place among those captured, not by its number.
fn first_wrong(sink: &Edges, channels: &[u32], first: u64, wanted: u64) -> Option<(u32, Sample)> {
    channels.iter().enumerate().find_map(|(slot, &channel)| {
        let mut high = sink.initial.get(slot) == Some(&Level::High);
        let mut edges = sink.edges[slot].iter().peekable();
        (0..wanted)
            .find(|at| {
                if edges.next_if_eq(&at).is_some() {
                    high = !high;
                }
                high != (stream_pattern(first + at) >> slot & 1 == 1)
            })
            .map(|at| (channel, at))
    })
}

/// One capture, and what is wrong with it. A trigger of no levels is no trigger.
fn capture(
    device: &mut dyn Device,
    channels: &[u32],
    rate_hz: u64,
    samples: u64,
    levels: &[TriggerLevel],
    stop_after: Option<Duration>,
) -> Result<(), String> {
    let trigger = (!levels.is_empty()).then(|| Trigger { levels: levels.to_vec(), position_percent: None });
    let (from, word) = window(channels.len(), rate_hz);
    let fires = trigger.as_ref().and_then(|_| fires_at(levels, from));
    #[allow(clippy::cast_precision_loss)]
    let config = CaptureConfig {
        channels: channels.to_vec(),
        sample_rate_hz: rate_hz as f64,
        samples,
        mode: CaptureMode::Stream,
        threshold_volts: None,
        trigger,
    };
    device.configure(&config).map_err(|error| error.0)?;
    let stop = StopSignal::new();
    if let Some(after) = stop_after {
        let stop = stop.clone();
        std::thread::spawn(move || {
            std::thread::sleep(after);
            stop.stop();
        });
    }
    let mut sink = Edges::keeping(samples);
    let outcome = device.run(&mut sink, &stop).map_err(|error| error.0)?;
    let notes: Vec<&String> =
        sink.notes.iter().filter(|note| !note.starts_with("The capture ended at the")).collect();
    // a stop means the trigger is one that never comes
    if stop_after.is_some() {
        let right = outcome.samples == 0 && outcome.stopped && sink.trigger.is_none() && sink.end == 0;
        return if right && notes.iter().any(|note| note.contains("did not fire")) {
            Ok(())
        } else {
            Err(format!("{} samples, trigger at {:?}, notes {notes:?}", outcome.samples, sink.trigger))
        };
    }
    let (first, place) = match fires {
        Some(at) => begins(at, from, word, samples),
        None => (0, 0),
    };
    let place = (!levels.is_empty()).then_some(place);
    let wrong = if sink.initial.len() == channels.len() {
        first_wrong(&sink, channels, first, samples)
    } else {
        None
    };
    if outcome.samples == samples
        && !outcome.stopped
        && sink.end == samples
        && sink.trigger == place
        && wrong.is_none()
        && notes.is_empty()
    {
        return Ok(());
    }
    Err(format!(
        "{} of {samples} samples, stopped {}, trigger at {:?} for {place:?} (the pattern's sample {fires:?}), first wrong (channel, sample) {wrong:?}, notes {notes:?}",
        outcome.samples, outcome.stopped, sink.trigger
    ))
}

fn open() -> Result<Box<dyn Device>, String> {
    find::only().map_err(|error| error.0)?;
    let driver = FnirsiDlaEngineDriver;
    let listed = driver.enumerate();
    let info = listed.first().ok_or("No FNIRSI DLA is connected.")?;
    let device = driver.open(&info.id).map_err(|error| error.0)?;
    if device.capabilities().trigger_levels < 16 {
        return Err("The design reports no 16-level trigger: load the release pattern build.".into());
    }
    Ok(device)
}

/// Triggers that never come: low on input 10 with high on input 0, which the pattern never is,
/// alone and after 2 and 15 levels that do come.
fn never(channels: u32, rate_hz: u64, wait: Duration) -> Result<bool, String> {
    let mut device = open()?;
    let channels: Vec<u32> = (0..channels).collect();
    let absent = level(vec![(10, TriggerKind::Low), (0, TriggerKind::High)], 1);
    let comes = level(vec![(10, TriggerKind::Rising)], 1);
    let mut right = true;
    for before in [0, 2, 15] {
        let mut levels = vec![comes.clone(); before];
        levels.push(absent.clone());
        println!("Waiting for {} levels.", before + 1);
        let waited = capture(device.as_mut(), &channels, rate_hz, 20_000, &levels, Some(wait));
        // the captures that follow are as ever
        let next = capture(device.as_mut(), &channels, rate_hz, 20_000, std::slice::from_ref(&comes), None);
        let plain = capture(device.as_mut(), &channels, rate_hz, 20_000, &[], None);
        right &= waited.is_ok() && next.is_ok() && plain.is_ok();
        println!(
            "{} levels: waiting {waited:?}, then with a trigger {next:?}, without {plain:?}",
            before + 1
        );
    }
    device.close();
    Ok(right)
}

fn random(channels: u32, rate_hz: u64, seconds: u64, seed: u64) -> Result<bool, String> {
    let mut device = open()?;
    let mut rng = Rng(seed.max(1));
    let (from, word) = window(channels as usize, rate_hz);
    let (mut taken, mut wrong, mut place, mut places) = (0u64, 0, 0, BTreeSet::new());
    let started = std::time::Instant::now();
    let mut at = 0;
    while started.elapsed() < Duration::from_secs(seconds) && wrong < WRONG_AT_MOST {
        let sort = SORTS[at % SORTS.len()];
        at += 1;
        if sort == "not captured" && channels >= 14 {
            continue;
        }
        // the first inputs, or any of the lower 14
        let inputs: Vec<u32> = if channels >= 14 || rng.below(2) == 0 {
            (0..channels).collect()
        } else {
            let mut some = BTreeSet::new();
            while some.len() < channels as usize {
                some.insert(rng.small(14));
            }
            some.into_iter().collect()
        };
        let levels = if sort == "none" {
            Vec::new()
        } else {
            // one that never comes is `never`'s test
            let (levels, fired) = loop {
                let levels = some_trigger(&mut rng, sort, &inputs, place);
                if let Some(fired) = fires_at(&levels, from) {
                    break (levels, fired);
                }
            };
            places.insert(fired % word);
            levels
        };
        if sort == "place in a word" {
            place = (place + 1) % 32;
        }
        // mostly middling lengths, some shorter than what is kept before the trigger and some long
        let samples = match at % 16 {
            5 => 10 + rng.below(90),
            9 => 1_000_000.min(rate_hz / 20),
            _ => 5_000 + rng.below(20_000),
        };
        taken += 1;
        if let Err(why) = capture(device.as_mut(), &inputs, rate_hz, samples, &levels, None) {
            wrong += 1;
            println!("Capture {at}, {sort}, inputs {inputs:?}, trigger {levels:?}: {why}");
        }
    }
    device.close();
    println!(
        "{taken} captures, {wrong} wrong, the trigger at {} of the {word} places in a word.",
        places.len()
    );
    Ok(wrong == 0 && taken > 0)
}

fn main() -> ExitCode {
    let words: Vec<String> = std::env::args().skip(1).collect();
    let quiet = words.first().is_some_and(|word| word == "never");
    let words = &words[usize::from(quiet)..];
    let channels = words.first().and_then(|word| word.parse::<u32>().ok());
    let rate = words.get(1).and_then(|word| word.parse::<f64>().ok());
    let (Some(channels @ 1..=32), Some(rate)) = (channels, rate) else {
        println!("Usage: dla_trigger [never] <channels 1 to 32> <MS/s> [seconds] [seed]");
        return ExitCode::FAILURE;
    };
    let number =
        |at: usize, default: u64| words.get(at).and_then(|word| word.parse().ok()).unwrap_or(default);
    // the rates are whole numbers of hertz
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let rate_hz = (rate * 1e6).round() as u64;
    let right = if quiet {
        let wait = words.get(2).and_then(|word| word.parse::<f64>().ok()).unwrap_or(0.7);
        let Ok(wait) = Duration::try_from_secs_f64(wait) else {
            println!("The seconds to wait are a number of 0 or more.");
            return ExitCode::FAILURE;
        };
        never(channels, rate_hz, wait)
    } else {
        random(channels, rate_hz, number(2, 60), number(3, 88_172_645_463_325_252))
    };
    // the driver puts these right without a word, so a count of 0 wrong does not show them
    let tally = logica_fnirsi_dla::tally::so_far();
    println!(
        "Trigger tables sent again after a stop: {}; frames the design counted as refused: {}.",
        tally.tables_again, tally.refused_frames
    );
    match right {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(error) => {
            println!("{error}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use logica_core::capture::ChannelInfo;
    use logica_device::{Block, BlockSink};

    #[test]
    fn every_sort_of_trigger_is_one_the_reference_takes() {
        let mut rng = Rng(1);
        for (at, sort) in SORTS.iter().enumerate().take(SORTS.len() - 1) {
            let levels = some_trigger(&mut rng, sort, &[0, 1], at as u64);
            assert!(!levels.is_empty() && levels.len() <= 16, "{sort}");
            Reference::new(&table(&levels), 0).unwrap();
        }
    }

    #[test]
    fn a_capture_is_held_against_the_pattern_sample_by_sample() {
        let info =
            ChannelInfo { index: 0, name: String::new(), colour: None, enabled: true, threshold_volts: None };
        let mut sink = Edges::keeping(100);
        sink.begin(&[info], &[Level::Low], 1e6).unwrap();
        // the pattern stands at zero from 0 to 1023 and counts from 1024
        let edges: Vec<Sample> = (25..74).collect();
        sink.block(Block::Transitions { slot: 0, edges: &edges }).unwrap();
        assert_eq!(first_wrong(&sink, &[0], 1_000, 74), None);
        assert_eq!(first_wrong(&sink, &[0], 1_000, 75), Some((0, 74)), "a lost edge");
        assert_eq!(first_wrong(&sink, &[5], 1_000, 74), None, "the only lane, whatever its input");
        assert_eq!(window(1, 1_000_000_000), (8_000, 32));
        assert_eq!(window(32, 50_000_000), (250, 1));
    }

    #[test]
    fn a_short_capture_with_an_early_trigger_begins_with_its_sample() {
        // one channel at 1 GS/s: the window ends at 8,000 and a word holds 32 samples
        let one = |at, samples| begins(at, 8_000, 32, samples);
        // captures seen on a DLA-32 Plus: the beginning would be 7,988, 7,980 and 7,978
        assert_eq!(one(7_968, 13), (7_968, 0));
        assert_eq!(one(7_976, 29), (7_976, 0));
        assert_eq!(one(7_976, 31), (7_976, 0));
        assert_eq!(one(7_999, 1), (7_999, 0), "nothing before the trigger");
        // long enough: the beginning is not behind the trigger's sample
        assert_eq!(one(7_976, 33), (7_976, 0));
        assert_eq!(one(7_999, 20), (7_999, 0));
        // from the window's end on the samples before the trigger are there
        assert_eq!(one(8_000, 13), (7_988, 12));
        assert_eq!(one(8_000, 1_000), (7_968, 32));
        // 32 channels: a word holds one sample
        let all = |at, samples| begins(at, 250, 1, samples);
        assert_eq!(all(240, 5), (240, 0));
        assert_eq!(all(248, 5), (246, 2));
        assert_eq!(all(240, 1_000), (218, 22));
        assert_eq!(all(250, 1_000), (218, 32));
    }

    #[test]
    fn channels_that_are_not_the_first_are_compared_by_their_place() {
        let infos = [5, 9].map(|index| ChannelInfo {
            index,
            name: String::new(),
            colour: None,
            enabled: true,
            threshold_volts: None,
        });
        let mut sink = Edges::keeping(100);
        sink.begin(&infos, &[Level::Low; 2], 1e6).unwrap();
        // from the pattern's sample 1,000: bit 0 changes at each count from 1,025, bit 1 at every
        // second one from 1,026
        let first: Vec<Sample> = (25..100).collect();
        let second: Vec<Sample> = (26..100).step_by(2).collect();
        sink.block(Block::Transitions { slot: 0, edges: &first }).unwrap();
        sink.block(Block::Transitions { slot: 1, edges: &second }).unwrap();
        assert_eq!(first_wrong(&sink, &[5, 9], 1_000, 100), None);
        assert_eq!(first_wrong(&sink, &[9, 5], 1_000, 100), None, "the numbers do not matter");
        // a lane in the other's place is an error
        sink.edges.swap(0, 1);
        assert_eq!(first_wrong(&sink, &[5, 9], 1_000, 100), Some((5, 25)));
    }
}
