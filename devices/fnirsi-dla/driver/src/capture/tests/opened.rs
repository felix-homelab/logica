//! An analyser as the adapter opens it: firmware that can asks the design for its report, and
//! what the analyser then offers, with and without a report it can read.

use super::*;

/// The analyser as the adapter opens it: firmware that can asks the design for its report.
fn opened(bench: &mut Bench) -> OurAnalyser<&mut Bench> {
    let mut device = OurAnalyser::opened(Firmware::identify(bench).unwrap(), dla_info());
    device.pause = |_| {};
    device
}

#[test]
fn an_analyser_opened_offers_what_its_design_reports() {
    let mut bench = Bench::new(MODEL_DLA32, &[]);
    bench.fake.chip.report = Some(crate::ours::tests::design::fast_report().encode().unwrap());
    let device = opened(&mut bench);
    let limits = &device.capabilities().limits;
    assert_eq!((limits[0].max_channels, limits[0].max_rate_hz), (4, 1e9), "1 GS/s on 4 channels");
    assert_eq!(limits.last().map(|limit| limit.max_rate_hz), Some(125e6));
    drop(device);
    assert_eq!(
        bench.fake.chip.sent,
        [(fpga_wire::DESCRIBE, vec![0]), (fpga_wire::DESCRIBE, vec![0])],
        "asked until two agree"
    );
    assert_eq!(bench.fake.chip.link, None, "the block is off until a capture");
}

#[test]
fn an_analyser_opened_with_the_other_models_design_says_so() {
    use logica_dla_firmware::identity::MODEL_DLA16;
    for (analyser, made_for, right) in [
        (MODEL_DLA32, None, true),
        (MODEL_DLA32, Some(MODEL_DLA32), true),
        (MODEL_DLA32, Some(MODEL_DLA16), false),
        (MODEL_DLA16, Some(MODEL_DLA16), true),
        (MODEL_DLA16, None, false),
    ] {
        let mut report = crate::ours::tests::design::fast_report();
        report.features.model = made_for;
        let mut bench = Bench::new(analyser, &[]);
        bench.fake.chip.report = Some(report.encode().unwrap());
        let why = opened(&mut bench).design_is_for_another_model();
        assert_eq!(why.is_none(), right, "{analyser:#x} {made_for:x?}: {why:?}");
    }
}

#[test]
fn an_analyser_opened_keeps_the_fixed_capabilities_without_a_report_it_can_read() {
    // firmware from before it could ask (#227): not asked at all
    let mut bench = Bench::new(MODEL_DLA32, &[]);
    bench.fake.chip.report = Some(crate::ours::tests::design::fast_report().encode().unwrap());
    bench.fake.installed = true;
    let device = opened(&mut bench);
    assert_eq!(device.capabilities().limits.len(), 1);
    assert_eq!(device.capabilities().limits[0].max_rate_hz, 100e6);
    drop(device);
    assert!(bench.fake.chip.sent.is_empty(), "nothing was sent to the design");

    // a design from before the report: asked, silent, said with the first capture
    let mut blocks = Vec::new();
    let mut encoder = Encoder::new(Width::W8);
    for index in 0..2_000u64 {
        encoder.push(u32::from(index % 2 == 1), &mut |block| blocks.push(*block));
    }
    encoder.finish(&mut |block| blocks.push(*block));
    let mut bench = Bench::new(MODEL_DLA32, &blocks);
    let mut sink = Recorder::default();
    {
        let mut device = opened(&mut bench);
        assert_eq!(device.capabilities().limits[0].max_rate_hz, 100e6);
        device.configure(&stream_config(vec![0], 1e6, 1_000)).unwrap();
        device.run(&mut sink, &StopSignal::new()).unwrap();
    }
    assert!(sink.notes.iter().any(|note| note.contains("did not report itself")), "{:?}", sink.notes);

    // a report that cannot be read: the fixed capabilities, and the first capture says why
    let mut words = crate::ours::tests::design::fast_report().encode().unwrap();
    words[0] = words[0] & !0xFF00 | 2 << 8;
    let mut bench = Bench::new(MODEL_DLA32, &blocks);
    bench.fake.chip.report = Some(words);
    let mut sink = Recorder::default();
    {
        let mut device = opened(&mut bench);
        assert_eq!(device.capabilities().limits[0].max_rate_hz, 100e6);
        device.configure(&stream_config(vec![0], 1e6, 1_000)).unwrap();
        device.run(&mut sink, &StopSignal::new()).unwrap();
        let mut again = Recorder::default();
        let _ = device.run(&mut again, &StopSignal::new());
        assert!(!again.notes.iter().any(|note| note.contains("report")), "said once");
    }
    let said = sink.notes.iter().find(|note| note.contains("report")).expect("a note on the report");
    assert!(said.contains("layout 2") && said.contains("Update Logica"), "{said}");
}

/// What a block of an earlier capture looks like to a reader of the design's answer.
const OLD_BLOCK: [u32; 14] = [0x504C_0001; 14];

fn fast_words() -> Vec<u32> {
    crate::ours::tests::design::fast_report().encode().unwrap()
}

fn triggered(rate: f64) -> CaptureConfig {
    let mut config = stream_config(vec![0], rate, 1_000);
    config.trigger = Some(level(&[(0, TriggerKind::High)]));
    config
}

#[test]
fn old_answers_before_the_report_are_passed_over() {
    // a block of a capture, and the report of a design loaded before
    let earlier = logica_fnirsi_dla_protocol::design::fast_release(false, true).encode().unwrap();
    for old in [OLD_BLOCK.to_vec(), earlier] {
        let mut bench = Bench::new(MODEL_DLA32, &[]);
        bench.fake.chip.report = Some(fast_words());
        bench.fake.chip.old = [Some(old)].into();
        let device = opened(&mut bench);
        assert_eq!(device.capabilities().limits[0].max_rate_hz, 1e9);
        assert_eq!(
            device.capabilities().trigger_levels,
            1,
            "the report of this design, not an old one of 16"
        );
    }
}

#[test]
fn without_a_report_no_capture_waits_for_a_trigger_and_it_says_why() {
    // only old answers, and no answer at all
    for silent in [false, true] {
        let mut bench = Bench::new(MODEL_DLA32, &[]);
        if !silent {
            bench.fake.chip.report = Some(fast_words());
            bench.fake.chip.old = vec![Some(OLD_BLOCK.to_vec()); 100].into();
        }
        {
            let mut device = opened(&mut bench);
            assert_eq!(device.capabilities().limits[0].max_rate_hz, 100e6);
            let error = device.configure(&triggered(1e6)).unwrap_err();
            assert!(error.0.contains("did not report itself"), "{}", error.0);
            assert!(error.0.contains("remove the trigger"), "{}", error.0);
            device.configure(&stream_config(vec![0], 1e6, 1_000)).expect("without a trigger");
        }
        let sent = &bench.fake.chip.sent;
        assert_eq!(sent.len(), 4, "asked a limited number of times");
        assert!(sent.iter().all(|(user, _)| *user == fpga_wire::DESCRIBE));
    }
    // firmware that cannot ask leaves the trigger of the designs from before the report
    let mut bench = Bench::new(MODEL_DLA32, &[]);
    bench.fake.installed = true;
    opened(&mut bench).configure(&triggered(1e6)).unwrap();
}
