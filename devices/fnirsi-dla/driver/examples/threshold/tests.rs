//! The search and the fit on **made-up** levels: none of these voltages was measured.

use super::fit::{Fitted, as_source, fit};
use super::record::Record;
use super::*;

/// A made-up analyser: the threshold is a line of the duty for each sign.
struct MadeUp {
    /// Each sign's voltage at duty 0 and per duty, in mV.
    lines: [(f64, f64); 2],
    /// The voltage on each input, in mV.
    levels: [f64; 32],
    /// An input that is high goes low this far below the threshold, and high this far above.
    hysteresis: f64,
    /// Within this of the threshold an input reads neither clearly, in mV.
    noise: f64,
    /// The threshold wanders by up to this from one reading to the next, in mV.
    wander: f64,
    high: [bool; 32],
    reads: u32,
    /// The time constant of the board's filter, in µs.
    slow_us: f64,
}

impl MadeUp {
    fn new(levels: &[(u8, i32)]) -> Self {
        let mut all = [1_234.5; 32];
        for &(input, millivolts) in levels {
            all[usize::from(input)] = f64::from(millivolts);
        }
        Self {
            // both fall, as the sweep of 2026-12-15 shows; the numbers are made up
            lines: [(4_000.0, -4.5), (5_500.0, -2.0)],
            levels: all,
            hysteresis: 0.0,
            noise: 0.0,
            wander: 0.0,
            high: [false; 32],
            reads: 0,
            slow_us: 1_000.0,
        }
    }

    fn threshold(&self, at: Setting) -> f64 {
        let (zero, step) = self.lines[usize::from(at.sign)];
        zero + step * f64::from(at.duty)
    }
}

impl Probe for MadeUp {
    fn read(&mut self, at: Setting) -> Result<[f64; 32], String> {
        assert!(at.duty <= LAST);
        self.reads += 1;
        // the same every time the test runs: -1, 0 or 1 times the wander
        let wander = f64::from(self.reads.wrapping_mul(2_654_435_761) >> 16 & 0xFF) / 127.5 - 1.0;
        let threshold = self.threshold(at) + self.wander * wander;
        let mut shares = [0.0; 32];
        for (input, share) in shares.iter_mut().enumerate() {
            let held = if self.high[input] { self.hysteresis } else { -self.hysteresis };
            let over = self.levels[input] + held - threshold;
            *share = if self.noise > 0.0 {
                (0.5 + over / (2.0 * self.noise)).clamp(0.0, 1.0)
            } else {
                f64::from(u8::from(over > 0.0))
            };
            self.high[input] = *share >= 0.5;
        }
        Ok(shares)
    }

    fn follow(&mut self, from: Setting, to: Setting, input: u8) -> Result<Followed, String> {
        let level = self.levels[usize::from(input)];
        let (from, to) = (self.threshold(from), self.threshold(to));
        let (was, high) = (level > from, level > to);
        // when an exponential from one to the other passes the level
        let time = if was == high { 0.0 } else { self.slow_us * ((from - to) / (level - to)).ln() };
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let within_us = time.ceil() as u64;
        Ok(Followed { within_us, high })
    }
}

fn flips(found: &[Found], input: u8, sign: bool) -> (bool, Vec<Ramp>) {
    match &found.iter().find(|one| one.input == input && one.sign == sign).unwrap().what {
        What::Flips { high_above, ramps } => (*high_above, ramps.clone()),
        other => panic!("IN{input} sign {sign}: {other:?}"),
    }
}

fn what(found: &[Found], input: u8, sign: bool) -> &What {
    &found.iter().find(|one| one.input == input && one.sign == sign).unwrap().what
}

