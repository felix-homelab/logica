//! The firmware's order of steps ([`Burst`], [`Aside`], [`acknowledge`]: the code the chip runs)
//! against stand-ins for the block with a host behind them. Which stand-in the block is like is not
//! known. The host checks what it gets: every packet of the stream once and in order, and an
//! endpoint that is not touched while its packets are on their way.

use std::collections::VecDeque;

use super::*;
use crate::failure::{
    ARMS_AGAIN, BEHAVIOURS, BETWEEN_BURSTS, HELD_LOOKS_AGAIN, LAST_WENT, NO_SEARCH, READY_GAP_US,
    SPACED_READY,
};
use crate::stall::Rests;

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
    /// The block answers nothing here since then, until the endpoint is armed anew.
    deaf: Option<u32>,
    /// The host took the last packet and its word for that was lost.
    unheard: bool,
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
    /// The firmware may tell the host of the command's or the reply's endpoint more than once.
    tells_again: bool,
    /// When the host was told last, and the shortest time between two such.
    told: Option<u32>,
    told_after: u32,
    /// A command that meets a burst breaks something, as a DLA's block does.
    breaks: Option<Breaks>,
    /// How often one did, and the longest an endpoint stood still by it.
    broke: u32,
    stands: u32,
}

/// What the bench's records show of a command that meets a burst (`README.md`, "Two faults").
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Breaks {
    /// The command's packet is lost, and its endpoint answers no further try.
    TheCommand,
    /// The host's word for the burst's last packet is lost.
    TheLastWord,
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
            tells_again: false,
            told: None,
            told_after: u32::MAX,
            breaks: None,
            broke: 0,
            stands: 0,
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
            if endpoint.deaf.is_some() || endpoint.unheard {
                continue;
            }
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
        let burst = &mut self.endpoints[at(Event::STREAM)];
        let meets = burst.told && (1..PACKETS).contains(&burst.armed);
        if event == Event::COMMAND && meets && !burst.unheard {
            match self.breaks {
                Some(Breaks::TheCommand) => {
                    self.broke += 1;
                    self.endpoints[at(event)].deaf = Some(self.time);
                    return;
                }
                Some(Breaks::TheLastWord) if burst.armed == 1 => {
                    self.broke += 1;
                    burst.unheard = true;
                    self.packets += 1;
                }
                _ => {}
            }
        }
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
        let time = self.time;
        let endpoint = &mut self.endpoints[at(event)];
        if let Some(since) = endpoint.deaf.take() {
            self.stands = self.stands.max(time - since);
            endpoint.told = false;
        }
        if endpoint.unheard {
            endpoint.told = false;
            // the host goes on only after the packet it has
            if moved(value >> 21, endpoint.sequence) == 1 {
                endpoint.unheard = false;
                endpoint.sequence = (endpoint.sequence + 1) & 0x1F;
            }
        }
        if event == Event::COMMAND && self.breaks.is_some() {
            // turned away for the moment, and told afterwards
            endpoint.told = false;
        }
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
        if let Some(before) = self.told.replace(time) {
            self.told_after = self.told_after.min(time - before);
        }
        let again = self.tells_again && event != Event::STREAM;
        let endpoint = &mut self.endpoints[at(event)];
        if again && (endpoint.told || endpoint.armed == 0) {
            // it knows, or the packet has gone since: the block turns it away
            return;
        }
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
    behaviour: u8,
    later: Later,
    /// The events that waited for the end of a burst, and the commands handled with one out.
    waited: u32,
    beside: u32,
    /// When it last looked at what [`ARMS_AGAIN`] and [`LAST_WENT`] look at, once a millisecond.
    looked_ms: u32,
    rests: Rests,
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
            behaviour: 0,
            later: Later::default(),
            waited: 0,
            beside: 0,
            looked_ms: 0,
            rests: Rests::default(),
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
        self.wait_to_tell(usb);
        usb.tell(if event == Event::REPLY { 0x4B } else { 0x49 });
    }

    /// The chip does it at every "ready"; the stream's are far enough from each other.
    fn wait_to_tell(&self, usb: &mut Usb) {
        if let Some(told) = usb.told.filter(|_| self.behaviour & SPACED_READY != 0) {
            usb.ticks((told + READY_GAP_US * TICKS_PER_US).saturating_sub(usb.time));
        }
    }

    fn serve_later(&mut self, usb: &mut Usb) {
        let burst_out = self.burst.waiting != 0;
        if self.later.is_due(usb, burst_out) {
            for event in self.later.take() {
                self.bulk_event(usb, event, false);
            }
            if !burst_out {
                self.burst.start(usb, self.base(), PACKETS);
            }
        }
    }

    /// What the chip does once a millisecond (`watch`).
    fn watch(&mut self, usb: &mut Usb) {
        if usb.time - self.looked_ms < 1000 * TICKS_PER_US {
            return;
        }
        self.looked_ms = usb.time;
        if self.behaviour & ARMS_AGAIN != 0
            && self.rests.is_due(1, self.command.stands().0)
            && self.command.again(usb, Event::COMMAND)
        {
            self.arm_aside(usb, Event::COMMAND);
        }
        if self.behaviour & LAST_WENT != 0
            && self.burst.waiting < PACKETS
            && usb.since(self.burst.armed) >= 1000 * TICKS_PER_US
            && self.burst.last_went(usb)
        {
            self.number += 1;
            self.burst.start(usb, self.base(), PACKETS);
        }
    }

    fn turn(&mut self, usb: &mut Usb, streams: bool) {
        self.watch(usb);
        let search = self.behaviour & NO_SEARCH == 0;
        for look in 0..64 {
            if !streams || (self.later.any() && self.burst.waiting == 0) {
                break;
            }
            let status = usb.status();
            if Event::STREAM.is_named_by(status) {
                self.stream_event(usb, false);
            } else if status & TRANSACTION != 0 {
                break;
            } else if (look % 8 == 0 || self.burst.is_unsure()) && self.burst.finds(usb, search) {
                self.stream_event(usb, true);
            }
            // the HSPI block's registers
            usb.ticks(6);
        }
        if self.later.any() {
            self.serve_later(usb);
        }
        match Event::of(usb.status()) {
            Some(Event::STREAM) => self.stream_event(usb, false),
            Some(event) if self.behaviour & BETWEEN_BURSTS != 0 && streams && self.burst.waiting != 0 => {
                let side = if event == Event::REPLY { &mut self.reply } else { &mut self.command };
                side.put_off(usb, event);
                self.later.put(event, usb.now());
                self.waited += 1;
            }
            Some(event) => self.bulk_event(usb, event, false),
            None if usb.since(self.looked) >= LOOK_US * TICKS_PER_US => {
                self.looked = usb.now();
                for (event, side) in [(Event::REPLY, &mut self.reply), (Event::COMMAND, &mut self.command)]
                    .map(|(event, side)| (event, !self.later.has(event) && side.finds(usb, event, search)))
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
            if !self.later.any()
                && usb.below(8) != 0
                && let Some(control) = self.burst.steady(usb, control, noticed, 5)
            {
                self.burst.follow(usb, control, self.base(), PACKETS);
                return;
            }
            self.burst.take(usb, control);
            assert_eq!(self.burst.waiting, 0);
            if !self.later.any() {
                self.burst.start(usb, self.base(), PACKETS);
            }
        } else {
            self.burst.take(usb, control);
            self.burst.rest(usb, PACKETS);
        }
    }

    fn bulk_event(&mut self, usb: &mut Usb, event: Event, late: bool) {
        let side = if event == Event::REPLY { &mut self.reply } else { &mut self.command };
        let Some(control) = side.ended(usb, event, late) else {
            if self.behaviour & HELD_LOOKS_AGAIN != 0 {
                match side.look_again(usb, event) {
                    Again::Nothing => {}
                    Again::Tell => {
                        self.wait_to_tell(usb);
                        usb.tell(if event == Event::REPLY { 0x4B } else { 0x49 });
                    }
                    Again::Real(_) => panic!("these blocks count every packet"),
                }
            }
            return;
        };
        side.take(usb, event, control);
        if event == Event::COMMAND {
            self.beside += u32::from(self.burst.waiting != 0);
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

/// The behaviours of [`crate::failure`], each alone and all but the first together: none loses or
/// repeats a packet or a command.
#[test]
fn every_behaviour_keeps_the_stream_whole() {
    // ARMS_AGAIN writes to a command's endpoint that the host may use; it has a test of its own
    let together = BEHAVIOURS & !(NO_SEARCH | ARMS_AGAIN);
    for behaviour in [0, BETWEEN_BURSTS, SPACED_READY, HELD_LOOKS_AGAIN, LAST_WENT, together] {
        let (mut sent, mut commands) = (0, 0);
        for keeps in ALL {
            for seed in 1..=8u32 {
                let mut usb = Usb::new(keeps, 0x9E37_79B9u32.wrapping_mul(seed));
                usb.tells_again = behaviour & HELD_LOOKS_AGAIN != 0;
                let mut firmware = Firmware::new(&mut usb);
                firmware.behaviour = behaviour;
                firmware.stream(&mut usb);
                while usb.time < 5_000_000 {
                    firmware.turn(&mut usb, true);
                }
                (sent, commands) = (sent + usb.packets, commands + usb.commands);
                let which = format!("{behaviour:#x}, {keeps:?}, {seed}");
                assert!(usb.packets > 60_000, "{which}: {} packets", usb.packets);
                assert!(usb.commands > 1_500, "{which}: {} commands", usb.commands);
                assert!(usb.commands - firmware.handled <= 1, "{which}");
                if behaviour & BETWEEN_BURSTS != 0 {
                    assert!(firmware.waited > 1_000, "{which}: {} waited", firmware.waited);
                    // only one whose event was lost is handled when it is found
                    assert!(firmware.beside * 10 < firmware.handled, "{which}: {}", firmware.beside);
                }
            }
        }
        // what the README says a behaviour costs beside commands that come all the time
        println!("{behaviour:#x}: {sent} packets, {commands} commands");
    }
}

/// The two faults the bench's records show, each with the behaviour made for it and without: with it
/// the stream and the commands go on, and nothing stands as long as the host tries (some 25 ms).
#[test]
fn what_a_command_breaks_goes_on_with_the_behaviour_made_for_it() {
    for (breaks, behaviour) in [(Breaks::TheCommand, ARMS_AGAIN), (Breaks::TheLastWord, LAST_WENT)] {
        for on in [0, behaviour, ARMS_AGAIN | LAST_WENT] {
            for seed in 1..=8u32 {
                let mut usb = Usb::new(Keeps::OldestFirst, 0x9E37_79B9u32.wrapping_mul(seed));
                usb.breaks = Some(breaks);
                usb.tells_again = true;
                let mut firmware = Firmware::new(&mut usb);
                firmware.behaviour = on;
                firmware.stream(&mut usb);
                while usb.time < 5_000_000 {
                    firmware.turn(&mut usb, true);
                }
                let which = format!("{breaks:?}, {on:#x}, {seed}: {} broke", usb.broke);
                if on == 0 {
                    assert_eq!(usb.broke, 1, "{which}: nothing comes after it");
                    continue;
                }
                assert!(usb.broke > 20, "{which}");
                assert!(usb.packets > 10_000, "{which}: {} packets", usb.packets);
                assert!(usb.stands < 8_000 * TICKS_PER_US, "{which}: {}", usb.stands / TICKS_PER_US);
                assert!(usb.commands - firmware.handled <= 1, "{which}");
            }
        }
    }
}

/// Neither touches what the host is served with: a packet that has gone, or a burst that has more
/// than its last one left.
#[test]
fn nothing_is_armed_again_whose_packet_has_gone() {
    let mut usb = Usb::new(Keeps::OldestFirst, 3);
    usb.busy = false;
    let now = usb.now();
    let mut burst = Burst::new(now);
    assert!(!burst.again(&mut usb, PACKETS) && !burst.last_went(&mut usb), "none is armed");
    burst.start(&mut usb, 0, PACKETS);
    assert!(!burst.last_went(&mut usb), "all four are left");
    usb.endpoints[at(Event::STREAM)].deaf = Some(0);
    assert!(burst.again(&mut usb, PACKETS));
    assert_eq!(burst.waiting, PACKETS);
    while usb.packets == 0 {
        usb.ticks(1);
    }
    assert!(!burst.again(&mut usb, PACKETS), "one has gone since");
    let mut aside = Aside::default();
    assert!(!aside.again(&mut usb, Event::COMMAND), "it is not armed");
    aside.arm(30);
    assert!(!aside.again(&mut usb, Event::COMMAND), "its packet has gone: the number is 31");
}

/// Without the search a lost event ends the stream, which is what the behaviour is for. Three of the
/// blocks can lose one: when it comes between the look at the register and the write that clears it,
/// the write is for it. The one that shows the oldest first loses none and goes on, also where an
/// event was held.
#[test]
fn without_the_search_a_block_that_loses_an_event_stops() {
    for keeps in ALL {
        let mut stopped = 0;
        for seed in 1..=8u32 {
            let mut usb = Usb::new(keeps, 0x9E37_79B9u32.wrapping_mul(seed));
            let mut firmware = Firmware::new(&mut usb);
            firmware.behaviour = NO_SEARCH;
            firmware.stream(&mut usb);
            while usb.time < 5_000_000 {
                firmware.turn(&mut usb, true);
            }
            stopped += u32::from(usb.packets < 60_000 || usb.commands < 1_500);
        }
        assert_eq!(stopped == 0, keeps == Keeps::OldestFirst, "{keeps:?}: {stopped} stopped");
    }
}

/// What [`HELD_LOOKS_AGAIN`] makes of a held event, by what the block says of the endpoint.
#[test]
fn a_held_event_is_looked_at_again() {
    let mut usb = Usb::new(Keeps::TheNewest, 1);
    usb.busy = false;
    let mut aside = Aside::default();
    let look = |aside: &Aside, usb: &mut Usb| aside.look_again(usb, Event::COMMAND);
    assert_eq!(look(&aside, &mut usb), Again::Nothing, "nothing is armed");
    aside.arm(31);
    usb.endpoints[at(Event::COMMAND)].armed = 1;
    assert_eq!(look(&aside, &mut usb), Again::Tell, "its buffer is still there");
    usb.endpoints[at(Event::COMMAND)].armed = 0;
    assert_eq!(look(&aside, &mut usb), Again::Real(31 << 21), "it is not, and its number stands");
    // the number follows within the time a block is given to count
    usb.endpoints[at(Event::COMMAND)].uncounted = Some(usb.time + SETTLE_TICKS / 2);
    assert_eq!(look(&aside, &mut usb), Again::Nothing, "the search finds it");
}

/// A burst nobody takes does not keep a command out for longer than a millisecond: it may be the one
/// that ends the stream.
#[test]
fn what_waits_for_a_burst_nobody_takes_is_handled_after_a_millisecond() {
    let mut usb = Usb::new(Keeps::OneOfEach, 5);
    let mut later = Later::default();
    assert!(!later.is_due(&mut usb, false), "nothing waits");
    let since = usb.now();
    later.put(Event::COMMAND, since);
    assert!(!later.is_due(&mut usb, true));
    assert!(later.is_due(&mut usb, false), "no burst is out");
    usb.time += LATER_US * TICKS_PER_US;
    // the time is the first one's
    let now = usb.now();
    later.put(Event::REPLY, now);
    assert!(later.is_due(&mut usb, true));
    assert!(later.has(Event::REPLY) && later.has(Event::COMMAND));
    // the taken reply comes first: the command's answer needs its endpoint
    assert!(later.take().eq([Event::REPLY, Event::COMMAND]));
    assert!(!later.any());
    later.put(Event::COMMAND, now);
    later.clear();
    assert!(!later.any());
}

/// A command that ends a relay is put back while it is handled. It is not taken again before the
/// next turn, whether a taken reply waited with it or not: until then the design runs.
#[test]
fn a_command_that_is_put_back_waits_for_the_next_turn() {
    for with_a_reply in [false, true] {
        let mut later = Later::default();
        if with_a_reply {
            later.put(Event::REPLY, 0);
        }
        later.put(Event::COMMAND, 0);
        let mut handled = 0;
        for event in later.take() {
            if event == Event::COMMAND {
                handled += 1;
                later.put(event, 0);
            }
        }
        assert_eq!(handled, 1, "{with_a_reply}");
        assert!(later.has(Event::COMMAND) && !later.has(Event::REPLY));
        assert!(later.take().eq([Event::COMMAND]));
    }
}

/// Endpoint 0 alone, for what is kept of its events: the register names one, and counts the writes
/// that clear it.
struct Control {
    said: u32,
    event: bool,
    clears: u32,
}

impl Block for Control {
    fn status(&mut self) -> u32 {
        u32::from(self.event)
    }
    fn clear(&mut self) {
        self.event = false;
        self.clears += 1;
    }
    fn control(&mut self, event: Event) -> u32 {
        assert_eq!(event, Event::CONTROL_OUT);
        self.said
    }
    fn set_control(&mut self, _: Event, _: u32) {
        panic!("it is made quiet when it is handled");
    }
    fn point(&mut self, _: Event, _: u32) {}
    fn tell(&mut self, _: u32) {
        panic!("the host is told between two bursts");
    }
    fn now(&mut self) -> u32 {
        0
    }
    fn since(&mut self, _: u32) -> u32 {
        0
    }
}

/// A request on endpoint 0 waits as a command does. What its register said is kept with it, and it is
/// acknowledged once, so that handling it cannot clear an event that has come since.
#[test]
fn a_request_on_endpoint_0_waits_with_what_its_register_said() {
    let mut block = Control { said: 1 << 30, event: true, clears: 0 };
    let mut later = Later::default();
    later.put_control(&mut block, Event::CONTROL_OUT);
    assert_eq!((block.event, block.clears), (false, 1));
    assert!(later.any() && !later.has(Event::COMMAND) && !later.has(Event::REPLY));
    assert!(!later.is_due(&mut block, true));
    later.put(Event::COMMAND, 0);
    assert!(later.take().eq([Event::COMMAND]));
    assert!(later.is_due(&mut block, false), "it is there still");
    // a new request takes the place of one the computer gave up
    (block.said, block.event) = (1 << 30 | 8, true);
    later.put_control(&mut block, Event::CONTROL_OUT);
    assert_eq!(later.take_control(), Some((Event::CONTROL_OUT, 1 << 30 | 8)));
    assert_eq!((later.take_control(), later.any(), block.clears), (None, false, 2));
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
