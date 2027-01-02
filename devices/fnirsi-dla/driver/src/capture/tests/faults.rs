//! What a capture does when the analyser or the link fails, step by step: it must neither
//! panic nor hang, keep the samples that came before, say what happened and why, and leave
//! the analyser so that a new capture can start. Every wait here is bounded: the bench fails
//! a test that would wait for ever.

use super::*;
use logica_dla_firmware::commands::LINK_USB2;

/// What goes wrong with one command (counted from the first one sent, the version request).
#[derive(Clone)]
enum Fault {
    /// The analyser is gone: this and every later transfer fails.
    Unplugged,
    /// The command is not taken within the link's time; the link stays.
    NotTaken,
    /// The command is not answered.
    Silent,
    /// The firmware refuses with this reason (the command is not carried out).
    Refuses(u8),
    /// An answer that is not a reply.
    Garbage,
    /// The link falls back to USB 2 before the firmware sees this command.
    FallsToUsb2,
}

/// What goes wrong with the stream after `after` bytes of it came.
#[derive(Clone, Copy)]
enum StreamFault {
    Unplugged,
    Stalled,
    /// A block came damaged from the FPGA: the firmware halts the endpoint and says why.
    Damaged,
    /// One piece that is not whole blocks.
    Short,
    /// Nothing more comes, and the reads wait on.
    Silent,
    /// The same, after a frame that the firmware saw damaged and nothing followed.
    DamagedThenSilent,
}

struct Faulty {
    bench: Bench,
    sends: usize,
    /// The command codes sent, in order.
    log: Vec<u8>,
    command_fault: Option<(usize, Fault)>,
    stream_fault: Option<(usize, StreamFault)>,
    gone: bool,
    silent_reply: bool,
    reply: Option<Vec<u8>>,
    /// Reads of the stream that were cancelled or ended by the reader.
    stream_reads: u32,
    /// The program is held up for so long when the stream's fault comes, on this clock.
    held_up: Option<(Arc<Mutex<Duration>>, Duration)>,
}

fn unplugged() -> DeviceError {
    DeviceError::new("The analyser is not connected any more.")
}

impl Faulty {
    fn new(blocks: &[Packed]) -> Self {
        Self {
            bench: Bench::new(MODEL_DLA32, blocks),
            sends: 0,
            log: Vec::new(),
            command_fault: None,
            stream_fault: None,
            gone: false,
            silent_reply: false,
            reply: None,
            stream_reads: 0,
            held_up: None,
        }
    }

    fn with(mut self, at: usize, fault: Fault) -> Self {
        self.command_fault = Some((at, fault));
        self
    }

    fn with_stream(mut self, after: usize, fault: StreamFault) -> Self {
        self.stream_fault = Some((after, fault));
        self
    }
}

impl Link for &mut Faulty {
    fn gone(&mut self) -> bool {
        self.gone
    }

    fn send(&mut self, command: &[u8]) -> Result<(), DeviceError> {
        if self.gone {
            return Err(unplugged());
        }
        let at = self.sends;
        self.sends += 1;
        self.log.push(command[1]);
        self.reply = None;
        self.silent_reply = false;
        match self.command_fault.clone() {
            Some((when, fault)) if when == at => {
                self.command_fault = None;
                match fault {
                    Fault::Unplugged => {
                        self.gone = true;
                        return Err(unplugged());
                    }
                    Fault::NotTaken => {
                        return Err(DeviceError::new(
                            "The analyser did not take the command within 2 seconds.",
                        ));
                    }
                    Fault::Silent => {
                        self.silent_reply = true;
                        return Ok(());
                    }
                    Fault::Refuses(reason) => {
                        let mut reply = vec![0; 64];
                        reply[..4].copy_from_slice(&[0x0A, command[1], 0, reason]);
                        self.reply = Some(reply);
                        return Ok(());
                    }
                    Fault::Garbage => {
                        self.reply = Some(vec![0xFF; 64]);
                        return Ok(());
                    }
                    Fault::FallsToUsb2 => self.bench.fake.commands.set_link(LINK_USB2),
                }
            }
            _ => {}
        }
        (&mut self.bench.fake).send(command)
    }

