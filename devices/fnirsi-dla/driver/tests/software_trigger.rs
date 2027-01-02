//! A trigger that Logica looks for fires on the same sample as the analyser's own (#508). Random
//! trigger tables on random signals go two ways: sample by sample through the reference that the
//! FPGA design is tested against (`protocol/src/trigger.rs`), and through the packer, the driver
//! and the capture store into `logica_core::trigger::Search`, in every stream mode.
//!
//! The two differ on purpose in what they look at, and the cases keep to what both can see: the
//! tables ask only for captured inputs, and both begin at the same sample.
//!
//! `LOGICA_TRIGGER_CASES` (default 2,000) is the number of cases in each mode, `LOGICA_TRIGGER_SEED`
//! the seed of the first.

#![allow(clippy::cast_possible_truncation)]

use logica_core::Sample;
use logica_core::capture::{ChannelInfo, Note};
use logica_core::lacap::StoreTarget;
use logica_core::store::Level;
use logica_core::trigger::{self, Kind, Rule, Search, Step};
use logica_device::{Block, BlockSink, DeviceError, StoreSink};
use logica_fnirsi_dla::capture::{Feeder, Intake, stages};
use logica_fnirsi_dla_protocol::packed::{Encoder, StartRule, Width, WordEncoder, block_to_bytes};
use logica_fnirsi_dla_protocol::settings::{Condition, Level as TableLevel, TriggerTable};
use logica_fnirsi_dla_protocol::trigger::Trigger;

/// Channels, lanes of a sample on the wire, and the sample times in it (folded above 1).
const MODES: [(u32, Width, u32); 6] = [
    (1, Width::W4, 4),
    (2, Width::W4, 2),
    (4, Width::W4, 1),
    (8, Width::W8, 1),
    (16, Width::W16, 1),
    (32, Width::W32, 1),
];

/// The words the design holds before it looks.
const HELD_WORDS: u64 = 250;
/// How many sample times before the end of those words a design begins to look. 0 is the design of
/// firmware 0.1.0, the rule modelled here. The one of #498 (for 0.2.0) begins at the first of the
/// 32 samples kept before the trigger: add 32 when it is in.
const LOOKS_BACK: [u64; 1] = [0];

const CONDITIONS: [(Condition, Kind); 5] = [
    (Condition::Low, Kind::Low),
    (Condition::High, Kind::High),
    (Condition::Rising, Kind::Rising),
    (Condition::Falling, Kind::Falling),
    (Condition::Change, Kind::Change),
];

/// SplitMix64.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

fn number(key: &str, default: u64) -> u64 {
    std::env::var(key).ok().and_then(|text| text.parse().ok()).unwrap_or(default)
}

/// A store that is searched after every delivery, as a capture does it.
struct Looking {
    store: StoreSink,
    search: Search,
    fired: Option<Sample>,
}

impl BlockSink for Looking {
    fn begin(&mut self, channels: &[ChannelInfo], initial: &[Level], rate: f64) -> Result<(), DeviceError> {
        self.store.begin(channels, initial, rate)
    }
    fn block(&mut self, block: Block<'_>) -> Result<(), DeviceError> {
        let whole = matches!(block, Block::Advance { .. });
        self.store.block(block)?;
        if whole && let Some(at) = self.search.look(self.store.store().unwrap()).unwrap() {
            assert_eq!(self.fired.replace(at), None, "it fires once");
        }
        Ok(())
    }
    fn note(&mut self, note: Note) {
        self.store.note(note);
    }
}

/// `count` sample times of the 32 inputs. The captured ones change now and then, mostly those in
/// `used`, the others at every sample time.
fn signal(rng: &mut Rng, inputs: &[usize], used: &[usize], count: u64) -> Vec<u32> {
    let captured = inputs.iter().fold(0u32, |all, input| all | 1 << input);
    let often = [1, 2, 9, 60, 700][rng.below(5) as usize];
    let together = rng.below(3) == 0;
    let mut value = rng.next() as u32;
    (0..count)
        .map(|_| {
            if rng.below(often) == 0 {
                let of = if rng.below(4) == 0 { inputs } else { used };
                value ^=
                    if together { rng.next() as u32 } else { 1 << of[rng.below(of.len() as u64) as usize] };
            }
            value & captured | rng.next() as u32 & !captured
        })
        .collect()
}

/// A table on inputs of `used`, and the same as a rule on the channels in the order of `inputs`.
fn table(rng: &mut Rng, inputs: &[usize], used: &[usize]) -> (TriggerTable, Rule) {
    let most = if rng.below(8) == 0 { 16 } else { 3 };
    let (mut levels, mut steps) = (Vec::new(), Vec::new());
    for _ in 0..=rng.below(most) {
        let some = 1 + rng.below(3);
        let count = match rng.below(8) {
            0 => 1 + rng.below(255),
            1 | 2 => 1 + rng.below(9),
            _ => 1,
        } as u8;
        let mut level = TableLevel { inputs: [Condition::Off; 32], count };
        let mut conditions = Vec::new();
        for (slot, &input) in inputs.iter().enumerate() {
            if used.contains(&input) && rng.below(used.len() as u64) < some {
                let (condition, kind) = CONDITIONS[rng.below(5) as usize];
                level.inputs[input] = condition;
                conditions.push(trigger::Condition { slot, kind });
            }
        }
        levels.push(level);
        steps.push(Step::Inputs { conditions, count });
    }
    (TriggerTable { levels, nonce: 1 }, Rule::new(steps).unwrap())
}