#[test]
fn a_clean_level_flips_at_its_duty_from_both_sides() {
    let mut probe = MadeUp::new(&[(16, 1_650)]);
    let found = search(&mut probe, &[(16, 1_650)], 3).unwrap();
    assert_eq!(found.len(), 2);
    // sign 0: 4 V - 4.5 mV * 522.2 = 1.65 V, so 522 reads low and 523 high
    let (high_above, ramps) = flips(&found, 16, false);
    assert!(high_above, "a falling threshold: high at the larger duties");
    assert_eq!(ramps.len(), 6);
    for ramp in &ramps {
        assert_eq!((ramp.duty, ramp.noise), (if ramp.up { 523 } else { 522 }, 0));
    }
    // sign 1: 5.5 V - 2 mV * 1925 = 1.65 V exactly, which is not above it
    let (_, ramps) = flips(&found, 16, true);
    assert!(ramps.iter().all(|ramp| ramp.duty == if ramp.up { 1_926 } else { 1_925 }), "{ramps:?}");
    // two coarse looks of 33, two bisections, two windows of 17 taken 6 times
    assert!(probe.reads < 300, "{}", probe.reads);
}

#[test]
fn hysteresis_shows_as_two_duties_and_noise_as_its_width() {
    let mut probe = MadeUp::new(&[(16, 1_000)]);
    probe.hysteresis = 45.0;
    let found = search(&mut probe, &[(16, 1_000)], 2).unwrap();
    let (_, ramps) = flips(&found, 16, false);
    // the input is taken over the threshold 10 duties late in each direction
    let (up, down) = (ramps[0].duty, ramps[1].duty);
    assert!((19..=21).contains(&(up - down)), "{up} {down}");

    let mut probe = MadeUp::new(&[(16, 1_000)]);
    probe.noise = 45.0;
    probe.wander = 4.5;
    let found = search(&mut probe, &[(16, 1_000)], 3).unwrap();
    let (_, ramps) = flips(&found, 16, false);
    for ramp in &ramps {
        assert!((17..=23).contains(&ramp.noise), "{ramp:?}");
        assert!((665..=669).contains(&ramp.duty), "4 V - 3 V / 4.5 mV is 666.7: {ramp:?}");
    }
}

#[test]
fn an_input_that_never_flips_is_said_to_and_the_others_are_still_found() {
    // sign 1 ends at 1.4 V, so 0 V reads low there; 6 V is above both lines
    let levels = [(17, 0), (18, 6_000), (16, 1_650)];
    let found = search(&mut MadeUp::new(&levels), &levels, 1).unwrap();
    assert_eq!(*what(&found, 17, true), What::Never { high: false });
    assert_eq!(*what(&found, 18, false), What::Never { high: true });
    assert_eq!(*what(&found, 18, true), What::Never { high: true });
    flips(&found, 17, false);
    flips(&found, 16, true);
}

#[test]
fn an_input_that_flips_the_other_way_round_is_found_and_said() {
    let mut probe = MadeUp::new(&[(16, 1_650)]);
    probe.lines = [(-5_000.0, 4.9), (-1_000.0, 2.0)];
    let found = search(&mut probe, &[(16, 1_650)], 2).unwrap();
    let (high_above, ramps) = flips(&found, 16, false);
    assert!(!high_above, "a rising threshold: high at the smaller duties");
    // -5 V + 4.9 mV * 1357.1 = 1.65 V
    assert!(ramps.iter().all(|ramp| ramp.duty == if ramp.up { 1_358 } else { 1_357 }), "{ramps:?}");
}

#[test]
fn too_much_noise_or_a_level_that_moves_is_unclear_and_not_a_number() {
    let mut probe = MadeUp::new(&[(16, 1_650)]);
    probe.noise = 1_000.0;
    let found = search(&mut probe, &[(16, 1_650)], 1).unwrap();
    assert!(matches!(what(&found, 16, false), What::Unclear(why) if why.contains("noise")), "{found:?}");

    /// Its level is another one at every reading.
    struct Restless(u32);
    impl Probe for Restless {
        fn read(&mut self, _: Setting) -> Result<[f64; 32], String> {
            self.0 += 1;
            Ok([f64::from(self.0 / 5 % 2); 32])
        }
        fn follow(&mut self, _: Setting, _: Setting, _: u8) -> Result<Followed, String> {
            unreachable!("nothing flipped")
        }
    }
    let found = search(&mut Restless(0), &[(16, 1_650)], 1).unwrap();
    assert!(
        matches!(what(&found, 16, false), What::Unclear(why) if why.contains("changed 6 times")),
        "{found:?}"
    );
    assert_eq!(settling(&mut Restless(0), &found).unwrap(), []);
}