    fn receive(&mut self, timeout: Duration) -> Result<Option<Vec<u8>>, DeviceError> {
        if self.gone {
            return Err(unplugged());
        }
        if self.silent_reply {
            return Ok(None);
        }
        if let Some(reply) = self.reply.take() {
            return Ok(Some(reply));
        }
        (&mut self.bench.fake).receive(timeout)
    }

    fn read_stream(
        &mut self,
        _endpoint: u8,
        total: usize,
        _chunk: usize,
        _timeout: Duration,
        take: &mut dyn FnMut(&[u8]) -> bool,
    ) -> Result<bool, DeviceError> {
        if self.gone {
            return Err(unplugged());
        }
        let mut got = 0;
        let mut quiet = 0;
        let mut short_done = false;
        while got < total {
            if let Some((after, fault)) = self.stream_fault
                && self.bench.played >= after
            {
                if let Some((clock, held)) = self.held_up.take() {
                    *clock.lock().unwrap() += held;
                }
                match fault {
                    StreamFault::Unplugged => {
                        self.gone = true;
                        return Err(DeviceError::new(format!(
                            "The stream failed after {got} of {total} bytes (the analyser is not connected any more)."
                        )));
                    }
                    StreamFault::Stalled | StreamFault::Damaged => {
                        self.stream_fault = None;
                        if matches!(fault, StreamFault::Damaged) {
                            self.bench.fake.commands.relay_damaged();
                        }
                        return Err(DeviceError::new(format!(
                            "The stream failed after {got} of {total} bytes (the endpoint stalled)."
                        )));
                    }
                    StreamFault::Short if !short_done => {
                        short_done = true;
                        self.stream_fault = None;
                        // 1,000 bytes: not a whole block
                        let piece = self.bench.stream[self.bench.played..][..1000].to_vec();
                        self.bench.played += 1000;
                        got += piece.len();
                        if !take(&piece) {
                            self.stream_reads += 1;
                            return Ok(false);
                        }
                        continue;
                    }
                    StreamFault::Short => {}
                    StreamFault::Silent | StreamFault::DamagedThenSilent => {
                        if matches!(fault, StreamFault::DamagedThenSilent) {
                            self.bench.fake.commands.relay_damaged();
                        }
                        quiet += 1;
                        assert!(quiet < 1_000, "the capture does not end although nothing comes");
                        if !take(&[]) {
                            self.stream_reads += 1;
                            return Ok(false);
                        }
                        continue;
                    }
                }
            }
            if self.bench.played < self.bench.stream.len() {
                let end = self.bench.stream.len().min(self.bench.played + 4 * BLOCK_BYTES);
                let end = match self.stream_fault {
                    Some((after, _)) if self.bench.played < after => end.min(after),
                    _ => end,
                };
                let piece = self.bench.stream[self.bench.played..end].to_vec();
                self.bench.played = end;
                got += piece.len();
                if !take(&piece) {
                    self.stream_reads += 1;
                    return Ok(false);
                }
            } else {
                quiet += 1;
                assert!(quiet < 1_000, "the capture does not end although nothing comes");
                if !take(&[]) {
                    self.stream_reads += 1;
                    return Ok(false);
                }
            }
        }
        Ok(true)
    }
}

/// The blocks of a design that sends line 9 toggling every 10 samples, 16 channels.
fn blocks_of(samples: u64) -> Vec<Packed> {
    let mut blocks = Vec::new();
    let mut encoder = Encoder::new(Width::W16);
    for index in 0..samples {
        encoder.push(u32::from(index / 10 % 2 == 1) << 9, &mut |block| blocks.push(*block));
    }
    encoder.finish(&mut |block| blocks.push(*block));
    blocks
}

fn device(faulty: &mut Faulty) -> OurAnalyser<&mut Faulty> {
    let firmware = Firmware::identify(faulty).unwrap();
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
        needs_firmware: false,
    };
    let mut device = OurAnalyser::new(firmware, info);
    device.pause = |_| {};
    device
}

/// The sends of a capture, by index: 0 and 1 are the identification, then the HSPI block on,
/// the design's start, the relay, the design's stop and the HSPI block off.
const HSPI_ON: usize = 2;
const START: usize = 3;
const RELAY: usize = 4;
const STOP: usize = 5;

