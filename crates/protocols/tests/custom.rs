//! Custom JSON protocols (Signal Detective's `tests/custom.test.ts`, without the Learn-tab
//! fingerprint checks).

mod common;

use std::sync::Arc;

use common::*;
use logica_protocols::custom::{self, CustomConfig, TEMPLATE_JSON};
use logica_protocols::protocol::{Origin, Protocol};
use logica_protocols::pulsecode::PulseCodeConfig;
use logica_protocols::synth::*;
use logica_protocols::types::*;
use serde_json::{Value, json};

fn built_in_ids() -> Vec<String> {
    registry().all().iter().map(|p| p.id().to_string()).collect()
}

fn validate(v: &Value) -> Result<CustomConfig, Vec<String>> {
    let ids = built_in_ids();
    let ids: Vec<&str> = ids.iter().map(String::as_str).collect();
    custom::validate(v, &ids)
}

fn template() -> Value {
    serde_json::from_str(TEMPLATE_JSON).unwrap()
}

fn compile(v: &Value) -> Arc<dyn Protocol> {
    let cfg = custom::validate(v, &[]).unwrap();
    let lookup = |id: &str| registry().get(id).cloned();
    custom::compile(cfg, &lookup, Origin::Custom).unwrap()
}

#[test]
fn accepts_the_template_and_the_dmx512_preset() {
    assert!(validate(&template()).is_ok());
    let mut dmx: Value =
        serde_json::from_str(custom::BUILT_IN_JSON.iter().find(|(k, _)| *k == "dmx512").unwrap().1).unwrap();
    dmx["id"] = json!("my-dmx");
    assert!(validate(&dmx).is_ok());
}

#[test]
fn rejects_non_objects() {
    assert_eq!(validate(&json!("hello")).unwrap_err(), ["The config must be a JSON object."]);
    assert!(validate(&json!([1, 2])).is_err());
    assert!(custom::parse("{ not json", &[]).unwrap_err()[0].starts_with("The text is not valid JSON"));
}

#[test]
fn reports_every_problem_with_a_path() {
    let bad = json!({
        "family": "pulse-code", "id": "Bad ID", "name": "", "idle": "middle", "bitOrder": "msb",
        "frames": [{ "name": "x", "preamble": [{ "level": "low", "minUs": 10, "maxUs": 5 }],
                     "bit": { "first": "low", "encoding": "third", "zero": [1], "one": [1, 2], "other": [1, 2] } }],
        "info": { "what": "x", "confirm": "x", "decoderTips": "x" }
    });
    let errors = validate(&bad).unwrap_err();
    for e in [
        "config.name must be a non-empty text.",
        "config.id may only use lowercase letters, digits and \"-\".",
        "config.info.lookalikes must be a non-empty text.",
        "config.idle must be one of: \"high\", \"low\".",
        "config.frames[0].preamble[0]: minUs is larger than maxUs.",
        "config.frames[0].bit.encoding must be one of: \"first\", \"second\".",
        "config.frames[0].bit.zero must be [min, max] in microseconds, with min <= max and max above 0.",
        "config.frames[0].bits must be { \"min\": n, \"max\": n } when bit is given.",
    ] {
        assert!(errors.iter().any(|x| x == e), "missing: {e}\nin {errors:#?}");
    }
}

#[test]
fn refuses_to_shadow_a_built_in_id() {
    let mut t = template();
    t["id"] = json!("uart");
    assert!(validate(&t).unwrap_err().contains(
        &"config.id \"uart\" is already used by a built-in protocol. Pick another id.".to_string()
    ));
}

#[test]
fn learn_tab_fields_are_accepted_and_ignored() {
    let mut t = template();
    t["info"]["fingerprint"] = json!({ "match": { "idle": ["high"] }, "hard": [] });
    t["info"]["sketch"] = json!({ "lanes": [] });
    assert!(validate(&t).is_ok());
}

#[test]
fn a_preset_needs_a_known_base() {
    let mut dmx: Value =
        serde_json::from_str(custom::BUILT_IN_JSON.iter().find(|(k, _)| *k == "dmx512").unwrap().1).unwrap();
    dmx["id"] = json!("x");
    dmx["base"] = json!("not-a-protocol");
    let cfg = custom::validate(&dmx, &[]).unwrap();
    let e = custom::compile(cfg, &|id| registry().get(id).cloned(), Origin::Custom).err().unwrap();
    assert_eq!(
        e,
        "The preset \"DMX512 lighting\" is based on \"not-a-protocol\", which is not a known protocol."
    );
}

