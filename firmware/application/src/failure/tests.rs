use logica_fnirsi_dla_protocol::failure as wire;

use super::*;

const US: u32 = 15;

fn state(number: u32, waiting: u8) -> State {
    State {
        registers: Registers {
            usb_status: 0x1101,
            stream_ctrl: 7,
            link_err_count: 9,
            ..Registers::default()
        },
        stream: Some(StreamState {
            number,
            waiting,
            sequence: 3,
            packets: 4,
            relay: true,
            repeats: true,
            armed_for: 5_000 * US,
            frames: 6,
            lost: 70_000,
            ..StreamState::default()
        }),
        command: SideState { armed: Some(8), repeats: false, counts: true, later: false },
        reply: SideState::default(),
    }
}

/// The record as the host reads it.
fn read(recorder: &Recorder) -> Option<wire::Record> {
    let mut bytes = [0; RECORD_BYTES];
    recorder.read(0, &mut bytes);
    wire::parse(&bytes).unwrap()
}

#[test]
fn the_numbers_are_the_hosts() {
    assert_eq!((RECORD_BYTES, 4 * HEAD_WORDS), (wire::RECORD_BYTES, wire::HEAD_BYTES));
    assert_eq!((FORMAT, REQUEST), (wire::FORMAT, wire::REQUEST));
    assert_eq!(
        [
            NO_SEARCH,
            BETWEEN_BURSTS,
            SPACED_READY,
            HELD_LOOKS_AGAIN,
            RESTARTS_SILENT,
            QUICK_RELAY,
            ANNOUNCES_4,
            ANNOUNCES_5
        ],
        wire::BEHAVIOURS.map(|(bit, ..)| bit)
    );
    assert_eq!(
        [CONFIRMED, GIVEN_UP, SURVIVED, STOPPED, BLOCK_RESTARTED],
        [wire::CONFIRMED, wire::GIVEN_UP, wire::SURVIVED, wire::STOPPED, wire::BLOCK_RESTARTED]
    );
    let places = [
        (PLACE_START, wire::PLACE_START),
        (PLACE_USB3, wire::PLACE_USB3),
        (PLACE_USB2, wire::PLACE_USB2),
        (PLACE_FOLLOW, wire::PLACE_FOLLOW),
        (PLACE_BETWEEN, wire::PLACE_BETWEEN),
        (PLACE_PANIC, wire::PLACE_PANIC),
        (PLACE_COMMAND, wire::PLACE_COMMAND),
    ];
    assert!(places.iter().all(|&(ours, theirs)| ours == theirs.into()));
    let steps = [
        (Step::Command, wire::STEP_COMMAND),
        (Step::Answered, wire::STEP_ANSWERED),
        (Step::ReplyTaken, wire::STEP_REPLY_TAKEN),
        (Step::Held, wire::STEP_HELD),
        (Step::Lost, wire::STEP_LOST),
        (Step::ToldAgain, wire::STEP_TOLD_AGAIN),
        (Step::StreamStarted, wire::STEP_STREAM_STARTED),
        (Step::StreamEnded, wire::STEP_STREAM_ENDED),
        (Step::HaltCleared, wire::STEP_HALT_CLEARED),
        (Step::Configured, wire::STEP_CONFIGURED),
        (Step::Link, wire::STEP_LINK),
        (Step::Pause, wire::STEP_PAUSE),
        (Step::Later, wire::STEP_LATER),
    ];
    assert!(steps.iter().all(|&(ours, theirs)| ours as u8 == theirs));
}

