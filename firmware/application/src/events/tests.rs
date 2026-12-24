//! The firmware's order of steps ([`Burst`], [`Aside`], [`acknowledge`]: the code the chip runs)
//! against stand-ins for the block with a host behind them. Which stand-in the block is like is not
//! known. The host checks what it gets: every packet of the stream once and in order, and an
//! endpoint that is not touched while its packets are on their way.

use std::collections::VecDeque;

use super::*;

/// What the block does with an event that comes while it holds another.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Keeps {
    /// One event: a new one takes the place of the last.
    TheNewest,
    /// One of each endpoint, of which it shows the lowest; a write clears the one it shows.
    OneOfEach,
    /// All, showing the oldest, which a write clears.
    OldestFirst,
    /// All, showing the newest, which a write clears: the older one shows again afterwards.
    NewestFirst,
}

const ALL: [Keeps; 4] = [Keeps::TheNewest, Keeps::OneOfEach, Keeps::OldestFirst, Keeps::NewestFirst];
const ENDPOINTS: [Event; 3] = [Event::STREAM, Event::COMMAND, Event::REPLY];
const PACKETS: u32 = 4;
const PACKET_TICKS: u32 = 4 * TICKS_PER_US;
/// What one access to a register takes.
const ACCESS_TICKS: u32 = 2;

fn at(event: Event) -> usize {
    ENDPOINTS.iter().position(|&known| known == event).unwrap()
}

#[derive(Default)]
struct Endpoint {
    sequence: u32,
    /// Packets that have gone and are not counted yet, and when they will be.
    uncounted: Option<u32>,
    address: u32,
    armed: u32,
    told: bool,
    /// When the host's next packet is through.
    next: u32,
}

struct Usb {
    keeps: Keeps,
    events: Vec<Event>,
    /// Events on their way into the register.
    coming: VecDeque<(u32, Event)>,
    endpoints: [Endpoint; 3],
    time: u32,
    random: u32,
    /// The host sends commands, and stops some bursts before their end.
    busy: bool,
    /// What it got of the stream.
    packets: u32,
    /// The commands sent, and the replies it still waits for.
    commands: u32,
    waits: bool,
    /// When the last burst ended, and the longest an ended one stood.
    ended: Option<u32>,
    stood: u32,
    accesses: u32,
}

impl Usb {
    fn new(keeps: Keeps, seed: u32) -> Self {
        let endpoints = [30, 31, 30].map(|sequence| Endpoint { sequence, ..Endpoint::default() });
        Self {
            keeps,
            events: Vec::new(),
            coming: VecDeque::new(),
            endpoints,
            time: 0,
            random: seed,
            busy: true,
            packets: 0,
            commands: 0,
            waits: false,
            ended: None,
            stood: 0,
            accesses: 0,
        }
    }

    fn below(&mut self, most: u32) -> u32 {
        self.random ^= self.random << 13;
        self.random ^= self.random >> 17;
        self.random ^= self.random << 5;
        (self.random >> 8) % most
    }

    fn ticks(&mut self, ticks: u32) {
        for _ in 0..ticks {
            self.time += 1;
            self.tick();
        }
    }

    fn tick(&mut self) {
        for endpoint in &mut self.endpoints {
            if endpoint.uncounted.is_some_and(|due| due <= self.time) {
                endpoint.uncounted = None;
                endpoint.sequence = (endpoint.sequence + 1) & 0x1F;
            }
        }
        while self.coming.front().is_some_and(|&(due, _)| due <= self.time) {
            let (_, event) = self.coming.pop_front().unwrap();
            self.keep(event);
        }
        for event in ENDPOINTS {
            let endpoint = &self.endpoints[at(event)];
            if !endpoint.told || endpoint.armed == 0 || endpoint.next > self.time {
                continue;
            }
            if event == Event::COMMAND && (!self.busy || self.waits) {
                continue;
            }
            self.packet(event);
        }
    }

