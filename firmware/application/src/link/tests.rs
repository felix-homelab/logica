//! The rules of issue #240, section 4, against made-up computers and a made-up clock.

use super::*;

const NOTHING: Seen = Seen { present: false, tried: false, enumerated: false, spoken: false, lost: false };
/// A computer that has set the device up and says nothing more.
const USES: Seen = Seen { present: true, enumerated: true, ..NOTHING };
/// Something that speaks USB 3 and does nothing with the device: a hub without a computer, or
/// one that sleeps.
const THERE: Seen = Seen { present: true, ..NOTHING };
/// A computer that asks and never gets there.
const TRIES_IT: Seen = Seen { present: true, tried: true, ..NOTHING };
const GONE: Seen = Seen { present: true, lost: true, ..NOTHING };

/// The device and the time, without registers.
struct Device {
    link: Link,
    /// `None` once the bootloader has it.
    usb3: Option<bool>,
    now: u32,
    /// How long it has been on the link it is on.
    on_ms: u32,
    /// Every start of a link after the first, and the way into the bootloader, with its time.
    moves: Vec<(u32, Go)>,
}

impl Device {
    fn start() -> Self {
        Self::from(Link::start(false))
    }

    fn from((link, go): (Link, Go)) -> Self {
        Self { link, usb3: Some(go == Go::Usb3), now: 0, on_ms: 0, moves: Vec::new() }
    }

    fn goes(&mut self, go: Go) {
        self.moves.push((self.now, go));
        self.usb3 = (go != Go::Bootloader).then_some(go == Go::Usb3);
        self.on_ms = 0;
        self.now += GAP_MS;
    }

    fn step(&mut self, passed_ms: u32, seen: Seen) {
        self.now += passed_ms;
        self.on_ms += passed_ms;
        if let Some(go) = self.link.turn(passed_ms, seen) {
            self.goes(go);
        }
    }

    /// Lets time pass with a computer that sees the link (USB 3 or not) and how long it is on.
    fn run(&mut self, milliseconds: u32, computer: impl Fn(bool, u32) -> Seen) {
        let until = self.now + milliseconds;
        while self.now < until {
            let Some(usb3) = self.usb3 else { return };
            self.step(10, computer(usb3, self.on_ms));
        }
    }

    fn went(&self) -> Vec<Go> {
        self.moves.iter().map(|&(_, go)| go).collect()
    }
}

/// Sets the device up 200 ms after a link starts, on the links it has.
fn computer(on_usb3: bool, on_usb2: bool) -> impl Fn(bool, u32) -> Seen {
    move |usb3, on_ms| match (usb3, on_ms) {
        (true, _) if !on_usb3 => NOTHING,
        (false, _) if !on_usb2 => NOTHING,
        (_, ..100) => Seen { present: usb3, ..NOTHING },
        (_, 100..200) => Seen { present: usb3, tried: true, ..NOTHING },
        _ => Seen { present: usb3, enumerated: true, ..NOTHING },
    }
}

const DAY_MS: u32 = 24 * 3_600_000;

#[test]
fn it_starts_on_usb_3_and_stays_without_a_command() {
    let mut device = Device::start();
    assert_eq!(device.usb3, Some(true));
    device.run(DAY_MS, computer(true, true));
    assert_eq!(device.went(), [], "no program ever spoke to it");
    assert_eq!(device.link.why(), None);
}

#[test]
fn without_a_usb_3_host_it_is_on_usb_2_after_300_ms_and_stays_there() {
    let mut device = Device::start();
    device.run(DAY_MS, computer(false, true));
    assert_eq!(device.moves, [(HOST_MS, Go::Usb2)]);
    assert_eq!(device.link.why(), Some(Why::NoHost));
}

#[test]
fn a_link_that_is_not_enumerated_in_3_s_ends_on_usb_2() {
    let mut device = Device::start();
    device.run(10_000, |usb3, on_ms| if usb3 { TRIES_IT } else { computer(true, true)(usb3, on_ms) });
    assert_eq!(device.moves, [(ENUMERATE_MS, Go::Usb2)]);
    assert_eq!(device.link.why(), Some(Why::DidNotHold));
}