fn run(
    device: &mut OurAnalyser<&mut Faulty>,
    sink: &mut Recorder,
    stop: &StopSignal,
) -> Result<RunOutcome, DeviceError> {
    device.configure(&stream_config(vec![9], 10e6, 1_000_000)).unwrap();
    device.run(sink, stop)
}

/// The analyser is left so that nothing drives the FPGA: the design was told to stop and
/// the HSPI block is off.
fn assert_quiet(faulty: &Faulty) {
    assert!(faulty.bench.fake.chip.link.is_none(), "the HSPI block is still on: {:?}", faulty.log);
}

#[test]
fn a_clean_capture_sends_what_the_other_tests_count_on() {
    let mut faulty = Faulty::new(&blocks_of(20_000));
    let mut sink = Recorder::default();
    let outcome = {
        let mut device = device(&mut faulty);
        device.configure(&stream_config(vec![9], 10e6, 5_000)).unwrap();
        device.run(&mut sink, &StopSignal::new()).unwrap()
    };
    assert_eq!(outcome, RunOutcome { samples: 5_000, stopped: false });
    assert_eq!(faulty.log, [0x81, 0xD0, 0xDC, 0xDC, 0xDB, 0xDC, 0xDC], "the indexes above");
}

#[test]
fn every_step_of_a_start_that_fails_ends_the_capture_with_a_reason_and_leaves_the_analyser_quiet() {
    let refuses = [
        ("refused: the FPGA has no supply", Fault::Refuses(3), "refused"),
        ("garbage", Fault::Garbage, "not its reply"),
        ("no answer", Fault::Silent, "did not answer"),
        ("not taken", Fault::NotTaken, "did not take the command"),
        ("unplugged", Fault::Unplugged, "not connected"),
        ("USB 2", Fault::FallsToUsb2, "refused"),
    ];
    for at in [HSPI_ON, START, RELAY] {
        for (what, fault, says) in &refuses {
            // falling back to USB 2 is only refused by the relay
            if matches!(fault, Fault::FallsToUsb2) && at != RELAY {
                continue;
            }
            let mut faulty = Faulty::new(&blocks_of(20_000)).with(at, fault.clone());
            let mut sink = Recorder::default();
            let error = {
                let mut device = device(&mut faulty);
                run(&mut device, &mut sink, &StopSignal::new()).unwrap_err()
            };
            assert!(error.0.contains(says), "step {at}, {what}: {}", error.0);
            assert!(error.0.ends_with('.'), "a sentence: {}", error.0);
            assert_eq!(sink.end, 0, "step {at}, {what}: nothing was captured");
            if at == HSPI_ON || matches!(fault, Fault::Unplugged) {
                continue;
            }
            assert_quiet(&faulty);
        }
    }
}

#[test]
fn a_design_start_that_fails_is_followed_by_the_stop_that_the_design_may_need() {
    // the start went out but its reply did not come: the design may be running
    let mut faulty = Faulty::new(&blocks_of(20_000)).with(START, Fault::Silent);
    {
        let mut device = device(&mut faulty);
        run(&mut device, &mut Recorder::default(), &StopSignal::new()).unwrap_err();
    }
    assert_eq!(faulty.bench.fake.chip.sent.last(), Some(&(2, vec![0])), "the stop reached the design");
    assert_quiet(&faulty);
}

#[test]
fn a_link_that_falls_back_to_usb_2_is_refused_by_the_firmware_and_says_why() {
    let mut faulty = Faulty::new(&blocks_of(20_000)).with(RELAY, Fault::FallsToUsb2);
    let error = {
        let mut device = device(&mut faulty);
        run(&mut device, &mut Recorder::default(), &StopSignal::new()).unwrap_err()
    };
    assert!(error.0.contains("0xDB"), "{}", error.0);
    assert!(error.0.contains("USB 3"), "the reason names the link: {}", error.0);
    assert_eq!(faulty.bench.fake.chip.sent.last(), Some(&(2, vec![0])), "the design was stopped");
    assert_quiet(&faulty);
}