#[test]
fn only_the_two_requests_are_answered() {
    assert_eq!(asked(&[0xC0, 0x4C, 0, 0, 0, 0, 0, 2]), Some(Asked::Held));
    assert_eq!(asked(&[0xC0, 0x4C, 1, 0, 0, 0, 128, 0]), Some(Asked::Now));
    for other in [
        [0x40, 0x4C, 0, 0, 0, 0, 0, 0],
        [0xC0, 0x01, 0, 0, 0, 0, 0, 2],
        [0xC0, 0x4C, 2, 0, 0, 0, 0, 2],
        [0xC0, 0x4C, 0, 1, 0, 0, 0, 2],
        [0xC0, 0x4C, 0, 0, 1, 0, 0, 2],
        [0x80, 6, 0, 1, 0, 0, 18, 0],
    ] {
        assert_eq!(asked(&other), None, "{other:02x?}");
    }
}

#[test]
fn a_record_says_what_was_true_and_the_steps_before_it() {
    let mut recorder = Recorder::new();
    recorder.start();
    assert_eq!(read(&recorder), None);
    recorder.set_behaviour(SPACED_READY);
    recorder.passed(1_234);
    recorder.turn();
    recorder.pass(300);
    recorder.pass(20);
    // the timer counts down, here across its end
    let met = StreamMet { number: 0x1_0007, armed_for: 3 * US, crossed: 5, lost: 6 };
    recorder.step(Step::Command, 0xD3, 10, Some(&met));
    recorder.step(Step::Answered, 9, 10 - 2 * US.min(5), None);
    recorder.crossed();
    recorder.trouble(Reason::ToldAgain, 0, &state(0x1_0007, 4), 10u32.wrapping_sub(5_000 * US));
    let record = read(&recorder).unwrap();
    assert_eq!((record.reason, record.flags, record.behaviours), (wire::Reason::ToldAgain, 0, 4));
    assert_eq!((record.ms, record.loops, record.longest_ticks), (1_234, 1, 300));
    assert_eq!((record.registers.usb_status, record.registers.link_err_count), (0x1101, 9));
    let stream = record.stream.unwrap();
    assert_eq!((stream.number, stream.waiting, stream.sequence, stream.packets), (0x1_0007, 4, 3, 4));
    assert!(stream.relay && stream.repeats);
    assert_eq!((stream.armed_ticks, stream.frames), (5_000 * US, 6));
    assert_eq!((record.command.armed, record.command.counts), (Some(8), true));
    assert_eq!(record.reply.armed, None);
    assert_eq!((record.crossed.stream, record.crossed.commands), (0, 1));
    assert_eq!(record.lost.stream, u16::MAX, "a count that does not fit says its most");
    assert_eq!((record.commands, record.replies_taken), (1, 0));
    assert_eq!(record.steps.len(), 2);
    let first = record.steps[0];
    assert_eq!((first.kind, first.detail, first.burst), (wire::STEP_COMMAND, 0xD3, 7));
    assert_eq!((first.before_ticks, first.armed_ticks), (Some(5_000 * US), Some(3 * 15)));
    assert_eq!((first.crossed, first.lost), (5, 6));
    assert_eq!(record.steps[1].armed_ticks, None, "no burst was out");
}

#[test]
fn the_first_failure_is_kept_whatever_follows() {
    let mut recorder = Recorder::new();
    recorder.start();
    recorder.trouble(Reason::ReplyLeft, 0, &state(5, 4), 0);
    let first = read(&recorder);
    for reason in
        [Reason::ToldAgain, Reason::HaltCleared, Reason::LinkLost, Reason::HostStopped, Reason::LinkReset]
    {
        recorder.step(Step::Command, 1, 0, None);
        recorder.trouble(reason, 1, &state(9, 1), 0);
        assert_eq!(read(&recorder), first, "{reason:?}");
    }
    recorder.forget();
    assert_eq!(read(&recorder), None);
    recorder.trouble(Reason::LinkLost, 1 << 13, &state(9, 1), 0);
    let next = read(&recorder).unwrap();
    assert_eq!((next.reason, next.detail, next.steps.len()), (wire::Reason::LinkLost, 1 << 13, 0));
}