#[test]
fn flips_at_both_ends_of_the_duties_are_found() {
    // sign 0 at duty 0.5 and at 2046.5
    let levels = [(1, 3_998), (2, -5_209)];
    let mut probe = MadeUp::new(&levels);
    probe.levels[1] = 4_000.0 - 0.5 * 4.5;
    probe.levels[2] = 4_000.0 - 2_046.5 * 4.5;
    let found = search(&mut probe, &levels, 1).unwrap();
    let ends = |input| flips(&found, input, false).1.iter().map(|ramp| ramp.duty).collect::<Vec<_>>();
    assert_eq!(ends(1), [1, 0]);
    assert_eq!(ends(2), [2_047, 2_046]);
}

#[test]
fn inputs_close_together_share_their_ramps() {
    let alone = [(16, 1_650)];
    let both = [(16, 1_650), (24, 1_650)];
    let (mut one, mut two) = (MadeUp::new(&alone), MadeUp::new(&both));
    search(&mut one, &alone, 3).unwrap();
    search(&mut two, &both, 3).unwrap();
    // only the bisection is done for each
    assert!(two.reads - one.reads <= 12, "{} {}", one.reads, two.reads);
}

#[test]
fn an_error_of_the_analyser_ends_the_search() {
    struct Gone;
    impl Probe for Gone {
        fn read(&mut self, _: Setting) -> Result<[f64; 32], String> {
            Err("made up: unplugged".into())
        }
        fn follow(&mut self, _: Setting, _: Setting, _: u8) -> Result<Followed, String> {
            Err("made up: unplugged".into())
        }
    }
    assert_eq!(search(&mut Gone, &[(0, 0)], 1).unwrap_err(), "made up: unplugged");
}

#[test]
fn settling_jumps_from_every_end_and_takes_the_time_to_just_past_the_flip() {
    let levels = [(16, 1_650)];
    let mut probe = MadeUp::new(&levels);
    let found = search(&mut probe, &levels, 1).unwrap();
    let settled = settling(&mut probe, &found).unwrap();
    assert_eq!(settled.len(), 12, "two sides of a flip at each sign, from three ends each");
    // from 4 V to 20 mV past 1.65 V: ln(2.37 V / 20 mV) time constants
    let slowest = settled.iter().map(|one| one.within_us).max().unwrap();
    assert!((4_000..8_000).contains(&slowest), "{slowest}");

    // an input that does not follow is an error, not a time
    probe.levels[16] = 9_000.0;
    assert!(settling(&mut probe, &found).unwrap_err().contains("did not follow"));
}

