//! Loops with many drops, sample by sample: what the analyser would sample is packed by the
//! reference encoder, goes through the driver's intake and is judged. Next to the checker a second
//! sink compares every level the driver gives with the samples that went in.

use std::collections::VecDeque;

use logica_core::capture::{ChannelInfo, Note};
use logica_core::store::Level;
use logica_device::{Block, BlockSink, DeviceError};
use logica_fnirsi_dla::capture::{Feeder, Intake};
use logica_fnirsi_dla_protocol::packed::{Encoder, StartRule, Width, block_to_bytes};

use super::super::Sink;
use super::super::check::{Checker, Reported, Verdict, port_of};
use super::super::pattern::{Kind, LOOP_STEPS};
use super::{ALL, World, faults, text};

/// xorshift64: the same captures in every run.
struct Dice(u64);

impl Dice {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn within(&mut self, (from, to): (u64, u64)) -> u64 {
        from + self.next() % (to - from)
    }
}

/// The analyser's samples of a loop, one after the other.
struct Sampler<'a> {
    world: &'a World,
    words: Vec<u32>,
    ports: [(u32, u64, u64); 3],
}

impl<'a> Sampler<'a> {
    fn new(world: &'a World) -> Self {
        let words = (0..LOOP_STEPS).map(|k| world.pattern.word(k)).collect();
        let mask = |port| (0..32).filter(|&n| port_of(n) == port).fold(0, |mask, n| mask | 1u32 << n);
        let mut sampler = Self { world, words, ports: [0, 1, 2].map(|port| (mask(port), 0, 0)) };
        for port in 0..3 {
            sampler.ports[port].2 = sampler.changes_at(port, 0);
        }
        sampler
    }

    /// The first sample that sees step `k` on a port; one step in a hundred comes late there.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    fn changes_at(&self, port: usize, k: u64) -> u64 {
        let late = (k * 3 + port as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15) >> 32;
        let late = if late.is_multiple_of(100) { self.world.late } else { 0.0 };
        let at = (super::SKEW[port] * self.world.skew + late) * self.world.rate_hz;
        (self.world.time(k) + at).ceil() as u64
    }

    #[allow(clippy::cast_possible_truncation)]
    fn at(&mut self, sample: u64) -> u32 {
        let mut levels = 0;
        for port in 0..3 {
            while self.ports[port].2 <= sample {
                self.ports[port].1 += 1;
                self.ports[port].2 = self.changes_at(port, self.ports[port].1);
            }
            let (mask, next, _) = self.ports[port];
            if next > 0 {
                levels |= self.words[((next - 1) % LOOP_STEPS) as usize] & mask;
            }
        }
        levels
    }
}

/// Hands on to the checker, and holds every edge against those of the samples that went in.
struct Both {
    sink: Sink,
    due: Vec<VecDeque<u64>>,
    levels: Vec<bool>,
}

impl Both {
    fn seen(&mut self, slot: usize, at: u64) {
        assert_eq!(self.due[slot].pop_front(), Some(at), "an edge of IN{slot}");
    }
}

impl BlockSink for Both {
    fn begin(&mut self, channels: &[ChannelInfo], initial: &[Level], rate: f64) -> Result<(), DeviceError> {
        self.levels = initial.iter().map(|&level| level == Level::High).collect();
        self.sink.begin(channels, initial, rate)
    }
    fn block(&mut self, block: Block<'_>) -> Result<(), DeviceError> {
        match &block {
            Block::Transitions { slot, edges } => {
                for &at in *edges {
                    self.seen(*slot, at);
                    self.levels[*slot] ^= true;
                }
            }
            Block::Bits { slot, start, words, count } => {
                for at in 0..*count {
                    let high = words[usize::try_from(at / 64).unwrap()] >> (at % 64) & 1 == 1;
                    if high != self.levels[*slot] {
                        self.seen(*slot, start + at);
                        self.levels[*slot] = high;
                    }
                }
            }
            Block::Advance { end } => {
                assert!(self.due.iter().all(|due| due.front().is_none_or(|at| at >= end)), "an edge is gone");
            }
            Block::Packed { .. } => unreachable!(),
        }
        self.sink.block(block)
    }
    fn note(&mut self, note: Note) {
        self.sink.note(note);
    }
}

/// How the drops of a run lie.
struct Drops {
    count: u32,
    /// The samples from one drop to the next, and those of a drop.
    apart: (u64, u64),
    long: (u64, u64),
    /// A drop begins this many samples after a block ended, as when the ring before the packer is full.
    ring: Option<u64>,
    /// After this many drops, samples that are gone beyond those the analyser counts.
    gone: Option<(u32, u64)>,
}