#[test]
fn a_slow_computer_leaves_a_count_and_no_record() {
    let mut recorder = Recorder::new();
    recorder.start();
    recorder.trouble(Reason::ToldAgain, 0, &state(5, 4), 0);
    recorder.stream_at(5, 4);
    assert!(recorder.is_held(), "it has not moved");
    recorder.stream_at(5, 2);
    assert!(!recorder.is_held(), "two packets went");
    recorder.trouble(Reason::ReplyLeft, 0, &state(6, 4), 0);
    recorder.stream_at(7, 4);
    assert!(recorder.is_held(), "that was about the reply");
    recorder.reply_taken();
    assert!(!recorder.is_held());
    recorder.trouble(Reason::LinkLost, 0, &state(6, 4), 0);
    recorder.stream_at(8, 4);
    recorder.reply_taken();
    assert_eq!(read(&recorder).unwrap().recovered, 2, "and a failure stays one");
}

#[test]
fn a_stream_given_up_stays_a_failure() {
    let mut recorder = Recorder::new();
    recorder.start();
    recorder.trouble(Reason::ToldAgain, 0, &state(5, 4), 0);
    recorder.passed(2_000);
    recorder.given_up();
    recorder.stream_ends();
    recorder.stream_at(6, 4);
    recorder.trouble(Reason::HaltCleared, 2, &state(6, 4), 0);
    let record = read(&recorder).unwrap();
    assert_eq!((record.reason, record.flags, record.ms), (wire::Reason::ToldAgain, wire::GIVEN_UP, 0));
}

/// The first sign is what is kept, with what the firmware did about it, and the resets that follow
/// on the new link change nothing.
#[test]
fn a_block_that_is_started_again_leaves_the_record_of_its_first_sign() {
    for (first, expected) in [
        (Some(Reason::ToldAgain), wire::Reason::ToldAgain),
        (Some(Reason::ReplyLeft), wire::Reason::ReplyLeft),
        (Some(Reason::HostStopped), wire::Reason::Silent),
        (None, wire::Reason::Silent),
    ] {
        let mut recorder = Recorder::new();
        recorder.start();
        if let Some(first) = first {
            recorder.trouble(first, 0, &state(5, 4), 0);
        }
        recorder.passed(1_000);
        recorder.silent(1_000, &state(5, 4), 0);
        recorder.stream_ends();
        recorder.stream_at(u32::MAX, 0);
        recorder.reply_taken();
        for reason in [Reason::LinkReset, Reason::HaltCleared, Reason::Silent] {
            recorder.trouble(reason, 0, &state(6, 4), 0);
        }
        let record = read(&recorder).unwrap();
        assert_eq!((record.reason, record.flags), (expected, wire::BLOCK_RESTARTED), "{first:?}");
    }
    // a failure from before is not this one's
    let mut recorder = Recorder::new();
    recorder.start();
    recorder.trouble(Reason::LinkLost, 0, &state(5, 4), 0);
    recorder.silent(1_000, &state(9, 4), 0);
    assert_eq!(read(&recorder).unwrap().flags, 0);
}