#[test]
fn a_file_reads_back_as_it_was_written_and_a_wrong_line_is_named() {
    let levels = [(16, 1_650), (17, 0), (18, 6_000)];
    let mut probe = MadeUp::new(&levels);
    let mut found = search(&mut probe, &levels, 2).unwrap();
    let settled = settling(&mut probe, &found).unwrap();
    found.push(Found {
        input: 3,
        millivolts: -1_500,
        sign: true,
        what: What::Unclear("made up, why not".into()),
    });
    found.push(Found { input: 4, millivolts: 5_490, sign: true, what: What::AtEnd });
    let record = Record { design: "fast release 0.9.0".into(), found, settled };
    let file = record.to_file();
    assert_eq!(Record::from_file(&file).unwrap(), record);
    let table = record.table();
    for words in
        ["IN16", "1.650", "never: reads high", "unclear: made up", "above the flip", "follows from sign"]
    {
        assert!(table.contains(words), "{words}:\n{table}");
    }

    let head = file.lines().next().unwrap();
    for (line, what) in [
        ("flip 16 1650 0 up 2048 0 above", "a duty past the last"),
        ("flip 32 1650 0 up 5 0 above", "no such input"),
        ("flip 16 1650 2 up 5 0 above", "no such sign"),
        ("flip 16 1650 0 sideways 5 0 above", "no such way"),
        ("flip 16 1.65 0 up 5 0 above", "volts, not millivolts"),
        ("never 16 1650 0", "too short"),
        ("settle 16 0 5 0 6", "too short"),
        ("nonsense", "no kind"),
    ] {
        let error = Record::from_file(&format!("{head}\ndesign x 1.0.0\n{line}\n")).unwrap_err();
        assert!(error.contains("line 3"), "{what}: {error}");
    }
    assert!(Record::from_file("").is_err());
    assert!(Record::from_file("another file\n").is_err());
    assert!(Record::from_file(&format!("{head}\n")).unwrap_err().contains("which design"));
}

/// A session: a file for each voltage, on two inputs.
fn session(probe: &mut MadeUp, millivolts: &[i32]) -> Vec<Record> {
    millivolts
        .iter()
        .map(|&level| {
            let inputs = [(16, level), (24, level)];
            (probe.levels[16], probe.levels[24]) = (f64::from(level), f64::from(level));
            let found = search(probe, &inputs, 3).unwrap();
            let settled = settling(probe, &found).unwrap();
            let file = Record { design: "made up 0.0.1".into(), found, settled }.to_file();
            Record::from_file(&file).unwrap()
        })
        .collect()
}

const VOLTAGES: [i32; 9] = [-4_500, -3_000, -1_500, 500, 1_500, 2_000, 2_800, 3_300, 4_500];

fn refused(fitted: &Fitted, why: &str) {
    assert_eq!(fitted.caps, None);
    assert!(fitted.faults.iter().any(|fault| fault.contains(why)), "{why}: {:?}", fitted.faults);
}

#[test]
fn a_session_gives_back_the_lines_it_was_made_from() {
    let mut probe = MadeUp::new(&[]);
    probe.noise = 9.0;
    probe.wander = 2.0;
    probe.hysteresis = 5.0;
    let mut voltages = VOLTAGES.to_vec();
    voltages[4] = 1_550;
    let fitted = fit(&session(&mut probe, &voltages));
    assert_eq!(fitted.faults, [""; 0], "{}", fitted.text);
    let caps = fitted.caps.unwrap();
    for (line, (zero, step)) in caps.signs.iter().zip(probe.lines) {
        for duty in [0, 1_000, 2_047] {
            let got = f64::from(line.at_zero_uv + duty * line.per_step_uv) / 1000.0;
            assert!((got - (zero + step * f64::from(duty))).abs() < 5.0, "{duty}: {got} mV");
        }
    }
    // the finer sign 1 sets 1.41 V and more, and was measured from 1.55 V on: more than 0.1 V
    // below that its line is not relied on, although sign 0 was measured further down
    assert_eq!((caps.lowest_uv, caps.highest_uv), (1_450_000, 4_600_000), "{}", fitted.text);
    let gap = "Past 1.45 V sign 1 would set it, measured from 1.550 to 4.500 V only";
    assert!(fitted.text.contains(gap), "{}", fitted.text);
    assert!(fitted.text.contains("A larger duty lowers the threshold"));
    let source = as_source(&caps);
    assert!(source.contains("lowest_uv: 1450000") && source.contains("steps: 2048"), "{source}");

    // one more voltage near the end of the finer sign, and the range goes on with sign 0. A flip
    // whose noise the last duty cuts off is left out and spoils nothing
    voltages.extend([1_450, 1_412]);
    let records = session(&mut probe, &voltages);
    assert_eq!(*what(&records[10].found, 16, true), What::AtEnd);
    let caps = fit(&records).caps.unwrap();
    assert_eq!((caps.lowest_uv, caps.highest_uv), (-4_600_000, 4_600_000));
}