#[test]
fn an_analyser_unplugged_mid_capture_keeps_what_came_and_says_so() {
    // three pieces of four blocks come, then the cable is pulled
    let mut faulty = Faulty::new(&blocks_of(200_000)).with_stream(12 * BLOCK_BYTES, StreamFault::Unplugged);
    let mut sink = Recorder::default();
    let started = std::time::Instant::now();
    let error = {
        let mut device = device(&mut faulty);
        run(&mut device, &mut sink, &StopSignal::new()).unwrap_err()
    };
    assert!(started.elapsed() < Duration::from_secs(5));
    assert!(error.0.contains("not connected"), "{}", error.0);
    assert!(sink.end > 0, "the samples before the failure were handed over");
    assert!(!sink.edges[0].is_empty());
    // the stop and the HSPI off were tried, and failed without a word
    assert_eq!(faulty.log.last(), Some(&0xDB), "nothing was sent after the unplug");
}

#[test]
fn a_capture_that_fails_says_what_was_dropped_before_that() {
    let (mut blocks, mut encoder) = (Vec::new(), Encoder::new(Width::W16));
    for index in 0..3_000u64 {
        encoder.push(u32::from(index % 3 == 1) << 9, &mut |b| blocks.push(*b));
    }
    encoder.drop_samples(1_000, &mut |b| blocks.push(*b));
    let before = blocks.len();
    for index in 4_000..40_000u64 {
        encoder.push(u32::from(index % 3 == 1) << 9, &mut |b| blocks.push(*b));
    }
    for (fault, says) in [
        (StreamFault::Unplugged, "not connected"),
        (StreamFault::Stalled, "stalled"),
        (StreamFault::Silent, "stopped sending"),
    ] {
        // the drop is known once the block after it came, and that is what the capture holds of it
        for (came, reported) in [(before, false), (before + 4, true)] {
            let mut faulty = Faulty::new(&blocks).with_stream(came * BLOCK_BYTES, fault);
            let mut sink = Recorder::default();
            let error = run(&mut device(&mut faulty), &mut sink, &StopSignal::new()).unwrap_err();
            assert!(error.0.contains(says), "{}", error.0);
            let note = sink.notes.iter().find(|note| note.contains("dropped 1000 samples in one place"));
            assert_eq!(note.is_some(), reported, "{says}, {came} blocks: {:?}", sink.notes);
            assert_eq!(sink.end > 3_000, reported, "{says}, {came} blocks: {}", sink.end);
        }
    }
}

#[test]
fn a_stalled_stream_endpoint_ends_the_capture_keeps_the_samples_and_a_new_capture_starts() {
    let mut faulty = Faulty::new(&blocks_of(200_000)).with_stream(12 * BLOCK_BYTES, StreamFault::Stalled);
    let mut sink = Recorder::default();
    {
        let mut device = device(&mut faulty);
        let error = run(&mut device, &mut sink, &StopSignal::new()).unwrap_err();
        assert!(error.0.contains("stalled"), "{}", error.0);
        assert!(sink.end > 0, "the samples before the stall were kept");
    }
    assert_quiet(&faulty);
    // a new capture on the same link, as after the endpoint was started again
    faulty.bench.played = 0;
    let mut sink = Recorder::default();
    let mut device = device(&mut faulty);
    device.configure(&stream_config(vec![9], 10e6, 20_000)).unwrap();
    let outcome = device.run(&mut sink, &StopSignal::new()).unwrap();
    assert_eq!(outcome, RunOutcome { samples: 20_000, stopped: false });
}

#[test]
fn a_block_damaged_inside_the_analyser_is_the_reason_said_for_that_capture_only() {
    let mut faulty = Faulty::new(&blocks_of(200_000)).with_stream(12 * BLOCK_BYTES, StreamFault::Damaged);
    let mut sink = Recorder::default();
    let mut device = device(&mut faulty);
    let error = run(&mut device, &mut sink, &StopSignal::new()).unwrap_err();
    assert!(error.0.contains("arrived damaged inside the analyser"), "{error}");
    assert!(!error.0.contains("stalled"), "{error}");
    assert!(sink.end > 0, "the samples before it were kept");
    // also when nothing came after that block, so that the stream only fell silent
    drop(device);
    faulty.bench.played = 0;
    let mut faulty = faulty.with_stream(12 * BLOCK_BYTES, StreamFault::DamagedThenSilent);
    let mut device = self::device(&mut faulty);
    let error = run(&mut device, &mut Recorder::default(), &StopSignal::new()).unwrap_err();
    assert!(error.0.contains("arrived damaged inside the analyser"), "{error}");
    // the next one fails for another reason, and says that one
    drop(device);
    assert_quiet(&faulty);
    faulty.bench.played = 0;
    let mut faulty = faulty.with_stream(12 * BLOCK_BYTES, StreamFault::Stalled);
    let mut device = self::device(&mut faulty);
    let error = run(&mut device, &mut Recorder::default(), &StopSignal::new()).unwrap_err();
    assert!(error.0.contains("stalled"), "{error}");
}

