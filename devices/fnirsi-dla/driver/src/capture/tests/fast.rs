//! A design that reports modes of 4, 8, 16 and 32 lanes: each mode from the start word to the
//! levels the engine is given, every sample checked, with inputs chosen from anywhere.

#![allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]

use super::*;
use crate::design::{Memory, Mode, Report};

fn report() -> Report {
    Report {
        name: "fast".to_string(),
        version: [0, 1, 0],
        base_rate_hz: 1_000_000_000,
        most_divide: fpga_wire::MOST_DIVIDE,
        modes: vec![
            Mode { lanes: 4, needs_memory: true, least_divide: 1, only_top: false, folds: false },
            Mode { lanes: 8, needs_memory: true, least_divide: 2, only_top: false, folds: false },
            Mode { lanes: 16, needs_memory: true, least_divide: 4, only_top: false, folds: false },
            Mode { lanes: 32, needs_memory: false, least_divide: 8, only_top: false, folds: false },
        ],
        packs: Vec::new(),
        inputs: 32,
        any_inputs: true,
        window_words: None,
        memory: Some(Memory { present: true, calibrated: true, mebibytes: 512 }),
        rates_offered: None,
        features: Default::default(),
    }
}

/// The samples of a lane signal: a value that holds for a few samples at a time, so that blocks
/// hold runs and plain samples, from a fixed seed.
fn signal(count: u64, mask: u32) -> Vec<u32> {
    let mut state = 0x9E37_79B9_u32;
    let mut value = 0;
    (0..count)
        .map(|index| {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            if index % 7 == 0 || state.is_multiple_of(5) {
                value = state & mask;
            }
            value
        })
        .collect()
}

/// Which lane each channel is: inputs in order of number, or the inputs as they are in 32 lanes.
fn lane(channels: &[u32], width: Width, channel: u32) -> u32 {
    if width == Width::W32 {
        return channel;
    }
    let mut sorted = channels.to_vec();
    sorted.sort_unstable();
    u32::try_from(sorted.iter().position(|&c| c == channel).unwrap()).unwrap()
}

/// Every sample of every slot is what its lane held.
fn check(sink: &Recorder, channels: &[u32], width: Width, samples: &[u32]) {
    for (slot, &channel) in channels.iter().enumerate() {
        let lane = lane(channels, width, channel);
        for (index, sample) in samples.iter().enumerate() {
            assert_eq!(
                sink.level(slot, index as u64),
                sample >> lane & 1 == 1,
                "channel {channel} (lane {lane}), sample {index}, width {width:?}"
            );
        }
    }
}

/// What a mode is asked for: the width, the rate, and inputs spread over the whole range.
fn modes() -> [(Width, f64, Vec<u32>); 4] {
    [
        (Width::W4, 1e9, vec![31, 2, 17, 9]),
        (Width::W8, 500e6, vec![24, 0, 30, 5, 13, 21]),
        (Width::W16, 250e6, vec![31, 1, 29, 3, 27, 5, 25, 7, 23, 9, 21, 11]),
        (Width::W32, 125e6, (0..32).filter(|channel| channel % 3 != 2).collect()),
    ]
}

#[test]
fn every_mode_a_design_reports_gives_every_sample_on_the_channel_that_was_chosen() {
    for (width, rate, channels) in modes() {
        let samples = signal(9_000, width.mask());
        let mut blocks = Vec::new();
        let mut encoder = Encoder::new(width);
        for &sample in &samples {
            encoder.push(sample, &mut |block| blocks.push(*block));
        }
        encoder.finish(&mut |block| blocks.push(*block));
        let mut bench = Bench::new(MODEL_DLA32, &blocks);
        let mut sink = Recorder::default();
        {
            let mut device = analyser(&mut bench).with_report(report());
            device.configure(&stream_config(channels.clone(), rate, samples.len() as u64)).unwrap();
            let outcome = device.run(&mut sink, &StopSignal::new()).unwrap();
            assert_eq!(outcome.samples, samples.len() as u64, "{width:?}");
        }
        let sent = &bench.fake.chip.sent[0];
        let divide = (1e9 / rate) as u32;
        assert_eq!(sent.1[0], fpga_wire::rate_word(divide, width), "{width:?}: {divide} ns a sample");
        if width == Width::W32 {
            assert_eq!(sent.1.len(), 2, "32 lanes are the inputs as they are: no map");
        } else {
            // the lanes are the inputs in order, then the lowest inputs not asked for
            let mut order = channels.clone();
            order.sort_unstable();
            let spare: Vec<u32> = (0..32)
                .filter(|input| !channels.contains(input))
                .take(width.bits() as usize - channels.len())
                .collect();
            order.extend(spare);
            let order: Vec<u8> = order.iter().map(|&input| input as u8).collect();
            assert_eq!(sent.1[6..], fpga_wire::LaneMap::new(&order).unwrap().words(), "{width:?}");
        }
        check(&sink, &channels, width, &samples);
        assert!(!sink.notes.iter().any(|note| note.contains("dropped") || note.contains("did not come")));
    }
}

