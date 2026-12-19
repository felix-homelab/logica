use super::*;
use crate::ours::tests::Fake;
use logica_device::RunOutcome;
use logica_device::{TriggerCondition, TriggerLevel};
use logica_dla_firmware::commands::LINK_USB3;
use logica_dla_firmware::identity::MODEL_DLA32;
use logica_fnirsi_dla_protocol::packed::{
    BLOCK_BYTES, Block as Packed, Decoder, Encoder, StartRule, Width, block_to_bytes,
};

mod faults;

#[test]
fn the_width_holds_the_highest_enabled_input() {
    assert_eq!(width_for(&[0, 7]), Width::W8);
    assert_eq!(width_for(&[3, 8]), Width::W16);
    assert_eq!(width_for(&[15]), Width::W16);
    assert_eq!(width_for(&[0, 16]), Width::W32);
    assert_eq!(width_for(&[31]), Width::W32);
}

#[test]
fn only_a_capture_design_on_usb_3_can_capture() {
    assert!(can_capture(3, CAN_RELAY, CAN_SEND_TO_FPGA));
    assert!(!can_capture(2, CAN_RELAY, CAN_SEND_TO_FPGA), "USB 2");
    assert!(!can_capture(3, 0, CAN_SEND_TO_FPGA), "no relay");
    assert!(!can_capture(3, CAN_RELAY, 0), "cannot send the start");
}

fn level(conditions: &[(u32, TriggerKind)]) -> Trigger {
    Trigger {
        levels: vec![TriggerLevel {
            conditions: conditions
                .iter()
                .map(|&(channel, kind)| TriggerCondition { channel, kind })
                .collect(),
            count: 1,
            continuous: false,
        }],
        position_percent: Some(10.0),
    }
}

#[test]
fn a_trigger_level_becomes_the_designs_mask_value_and_edge() {
    let trigger = design_trigger(&level(&[(0, TriggerKind::High), (3, TriggerKind::Rising)]), 1_000).unwrap();
    assert_eq!(trigger, fpga_wire::Trigger { mask: 0b1001, value: 0b1001, edge: 0b1000, before: 100 });
    let trigger = design_trigger(&level(&[(1, TriggerKind::Low), (2, TriggerKind::Falling)]), 50).unwrap();
    assert_eq!(trigger, fpga_wire::Trigger { mask: 0b110, value: 0, edge: 0b100, before: 5 });
    let changes =
        design_trigger(&level(&[(4, TriggerKind::Change), (5, TriggerKind::Change)]), 1_000).unwrap();
    assert_eq!((changes.mask, changes.edge), (0, 0b11_0000), "a change on either line");
    let long = design_trigger(&level(&[(0, TriggerKind::High)]), 10_000_000).unwrap();
    assert_eq!(long.before, fpga_wire::MOST_BEFORE, "the window holds no more");
}

#[test]
fn a_trigger_the_design_cannot_wait_for_is_refused_and_says_why() {
    let two_edges = design_trigger(&level(&[(0, TriggerKind::Rising), (1, TriggerKind::Falling)]), 100);
    assert!(two_edges.unwrap_err().0.contains("one rising or falling edge"));
    let edge_and_change = design_trigger(&level(&[(0, TriggerKind::Rising), (1, TriggerKind::Change)]), 100);
    assert!(edge_and_change.is_err());
    let mut two_levels = level(&[(0, TriggerKind::High)]);
    two_levels.levels.push(two_levels.levels[0].clone());
    assert!(design_trigger(&two_levels, 100).unwrap_err().0.contains("one trigger level"));
    let mut counted = level(&[(0, TriggerKind::High)]);
    counted.levels[0].count = 3;
    assert!(design_trigger(&counted, 100).is_err());
    assert!(design_trigger(&level(&[(32, TriggerKind::High)]), 100).is_err());
    assert!(design_trigger(&level(&[]), 100).is_err());
}

/// What the engine was handed, rebuilt into each channel's level at every sample.
#[derive(Default)]
struct Recorder {
    notes: Vec<String>,
    initial: Vec<Level>,
    edges: Vec<Vec<Sample>>,
    end: Sample,
    trigger: Option<Sample>,
    rate: f64,
}