#[test]
fn a_piece_that_is_not_whole_blocks_is_joined_to_the_next_and_nothing_is_lost() {
    let mut faulty = Faulty::new(&blocks_of(200_000)).with_stream(8 * BLOCK_BYTES, StreamFault::Short);
    let mut sink = Recorder::default();
    let outcome = {
        let mut device = device(&mut faulty);
        device.configure(&stream_config(vec![9], 10e6, 200_000)).unwrap();
        device.run(&mut sink, &StopSignal::new()).unwrap()
    };
    assert_eq!(outcome, RunOutcome { samples: 200_000, stopped: false });
    assert_eq!(
        sink.notes,
        ["The capture ended at the 200000 samples asked for (20.000 ms)."],
        "the piece was cut, no byte was lost, and the only note says why it ended"
    );
    assert_quiet(&faulty);
}

#[test]
fn a_design_that_goes_silent_mid_capture_ends_it_after_the_silence_and_keeps_the_samples() {
    let mut faulty = Faulty::new(&blocks_of(200_000)).with_stream(8 * BLOCK_BYTES, StreamFault::Silent);
    let mut sink = Recorder::default();
    let error = {
        let mut device = device(&mut faulty);
        run(&mut device, &mut sink, &StopSignal::new()).unwrap_err()
    };
    assert!(error.0.contains("Nothing came from the analyser for 3 s"), "{}", error.0);
    assert!(sink.end > 0);
    assert_quiet(&faulty);
}

#[test]
fn a_damaged_block_is_a_gap_and_the_good_blocks_around_it_in_the_same_piece_are_kept() {
    let mut blocks = blocks_of(200_000);
    // the third block is damaged; it comes in the piece with the two good ones before it
    blocks[2][10] ^= 1;
    let mut faulty = Faulty::new(&blocks);
    let mut sink = Recorder::default();
    let outcome = {
        let mut device = device(&mut faulty);
        device.configure(&stream_config(vec![9], 10e6, 200_000)).unwrap();
        device.run(&mut sink, &StopSignal::new()).unwrap()
    };
    assert_eq!(outcome.samples, 200_000);
    assert!(sink.notes.iter().any(|note| note.contains("Blocks 2 did not arrive")), "{:?}", sink.notes);
    assert_quiet(&faulty);
}

#[test]
fn a_stream_that_is_nothing_but_garbage_ends_the_capture_after_a_megabyte_and_says_why() {
    // a design that sends bytes that are no blocks at all
    let junk = vec![0xA5u32; 256];
    let mut faulty = Faulty::new(&vec![junk.try_into().unwrap(); 3_000]);
    let mut sink = Recorder::default();
    let error = {
        let mut device = device(&mut faulty);
        run(&mut device, &mut sink, &StopSignal::new()).unwrap_err()
    };
    assert!(error.0.contains("could not be read on"), "{}", error.0);
    assert!(error.0.contains("in a row"), "{}", error.0);
    assert_quiet(&faulty);
}

/// A sink that raises the stop signal at its `n`th call.
struct StopsAt {
    inner: Recorder,
    stop: StopSignal,
    at: usize,
    calls: usize,
}

impl BlockSink for StopsAt {
    fn begin(&mut self, channels: &[ChannelInfo], initial: &[Level], rate: f64) -> Result<(), DeviceError> {
        self.calls += 1;
        if self.calls == self.at {
            self.stop.stop();
        }
        self.inner.begin(channels, initial, rate)
    }
    fn block(&mut self, block: Block<'_>) -> Result<(), DeviceError> {
        self.calls += 1;
        if self.calls == self.at {
            self.stop.stop();
        }
        self.inner.block(block)
    }
    fn note(&mut self, note: Note) {
        self.inner.note(note);
    }
    fn trigger(&mut self, at: Sample) {
        self.inner.trigger(at);
    }
}

