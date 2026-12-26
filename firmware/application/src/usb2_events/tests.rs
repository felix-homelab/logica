//! The firmware's order of steps ([`Device::service`]: the code the chip runs) against a stand-in
//! for the block with a computer behind it. The computer goes on at once where the block lets it,
//! while the firmware's loop is held up at any moment for any time.

use logica_dla_bootloader::usb::{COMMAND_ENDPOINT, REPLY_ENDPOINT, control};

use super::*;

static SERIAL: Serial =
    Serial::new(Some([0x01, 0x23, 0x45, 0x67, 0x89, 0xAB, 0xCD, 0xEF]), crate::identity::MODEL_DLA32);

const RESPONSE: u8 = 0x03;
const ADDRESS: u8 = 7;
const DEVICE: [u8; 8] = [0x80, 6, 0, 1, 0, 0, 18, 0];
const SERIAL_STRING: [u8; 8] = [0x80, 6, 1, 3, 9, 4, 255, 0];
const NO_SUCH_STRING: [u8; 8] = [0x80, 6, 9, 3, 9, 4, 255, 0];
const SET_ADDRESS: [u8; 8] = [0, 5, ADDRESS, 0, 0, 0, 0, 0];
const CONFIGURATION: [u8; 8] = [0x80, 6, 0, 2, 0, 0, 255, 0];
const SET_CONFIGURATION: [u8; 8] = [0, 9, 1, 0, 0, 0, 0, 0];
const GET_CONFIGURATION: [u8; 8] = [0x80, 8, 0, 0, 0, 0, 1, 0];

/// What the block says of the last transfer when a request comes on top of it. Which it does is
/// not known.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Names {
    TheTransfer,
    TheRequest,
}

/// The answer to a transaction.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Heard {
    Data(Vec<u8>),
    Busy,
    Stall,
}

struct Usb {
    names: Names,
    flags: u8,
    status: u8,
    address: u8,
    buffer: [u8; 64],
    length: u16,
    to_host: u8,
    from_host: u8,
    /// What was done to the bulk endpoints and with the bus reset, in order.
    steps: Vec<&'static str>,
}

impl Usb {
    fn new(names: Names) -> Self {
        let mut usb = Self {
            names,
            flags: 0,
            status: 0,
            address: 0,
            buffer: [0; 64],
            length: 0,
            to_host: 0,
            from_host: 0,
            steps: Vec::new(),
        };
        usb.reset();
        usb.steps.clear();
        usb
    }

    /// A request is taken at any time, when it is for this device.
    fn setup(&mut self, address: u8, packet: [u8; 8]) -> bool {
        if address != self.address {
            return false;
        }
        self.buffer[..8].copy_from_slice(&packet);
        if self.flags & FLAG_TRANSFER == 0 || self.names == Names::TheRequest {
            self.status = 0x30;
        }
        self.flags |= FLAG_SETUP;
        true
    }

    fn transferred(&mut self, status: u8) {
        self.status = status;
        self.flags |= FLAG_TRANSFER;
    }

    /// The host asks the control endpoint for data, or sends it an empty packet.
    fn control(&mut self, token: u8) -> Heard {
        let answer = if token == TOKEN_IN { self.to_host } else { self.from_host };
        if self.flags & FLAG_TRANSFER != 0 {
            return Heard::Busy;
        }
        match answer & RESPONSE {
            ACK => {
                assert_eq!(answer & DATA1, DATA1, "data and status stages start with DATA1");
                self.transferred(token | STATUS_TOGGLE_OK);
                let sent = if token == TOKEN_IN { usize::from(self.length) } else { 0 };
                Heard::Data(self.buffer[..sent].to_vec())
            }
            STALL => Heard::Stall,
            _ => Heard::Busy,
        }
    }
}

impl Block for Usb {
    fn flags(&mut self) -> u8 {
        self.flags
    }
    fn clear(&mut self, flag: u8) {
        self.flags &= !flag;
    }
    fn status(&mut self) -> u8 {
        self.status
    }
    fn reset(&mut self) {
        (self.address, self.length, self.to_host, self.from_host) = (0, 0, NAK, ACK);
        self.steps.push("reset");
    }
    fn set_address(&mut self, address: u8) {
        self.address = address;
    }
    fn request(&mut self) -> [u8; 8] {
        *self.buffer.first_chunk().unwrap()
    }
    fn put(&mut self, answer: &[u8]) -> u16 {
        self.buffer[..answer.len()].copy_from_slice(answer);
        u16::try_from(answer.len()).unwrap()
    }
    fn set_control(&mut self, length: u16, to_host: u8, from_host: u8) {
        (self.length, self.to_host, self.from_host) = (length, to_host, from_host);
    }
    fn reply_taken(&mut self) {
        self.steps.push("reply taken");
    }
    fn clear_halt(&mut self, endpoint: u8) {
        self.steps.push(match endpoint {
            COMMAND_ENDPOINT => "commands restart",
            REPLY_ENDPOINT => "replies restart",
            _ => "other",
        });
    }
}