fn sensor() -> PulseCodeConfig {
    match custom::validate(&template(), &[]).unwrap() {
        CustomConfig::PulseCode(c) => c,
        CustomConfig::Preset(_) => unreachable!(),
    }
}

fn sensor_capture(
    cfg: &PulseCodeConfig,
    bits: &[u8],
    twice: bool,
    index: u32,
) -> logica_protocols::synth::GenCapture {
    let mut l = Lane::high(1e6);
    pulse_code_send(&mut l, 0.002, cfg, 0, bits);
    if twice {
        pulse_code_send(&mut l, 0.01, cfg, 0, bits);
    }
    make_capture("t", 1e6, 0.02, vec![(index, "S", l)])
}

#[test]
fn a_custom_pulse_code_protocol_is_detected_and_decoded_once_registered() {
    let bits = [1, 0, 1, 0, 0, 1, 0, 1, 1, 1, 1, 1, 0, 0, 0, 0]; // 0xA5F0
    let g = sensor_capture(&sensor(), &bits, true, 2);
    let reg = logica_protocols::registry_with(vec![compile(&template())]);
    let store = g.store().unwrap();
    let a = logica_protocols::analyse::analyse_capture(&store, &g.meta(), &reg).unwrap();
    let d = a.buses[0].chosen[0].clone();
    assert_eq!(d.protocol_id, "my-sensor");
    for b in [
        logica_protocols::analyse::Batching::Whole,
        logica_protocols::analyse::Batching::Edges(1),
        logica_protocols::analyse::Batching::WithSnapshots(3),
    ] {
        let r = logica_protocols::analyse::decode_store(
            &reg,
            &store,
            &g.meta(),
            &d.protocol_id,
            &d.roles,
            &d.settings,
            b,
        )
        .unwrap();
        assert_eq!(
            r.packets.iter().map(|p| p.streams[0].bytes.clone()).collect::<Vec<_>>(),
            [vec![0xa5, 0xf0], vec![0xa5, 0xf0]]
        );
    }
    // not found without it
    let l = generated(&g);
    assert!(!chosen(&l).iter().any(|d| d.protocol_id == "my-sensor"));
}

#[test]
fn a_frame_cut_short_is_flagged() {
    let g = sensor_capture(&sensor(), &[1, 0, 1], false, 0);
    let reg = logica_protocols::registry_with(vec![compile(&template())]);
    let r = logica_protocols::analyse::decode_store(
        &reg,
        &g.store().unwrap(),
        &g.meta(),
        "my-sensor",
        &roles(&[("data", Some(0))]),
        &Settings::new(),
        logica_protocols::analyse::Batching::Whole,
    )
    .unwrap();
    assert_eq!(r.problem_counts.get(&ProblemCode::Incomplete), Some(&1));
}

#[test]
fn the_tolerance_setting_widens_the_timing_windows() {
    let mut stretched = sensor();
    let b = stretched.frames[0].bit.as_mut().unwrap();
    b.zero = [20.0 * 1.3, 40.0 * 1.3];
    b.one = [60.0 * 1.3, 80.0 * 1.3];
    b.other = [20.0 * 1.3, 80.0 * 1.3];
    let g = sensor_capture(&stretched, &[1; 16], false, 0);
    let reg = logica_protocols::registry_with(vec![compile(&template())]);
    let run = |tol: f64| {
        logica_protocols::analyse::decode_store(
            &reg,
            &g.store().unwrap(),
            &g.meta(),
            "my-sensor",
            &roles(&[("data", Some(0))]),
            &settings(&[("tolerance", tol.into())]),
            logica_protocols::analyse::Batching::Whole,
        )
        .unwrap()
    };
    assert_eq!(run(0.0).problem_counts.get(&ProblemCode::Incomplete), Some(&1));
    assert!(run(40.0).problem_counts.is_empty());
}

#[test]
fn dmx512_is_not_claimed_for_an_ordinary_9600_baud_line() {
    let mut l = Lane::high(1e6);
    uart_send(&mut l, 0.001, &text_bytes("hello there\r\n"), UartOptions::baud(9600.0));
    let c = generated(&make_capture("t", 1e6, 0.05, vec![(0, "TX", l)]));
    assert_eq!(
        c.analysis.buses[0].chosen.iter().map(|d| d.protocol_id.as_str()).collect::<Vec<_>>(),
        ["uart"]
    );
    let r = c.analysis.buses[0].rejections.iter().find(|r| r.protocol_id == "dmx512").unwrap();
    assert!(r.because.contains("baud 250000"), "{}", r.because);
}