impl Drops {
    /// At any place in a step, and of any length, many shorter than a step.
    const ANY: Self = Self { count: 20_000, apart: (60, 300), long: (1, 800), ring: None, gone: None };
}

/// Where a sample lies: in which stretch between two drops, how many after its start and how many
/// before its end.
struct Place {
    stretch: u32,
    after: u64,
    before: u64,
}

/// Runs a loop with `drops` through the driver. `fault` may change a sample before it is packed.
fn run(
    world: &World,
    channels: u32,
    drops: &Drops,
    mut fault: impl FnMut(&Place, &mut u32),
) -> (Checker, Verdict, Reported) {
    let infos = (0..channels)
        .map(|index| ChannelInfo {
            index,
            name: String::new(),
            colour: None,
            enabled: true,
            threshold_volts: None,
        })
        .collect();
    let feeder = Feeder::new((0..channels).collect(), infos, world.rate_hz, u64::MAX);
    let width = match channels {
        4 => Width::W4,
        8 => Width::W8,
        16 => Width::W16,
        _ => Width::W32,
    };
    let mut intake = Intake::new(width, StartRule::FromZero, feeder);
    let sink = Sink { checker: world.checker(), channels: Vec::new(), reported: Reported::default() };
    let mut both =
        Both { sink, due: vec![VecDeque::new(); channels as usize], levels: vec![false; channels as usize] };
    let (mut sampler, mut encoder, mut dice) = (Sampler::new(world), Encoder::new(width), Dice(77));
    let (mut at, mut gone, mut held, mut bytes) = (0, 0, 0u32, Vec::new());
    let mut truth = Reported::default();
    for stretch in 0..=drops.count {
        // the pattern is found and the clocks are measured before the first drop
        let mut left = if stretch == 0 { 200_000 } else { dice.within(drops.apart) };
        let mut waits = drops.ring;
        let mut after = 0;
        while left > 0 {
            left -= 1;
            let mut sample = sampler.at(at + gone) & width.mask();
            fault(&Place { stretch, after, before: left }, &mut sample);
            let mut changed = sample ^ held;
            while changed != 0 {
                both.due[changed.trailing_zeros() as usize].push_back(at);
                changed &= changed - 1;
            }
            held = sample;
            let had = bytes.len();
            encoder.push(sample, &mut |block| bytes.extend_from_slice(&block_to_bytes(block)));
            if left == 0
                && let Some(ring) = waits
            {
                left = 1;
                if bytes.len() > had {
                    (left, waits) = (ring, None);
                }
            }
            (at, after) = (at + 1, after + 1);
        }
        if stretch < drops.count {
            let long = dice.within(drops.long);
            encoder.drop_samples(long, &mut |block| bytes.extend_from_slice(&block_to_bytes(block)));
            at += long;
            gone += drops.gone.filter(|&(drop, _)| drop == stretch).map_or(0, |(_, samples)| samples);
            truth.places += 1;
            truth.samples += long;
        }
        // pieces of the link's length, whatever the blocks'
        if bytes.len() > 60_000 {
            intake.push(&bytes, &mut both).unwrap();
            bytes.clear();
        }
    }
    encoder.finish(&mut |block| bytes.extend_from_slice(&block_to_bytes(block)));
    intake.push(&bytes, &mut both).unwrap();
    let mut reported = Reported::default();
    if let Some(note) = intake.feeder.drop_note() {
        reported.read(&note);
    }
    assert_eq!(reported, truth);
    assert_eq!(intake.feeder.loss_note(), None);
    let verdict = both.sink.checker.finish(reported);
    (both.sink.checker, verdict, reported)
}

/// The run of 2026-12-25: 32 channels at 50 MS/s, 12 million steps a second, the clocks 9.6 ppm
/// apart, the ports 8 ns apart from the first to the last and single steps 13 ns late.
fn the_night() -> World {
    let mut world = World::new(Kind::Loop, ALL);
    (world.rate_hz, world.pattern.step_hz, world.pattern.seed) = (50e6, 12_000_000, 300);
    (world.drift, world.skew, world.jitter, world.late) = (-9.6e-6, 8.0 / 300.0, 0.0, 13e-9);
    world
}

/// The errors of each input.
fn errors(checker: &Checker) -> Vec<u64> {
    checker.inputs.iter().map(|input| input.wrong + input.misplaced).collect()
}