#[test]
fn a_stop_at_any_point_ends_the_capture_cleanly_and_the_next_one_starts() {
    // Before the start, at the first sink call (begin), and at each call after it. The stages take
    // all of the stream that is there at once, so it holds the edges of more calls than that.
    let blocks = blocks_of(1_000_000);
    for at in 0..8 {
        let mut faulty = Faulty::new(&blocks);
        let stop = StopSignal::new();
        if at == 0 {
            stop.stop();
        }
        let mut sink = StopsAt { inner: Recorder::default(), stop: stop.clone(), at, calls: 0 };
        let outcome = {
            let mut device = device(&mut faulty);
            device.configure(&stream_config(vec![9], 10e6, 5_000_000)).unwrap();
            device.run(&mut sink, &stop).unwrap()
        };
        assert!(outcome.stopped, "stop at {at}: {outcome:?}");
        assert_eq!(outcome.samples, sink.inner.end, "stop at {at}: what was said to be known");
        assert_eq!(
            faulty.log[faulty.log.len() - 2..],
            [0xDC, 0xDC],
            "stop at {at}: the design and the block were stopped"
        );
        assert_quiet(&faulty);
        // and a capture after it
        faulty.bench.played = 0;
        let mut device = device_again(&mut faulty);
        let mut again = Recorder::default();
        device.configure(&stream_config(vec![9], 10e6, 5_000)).unwrap();
        let outcome = device.run(&mut again, &StopSignal::new()).unwrap();
        assert_eq!(outcome, RunOutcome { samples: 5_000, stopped: false }, "stop at {at}");
    }
}

fn device_again(faulty: &mut Faulty) -> OurAnalyser<&mut Faulty> {
    device(faulty)
}

#[test]
fn a_stop_after_the_last_sample_came_is_a_finished_capture() {
    let mut faulty = Faulty::new(&blocks_of(20_000));
    let stop = StopSignal::new();
    stop.stop();
    let mut sink = Recorder::default();
    let mut device = device(&mut faulty);
    device.configure(&stream_config(vec![9], 10e6, 100)).unwrap();
    let outcome = device.run(&mut sink, &stop).unwrap();
    // 100 samples fit the first piece: done, whether or not a stop came
    assert_eq!(outcome.samples, 100);
}

#[test]
fn a_stop_that_does_not_go_through_is_a_warning_and_not_the_end_of_the_capture() {
    let mut faulty = Faulty::new(&blocks_of(20_000)).with(STOP, Fault::NotTaken);
    let mut sink = Recorder::default();
    let outcome = {
        let mut device = device(&mut faulty);
        device.configure(&stream_config(vec![9], 10e6, 5_000)).unwrap();
        device.run(&mut sink, &StopSignal::new()).unwrap()
    };
    assert_eq!(outcome.samples, 5_000);
    assert!(sink.notes.iter().any(|note| note.contains("stop did not go")), "{:?}", sink.notes);
}

/// A link that answers the identification from a script, then fails.
struct Script {
    replies: Vec<Result<Option<Vec<u8>>, DeviceError>>,
    sent: Vec<Vec<u8>>,
}

impl Link for &mut Script {
    fn gone(&mut self) -> bool {
        false
    }

    fn send(&mut self, command: &[u8]) -> Result<(), DeviceError> {
        self.sent.push(command.to_vec());
        Ok(())
    }
    fn receive(&mut self, _timeout: Duration) -> Result<Option<Vec<u8>>, DeviceError> {
        if self.replies.is_empty() { Ok(None) } else { self.replies.remove(0) }
    }
}

fn version_reply(kind: u8) -> Vec<u8> {
    let mut reply = vec![0; 64];
    reply[..4].copy_from_slice(&[0x0A, 0x81, 1, 0x62]);
    reply[9] = kind;
    reply
}

fn describe_reply(protocol: u8, status: u8) -> Vec<u8> {
    let mut reply = vec![0; 64];
    reply[..3].copy_from_slice(&[0x0A, 0xD0, status]);
    reply[4] = protocol;
    reply
}

