use super::*;

fn fast() -> Report {
    Report {
        name: "fast".to_string(),
        version: [0, 3, 1],
        base_rate_hz: 1_000_000_000,
        most_divide: (1 << 24) - 1,
        modes: vec![
            Mode { lanes: 4, needs_memory: true, least_divide: 1, only_top: false, folds: false },
            Mode { lanes: 8, needs_memory: true, least_divide: 2, only_top: false, folds: false },
            Mode { lanes: 16, needs_memory: true, least_divide: 4, only_top: false, folds: false },
            Mode { lanes: 32, needs_memory: false, least_divide: 8, only_top: false, folds: false },
        ],
        packs: Vec::new(),
        inputs: 32,
        any_inputs: true,
        window_words: Some(4096),
        memory: Some(Memory { present: true, calibrated: true, mebibytes: 512 }),
        rates_offered: None,
        features: Default::default(),
    }
}

fn plain(report: &Report) -> Vec<u32> {
    report.encode().unwrap()
}

#[test]
fn a_report_reads_back_as_it_was_written() {
    let report = fast();
    let words = plain(&report);
    assert!(words.len() <= MOST_WORDS);
    assert_eq!(words[0], 0x4452_0100, "the mark DR, version 1");
    assert_eq!(Report::decode(&words), Ok(report));
}

#[test]
fn only_what_a_design_says_is_there_and_the_rest_is_left_out() {
    let bare = Report {
        name: String::new(),
        version: [0; 3],
        window_words: None,
        memory: None,
        any_inputs: false,
        inputs: 16,
        modes: vec![Mode { lanes: 16, needs_memory: false, least_divide: 10, only_top: false, folds: false }],
        packs: Vec::new(),
        base_rate_hz: 100_000_000,
        most_divide: 1000,
        rates_offered: None,
        features: Default::default(),
    };
    let words = plain(&bare);
    // header, count, rates (3), widths (2), inputs (2), checksum
    assert_eq!(words.len(), 2 + 3 + 2 + 2 + 1);
    assert_eq!(Report::decode(&words), Ok(bare));
}

#[test]
fn a_name_of_any_length_up_to_the_most_keeps_its_bytes() {
    for length in [1, 3, 4, 5, 31, 32] {
        let report = Report { name: "n".repeat(length), ..fast() };
        assert_eq!(Report::decode(&plain(&report)).unwrap().name, report.name, "{length}");
    }
    let name = "é".repeat(16);
    assert_eq!(Report::decode(&plain(&Report { name: name.clone(), ..fast() })).unwrap().name, name);
    assert!(Report { name: "n".repeat(33), ..fast() }.encode().is_err());
    assert!(Report { name: "a\0b".to_string(), ..fast() }.encode().is_err());
}

#[test]
fn fields_that_are_not_known_are_skipped_and_known_ones_may_grow() {
    let base = plain(&fast());
    // fields from the encoder, then a tag 900 of three words, one of 0 words, and a longer rate
    let mut fields = base[2..base.len() - 1].to_vec();
    fields.extend([900 << 16 | 3, 1, 2, 3, 901 << 16]);
    fields.extend([(u32::from(TAG_WINDOW) + 100) << 16 | 1, 77]);
    let words = seal(&fields);
    assert_eq!(Report::decode(&words), Ok(fast()));

    // a later design widens the rate field by a word: the reader takes the two it knows
    let mut fields = Vec::new();
    fields.extend([u32::from(TAG_RATE) << 16 | 3, 1_000_000_000, 5000, 0xDEAD]);
    fields.extend([u32::from(TAG_WIDTHS) << 16 | 1, 32 | 8 << 16]);
    fields.extend([u32::from(TAG_INPUTS) << 16 | 1, 32]);
    let read = Report::decode(&seal(&fields)).unwrap();
    assert_eq!((read.base_rate_hz, read.most_divide), (1_000_000_000, 5000));
    assert!(!read.any_inputs && read.memory.is_none() && read.name.is_empty());
}

#[test]
fn words_after_the_checksum_are_ignored() {
    let mut words = plain(&fast());
    words.extend([0, 0, 0xFFFF_FFFF]);
    assert_eq!(Report::decode(&words), Ok(fast()));
}

#[test]
fn a_report_that_is_cut_or_damaged_or_not_one_is_refused_in_words() {
    let words = plain(&fast());
    for cut in 0..words.len() {
        let error = Report::decode(&words[..cut]).unwrap_err();
        assert!(matches!(error, ReportError::Truncated { .. }), "{cut}: {error:?}");
        assert!(!error.to_string().is_empty());
    }
    assert_eq!(
        Report::decode(&words[..words.len() - 1]),
        Err(ReportError::Truncated { need: words.len(), have: words.len() - 1 })
    );
    let mut damaged = words.clone();
    damaged[4] ^= 1;
    assert!(matches!(Report::decode(&damaged), Err(ReportError::Damaged { .. })));
    let mut block_like = words.clone();
    block_like[0] = 0x4C50_0100;
    assert!(matches!(Report::decode(&block_like), Err(ReportError::NotAReport { word: 0x4C50_0100 })));
    assert!(matches!(Report::decode(&[]), Err(ReportError::Truncated { .. })));
}

