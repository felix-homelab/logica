use super::*;
use logica_core::Sample;
use logica_device::{CaptureConfig, Trigger, TriggerCondition, TriggerKind, TriggerLevel};

fn fast() -> Report {
    Report {
        name: "fast".to_string(),
        version: [0, 1, 0],
        base_rate_hz: 1_000_000_000,
        most_divide: fpga_wire::MOST_DIVIDE,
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

fn config(channels: &[u32], rate: f64) -> CaptureConfig {
    CaptureConfig {
        channels: channels.to_vec(),
        sample_rate_hz: rate,
        samples: 1_000,
        mode: CaptureMode::Stream,
        threshold_volts: None,
        trigger: None,
    }
}

#[test]
fn the_rates_per_channel_count_come_from_the_report() {
    let capabilities = capabilities_from(&fast(), 32).unwrap();
    assert_eq!(capabilities.channels.len(), 32);
    let tops: Vec<(u32, f64)> =
        capabilities.limits.iter().map(|limit| (limit.max_channels, limit.max_rate_hz)).collect();
    assert_eq!(tops, [(4, 1e9), (8, 500e6), (16, 250e6), (32, 125e6)]);
    assert_eq!(capabilities.rates_hz[..5], [1e9, 500e6, 250e6, 200e6, 125e6]);
    assert!(capabilities.rates_hz.contains(&100e6) && capabilities.rates_hz.contains(&1e3));

    // the engine's own check, by the count of channels enabled: any N, so the count is what counts
    let ok = |channels: &[u32], rate: f64| capabilities.check(&config(channels, rate));
    assert!(ok(&[0, 1, 2, 3], 1e9).is_ok());
    assert!(ok(&[7, 20, 31, 12], 1e9).is_ok(), "any four inputs");
    assert!(ok(&[0, 1, 2, 3, 4], 1e9).is_err());
    assert!(ok(&[0, 1, 2, 3, 4], 500e6).is_ok());
    assert!(ok(&(0..16).collect::<Vec<_>>(), 250e6).is_ok());
    assert!(ok(&(0..17).collect::<Vec<_>>(), 250e6).is_err());
    assert!(ok(&(0..32).collect::<Vec<_>>(), 125e6).is_ok());
    let error = ok(&(0..32).collect::<Vec<_>>(), 200e6).unwrap_err();
    assert!(error.0.contains("125 MS/s"), "{error}");
    assert!(ok(&[0], 3e6).is_err(), "not a whole number of nanoseconds");
}

#[test]
fn a_design_of_fewer_inputs_offers_those_and_a_slower_base_its_own_rates() {
    let sixteen = Report {
        inputs: 16,
        modes: vec![Mode { lanes: 16, needs_memory: false, least_divide: 10, only_top: false, folds: false }],
        base_rate_hz: 1_000_000_000,
        ..fast()
    };
    let capabilities = capabilities_from(&sixteen, 32).unwrap();
    assert_eq!(capabilities.channels, (0..16).collect::<Vec<u32>>(), "no more than the design has");
    assert_eq!(capabilities.limits.len(), 1);
    assert_eq!(capabilities.limits[0].max_rate_hz, 100e6);
    assert_eq!(capabilities.rates_hz[0], 100e6);
    // the analyser with fewer inputs than the design reports
    assert_eq!(capabilities_from(&fast(), 16).unwrap().channels.len(), 16);

    let old_clock = Report { base_rate_hz: 100_000_000, most_divide: 1000, ..sixteen };
    let capabilities = capabilities_from(&old_clock, 16).unwrap();
    assert_eq!(capabilities.rates_hz[0], 10e6, "100 MHz over at least 10");
    assert!(!capabilities.rates_hz.contains(&1e3) || old_clock.most_divide >= 100_000);
    assert!(capabilities.rates_hz.iter().all(|&rate| 100e6 / rate <= 1000.0));
}

#[test]
fn with_no_calibrated_memory_the_modes_that_need_it_are_not_offered() {
    for memory in [Some(Memory { present: true, calibrated: false, mebibytes: 512 }), None] {
        let report = Report { memory, ..fast() };
        let capabilities = capabilities_from(&report, 32).unwrap();
        assert_eq!(capabilities.limits.len(), 1);
        assert_eq!((capabilities.limits[0].max_channels, capabilities.limits[0].max_rate_hz), (32, 125e6));
        assert_eq!(capabilities.rates_hz[0], 125e6, "nothing above what the plain stream carries");
        assert!(capabilities.check(&config(&[0, 1, 2, 3], 500e6)).is_err());
        assert!(capabilities.check(&config(&[0, 1, 2, 3], 125e6)).is_ok());
    }
}

#[test]
fn a_report_that_offers_nothing_leaves_the_fixed_capabilities() {
    let nothing = Report {
        memory: None,
        modes: vec![Mode { lanes: 4, needs_memory: true, least_divide: 1, only_top: false, folds: false }],
        ..fast()
    };
    assert!(nothing.offered().is_empty());
    assert!(capabilities_from(&nothing, 32).is_none());
    // a divider that allows none of the standard rates
    let strange = Report {
        base_rate_hz: 7,
        most_divide: 1,
        modes: vec![Mode { lanes: 32, needs_memory: false, least_divide: 1, only_top: false, folds: false }],
        ..fast()
    };
    assert!(capabilities_from(&strange, 32).is_none());
}

#[test]
fn any_n_inputs_take_the_narrowest_width_and_say_which_input_each_lane_is() {
    let plan = plan(&[31, 3, 20, 0], 1e9, Some(&fast())).unwrap();
    assert_eq!((plan.width, plan.divide), (Width::W4, 1));
    assert_eq!(plan.map.as_ref().unwrap().inputs(), [0, 3, 20, 31], "lanes in the order of the inputs");
    assert_eq!(
        [plan.lane_of(0), plan.lane_of(3), plan.lane_of(20), plan.lane_of(31)],
        [Some(0), Some(1), Some(2), Some(3)]
    );
    assert_eq!(plan.lane_of(1), None);

    // the first four need no map, and the start is as before
    let first = plan_of(&[2, 0, 3, 1]);
    assert_eq!((first.width, first.map.clone()), (Width::W4, None));

    // fewer than the width holds: the lanes left read the lowest inputs not asked for
    let three = plan_of(&[5, 9, 30]);
    assert_eq!(three.width, Width::W4);
    assert_eq!(three.map.unwrap().inputs(), [5, 9, 30, 0]);
    let six = plan_at(&[0, 1, 2, 3, 4, 20], 500e6);
    assert_eq!(six.width, Width::W8);
    assert_eq!(six.map.unwrap().inputs(), [0, 1, 2, 3, 4, 20, 5, 6]);

    // 16 channels at 250 MS/s, 17 at 125
    let sixteen = plan_at(&(8..24).collect::<Vec<_>>(), 250e6);
    assert_eq!((sixteen.width, sixteen.divide), (Width::W16, 4));
    assert_eq!(sixteen.map.unwrap().inputs()[..2], [8, 9]);
    let seventeen = plan_at(&(0..17).collect::<Vec<_>>(), 125e6);
    assert_eq!((seventeen.width, seventeen.divide, seventeen.map.clone()), (Width::W32, 8, None));
    assert_eq!(seventeen.lane_of(16), Some(16), "32 lanes are the inputs as they are");

    // 200 MS/s is 1000/5
    assert_eq!(plan_at(&[0, 1, 2, 3, 4, 5, 6, 7, 8], 200e6).divide, 5);
}

fn plan_at(channels: &[u32], rate: f64) -> Plan {
    plan(channels, rate, Some(&fast())).unwrap()
}

fn plan_of(channels: &[u32]) -> Plan {
    plan_at(channels, 1e9)
}

#[test]
fn what_a_design_cannot_do_is_refused_in_words_that_say_what_to_change() {
    let error = plan(&[0, 1, 2, 3, 4], 1e9, Some(&fast())).unwrap_err();
    assert!(error.0.contains("8-channel mode") && error.0.contains("500"), "{error}");
    let error = plan(&[0], 3e6, Some(&fast())).unwrap_err();
    assert!(error.0.contains("offered sample rates"), "{error}");
    let error = plan(&[], 1e6, Some(&fast())).unwrap_err();
    assert!(error.0.contains("Enable at least one"), "{error}");
    // a width above the widest offered
    let sixteen_only = Report {
        modes: vec![Mode { lanes: 16, needs_memory: false, least_divide: 4, only_top: false, folds: false }],
        inputs: 32,
        ..fast()
    };
    let error = plan(&(0..17).collect::<Vec<_>>(), 100e6, Some(&sixteen_only)).unwrap_err();
    assert!(error.0.contains("17 channels") && error.0.contains("Enable fewer"), "{error}");
}

#[test]
fn a_design_that_offers_only_the_first_inputs_is_asked_for_the_width_of_the_highest() {
    let first_only = Report { any_inputs: false, ..fast() };
    let found = plan(&[0, 6], 500e6, Some(&first_only)).unwrap();
    assert_eq!((found.width, found.map.clone()), (Width::W8, None), "inputs 0 to 7 are the lanes");
    assert_eq!(found.lane_of(6), Some(6));
    // {0, 20} is two channels and needs 32 lanes: one more than the count says
    let error = plan(&[0, 20], 500e6, Some(&first_only)).unwrap_err();
    assert!(
        error.0.contains("channel 20") && error.0.contains("first inputs") && error.0.contains("125"),
        "{error}"
    );
    let found = plan(&[0, 20], 125e6, Some(&first_only)).unwrap();
    assert_eq!(found.width, Width::W32);
}

#[test]
fn a_design_that_did_not_report_keeps_the_first_inputs_and_the_100_mhz_clock() {
    let found = plan(&[0, 9], 25e6, None).unwrap();
    assert_eq!((found.width, found.divide, found.map.clone()), (Width::W16, 4, None));
    assert_eq!(found.lane_of(9), Some(9));
    assert_eq!(
        plan(&[0, 3], 100e6, None).unwrap().width,
        Width::W8,
        "never the 4-channel code: an old design would not know it"
    );
    assert!(plan(&[0], 200e6, None).is_err());
    assert!(plan(&[0], 3e6, None).is_err());
}

fn trigger_on(channel: u32, kind: TriggerKind) -> Trigger {
    Trigger {
        levels: vec![TriggerLevel {
            conditions: vec![TriggerCondition { channel, kind }],
            count: 1,
            continuous: false,
        }],
        position_percent: Some(10.0),
    }
}

#[test]
fn a_trigger_names_lanes_and_one_on_an_input_not_read_is_refused() {
    let found = plan_of(&[31, 3, 20, 0]);
    let trigger = crate::capture::design_trigger_on(
        &trigger_on(20, TriggerKind::Rising),
        100_u64 as Sample,
        |channel| found.lane_of(channel),
    )
    .unwrap();
    assert_eq!((trigger.mask, trigger.value, trigger.edge, trigger.before), (1 << 2, 1 << 2, 1 << 2, 10));
    let error = crate::capture::design_trigger_on(&trigger_on(5, TriggerKind::High), 100, |channel| {
        found.lane_of(channel)
    })
    .unwrap_err();
    assert!(error.0.contains("input 5") && error.0.contains("enable that channel"), "{error}");
    let error = crate::capture::design_trigger_on(&trigger_on(40, TriggerKind::High), 100, |channel| {
        found.lane_of(channel)
    })
    .unwrap_err();
    assert!(error.0.contains("no input 40"), "{error}");
}

#[test]
fn the_fast_builds_report_one_rate_a_width_and_the_driver_asks_only_those() {
    // the fast design up to its version 0.1.0: each width at its top rate only
    let mut report = logica_fnirsi_dla_protocol::design::fast(false, true);
    report.most_divide = 16;
    for mode in &mut report.modes {
        mode.only_top = true;
    }
    let capabilities = capabilities_from(&report, 32).unwrap();
    let tops: Vec<(u32, f64)> =
        capabilities.limits.iter().map(|limit| (limit.max_channels, limit.max_rate_hz)).collect();
    // 2 channels or 1 at the base rate, folded, then the four tops
    assert_eq!(tops, [(2, 1e9), (4, 500e6), (8, 250e6), (16, 125e6), (32, 62.5e6)]);
    // the four tops and the folded rate, nothing else
    assert_eq!(capabilities.rates_hz, [1e9, 500e6, 250e6, 125e6, 62.5e6]);
    let all: Vec<u32> = (0..32).collect();
    let plan32 = plan(&all, 62.5e6, Some(&report)).unwrap();
    assert_eq!((plan32.width, plan32.divide, plan32.map), (Width::W32, 16, None));

    for (channels, rate, lanes, divide) in
        [(3u32, 500e6, 4, 2), (3, 250e6, 8, 4), (8, 250e6, 8, 4), (12, 125e6, 16, 8)]
    {
        let chosen: Vec<u32> = (0..channels).map(|channel| channel * 2).collect();
        let plan = plan(&chosen, rate, Some(&report)).unwrap();
        assert_eq!((plan.width.bits(), plan.divide), (lanes, divide), "{channels} at {rate}");
    }
    // 3 channels at 250 MS/s: the 4-lane mode samples at 500 only, so the 8-lane mode takes it
    let error = plan(&[0, 1, 2, 3, 4], 100e6, Some(&report)).unwrap_err();
    assert!(error.0.contains("250 MS/s or 125 MS/s"), "{error}");
    let error = plan(&[0, 1, 2, 3, 4], 500e6, Some(&report)).unwrap_err();
    assert!(error.0.contains("at most 250 MS/s"), "{error}");
}

#[test]
fn the_fast_builds_that_divide_offer_every_width_down_to_one_megasample() {
    // the fast design's version 0.2.0: every width divided, nothing packed
    let report = Report { packs: Vec::new(), ..logica_fnirsi_dla_protocol::design::fast(false, true) };
    let capabilities = capabilities_from(&report, 32).unwrap();
    let tops: Vec<(u32, f64)> =
        capabilities.limits.iter().map(|limit| (limit.max_channels, limit.max_rate_hz)).collect();
    // 2 channels or 1 at the base rate, folded, then the four tops
    assert_eq!(tops, [(2, 1e9), (4, 500e6), (8, 250e6), (16, 125e6), (32, 62.5e6)]);
    // the folded 1 GS/s, then the rates a whole number of nanoseconds from 500 MS/s to 1 MS/s,
    // and nothing under 1 MS/s
    assert_eq!(
        capabilities.rates_hz,
        [1e9, 500e6, 250e6, 200e6, 125e6, 100e6, 62.5e6, 50e6, 40e6, 25e6, 20e6, 10e6, 5e6, 4e6, 2e6, 1e6]
    );
    // 1 and 2 channels fold at 1 GS/s only; under it they take the 4-lane width as it is
    let folded = plan(&[3, 9], 1e9, Some(&report)).unwrap();
    assert_eq!((folded.width, folded.divide, folded.times), (Width::W4, 1, 2));
    for (channels, rate, divide) in [(vec![3, 9], 500e6, 2), (vec![7], 200e6, 5), (vec![0, 31], 1e6, 1_000)] {
        let plan = plan(&channels, rate, Some(&report)).unwrap();
        assert_eq!((plan.width, plan.divide, plan.times), (Width::W4, divide, 1), "{channels:?} at {rate}");
    }
    // each rate on the narrowest width that holds the channels, with its divide
    for (channels, rate, lanes, divide) in [
        (3u32, 250e6, 4, 4),
        (3, 200e6, 4, 5),
        (4, 1e6, 4, 1_000),
        (8, 200e6, 8, 5),
        (6, 100e6, 8, 10),
        (8, 1e6, 8, 1_000),
        (12, 100e6, 16, 10),
        (16, 50e6, 16, 20),
        (16, 1e6, 16, 1_000),
        (32, 50e6, 32, 20),
        (17, 10e6, 32, 100),
        (32, 1e6, 32, 1_000),
    ] {
        let chosen: Vec<u32> = (0..channels).map(|channel| (channel * 7) % 32).collect();
        let plan = plan(&chosen, rate, Some(&report)).unwrap();
        assert_eq!((plan.width.bits(), plan.divide), (lanes, divide), "{channels} at {rate}");
    }
    // over a width's top: the width says its most; under 1 MS/s: the rates offered
    let all: Vec<u32> = (0..32).collect();
    let error = plan(&all, 100e6, Some(&report)).unwrap_err();
    assert!(error.0.contains("at most 62.5 MS/s"), "{error}");
    let error = plan(&[0, 1, 2, 3, 4], 500e6, Some(&report)).unwrap_err();
    assert!(error.0.contains("at most 250 MS/s"), "{error}");
    let error = plan(&[0], 500e3, Some(&report)).unwrap_err();
    assert!(error.0.contains("1 MS/s at the slowest"), "{error}");
    let error = plan(&[0], 3e6, Some(&report)).unwrap_err();
    assert!(error.0.contains("whole number"), "{error}");
}

#[test]
fn every_rate_of_the_stock_analyser_is_offered() {
    let report = logica_fnirsi_dla_protocol::design::fast(false, true);
    let capabilities = capabilities_from(&report, 32).unwrap();
    for rate in crate::setup::RATES_HZ {
        let rate = f64::from(rate);
        assert!(capabilities.rates_hz.contains(&rate), "{rate}");
        // 1 and 2 channels take every one; 1 GS/s folded
        assert!(capabilities.check(&config(&[0, 1], rate)).is_ok(), "{rate}");
        assert!(plan(&[0, 1], rate, Some(&report)).is_ok(), "{rate}");
    }
    let all: Vec<u32> = (0..32).collect();
    for (rate, divide) in [(40e6, 25), (4e6, 250)] {
        assert!(capabilities.check(&config(&all, rate)).is_ok(), "{rate}");
        assert_eq!(plan(&all, rate, Some(&report)).unwrap().divide, divide);
    }
    // 40 MS/s is no whole number of the 100 MHz clocks of a design without a report
    assert!(plan(&[0], 40e6, None).is_err());
    assert_eq!(plan(&[0], 4e6, None).unwrap().divide, 25);
}

#[test]
fn a_trigger_is_offered_only_where_the_design_reports_a_window() {
    for (window_words, levels) in [(Some(4_096), 1), (Some(0), 0), (None, 0)] {
        let report = Report { window_words, ..fast() };
        let capabilities = capabilities_from(&report, 32).unwrap();
        assert_eq!(capabilities.trigger_levels, levels, "{window_words:?}");
        let mut with = config(&[0, 1, 2, 3], 500e6);
        with.trigger = Some(trigger_on(0, TriggerKind::Rising));
        assert_eq!(capabilities.check(&with).is_ok(), levels == 1, "{window_words:?}");
        let found = plan(&with.channels, with.sample_rate_hz, Some(&report)).unwrap();
        assert_eq!(found.trigger(&trigger_on(0, TriggerKind::Rising), 100).is_ok(), levels == 1);
    }
    // the fast design's own report has no window
    let report = logica_fnirsi_dla_protocol::design::fast(false, true);
    assert_eq!(capabilities_from(&report, 32).unwrap().trigger_levels, 0);
    // a design that did not report keeps its one level
    let found = plan(&[0], 1e6, None).unwrap();
    assert!(found.trigger(&trigger_on(0, TriggerKind::Rising), 100).is_ok());
}

#[test]
fn a_folded_capture_of_a_design_without_a_window_is_refused_for_having_no_trigger() {
    let report = logica_fnirsi_dla_protocol::design::fast(false, true);
    let folded = plan(&[0, 1], 1e9, Some(&report)).unwrap();
    assert_eq!(folded.times, 2);
    let error = folded.trigger(&trigger_on(0, TriggerKind::Rising), 100).unwrap_err();
    assert!(error.0.contains("no hardware trigger"), "{error}");
}

#[test]
fn the_fast_design_offers_its_rates_that_pack_and_marks_a_plan_above_the_plain_top() {
    let report = logica_fnirsi_dla_protocol::design::fast(false, true);
    let capabilities = capabilities_from(&report, 32).unwrap();
    let tops: Vec<(u32, f64)> =
        capabilities.limits.iter().map(|limit| (limit.max_channels, limit.max_rate_hz)).collect();
    // 1 and 2 channels fold at 1 GS/s; packed, 4 at 1 GS/s, 8 at 500 MS/s, 16 at 250, 32 at 125
    assert_eq!(tops, [(2, 1e9), (4, 1e9), (8, 500e6), (16, 250e6), (32, 125e6)]);
    assert!(capabilities.rates_hz.contains(&1e9) && capabilities.rates_hz.contains(&100e6));

    let at = |channels: u32, rate: f64| plan(&(0..channels).collect::<Vec<_>>(), rate, Some(&report));
    for (channels, rate, width, divide) in [
        (4, 1e9, Width::W4, 1),
        (8, 500e6, Width::W8, 2),
        (16, 250e6, Width::W16, 4),
        (32, 125e6, Width::W32, 8),
    ] {
        let found = at(channels, rate).unwrap();
        assert_eq!(
            (found.width, found.divide, found.times, found.packs),
            (width, divide, 1, true),
            "{channels}"
        );
    }
    // 32 channels at 100 MS/s pack too; at 62.5 MS/s and below they are plain
    assert!(at(32, 100e6).unwrap().packs);
    assert!(!at(32, 62.5e6).unwrap().packs);
    assert!(!at(16, 125e6).unwrap().packs && !at(4, 500e6).unwrap().packs);
    // 1 and 2 channels at 1 GS/s still fold (gap-free for any signal) rather than pack
    let one = at(1, 1e9).unwrap();
    assert_eq!((one.times, one.packs), (4, false));
    // above the packed top: refused in words that say so
    let error = at(32, 200e6).unwrap_err();
    assert!(error.0.contains("125 MS/s") && error.0.contains("packs"), "{error}");

    // without the calibrated memory nothing packs: the plain tops stand
    let uncalibrated = logica_fnirsi_dla_protocol::design::fast(false, false);
    let error = plan(&(0..32).collect::<Vec<_>>(), 125e6, Some(&uncalibrated)).unwrap_err();
    assert!(error.0.contains("62.5 MS/s"), "{error}");
    let report_old = Report { packs: Vec::new(), ..report.clone() };
    let error = plan(&(0..16).collect::<Vec<_>>(), 250e6, Some(&report_old)).unwrap_err();
    assert!(error.0.contains("125 MS/s") && !error.0.contains("packs"), "{error}");
}

#[test]
fn a_release_build_offers_the_stock_analysers_rates_and_no_more() {
    let report = logica_fnirsi_dla_protocol::design::fast_release(false, true);
    let capabilities = capabilities_from(&report, 32).unwrap();
    let mut rates: Vec<f64> = crate::setup::RATES_HZ.iter().map(|&rate| f64::from(rate)).collect();
    rates.reverse();
    assert_eq!(capabilities.rates_hz, rates);
    assert_eq!(capabilities.trigger_levels, 16);
    let tops: Vec<(u32, f64)> =
        capabilities.limits.iter().map(|limit| (limit.max_channels, limit.max_rate_hz)).collect();
    assert_eq!(tops, [(2, 1e9), (4, 500e6), (8, 250e6), (16, 125e6), (32, 50e6)]);

    // every count of channels takes every stock rate up to its top, and nothing above it
    for count in 1..=32 {
        let channels: Vec<u32> = (0..count).collect();
        let top = tops.iter().find(|&&(most, _)| count <= most).unwrap().1;
        for &rate in &rates {
            let allowed = capabilities.check(&config(&channels, rate));
            assert_eq!(allowed.is_ok(), rate <= top, "{count} channels at {rate}");
            if rate <= top {
                assert!(!plan(&channels, rate, Some(&report)).unwrap().packs);
            }
        }
        let error = capabilities.check(&config(&channels, 62.5e6)).unwrap_err();
        assert!(error.0.contains("62.5 MS/s is not a rate this device offers"), "{error}");
    }
    let all: Vec<u32> = (0..32).collect();
    let error = capabilities.check(&config(&all, 100e6)).unwrap_err();
    assert_eq!(
        error.0,
        "100 MS/s is not available with 32 channels; the maximum is 50 MS/s. Use 16 channels or fewer \
         for that rate, or lower the rate."
    );
}

#[test]
fn the_released_designs_offer_the_faster_rates_and_mark_their_plans() {
    use logica_fnirsi_dla_protocol::design::{fast_dla16, fast_needed};
    for (report, inputs) in [(fast_needed(false, true), 32u32), (fast_dla16(false, true), 16)] {
        let capabilities = capabilities_from(&report, inputs).unwrap();
        // the stock analyser's rates and no others, so 32 channels go from 50 to 100 and 125 MS/s
        assert_eq!(capabilities.rates_hz.len(), 15);
        assert!(!capabilities.rates_hz.contains(&62.5e6));
        let tops: Vec<(u32, f64)> =
            capabilities.limits.iter().map(|limit| (limit.max_channels, limit.max_rate_hz)).collect();
        let want = [(2, 1e9), (4, 1e9), (8, 500e6), (16, 250e6), (32, 125e6)];
        assert_eq!(tops, want[..if inputs == 32 { 5 } else { 4 }]);
        for count in 1..=inputs {
            let channels: Vec<u32> = (0..count).collect();
            // up to here every signal is gap-free, as with the release before
            let plain = match count {
                1 | 2 => 1e9,
                3 | 4 => 500e6,
                5..=8 => 250e6,
                9..=16 => 125e6,
                _ => 50e6,
            };
            for &rate in &capabilities.rates_hz {
                match plan(&channels, rate, Some(&report)) {
                    Ok(plan) => assert_eq!(plan.packs, rate > plain, "{count} channels at {rate}"),
                    Err(error) => assert!(rate > 2.0 * plain, "{count} channels at {rate}: {error}"),
                }
            }
        }
    }
    // with a memory that failed its trial: what the release before offers
    let report = fast_needed(false, false);
    let tops: Vec<f64> =
        capabilities_from(&report, 32).unwrap().limits.iter().map(|limit| limit.max_rate_hz).collect();
    assert_eq!(tops, [1e9, 500e6, 250e6, 125e6, 50e6]);
}

#[test]
fn a_report_that_lists_rates_narrows_the_drivers_list() {
    let only = |rates_offered| Report { rates_offered, ..fast() };
    // bits 0 and 14: 1 MS/s and 1 GS/s
    let capabilities = capabilities_from(&only(Some(1 | 1 << 14)), 32).unwrap();
    assert_eq!(capabilities.rates_hz, [1e9, 1e6]);
    // a list no width of this design can sample leaves the fixed capabilities
    let slow = Report { most_divide: 1, ..only(Some(1)) };
    assert!(capabilities_from(&slow, 32).is_none());
}