// ------------------------------------------------------------------ configs that contradict themselves (issue 143)

/// The template with `path` set to `value`.
fn patched(path: &[&str], value: Value) -> Value {
    let mut doc = template();
    let mut at = &mut doc;
    for k in &path[..path.len() - 1] {
        at = match k.parse::<usize>() {
            Ok(i) => &mut at[i],
            Err(_) => &mut at[*k],
        };
    }
    let last = path[path.len() - 1];
    match last.parse::<usize>() {
        Ok(i) => at[i] = value,
        Err(_) => at[last] = value,
    }
    doc
}

/// What the person is told about `v`: every problem, as one text.
fn refusal(v: &Value) -> String {
    validate(v).err().unwrap_or_else(|| panic!("the config was accepted: {v}")).join(" ")
}

#[test]
fn a_frame_cannot_have_fewer_bits_at_most_than_at_least() {
    let e = refusal(&patched(&["frames", "0", "bits"], json!({ "min": 20, "max": 4 })));
    assert!(e.contains("config.frames[0].bits: min is larger than max."), "{e}");
    for v in [1e300, 1_000_001.0] {
        let e = refusal(&patched(&["frames", "0", "bits"], json!({ "min": 0, "max": v })));
        assert!(e.contains("config.frames[0].bits.max must be a number from 1 to 1000000."), "{e}");
    }
    assert!(validate(&patched(&["frames", "0", "bits"], json!({ "min": 0, "max": 1_000_000 }))).is_ok());
}

#[test]
fn a_zero_and_a_one_that_look_the_same_are_refused() {
    let both =
        json!({ "first": "low", "encoding": "first", "zero": [20, 40], "one": [20, 40], "other": [20, 80] });
    let e = refusal(&patched(&["frames", "0", "bit"], both));
    assert!(e.contains("zero and one are the same range, so a 0 could not be told from a 1."), "{e}");
    // ranges that overlap a little are what real devices have
    let near =
        json!({ "first": "low", "encoding": "first", "zero": [20, 50], "one": [40, 80], "other": [20, 80] });
    assert!(validate(&patched(&["frames", "0", "bit"], near)).is_ok());
}

#[test]
fn a_timing_that_lasts_no_time_is_refused() {
    let zero =
        json!({ "first": "low", "encoding": "first", "zero": [0, 0], "one": [60, 80], "other": [20, 80] });
    let e = refusal(&patched(&["frames", "0", "bit"], zero));
    assert!(
        e.contains(
            "config.frames[0].bit.zero must be [min, max] in microseconds, with min <= max and max above 0."
        ),
        "{e}"
    );
    let e =
        refusal(&patched(&["frames", "0", "preamble"], json!([{ "level": "low", "minUs": 0, "maxUs": 0 }])));
    assert!(e.contains("config.frames[0].preamble[0]: maxUs must be above 0"), "{e}");
    // a segment that may be as short as nothing is fine
    assert!(
        validate(&patched(&["frames", "0", "preamble"], json!([{ "level": "low", "minUs": 0, "maxUs": 5 }])))
            .is_ok()
    );
}

#[test]
fn words_and_fields_are_at_most_64_bits_wide() {
    // a 70-bit word overflowed a shift while the frame was decoded
    for bits in [65, 70, 4_000_000_000u64] {
        let e = refusal(&patched(&["wordBits"], json!(bits)));
        assert!(e.contains("config.wordBits must be a number from 1 to 64."), "{e}");
        let e = refusal(&patched(&["fields"], json!([{ "name": "a", "bits": bits }])));
        assert!(e.contains("config.fields[0].bits must be a number from 1 to 64."), "{e}");
    }
    assert!(validate(&patched(&["wordBits"], json!(64))).is_ok());
    assert!(validate(&patched(&["fields"], json!([{ "name": "a", "bits": 64 }]))).is_ok());
}

