//! An analyser as the adapter opens it: firmware that can asks the design for its report, and
//! what the analyser then offers, with and without a report it can read.

use super::*;

/// The analyser as the adapter opens it: firmware that can asks the design for its report.
fn opened(bench: &mut Bench) -> OurAnalyser<&mut Bench> {
    OurAnalyser::opened(Firmware::identify(bench).unwrap(), dla_info())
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
    assert_eq!(bench.fake.chip.sent, [(fpga_wire::DESCRIBE, vec![0])]);
    assert_eq!(bench.fake.chip.link, None, "the block is off until a capture");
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

    // a design from before the report: asked, silent, and nothing said of it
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
    assert!(!sink.notes.iter().any(|note| note.contains("report")), "{:?}", sink.notes);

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