/// Every stop of a program looks like the beginning of a failure. What the host does next tells
/// them apart.
#[test]
fn an_ordinary_stop_makes_room_for_a_failure() {
    let stops: [fn(&mut Recorder); 2] = [
        |recorder| recorder.trouble(Reason::HostStopped, 0, &state(5, 4), 0),
        // it had not read for a while when it stopped
        |recorder| {
            recorder.trouble(Reason::ToldAgain, 0, &state(5, 4), 0);
            recorder.passed(700);
            recorder.trouble(Reason::HostStopped, 0, &state(5, 4), 0);
            recorder.stream_ends();
        },
    ];
    for (index, stop) in stops.into_iter().enumerate() {
        // the next failure takes its place
        let mut recorder = Recorder::new();
        recorder.start();
        recorder.passed(10);
        stop(&mut recorder);
        // commands were answered in between
        recorder.step(Step::ReplyTaken, 1, 0, None);
        recorder.passed(SAME_FAILURE_MS + 1);
        recorder.trouble(Reason::HaltCleared, 0x82, &state(9, 1), 0);
        assert_eq!(read(&recorder).unwrap().detail, 0x82, "{index}");

        // and so does the next stop
        let mut recorder = Recorder::new();
        recorder.start();
        stop(&mut recorder);
        recorder.passed(5);
        recorder.trouble(Reason::HostStopped, 0, &state(77, 4), 0);
        assert_eq!(read(&recorder).unwrap().stream.unwrap().number, 77, "{index}");

        // a stop the host follows with more was the failure, and nothing replaces it
        let mut recorder = Recorder::new();
        recorder.start();
        recorder.passed(10);
        stop(&mut recorder);
        recorder.passed(SAME_FAILURE_MS);
        recorder.trouble(Reason::HaltCleared, 2, &state(9, 1), 0);
        recorder.trouble(Reason::LinkLost, 2, &state(10, 1), 0);
        let record = read(&recorder).unwrap();
        assert_ne!(record.flags & wire::CONFIRMED, 0, "{index}");
        assert_eq!(record.stream.unwrap().number, 5, "{index}: of the moment itself");
    }
}

/// What the README tells a person to do: the stream breaks, the host stops it, and much later the
/// silent analyser is reset over USB (`dla_fw recover`) and the record read. The halts that are cleared
/// before the reset may reach the firmware or not. It is the record of the stop, with its registers.
#[test]
fn the_record_of_a_broken_stream_outlasts_a_reset_long_after() {
    for waited in [false, true] {
        for halts in [&[][..], &[0x02, 0x82]] {
            for replies in 0..2 {
                let mut recorder = Recorder::new();
                recorder.start();
                recorder.passed(10);
                if waited {
                    recorder.trouble(Reason::ToldAgain, 0, &state(5, 4), 0);
                    recorder.passed(700);
                }
                recorder.trouble(Reason::HostStopped, 0, &state(5, 4), 0);
                recorder.stream_ends();
                // the program's last command may have been answered still, but then no halt follows
                if halts.is_empty() {
                    (0..replies).for_each(|_| recorder.step(Step::ReplyTaken, 1, 0, None));
                }
                recorder.passed(60_000);
                for &endpoint in halts {
                    recorder.trouble(Reason::HaltCleared, endpoint, &state(9, 1), 0);
                }
                recorder.trouble(Reason::LinkReset, 1 << 13, &State::default(), 0);
                recorder.trouble(Reason::LinkReset, 1 << 15, &State::default(), 0);

                let which = format!("{waited}, {halts:x?}, {replies}");
                let record = read(&recorder).unwrap();
                let reason = if waited { wire::Reason::ToldAgain } else { wire::Reason::HostStopped };
                assert_eq!(record.reason, reason, "{which}");
                assert_eq!(record.registers.stream_ctrl, 7, "{which}");
                assert_eq!(record.stream.unwrap().number, 5, "{which}");
                assert_eq!(record.flags & wire::CONFIRMED != 0, !halts.is_empty(), "{which}");
            }
        }
    }
}

/// A sleeping computer resets the link too: that makes no failure of an ordinary stop.
#[test]
fn a_reset_after_an_ordinary_stop_leaves_room_for_the_next_failure() {
    let mut recorder = Recorder::new();
    recorder.start();
    recorder.trouble(Reason::HostStopped, 0, &state(5, 4), 0);
    recorder.passed(60_000);
    recorder.trouble(Reason::LinkReset, 1 << 13, &State::default(), 0);
    recorder.trouble(Reason::LinkLost, 1 << 13, &state(9, 1), 0);
    assert_eq!(read(&recorder).unwrap().reason, wire::Reason::LinkLost);
}

#[test]
fn a_reset_of_the_link_under_a_waiting_burst_confirms_it() {
    let mut recorder = Recorder::new();
    recorder.start();
    recorder.trouble(Reason::ToldAgain, 0, &state(5, 4), 0);
    recorder.trouble(Reason::LinkLost, 1 << 15, &state(5, 4), 0);
    recorder.stream_ends();
    let record = read(&recorder).unwrap();
    assert_eq!((record.reason, record.flags), (wire::Reason::ToldAgain, wire::CONFIRMED));
}