#[test]
fn a_64_bit_word_and_field_decode_a_frame_of_two() {
    let mut doc = template();
    doc["frames"][0]["bits"] = json!({ "min": 128, "max": 128 });
    doc["wordBits"] = json!(64);
    doc["fields"] = json!([{ "name": "a", "bits": 64 }, { "name": "b", "bits": 64, "signed": "twos" }]);
    let p = compile(&doc);
    let cfg = match custom::validate(&doc, &[]).unwrap() {
        CustomConfig::PulseCode(c) => c,
        CustomConfig::Preset(_) => unreachable!(),
    };
    let rate = 1e6;
    let mut lane = Lane::high(rate);
    let bits: Vec<u8> = (0..128).map(|i| u8::from(i % 3 != 0)).collect();
    pulse_code_send(&mut lane, 0.001, &cfg, 0, &bits);
    let g = make_capture("wide", rate, 0.1, vec![(0, "D", lane)]);
    let l = generated(&g);
    let r = decode_stacked_free(&l, p.as_ref());
    let fields: Vec<&str> = r
        .frames
        .iter()
        .filter(|f| f.kind == FrameKind::Field)
        .map(|f| f.label.split(' ').next().unwrap())
        .collect();
    assert_eq!(fields, ["a", "b"], "{:?}", r.frames.iter().map(|f| &f.label).collect::<Vec<_>>());
}

/// A decode of a custom protocol on channel 0.
fn decode_stacked_free(l: &Loaded, p: &dyn Protocol) -> DecodeResult {
    use logica_protocols::analyse::{Batching, Decoding, decode_store_with};
    decode_store_with(
        &Decoding(p),
        &l.store,
        &l.meta,
        &roles(&[("data", Some(0))]),
        &Settings::new(),
        Batching::Whole,
    )
    .unwrap()
}

#[test]
fn lists_and_texts_of_absurd_length_are_refused() {
    let seg = json!({ "level": "low", "minUs": 1, "maxUs": 2 });
    let e = refusal(&patched(&["id"], json!("a".repeat(65))));
    assert!(e.contains("config.id may have at most 64 characters."), "{e}");
    let frames: Vec<Value> =
        (0..65).map(|i| json!({ "name": format!("f{i}"), "preamble": [seg.clone()] })).collect();
    let e = refusal(&patched(&["frames"], json!(frames)));
    assert!(e.contains("config.frames has 65 frame shapes; at most 64 are supported."), "{e}");
    let e = refusal(&patched(&["frames", "0", "preamble"], json!(vec![seg.clone(); 257])));
    assert!(e.contains("config.frames[0].preamble has 257 segments; at most 256 are supported."), "{e}");
    let fields: Vec<Value> = (0..257).map(|i| json!({ "name": format!("f{i}"), "bits": 1 })).collect();
    let e = refusal(&patched(&["fields"], json!(fields)));
    assert!(e.contains("config.fields has 257 fields; at most 256 are supported."), "{e}");
    let checks: Vec<Value> = (0..257).map(|_| json!({ "kind": "inverse", "a": 0, "b": 1 })).collect();
    let e = refusal(&patched(&["checks"], json!(checks)));
    assert!(e.contains("config.checks has 257 checks; at most 256 are supported."), "{e}");
    assert!(validate(&patched(&["id"], json!("a".repeat(64)))).is_ok());
}

#[test]
fn checks_that_could_never_pass_are_refused() {
    let e = refusal(&patched(&["checks"], json!([{ "kind": "inverse", "a": 2, "b": 2 }])));
    assert!(e.contains("config.checks[0]: a byte is never the inverse of itself"), "{e}");
    let e = refusal(&patched(&["checks"], json!([{ "kind": "sum8", "bytes": [0, 1, 2], "equals": 2 }])));
    assert!(e.contains("the checksum position is one of the bytes it sums"), "{e}");
    let e = refusal(&patched(&["checks"], json!([{ "kind": "sum8", "bytes": [-1], "equals": 99999999 }])));
    assert!(e.contains("config.checks[0].bytes[0] must be a whole number from 0 to 125000."), "{e}");
    assert!(e.contains("config.checks[0].equals must be a whole number from 0 to 125000."), "{e}");
    assert!(
        validate(&patched(&["checks"], json!([{ "kind": "sum8", "bytes": [0, 1, 2], "equals": 3 }]))).is_ok()
    );
}