#[test]
fn a_later_layout_says_to_update_logica_and_version_0_is_wrong() {
    let mut newer = plain(&fast());
    newer[0] = (MARK << 16) | 2 << 8;
    let end = newer.len() - 1;
    newer[end] = crc32(&newer[..end]);
    let error = Report::decode(&newer).unwrap_err();
    assert_eq!(error, ReportError::Newer { found: 2 });
    assert!(error.to_string().contains("Update Logica"), "{error}");
    newer[0] = MARK << 16;
    newer[end] = crc32(&newer[..end]);
    assert!(matches!(Report::decode(&newer), Err(ReportError::Malformed(_))));
}

#[test]
fn a_report_that_leaves_out_what_every_report_has_or_says_nonsense_is_refused() {
    let rate = [u32::from(TAG_RATE) << 16 | 2, 1_000_000_000, 100];
    let widths = [u32::from(TAG_WIDTHS) << 16 | 1, 8 | 1 << 16];
    let inputs = [u32::from(TAG_INPUTS) << 16 | 1, 8];
    let with = |parts: &[&[u32]]| Report::decode(&seal(&parts.concat()));
    assert!(with(&[&rate, &widths, &inputs]).is_ok());
    assert_eq!(with(&[&widths, &inputs]), Err(ReportError::Missing("the rates")));
    assert_eq!(with(&[&rate, &inputs]), Err(ReportError::Missing("the widths")));
    assert_eq!(with(&[&rate, &widths]), Err(ReportError::Missing("the inputs")));
    // a field that is shorter than its tag has, a field that runs past the end, a tag twice
    assert!(matches!(
        with(&[&[u32::from(TAG_RATE) << 16 | 1, 5], &widths, &inputs]),
        Err(ReportError::Malformed(_))
    ));
    assert!(matches!(
        with(&[&rate, &widths, &inputs, &[u32::from(TAG_MEMORY) << 16]]),
        Err(ReportError::Malformed(_))
    ));
    assert!(matches!(with(&[&rate, &widths, &inputs, &[999 << 16 | 5, 1]]), Err(ReportError::Malformed(_))));
    assert!(matches!(with(&[&rate, &widths, &inputs, &inputs]), Err(ReportError::Malformed(_))));
    // widths: not 4, 8, 16, 32; twice; faster than the divider allows; 0
    for bad in [[5 | 1 << 16, 0], [8 | 1 << 16, 8 | 2 << 16], [8 | 200 << 16, 0], [8, 0], [0, 0]] {
        let body: Vec<u32> = bad.iter().copied().take_while(|&w| w != 0).collect();
        let field = [&[u32::from(TAG_WIDTHS) << 16 | body.len() as u32][..], &body].concat();
        assert!(
            matches!(
                with(&[&rate, &field, &inputs]),
                Err(ReportError::Malformed(_) | ReportError::Missing(_))
            ),
            "{bad:?}"
        );
    }
    // no inputs, or more than 32; a rate of 0
    for count in [0, 33] {
        assert!(matches!(
            with(&[&rate, &widths, &[u32::from(TAG_INPUTS) << 16 | 1, count]]),
            Err(ReportError::Malformed(_))
        ));
    }
    assert!(matches!(
        with(&[&[u32::from(TAG_RATE) << 16 | 2, 0, 100], &widths, &inputs]),
        Err(ReportError::Malformed(_))
    ));
    // a name that is not text
    assert!(matches!(
        with(&[&rate, &widths, &inputs, &[u32::from(TAG_NAME) << 16 | 1, 0xFFFF_FFFF]]),
        Err(ReportError::Malformed(_))
    ));
    // too many words for a frame
    let long = vec![0u32; MOST_WORDS];
    assert!(matches!(
        Report::decode(&seal(&[&[900 << 16 | 61][..], &long[..61]].concat())),
        Err(ReportError::Malformed(_))
    ));
}

#[test]
fn the_memory_decides_which_widths_are_offered() {
    let all = fast().offered();
    assert_eq!(all.iter().map(|mode| mode.lanes).collect::<Vec<_>>(), [4, 8, 16, 32]);
    for memory in [
        Some(Memory { present: true, calibrated: false, mebibytes: 512 }),
        Some(Memory { present: false, calibrated: true, mebibytes: 0 }),
        None,
    ] {
        let offered = Report { memory, ..fast() }.offered();
        assert_eq!(offered.iter().map(|mode| mode.lanes).collect::<Vec<_>>(), [32], "{memory:?}");
    }
}