#[test]
fn only_the_last_steps_are_kept_oldest_first() {
    let mut recorder = Recorder::new();
    recorder.start();
    for number in 0..100u8 {
        recorder.step(Step::Answered, number, 0u32.wrapping_sub(number.into()), None);
    }
    recorder.trouble(Reason::LinkLost, 0, &State::default(), 0u32.wrapping_sub(100));
    let record = read(&recorder).unwrap();
    let kept: Vec<_> = record.steps.iter().map(|step| (step.detail, step.before_ticks)).collect();
    assert_eq!(kept.len(), STEPS);
    assert_eq!((kept[0], kept[31]), ((68, Some(32)), (99, Some(1))));
    assert_eq!(record.stream, None);
}

#[test]
fn a_link_that_goes_on_saying_the_same_does_not_push_the_rest_out() {
    let mut recorder = Recorder::new();
    recorder.start();
    recorder.step(Step::Command, 0xD0, 1_000, None);
    for at in (0..900).rev() {
        recorder.link_step(1, at);
    }
    recorder.link_step(0, 0);
    recorder.trouble(Reason::LinkReset, 0, &State::default(), 0);
    let kinds: Vec<_> = read(&recorder).unwrap().steps.iter().map(|step| (step.kind, step.detail)).collect();
    assert_eq!(kinds, [(wire::STEP_COMMAND, 0xD0), (wire::STEP_LINK, 1), (wire::STEP_LINK, 0)]);
}

/// The timer wraps after 286 s.
#[test]
fn a_time_the_timer_cannot_tell_is_not_told() {
    let mut recorder = Recorder::new();
    recorder.start();
    recorder.step(Step::Command, 1, 0, None);
    recorder.passed(PAUSE_MS + 1);
    recorder.step(Step::Command, 2, 0, None);
    recorder.trouble(Reason::LinkReset, 0, &State::default(), 0);
    let kinds: Vec<_> = read(&recorder).unwrap().steps.iter().map(|step| step.kind).collect();
    assert_eq!(kinds, [wire::STEP_COMMAND, wire::STEP_PAUSE, wire::STEP_COMMAND]);
    recorder.passed(PAUSE_MS + 1);
    recorder.trouble(Reason::LinkLost, 0, &State::default(), 0);
    assert!(read(&recorder).unwrap().steps.iter().all(|step| step.before_ticks.is_none()));
}

/// The chip starts again with the memory as it was.
#[test]
fn a_record_outlasts_a_restart_and_says_so() {
    let mut recorder = Recorder::new();
    recorder.start();
    assert!(recorder.set_behaviour(BEHAVIOURS & !ANNOUNCES_4));
    recorder.trouble(Reason::LinkLost, 0, &state(5, 4), 0);
    recorder.place(PLACE_RESTART);
    recorder.start();
    let record = read(&recorder).unwrap();
    assert_eq!((record.reason, record.flags), (wire::Reason::LinkLost, wire::SURVIVED));
    assert_eq!(recorder.behaviour(), 0, "every start behaves as usual");
    // what the host does now has nothing to do with it
    recorder.trouble(Reason::HaltCleared, 2, &state(6, 4), 0);
    recorder.stream_at(9, 9);
    assert_eq!(read(&recorder).unwrap(), record);
}