    /// A packet goes through.
    fn packet(&mut self, event: Event) {
        let stops = event == Event::STREAM && self.busy && self.below(40) == 0;
        let time = self.time;
        let endpoint = &mut self.endpoints[at(event)];
        endpoint.armed -= 1;
        let last = endpoint.armed == 0 || stops;
        match event {
            Event::STREAM => {
                assert_eq!(endpoint.address, self.packets * PACKET, "every packet once, in order");
                self.packets += 1;
                endpoint.address += PACKET;
                endpoint.next = time + PACKET_TICKS;
            }
            Event::COMMAND => {
                self.commands += 1;
                self.waits = true;
            }
            _ => {
                self.waits = false;
                // the next command, at any moment of a burst
                let pause = self.below(200 * TICKS_PER_US);
                self.endpoints[at(Event::COMMAND)].next = time + pause;
            }
        }
        // the event comes with the count, after it or before it
        let (counted, comes) = match self.below(4) {
            0 if last => (self.below(SETTLE_TICKS / 2), 0),
            1 if last => (0, self.below(SETTLE_TICKS / 2)),
            _ => (0, 0),
        };
        let endpoint = &mut self.endpoints[at(event)];
        if counted == 0 {
            endpoint.sequence = (endpoint.sequence + 1) & 0x1F;
        } else {
            endpoint.uncounted = Some(time + counted);
        }
        if last {
            (endpoint.armed, endpoint.told) = (0, false);
            if event == Event::STREAM {
                self.ended = Some(time);
            }
            if comes == 0 {
                self.keep(event);
            } else {
                self.coming.push_back((time + comes, event));
                self.coming.make_contiguous().sort_by_key(|coming| coming.0);
            }
        }
    }

    fn keep(&mut self, event: Event) {
        match self.keeps {
            Keeps::TheNewest => self.events = vec![event],
            Keeps::OneOfEach if self.events.contains(&event) => {}
            Keeps::OneOfEach => {
                self.events.push(event);
                self.events.sort_by_key(|event| event.0);
            }
            Keeps::OldestFirst => self.events.push(event),
            Keeps::NewestFirst => self.events.insert(0, event),
        }
    }

    fn access(&mut self) {
        self.accesses += 1;
        self.ticks(ACCESS_TICKS);
    }
}

impl Block for Usb {
    fn status(&mut self) -> u32 {
        self.access();
        self.events.first().map_or(0, |event| TRANSACTION | event.0)
    }

    fn clear(&mut self) {
        self.access();
        if !self.events.is_empty() {
            self.events.remove(0);
        }
    }

    fn control(&mut self, event: Event) -> u32 {
        self.access();
        let endpoint = &self.endpoints[at(event)];
        endpoint.sequence << 21 | endpoint.armed << 16
    }

    fn set_control(&mut self, event: Event, value: u32) {
        self.access();
        let endpoint = &mut self.endpoints[at(event)];
        assert!(!endpoint.told, "{event:?}: written while its packets are on their way");
        assert_eq!(moved(value >> 21, endpoint.sequence), 0, "{event:?}: with another number");
        assert_eq!(endpoint.uncounted, None, "{event:?}: before all is counted");
        endpoint.armed = value >> 16 & 0x1F;
    }

    fn point(&mut self, event: Event, address: u32) {
        self.access();
        self.endpoints[at(event)].address = address;
    }

    fn tell(&mut self, value: u32) {
        self.access();
        let event = match value & 0x3F {
            0x07 => Event::STREAM,
            0x09 => Event::COMMAND,
            _ => Event::REPLY,
        };
        let time = self.time;
        let endpoint = &mut self.endpoints[at(event)];
        assert_eq!(endpoint.armed, value >> 6);
        endpoint.told = true;
        endpoint.next = endpoint.next.max(time + PACKET_TICKS);
        if event == Event::STREAM
            && let Some(ended) = self.ended.take()
        {
            self.stood = self.stood.max(time - ended);
        }
    }

    // the timer counts down; reading it is not one of the block's registers
    fn now(&mut self) -> u32 {
        self.ticks(1);
        0u32.wrapping_sub(self.time)
    }

    fn since(&mut self, start: u32) -> u32 {
        start.wrapping_sub(self.now())
    }
}

/// What `usb3_block.rs` does around the shared steps.
struct Firmware {
    burst: Burst,
    number: u32,
    command: Aside,
    reply: Aside,
    looked: u32,
    /// The commands handled.
    handled: u32,
}

impl Firmware {
    fn new(usb: &mut Usb) -> Self {
        let now = usb.now();
        let mut firmware = Self {
            burst: Burst::new(now),
            number: 0,
            command: Aside::default(),
            reply: Aside::default(),
            looked: now,
            handled: 0,
        };
        firmware.arm_aside(usb, Event::COMMAND);
        firmware
    }

    fn stream(&mut self, usb: &mut Usb) {
        self.burst.start(usb, self.base(), PACKETS);
    }