impl BlockSink for Recorder {
    fn begin(&mut self, channels: &[ChannelInfo], initial: &[Level], rate: f64) -> Result<(), DeviceError> {
        assert_eq!(channels.len(), initial.len());
        self.initial = initial.to_vec();
        self.edges = vec![Vec::new(); channels.len()];
        self.rate = rate;
        Ok(())
    }

    fn block(&mut self, block: Block<'_>) -> Result<(), DeviceError> {
        match block {
            Block::Transitions { slot, edges } => {
                let last = self.edges[slot].last().copied();
                assert!(last.is_none_or(|last| last < edges[0]), "edges go forward");
                assert!(edges[0] >= self.end, "no edge before what was already said to be known");
                self.edges[slot].extend_from_slice(edges);
            }
            Block::Advance { end } => {
                assert!(end > self.end);
                self.end = end;
            }
            _ => panic!("the feeder sends edges and advances only"),
        }
        Ok(())
    }

    fn note(&mut self, note: Note) {
        self.notes.push(note.message);
    }

    fn trigger(&mut self, at: Sample) {
        self.trigger = Some(at);
    }
}

impl Recorder {
    fn level(&self, slot: usize, at: Sample) -> bool {
        let flips = self.edges[slot].iter().filter(|&&edge| edge <= at).count();
        (self.initial[slot] == Level::High) ^ (flips % 2 == 1)
    }
}

fn info(index: u32) -> ChannelInfo {
    ChannelInfo { index, name: format!("CH{index}"), colour: None, enabled: true, threshold_volts: None }
}

#[test]
fn the_feeder_hands_on_each_channels_edges_from_the_window_on() {
    // inputs 0 to 7: line 1 a square wave of 6 samples, line 4 one of 50, line 6 slow
    let value = |index: u64| -> u32 {
        u32::from(index / 3 % 2 == 1) << 1
            | u32::from(index / 25 % 2 == 1) << 4
            | u32::from(index / 700 % 2 == 1) << 6
    };
    let mut blocks: Vec<Packed> = Vec::new();
    let mut encoder = Encoder::new(Width::W8);
    // the window begins at 1,000, the trigger at 1,500; 300 samples dropped at 3,000
    encoder.skip(1_000, &mut |block| blocks.push(*block));
    for index in 1_000..1_500 {
        encoder.push(value(index), &mut |block| blocks.push(*block));
    }
    encoder.trigger(&mut |block| blocks.push(*block));
    for index in 1_500..3_000 {
        encoder.push(value(index), &mut |block| blocks.push(*block));
    }
    encoder.drop_samples(300, &mut |block| blocks.push(*block));
    for index in 3_300..9_000 {
        encoder.push(value(index), &mut |block| blocks.push(*block));
    }
    encoder.finish(&mut |block| blocks.push(*block));

    let lines = vec![1, 4, 6];
    let wanted = 6_000;
    let mut feeder = Feeder::new(lines.clone(), lines.iter().map(|&line| info(line)).collect(), 1e6, wanted);
    let mut sink = Recorder::default();
    let mut decoder = Decoder::new(Width::W8);
    for block in &blocks {
        let taken = decoder.take(block, &mut |run| feeder.run(run, &mut sink).unwrap()).unwrap();
        if let Some(gap) = taken.gap {
            feeder.dropped(gap.at, gap.samples);
        }
        if taken.trigger {
            sink.trigger(taken.first - feeder.base().unwrap());
        }
        feeder.send(&mut sink).unwrap();
        if feeder.done() {
            break;
        }
    }
    assert!(feeder.done());
    assert_eq!((feeder.samples(), sink.end), (wanted, wanted), "no more than asked for");
    assert_eq!(sink.trigger, Some(500), "the trigger counts from the window's first sample");
    assert_eq!((feeder.dropped, feeder.drops, feeder.first_drop), (300, 1, Some(2_000)));
    let note = feeder.drop_note().unwrap();
    assert!(note.contains("300 samples in one place, 2.000 ms into the capture"), "{note}");
    assert_eq!(sink.rate, 1e6);
    for (slot, &line) in lines.iter().enumerate() {
        for at in 0..wanted {
            let index = at + 1_000;
            // across the drop the level before it is held
            let source = if (3_000..3_300).contains(&index) { 2_999 } else { index };
            assert_eq!(sink.level(slot, at), value(source) >> line & 1 == 1, "line {line} at sample {at}");
        }
    }
}

