//! Against the firmware's own recorder and command code, behind a link and behind endpoint 0.

use logica_device::{DeviceError, TransferDone};
use logica_dla_firmware::failure::{
    self as firmware, Asked, PLACE_COMMAND, PLACE_PANIC, PLACE_RESTART, Recorder, SideState, State,
    StreamMet, StreamState,
};

use super::*;
use crate::ours::tests::Fake;
use crate::ours_wire::MODEL_DLA32;

const US: u32 = 15;

/// Endpoint 0 of an analyser whose other endpoints are dead, as `usb3_block.rs` answers it.
struct OnlyEndpoint0 {
    recorder: Recorder,
    state: State,
    /// Firmware from before the record: endpoint 0 refuses what it does not know.
    older: bool,
}

impl Transport for OnlyEndpoint0 {
    fn gone(&mut self) -> bool {
        false
    }

    fn control_in(&mut self, req: ControlRequest, len: usize, _: Duration) -> Result<Vec<u8>, DeviceError> {
        let [value, index, length] =
            [req.value, req.index, u16::try_from(len).unwrap()].map(u16::to_le_bytes);
        let setup =
            [req.request_type, req.request, value[0], value[1], index[0], index[1], length[0], length[1]];
        let mut answer = match firmware::asked(&setup).filter(|_| !self.older) {
            None => return Err(DeviceError::new("endpoint stalled")),
            Some(Asked::Held) => {
                let mut bytes = vec![0; firmware::RECORD_BYTES];
                self.recorder.read(0, &mut bytes);
                bytes
            }
            Some(Asked::Now) => self
                .recorder
                .head(firmware::Reason::Now, 0, &self.state)
                .iter()
                .flat_map(|word| word.to_le_bytes())
                .collect(),
        };
        answer.truncate(len);
        Ok(answer)
    }
    fn control_out(&mut self, _: ControlRequest, _: &[u8], _: Duration) -> Result<(), DeviceError> {
        panic!("reading a record writes nothing")
    }
    fn submit_bulk_in(&mut self, _: u8, _: usize) -> Result<u64, DeviceError> {
        panic!("the bulk endpoints are dead")
    }
    fn submit_bulk_out(&mut self, _: u8, _: Vec<u8>) -> Result<u64, DeviceError> {
        panic!("the bulk endpoints are dead")
    }
    fn reap(&mut self, _: Duration) -> Result<Option<TransferDone>, DeviceError> {
        Ok(None)
    }
    fn cancel_all(&mut self) {}
}

/// A relay's burst 1000 of 4 packets, of which none went, and a reply the host did not take.
fn stuck() -> State {
    State {
        registers: firmware::Registers {
            stream_ctrl: 7 << 21 | 1 << 26 | 4 << 16,
            command_ctrl: 3 << 21 | 1 << 26,
            reply_ctrl: 9 << 21 | 1 << 26,
            ..firmware::Registers::default()
        },
        stream: Some(StreamState {
            number: 1000,
            waiting: 4,
            sequence: 7,
            packets: 4,
            relay: true,
            armed_for: 5_000 * US,
            ..StreamState::default()
        }),
        command: SideState { armed: Some(2), counts: true, ..SideState::default() },
        reply: SideState { armed: Some(9), counts: true, ..SideState::default() },
    }
}

fn dead(recorder: Recorder) -> OnlyEndpoint0 {
    OnlyEndpoint0 { recorder, state: stuck(), older: false }
}

/// What the firmware notes when a command breaks a stream.
fn broken() -> Recorder {
    let mut recorder = Recorder::new();
    recorder.start();
    recorder.passed(12_345);
    let met = StreamMet { number: 1000, armed_for: 2 * US, crossed: 1, lost: 0 };
    recorder.step(firmware::Step::Command, 0xD3, 0, Some(&met));
    recorder.step(firmware::Step::Answered, 9, 0u32.wrapping_sub(3 * US), Some(&met));
    recorder.trouble(firmware::Reason::ToldAgain, 0, &stuck(), 0u32.wrapping_sub(5_000 * US));
    recorder
}

#[test]
fn the_record_is_read_while_the_command_endpoints_are_dead() {
    let mut analyser = dead(broken());
    let record = over_endpoint0(&mut analyser, Which::Held).unwrap().unwrap();
    assert_eq!((record.reason, record.ms, record.steps.len()), (Reason::ToldAgain, 12_345, 2));
    // reading changes nothing
    assert_eq!(over_endpoint0(&mut analyser, Which::Held).unwrap().unwrap(), record);
    let now = over_endpoint0(&mut analyser, Which::Now).unwrap().unwrap();
    assert_eq!((now.reason, now.stream), (Reason::Now, record.stream));

    analyser.recorder.forget();
    assert_eq!(over_endpoint0(&mut analyser, Which::Held), Ok(None));
}

