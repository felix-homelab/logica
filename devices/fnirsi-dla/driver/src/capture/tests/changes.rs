//! Blocks of changes (ADR 0021): taken from a design whose report says that it sends them and from no
//! other.

// sample indices in these tests are far below any integer's limit
#![allow(clippy::cast_possible_truncation)]

use logica_fnirsi_dla_protocol::design::{Report, Status, fast_needed, fast_release};
use logica_fnirsi_dla_protocol::fpga::LinkLevels;
use logica_fnirsi_dla_protocol::packed::{ChangesEncoder, FLAG_CHANGES, PLAIN_FROM};

use super::*;

/// The channels, the rate, the blocks' width and the channels in each sample time.
fn modes() -> [(Vec<u32>, f64, Width, u32); 6] {
    [
        (vec![9], 1e9, Width::W4, 1),
        (vec![17, 4], 1e9, Width::W4, 2),
        (vec![30, 2, 11, 5], 500e6, Width::W4, 4),
        ((3..11).collect(), 250e6, Width::W8, 8),
        ((0..16).rev().collect(), 125e6, Width::W16, 16),
        ((0..32).collect(), 50e6, Width::W32, 32),
    ]
}

/// The `lines` channels at sample time `at`: for 700 words of samples each they stand still, one
/// changes now and then, many do at nearly every time, and they are noise, which goes out plain.
fn signal(at: u64, lines: u32) -> u32 {
    let noise = |n: u64| {
        let mixed = (n ^ n >> 7).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        ((mixed ^ mixed >> 29).wrapping_mul(0xBF58_476D_1CE4_E5B9) >> 32) as u32
    };
    let stretch = at / (700 * u64::from(32 / lines));
    match stretch % 4 {
        0 => noise(stretch),
        1 => 1 << (noise(at / 23) % 32),
        2 => noise(at / 3) & noise(at / 5 + 7),
        _ => noise(at ^ 0x5555),
    }
}

/// The blocks a design makes of the first `words` words of the signal, with `trigger` saying that
/// one fired after 250.
fn blocks(width: Width, lines: u32, words: u64, trigger: bool) -> Vec<Packed> {
    let mut encoder = if lines == width.bits() {
        ChangesEncoder::new(width, 1 << 17)
    } else {
        ChangesEncoder::folded(4 / lines, 1 << 17)
    }
    .plain_when_easy(PLAIN_FROM);
    let mut blocks = Vec::new();
    let mut out = |block: &Packed| blocks.push(*block);
    let times = 32 / lines;
    for number in 0..words {
        if trigger && number == 250 {
            encoder.cut(&mut out);
        }
        let word = (0..times).fold(0, |word, time| {
            let sample =
                signal(number * u64::from(times) + u64::from(time), lines) & (u32::MAX >> (32 - lines));
            word | sample << (lines * time)
        });
        // the link's word turns at any word, so blocks of one signal come in both kinds
        encoder.link_keeps_up(number / 170 % 3 == 0);
        encoder.push(word, number, &mut out);
    }
    encoder.finish(&mut out);
    blocks
}

fn report(sends_changes: bool) -> Report {
    if sends_changes { fast_needed(false, true) } else { fast_release(false, true) }
}

/// What the sink holds is the signal from sample time `from` on.
fn check(sink: &Recorder, channels: &[u32], lines: u32, from: u64, wanted: u64) {
    let mut sorted = channels.to_vec();
    sorted.sort_unstable();
    for (slot, channel) in channels.iter().enumerate() {
        let lane = sorted.iter().position(|other| other == channel).unwrap();
        let mut high = sink.initial[slot] == Level::High;
        let mut edges = sink.edges[slot].iter().peekable();
        for at in 0..wanted {
            if edges.peek() == Some(&&at) {
                high = !high;
                edges.next();
            }
            assert_eq!(
                high,
                signal(from + at, lines) >> lane & 1 != 0,
                "{channels:?}: {channel}, sample {at}"
            );
        }
        assert_eq!(edges.next(), None);
    }
}