#[test]
fn inputs_not_enabled_give_no_edges_however_busy_they_are() {
    // inputs 0, 2 and 31 enabled; every other input toggles at every sample
    let mut runs = Vec::new();
    for index in 0..100u64 {
        let busy = if index % 2 == 1 { !0b1000_0000_0000_0000_0000_0000_0000_0101u32 } else { 0 };
        let slow = u32::from(index >= 50) << 31 | u32::from(index >= 10) << 2;
        runs.push(Run { index, value: busy | slow, count: 1 });
    }
    let mut feeder = Feeder::new(vec![0, 2, 31], [0, 2, 31].map(info).to_vec(), 1e6, 100);
    let mut sink = Recorder::default();
    for run in runs {
        feeder.run(run, &mut sink).unwrap();
    }
    feeder.send(&mut sink).unwrap();
    assert_eq!(sink.initial, [Level::Low; 3]);
    assert_eq!(sink.edges, [vec![], vec![10], vec![50]], "each edge in its slot, none of the others");
    assert_eq!(sink.end, 100);
}

/// The firmware's command code on USB 3 (`ours.rs`'s fake), with the blocks a design would
/// send played on the stream endpoint, a packet at a time, then silence.
struct Bench {
    fake: Fake,
    stream: Vec<u8>,
    played: usize,
    /// Reads cut short by the reader, and empty pieces handed out.
    ended_early: bool,
    quiet: u32,
}

impl Bench {
    fn new(model: u8, blocks: &[Packed]) -> Self {
        let mut fake = Fake::new(model);
        fake.commands.set_link(LINK_USB3);
        let mut stream = Vec::new();
        for block in blocks {
            for word in block {
                stream.extend_from_slice(&word.to_le_bytes());
            }
        }
        Self { fake, stream, played: 0, ended_early: false, quiet: 0 }
    }
}

impl Link for &mut Bench {
    fn send(&mut self, command: &[u8]) -> Result<(), DeviceError> {
        (&mut self.fake).send(command)
    }

    fn receive(&mut self, timeout: std::time::Duration) -> Result<Option<Vec<u8>>, DeviceError> {
        (&mut self.fake).receive(timeout)
    }

    fn read_stream(
        &mut self,
        _endpoint: u8,
        total: usize,
        _chunk: usize,
        _timeout: std::time::Duration,
        take: &mut dyn FnMut(&[u8]) -> bool,
    ) -> Result<bool, DeviceError> {
        let mut got = 0;
        while got < total {
            if self.played < self.stream.len() {
                let piece = &self.stream[self.played..self.stream.len().min(self.played + 4 * BLOCK_BYTES)];
                self.played += piece.len();
                got += piece.len();
                if !take(piece) {
                    self.ended_early = true;
                    return Ok(false);
                }
            } else {
                self.quiet += 1;
                if !take(&[]) {
                    self.ended_early = true;
                    return Ok(false);
                }
                if self.quiet > 100 {
                    return Err(DeviceError::new("the test waited too long"));
                }
            }
        }
        Ok(true)
    }
}

fn analyser(bench: &mut Bench) -> OurAnalyser<&mut Bench> {
    let firmware = Firmware::identify(bench).unwrap();
    let description = firmware.description();
    assert!(can_capture(description.link, description.capabilities, description.more_capabilities));
    let info = DeviceInfo {
        id: "dla".into(),
        driver: "fnirsi-dla".into(),
        model: "FNIRSI DLA-32 Plus".into(),
        serial: None,
        firmware: Some("Logica 0.2.0".into()),
        port: None,
        link_speed: None,
        channels: 32,
        updatable: false,
        problem: None,
        waiting: None,
    };
    OurAnalyser::new(firmware, info)
}

fn stream_config(channels: Vec<u32>, rate: f64, samples: Sample) -> CaptureConfig {
    CaptureConfig {
        channels,
        sample_rate_hz: rate,
        samples,
        mode: CaptureMode::Stream,
        threshold_volts: None,
        trigger: None,
    }
}