#[test]
fn an_analyser_that_gives_none_is_told_from_one_that_holds_none() {
    let mut analyser = OnlyEndpoint0 { older: true, ..dead(broken()) };
    for which in [Which::Held, Which::Now] {
        assert!(matches!(over_endpoint0(&mut analyser, which), Err(FailureError::Firmware(_))));
    }
    let mut fake = Fake::new(MODEL_DLA32);
    fake.installed = true;
    let mut firmware = Firmware::identify(&mut fake).unwrap();
    assert_eq!(firmware.failure(), Err(FailureError::KeepsNone));
    assert_eq!(firmware.behaviours(), Err(FailureError::KeepsNone));
    assert_eq!(firmware.set_behaviours(1), Err(FailureError::KeepsNone));
    assert_eq!(firmware.forget_failure(), Err(FailureError::KeepsNone));
}

#[test]
fn a_block_that_was_started_again_is_said_in_words() {
    let mut recorder = Recorder::new();
    recorder.start();
    recorder.silent(1_000, &State::default(), 0);
    let record = over_endpoint0(&mut dead(recorder), Which::Held).unwrap().unwrap();
    let words = explain(&record);
    assert!(words.contains("nothing was heard from it on any endpoint for 1000 ms"), "{words}");
    assert!(words.contains("started its USB 3 side again by itself"), "{words}");
}

#[test]
fn commands_read_the_same_record_and_forget_it() {
    let mut fake = Fake::new(MODEL_DLA32);
    fake.chip.failures = broken();
    let mut firmware = Firmware::identify(&mut fake).unwrap();
    let record = firmware.failure().unwrap();
    assert_eq!(record, over_endpoint0(&mut dead(broken()), Which::Held).unwrap());
    firmware.forget_failure().unwrap();
    assert_eq!(firmware.failure(), Ok(None));
}

#[test]
fn behaviours_are_switched_by_name_and_none_is_on_before() {
    let mut fake = Fake::new(MODEL_DLA32);
    let mut firmware = Firmware::identify(&mut fake).unwrap();
    assert_eq!(firmware.behaviours(), Ok(0));
    let two = behaviours_named(&["between-bursts", "no-search"]).unwrap();
    assert_eq!(firmware.set_behaviours(two), Ok(two));
    assert_eq!(behaviour_names(firmware.behaviours().unwrap()), "no-search, between-bursts");
    assert_eq!(firmware.set_behaviours(behaviours_named(&["usual"]).unwrap()), Ok(0));
    assert_eq!(behaviour_names(0), "as usual");
    // the firmware refuses one it does not have, in words
    let refused = firmware.set_behaviours(0xC0).unwrap_err().to_string();
    assert!(refused.contains("0xDD") && refused.contains("does not exist"), "{refused}");
    for wrong in [&["fast"][..], &["usual", "no-search"]] {
        assert!(behaviours_named(wrong).unwrap_err().contains("spaced-ready"), "{wrong:?}");
    }
    let both = behaviours_named(&["announces-4", "quick-relay", "announces-5"]);
    assert!(both.unwrap_err().contains("exclude each other"));
    assert_eq!(behaviours_named(&["announces-5", "quick-relay"]), Ok(0xA0));
}

#[test]
fn a_record_that_cannot_be_read_says_why() {
    let read = |change: fn(&mut Vec<u8>)| {
        let mut bytes = vec![0; wire::RECORD_BYTES];
        broken().read(0, &mut bytes);
        change(&mut bytes);
        wire::parse(&bytes).map_err(|error| FailureError::Unreadable(error).to_string())
    };
    assert!(read(|_| ()).unwrap().is_some());
    assert!(read(|bytes| bytes.truncate(511)).unwrap_err().contains("not a record"));
    assert!(read(|bytes| bytes[0] ^= 1).unwrap_err().contains("not a record"));
    assert!(read(|bytes| bytes[4] = 2).unwrap_err().contains("layout 2"));
    for at in [9, 130, 511] {
        let mut bytes = vec![0; wire::RECORD_BYTES];
        broken().read(0, &mut bytes);
        bytes[at] ^= 0x10;
        assert_eq!(wire::parse(&bytes), Err(Unreadable::Damaged), "byte {at}");
    }
}

