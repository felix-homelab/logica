//! The firmware's way with events, against three stand-ins for what the block may do with two at
//! a time. Which of them the block is, is not known; the way it was done before loses an event on
//! two of them.

use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Keeps {
    /// One event: a new one takes the place of the last.
    TheNewest,
    /// One of each endpoint, of which it shows the lowest; a write clears the one it shows.
    OneOfEach,
    /// All, in their order; a write clears the oldest, which is the one it shows.
    All,
}

const ENDPOINTS: [Event; 3] = [Event::STREAM, Event::COMMAND, Event::REPLY];

struct Block {
    keeps: Keeps,
    events: Vec<Event>,
    /// Each endpoint's sequence number.
    sequences: [u32; 3],
}

fn at(event: Event) -> usize {
    ENDPOINTS.iter().position(|&known| known == event).unwrap()
}

impl Block {
    fn new(keeps: Keeps) -> Self {
        // just before the numbers wrap
        Self { keeps, events: Vec::new(), sequences: [30; 3] }
    }

    fn ends(&mut self, event: Event) {
        let sequence = &mut self.sequences[at(event)];
        *sequence = (*sequence + 1) & 0x1F;
        match self.keeps {
            Keeps::TheNewest => self.events = vec![event],
            Keeps::OneOfEach if self.events.contains(&event) => {}
            Keeps::OneOfEach => {
                self.events.push(event);
                self.events.sort_by_key(|event| event.0);
            }
            Keeps::All => self.events.push(event),
        }
    }

    fn status(&self) -> u32 {
        self.events.first().map_or(0, |event| TRANSACTION | event.0)
    }

    fn write(&mut self) {
        if !self.events.is_empty() {
            self.events.remove(0);
        }
    }
}

/// The order of steps in which `usb3_block.rs` handles an event, with a chance for something to
/// happen on the bus before each. `careful` is how it does it now, otherwise how it did.
struct Firmware {
    careful: bool,
    sides: [Aside; 3],
    handled: Vec<Event>,
}

impl Firmware {
    fn new(careful: bool, block: &Block) -> Self {
        let mut sides = [Aside::default(); 3];
        for (side, &sequence) in sides.iter_mut().zip(&block.sequences) {
            side.arm(sequence);
        }
        Self { careful, sides, handled: Vec::new() }
    }

    fn turn(&mut self, block: &mut Block, bus: &mut dyn FnMut(&mut Block)) {
        bus(block);
        let Some(event) = Event::of(block.status()) else {
            for (at, event) in ENDPOINTS.into_iter().enumerate() {
                if self.careful && self.sides[at].is_late(block.sequences[at]) {
                    self.handle(block, event);
                }
            }
            return;
        };
        bus(block);
        if !self.careful {
            block.write();
        } else {
            let repeated = self.sides[at(event)].is_repeated(block.sequences[at(event)]);
            let status = block.status();
            // the moment that is left: between this look at the register and the write
            bus(block);
            if event.is_named_by(status) {
                block.write();
            }
            self.sides[at(event)].acknowledged(event.may_repeat(status, block.status()));
            if repeated {
                return;
            }
        }
        bus(block);
        self.handle(block, event);
        bus(block);
    }

    fn handle(&mut self, block: &Block, event: Event) {
        self.handled.push(event);
        self.sides[at(event)].arm(block.sequences[at(event)]);
    }
}

/// One event, and a second one on another endpoint at the `step`th chance; what was handled.
fn two(keeps: Keeps, careful: bool, first: Event, second: Event, step: u32) -> Vec<Event> {
    let mut block = Block::new(keeps);
    let mut firmware = Firmware::new(careful, &block);
    block.ends(first);
    let mut chances = 0;
    for _ in 0..12 {
        firmware.turn(&mut block, &mut |block| {
            if chances == step {
                block.ends(second);
            }
            chances += 1;
        });
    }
    assert!(chances > step, "the second event came");
    firmware.handled.sort_by_key(|event| event.0);
    firmware.handled
}