#[test]
fn a_host_seen_late_still_has_its_time() {
    let mut device = Device::start();
    device.run(280, |_, _| NOTHING);
    device.run(2_000, |_, _| THERE);
    device.run(60_000, |_, _| USES);
    assert_eq!(device.went(), []);
}

#[test]
fn a_lost_link_is_tried_three_times_on_usb_3_and_then_usb_2() {
    let mut device = Device::start();
    device.run(60_000, computer(true, true));
    device.step(10, GONE);
    assert_eq!(device.went(), [Go::Usb3], "at once");
    // the cable is one for USB 2 now
    device.run(60_000, computer(false, true));
    // the last pair is the look made for a computer that may have slept
    assert_eq!(device.went(), [Go::Usb3, Go::Usb3, Go::Usb3, Go::Usb2, Go::Usb3, Go::Usb2]);
    let (lost, last) = (device.moves[0].0, device.moves[3].0);
    assert!(last - lost <= MEND_MS, "{lost} to {last}");
    assert_eq!(device.link.why(), Some(Why::NoHost));
}

#[test]
fn no_try_starts_more_than_5_s_after_the_loss() {
    let mut device = Device::start();
    device.run(60_000, computer(true, true));
    device.step(10, GONE);
    // a hub: the link comes up each time and nobody enumerates the device
    device.run(20_000, |usb3, on_ms| if usb3 { THERE } else { computer(true, true)(usb3, on_ms) });
    // the last pair: nobody asked on USB 3, so one more look once the computer takes it on USB 2
    assert_eq!(device.went(), [Go::Usb3, Go::Usb3, Go::Usb2, Go::Usb3, Go::Usb2], "3 s each");
}

#[test]
fn a_lost_link_that_comes_back_stays_on_usb_3() {
    let mut device = Device::start();
    for _ in 0..50 {
        device.run(HELD_MS + 1_000, computer(true, true));
        device.step(10, GONE);
    }
    device.run(60_000, computer(true, true));
    assert_eq!(device.went(), [Go::Usb3; 50], "each stay had held, so each loss has its tries");
}

#[test]
fn a_link_that_comes_and_goes_ends_on_usb_2_and_stays_there() {
    for (what, on_usb2) in [("a computer on USB 2", true), ("none", false)] {
        let mut device = Device::start();
        device.run(3_600_000, |usb3, on_ms| match (usb3, on_ms) {
            (true, 700..) => GONE,
            _ => computer(true, on_usb2)(usb3, on_ms),
        });
        assert_eq!(device.went()[..4], [Go::Usb3, Go::Usb3, Go::Usb3, Go::Usb2], "{what}");
        if on_usb2 {
            assert_eq!(device.moves.len(), 4, "no way back and forth");
        }
    }
}

#[test]
fn a_reset_by_the_computer_has_to_end_in_a_setup() {
    let mut device = Device::start();
    device.run(60_000, computer(true, true));
    device.step(10, TRIES_IT);
    device.run(1_000, |_, _| THERE);
    device.run(60_000, |_, _| USES);
    assert_eq!(device.went(), [], "it was set up again in time");
    device.step(10, TRIES_IT);
    device.run(ENUMERATE_MS, |_, _| THERE);
    assert_eq!(device.went(), [Go::Usb3], "it was not: like a lost link");
}

#[test]
fn with_nobody_there_it_alternates_and_never_ends_in_the_bootloader() {
    // a charger, and a hub whose computer sleeps
    for (idle, on_ms) in [(NOTHING, HOST_MS), (THERE, ENUMERATE_MS)] {
        let mut device = Device::start();
        device.run(DAY_MS, |_, _| idle);
        assert_eq!(device.moves[..2], [(on_ms, Go::Usb2), (on_ms + GAP_MS + USB2_MS, Go::Usb3)]);
        assert!(device.went().as_chunks::<2>().0.iter().all(|two| two == &[Go::Usb2, Go::Usb3]));
        // the computer wakes, at any moment
        for moment in 0..60 {
            device.run(moment * 130, |_, _| idle);
            let mut woken = Device { moves: Vec::new(), ..device };
            woken.run(3_600_000, computer(true, true));
            assert!(woken.moves.len() <= 2, "{:?}", woken.moves);
            assert!(woken.link.enumerated_ms.is_some());
            assert_eq!(woken.usb3, Some(true), "wherever it was found, moment {moment}");
            device = Device { moves: Vec::new(), ..woken };
            device.step(10, NOTHING);
            device.run(10_000, |_, _| idle);
        }
    }
}