    fn base(&self) -> u32 {
        self.number * PACKETS * PACKET
    }

    fn arm_aside(&mut self, usb: &mut Usb, event: Event) {
        let kept = usb.control(event) & SEQUENCE;
        let side = if event == Event::REPLY { &mut self.reply } else { &mut self.command };
        side.arm(kept >> 21);
        usb.set_control(event, kept | 1 << 16);
        usb.tell(if event == Event::REPLY { 0x4B } else { 0x49 });
    }

    fn turn(&mut self, usb: &mut Usb, streams: bool) {
        for look in 0..64 {
            if !streams {
                break;
            }
            let status = usb.status();
            if Event::STREAM.is_named_by(status) {
                self.stream_event(usb, false);
            } else if status & TRANSACTION != 0 {
                break;
            } else if (look % 8 == 0 || self.burst.is_unsure()) && self.burst.look(usb) {
                self.stream_event(usb, true);
            }
            // the HSPI block's registers
            usb.ticks(6);
        }
        match Event::of(usb.status()) {
            Some(Event::STREAM) => self.stream_event(usb, false),
            Some(event) => self.bulk_event(usb, event, false),
            None if usb.since(self.looked) >= LOOK_US * TICKS_PER_US => {
                self.looked = usb.now();
                for (event, side) in [(Event::REPLY, &mut self.reply), (Event::COMMAND, &mut self.command)]
                    .map(|(event, side)| (event, side.look(usb, event)))
                {
                    if side {
                        self.bulk_event(usb, event, true);
                    }
                }
            }
            None => {}
        }
    }

    fn stream_event(&mut self, usb: &mut Usb, late: bool) {
        let noticed = usb.now();
        let Some(control) = self.burst.ended(usb, late) else { return };
        if self.burst.is_whole(control) {
            self.number += 1;
            // now and then the frames of the next are not all there
            if usb.below(8) != 0
                && let Some(control) = self.burst.steady(usb, control, noticed, 5)
            {
                self.burst.follow(usb, control, self.base(), PACKETS);
                return;
            }
            self.burst.take(usb, control);
            assert_eq!(self.burst.waiting, 0);
            self.burst.start(usb, self.base(), PACKETS);
        } else {
            self.burst.take(usb, control);
            self.burst.rest(usb, PACKETS);
        }
    }

    fn bulk_event(&mut self, usb: &mut Usb, event: Event, late: bool) {
        let side = if event == Event::REPLY { &mut self.reply } else { &mut self.command };
        let Some(control) = side.ended(usb, event, late) else { return };
        side.take(usb, event, control);
        if event == Event::COMMAND {
            self.handled += 1;
            assert_eq!(self.handled, usb.commands, "each command once");
            let work = usb.below(10 * TICKS_PER_US);
            usb.ticks(work);
            self.arm_aside(usb, Event::REPLY);
            self.arm_aside(usb, Event::COMMAND);
        }
    }
}

#[test]
fn a_stream_with_commands_at_any_moment_stays_whole_whatever_the_block_keeps() {
    for keeps in ALL {
        let (mut crossed, mut lost, mut stood) = (0, 0, 0);
        for seed in 1..=20u32 {
            let mut usb = Usb::new(keeps, 0x9E37_79B9u32.wrapping_mul(seed));
            let mut firmware = Firmware::new(&mut usb);
            firmware.stream(&mut usb);
            // a third of a second each
            while usb.time < 5_000_000 {
                firmware.turn(&mut usb, true);
            }
            // nothing stood still: a burst takes 16 µs and a command some 100
            assert!(usb.packets > 60_000, "{keeps:?}, {seed}: {} packets", usb.packets);
            assert!(usb.commands > 1_500, "{keeps:?}, {seed}: {} commands", usb.commands);
            assert!(usb.commands - firmware.handled <= 1);
            crossed += firmware.burst.crossed;
            lost += firmware.burst.lost;
            stood = stood.max(usb.stood);
        }
        assert!(crossed > 0, "{keeps:?}: events met");
        assert!(lost > 0 || keeps != Keeps::TheNewest, "one that keeps one event loses the other");
        // what the README says of the ring's reserve; the cut ones stand 50 µs longer
        println!("{keeps:?}: {crossed} met, {lost} lost, stood {} us at most", stood / TICKS_PER_US);
        assert!(stood < 95 * TICKS_PER_US, "{keeps:?}: {} us", stood / TICKS_PER_US);
    }
}