/// Every cut, every flipped bit and every word of noise: an error or a report, never a panic,
/// and what is read is valid.
#[test]
fn nothing_a_link_delivers_makes_the_reader_panic() {
    let words = plain(&fast());
    let mut state = 0x1234_5678_u32;
    let mut next = move || {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        state >> 4
    };
    for round in 0..4000 {
        let mut copy = words.clone();
        for _ in 0..=round % 4 {
            let at = next() as usize % copy.len();
            copy[at] ^= 1 << (next() % 32);
        }
        // sometimes with a right checksum, so that the fields themselves are what is read
        if round % 2 == 0 {
            let end = (2 + copy[1] as usize).min(copy.len() - 1);
            copy[end] = crc32(&copy[..end]);
        }
        if let Ok(report) = Report::decode(&copy) {
            assert!(report.encode().is_ok() || report.name.len() > MOST_NAME_BYTES, "{report:?}");
        }
    }
    for _ in 0..2000 {
        let noise: Vec<u32> = (0..next() % 80).map(|_| next()).collect();
        let _ = Report::decode(&noise);
    }
}

#[test]
fn a_width_that_samples_at_its_top_only_and_one_that_folds_read_back() {
    let report = Report {
        modes: crate::design::fast(true, false)
            .modes
            .iter()
            .map(|&mode| Mode { only_top: true, ..mode })
            .collect(),
        // a width at its top only has no rates above it that pack
        packs: Vec::new(),
        most_divide: 16,
        ..crate::design::fast(true, false)
    };
    let words = plain(&report);
    // the 4-lane width: 4 lanes, flags only-top and folds, divide 2
    assert!(words.contains(&(4 | u32::from(MODE_ONLY_TOP | MODE_FOLDS) << 8 | 2 << 16)));
    let read = Report::decode(&words).unwrap();
    assert_eq!(read, report);
    let four = read.modes[0];
    assert!(four.takes(2, 16) && !four.takes(4, 16) && !four.takes(1, 16));
    let open = Mode { only_top: false, ..four };
    assert!(open.takes(2, 16) && open.takes(16, 16) && !open.takes(17, 16) && !open.takes(1, 16));

    let mut eight_folds = report.clone();
    eight_folds.modes[1].folds = true;
    assert!(eight_folds.encode().is_err(), "only 4 lanes fold");
}

#[test]
fn the_fast_design_divides_every_width_down_to_one_megasample() {
    let report = crate::design::fast(false, true);
    let words = plain(&report);
    assert_eq!(Report::decode(&words).unwrap(), report);
    assert_eq!(report.version, [0, 6, 0], "the version that divides, and packs");
    assert_eq!(report.most_divide, FAST_MOST_DIVIDE);
    // no width says top rate only; the 4-lane one still folds
    assert!(words.contains(&(4 | u32::from(MODE_FOLDS) << 8 | 2 << 16)));
    for (mode, (lanes, least)) in report.modes.iter().zip([(4, 2), (8, 4), (16, 8), (32, 16)]) {
        assert_eq!((mode.lanes, mode.least_divide, mode.only_top), (lanes, least, false));
        // every whole number of nanoseconds from the top rate to 1 MS/s, and nothing faster
        for divide in [least, least + 1, 5, 10, 20, 50, 100, 200, 500, 1_000] {
            assert_eq!(mode.takes(divide.into(), report.most_divide), divide >= least, "{lanes} at {divide}");
        }
        assert!(!mode.takes(u32::from(least) - 1, report.most_divide));
        assert!(!mode.takes(1_001, report.most_divide), "under 1 MS/s");
    }
}

#[test]
fn rates_that_pack_read_back_and_a_reader_that_does_not_know_them_skips_them() {
    let report = design_fast_packed();
    let words = plain(&report);
    assert_eq!(Report::decode(&words), Ok(report.clone()));
    // the field: tag 8, a word a width, the flags packs and needs the memory
    let at = words.iter().position(|&word| word == u32::from(TAG_PACKS) << 16 | 4).unwrap();
    assert_eq!(words[at + 1], 4 | 0x09 << 8 | 1 << 16);
    assert_eq!(words[at + 4], 32 | 0x09 << 8 | 8 << 16);
    // a reader of before: the same report without tag 8 is what it reads (the tag is skipped)
    let without = Report { packs: Vec::new(), ..report.clone() };
    let mut fields = words[2..words.len() - 1].to_vec();
    fields.drain(at - 2..at + 3);
    assert_eq!(Report::decode(&seal(&fields)), Ok(without));
}

fn design_fast_packed() -> Report {
    super::fast(false, true)
}

#[test]
fn the_fast_design_packs_each_width_at_twice_its_plain_top_with_the_memory() {
    let report = super::fast(true, true);
    assert_eq!(report.version, [0, 6, 0]);
    let tops: Vec<(u8, u16)> =
        report.offered_packs().iter().map(|packs| (packs.lanes, packs.least_divide)).collect();
    assert_eq!(tops, [(4, 1), (8, 2), (16, 4), (32, 8)]);
    assert!(report.packs.iter().all(|packs| packs.needs_memory));
    // without a calibrated memory nothing that packs is offered
    assert!(super::fast(true, false).offered_packs().is_empty());
    assert!(super::fast(true, true).encode().unwrap().len() <= MOST_WORDS);
}