/// Left alone until it is on USB 2 with nobody there.
fn alone_on_usb_2() -> Device {
    let mut device = Device::start();
    device.run(HOST_MS + GAP_MS + USB2_MS + GAP_MS + HOST_MS + 100, |_, _| NOTHING);
    assert_eq!(device.usb3, Some(false));
    device.moves.clear();
    device
}

#[test]
fn a_computer_that_comes_back_on_usb_2_only_sees_one_look_for_usb_3() {
    let mut device = alone_on_usb_2();
    device.run(DAY_MS, computer(false, true));
    assert_eq!(device.went(), [Go::Usb3, Go::Usb2], "once, and then it stays");
    assert_eq!(device.link.why(), Some(Why::NoHost));
    // the computer resets it and sets it up again: no new look
    device.step(10, TRIES_IT);
    device.run(DAY_MS, computer(false, true));
    assert_eq!(device.moves.len(), 2);
}

#[test]
fn a_usb_3_link_that_does_not_hold_on_the_new_look_ends_on_usb_2_for_good() {
    let mut device = alone_on_usb_2();
    device.run(DAY_MS, |usb3, on_ms| if usb3 { TRIES_IT } else { computer(true, true)(usb3, on_ms) });
    assert_eq!(device.went(), [Go::Usb3, Go::Usb2]);
    assert_eq!(device.link.why(), Some(Why::DidNotHold));
}

#[test]
fn a_computer_that_wakes_on_the_first_usb_2_stay_after_the_loss_gets_usb_3() {
    let mut device = Device::start();
    device.run(60_000, computer(true, true));
    device.step(10, GONE);
    device.run(2_000, |_, _| NOTHING);
    assert_eq!(device.usb3, Some(false), "not yet left a second time");
    device.run(60_000, computer(true, true));
    assert_eq!((device.usb3, device.link.why()), (Some(true), None));
}

/// The worst there is: a USB 3 link that holds for a moment and then fails without a word,
/// and a computer that takes the device on USB 2.
#[test]
fn the_looks_for_usb_3_are_counted() {
    let mut device = alone_on_usb_2();
    let mut looked = 0;
    for _ in 0..100 {
        for _ in 0..100 {
            if device.usb3 == Some(false) {
                device.run(10, computer(false, true));
            }
        }
        if device.usb3 != Some(true) {
            continue;
        }
        looked += 1;
        device.step(10, TRIES_IT);
        device.step(200, USES);
        device.step(10, GONE);
        while device.usb3 == Some(true) {
            device.step(100, NOTHING);
        }
    }
    assert_eq!((looked, device.usb3), (LOOKS, Some(false)));
}

#[test]
fn a_program_that_speaks_keeps_it_on_usb_2() {
    let mut device = alone_on_usb_2();
    device.run(200, computer(true, true));
    assert_eq!((device.usb3, device.went()), (Some(false), vec![]), "not yet");
    device.step(10, Seen { spoken: true, ..USES });
    device.run(DAY_MS, |_, _| USES);
    assert_eq!(device.went(), []);
}

#[test]
fn told_to_be_on_usb_2_it_does_not_look_again() {
    let mut device = Device::start();
    let go = device.link.leave();
    device.goes(go);
    device.run(60_000, |_, _| NOTHING);
    device.moves.clear();
    device.run(DAY_MS, computer(true, true));
    assert!(device.went().iter().all(|&go| go == Go::Usb2), "{:?}", device.went());
}