#[test]
fn byte_labels_and_label_positions_need_values_a_frame_can_have() {
    for key in ["zz", "", "cc", "1", "CCC CC"] {
        let e = refusal(&patched(&["byteLabels"], json!({ key: "Skip ROM" })));
        assert!(e.contains("config.byteLabels key"), "{key:?}: {e}");
    }
    let e = refusal(&patched(&["byteLabels"], json!({ "CC": "" })));
    assert!(e.contains("config.byteLabels.CC must be a non-empty text."), "{e}");
    let e = refusal(&patched(&["labelPositions"], json!([18446744073709551615u64, -1])));
    assert!(e.contains("config.labelPositions[0] must be a whole number"), "{e}");
    assert!(e.contains("config.labelPositions[1] must be a whole number"), "{e}");
    assert!(validate(&patched(&["byteLabels"], json!({ "CC": "Skip ROM", "0ABC": "x" }))).is_ok());
}

fn preset(base: Value, settings: Value) -> Value {
    json!({ "family": "preset", "id": "mine", "name": "Mine", "base": base, "settings": settings, "info": template()["info"].clone() })
}

fn refused_on_compile(v: &Value) -> String {
    let cfg = custom::validate(v, &[]).expect("a valid config of a preset");
    let lookup = |id: &str| registry().get(id).cloned();
    match custom::compile(cfg, &lookup, Origin::Custom) {
        Ok(_) => panic!("the preset was accepted: {v}"),
        Err(e) => e,
    }
}

#[test]
fn a_preset_is_held_to_its_base() {
    let e = refused_on_compile(&preset(json!("uart"), json!({ "bauds": 9600 })));
    assert!(
        e.contains("sets \"bauds\", which \"uart\" does not have. Its settings are: baud, dataBits"),
        "{e}"
    );
    let e = refused_on_compile(&preset(json!("uart"), json!({ "baud": "fast" })));
    assert!(e.contains("sets \"baud\" to fast, but baud takes a number."), "{e}");
    let e = refused_on_compile(&preset(json!("uart"), json!({ "baud": 0 })));
    assert!(e.contains("baud takes a number from 50 to 20000000."), "{e}");
    let e = refused_on_compile(&preset(json!("uart"), json!({ "parity": "sometimes" })));
    assert!(e.contains("parity takes one of \"none\", \"even\""), "{e}");
    let e = refused_on_compile(&preset(json!("uart"), json!({ "invert": "yes" })));
    assert!(e.contains("invert takes true or false"), "{e}");
    let e = refused_on_compile(&preset(json!("uart"), json!({ "parity": true })));
    assert!(e.contains("parity takes one of its choices, not true or false"), "{e}");
    let mut v = preset(json!("uart"), json!({ "baud": 9600 }));
    v["match"] = json!(["baud", "parity"]);
    let e = refused_on_compile(&v);
    assert!(e.contains("matches on \"parity\", which it does not set"), "{e}");
}

#[test]
fn a_preset_needs_a_base_that_decodes_channels() {
    let e = refused_on_compile(&preset(json!("uart-inverted"), json!({})));
    assert!(
        e.contains("another name for \"uart\" and has no decoder of its own. Base it on \"uart\"."),
        "{e}"
    );
    let e = refused_on_compile(&preset(json!("spi-flash"), json!({})));
    assert!(e.contains("reads what another decoder decoded, not channels"), "{e}");
}

#[test]
fn a_preset_may_write_a_choice_as_a_number() {
    // `"stopBits": 2` is how DMX512-like configs read naturally
    let p = compile(&preset(json!("uart"), json!({ "baud": 250000, "stopBits": 2, "dataBits": 8 })));
    let SettingKind::Choice { default, .. } =
        &p.settings().iter().find(|s| s.key == "stopBits").unwrap().kind
    else {
        panic!("stopBits is a choice")
    };
    assert_eq!(default, "2");
}

#[test]
fn a_message_does_not_repeat_a_long_text_of_the_config() {
    // serde's "invalid type: string \"...\"" and the names in a preset's problems quote what they were given
    let huge = "x".repeat(1_000_000);
    let e = refusal(&patched(&["info", "symptoms"], json!([huge.clone()])));
    assert!(e.starts_with("The config cannot be read: invalid type: string \"xxx"), "{}", &e[..80]);
    assert!(e.len() < 400, "{} bytes", e.len());
    let mut v = preset(json!(huge.clone()), json!({}));
    v["name"] = json!(huge.clone());
    let e = refused_on_compile(&v);
    assert!(e.contains("which is not a known protocol."), "{}", &e[..100]);
    assert!(e.len() < 400, "{} bytes", e.len());
    let e = refused_on_compile(&preset(json!("uart"), json!({ huge.clone(): 1 })));
    assert!(e.contains("does not have. Its settings are: baud"), "{}", &e[..100]);
    assert!(e.len() < 600, "{} bytes", e.len());
}