#[test]
fn a_right_capture_has_no_error_however_many_drops() {
    let quick = |channels, rate_hz, step_hz| {
        let mut world = the_night();
        (world.wired, world.rate_hz, world.pattern.step_hz) = (ALL >> (32 - channels), rate_hz, step_hz);
        world
    };
    let ring =
        |ring| Drops { count: 3_000, apart: (10, 300), long: (1500, 6000), ring: Some(ring), gone: None };
    for (world, channels, drops) in [
        (the_night(), 32, Drops::ANY),
        // in the night's drops the ring filled a fixed time after an edge: between two ports' edges, or not
        (the_night(), 32, ring(1024)),
        (the_night(), 32, ring(1025)),
        (quick(16, 125e6, 24_000_000), 16, Drops::ANY),
        (quick(8, 250e6, 30_000_000), 8, Drops::ANY),
        (quick(4, 500e6, 30_000_000), 4, Drops { long: (1, 4000), ..Drops::ANY }),
    ] {
        let (checker, verdict, reported) = run(&world, channels, &drops, |_, _| {});
        let text = text(&verdict);
        let (wrong, lost, held) = faults(&checker);
        assert_eq!((wrong, lost), (0, 0), "{channels} {:?}:\n{text}", drops.ring);
        assert!(!text.contains("their errors are counted") && !text.contains("not all"), "{text}");
        // what is not seen as held are the drops too short for that, and those are few
        assert!(held + checker.short_places <= reported.places, "{text}");
        assert!(held >= reported.places * 95 / 100, "{text}");
        assert!(drops.ring.is_none() || held == reported.places, "{text}");
        // and of each about a step's samples at its ends
        assert!(reported.samples - checker.held.samples < reported.places * 25, "{text}");
    }
}

#[test]
fn a_wrong_sample_next_to_a_drop_is_an_error_of_its_input() {
    let world = the_night();
    let drops = Drops { count: 2_000, long: (100, 800), ..Drops::ANY };
    type Here = fn(&Place) -> bool;
    let flips: [(&str, u64, Here); 4] = [
        ("the last sample before a drop", 900, |place| place.before == 0),
        ("the first sample after one", 900, |place| place.after == 0),
        ("a step's length after one", 1_900, |place| (4..8).contains(&place.after)),
        ("the levels held over one", 900, |place| place.before < 4),
    ];
    for (what, least, here) in flips {
        let (checker, verdict, _) = run(&world, 32, &drops, |place, sample| {
            if place.stretch > 0 && here(place) {
                *sample ^= 1 << 9;
            }
        });
        let errors = errors(&checker);
        // a wrong sample at an edge of its input only moves the edge, by no more than is allowed
        assert!(verdict.failed && errors[9] >= least, "{what}: {}", errors[9]);
        assert_eq!(errors.iter().sum::<u64>(), errors[9], "{what}:\n{}", text(&verdict));
        assert_eq!((checker.missing.places, checker.doubled.places), (0, 0), "{what}");
    }
}

#[test]
fn an_input_that_stays_wrong_after_a_drop_is_an_error() {
    let drops = Drops { count: 50, apart: (4_000, 5_000), long: (100, 800), ..Drops::ANY };
    // IN20 stays at its held level after the 25th drop, and IN3 comes back upside down
    let (checker, verdict, _) = run(&the_night(), 32, &drops, |place, sample| {
        if place.stretch == 25 {
            *sample = (*sample & !(1 << 20)) ^ (1 << 3);
        }
    });
    let errors = errors(&checker);
    assert!(errors[20] > 300 && errors[3] > 700, "{}", text(&verdict));
    assert_eq!(errors.iter().sum::<u64>(), errors[20] + errors[3], "{}", text(&verdict));
}

#[test]
fn samples_gone_beyond_the_drops_counted_are_missing() {
    for (channels, gone) in [(32, 3), (32, 60), (32, 2_000), (4, 60), (4, 2_000)] {
        let world = World { wired: ALL >> (32 - channels), ..the_night() };
        let drops = Drops {
            count: 40,
            apart: (20_000, 60_000),
            long: (100, 800),
            ring: None,
            gone: Some((20, gone)),
        };
        let (checker, verdict, _) = run(&world, channels, &drops, |_, _| {});
        let found = checker.missing.places + checker.doubled.places;
        assert!(verdict.failed && found == 1, "{channels} {gone}:\n{}", text(&verdict));
    }
}