#[test]
fn an_event_is_handled_once_whenever_another_endpoints_comes() {
    for keeps in [Keeps::TheNewest, Keeps::OneOfEach, Keeps::All] {
        let mut lost_before = 0;
        for first in ENDPOINTS {
            for second in ENDPOINTS.into_iter().filter(|&second| second != first) {
                for step in 0..6 {
                    let mut both = vec![first, second];
                    both.sort_by_key(|event| event.0);
                    let what = format!("{keeps:?}: {first:?}, then {second:?} at {step}");
                    assert_eq!(two(keeps, true, first, second, step), both, "{what}");
                    lost_before += u32::from(two(keeps, false, first, second, step) != both);
                }
            }
        }
        // the fault, with the acknowledgement as it was
        assert_eq!(lost_before > 0, keeps != Keeps::All, "{keeps:?}: {lost_before} lost");
    }
}

#[test]
fn a_long_run_of_events_at_any_moment_loses_and_repeats_none() {
    for keeps in [Keeps::TheNewest, Keeps::OneOfEach, Keeps::All] {
        let mut block = Block::new(keeps);
        let mut firmware = Firmware::new(true, &block);
        let (mut random, mut ended) = (0x9E37_79B9u32, [0usize; 3]);
        for turn in 0..200_000 {
            let armed: Vec<bool> =
                (0..3).map(|at| firmware.sides[at].armed == Some(block.sequences[at])).collect();
            let mut free = armed;
            firmware.turn(&mut block, &mut |block| {
                random ^= random << 13;
                random ^= random >> 17;
                random ^= random << 5;
                let at = (random >> 8) as usize % 3;
                // the host takes only what is armed; the last turns bring nothing new
                if random & 7 == 0 && free[at] && turn < 199_900 {
                    (free[at], ended[at]) = (false, ended[at] + 1);
                    block.ends(ENDPOINTS[at]);
                }
            });
        }
        for (at, event) in ENDPOINTS.into_iter().enumerate() {
            let handled = firmware.handled.iter().filter(|&&handled| handled == event).count();
            assert!(ended[at] > 1_000);
            assert_eq!(handled, ended[at], "{keeps:?}: {event:?}");
        }
    }
}

#[test]
fn an_arming_that_goes_on_is_not_late() {
    let mut late = Late::default();
    for place in [None, Some(1), Some(2), None, Some(2), Some(3)] {
        assert!(!late.look(place), "{place:?}");
    }
    assert!(late.look(Some(3)));
    assert!(!late.look(Some(3)), "said once, then it has two looks again");
    // an endpoint that is not armed, or of which nothing has gone, is never late
    let mut aside = Aside::default();
    assert!(!aside.is_late(5) && !aside.is_late(5));
    aside.arm(5);
    assert!(!aside.is_late(5) && !aside.is_late(5));
    assert!(!aside.is_late(6) && aside.is_late(6));
    aside.disarm();
    assert!(!aside.is_late(7) && !aside.is_late(7));
}

#[test]
fn only_an_event_that_was_not_acknowledged_can_be_a_repeated_one() {
    let mut aside = Aside::default();
    aside.arm(31);
    assert!(!aside.is_repeated(31), "never dropped on the sequence number alone");
    aside.acknowledged(true);
    assert!(!aside.is_repeated(0), "a packet has come since, across the wrap");
    aside.acknowledged(true);
    assert!(aside.is_repeated(31));
    assert!(!aside.is_repeated(31), "once");
}

#[test]
fn the_register_names_one_event() {
    assert_eq!(Event::of(0x1200), None);
    assert_eq!(Event::of(0x1101), Some(Event::STREAM));
    // the other flags of the register do not count
    assert!(Event::COMMAND.is_named_by(0x020B));
    assert!(!Event::COMMAND.is_named_by(0x0200) && !Event::COMMAND.is_named_by(0x1201));
    assert!(!Event::COMMAND.may_repeat(0x0201, 0) && !Event::COMMAND.may_repeat(0x0201, 0x1101));
    assert!(Event::COMMAND.may_repeat(0x1101, 0x1101), "another in its place: not written");
    assert!(Event::COMMAND.may_repeat(0x0201, 0x0201), "written, and still there");
}