#[test]
fn a_fit_that_is_not_good_enough_is_refused_with_the_reason() {
    let good = || MadeUp::new(&[]);
    refused(&fit(&session(&mut good(), &[1_500, 2_000])), "a line needs 3");
    refused(&fit(&session(&mut good(), &[1_500, 1_550, 1_600, 1_650])), "a line needs 3");

    // one voltage written down wrong
    let mut wrong = session(&mut good(), &VOLTAGES);
    for one in &mut wrong[5].found {
        one.millivolts += 300;
    }
    refused(&fit(&wrong), "the line is off by");

    // hysteresis of 120 mV to each side: no one duty is right to 50 mV
    let mut sticky = good();
    sticky.hysteresis = 120.0;
    refused(&fit(&session(&mut sticky, &VOLTAGES)), "the line is off by");

    let mut unsteady = session(&mut good(), &VOLTAGES);
    let What::Flips { ramps, .. } = &mut unsteady[3].found[0].what else { panic!("{unsteady:?}") };
    ramps[0].duty += 3;
    refused(&fit(&unsteady), "3 duties apart");

    // written down with the sign of the voltage the other way round
    let mut mirrored = session(&mut good(), &VOLTAGES);
    for one in mirrored.iter_mut().flat_map(|record| &mut record.found) {
        one.millivolts = -one.millivolts;
    }
    refused(&fit(&mirrored), "do not agree");

    // an input that should have flipped and did not
    let mut stuck = session(&mut good(), &VOLTAGES);
    stuck[4].found.push(Found { input: 5, millivolts: 1_000, sign: false, what: What::Never { high: true } });
    refused(&fit(&stuck), "it never flipped, but the line says");

    let mut noisy = session(&mut good(), &VOLTAGES);
    noisy[4].found.push(Found {
        input: 5,
        millivolts: 0,
        sign: false,
        what: What::Unclear("made up".into()),
    });
    refused(&fit(&noisy), "made up");
}

#[test]
fn files_of_two_designs_without_a_settling_time_or_with_a_slow_one_are_refused() {
    let good = session(&mut MadeUp::new(&[]), &VOLTAGES);
    let mut mixed = good.clone();
    mixed[2].design = "another 0.0.1".into();
    refused(&fit(&mixed), "different designs");
    let mut untimed = good.clone();
    for record in &mut untimed {
        record.settled.clear();
    }
    refused(&fit(&untimed), "how long");
    let mut slow = good;
    slow[0].settled[0].within_us = 200_001;
    refused(&fit(&slow), "too early");
    refused(&fit(&[]), "a line needs 3");
}

#[test]
fn without_a_measured_1_6_volts_nothing_is_offered() {
    // sign 1 would set 1.6 V and was measured from 2 V on
    let fitted = fit(&session(&mut MadeUp::new(&[]), &[-3_000, -1_000, 500, 2_000, 2_800, 3_300]));
    refused(&fitted, "1.6 V");
}

#[test]
fn inputs_and_voltages_are_read_from_the_command_line() {
    assert_eq!(named(&["16=1.650", "0=-4.5", "31=0"]).unwrap(), [(16, 1_650), (0, -4_500), (31, 0)]);
    for (words, why) in [
        (&["16"][..], "write 16=1.650"),
        (&["32=1"], "write 16=1.650"),
        (&["IN16=1"], "write 16=1.650"),
        (&["16=1650"], "from -6 to 6"),
        (&["16=NaN"], "from -6 to 6"),
        (&["16=1,65"], "from -6 to 6"),
        (&["16=1", "16=2"], "named twice"),
        (&[], "at least one"),
    ] {
        let error = named(words).unwrap_err();
        assert!(error.contains(why), "{words:?}: {error}");
    }
}