fn words(recorder: &Recorder) -> String {
    let mut bytes = vec![0; wire::RECORD_BYTES];
    recorder.read(0, &mut bytes);
    explain(&wire::parse(&bytes).unwrap().unwrap())
}

fn has(text: &str, expected: &[&str]) {
    for one in expected {
        assert!(text.contains(one), "{one:?} is not in:\n{text}");
    }
}

#[test]
fn the_words_say_where_the_firmware_and_the_block_disagree() {
    let text = words(&broken());
    println!("{text}");
    has(
        &text,
        &[
            "took nothing of a burst for 5 ms",
            "12.345 s after the firmware started",
            "Behaviour: as usual.",
            "the FPGA's frames, burst 1000 of 4 packets, 4 not gone",
            "the computer did not come for them, and the block has a buffer for it",
            // the block's number is one on from what the command's endpoint was armed with
            "Command endpoint: armed as the firmware saw it, but the block says its packet has gone",
            "Reply endpoint: armed, nothing has gone",
            "command 0xd3 came, 2.0 µs into burst 1000",
            "-5.0 ms",
        ],
    );

    // the whole burst went and its event was lost
    let mut recorder = Recorder::new();
    recorder.start();
    let mut state = stuck();
    state.registers.stream_ctrl = 11 << 21;
    state.registers.usb_status = 0x0201;
    state.command = SideState { armed: None, repeats: true, counts: false, later: true };
    recorder.trouble(firmware::Reason::LinkLost, 1 << 15, &state, 0);
    has(
        &words(&recorder),
        &[
            "The link went away under a stream: a hot reset was received.",
            "The block says they have all gone",
            "Command endpoint: not armed, and the block has a buffer for it",
            "waited for the end of a burst",
            "An event was waiting: the command's.",
            "No steps were noted",
        ],
    );
}

#[test]
fn a_restart_nobody_asked_for_is_told_by_where_the_loop_was() {
    for (place, line, expected) in
        [(PLACE_COMMAND | 0xDC, 0, "handling the command 0xdc"), (PLACE_PANIC, 77, "a panic in line 77")]
    {
        let mut recorder = Recorder::new();
        recorder.start();
        recorder.place(place);
        if line != 0 {
            recorder.panicked(line);
        }
        recorder.start();
        let text = words(&recorder);
        has(&text, &["started again without the firmware having asked for it", expected]);
        assert!(!text.contains("Registers"), "those of after the restart say nothing: {text}");
    }
    // one that outlasted a restart it asked for keeps its own reason
    let mut recorder = broken();
    recorder.place(PLACE_RESTART);
    recorder.start();
    has(&words(&recorder), &["took nothing of a burst", "from before the chip's last start"]);
}

#[test]
fn a_crash_is_told_with_its_cause_and_address() {
    // also when an address looks like "no burst" in the other steps
    for (cause, at, name) in [
        (2, 0x0000_9ABC, "an instruction it does not know (cause 2)"),
        (5, 0xFFFF_0002, "a read from where there is nothing (cause 5)"),
        (11, 0x2000_0100, "no name for (cause 11)"),
    ] {
        let mut recorder = Recorder::new();
        recorder.start();
        recorder.place(PLACE_COMMAND | 0xD5);
        recorder.trapped(cause, at, 1_000);
        recorder.start();
        let text = words(&recorder);
        let at = format!("stopped on an exception at {at:#010x}: ");
        has(&text, &["handling the command 0xd5", &at, name, "the processor stopped on an exception\n"]);
    }
}

/// Every reason and step of the wire has words, also those of a newer firmware.
#[test]
fn whatever_the_firmware_says_has_words() {
    let mut bytes = vec![0; wire::RECORD_BYTES];
    broken().read(0, &mut bytes);
    let known = wire::parse(&bytes).unwrap().unwrap();
    for reason in [
        Reason::Now,
        Reason::HostStopped,
        Reason::LinkReset,
        Reason::ReplyLeft,
        Reason::CommandUnarmed,
        Reason::HaltCleared,
        Reason::Restarted,
        Reason::Other(99),
    ] {
        for flags in [0, 0xFF] {
            assert!(!explain(&Record { reason, flags, detail: u32::MAX, ..known.clone() }).is_empty());
        }
    }
    for kind in 1..=40 {
        for detail in [0, 1, 2, 3, 0x75, 0x7A, 0xFF] {
            let one =
                Step { kind, detail, before_ticks: None, armed_ticks: Some(u16::MAX - 1), ..known.steps[0] };
            let burst = if kind == wire::STEP_TRAP { "exception" } else { "over " };
            has(&step(&one), &["long before", burst]);
        }
    }
}