#[test]
fn a_restart_nobody_asked_for_leaves_a_record() {
    let mut recorder = Recorder::new();
    recorder.start();
    assert!(!recorder.is_held(), "nothing ran before");
    recorder.place(PLACE_USB3);
    recorder.step(Step::Command, 0xDC, 0u32.wrapping_sub(50), None);
    recorder.place(PLACE_COMMAND | 0xDC);
    recorder.start();
    let record = read(&recorder).unwrap();
    assert_eq!((record.reason, record.detail), (wire::Reason::Restarted, 0x1DC));
    assert_eq!(record.steps.last().unwrap().detail, 0xDC);

    recorder.forget();
    recorder.panicked(421);
    recorder.start();
    assert_eq!(read(&recorder).unwrap().detail, 421 << 16 | u32::from(wire::PLACE_PANIC));

    // one it asked for itself says nothing
    recorder.forget();
    recorder.place(PLACE_RESTART);
    recorder.start();
    assert!(!recorder.is_held());
}

#[test]
fn a_crash_leaves_its_cause_and_address_also_over_an_older_record() {
    for older in [None, Some(Reason::HostStopped), Some(Reason::LinkLost)] {
        let mut recorder = Recorder::new();
        recorder.start();
        recorder.place(PLACE_USB3);
        recorder.step(Step::Command, 0xD0, 9_000, None);
        if let Some(reason) = older {
            recorder.trouble(reason, 0, &state(5, 4), 8_000);
        }
        recorder.trapped(0x8000_0007, 0x2000_0A04, 7_000);
        recorder.start();
        let record = read(&recorder).unwrap();
        assert_eq!((record.reason, record.detail), (wire::Reason::Restarted, u32::from(wire::PLACE_USB3)));
        let [.., before, last] = &record.steps[..] else { panic!("{:?}", record.steps) };
        assert_eq!((last.kind, last.detail, last.trap()), (wire::STEP_TRAP, 7, Some(0x2000_0A04)));
        assert_eq!(
            (before.kind, before.trap(), before.before_ticks),
            (wire::STEP_COMMAND, None, Some(2_000))
        );
        // it stays, as any record does
        recorder.place(PLACE_RESTART);
        recorder.start();
        assert_eq!(read(&recorder).unwrap().steps, record.steps);
    }
}

/// After power-on the memory holds anything.
#[test]
fn whatever_the_memory_holds_at_the_start_is_no_record_unless_it_is_whole() {
    let mut random = 0x9E37_79B9u32;
    let mut next = || {
        random ^= random << 13;
        random ^= random >> 17;
        random ^= random << 5;
        random
    };
    for round in 0..2_000 {
        let mut recorder = Recorder::new();
        recorder.record.fill_with(&mut next);
        recorder.steps.iter_mut().flatten().for_each(|word| *word = next());
        recorder.beat.mark = if round % 2 == 0 { BEAT_MARK } else { next() };
        (recorder.beat.next, recorder.beat.place, recorder.beat.line) = (next(), next() % 0x400, next());
        if round % 3 == 0 {
            recorder.record[0] = RECORD_MARK;
        }
        recorder.start();
        // what is there reads, as a restart if as anything
        let read = read(&recorder);
        assert!(read.is_none_or(|record| record.reason == wire::Reason::Restarted));
        recorder.step(Step::Command, 1, 0, None);
        recorder.forget();
        assert!(!recorder.is_held());
    }
    // one word that did not last
    let mut recorder = Recorder::new();
    recorder.start();
    recorder.trouble(Reason::LinkLost, 0, &state(5, 4), 0);
    recorder.record[70] ^= 1 << 20;
    recorder.place(PLACE_RESTART);
    recorder.start();
    assert!(!recorder.is_held());
}

#[test]
fn a_behaviour_that_does_not_exist_changes_nothing() {
    let mut recorder = Recorder::new();
    recorder.start();
    assert!(recorder.set_behaviour(BETWEEN_BURSTS | NO_SEARCH));
    assert!(!recorder.set_behaviour(ANNOUNCES_4 | ANNOUNCES_5 | HELD_LOOKS_AGAIN));
    assert_eq!(recorder.behaviour(), BETWEEN_BURSTS | NO_SEARCH);
    recorder.forget();
    assert_eq!(recorder.behaviour(), BETWEEN_BURSTS | NO_SEARCH, "forgetting is about the record");
}