#[test]
fn rates_that_pack_must_be_above_a_width_the_report_has() {
    let base = super::fast(false, true);
    for (lanes, least_divide) in [(64, 1), (4, 2), (4, 3), (8, 0)] {
        let wrong = Report { packs: vec![Packs { lanes, needs_memory: true, least_divide }], ..base.clone() };
        assert!(matches!(wrong.encode(), Err(ReportError::Malformed(_))), "{lanes} {least_divide}");
    }
    let twice = Report { packs: vec![Packs { lanes: 4, needs_memory: true, least_divide: 1 }; 2], ..base };
    assert!(twice.encode().is_err());
}

#[test]
fn the_release_report_is_the_words_its_builds_send() {
    // the length and checksum in gateware/fast/rtl/fast_release_report.v; check.sh compares the
    // whole file
    for (pattern, calibrated, count, crc) in [
        (false, false, 37, 0xbaab_0e6c),
        (false, true, 37, 0x70d0_3e28),
        (true, false, 39, 0x9beb_62eb),
        (true, true, 39, 0x5190_52af),
    ] {
        let words = super::fast_release(pattern, calibrated).encode().unwrap();
        assert_eq!((words.len(), words[words.len() - 1]), (count, crc), "{pattern} {calibrated}");
        assert_eq!(Report::decode(&words), Ok(super::fast_release(pattern, calibrated)));
        // it says its settings version and six status words, which the frame has room for
        let settings = super::fast_release(pattern, calibrated).features.settings.unwrap();
        assert_eq!((settings.version, settings.status_words, settings.lanes_in_use), (1, 6, true));
        // and the trigger it has, with the block of 250 words before it
        let trigger = super::fast_release(pattern, calibrated).features.trigger.unwrap();
        assert_eq!((trigger.levels, trigger.most_count, trigger.words_before), (16, 255, 250));
        assert!(trigger.inputs_not_captured && trigger.folded);
        assert_eq!(super::fast(pattern, calibrated).features.trigger, None, "the bench builds have none");
        // and four outputs in units of 5 ns, whose longest period is over a second (1 Hz)
        let outputs = super::fast_release(pattern, calibrated).features.outputs.unwrap();
        assert_eq!((outputs.outputs, outputs.unit_ps), (4, 5_000));
        assert!(u64::from(outputs.unit_ps) * u64::from(outputs.most_period) >= 1_000_000_000_000);
        assert_eq!(super::fast(pattern, calibrated).features.outputs, None, "the bench builds have none");
        // tag 13, one word, all fifteen rates, before the checksum
        assert_eq!(words[words.len() - 3..words.len() - 1], [u32::from(TAG_OFFERED) << 16 | 1, 0x7FFF]);
    }
}

#[test]
fn the_builds_with_changes_report_the_release_under_other_names_and_that_they_send_them() {
    for (pattern, calibrated) in [(false, false), (false, true), (true, false), (true, true)] {
        let release = super::fast_release(pattern, calibrated);
        assert_eq!(release.features.interface, None, "what Logica from before captures with");
        let (changes, needed) =
            (super::fast_changes(pattern, calibrated), super::fast_needed(pattern, calibrated));
        assert_ne!(changes.name, needed.name);
        for report in [changes, needed] {
            let words = report.encode().unwrap();
            assert_eq!(Report::decode(&words), Ok(report.clone()));
            // with the six status words it still goes into a frame
            assert!(words.len() + 6 <= 64, "{} words", words.len());
            assert_ne!(report.name, release.name, "nobody takes one for the other");
            assert_eq!(report.features.takes_levels, report.name.starts_with("fast needed"));
            assert!(report.features.sends_changes && !release.features.sends_changes);
            assert_eq!(report.features.interface, Some(INTERFACE_CHANGES));
            assert_eq!(report.features.settings, release.features.settings, "the firmware's frames");
            let features =
                Features { sends_changes: false, takes_levels: false, interface: None, ..report.features };
            // the one that is released offers the faster rates too (the test below)
            let (name, version, packs) = (release.name.clone(), release.version, Vec::new());
            assert_eq!(Report { name, version, packs, features, ..report }, release);
        }
    }
}