#[test]
fn a_computer_that_tries_in_vain_gets_the_bootloader_after_a_minute() {
    type Tries = fn(bool, u32) -> Seen;
    type Starts = (&'static str, fn() -> Device);
    let computers: [(&str, Tries); 4] = [
        ("on both links", |_, _| TRIES_IT),
        ("on USB 2 only", |usb3, on_ms| Seen { tried: !usb3 && on_ms < 500, ..NOTHING }),
        ("on USB 3 only", |usb3, on_ms| Seen { present: usb3, tried: usb3 && on_ms < 500, ..NOTHING }),
        ("with a link that drops", |usb3, on_ms| Seen { lost: usb3 && on_ms > 400, ..TRIES_IT }),
    ];
    let starts: [Starts; 5] = [
        ("from the start", Device::start),
        ("told to be on USB 2", || Device::from(Link::start(true))),
        ("after a stay on USB 3", || {
            let mut device = Device::start();
            device.run(60_000, computer(true, true));
            device
        }),
        ("after a stay on USB 2", || {
            let mut device = Device::start();
            device.run(60_000, computer(false, true));
            device
        }),
        ("after hours with nobody", || {
            let mut device = Device::start();
            device.run(10_000_000, |_, _| NOTHING);
            device
        }),
    ];
    for (which, tries) in computers {
        for (whence, from) in starts {
            let mut device = from();
            let held = device.link.held;
            let began = device.now;
            device.run(80_000, tries);
            if held && which == "on USB 3 only" {
                // it stays off USB 3 as told: that computer never sees it
                assert_eq!(device.usb3, Some(false));
                continue;
            }
            let &(at, go) = device.moves.last().unwrap();
            assert_eq!(go, Go::Bootloader, "{which}, {whence}");
            assert!((FAILING_MS..FAILING_MS + 12_000).contains(&(at - began)), "{which}, {whence}: {at}");
        }
    }
}

#[test]
fn a_computer_that_stopped_trying_does_not_send_it_to_the_bootloader() {
    let mut device = Device::start();
    for _ in 0..100 {
        device.run(30_000, |_, _| TRIES_IT);
        device.run(STOPPED_MS + 1_000, |_, _| THERE);
    }
    assert!(!device.went().contains(&Go::Bootloader));
}

#[test]
fn told_to_leave_it_stays_off_usb_3_until_told_to_stay_or_unplugged() {
    let mut device = Device::start();
    device.run(60_000, computer(true, true));
    let go = device.link.leave();
    assert_eq!(go, Go::Usb2);
    device.goes(go);
    device.run(60_000, computer(true, true));
    assert_eq!(device.went(), [Go::Usb2]);
    assert_eq!(device.link.why(), Some(Why::Asked));
    // the computer goes: USB 2 is started again, so that one that comes back finds it
    device.run(3_600_000, |_, _| NOTHING);
    assert!(device.went().iter().all(|&go| go == Go::Usb2) && device.moves.len() > 100);

    let go = device.link.stay();
    assert_eq!(go, Go::Usb3);
    device.moves.clear();
    device.usb3 = Some(true);
    device.on_ms = 0;
    device.run(60_000, computer(true, true));
    assert_eq!((device.went(), device.link.why()), (vec![], None));

    let (link, go) = Link::start(true);
    assert_eq!((go, link.why()), (Go::Usb2, Some(Why::Asked)), "a try that ended in a reset");
}

#[test]
fn told_to_stay_it_falls_back_like_at_the_start() {
    let (mut link, _) = Link::start(true);
    let go = link.stay();
    let mut device = Device::from((link, go));
    device.run(3_600_000, computer(false, true));
    assert_eq!(device.moves, [(HOST_MS, Go::Usb2)]);
    assert_eq!(device.link.why(), Some(Why::NoHost));
}

/// Numbers that look random and are the same in every run.
fn numbers(mut state: u32) -> impl FnMut(u32) -> u32 {
    move |below| {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (state >> 8) % below
    }
}

/// From whatever state chance leaves it in: it is never on a link that nobody enumerates for
/// longer than that link's limit, a computer that works has it for good after a few moves, and
/// one that fails gets the bootloader. An enumerated device takes commands, `0xD1` among them,
/// so every state has its way there.
#[test]
fn no_state_is_without_a_way_out_and_none_switches_without_end() {
    for seed in 0..3_000 {
        let mut next = numbers(seed);
        let mut device = Device::from(Link::start(next(4) == 0));
        for _ in 0..next(400) {
            let Some(usb3) = device.usb3 else { break };
            let passed = [0, 1, 7, 90, 400, 2_900, 5_000, 11_000][next(8) as usize];
            match next(40) {
                0 if !usb3 => {
                    let go = device.link.stay();
                    device.goes(go);
                }
                0 => {
                    let go = device.link.leave();
                    device.goes(go);
                }
                _ => device.step(
                    passed,
                    Seen {
                        present: usb3 && next(3) != 0,
                        tried: next(3) == 0,
                        enumerated: next(3) == 0,
                        spoken: next(5) == 0,
                        lost: usb3 && next(6) == 0,
                    },
                ),
            }
        }
        if device.usb3.is_none() {
            continue; // in the bootloader
        }
        device.moves.clear();
        let from = (device.link, device.usb3, device.now);
        let again = || Device { link: from.0, usb3: from.1, now: from.2, on_ms: 0, moves: Vec::new() };

        for idle in [NOTHING, THERE] {
            let mut device = again();
            for _ in 0..30 {
                let moves = device.moves.len();
                device.run(USB2_MS.max(ENUMERATE_MS), |_, _| idle);
                assert!(device.usb3.is_none() || device.moves.len() > moves, "seed {seed}: it hangs");
            }
        }
        for (on_usb3, on_usb2) in [(true, true), (false, true)] {
            let mut device = again();
            device.run(120_000, computer(on_usb3, on_usb2));
            assert!(device.moves.len() <= 6, "seed {seed}: {:?}", device.moves);
            assert!(device.usb3.is_none() || device.link.enumerated_ms.is_some_and(|ms| ms > 60_000));
        }
        let mut device = again();
        // the pauses between two links do not count
        device.run(FAILING_MS + 5_000, |_, _| TRIES_IT);
        assert_eq!(device.usb3, None, "seed {seed}: no way to the bootloader");
    }
}

#[test]
fn the_loop_belongs_to_the_link_until_the_computer_is_done() {
    let (mut link, _) = Link::start(false);
    assert!(link.setting_up(), "on USB 3 from its start");
    assert_eq!(link.turn(100, TRIES_IT), None);
    assert_eq!(link.turn(80, USES), None);
    assert!(link.setting_up(), "it goes on asking for a moment");
    assert_eq!(link.turn(SETTLED_MS - 1, USES), None);
    assert!(link.setting_up() && !link.take_settled());
    assert_eq!(link.turn(1, USES), None);
    assert!(!link.setting_up() && link.take_settled());
    assert_eq!(link.turn(5_000, USES), None);
    assert!(!link.take_settled(), "said once");
    // the computer sets it up again
    assert_eq!(link.turn(1, TRIES_IT), None);
    assert!(link.setting_up());
    assert_eq!(link.turn(1, Seen { spoken: true, ..USES }), None);
    assert!(!link.setting_up() && link.take_settled(), "a command says it is done");

    let (mut link, _) = Link::start(true);
    assert_eq!(link.turn(1_000, NOTHING), None);
    assert!(!link.setting_up(), "on USB 2 nothing trains, and nobody is there");
    assert_eq!(link.turn(1, Seen { tried: true, ..NOTHING }), None);
    assert!(link.setting_up());
}

#[test]
fn a_device_is_enumerated_with_an_address_and_its_configuration_read() {
    let device = [0x80, 6, 0, 1, 0, 0, 18, 0];
    let configuration = [0x80, 6, 0, 2, 0, 0, 9, 0];
    let mut host = Host::default();
    assert!(!host.take_tried());
    host.request(&configuration);
    host.request(&device);
    assert!(host.take_tried() && !host.take_tried(), "told once");
    host.addressed();
    assert!(!host.enumerated(), "read before the address does not count");
    host.request(&device);
    assert!(!host.enumerated());
    host.request(&configuration);
    assert!(host.enumerated());
    host.take_tried();
    host.gone();
    assert!(!host.enumerated() && !host.take_tried(), "the link went: the computer did nothing");
    host.addressed();
    host.request(&configuration);
    host.reset();
    assert!(!host.enumerated() && host.take_tried());
    // a request of the same number that is not the standard one
    host.addressed();
    host.request(&[0xC0, 6, 0, 2, 0, 0, 9, 0]);
    assert!(!host.enumerated());
}
