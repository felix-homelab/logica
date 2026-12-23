//! The buffer of 16,384 samples the feeder gathers busy blocks in: what the sink gets is what
//! the samples were wherever the buffer fills and is sent, for every width, set of lines and
//! fold, through dropped samples, a capture's end and a start after the stream's.

#![allow(clippy::cast_possible_truncation)]

use super::*;
use logica_fnirsi_dla_protocol::packed::{Start, Taken};

struct Rng(u64);

impl Rng {
    fn below(&mut self, most: u64) -> u64 {
        self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) % most
    }
}

/// A feeder whose capture begins `skip` sample times into the stream.
fn feeder(lines: &[u32], times: u32, wanted: Sample, skip: u64, sink: &mut Recorder) -> Feeder {
    let infos = lines.iter().map(|&line| info(line)).collect();
    let mut feeder =
        Feeder::new(lines.to_vec(), infos, 1e6, wanted).folded(times).skipping(skip).awaiting_start();
    let taken = Taken {
        sequence: 0,
        first: 0,
        samples: 0,
        gap: None,
        last: false,
        trigger: false,
        start: Start::Known(0),
    };
    feeder.start(&taken, sink).unwrap();
    feeder
}

/// Every line's level at every one of the capture's samples, against `truth` (a sample time's
/// bit of each lane).
fn check(sink: &Recorder, lines: &[u32], truth: &[u32], what: &str) {
    for (slot, &line) in lines.iter().enumerate() {
        let mut level = sink.initial[slot] == Level::High;
        let mut edges = sink.edges[slot].iter().peekable();
        for (at, &sample) in truth.iter().enumerate() {
            if edges.next_if_eq(&&(at as u64)).is_some() {
                level = !level;
            }
            assert_eq!(level, sample >> line & 1 == 1, "{what}: line {line} at sample {at}");
        }
    }
}

#[test]
fn a_change_right_after_a_full_buffer_is_kept() {
    // the sample that begins the capture, a buffer of samples that change each time, and then
    // the level the buffer did not end on, for long
    let mut runs: Vec<(u32, u32)> = vec![(0, 0)];
    runs.extend((0..16_384u32).map(|i| ((i + 1) % 2, 0)));
    runs.push((1, 4_999));
    let truth: Vec<u32> = runs
        .iter()
        .flat_map(|&(value, less_one)| std::iter::repeat_n(value, less_one as usize + 1))
        .collect();
    let mut sink = Recorder::default();
    let mut feeder = feeder(&[0], 1, truth.len() as u64, 0, &mut sink);
    feeder.block(0, &runs, &mut sink).unwrap();
    feeder.send(&mut sink).unwrap();
    assert_eq!(sink.end, truth.len() as u64);
    check(&sink, &[0], &truth, "one line");
}

/// Runs of stream samples whose stretches are about as long as the buffer, or fill it exactly
/// with changing samples, between shorter and longer ones.
fn signal(rng: &mut Rng, length: u64, times: u64, mask: u32) -> Vec<(u32, u32)> {
    let buffer = 16_384 / times;
    let mut runs = Vec::new();
    let (mut at, mut value) = (0, 0u32);
    let mut run = |rng: &mut Rng, count: u64, runs: &mut Vec<(u32, u32)>, at: &mut u64| {
        value = (value ^ (rng.below(u64::from(u32::MAX)) as u32 | 1)) & mask;
        runs.push((value, (count - 1) as u32));
        *at += count;
    };
    // first the sample the capture begins with, about one or two buffers of samples that each
    // differ from the one before, and then a level held: the buffer begins empty here, so these
    // end at it, one before it or one after it
    run(rng, 1, &mut runs, &mut at);
    for _ in 0..buffer * (1 + rng.below(2)) - 2 + rng.below(5) {
        run(rng, 1, &mut runs, &mut at);
    }
    let held = 1 + rng.below(buffer);
    run(rng, held, &mut runs, &mut at);
    while at < length {
        match rng.below(4) {
            0 => {
                for _ in 0..buffer - 2 + rng.below(5) {
                    run(rng, 1, &mut runs, &mut at);
                }
            }
            1 => {
                let count = buffer - 2 + rng.below(5);
                run(rng, count, &mut runs, &mut at);
            }
            2 => {
                for _ in 0..rng.below(300) {
                    let count = 1 + rng.below(40);
                    run(rng, count, &mut runs, &mut at);
                }
            }
            _ => {
                let count = 1 + rng.below(3 * buffer);
                run(rng, count, &mut runs, &mut at);
            }
        }
    }
    runs
}

#[test]
fn the_sink_gets_the_samples_wherever_the_buffer_fills_for_every_width_and_fold() {
    let all = |count: u32| (0..count).collect::<Vec<u32>>();
    let shapes: [(Width, u32, Vec<u32>); 12] = [
        (Width::W4, 1, all(4)),
        (Width::W4, 1, vec![1, 3]),
        (Width::W4, 2, all(2)),
        (Width::W4, 2, vec![1]),
        (Width::W4, 4, vec![0]),
        (Width::W8, 1, all(8)),
        (Width::W8, 1, vec![5]),
        (Width::W16, 1, all(16)),
        (Width::W16, 1, vec![0, 3, 7]),
        (Width::W32, 1, all(32)),
        (Width::W32, 1, vec![2, 5]),
        (Width::W32, 1, vec![0, 31]),
    ];
    for (width, times, lines) in shapes {
        for seed in 1..=24 {
            let mut rng = Rng(seed);
            // a run or two longer than asked for, so that some captures end inside it
            let runs = signal(&mut rng, 120_000 / u64::from(times), u64::from(times), width.mask());
            let skip = if rng.below(2) == 0 { 0 } else { u64::from(times) * rng.below(100) };
            let mut sink = Recorder::default();
            let wanted = if rng.below(2) == 0 { MAX_SAMPLES } else { 1 + rng.below(100_000) };
            let mut feeder = feeder(&lines, times, wanted, skip, &mut sink);
            // what each sample time held; dropped ones hold the level before them
            let mut truth = Vec::new();
            let (mut index, mut rest) = (0u64, &runs[..]);
            while !rest.is_empty() {
                let (block, after) = rest.split_at((1 + rng.below(3_000) as usize).min(rest.len()));
                rest = after;
                if truth.len() as u64 > skip && rng.below(8) == 0 {
                    let dropped = 1 + rng.below(3_000);
                    feeder.dropped(index, dropped);
                    index += dropped;
                    let held = *truth.last().unwrap();
                    truth.extend(std::iter::repeat_n(held, (dropped * u64::from(times)) as usize));
                }
                for &(value, less_one) in block {
                    let sample: Vec<u32> = match times {
                        1 => vec![value],
                        _ => fpga_wire::unfold(value, times).collect(),
                    };
                    for _ in 0..=less_one {
                        truth.extend_from_slice(&sample);
                    }
                    index += u64::from(less_one) + 1;
                }
                let first = index - block.iter().map(|&(_, l)| u64::from(l) + 1).sum::<u64>();
                feeder.block(first, block, &mut sink).unwrap();
            }
            feeder.send(&mut sink).unwrap();
            let kept: Vec<u32> = truth.into_iter().skip(skip as usize).take(wanted as usize).collect();
            let what = format!("{width:?} times {times} lines {lines:?} seed {seed} wanted {wanted}");
            assert_eq!(feeder.samples(), kept.len() as u64, "{what}");
            assert_eq!(sink.end, kept.len() as u64, "{what}");
            check(&sink, &lines, &kept, &what);
        }
    }
}