#[test]
fn the_released_designs_offer_twice_the_plain_rates_while_the_signal_packs() {
    for pattern in [false, true] {
        for (report, widths) in
            [(super::fast_needed(pattern, true), 4), (super::fast_dla16(pattern, true), 3)]
        {
            assert_eq!(report.version, [0, 10, 0]);
            // what every signal can have is as it was
            let plain: Vec<(u8, u16)> =
                report.offered().iter().map(|mode| (mode.lanes, mode.least_divide)).collect();
            assert_eq!(plain, [(4, 2), (8, 4), (16, 8), (32, 20)][..widths]);
            let packs: Vec<(u8, u16)> =
                report.offered_packs().iter().map(|packs| (packs.lanes, packs.least_divide)).collect();
            assert_eq!(packs, [(4, 1), (8, 2), (16, 4), (32, 8)][..widths]);
            // the tops are rates of the stock's table, which tag 13 offers
            assert!(packs.iter().all(|&(_, divide)| report.offers_rate(1_000_000_000 / u32::from(divide))));
            // a reader that does not know the field is left with the plain ones
            let without = Report { packs: Vec::new(), ..report.clone() };
            assert_eq!(without.offered(), report.offered());
        }
        // and none of them without the memory
        assert!(super::fast_needed(pattern, false).offered_packs().is_empty());
        assert!(super::fast_dla16(pattern, false).offered_packs().is_empty());
    }
    assert!(super::fast_changes(false, true).packs.is_empty(), "the bench's reference stays as it was");
}

#[test]
fn the_design_for_the_dla_16_has_16_inputs_and_says_so() {
    for (pattern, calibrated) in [(false, false), (false, true), (true, false), (true, true)] {
        let report = super::fast_dla16(pattern, calibrated);
        let words = report.encode().unwrap();
        assert_eq!(Report::decode(&words), Ok(report.clone()));
        assert!(words.len() + 6 <= 64, "{} words", words.len());
        assert_eq!((report.inputs, report.features.model), (16, Some(MODEL_DLA16)));
        assert_eq!(report.modes.iter().map(|mode| mode.lanes).collect::<Vec<_>>(), [4, 8, 16]);
        // the rest is the DLA-32 Plus's release design
        let other = super::fast_needed(pattern, calibrated);
        assert_eq!(report.modes[..], other.modes[..3]);
        assert_eq!(report.packs[..], other.packs[..3]);
        let features = Features { model: other.features.model, ..report.features };
        let (name, modes, packs) = (other.name.clone(), other.modes.clone(), other.packs.clone());
        assert_eq!(Report { name, modes, packs, inputs: 32, features, ..report }, other);
    }
}

#[test]
fn a_design_of_a_later_interface_is_told_apart_in_words() {
    let of = |interface| {
        let features = Features { interface, ..features() };
        let words = Report { features, ..with_features() }.encode().unwrap();
        Report::decode(&words).unwrap()
    };
    for known in [None, Some(INTERFACE), Some(INTERFACE_CHANGES)] {
        assert_eq!(of(known).features.interface, known);
        assert_eq!(of(known).too_new(), None);
    }
    let why = of(Some(INTERFACE_CHANGES + 1)).too_new().unwrap();
    assert!(why.contains("interface 3") && why.contains("Update Logica"), "{why}");
    let base = plain(&fast());
    let tag = u32::from(TAG_INTERFACE) << 16;
    for extra in [vec![tag], vec![tag | 1, 1, tag | 1, 1]] {
        let words = seal(&[&base[2..base.len() - 1], &extra[..]].concat());
        assert!(matches!(Report::decode(&words), Err(ReportError::Malformed(_))), "{extra:x?}");
    }
}

#[test]
fn a_design_for_the_other_model_is_told_apart_in_words() {
    use crate::ours::{MODEL_DLA16, MODEL_DLA32};
    let of = |model| {
        let features = Features { model, ..features() };
        let words = Report { features, ..with_features() }.encode().unwrap();
        Report::decode(&words).unwrap()
    };
    // a design from before the field is a DLA-32 Plus's
    for (says, made_for, other) in [
        (None, MODEL_DLA32, MODEL_DLA16),
        (Some(MODEL_DLA32), MODEL_DLA32, MODEL_DLA16),
        (Some(MODEL_DLA16), MODEL_DLA16, MODEL_DLA32),
    ] {
        let report = of(says);
        assert_eq!((report.features.model, report.made_for()), (says, made_for));
        assert_eq!(report.wrong_for(made_for), None);
        let why = report.wrong_for(other).unwrap();
        assert!(why.contains("DLA-32 Plus") && why.contains("DLA-16 Plus"), "{why}");
    }
    assert!(of(Some(0x12)).wrong_for(MODEL_DLA32).unwrap().contains("not known"));
    let base = plain(&fast());
    let tag = u32::from(TAG_MODEL) << 16;
    let with = |extra: &[u32]| Report::decode(&seal(&[&base[2..base.len() - 1], extra].concat()));
    // a word that is no byte does not pass for the byte it ends in
    assert_eq!(with(&[tag | 1, 0x1FA]).unwrap().made_for(), 0xFF);
    for extra in [vec![tag], vec![tag | 1, 0xFA, tag | 1, 0xFA]] {
        assert!(matches!(with(&extra), Err(ReportError::Malformed(_))), "{extra:x?}");
    }
}