#[test]
fn a_design_that_says_it_sends_changes_is_read_at_every_width_and_fold() {
    for (channels, rate, width, lines) in modes() {
        for trigger in [false, true] {
            let blocks = blocks(width, lines, 6_000, trigger);
            assert!(blocks.iter().any(|block| block[0] & FLAG_CHANGES != 0));
            assert!(blocks.iter().any(|block| block[0] & FLAG_CHANGES == 0), "and plain ones");
            // with a trigger the capture begins 32 sample times before it
            let times = u64::from(32 / lines);
            let from = if trigger { 250 * times - 32 } else { 0 };
            let wanted = 6_000 * times - from - 5;
            let mut bench = Bench::new(MODEL_DLA32, &blocks);
            bench.fake.chip.status = Some(Status::default());
            bench.fake.chip.takes_table = true;
            bench.fake.chip.report = Some(report(true).encode().unwrap());
            let mut sink = Recorder::default();
            let mut config = stream_config(channels.clone(), rate, wanted);
            if trigger {
                config.trigger = Some(level(&[(0, TriggerKind::High)]));
            }
            let mut device = analyser(&mut bench).with_report(report(true));
            device.configure(&config).unwrap();
            let outcome = device.run(&mut sink, &StopSignal::new()).unwrap();
            assert_eq!(outcome.samples, wanted);
            assert_eq!(sink.trigger, trigger.then_some(32));
            assert!(
                matches!(&sink.notes[..], [note] if note.starts_with("The capture ended at")),
                "{:?}",
                sink.notes
            );
            check(&sink, &channels, lines, from, wanted);
        }
    }
}

#[test]
fn a_design_that_does_not_say_so_has_its_blocks_of_changes_refused() {
    // no block of changes comes through, only the plain ones of the noise, in which this capture
    // ends; and the person is told to update Logica
    let (channels, rate, width, lines) = modes()[3].clone();
    let blocks = blocks(width, lines, 6_000, false);
    let mut bench = Bench::new(MODEL_DLA32, &blocks);
    let mut sink = Recorder::default();
    let mut device = analyser(&mut bench).with_report(report(false));
    device.configure(&stream_config(channels, rate, 2_700 * 4)).unwrap();
    device.run(&mut sink, &StopSignal::new()).unwrap();
    let said = sink.notes.join(" ");
    assert!(said.contains("0x40") && said.contains("Update Logica"), "{said}");
}

#[test]
fn the_intake_on_one_thread_reads_them_when_told() {
    let lines: Vec<u32> = (0..16).collect();
    let bytes: Vec<u8> = blocks(Width::W16, 16, 6_000, false).iter().flat_map(block_to_bytes).collect();
    for told in [true, false] {
        let feeder = Feeder::new(lines.clone(), lines.iter().map(|&line| info(line)).collect(), 1e6, 12_000);
        let mut intake = Intake::new(Width::W16, StartRule::FromZero, feeder).reading_changes(told);
        let mut sink = Recorder::default();
        for piece in bytes.chunks(1_000) {
            intake.push(piece, &mut sink).unwrap();
        }
        if told {
            assert!(intake.feeder.done());
            check(&sink, &lines, 16, 0, 12_000);
        } else {
            assert!(intake.feeder.loss_note().unwrap().contains("Update Logica"));
        }
    }
}