#[test]
fn the_fast_builds_that_divide_capture_every_width_at_lower_rates() {
    // what the builds report since version 0.2.0 (gateware/fast, "The rates")
    let report = logica_fnirsi_dla_protocol::design::fast(false, true);
    for (width, rate, channels) in [
        (Width::W4, 200e6, vec![30, 7, 19]),
        (Width::W4, 1e6, vec![0, 1, 2, 3]),
        (Width::W8, 100e6, vec![24, 0, 30, 5, 13, 21]),
        (Width::W16, 50e6, (0..16).map(|channel| channel * 2).collect()),
        (Width::W32, 10e6, (0..32).collect()),
        (Width::W32, 1e6, (0..20).collect()),
        (Width::W8, 40e6, (0..8).collect()),
        (Width::W32, 4e6, (0..32).collect()),
    ] {
        let samples = signal(3_000, width.mask());
        let mut blocks = Vec::new();
        let mut encoder = Encoder::new(width);
        for &sample in &samples {
            encoder.push(sample, &mut |block| blocks.push(*block));
        }
        encoder.finish(&mut |block| blocks.push(*block));
        let mut bench = Bench::new(MODEL_DLA32, &blocks);
        let mut sink = Recorder::default();
        {
            let mut device = analyser(&mut bench).with_report(report.clone());
            device.configure(&stream_config(channels.clone(), rate, samples.len() as u64)).unwrap();
            let outcome = device.run(&mut sink, &StopSignal::new()).unwrap();
            assert_eq!(outcome.samples, samples.len() as u64, "{width:?} at {rate}");
        }
        let sent = &bench.fake.chip.sent[0];
        let divide = (1e9 / rate) as u32;
        assert_eq!(sent.1[0], fpga_wire::rate_word(divide, width), "{width:?}: {divide} ns a sample");
        check(&sink, &channels, width, &samples);
        assert!(!sink.notes.iter().any(|note| note.contains("dropped") || note.contains("did not come")));
    }
    // and nothing over a width's top (packed since version 0.3.0: 32 lanes up to 125 MS/s) or
    // under 1 MS/s is sent
    let mut bench = Bench::new(MODEL_DLA32, &[]);
    {
        let mut device = analyser(&mut bench).with_report(report.clone());
        assert!(device.configure(&stream_config((0..32).collect(), 200e6, 100)).is_err());
        assert!(device.configure(&stream_config(vec![0], 500e3, 100)).is_err());
    }
    assert!(bench.fake.chip.sent.is_empty(), "nothing went to the design");
}

#[test]
fn blocks_the_design_dropped_whole_are_gaps_that_say_where_and_the_levels_are_held() {
    for (width, rate, channels) in modes() {
        // 3,001 samples, 1,000 the design dropped, 3,001 more (a block ends inside the first part)
        let first = signal(3_001, width.mask());
        let second = signal(3_001, width.mask());
        let mut blocks = Vec::new();
        let mut encoder = Encoder::new(width);
        for &sample in &first {
            encoder.push(sample, &mut |block| blocks.push(*block));
        }
        encoder.drop_samples(1_000, &mut |block| blocks.push(*block));
        for &sample in &second {
            encoder.push(sample, &mut |block| blocks.push(*block));
        }
        encoder.finish(&mut |block| blocks.push(*block));
        let mut bench = Bench::new(MODEL_DLA32, &blocks);
        let mut sink = Recorder::default();
        {
            let mut device = analyser(&mut bench).with_report(report());
            device.configure(&stream_config(channels.clone(), rate, 7_002)).unwrap();
            let outcome = device.run(&mut sink, &StopSignal::new()).unwrap();
            assert_eq!(outcome.samples, 7_002, "{width:?}");
        }
        let mut samples = first.clone();
        samples.extend(std::iter::repeat_n(*first.last().unwrap(), 1_000));
        samples.extend(&second);
        check(&sink, &channels, width, &samples);
        let note = sink.notes.iter().find(|note| note.contains("dropped")).expect("a note on the drop");
        assert!(note.contains("1000 samples in one place"), "{width:?}: {note}");
        assert!(note.contains("held across"), "{note}");
    }
}

