use super::*;
use crate::ours::tests::Fake;
use logica_device::RunOutcome;
use logica_device::{TriggerCondition, TriggerLevel};
use logica_dla_firmware::commands::{DuringRelay, LINK_USB3, during_relay};
use logica_dla_firmware::identity::MODEL_DLA32;
use logica_fnirsi_dla_protocol::packed::{
    BLOCK_BYTES, BLOCK_WORDS, Block as Packed, Decoder, Encoder, MAGIC, StartRule, VERSION, Width,
    block_to_bytes, crc32,
};

mod aside;
mod buffer;
mod changes;
mod fast;
mod faults;
mod folded;
mod gaps;
mod held;
mod lanes;
mod opened;
mod outputs;
mod short;
mod stages;
mod table;
mod threshold;
mod words;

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
    gaps: Vec<(Sample, u64)>,
    rate: f64,
    thresholds: Vec<Option<f64>>,
}

impl BlockSink for Recorder {
    fn begin(&mut self, channels: &[ChannelInfo], initial: &[Level], rate: f64) -> Result<(), DeviceError> {
        assert_eq!(channels.len(), initial.len());
        self.initial = initial.to_vec();
        self.thresholds = channels.iter().map(|channel| channel.threshold_volts).collect();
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
            Block::Bits { slot, start, words, count } => {
                // bits follow what is known, and say each sample's level: kept as edges here
                assert_eq!(start, self.end, "bits begin where every channel is known to end");
                assert!(count <= words.len() as u64 * 64);
                let mut level = (self.initial[slot] == Level::High) ^ (self.edges[slot].len() % 2 == 1);
                for k in 0..count {
                    let bit = words[(k / 64) as usize] >> (k % 64) & 1 == 1;
                    if bit != level {
                        self.edges[slot].push(start + k);
                        level = bit;
                    }
                }
            }
            Block::Packed { .. } => panic!("the feeder sends edges, bits and advances only"),
        }
        Ok(())
    }

    fn note(&mut self, note: Note) {
        self.notes.push(note.message);
    }

    fn trigger(&mut self, at: Sample) {
        self.trigger = Some(at);
    }

    fn gap(&mut self, at: Sample, samples: u64) {
        assert!(!self.edges.is_empty(), "the capture begins first");
        assert!(at >= self.end, "said before every channel is known past it: {at}, known to {}", self.end);
        assert!(self.gaps.last().is_none_or(|last| last.0 + last.1 <= at), "gaps go forward");
        assert!(samples > 0);
        self.gaps.push((at, samples));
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

/// The whole intake against the reference, sample for sample: the stream design's test pattern on
/// every width, cut into pieces of lengths that fall inside blocks, ends as the capture holds
/// each line's level at every sample (what the decoder's per-run and the feeder's per-edge work
/// must not change).
#[test]
fn the_intake_rebuilds_the_test_pattern_sample_for_sample_whatever_the_pieces() {
    use logica_fnirsi_dla_protocol::packed::stream_pattern;
    let samples = 6_000u64;
    for (width, lines) in [(Width::W32, 32u32), (Width::W16, 16), (Width::W8, 8)] {
        let mask = if lines == 32 { u32::MAX } else { (1u32 << lines) - 1 };
        let mut bytes = Vec::new();
        let mut encoder = Encoder::new(width);
        for index in 0..samples {
            encoder.push(stream_pattern(index) & mask, &mut |block| bytes.extend(block_to_bytes(block)));
        }
        encoder.finish(&mut |block| bytes.extend(block_to_bytes(block)));
        for piece in [1usize, 7, 1_000, 1_024, 1_500, 100_000] {
            let all: Vec<u32> = (0..lines).collect();
            let feeder = Feeder::new(all.clone(), all.iter().map(|&line| info(line)).collect(), 1e6, samples);
            let mut intake = Intake::new(width, StartRule::FromZero, feeder);
            let mut sink = Recorder::default();
            for part in bytes.chunks(piece) {
                intake.push(part, &mut sink).unwrap();
            }
            assert_eq!(sink.end, samples, "{lines} lines in pieces of {piece}");
            assert!(intake.feeder.loss_note().is_none());
            // the levels at every sample, from each line's edges in one pass
            for line in 0..lines {
                let mut next = 0;
                let mut level = sink.initial[line as usize] == Level::High;
                for at in 0..samples {
                    while next < sink.edges[line as usize].len() && sink.edges[line as usize][next] == at {
                        level = !level;
                        next += 1;
                    }
                    assert_eq!(
                        level,
                        stream_pattern(at) >> line & 1 == 1,
                        "{lines} lines, pieces of {piece}: line {line} at sample {at}"
                    );
                }
            }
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
    /// The relay's packets are all sent once the blocks are played (the firmware's count of
    /// packets ran out) instead of the stream going quiet.
    runs_out: bool,
    /// Reads that bring nothing before the first block, as while a design waits.
    waits_first: u32,
    /// The command the relay asked to be sent when quiet; each quiet read of a waiting design
    /// lets 250 ms pass in the firmware.
    when_quiet: Option<crate::boot::KeepAlive>,
    /// For how long the relay has been quiet since.
    silent: std::time::Duration,
    /// The codes of the commands sent.
    codes: Vec<u8>,
    /// No output was on at some time the design waited.
    cut: bool,
    /// Every relay is played the blocks from the first on, as each start begins a capture.
    from_the_start: bool,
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
        Self {
            fake,
            stream,
            played: 0,
            ended_early: false,
            quiet: 0,
            runs_out: false,
            waits_first: 0,
            when_quiet: None,
            silent: std::time::Duration::ZERO,
            codes: Vec::new(),
            cut: false,
            from_the_start: false,
        }
    }
}

impl Link for &mut Bench {
    fn gone(&mut self) -> bool {
        false
    }

    fn send(&mut self, command: &[u8]) -> Result<(), DeviceError> {
        self.codes.extend(command.get(1));
        threshold::sent(command)?;
        (&mut self.fake).send(command)
    }

    fn command_then_stream(
        &mut self,
        command: &[u8],
        answer: &mut dyn FnMut(&[u8]) -> Result<(), DeviceError>,
        stream: crate::boot::Stream,
        _beside: &mut dyn crate::boot::Beside,
        take: &mut dyn FnMut(&[u8]) -> bool,
    ) -> Result<bool, DeviceError> {
        self.when_quiet = stream.when_quiet;
        if self.from_the_start {
            self.played = 0;
        }
        self.send(command)?;
        answer(&self.receive(stream.timeout)?.unwrap())?;
        self.read_stream(stream.endpoint, stream.total, stream.chunk, stream.timeout, take)
    }

    fn receive(&mut self, timeout: std::time::Duration) -> Result<Option<Vec<u8>>, DeviceError> {
        (&mut self.fake).receive(timeout)
    }

    fn read_stream(
        &mut self,
        _endpoint: u8,
        total: usize,
        _chunk: usize,
        timeout: std::time::Duration,
        take: &mut dyn FnMut(&[u8]) -> bool,
    ) -> Result<bool, DeviceError> {
        let mut got = 0;
        while got < total {
            if self.waits_first > 0 {
                self.waits_first -= 1;
                if !take(&[]) {
                    self.ended_early = true;
                    return Ok(false);
                }
                self.fake.commands.tick(&mut self.fake.chip, 250);
                self.silent += timeout;
                if let Some(keep) = self.when_quiet.filter(|keep| self.silent >= keep.every) {
                    self.silent = std::time::Duration::ZERO;
                    assert_eq!(during_relay(&keep.command), DuringRelay::Refused, "the relay runs on");
                    self.fake.commands.host_heard();
                }
                // the design's own word for it: the firmware's off goes as a frame of its own
                self.cut |= self.fake.chip.status.is_some_and(|status| status.outputs_on == 0);
            } else if self.played < self.stream.len() {
                let piece = &self.stream[self.played..self.stream.len().min(self.played + 4 * BLOCK_BYTES)];
                self.played += piece.len();
                got += piece.len();
                if !take(piece) {
                    self.ended_early = true;
                    return Ok(false);
                }
            } else {
                if self.runs_out {
                    return Ok(true);
                }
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
    let mut device = OurAnalyser::new(firmware, dla_info());
    // the fake's threshold is there at once; tests/threshold.rs looks at the waits
    device.pause = |_| {};
    // A real run starts at a random number. Here the first trigger table is number 1, so that
    // it is never the 7 the old answers of tests/table.rs hold (#538).
    device.nonce = 0;
    device
}

fn dla_info() -> DeviceInfo {
    DeviceInfo {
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
        needs_firmware: false,
    }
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
    // the start: 10 clocks a sample, 16 channels; the inputs design's word for 1.6 V
    let word = fpga_wire::rate_word(10, Width::W16);
    assert_eq!(bench.fake.chip.sent[0], (1, vec![word, InputsSetting::AT_1V6.word()]));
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

// ---------------------------------------------------------------- long captures

/// A block of 32 channels that holds one run, as a design sends a quiet signal: `count` samples
/// of `value`, from index `first`, with block number `sequence`. Built from the layout
/// (`docs/packed-stream.md`), so that a capture of 2^40 samples is a few hundred blocks.
fn quiet_block(sequence: u32, first: u64, value: u32, count: u64, last: bool) -> Packed {
    let mut block = [0u32; BLOCK_WORDS];
    // width 32 (code 2), the payload is runs, and the last-block flag
    block[0] = (MAGIC << 16) | (VERSION << 8) | 2 | 1 << 2 | u32::from(last) << 3;
    block[1] = sequence;
    block[2] = u32::try_from(first & 0xFFFF_FFFF).unwrap();
    block[3] = u32::try_from(first >> 32).unwrap();
    block[4] = value;
    block[5] = u32::try_from(count - 1).unwrap();
    block[254] = 2;
    block[255] = crc32(&block[..255]);
    block
}

#[test]
fn what_this_path_counts_is_the_stores_ceiling_not_the_stock_protocols_five_bytes() {
    let caps = capabilities(32);
    assert_eq!(caps.max_samples, Some((1 << 53) - 1));
    assert!(caps.max_samples > Some((1 << 40) - 1), "the stock protocol's field does not apply here");
    assert!(caps.limits.iter().all(|limit| limit.max_samples.is_none()));
    // one fewer than the store holds, so that it is exact as a JavaScript number
    assert_eq!(MAX_SAMPLES + 1, logica_core::store::MAX_SAMPLES);
    let mut bench = Bench::new(MODEL_DLA32, &[]);
    let mut device = analyser(&mut bench);
    device.configure(&stream_config(vec![0], 100e6, 1 << 41)).expect("past 2^40 is allowed here");
    device.configure(&stream_config(vec![0], 100e6, MAX_SAMPLES)).expect("the ceiling itself");
    let error = device.configure(&stream_config(vec![0], 100e6, MAX_SAMPLES + 1)).unwrap_err();
    assert!(error.0.contains("at most 9007199254740991 samples"), "{}", error.0);
}

/// 258 blocks of 2^32 samples each, the value changing at every block: 2^40 + 2^33 samples.
fn past_2_40() -> (Vec<Packed>, u64) {
    let blocks = 258u32;
    let all: Vec<Packed> =
        (0..blocks).map(|n| quiet_block(n, u64::from(n) << 32, n % 2, 1 << 32, n + 1 == blocks)).collect();
    (all, u64::from(blocks) << 32)
}

#[test]
fn a_capture_runs_past_2_40_samples_through_reader_decoder_and_feeder() {
    let (blocks, wanted) = past_2_40();
    assert!(wanted > 1 << 40);
    let feeder = Feeder::new(vec![0], vec![info(0)], 100e6, wanted);
    let mut intake = Intake::new(Width::W32, StartRule::FromZero, feeder);
    let mut sink = Recorder::default();
    // in pieces that cut the blocks anywhere
    let bytes: Vec<u8> = blocks.iter().flat_map(block_to_bytes).collect();
    for piece in bytes.chunks(1_500) {
        intake.push(piece, &mut sink).unwrap();
    }
    assert!(intake.feeder.done());
    assert_eq!(intake.feeder.samples(), wanted);
    assert_eq!(sink.end, wanted);
    assert_eq!(sink.edges[0].len(), 257, "one edge where each block differs from the one before");
    assert_eq!(sink.edges[0][0], 1 << 32);
    assert_eq!(*sink.edges[0].last().unwrap(), 257 << 32);
    assert!(sink.edges[0].last().unwrap() > &(1 << 40), "an edge past 2^40");
    assert_eq!(intake.feeder.lost, Losses::default());
    assert_eq!(intake.feeder.loss_note(), None);
}

#[test]
fn a_capture_of_the_analyser_past_2_40_samples_ends_with_a_note_that_says_why() {
    let (blocks, wanted) = past_2_40();
    let mut bench = Bench::new(MODEL_DLA32, &blocks);
    let mut sink = Recorder::default();
    {
        let mut device = analyser(&mut bench);
        device.configure(&stream_config(vec![0, 31], 100e6, wanted)).unwrap();
        let outcome = device.run(&mut sink, &StopSignal::new()).unwrap();
        assert_eq!(outcome, RunOutcome { samples: wanted, stopped: false });
    }
    assert!(bench.ended_early);
    let note = sink.notes.iter().find(|note| note.contains("The capture ended")).expect("a note");
    assert!(note.contains(&format!("at the {wanted} samples asked for (3.1 h)")), "{note}");
    assert!(!note.contains("most"), "this was not a limit: {note}");
}

/// Block numbers across the wrap of the 32-bit number, with blocks lost just before and just
/// after it. The first blocks hop over numbers that are declared lost (a jump of up to 2^31 - 1
/// is a loss, not a replay), because 2^32 blocks are not played in a test.
fn across_the_wrap() -> Vec<Packed> {
    let numbers: [u32; 11] =
        [0, (1 << 31) - 1, u32::MAX - 4, u32::MAX - 3, u32::MAX - 1, u32::MAX, 0, 2, 3, 4, 5];
    // each block holds 1,000 samples; lost blocks are 1,000 samples each
    let mut first = 0u64;
    let mut expected = 0u32;
    let mut blocks = Vec::new();
    for (place, &number) in numbers.iter().enumerate() {
        first += u64::from(number.wrapping_sub(expected)) * 1_000;
        blocks.push(quiet_block(number, first, u32::from(place % 2 == 1), 1_000, place + 1 == numbers.len()));
        first += 1_000;
        expected = number.wrapping_add(1);
    }
    blocks
}

#[test]
fn the_block_number_wraps_and_a_lost_block_either_side_is_counted_once() {
    let blocks = across_the_wrap();
    let mut decoder = Decoder::new(Width::W32);
    let taken: Vec<_> = blocks.iter().map(|block| decoder.take(block, &mut |_| {}).unwrap()).collect();
    let lost: Vec<u32> = taken.iter().map(|t| t.gap.map_or(0, |gap| gap.blocks)).collect();
    // hop, hop, in order, one lost before the wrap, in order, the wrap itself, one lost after it
    assert_eq!(lost, [0, (1 << 31) - 2, (1 << 31) - 5, 0, 1, 0, 0, 1, 0, 0, 0]);
    assert_eq!(taken[5].sequence, u32::MAX);
    assert_eq!((taken[6].sequence, taken[6].gap), (0, None), "block 0 again follows block 2^32 - 1");
    assert_eq!(taken[6].start, taken[5].start, "block 0 after the wrap does not set the start again");
    // each gap is where the blocks before it end
    assert!(taken.iter().filter_map(|t| t.gap).all(|gap| gap.samples == u64::from(gap.blocks) * 1_000));

    // what the feeder makes of it
    let feeder = Feeder::new(vec![0], vec![info(0)], 100e6, u64::MAX);
    let mut intake = Intake::new(Width::W32, StartRule::FromZero, feeder);
    let mut sink = Recorder::default();
    for block in &blocks {
        intake.push(&block_to_bytes(block), &mut sink).unwrap();
    }
    let lost = &intake.feeder.lost;
    assert_eq!(lost.blocks, ((1u64 << 31) - 2) + ((1 << 31) - 5) + 1 + 1);
    assert_eq!(lost.places, 4);
    assert_eq!(lost.numbers, [(1, (1 << 31) - 2), (1 << 31, u32::MAX - 5), (u32::MAX - 2, u32::MAX - 2)]);
    let note = intake.feeder.loss_note().unwrap();
    assert!(note.contains("and more"), "{note}");
    assert_eq!(sink.end, intake.feeder.samples());
    assert_eq!(intake.feeder.samples(), 11_000 + lost.samples, "every sample is accounted for, none twice");
}

#[test]
fn the_reader_finds_the_next_block_across_the_wrap_after_a_damaged_one() {
    let mut blocks = across_the_wrap();
    // the block with the last number before the wrap is damaged, and garbage follows it
    blocks[5][10] ^= 1;
    let mut bytes: Vec<u8> = Vec::new();
    for (place, block) in blocks.iter().enumerate() {
        bytes.extend_from_slice(&block_to_bytes(block));
        if place == 5 {
            bytes.extend_from_slice(&[0x5A; 333]);
        }
    }
    let feeder = Feeder::new(vec![0], vec![info(0)], 100e6, u64::MAX);
    let mut intake = Intake::new(Width::W32, StartRule::FromZero, feeder);
    let mut sink = Recorder::default();
    for piece in bytes.chunks(777) {
        intake.push(piece, &mut sink).unwrap();
    }
    let lost = &intake.feeder.lost;
    assert!(lost.skipped_bytes >= 1024 + 333, "the damaged block and the garbage were passed over");
    // block 2^32 - 1 never arrived: it is a gap before block 0, and the number says so
    assert_eq!(lost.places, 5, "two hops, a block lost before the wrap, the damaged one and one after it");
    assert_eq!(lost.numbers[2], (u32::MAX - 2, u32::MAX - 2), "block 2^32 - 3 is the first of the late ones");
    assert_eq!(lost.blocks, ((1u64 << 31) - 2) + ((1 << 31) - 5) + 1 + 1 + 1);
    // and the capture went on past the wrap to its last block
    assert_eq!(intake.feeder.samples(), 10_000 + lost.samples);
}

#[test]
fn a_capture_that_ends_at_its_length_says_so_and_at_a_limit_says_why() {
    let blocks: Vec<Packed> =
        (0..4).map(|n| quiet_block(n, u64::from(n) * 1_000, n % 2, 1_000, n == 3)).collect();
    let mut bench = Bench::new(MODEL_DLA32, &blocks);
    let mut sink = Recorder::default();
    {
        let mut device = analyser(&mut bench);
        device.configure(&stream_config(vec![0, 31], 1e6, 3_000)).unwrap();
        device.run(&mut sink, &StopSignal::new()).unwrap();
    }
    assert_eq!(sink.notes, ["The capture ended at the 3000 samples asked for (3.000 ms)."]);

    let at_the_ceiling = count_note(MAX_SAMPLES, 100e6, Some("the most there is"));
    assert_eq!(at_the_ceiling.level, NoteLevel::Info);
    assert_eq!(
        at_the_ceiling.message,
        "The capture ended at 9007199254740991 samples (2.9 years), the most there is."
    );
    assert_eq!(lasted(500, 1e6), "0.500 ms");
    assert_eq!(lasted(90_000_000, 1e6), "90.0 s");
    assert_eq!(lasted(600_000_000, 1e6), "10.0 min");
    assert_eq!(lasted(1_099_511_627_776, 1e8), "3.1 h");
    assert_eq!(lasted(1_099_511_627_776, 1e6), "12.7 days");
}

#[test]
fn a_capture_that_the_relay_cut_short_says_so_and_is_not_called_a_stop() {
    // firmware whose relay has a count: the one installed before the relay until stopped
    let blocks: Vec<Packed> =
        (0..3).map(|n| quiet_block(n, u64::from(n) * 1_000, n % 2, 1_000, false)).collect();
    let mut bench = Bench::new(MODEL_DLA32, &blocks);
    bench.fake.older = true;
    bench.runs_out = true;
    let mut sink = Recorder::default();
    let outcome = {
        let mut device = analyser(&mut bench);
        device.configure(&stream_config(vec![0, 31], 1e6, 1_000_000)).unwrap();
        device.run(&mut sink, &StopSignal::new()).unwrap()
    };
    assert_eq!(outcome.samples, 3_000);
    let note = sink.notes.iter().find(|note| note.contains("relay")).expect("a note");
    assert!(note.contains("4294967292 blocks"), "{note}");
    assert!(note.contains("ended at 3000 samples"), "{note}");

    assert_eq!(bench.fake.streams.last().map(|stream| stream.bursts), Some(RELAY_BURSTS), "a count");

    // when the person stopped it, the relay did not end it
    let mut bench = Bench::new(MODEL_DLA32, &blocks);
    bench.fake.older = true;
    bench.runs_out = true;
    let stop = StopSignal::new();
    stop.stop();
    let mut sink = Recorder::default();
    {
        let mut device = analyser(&mut bench);
        device.configure(&stream_config(vec![0, 31], 1e6, 1_000_000)).unwrap();
        device.run(&mut sink, &stop).unwrap();
    }
    assert!(!sink.notes.iter().any(|note| note.contains("relay")));
}

#[test]
fn firmware_that_relays_until_stopped_is_asked_for_no_count_and_the_capture_ends_it() {
    let blocks: Vec<Packed> =
        (0..3).map(|n| quiet_block(n, u64::from(n) * 1_000, n % 2, 1_000, false)).collect();
    let mut bench = Bench::new(MODEL_DLA32, &blocks);
    let mut sink = Recorder::default();
    let outcome = {
        let mut device = analyser(&mut bench);
        device.configure(&stream_config(vec![0, 31], 1e6, 2_500)).unwrap();
        device.run(&mut sink, &StopSignal::new()).unwrap()
    };
    assert_eq!(outcome, RunOutcome { samples: 2_500, stopped: false });
    let relay = bench.fake.streams.last().copied().expect("a relay was asked for");
    assert!(relay.relay);
    assert_eq!((relay.packets, relay.bursts), (PACKETS, 0), "no count: until stopped");
    assert!(bench.ended_early, "the host ended the relay once the capture had its samples");
    assert!(!sink.notes.iter().any(|note| note.contains("relay")), "{:?}", sink.notes);
    assert_eq!(bench.fake.chip.sent.last(), Some(&(2, vec![0])), "the design was stopped");
}

#[test]
fn a_relay_until_stopped_ends_at_the_persons_stop_and_the_analyser_takes_the_next_capture() {
    let blocks: Vec<Packed> =
        (0..3).map(|n| quiet_block(n, u64::from(n) * 1_000, n % 2, 1_000, false)).collect();
    let mut bench = Bench::new(MODEL_DLA32, &blocks);
    // even a relay that would run out is not called cut short when it has no count
    bench.runs_out = true;
    let stop = StopSignal::new();
    stop.stop();
    let mut device = analyser(&mut bench);
    for round in 0..3 {
        let mut sink = Recorder::default();
        device.configure(&stream_config(vec![0, 31], 1e6, 1_000_000)).unwrap();
        let outcome = device.run(&mut sink, &stop).unwrap();
        assert!(outcome.stopped, "round {round}");
        assert!(!sink.notes.iter().any(|note| note.contains("relay")), "round {round}: {:?}", sink.notes);
    }
    drop(device);
    assert_eq!(bench.fake.streams.len(), 3, "each capture asked for its own relay");
    assert!(bench.fake.streams.iter().all(|stream| stream.relay && stream.bursts == 0));
    let stops = bench.fake.chip.sent.iter().filter(|(kind, _)| *kind == 2).count();
    assert_eq!(stops, 3, "the design was stopped after each");
}

fn fast_design() -> crate::design::Report {
    use crate::design::{Memory, Mode, Report};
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
        window_words: Some(4_096),
        memory: Some(Memory { present: true, calibrated: true, mebibytes: 512 }),
        rates_offered: None,
        features: Default::default(),
    }
}

#[test]
fn four_chosen_inputs_at_1_gs_s_are_started_with_a_lane_map_and_come_back_on_their_own_channels() {
    // inputs 20 and 5 chosen: lanes 0 and 1 (in the order of the inputs), plus two spare lanes.
    // Lane 0 (input 5) toggles every 10 samples, lane 1 (input 20) is high from sample 100.
    let mut blocks = Vec::new();
    let mut encoder = Encoder::new(Width::W4);
    for index in 0..20_000u64 {
        encoder.push(u32::from(index / 10 % 2 == 1) | u32::from(index >= 100) << 1, &mut |b| blocks.push(*b));
    }
    encoder.finish(&mut |block| blocks.push(*block));
    let mut bench = Bench::new(MODEL_DLA32, &blocks);
    let mut sink = Recorder::default();
    {
        let mut device = analyser(&mut bench).with_report(fast_design());
        // the capabilities are the design's: 4 channels at 1 GS/s
        assert_eq!(device.capabilities().limits[0].max_rate_hz, 1e9);
        let mut config = stream_config(vec![20, 5], 1e9, 10_000);
        config.trigger = Some(level(&[(20, TriggerKind::High)]));
        device.configure(&config).unwrap();
        // five channels do not fit the 1 GS/s mode
        let error = device.configure(&stream_config(vec![0, 1, 2, 3, 4], 1e9, 100)).unwrap_err();
        assert!(error.0.contains("1 GS/s is not available with 5 channels"), "{error}");
        device.configure(&stream_config(vec![20, 5], 1e9, 10_000)).unwrap();
        let outcome = device.run(&mut sink, &StopSignal::new()).unwrap();
        assert_eq!(outcome.samples, 10_000);
    }
    let sent = &bench.fake.chip.sent[0];
    assert_eq!(sent.0, 1);
    let word = fpga_wire::rate_word(1, Width::W4);
    assert_eq!(word, 0x0300_0001);
    let map = fpga_wire::LaneMap::new(&[5, 20, 0, 1]).unwrap();
    assert_eq!(sent.1[0], word, "1 ns a sample, four channels");
    assert_eq!(sent.1[2..6], [0, 0, 0, 0], "no trigger: one that waits for nothing");
    assert_eq!(sent.1[6..], map.words());
    assert_eq!(sent.1.len(), 9);
    // slot 0 is channel 20 = lane 1, slot 1 is channel 5 = lane 0
    assert_eq!(sink.edges[0], [100]);
    assert_eq!(sink.edges[1][..3], [10, 20, 30]);
    assert_eq!(sink.initial, [Level::Low, Level::Low]);
}

#[test]
fn a_start_for_the_first_inputs_has_no_lane_map_and_a_trigger_names_lanes() {
    let mut blocks = Vec::new();
    let mut encoder = Encoder::new(Width::W8);
    for _ in 0..100 {
        encoder.push(0, &mut |b| blocks.push(*b));
    }
    encoder.finish(&mut |block| blocks.push(*block));
    let mut bench = Bench::new(MODEL_DLA32, &blocks);
    {
        let mut device = analyser(&mut bench).with_report(fast_design());
        let mut config = stream_config(vec![0, 1, 2, 3, 4, 5, 6, 7], 500e6, 100);
        config.trigger = Some(level(&[(6, TriggerKind::Rising)]));
        device.configure(&config).unwrap();
        device.run(&mut Recorder::default(), &StopSignal::new()).unwrap();
    }
    let sent = &bench.fake.chip.sent[0];
    assert_eq!(sent.1[0], fpga_wire::rate_word(2, Width::W8), "2 ns a sample");
    assert_eq!(sent.1.len(), 6, "the start as every design reads it");
    assert_eq!(sent.1[2..5], [1 << 6, 1 << 6, 1 << 6]);
}

#[test]
fn a_design_that_did_not_report_takes_4_and_not_40_megasamples() {
    let mut bench = Bench::new(MODEL_DLA32, &[]);
    {
        let mut device = analyser(&mut bench);
        assert!(device.capabilities().rates_hz.contains(&4e6));
        let error = device.configure(&stream_config(vec![0], 40e6, 100)).unwrap_err();
        assert!(error.0.contains("40 MS/s"), "{error}");
        device.configure(&stream_config(vec![0], 4e6, 100)).unwrap();
        // nothing comes from this bench: only the start is looked at
        assert!(device.run(&mut Recorder::default(), &StopSignal::new()).is_err());
    }
    let word = fpga_wire::rate_word(25, Width::W8);
    assert_eq!(bench.fake.chip.sent[0], (1, vec![word, InputsSetting::AT_1V6.word()]));
}

#[test]
fn a_design_that_reports_no_window_refuses_a_trigger_and_nothing_is_sent() {
    let mut bench = Bench::new(MODEL_DLA32, &[]);
    {
        let report = crate::design::Report { window_words: None, ..fast_design() };
        let mut device = analyser(&mut bench).with_report(report);
        assert_eq!(device.capabilities().trigger_levels, 0);
        let mut config = stream_config(vec![0, 1, 2, 3], 500e6, 100);
        config.trigger = Some(level(&[(0, TriggerKind::Rising)]));
        let error = device.configure(&config).unwrap_err();
        assert!(error.0.contains("no hardware trigger"), "{error}");
        assert!(device.run(&mut Recorder::default(), &StopSignal::new()).is_err(), "nothing configured");
    }
    assert!(bench.fake.chip.sent.is_empty(), "nothing went to the design");
    // with a window, and with no report at all, there is one level
    let device = analyser(&mut bench).with_report(fast_design());
    assert_eq!(device.capabilities().trigger_levels, 1);
    drop(device);
    assert_eq!(analyser(&mut bench).capabilities().trigger_levels, 1);
}

#[test]
fn a_design_that_did_not_report_is_started_as_before() {
    let mut bench = Bench::new(MODEL_DLA32, &[]);
    let mut device = analyser(&mut bench);
    assert_eq!(device.capabilities().limits.len(), 1);
    assert_eq!(device.capabilities().limits[0].max_rate_hz, 100e6);
    assert!(
        device.configure(&stream_config(vec![0, 1, 2, 3], 1e9, 100)).is_err(),
        "no 1 GS/s without a report"
    );
    // and a report that offers nothing changes nothing
    let nothing = crate::design::Report {
        memory: None,
        modes: vec![crate::design::Mode {
            lanes: 4,
            needs_memory: true,
            least_divide: 1,
            only_top: false,
            folds: false,
        }],
        ..fast_design()
    };
    let device = analyser(&mut bench).with_report(nothing);
    assert_eq!(device.capabilities().limits[0].max_rate_hz, 100e6);
}