#[test]
fn a_capture_starts_the_design_reads_its_blocks_and_stops_it() {
    // what the inputs design sends at 16 channels: line 9 toggling every 10 samples
    let mut blocks = Vec::new();
    let mut encoder = Encoder::new(Width::W16);
    for index in 0..50_000u64 {
        encoder.push(u32::from(index / 10 % 2 == 1) << 9 | 1 << 2, &mut |block| blocks.push(*block));
    }
    encoder.finish(&mut |block| blocks.push(*block));
    let mut bench = Bench::new(MODEL_DLA32, &blocks);
    let mut sink = Recorder::default();
    {
        let mut device = analyser(&mut bench);
        device.configure(&stream_config(vec![2, 9], 10e6, 20_000)).unwrap();
        let outcome = device.run(&mut sink, &StopSignal::new()).unwrap();
        assert_eq!(outcome, RunOutcome { samples: 20_000, stopped: false });
    }
    assert!(bench.ended_early, "the relay is ended once every sample asked for came");
    // the start: 10 clocks a sample, 16 channels; the inputs design's word for 3.3 V logic
    let word = fpga_wire::rate_word(10, Width::W16);
    assert_eq!(bench.fake.chip.sent[0], (1, vec![word, InputsSetting::LOGIC_3V3.word()]));
    assert_eq!(bench.fake.chip.sent[1], (2, vec![0]), "the stop");
    assert_eq!(sink.initial, [Level::High, Level::Low]);
    assert!(sink.edges[0].is_empty());
    assert_eq!(sink.edges[1].len(), 1_999);
    assert_eq!(sink.edges[1][..3], [10, 20, 30]);
}

#[test]
fn an_unreadable_block_is_a_gap_with_its_reason_and_the_capture_goes_on() {
    let mut blocks = Vec::new();
    let mut encoder = Encoder::new(Width::W16);
    for index in 0..20_000u64 {
        encoder.push(u32::from(index / 10 % 2 == 1) << 9, &mut |block| blocks.push(*block));
    }
    encoder.finish(&mut |block| blocks.push(*block));
    assert!(blocks.len() > 3);
    // the third block that comes is damaged: its 2,500 samples are lost
    blocks[2][10] ^= 1;
    let mut bench = Bench::new(MODEL_DLA32, &blocks);
    let mut sink = Recorder::default();
    let mut device = analyser(&mut bench);
    device.configure(&stream_config(vec![9], 10e6, 20_000)).unwrap();
    let outcome = device.run(&mut sink, &StopSignal::new()).unwrap();
    assert_eq!(outcome, RunOutcome { samples: 20_000, stopped: false });
    let note = sink.notes.iter().find(|note| note.contains("did not come through")).expect("a note");
    assert!(note.contains("2500 samples in 1 place"), "{note}");
    assert!(note.contains("0.500 ms into the capture"), "{note}");
    assert!(note.contains("Blocks 2 did not arrive"), "{note}");
    assert!(note.contains("1024 bytes were not a block"), "{note}");
    // the levels before and after it are right
    assert_eq!(sink.edges[0][..2], [10, 20]);
    assert!(sink.edges[0].windows(2).all(|pair| pair[0] < pair[1]));
}

#[test]
fn a_capture_waits_for_its_trigger_until_stopped() {
    // the design waits: nothing comes, and the person stops the capture
    let mut bench = Bench::new(MODEL_DLA32, &[]);
    let mut config = stream_config(vec![0], 1e6, 1_000);
    config.trigger = Some(level(&[(0, TriggerKind::Rising)]));
    let stop = StopSignal::new();
    let mut sink = Recorder::default();
    let mut device = analyser(&mut bench);
    device.configure(&config).unwrap();
    stop.stop();
    let outcome = device.run(&mut sink, &stop).unwrap();
    assert_eq!(outcome, RunOutcome { samples: 0, stopped: true });
    assert!(sink.notes.iter().any(|note| note.contains("did not fire")), "{:?}", sink.notes);
    drop(device);
    let sent = &bench.fake.chip.sent;
    assert_eq!(sent[0].1[2..], [1, 1, 1, 100], "mask, value, edge and 10 % of 1,000 before");
    assert_eq!(sent[1], (2, vec![0]), "the stop");
}

#[test]
fn a_capture_without_samples_fails_and_says_why() {
    let mut bench = Bench::new(MODEL_DLA32, &[]);
    let mut device = analyser(&mut bench);
    device.configure(&stream_config(vec![0], 1e6, 1_000)).unwrap();
    let error = device.run(&mut Recorder::default(), &StopSignal::new()).unwrap_err();
    assert!(error.0.contains("Nothing came from the analyser"), "{error:?}");
}