#[test]
fn what_a_mode_cannot_do_is_refused_before_anything_is_sent_and_says_what_to_choose() {
    let mut bench = Bench::new(MODEL_DLA32, &[]);
    {
        let mut device = analyser(&mut bench).with_report(report());
        // a rate the channel count does not allow: the fewer channels that do, and the rate that does
        let error = device.configure(&stream_config(vec![0, 1, 2, 3, 4], 1e9, 100)).unwrap_err();
        assert!(error.0.contains("500 MS/s") && error.0.contains("Use 4 channels or fewer"), "{error}");
        let error = device.configure(&stream_config((0..20).collect(), 250e6, 100)).unwrap_err();
        assert!(error.0.contains("125 MS/s") && error.0.contains("Use 16 channels or fewer"), "{error}");
        // a rate that is not a whole number of nanoseconds
        let error = device.configure(&stream_config(vec![0], 3e6, 100)).unwrap_err();
        assert!(error.0.contains("not a rate this device offers"), "{error}");
        // and a design whose memory did not calibrate does not offer the modes that need it
        let uncalibrated =
            Report { memory: Some(Memory { present: true, calibrated: false, mebibytes: 512 }), ..report() };
        let mut device = analyser(&mut bench).with_report(uncalibrated);
        let error = device.configure(&stream_config(vec![0, 1, 2, 3], 500e6, 100)).unwrap_err();
        assert!(error.0.contains("not a rate this device offers"), "{error}");
        assert!(device.configure(&stream_config(vec![0, 1, 2, 3], 125e6, 100)).is_ok());
    }
    assert!(bench.fake.chip.sent.is_empty(), "nothing went to the design");
}

#[test]
fn the_rates_that_pack_capture_every_sample_and_say_why_when_the_design_dropped() {
    // what the builds with the packer report (version 0.3.0): each width at twice its plain top,
    // packed by the design's rule (`packed::WordEncoder`, a word of samples a clock)
    let report = logica_fnirsi_dla_protocol::design::fast(false, true);
    for (width, rate, channels) in modes() {
        let samples_a_word = 32 / width.bits() as usize;
        // a signal that packs, a stretch the design could not keep up with (dropped between whole
        // blocks), then the signal again
        let samples = signal(12_000, width.mask());
        let words: Vec<u32> = samples
            .chunks(samples_a_word)
            .map(|chunk| {
                chunk
                    .iter()
                    .enumerate()
                    .fold(0, |word, (at, &sample)| word | sample << (at as u32 * width.bits()))
            })
            .collect();
        let half = words.len() / 2;
        let mut blocks = Vec::new();
        let mut encoder = logica_fnirsi_dla_protocol::packed::WordEncoder::new(width, 1 << 17);
        for (clock, &word) in words[..half].iter().enumerate() {
            encoder.push(word, clock as u64, &mut |block| blocks.push(*block));
        }
        encoder.drop_words(100, &mut |block| blocks.push(*block));
        for (clock, &word) in words[half..].iter().enumerate() {
            encoder.push(word, (half + 100 + clock) as u64, &mut |block| blocks.push(*block));
        }
        encoder.finish(&mut |block| blocks.push(*block));
        let total = (samples.len() + 100 * samples_a_word) as u64;
        let mut bench = Bench::new(MODEL_DLA32, &blocks);
        let mut sink = Recorder::default();
        {
            let mut device = analyser(&mut bench).with_report(report.clone());
            device.configure(&stream_config(channels.clone(), rate, total)).unwrap();
            let outcome = device.run(&mut sink, &StopSignal::new()).unwrap();
            assert_eq!(outcome.samples, total, "{width:?}");
        }
        let divide = (1e9 / rate) as u32;
        assert_eq!(bench.fake.chip.sent[0].1[0], fpga_wire::rate_word(divide, width), "{width:?}");
        // what came is every sample; the dropped stretch holds the level before it
        let cut = half * samples_a_word;
        let mut expected = samples[..cut].to_vec();
        expected.extend(std::iter::repeat_n(samples[cut - 1], 100 * samples_a_word));
        expected.extend(&samples[cut..]);
        check(&sink, &channels, width, &expected);
        let note = sink.notes.iter().find(|note| note.contains("dropped")).expect("a note on the drop");
        assert!(
            note.contains(&format!("{} samples in one place", 100 * samples_a_word)),
            "{width:?}: {note}"
        );
        let why = sink.notes.iter().find(|note| note.contains("pack")).expect("why: the rate packs");
        assert!(
            why.contains(&format!("{}-channel mode", width.bits())) && why.contains("lower rate"),
            "{why}"
        );
    }
}