fn poll(device: &mut Device, usb: &mut Usb) {
    device.service(usb, &SERIAL, true, |usb| usb.steps.push("command"));
}

/// The bench: a turn of time is one transaction of the host, then one look of the firmware unless
/// the loop is held up.
struct Bench {
    usb: Usb,
    device: Device,
    turn: u32,
    held_up: std::ops::Range<u32>,
}

impl Bench {
    fn new(names: Names, held_up: std::ops::Range<u32>) -> Self {
        Self { usb: Usb::new(names), device: Device::default(), turn: 0, held_up }
    }

    /// Repeats a transaction until it is not answered "busy".
    fn transact(&mut self, mut transaction: impl FnMut(&mut Usb) -> Heard) -> Result<Heard, String> {
        // the host gives up a while after the loop is back
        for _ in 0..self.held_up.end + 20 {
            let heard = transaction(&mut self.usb);
            if !self.held_up.contains(&self.turn) {
                poll(&mut self.device, &mut self.usb);
            }
            self.turn += 1;
            if heard != Heard::Busy {
                return Ok(heard);
            }
        }
        Err("busy until the host gave up".into())
    }

    fn ask(&mut self, address: u8, packet: [u8; 8]) -> Result<Heard, String> {
        self.transact(|usb| if usb.setup(address, packet) { Heard::Data(vec![]) } else { Heard::Busy })?;
        let reads = packet[0] & 0x80 != 0;
        let answer = self.transact(|usb| usb.control(TOKEN_IN))?;
        if reads && answer != Heard::Stall {
            self.transact(|usb| usb.control(TOKEN_OUT))?;
        }
        Ok(answer)
    }
}

fn expected(packet: [u8; 8]) -> Heard {
    match SERIAL.usb2(&packet) {
        Answer::Data(data) => Heard::Data(data.to_vec()),
        Answer::Stall => Heard::Stall,
        Answer::Other => match control(&packet, 1) {
            Control::Data(data) => Heard::Data(data.to_vec()),
            Control::Stall => Heard::Stall,
            _ => Heard::Data(vec![]),
        },
    }
}

#[test]
fn every_request_is_answered_wherever_the_loop_is_held_up() {
    let requests = [
        (0, DEVICE),
        (0, SET_ADDRESS),
        (ADDRESS, DEVICE),
        (ADDRESS, CONFIGURATION),
        (ADDRESS, SET_CONFIGURATION),
        (ADDRESS, SERIAL_STRING),
        (ADDRESS, SET_CONFIGURATION),
        (ADDRESS, GET_CONFIGURATION),
        (ADDRESS, DEVICE),
    ];
    for names in [Names::TheTransfer, Names::TheRequest] {
        for from in 0..40 {
            for turns in 0..12 {
                let mut bench = Bench::new(names, from..from + turns);
                for (address, packet) in requests {
                    let heard = bench.ask(address, packet);
                    let place = format!("{names:?}, held up from {from} for {turns}: {packet:02X?}");
                    assert_eq!(heard, Ok(expected(packet)), "{place}");
                }
                assert!(bench.device.host.enumerated());
            }
        }
    }
}

/// Only with the loop running: a refusal leaves no event, and whether the block takes it back by
/// itself when the next request comes is not known.
#[test]
fn the_request_after_a_refused_one_is_answered() {
    let mut bench = Bench::new(Names::TheTransfer, 0..0);
    for packet in [NO_SUCH_STRING, DEVICE, NO_SUCH_STRING, SET_CONFIGURATION] {
        assert_eq!(bench.ask(0, packet), Ok(expected(packet)), "{packet:02X?}");
    }
}