#[test]
fn what_the_design_cannot_do_is_refused_when_configured() {
    let mut bench = Bench::new(MODEL_DLA32, &[]);
    let mut device = analyser(&mut bench);
    let mut buffer = stream_config(vec![0], 1e6, 1_000);
    buffer.mode = CaptureMode::Buffer;
    assert!(device.configure(&buffer).is_err());
    assert!(device.configure(&stream_config(vec![0], 3e6, 1_000)).is_err(), "not an offered rate");
    let mut two_edges = stream_config(vec![0], 1e6, 1_000);
    two_edges.trigger = Some(level(&[(0, TriggerKind::Rising), (1, TriggerKind::Rising)]));
    assert!(device.configure(&two_edges).is_err());
    assert!(device.run(&mut Recorder::default(), &StopSignal::new()).is_err(), "nothing configured");
}

/// How fast blocks become edges for the engine, decoder and feeder together and the decoder
/// alone: `cargo test --release -p logica-fnirsi-dla measure_the_feeder -- --ignored --nocapture`.
#[test]
#[ignore = "a measurement, run by hand in release"]
fn measure_the_feeder() {
    struct Null;
    impl BlockSink for Null {
        fn begin(&mut self, _: &[ChannelInfo], _: &[Level], _: f64) -> Result<(), DeviceError> {
            Ok(())
        }
        fn block(&mut self, _: Block<'_>) -> Result<(), DeviceError> {
            Ok(())
        }
        fn note(&mut self, _: Note) {}
        fn trigger(&mut self, _: Sample) {}
    }
    for (name, value) in [
        (
            "every line every sample",
            Box::new(|i: u32| if i.is_multiple_of(2) { 0 } else { u32::MAX }) as Box<dyn Fn(u32) -> u32>,
        ),
        ("a counter", Box::new(|i: u32| i)),
        ("one line every sample", Box::new(|i: u32| i % 2)),
    ] {
        let mut blocks = Vec::new();
        let mut encoder = Encoder::new(Width::W32);
        for index in 0..4_000_000u32 {
            encoder.push(value(index), &mut |block| blocks.push(*block));
        }
        encoder.finish(&mut |block| blocks.push(*block));
        let started = std::time::Instant::now();
        let mut feeder = Feeder::new((0..32).collect(), (0..32).map(info).collect(), 1e8, 4_000_000);
        let mut decoder = Decoder::new(Width::W32);
        for block in &blocks {
            decoder.take(block, &mut |run| feeder.run(run, &mut Null).unwrap()).unwrap();
            feeder.send(&mut Null).unwrap();
        }
        let seconds = started.elapsed().as_secs_f64();
        let started = std::time::Instant::now();
        let mut decoder = Decoder::new(Width::W32);
        let mut runs = 0u64;
        for block in &blocks {
            decoder.take(block, &mut |run| runs += run.count).unwrap();
        }
        let alone = started.elapsed().as_secs_f64();
        println!(
            "{name}: {:.1} MS/s, the decoder alone {:.1} MS/s ({runs})",
            4e6 / seconds / 1e6,
            4e6 / alone / 1e6
        );
    }
}

// ---------------------------------------------------------------- where the capture begins

/// A capture's blocks as a design with a trigger sends them: from index `start`, `before` samples
/// before the trigger's and `after` from it on, line 9 toggling every 10 samples of the index.
/// Returns the blocks and the number of the one that holds the trigger.
fn windowed(start: u64, before: u64, after: u64) -> (Vec<Packed>, usize) {
    let mut blocks = Vec::new();
    let mut encoder = Encoder::new(Width::W16);
    encoder.skip(start, &mut |b| blocks.push(*b));
    let sample = |index: u64| u32::from(index / 10 % 2 == 1) << 9;
    for index in start..start + before {
        encoder.push(sample(index), &mut |b| blocks.push(*b));
    }
    encoder.trigger(&mut |b| blocks.push(*b));
    let trigger_block = blocks.len();
    for index in start + before..start + before + after {
        encoder.push(sample(index), &mut |b| blocks.push(*b));
    }
    encoder.finish(&mut |b| blocks.push(*b));
    (blocks, trigger_block)
}