#[test]
fn a_device_that_does_not_identify_itself_as_our_firmware_is_not_taken_for_it() {
    type Replies = Vec<Result<Option<Vec<u8>>, DeviceError>>;
    let cases: Vec<(&str, Replies, &str)> = vec![
        ("an application of FNIRSI's", vec![Ok(Some(version_reply(1)))], "not as Logica's firmware"),
        (
            "a reply cut short",
            vec![Ok(Some(vec![0x0A, 0x81, 1, 0x62, 0, 0, 0, 0, 0, 3]))],
            "not as Logica's firmware",
        ),
        ("an empty reply", vec![Ok(Some(Vec::new()))], "not as Logica's firmware"),
        (
            "a newer protocol",
            vec![Ok(Some(version_reply(3))), Ok(Some(describe_reply(2, 1)))],
            "protocol version 2",
        ),
        (
            "protocol 0",
            vec![Ok(Some(version_reply(3))), Ok(Some(describe_reply(0, 1)))],
            "protocol version 0",
        ),
        (
            "a refused description",
            vec![Ok(Some(version_reply(3))), Ok(Some(describe_reply(1, 0)))],
            "refused",
        ),
        (
            "a description that is garbage",
            vec![Ok(Some(version_reply(3))), Ok(Some(vec![0xFF; 64]))],
            "not its reply",
        ),
        (
            "a description cut short",
            vec![Ok(Some(version_reply(3))), Ok(Some(vec![0x0A, 0xD0, 1]))],
            "not its reply",
        ),
        ("no answer to the version", vec![Ok(None)], "did not answer"),
        ("no answer to the description", vec![Ok(Some(version_reply(3))), Ok(None)], "did not answer"),
        ("unplugged at the version", vec![Err(unplugged())], "not connected"),
        ("unplugged at the description", vec![Ok(Some(version_reply(3))), Err(unplugged())], "not connected"),
    ];
    for (what, replies, says) in cases {
        let mut script = Script { replies, sent: Vec::new() };
        let error =
            Firmware::identify(&mut script).err().unwrap_or_else(|| panic!("{what} was taken for ours"));
        assert!(error.to_string().contains(says), "{what}: {error}");
        assert!(script.sent.len() <= 2, "{what}: nothing is sent to what is not ours");
    }
}

/// The error of a capture whose stream ends with `fault` after the program was held up.
fn error_after(held: Duration, fault: StreamFault) -> String {
    let clock = Arc::new(Mutex::new(Duration::from_secs(1_000_000)));
    let mut faulty = Faulty::new(&blocks_of(20_000)).with_stream(0, fault);
    faulty.held_up = Some((Arc::clone(&clock), held));
    let mut device = device(&mut faulty);
    device.firmware.lock().unwrap().set_clock(move || std::time::UNIX_EPOCH + *clock.lock().unwrap());
    run(&mut device, &mut Recorder::default(), &StopSignal::new()).unwrap_err().0
}

#[test]
fn a_capture_lost_because_the_program_was_held_up_says_so() {
    // the firmware from before #300 goes silent, the one after it ends the reads
    for (fault, link) in
        [(StreamFault::Silent, None), (StreamFault::Stalled, Some("(the endpoint stalled)."))]
    {
        let error = error_after(Duration::from_secs(6), fault);
        assert!(error.contains("took nothing from the analyser for 6.0 s"), "{error}");
        assert!(!error.contains("stopped sending"), "{error}");
        assert_eq!(error.contains(" Detail: "), link.is_some(), "{error}");
        assert!(link.is_none_or(|link| error.ends_with(link)), "{error}");
    }
}

#[test]
fn a_capture_lost_without_that_keeps_its_own_reason() {
    let short = Duration::from_millis(1_900);
    assert!(error_after(short, StreamFault::Silent).contains("the capture design stopped sending"));
    let error = error_after(short, StreamFault::Stalled);
    assert!(error.contains("(the endpoint stalled).") && !error.contains("took nothing"), "{error}");
}

#[test]
fn the_time_a_program_counts_as_held_up_is_the_firmwares() {
    assert_eq!(HELD_UP, Duration::from_millis(logica_dla_firmware::stall::GIVE_UP_MS.into()));
}