/// The captured inputs of `samples` as the design packs them: lane `i` is the i-th input, and a
/// folded sample has several sample times, the first in the lowest lanes.
fn packed(rng: &mut Rng, samples: &[u32], inputs: &[usize], width: Width, times: u32) -> Vec<u8> {
    let lanes = |sample: u32| {
        inputs.iter().enumerate().fold(0, |all, (lane, input)| all | (sample >> input & 1) << lane)
    };
    let join = |values: &[u32], bits: u32| {
        values.iter().enumerate().fold(0, |all, (at, value)| all | value << (bits * at as u32))
    };
    let values: Vec<u32> = samples
        .chunks(times as usize)
        .map(|times| join(&times.iter().map(|&s| lanes(s)).collect::<Vec<_>>(), inputs.len() as u32))
        .collect();
    let mut bytes = Vec::new();
    let mut out = |block: &_| bytes.extend_from_slice(&block_to_bytes(block));
    if rng.below(2) == 0 {
        let mut encoder = Encoder::new(width);
        values.iter().for_each(|&value| encoder.push(value, &mut out));
        encoder.finish(&mut out);
    } else {
        // the packer as the FPGA has it, a word at a time
        let mut encoder = WordEncoder::new(width, [40, 1000, u64::MAX][rng.below(3) as usize]);
        for (clock, word) in values.chunks((32 / width.bits()) as usize).enumerate() {
            encoder.push(join(word, width.bits()), clock as u64, &mut out);
        }
        encoder.finish(&mut out);
    }
    bytes
}

/// What the software search finds in `bytes`, and how many steps it completed.
fn software(
    rng: &mut Rng,
    bytes: &[u8],
    (channels, width, times): (u32, Width, u32),
    search: Search,
) -> (Option<Sample>, usize, Sample) {
    let info = |index| ChannelInfo {
        index,
        name: format!("CH{index}"),
        colour: None,
        enabled: true,
        threshold_volts: None,
    };
    let feeder = Feeder::new((0..channels).collect(), (0..channels).map(info).collect(), 1e9, u64::MAX >> 12)
        .folded(times);
    let mut sink = Looking { store: StoreSink::new(StoreTarget::memory()), search, fired: None };
    let piece = [500, 4096, 70_000][rng.below(3) as usize];
    if rng.below(4) == 0 {
        // with the driver's threads
        let ((), outcome) = stages::run(width, StartRule::FromZero, feeder, &mut sink, |feed| {
            bytes.chunks(piece).for_each(|piece| assert!(feed.push(piece)));
        });
        assert!(outcome.error.is_none());
    } else {
        let mut intake = Intake::new(width, StartRule::FromZero, feeder);
        bytes.chunks(piece).for_each(|piece| {
            intake.push(piece, &mut sink).unwrap();
        });
    }
    let samples = sink.store.store().unwrap().sample_count();
    (sink.fired, sink.search.progress().completed, samples)
}

#[test]
fn the_software_trigger_fires_on_the_sample_the_analysers_rule_gives() {
    let (cases, seed) = (number("LOGICA_TRIGGER_CASES", 2000), number("LOGICA_TRIGGER_SEED", 1));
    for mode @ (channels, width, times) in MODES {
        let a_word = u64::from(32 / width.bits() * times);
        let mut fired = 0;
        for seed in seed..seed + cases {
            let mut rng = Rng(seed << 8 | u64::from(channels));
            let mut inputs: Vec<usize> = (0..32).collect();
            while inputs.len() > channels as usize {
                inputs.remove(rng.below(inputs.len() as u64) as usize);
            }
            let held = HELD_WORDS * a_word;
            // where a design begins, at the capture's first sample as Logica does, or anywhere
            let from = match rng.below(4) {
                0 => 0,
                1 => rng.below(held),
                _ => held - LOOKS_BACK[rng.below(LOOKS_BACK.len() as u64) as usize],
            };
            let count = ((from + rng.below(6000)) / a_word + 1) * a_word;
            // a few inputs carry the conditions and most changes, so that tables do fire
            let used: Vec<usize> = (0..4).map(|_| inputs[rng.below(inputs.len() as u64) as usize]).collect();
            let samples = signal(&mut rng, &inputs, &used, count);
            let (table, rule) = table(&mut rng, &inputs, &used);

            let mut reference = Trigger::new(&table, from).unwrap();
            samples.iter().any(|&sample| reference.push(sample));

            let bytes = packed(&mut rng, &samples, &inputs, width, times);
            let (at, completed, arrived) = software(&mut rng, &bytes, mode, Search::new(rule, from));
            let what = format!("{channels} channels, seed {seed}: {table:?} from {from} of {count}");
            assert_eq!(arrived, count, "{what}");
            assert_eq!((at, completed), (reference.fired(), reference.completed()), "{what}");
            fired += u32::from(at.is_some());
        }
        println!("{channels} channels: {cases} cases, {fired} fired");
        assert!(cases < 100 || (cases / 5..cases).contains(&u64::from(fired)), "{fired} of {cases} fired");
    }
}