/// Reads the blocks `kept` of `blocks` as a capture of `wanted` samples with `rule`.
fn read(blocks: &[Packed], kept: &[usize], rule: StartRule, wanted: Sample) -> (Intake, Recorder) {
    let feeder = Feeder::new(vec![9], vec![info(9)], 10e6, wanted);
    let mut intake = Intake::new(Width::W16, rule, feeder);
    let mut sink = Recorder::default();
    for &n in kept {
        intake.push(&block_to_bytes(&blocks[n]), &mut sink).unwrap();
    }
    (intake, sink)
}

#[test]
fn block_0_lost_without_a_trigger_the_capture_still_begins_at_sample_0() {
    let (blocks, _) = windowed(0, 0, 40_000);
    let kept: Vec<usize> = (1..blocks.len()).collect();
    let (intake, sink) = read(&blocks, &kept, StartRule::FromZero, 30_000);
    assert_eq!(intake.feeder.base(), Some(0));
    // the lost block holds the first 2,500 samples: its place is a loss from the capture's start
    assert_eq!(intake.feeder.lost.first, Some(0));
    assert_eq!(
        (intake.feeder.lost.places, intake.feeder.lost.blocks, intake.feeder.lost.samples),
        (1, 1, 2_500)
    );
    assert_eq!((intake.feeder.drops, intake.feeder.dropped), (0, 0), "nothing was dropped by the analyser");
    assert_eq!(sink.edges[0][..3], [2_510, 2_520, 2_530], "the edges are at their own sample numbers");
    assert!(intake.feeder.loss_note().unwrap().contains("Blocks 0 did not arrive"));
}

#[test]
fn block_0_lost_with_the_trigger_block_present_the_start_is_the_trigger_less_the_window() {
    let (blocks, trigger_block) = windowed(40_000, 3_000, 20_000);
    assert!(trigger_block >= 2);
    let kept: Vec<usize> = (trigger_block..blocks.len()).collect();
    let (intake, sink) = read(&blocks, &kept, StartRule::BeforeTrigger(3_000), 10_000);
    assert_eq!(intake.feeder.base(), Some(40_000));
    assert_eq!(sink.trigger, Some(3_000), "the trigger is where it was asked to be");
    assert_eq!(intake.feeder.lost.first, Some(0));
    assert_eq!(intake.feeder.lost.samples, 3_000, "the window before the trigger");
    assert_eq!((intake.feeder.drops, intake.feeder.dropped), (0, 0));
    assert!(sink.edges[0].contains(&3_010) && !sink.edges[0].contains(&10));
}

#[test]
fn blocks_before_a_lost_trigger_block_are_placed_once_the_trigger_block_comes() {
    let (blocks, trigger_block) = windowed(40_000, 3_000, 20_000);
    // block 0 is lost; the others come
    let kept: Vec<usize> = (1..blocks.len()).collect();
    let (intake, sink) = read(&blocks, &kept, StartRule::BeforeTrigger(3_000), 10_000);
    assert_eq!(intake.feeder.base(), Some(40_000));
    assert_eq!(sink.trigger, Some(3_000));
    assert_eq!(intake.feeder.lost.places, 1);
    assert!(intake.feeder.lost.samples > 0 && intake.feeder.lost.samples < 3_000);
    assert!(trigger_block > 1);
    // what came before the trigger is at its place in the window
    let first_held = 40_000 + intake.feeder.lost.samples;
    let expected = (first_held / 10 + 1) * 10;
    assert_eq!(sink.edges[0].iter().find(|&&edge| edge > 0).copied(), Some(expected - 40_000));
}

#[test]
fn with_block_0_and_the_trigger_block_lost_the_start_is_said_to_be_unknown() {
    let (blocks, trigger_block) = windowed(40_000, 3_000, 60_000);
    let kept: Vec<usize> = (trigger_block + 1..blocks.len()).collect();
    let (intake, sink) = read(&blocks, &kept, StartRule::BeforeTrigger(3_000), 20_000);
    assert!(intake.feeder.start_unknown());
    assert_eq!(sink.trigger, None, "a trigger place that was a guess is not given");
    assert_eq!((intake.feeder.drops, intake.feeder.dropped, intake.feeder.lost.samples), (0, 0, 0));
    assert!(sink.end > 0, "what came is kept");
    let note = intake.feeder.loss_note().unwrap();
    assert!(note.contains("start is not known"), "{note}");
}
