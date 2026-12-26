//! Which protocol wins when several could explain the same lines (#349): SPI with short or evenly
//! spaced pauses between its frames against JTAG, and JTAG against SPI.

#![allow(clippy::cast_possible_truncation)]

mod common;

use common::*;
use logica_core::Level;
use logica_protocols::analyse::{CaptureAnalysis, analyse_window};
use logica_protocols::synth::*;
use logica_protocols::types::*;
use logica_protocols::window::Window;

const RATE: f64 = 100e6;
const HZ: f64 = 1e6;
/// How long the generator's frame of 4 bytes lasts, with the half clock it adds after it.
const FRAME: f64 = 33.5e-6;
const START: f64 = 50e-6;

struct Bus {
    lanes: Vec<(u32, &'static str, Lane)>,
    end: f64,
}

/// Frames on CLK 0, CS 1, MOSI 2, MISO 3 with `pause(k)` seconds after frame `k`. Frame `k` sends
/// `9F k A5 !k` and receives `00 EF 40 37*k`, cut to `len` bytes.
fn spi_at(rate: f64, mode: u8, frames: u8, len: usize, pause: impl Fn(u8) -> f64) -> Bus {
    let mut clk = if mode >= 2 { Lane::high(rate) } else { Lane::low(rate) };
    let (mut cs, mut mosi, mut miso) = (Lane::high(rate), Lane::low(rate), Lane::low(rate));
    let mut t = START;
    for k in 0..frames {
        let out = &[0x9f, k, 0xa5, !k][..len];
        let inp = &[0x00, 0xef, 0x40, k.wrapping_mul(37)][..len];
        t = spi_frame(&mut clk, Some(&mut cs), Some(&mut mosi), Some(&mut miso), t, HZ, mode, out, inp, true)
            + pause(k);
    }
    Bus { lanes: vec![(0, "CLK", clk), (1, "CS", cs), (2, "MOSI", mosi), (3, "MISO", miso)], end: t }
}

fn load(bus: Bus, rate: f64) -> Loaded {
    generated(&make_capture("detection", rate, bus.end, bus.lanes))
}

fn spi(mode: u8, frames: u8, len: usize, pause: impl Fn(u8) -> f64) -> Loaded {
    load(spi_at(RATE, mode, frames, len, pause), RATE)
}

fn summary(a: &CaptureAnalysis) -> String {
    let one = |d: &Detection| format!("{} on {:?} ({:.2})", d.protocol_id, d.channels, d.confidence);
    a.chosen().map(one).collect::<Vec<_>>().join(", ")
}

/// Asserts that SPI on all four lines is the one explanation, with the right roles and mode.
fn is_spi(a: &CaptureAnalysis, mode: u8, polarity: &str, what: &str) {
    let chosen: Vec<&Detection> = a.chosen().collect();
    assert!(chosen.len() == 1 && chosen[0].channels == [0, 1, 2, 3], "{what}: {}", summary(a));
    let d = chosen[0];
    assert_eq!(d.protocol_id, "spi", "{what}");
    for (r, c) in [("clk", 0), ("cs", 1), ("mosi", 2), ("miso", 3)] {
        assert_eq!(role(d, r), Some(c), "{r}, {what}");
    }
    assert_eq!(
        (t(d, "mode"), t(d, "csPolarity"), n(d, "wordSize")),
        (mode.to_string().as_str(), polarity, 8.0),
        "{what}"
    );
}

/// The table of #349, in all four modes: the clock's rest level and the edge the data changes on
/// are both in the signal, so the modes can be told apart.
#[test]
fn spi_wins_with_short_and_even_pauses() {
    for len in [2, 4] {
        for frames in [8, 20] {
            for us in [20.0, 60.0, 200.0, 500.0, 950.0, 1000.0, 2000.0] {
                for mode in 0..4 {
                    let l = spi(mode, frames, len, |_| us * 1e-6);
                    is_spi(&l.analysis, mode, "low", &format!("{frames} of {len}, {us} us, mode {mode}"));
                }
            }
        }
    }
}

#[test]
fn spi_wins_with_uneven_pauses_few_samples_or_an_active_high_select() {
    let l = spi(0, 20, 4, |k| f64::from(20 + u32::from(k) * 53 % 400) * 1e-6);
    is_spi(&l.analysis, 0, "low", "uneven pauses");
    // 8 samples per clock period
    is_spi(&load(spi_at(8e6, 0, 20, 4, |_| 60e-6), 8e6).analysis, 0, "low", "8 MS/s");

    let mut bus = spi_at(RATE, 0, 20, 4, |_| 60e-6);
    bus.lanes[1].2.initial = Level::Low;
    is_spi(&load(bus, RATE).analysis, 0, "high", "active high");
}

/// The same frames with a chip select that falls `us` earlier and rises as much later, as software
/// that drives it by hand does.
fn loose_spi(frames: u8, len: usize, pause: f64, us: f64) -> Loaded {
    let mut bus = spi_at(RATE, 0, frames, len, |_| pause + 2.0 * us * 1e-6);
    let early = (us * 1e-6 * RATE) as u64;
    for (i, e) in bus.lanes[1].2.edges.iter_mut().enumerate() {
        *e = if i % 2 == 0 { *e - early } else { *e + early };
    }
    load(bus, RATE)
}

/// An evenly repeated loose frame looks much like a PWM from the same timer, so grouping leaves it
/// apart; it is found when the clock has no better explanation.
#[test]
fn spi_wins_with_a_loose_chip_select() {
    for (frames, len) in [(8, 2), (8, 4), (20, 2), (20, 4)] {
        for pause in [20.0, 60.0, 200.0, 1000.0] {
            for us in [1.0, 3.0] {
                let l = loose_spi(frames, len, pause * 1e-6, us);
                is_spi(&l.analysis, 0, "low", &format!("{frames} of {len}, {pause} us, {us} us loose"));
            }
        }
    }
}

/// Ranges and live captures begin and end anywhere. The level before the first and after the last
/// edge of the chip select is then not its rest level.
#[test]
fn spi_wins_when_the_window_cuts_a_frame() {
    for us in [20.0, 60.0, 1000.0] {
        let l = spi(0, 20, 4, |_| us * 1e-6);
        let period = FRAME + us * 1e-6;
        // 10 us into a frame, or 5 us before one
        let at = |frame: f64, cut: bool| START + frame * period + if cut { 10e-6 } else { -5e-6 };
        for (from, to) in [(false, false), (true, false), (false, true), (true, true)] {
            let range = (at(1.0, from) * RATE, at(15.0, to) * RATE);
            let w = Window::from_store_range(&l.store, &l.meta, range.0 as u64, range.1 as u64).unwrap();
            let a = analyse_window(&w, RATE, registry());
            is_spi(&a, 0, "low", &format!("{us} us, cut at the start {from}, at the end {to}"));
        }
    }
}

/// Without the chip select in the capture the lines do not decide: SPI's bytes read as TMS also
/// walk the TAP controller into shift states, and `FF` reads as its reset. Both stay on offer.
#[test]
fn without_a_chip_select_spi_and_jtag_are_both_offered() {
    let mut bus = spi_at(RATE, 0, 20, 4, |_| 60e-6);
    bus.lanes.remove(1);
    let l = load(bus, RATE);
    assert_eq!(l.analysis.buses.len(), 1);
    let b = &l.analysis.buses[0];
    let offered: Vec<&str> = b.chosen.iter().chain(&b.alternatives).map(|d| d.protocol_id.as_str()).collect();
    assert!(offered.contains(&"spi") && offered.contains(&"jtag"), "{offered:?}");
    assert!(b.chosen.iter().all(|d| d.confidence < 0.8), "{}", summary(&l.analysis));
}

/// Three frames, loosely framed: a slow line sits like that by chance too often, so the chip select
/// is not claimed. What the other lines are taken for is wrong then, JTAG included.
#[test]
fn a_few_loose_frames_are_not_enough_evidence() {
    let l = loose_spi(3, 4, 20e-6, 3.0);
    assert!(l.analysis.chosen().all(|d| role(d, "cs").is_none()), "{}", summary(&l.analysis));
}

#[test]
fn unrelated_lines_stay_apart() {
    let slow = |hz: f64, duty: f64| {
        let mut l = Lane::low(RATE);
        pwm_signal(&mut l, 10e-6, 18e-3, hz, duty);
        l
    };
    // a button that bounces a few times, short against the pauses
    let mut button = Lane::high(RATE);
    for k in 0..4 {
        button.set(1.3e-3 + f64::from(k) * 4e-3, 0u8);
        button.set(1.4e-3 + f64::from(k) * 4e-3, 1u8);
    }
    for (what, lane) in
        [("slow PWM", slow(730.0, 0.5)), ("narrow PWM", slow(1870.0, 0.9)), ("button", button)]
    {
        let mut bus = spi_at(RATE, 0, 20, 4, |_| 950e-6);
        bus.lanes.push((4, "OTHER", lane));
        let a = load(bus, RATE).analysis;
        assert_eq!(a.buses[0].bus.channels, [0, 1, 2, 3], "{what}: {:?}", a.buses[0].bus);
        assert!(a.chosen().any(|d| d.protocol_id == "spi" && d.channels == [0, 1, 2, 3]), "{what}");
    }
}

/// Scans on TCK 0, TMS 1, TDI 2, TDO 3 with `pause` seconds between them; a reset first if asked.
fn jtag(scans: u32, reset: bool, bits: usize, pause: f64) -> Loaded {
    let (mut tck, mut tms, mut tdi, mut tdo) =
        (Lane::low(RATE), Lane::high(RATE), Lane::low(RATE), Lane::high(RATE));
    let tail = |n| std::iter::repeat_n(JtagStep { tms: 0, tdi: None, tdo: None }, n);
    let mut t = START;
    if reset {
        let mut steps = vec![JtagStep { tms: 1, tdi: None, tdo: None }; 5];
        steps.extend(tail(3));
        t = jtag_clock(&mut tck, &mut tms, &mut tdi, None, t, HZ, &steps) + pause;
    }
    for k in 0..scans {
        let word = |seed: u32| (0..bits).map(move |i| ((k * 37 + seed) >> (i % 8) & 1) as u8);
        let (inp, out): (Vec<u8>, Vec<u8>) = (word(0x9f).collect(), word(0x41).collect());
        let ir = k % 2 == 0;
        let out = if ir { [&[1, 0], &out[2..]].concat() } else { out };
        t = jtag_clock(&mut tck, &mut tms, &mut tdi, Some(&mut tdo), t, HZ, &jtag_shift(ir, &inp, &out));
        tdo.set(t, 1u8);
        t += pause;
    }
    let lanes = vec![(0, "TCK", tck), (1, "TMS", tms), (2, "TDI", tdi), (3, "TDO", tdo)];
    generated(&make_capture(&format!("JTAG, {scans} scans"), RATE, t, lanes))
}

/// Real JTAG scans at the pauses that used to turn SPI into JTAG: TMS moves inside the clock's
/// bursts, so no line is a chip select. (Which line is TMS is a question of its own, not asked here.)
#[test]
fn repeated_jtag_scans_stay_jtag() {
    for reset in [true, false] {
        for scans in [2, 8, 20] {
            for us in [60.0, 200.0, 1000.0] {
                let l = jtag(scans, reset, 32, us * 1e-6);
                let what = format!("{scans} scans, {us} us, reset {reset}: {}", summary(&l.analysis));
                let d = only(&l, "jtag", None);
                assert_eq!(d.channels, [0, 1, 2, 3], "{what}");
                assert_eq!(chosen(&l).len(), 1, "{what}");
            }
        }
    }
}