#[test]
fn a_burst_that_went_whole_and_lost_its_event_goes_on_within_30_us() {
    let mut usb = Usb::new(Keeps::TheNewest, 1);
    usb.busy = false;
    let mut firmware = Firmware::new(&mut usb);
    firmware.stream(&mut usb);
    for _ in 0..2_000 {
        firmware.turn(&mut usb, true);
        // wiped by a write that meant another
        if usb.below(3) == 0 {
            usb.events.clear();
        }
    }
    let before = firmware.burst.lost;
    for _ in 0..200 {
        while usb.ended.is_none() {
            usb.ticks(1);
        }
        usb.ticks(SETTLE_TICKS);
        usb.events.clear();
        while usb.ended.is_some() {
            firmware.turn(&mut usb, true);
        }
    }
    assert!(firmware.burst.lost >= before + 200);
    assert!(usb.stood < 30 * TICKS_PER_US, "{} us", usb.stood / TICKS_PER_US);
}

#[test]
fn a_command_whose_event_is_lost_is_answered_without_a_stream_too() {
    for keeps in ALL {
        let mut usb = Usb::new(keeps, 7);
        let mut firmware = Firmware::new(&mut usb);
        let mut wiped = 0;
        while usb.commands < 500 {
            // every event wiped that is there now, a command's or a taken reply's
            if usb.below(3) == 0 && !usb.events.is_empty() {
                usb.events.clear();
                wiped += 1;
            }
            // and doubt about the last event, which holds a real one for its second report
            firmware.command.repeats |= usb.below(5) == 0;
            firmware.turn(&mut usb, false);
            assert!(usb.time < 100_000_000, "{keeps:?}: the commands stopped at {}", usb.commands);
        }
        assert!(wiped > 50);
        assert!(firmware.handled >= 499);
    }
}

#[test]
fn a_reset_of_the_link_leaves_no_command_to_be_found() {
    let mut usb = Usb::new(Keeps::OneOfEach, 3);
    let mut firmware = Firmware::new(&mut usb);
    usb.busy = false;
    // the block's registers start at 0, the endpoint is not armed
    usb.endpoints[at(Event::COMMAND)] = Endpoint::default();
    firmware.command.disarm();
    for _ in 0..2_000 {
        firmware.turn(&mut usb, false);
    }
    assert_eq!(firmware.handled, 0);
}

#[test]
fn an_endpoint_whose_number_never_moved_has_no_event_held_back() {
    let mut usb = Usb::new(Keeps::TheNewest, 1);
    let mut aside = Aside::default();
    aside.arm(31);
    aside.repeats = true;
    assert!(aside.ended(&mut usb, Event::COMMAND, false).is_some());
    aside.arm(30);
    aside.repeats = true;
    assert!(aside.ended(&mut usb, Event::COMMAND, false).is_some(), "it has moved");
    aside.arm(31);
    aside.repeats = true;
    assert!(aside.ended(&mut usb, Event::COMMAND, false).is_none(), "now it is known to");
    // a new packet, across the wrap
    usb.endpoints[at(Event::COMMAND)].sequence = 0;
    assert!(aside.ended(&mut usb, Event::COMMAND, false).is_some());
}

/// The block's registers a burst of a relay costs from the look that finds its event to telling
/// the host of the next. It was 7 before #300, with one blind write to acknowledge.
#[test]
fn a_burst_in_the_usual_case_takes_nine_register_accesses() {
    let mut usb = Usb::new(Keeps::TheNewest, 1);
    usb.busy = false;
    let mut firmware = Firmware::new(&mut usb);
    firmware.stream(&mut usb);
    usb.ticks(20 * TICKS_PER_US);
    let before = usb.accesses;
    assert!(Event::STREAM.is_named_by(usb.status()));
    let noticed = usb.now();
    let control = firmware.burst.ended(&mut usb, false).unwrap();
    let control = firmware.burst.steady(&mut usb, control, noticed, 0).unwrap();
    firmware.burst.follow(&mut usb, control, PACKETS * PACKET, PACKETS);
    assert_eq!(usb.accesses - before, 9);
}

#[test]
fn the_register_names_one_event() {
    assert_eq!(Event::of(0x1200), None);
    assert_eq!(Event::of(0x1101), Some(Event::STREAM));
    // the other flags of the register do not count
    assert!(Event::COMMAND.is_named_by(0x020B));
    assert!(!Event::COMMAND.is_named_by(0x0200) && !Event::COMMAND.is_named_by(0x1201));
}