/// The start of 2026-12-24 as the review read it: the loop is away right after "set configuration",
/// and the computer asks for the next thing meanwhile.
#[test]
fn a_request_on_top_of_an_ended_transfer_keeps_its_answer() {
    for names in [Names::TheTransfer, Names::TheRequest] {
        let (mut usb, mut device) = (Usb::new(names), Device::default());
        assert!(usb.setup(0, SET_CONFIGURATION));
        poll(&mut device, &mut usb);
        assert_eq!(usb.control(TOKEN_IN), Heard::Data(vec![]));
        assert!(usb.setup(0, SERIAL_STRING));
        assert_eq!(usb.flags, FLAG_TRANSFER | FLAG_SETUP, "both wait");
        poll(&mut device, &mut usb);
        assert_eq!(usb.flags, 0);
        assert_eq!(usb.control(TOKEN_IN), expected(SERIAL_STRING), "{names:?}");
    }
}

#[test]
fn an_address_is_not_taken_over_by_the_end_of_an_older_transfer() {
    let (mut usb, mut device) = (Usb::new(Names::TheTransfer), Device::default());
    assert!(usb.setup(0, SET_CONFIGURATION));
    poll(&mut device, &mut usb);
    usb.control(TOKEN_IN);
    assert!(usb.setup(0, SET_ADDRESS));
    poll(&mut device, &mut usb);
    assert_eq!(usb.address, 0, "the status stage still goes to the old address");
    assert_eq!(usb.control(TOKEN_IN), Heard::Data(vec![]));
    poll(&mut device, &mut usb);
    assert_eq!(usb.address, ADDRESS);
}

#[test]
fn a_packet_that_has_to_wait_does_not_hold_up_a_request() {
    let (mut usb, mut device) = (Usb::new(Names::TheTransfer), Device::default());
    usb.transferred(2 | TOKEN_OUT | STATUS_TOGGLE_OK);
    assert!(usb.setup(0, DEVICE));
    device.service(&mut usb, &SERIAL, false, |_| panic!("not ready for it"));
    assert_eq!(usb.flags, FLAG_TRANSFER, "the packet waits in the chip");
    assert_eq!((usb.length, usb.to_host), (18, ACK | DATA1), "the answer is there");
    poll(&mut device, &mut usb);
    assert_eq!((usb.flags, usb.steps.as_slice()), (0, ["command"].as_slice()));
    assert_eq!(usb.control(TOKEN_IN), expected(DEVICE));
}

#[test]
fn what_ended_before_a_bus_reset_does_not_reach_past_it() {
    for (status, step) in [(TOKEN_IN, "reply taken"), (TOKEN_OUT | STATUS_TOGGLE_OK, "command")] {
        let (mut usb, mut device) = (Usb::new(Names::TheTransfer), Device::default());
        usb.transferred(2 | status);
        usb.flags |= FLAG_BUS_RESET;
        assert!(usb.setup(0, DEVICE));
        poll(&mut device, &mut usb);
        // the reset ends it: the next reply is the first data packet again, and none is left over
        assert_eq!(usb.steps, [step, "reset"]);
        assert_eq!(usb.control(TOKEN_IN), expected(DEVICE), "the request came after the reset");
    }
}

#[test]
fn a_cleared_halt_restarts_the_data_packets_after_the_older_one() {
    for (endpoint, status, steps) in [
        (REPLY_ENDPOINT, TOKEN_IN, ["reply taken", "replies restart"]),
        (COMMAND_ENDPOINT, TOKEN_OUT | STATUS_TOGGLE_OK, ["command", "commands restart"]),
    ] {
        let (mut usb, mut device) = (Usb::new(Names::TheTransfer), Device::default());
        usb.transferred(2 | status);
        assert!(usb.setup(0, [2, 1, 0, 0, endpoint, 0, 0, 0]));
        poll(&mut device, &mut usb);
        assert_eq!(usb.steps, steps);
    }
}

#[test]
fn a_repeated_command_packet_is_dropped_and_a_bare_reset_is_no_host() {
    let (mut usb, mut device) = (Usb::new(Names::TheTransfer), Device::default());
    usb.transferred(2 | TOKEN_OUT);
    poll(&mut device, &mut usb);
    assert_eq!((usb.flags, usb.steps.len()), (0, 0), "the wrong data packet: sent twice");
    usb.flags = FLAG_BUS_RESET;
    poll(&mut device, &mut usb);
    assert!(!device.heard);
    usb.setup(0, DEVICE);
    poll(&mut device, &mut usb);
    assert!(device.heard);
}