/// A design's Verilog and the report it holds, by whether it sends the pattern and is calibrated.
type Generated = (&'static str, fn(bool, bool) -> Report);

/// The words are generated (`examples/design_report.rs`), so a field added here has to be there too.
#[test]
fn the_designs_send_the_reports_that_are_defined_here() {
    let release = include_str!("../../../../../gateware/fast/rtl/fast_release_report.v");
    let changes = include_str!("../../../../../gateware/fast/rtl/fast_changes_report.v");
    let needed = include_str!("../../../../../gateware/fast/rtl/fast_needed_report.v");
    let designs: [Generated; 3] =
        [(release, super::fast_release), (changes, super::fast_changes), (needed, super::fast_needed)];
    for (verilog, report) in designs {
        let code = verilog.split_whitespace().collect::<String>();
        for (build, pattern) in [("INPUTS", false), ("PATTERN", true)] {
            for (state, calibrated) in [("UNCAL", false), ("CAL", true)] {
                let words = report(pattern, calibrated).encode().unwrap();
                let body: Vec<String> = words.iter().rev().map(|word| format!("32'h{word:08x}")).collect();
                let count = words.len();
                assert!(code.contains(&format!("localparam{build}_WORDS={count};")), "{build}");
                let want = format!("[32*{count}-1:0]{build}_{state}={{{}}};", body.join(","));
                assert!(code.contains(&want), "{} {state}", report(pattern, calibrated).name);
            }
        }
    }
}

#[test]
fn the_rates_offered_are_read_or_refused_in_words() {
    let release = super::fast_release(false, true);
    let words = release.encode().unwrap();
    let fields = words[2..words.len() - 3].to_vec();
    let tag = u32::from(TAG_OFFERED) << 16;
    let with = |extra: &[u32]| Report::decode(&seal(&[fields.as_slice(), extra].concat()));

    // missing: every rate is the host's to choose
    let without = with(&[]).unwrap();
    assert_eq!(without.rates_offered, None);
    assert!(without.offers_rate(62_500_000) && without.offers_rate(1_000));
    // the stock's and no others; a longer body and bits past the table are a later design's
    let read = with(&[tag | 2, 1 << 1 | 1 << 20, 0xDEAD]).unwrap();
    assert!(read.offers_rate(2_000_000));
    assert!(!read.offers_rate(1_000_000) && !read.offers_rate(62_500_000));
    assert!(release.offers_rate(1_000_000_000) && !release.offers_rate(62_500_000));

    for extra in [vec![tag], vec![tag | 1, 0], vec![tag | 1, 1 << 15], vec![tag | 1, 1, tag | 1, 1]] {
        assert!(matches!(with(&extra), Err(ReportError::Malformed(_))), "{extra:x?}");
    }
    let none = Report { rates_offered: Some(0), ..release };
    assert!(matches!(none.encode(), Err(ReportError::Malformed(_))));
}

fn features() -> Features {
    let line = |at_zero_uv, per_step_uv| ThresholdLine { at_zero_uv, per_step_uv };
    Features {
        trigger: Some(TriggerCaps {
            levels: 16,
            most_count: 255,
            words_before: 250,
            inputs_not_captured: true,
            folded: true,
        }),
        threshold: Some(ThresholdCaps {
            steps: 2_048,
            settle_us: 500,
            lowest_uv: -5_000_000,
            highest_uv: 5_000_000,
            signs: [line(-2_560_000, 10_000), line(2_560_000, -10_000)],
        }),
        outputs: Some(OutputCaps { outputs: 4, unit_ps: 5_000, most_period: (1 << 28) - 1 }),
        settings: Some(SettingsCaps { version: SETTINGS_VERSION, status_words: 6, lanes_in_use: true }),
        sends_changes: false,
        takes_levels: false,
        interface: None,
        model: None,
    }
}

fn with_features() -> Report {
    Report { features: features(), ..super::fast_release(true, true) }
}

fn a_status() -> Status {
    Status {
        start: 0x1234,
        trigger_table: 0xBEEF,
        outputs: 7,
        outputs_on: 0b1010,
        trigger: TriggerState::Waiting,
        level: 16,
        refused: 3,
    }
}

#[test]
fn the_features_read_back_and_an_older_reader_skips_them() {
    let report = with_features();
    let words = report.encode().unwrap();
    assert!(words.len() + 6 <= MOST_WORDS, "{}", words.len());
    assert_eq!(Report::decode(&words), Ok(report.clone()));
    // a reader that does not know the tags: the same fields under tags nobody knows
    let mut fields = words[2..words.len() - 1].to_vec();
    let mut at = 0;
    while at < fields.len() {
        let (tag, length) = (fields[at] >> 16, (fields[at] & 0xFFFF) as usize);
        if (9..=12).contains(&tag) {
            fields[at] += 500 << 16;
        }
        at += 1 + length;
    }
    assert_eq!(Report::decode(&seal(&fields)), Ok(Report { features: Features::default(), ..report }));
}

#[test]
fn a_test_design_says_that_it_sends_blocks_of_changes_and_no_other_does() {
    for pattern in [false, true] {
        for report in [super::fast(pattern, true), super::fast_release(pattern, true)] {
            assert!(!report.features.sends_changes);
            let words = report.encode().unwrap();
            let mut told = report.clone();
            told.features.sends_changes = true;
            let more = told.encode().unwrap();
            assert_eq!(more.len(), words.len() + 2, "one word in a field of its own");
            assert_eq!(Report::decode(&more), Ok(told));
        }
    }
    let base = plain(&fast());
    let fields = &base[2..base.len() - 1];
    let with = |extra: &[u32]| Report::decode(&seal(&[fields, extra].concat()));
    let tag = u32::from(TAG_BLOCKS) << 16;
    // a longer body and other flags are a later design's
    let both = with(&[tag | 2, 7, 9]).unwrap().features;
    assert!(both.sends_changes && both.takes_levels);
    assert!(!with(&[tag | 1, 1]).unwrap().features.takes_levels);
    assert!(!with(&[tag | 1, 2]).unwrap().features.sends_changes);
    for extra in [vec![tag], vec![tag | 1, 1, tag | 1, 1]] {
        assert!(matches!(with(&extra), Err(ReportError::Malformed(_))), "{extra:x?}");
    }
}

#[test]
fn a_feature_that_is_short_twice_or_out_of_its_limits_is_refused() {
    let base = plain(&fast());
    let fields = &base[2..base.len() - 1];
    let with = |extra: &[u32]| Report::decode(&seal(&[fields, extra].concat()));
    for (tag, least) in [(TAG_TRIGGER, 2), (TAG_THRESHOLD, 8), (TAG_OUTPUTS, 3), (TAG_SETTINGS, 3)] {
        let mut short = vec![u32::from(tag) << 16 | (least - 1)];
        short.resize(least as usize, 1);
        assert!(matches!(with(&short), Err(ReportError::Malformed(_))), "{tag}");
    }
    let mut twice = Vec::new();
    Features { outputs: features().outputs, ..Features::default() }.encode(&mut twice);
    assert!(with(&twice).is_ok());
    assert!(matches!(with(&twice.repeat(2)), Err(ReportError::Malformed(_))));

    let good = features();
    let trigger = good.trigger.unwrap();
    let threshold = good.threshold.unwrap();
    let outputs = good.outputs.unwrap();
    let settings = good.settings.unwrap();
    let flat = ThresholdLine { at_zero_uv: 0, per_step_uv: 0 };
    let bad = [
        Features { trigger: Some(TriggerCaps { levels: 0, ..trigger }), ..good },
        Features { trigger: Some(TriggerCaps { levels: 17, ..trigger }), ..good },
        Features { trigger: Some(TriggerCaps { most_count: 0, ..trigger }), ..good },
        Features { threshold: Some(ThresholdCaps { steps: 0, ..threshold }), ..good },
        Features { threshold: Some(ThresholdCaps { highest_uv: -5_000_000, ..threshold }), ..good },
        Features { threshold: Some(ThresholdCaps { signs: [flat; 2], ..threshold }), ..good },
        Features { outputs: Some(OutputCaps { outputs: 5, ..outputs }), ..good },
        Features { outputs: Some(OutputCaps { most_period: 0, ..outputs }), ..good },
        Features { settings: Some(SettingsCaps { version: 0, ..settings }), ..good },
        Features { settings: Some(SettingsCaps { status_words: 5, ..settings }), ..good },
        // more status words than the frame has room for after the report
        Features { settings: Some(SettingsCaps { status_words: 40, ..settings }), ..good },
    ];
    for features in bad {
        let report = Report { features, ..with_features() };
        assert!(matches!(report.encode(), Err(ReportError::Malformed(_))), "{features:?}");
    }
}

#[test]
fn a_status_follows_the_report_and_a_wrong_or_stale_one_is_not_taken() {
    let mut words = with_features().encode().unwrap();
    let report_words = words.len();
    words.extend(a_status().encode());
    words.extend([0xAAAA_AAAA; 3]); // padding of the frame
    assert_eq!(Report::decode(&words), Ok(with_features()), "an older reader ignores the status");
    assert_eq!(Report::status(&words), Ok(a_status()));

    // a wrong XOR, and any one bit of the status
    for at in report_words..report_words + 6 {
        let mut damaged = words.clone();
        damaged[at] ^= 1 << 7;
        assert!(Report::status(&damaged).is_err(), "word {at}");
    }
    // a buffer that holds nothing new: zeros, ones, or the report's own words again
    for stale in [[0; 6], [u32::MAX; 6], words[..6].try_into().unwrap()] {
        let mut old = words.clone();
        old[report_words..report_words + 6].copy_from_slice(&stale);
        assert_eq!(Report::status(&old), Err(StatusError::NotAStatus), "{stale:x?}");
    }
    assert_eq!(Report::status(&words[..report_words + 5]), Err(StatusError::NotAStatus));
    let without = Report { features: Features::default(), ..super::fast_release(true, true) };
    let without = without.encode().unwrap();
    assert_eq!(Report::status(&without), Err(StatusError::NotSaid));
    assert!(matches!(Report::status(&[0; 3]), Err(StatusError::Report(_))));

    // a later design's longer status: the XOR is its last word
    let mut report = with_features();
    report.features.settings = Some(SettingsCaps { status_words: 7, ..report.features.settings.unwrap() });
    let mut longer = report.encode().unwrap();
    let mut status = a_status().encode().to_vec();
    status.insert(5, 0x55);
    status[6] ^= 0x55;
    longer.extend(status);
    assert_eq!(Report::status(&longer), Ok(a_status()));
}

/// Made-up lines, not measured ones: sign 0 falls from 4 V by 4.5 mV a step to -5.2 V, sign 1 from
/// 5.5 V by 2 mV a step to 1.4 V.
fn made_up() -> ThresholdCaps {
    let line = |at_zero_uv, per_step_uv| ThresholdLine { at_zero_uv, per_step_uv };
    ThresholdCaps {
        steps: 2_048,
        settle_us: 500,
        lowest_uv: -5_000_000,
        highest_uv: 5_000_000,
        signs: [line(4_000_000, -4_500), line(5_500_000, -2_000)],
    }
}

#[test]
fn every_voltage_gets_the_nearest_duty_and_the_sign_changes_once() {
    let caps = made_up();
    let settings: Vec<ThresholdSetting> =
        (-500..=500).map(|hundredths| caps.setting(hundredths * 10_000).unwrap()).collect();
    for (hundredths, got) in (-500..=500).zip(&settings) {
        let line = caps.signs[usize::from(got.sign)];
        assert!(got.duty < 2_048);
        assert_eq!(got.uv, line.at_zero_uv + i32::from(got.duty) * line.per_step_uv);
        let off = (got.uv - hundredths * 10_000).unsigned_abs();
        assert!(2 * off <= line.per_step_uv.unsigned_abs(), "{hundredths}: {got:?}");
    }
    let changes: Vec<usize> =
        (1..settings.len()).filter(|&at| settings[at].sign != settings[at - 1].sign).collect();
    // sign 1, the finer one, ends at 5.5 V - 2047 * 2 mV = 1.406 V: 1.40 V is 3 duties past it
    assert_eq!(changes, [141 + 500], "from 1.41 V on sign 1, below it sign 0");
    // 1.6 V: 3.9 V below sign 1's start
    assert_eq!(caps.setting(1_600_000), Some(ThresholdSetting { duty: 1_950, sign: true, uv: 1_600_000 }));
}

#[test]
fn a_voltage_no_sign_reaches_has_no_setting_and_the_ends_have_one() {
    let caps = made_up();
    assert_eq!(caps.setting(5_500_000).map(|got| got.duty), Some(0));
    assert_eq!(caps.setting(5_500_999).map(|got| got.duty), Some(0), "under half a step past the end");
    assert_eq!(caps.setting(5_501_001), None);
    let lowest = 4_000_000 - 2_047 * 4_500;
    assert_eq!(caps.setting(lowest).map(|got| (got.duty, got.sign)), Some((2_047, false)));
    assert_eq!(caps.setting(lowest - 2_251), None);
    assert_eq!((caps.setting(i32::MAX), caps.setting(i32::MIN)), (None, None));
    // more duties than a start can say, none, or a line that goes nowhere
    assert_eq!(ThresholdCaps { steps: 2_049, ..caps }.setting(0), None);
    assert_eq!(ThresholdCaps { steps: 0, ..caps }.setting(0), None);
    let flat = ThresholdLine { at_zero_uv: 0, per_step_uv: 0 };
    assert_eq!(ThresholdCaps { signs: [flat; 2], ..caps }.setting(0), None);
}

#[test]
fn a_rising_line_works_as_a_falling_one_and_alike_steps_take_sign_0() {
    let rising = ThresholdLine { at_zero_uv: -5_000_000, per_step_uv: 5_000 };
    let caps = ThresholdCaps { signs: [rising; 2], ..made_up() };
    assert_eq!(caps.setting(0), Some(ThresholdSetting { duty: 1_000, sign: false, uv: 0 }));
    assert_eq!(caps.setting(2_500).map(|got| got.duty), Some(1_001), "a tie goes up");
}

#[test]
fn no_design_reports_a_threshold_before_one_is_measured() {
    for (pattern, calibrated) in [(false, false), (false, true), (true, false), (true, true)] {
        assert_eq!(fast_release(pattern, calibrated).features.threshold, None);
        assert_eq!(super::fast(pattern, calibrated).features.threshold, None);
    }
}