#[test]
fn a_bench_programs_levels_go_into_the_start_and_only_to_a_design_that_takes_them() {
    let levels = LinkLevels { plain_from: Some(1_920), pressed_mib: Some(8), eased_mib: None };
    let bits = levels.bits().unwrap();
    let blocks = blocks(Width::W8, 8, 6_000, false);
    for (asked, needed, word) in
        [(levels, true, Some(bits)), (levels, false, None), (LinkLevels::default(), true, Some(0))]
    {
        let mut bench = Bench::new(MODEL_DLA32, &blocks);
        let watching = flow::Bench::watching(asked);
        let mut device = analyser(&mut bench).with_report(report(needed)).for_bench(&watching);
        device.configure(&stream_config((0..8).collect(), 250e6, 10_000)).unwrap();
        let ran = device.run(&mut Recorder::default(), &StopSignal::new());
        drop(device);
        let starts: Vec<u32> = bench
            .fake
            .chip
            .sent
            .iter()
            .filter(|sent| sent.0 == fpga_wire::START)
            .map(|sent| sent.1[1])
            .collect();
        match word {
            Some(bits) => {
                ran.unwrap();
                assert_eq!(starts.iter().map(|word| word >> 12 << 12).collect::<Vec<_>>(), [bits]);
                let flow = watching.flow().unwrap();
                assert!(
                    flow.kinds.plain > 0 && flow.kinds.changes > 0 && flow.kinds.to_changes > 0,
                    "{flow}"
                );
                assert_eq!(flow.held, None, "this firmware's lines show no such word");
            }
            None => {
                assert!(ran.unwrap_err().0.contains("takes no levels"));
                assert!(starts.is_empty(), "nothing is started");
            }
        }
    }
}

#[test]
fn the_most_the_memory_held_is_read_from_its_own_word_only() {
    // 32 MiB, without and with dropped samples (bit 30)
    assert_eq!(held_at_most(0xA820_0000), Some(32 << 20));
    assert_eq!(held_at_most(0xE820_0000), Some(32 << 20));
    for (other, why) in [(0x2820_0000, "not calibrated"), (0x8820_0000, "no mark"), (0, "lines at rest")] {
        assert_eq!(held_at_most(other), None, "{why}");
    }
}

#[test]
fn a_rate_above_the_releases_always_sends_changes_and_nobody_has_to_say_so() {
    let always = 15 << 14;
    let asks = |plain_from| LinkLevels { plain_from: Some(plain_from), ..LinkLevels::default() };
    for (channels, rate, width, asked, takes, word) in [
        // the release's top rate and the doubled one, of each width and folded
        (1, 1e9, Width::W4, LinkLevels::default(), true, 0),
        (2, 1e9, Width::W4, LinkLevels::default(), true, 0),
        (4, 500e6, Width::W4, LinkLevels::default(), true, 0),
        (4, 1e9, Width::W4, LinkLevels::default(), true, always),
        (8, 250e6, Width::W8, LinkLevels::default(), true, 0),
        (8, 500e6, Width::W8, LinkLevels::default(), true, always),
        (16, 125e6, Width::W16, LinkLevels::default(), true, 0),
        (16, 250e6, Width::W16, LinkLevels::default(), true, always),
        (32, 50e6, Width::W32, LinkLevels::default(), true, 0),
        (32, 125e6, Width::W32, LinkLevels::default(), true, always),
        // what the bench asks for goes first
        (8, 500e6, Width::W8, asks(1_024), true, 8 << 14),
        // a design that takes none is sent none
        (8, 500e6, Width::W8, LinkLevels::default(), false, 0),
    ] {
        let lines = channels.min(width.bits());
        let blocks = blocks(width, lines, 6_000, false);
        let mut report = report(true);
        report.features.takes_levels = takes;
        let mut bench = Bench::new(MODEL_DLA32, &blocks);
        let watching = flow::Bench::watching(asked);
        let mut device = analyser(&mut bench).with_report(report).for_bench(&watching);
        device.configure(&stream_config((0..channels).collect(), rate, 5_000)).unwrap();
        device.run(&mut Recorder::default(), &StopSignal::new()).unwrap();
        drop(device);
        let sent = &bench.fake.chip.sent;
        let starts: Vec<u32> =
            sent.iter().filter(|sent| sent.0 == fpga_wire::START).map(|sent| sent.1[1] >> 12 << 12).collect();
        assert_eq!(starts, [word], "{channels} channels at {rate} Hz, {asked:?}");
    }
}
