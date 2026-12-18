//! Stacked decoders through the command API (ADR 0015): a decoder that reads another decoder is
//! added, follows it when it changes, is undone and redone, saved and restored, and follows a
//! live capture.

use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use logica_engine::{Actor, Engine, EngineConfig, ErrorCode, Event, Invocation};

fn agent() -> Actor {
    Actor::Agent("Claude Code".into())
}

fn run(e: &mut Engine, a: &Actor, command: &str, input: Value) -> Value {
    e.execute(a, &Invocation { command: command.into(), input })
        .unwrap_or_else(|x| panic!("{command}: {}", x.message))
}

fn fail(e: &mut Engine, command: &str, input: Value) -> (ErrorCode, String) {
    let x = e.execute(&agent(), &Invocation { command: command.into(), input }).expect_err(command);
    (x.code, x.message)
}

fn open(e: &mut Engine, file: &str) -> String {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/captures").join(file);
    run(e, &Actor::User, "file.open", json!({ "path": path }))["capture"]["id"].as_str().unwrap().to_string()
}

fn decoders(e: &mut Engine, capture: &str) -> Value {
    let s = run(e, &Actor::User, "session.get", json!({}));
    s["captures"].as_array().unwrap().iter().find(|c| c["id"] == capture).unwrap()["decoders"].clone()
}

fn titles(e: &mut Engine, capture: &str, decoder: &str) -> Vec<String> {
    let o = run(
        e,
        &agent(),
        "decoder.frames",
        json!({ "capture": capture, "decoder": decoder, "packets": true, "limit": 1000 }),
    );
    o["packets"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["packet"]["title"].as_str().unwrap().to_string())
        .collect()
}

/// The SPI sample with its SPI decoder (mode 1, as its answer key says) and a flash decoder on it.
fn flash_on_the_sample(e: &mut Engine) -> (String, String, String) {
    let c = open(e, "4_SPI_wrong_mode.demo");
    let spi = run(
        e,
        &agent(),
        "decoder.add",
        json!({ "capture": c, "protocol": "spi", "roles": { "clk": 3, "miso": 4, "cs": 5, "mosi": 6 }, "settings": { "mode": "1" } }),
    );
    let spi = spi["decoder"]["id"].as_str().unwrap().to_string();
    let flash =
        run(e, &agent(), "decoder.add", json!({ "capture": c, "protocol": "spi-flash", "input": spi }));
    let flash = flash["decoder"]["id"].as_str().unwrap().to_string();
    (c, spi, flash)
}

const ANSWERS: [&str; 4] = [
    "Read JEDEC ID: EF 40 18 (Winbond, 128 Mbit)",
    "Write enable",
    "Read status register 1: 0x02 (ready, write enabled)",
    "Read data: 16 bytes from 0x001000",
];

#[test]
fn a_stacked_decoder_reads_the_decoder_below_it() {
    let mut e = Engine::new(EngineConfig::default());
    let (c, spi, flash) = flash_on_the_sample(&mut e);
    assert_eq!(titles(&mut e, &c, &flash), ANSWERS);
    let all = decoders(&mut e, &c);
    let d = all.as_array().unwrap().iter().find(|d| d["id"] == flash.as_str()).unwrap();
    assert_eq!(d["config"]["input"], spi.as_str());
    assert_eq!(d["config"]["name"], "SPI flash");
    assert_eq!(d["config"]["roles"], json!({}));
    // it sits on the SPI decoder's channels, in SPI's order; commands are under MOSI, data under MISO
    assert_eq!(d["channels"], json!([3, 5, 6, 4]));
    assert_eq!(d["lanes"], json!([4, 6]));
    assert_eq!(d["problemCounts"], json!({}));
    assert_eq!(d["notes"], json!(["4 commands: 16 bytes read."]));
    // the activity feed says what it is on
    let h = run(&mut e, &agent(), "history.list", json!({}));
    assert_eq!(h["entries"][0]["summary"], "added an SPI flash decoder on SPI");
    // the waveform has its frames where the SPI bytes are
    let w = run(
        &mut e,
        &agent(),
        "waveform.get",
        json!({ "capture": c, "from": 0, "to": 20_000_000, "buckets": 4000 }),
    );
    let wd = w["decoders"].as_array().unwrap().iter().find(|d| d["id"] == flash.as_str()).unwrap();
    let frames = wd["frames"].as_array().unwrap();
    assert_eq!(frames[0]["label"], "Read JEDEC ID");
    assert_eq!((&frames[0]["lane"], &frames[1]["lane"]), (&json!(6), &json!(4)));
    // the protocol list says what it reads
    let p = run(&mut e, &agent(), "protocol.list", json!({}));
    let entry = p["protocols"].as_array().unwrap().iter().find(|p| p["id"] == "spi-flash").unwrap();
    assert_eq!((&entry["stacksOn"], &entry["roles"]), (&json!(["spi"]), &json!([])));
    let spi_entry = p["protocols"].as_array().unwrap().iter().find(|p| p["id"] == "spi").unwrap();
    assert_eq!(spi_entry["stacksOn"], json!([]));
}

#[test]
fn it_follows_the_decoder_below_through_changes_and_undo() {
    let mut e = Engine::new(EngineConfig::default());
    let (c, spi, flash) = flash_on_the_sample(&mut e);
    let rx = e.subscribe();
    // the SPI decoder in the wrong mode: the flash decoder decodes again and shows the garbage
    run(
        &mut e,
        &agent(),
        "decoder.update",
        json!({ "capture": c, "decoder": spi, "settings": { "mode": "0" } }),
    );
    assert_eq!(titles(&mut e, &c, &flash)[0], "Unknown command 0x4F");
    let told: Vec<String> = rx
        .try_iter()
        .filter_map(|ev| match ev {
            Event::DecoderUpdated { decoder, .. } => Some(decoder),
            _ => None,
        })
        .collect();
    assert_eq!(told, [spi.clone(), flash.clone()], "both decoders are reported as changed");
    run(&mut e, &agent(), "history.undo", json!({}));
    assert_eq!(titles(&mut e, &c, &flash), ANSWERS);
    run(&mut e, &agent(), "history.redo", json!({}));
    assert_eq!(titles(&mut e, &c, &flash)[0], "Unknown command 0x4F");
    run(&mut e, &agent(), "history.undo", json!({}));

    // a change that only renames the SPI decoder decodes nothing again
    let rx = e.subscribe();
    run(&mut e, &agent(), "decoder.update", json!({ "capture": c, "decoder": spi, "name": "Flash bus" }));
    assert_eq!(rx.try_iter().filter(|ev| matches!(ev, Event::DecoderUpdated { .. })).count(), 1);

    // an SPI decoder that no longer fits: the flash decoder stays, empty, and says why
    run(
        &mut e,
        &agent(),
        "decoder.update",
        json!({ "capture": c, "decoder": spi, "settings": { "wordSize": 16 } }),
    );
    let all = decoders(&mut e, &c);
    let d = all.as_array().unwrap().iter().find(|d| d["id"] == flash.as_str()).unwrap();
    assert_eq!(d["frames"], 0);
    assert_eq!(
        d["notes"],
        json!([
            "Nothing is decoded since Flash bus changed: Flash commands are bytes. Set the SPI decoder to 8 bits per word; it has 16."
        ])
    );
    run(&mut e, &agent(), "history.undo", json!({}));
    assert_eq!(titles(&mut e, &c, &flash), ANSWERS);

    // its own settings change like any decoder's, and undo brings them back
    let o = run(
        &mut e,
        &agent(),
        "decoder.update",
        json!({ "capture": c, "decoder": flash, "settings": { "addressBytes": "4" } }),
    );
    assert_eq!(o["problemChanges"], json!([]));
    assert_eq!(titles(&mut e, &c, &flash)[3], "Read data: 15 bytes from 0x00100000");
    run(&mut e, &agent(), "history.undo", json!({}));
    assert_eq!(titles(&mut e, &c, &flash), ANSWERS);

    // the decoder below cannot be taken away from under it
    let (code, why) = fail(&mut e, "decoder.remove", json!({ "capture": c, "decoder": spi }));
    assert_eq!(code, ErrorCode::InvalidInput);
    assert_eq!(why, format!("SPI flash ({flash}) reads Flash bus. Remove SPI flash first, then Flash bus."));
    // removed and brought back with its id and what it reads
    run(&mut e, &agent(), "decoder.remove", json!({ "capture": c, "decoder": flash }));
    assert_eq!(decoders(&mut e, &c).as_array().unwrap().len(), 1);
    run(&mut e, &agent(), "history.undo", json!({}));
    assert_eq!(titles(&mut e, &c, &flash), ANSWERS);
    run(&mut e, &agent(), "history.redo", json!({}));
    run(&mut e, &agent(), "decoder.remove", json!({ "capture": c, "decoder": spi }));
    assert_eq!(decoders(&mut e, &c), json!([]));
}

#[test]
fn what_cannot_be_stacked_says_what_to_give() {
    let mut e = Engine::new(EngineConfig::default());
    let (c, spi, flash) = flash_on_the_sample(&mut e);
    let bad = |e: &mut Engine, input: Value| fail(e, "decoder.add", input);
    let (code, why) = bad(&mut e, json!({ "capture": c, "protocol": "spi-flash" }));
    assert_eq!(code, ErrorCode::InvalidInput);
    assert_eq!(
        why,
        "SPI flash reads an SPI decoder, not channels. Add that decoder first and give its id as input."
    );
    let (_, why) =
        bad(&mut e, json!({ "capture": c, "protocol": "spi-flash", "input": spi, "roles": { "clk": 3 } }));
    assert_eq!(why, "SPI flash takes its channels from the decoder it reads. Leave the roles empty.");
    let (code, why) = bad(&mut e, json!({ "capture": c, "protocol": "spi-flash", "input": "nope" }));
    assert_eq!(code, ErrorCode::NotFound);
    assert_eq!(why, "There is no decoder \"nope\" on this capture to read.");
    let (_, why) =
        bad(&mut e, json!({ "capture": c, "protocol": "uart", "roles": { "data": 3 }, "input": spi }));
    assert_eq!(why, "UART reads channels, not another decoder. Leave input out and give its roles.");
    // on a decoder of another protocol, also on another stacked decoder
    let uart = run(
        &mut e,
        &agent(),
        "decoder.add",
        json!({ "capture": c, "protocol": "uart", "roles": { "data": 6 } }),
    );
    let uart = uart["decoder"]["id"].as_str().unwrap();
    let (_, why) = bad(&mut e, json!({ "capture": c, "protocol": "spi-flash", "input": uart }));
    assert_eq!(why, format!("SPI flash reads an SPI decoder; UART ({uart}) is a UART decoder."));
    let (_, why) = bad(&mut e, json!({ "capture": c, "protocol": "spi-flash", "input": flash }));
    assert_eq!(why, format!("SPI flash reads an SPI decoder; SPI flash ({flash}) is an SPI flash decoder."));
    // nothing was added by the refused commands
    assert_eq!(decoders(&mut e, &c).as_array().unwrap().len(), 3);
    // a stacked decoder has no roles to change
    let (_, why) =
        fail(&mut e, "decoder.update", json!({ "capture": c, "decoder": flash, "roles": { "clk": 3 } }));
    assert_eq!(why, "SPI flash takes its channels from the decoder it reads. Leave the roles empty.");
}

#[test]
fn saving_and_reopening_restores_the_stack() {
    let dir = std::env::temp_dir().join(format!("logica-engine-stack-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("flash.lacap");
    let mut e = Engine::new(EngineConfig::default());
    let c = open(&mut e, "4_SPI_wrong_mode.demo");
    // ids chosen so that the stacked decoder sorts before the one it reads
    run(
        &mut e,
        &Actor::User,
        "decoder.add",
        json!({ "capture": c, "protocol": "spi", "id": "z-bus", "roles": { "clk": 3, "miso": 4, "cs": 5, "mosi": 6 }, "settings": { "mode": "1" } }),
    );
    run(
        &mut e,
        &Actor::User,
        "decoder.add",
        json!({ "capture": c, "protocol": "spi-flash", "id": "a-flash", "input": "z-bus" }),
    );
    run(&mut e, &Actor::User, "file.save", json!({ "capture": c, "path": path }));
    let before = decoders(&mut e, &c);

    let mut f = Engine::new(EngineConfig::default());
    let o = run(&mut f, &Actor::User, "file.open", json!({ "path": path }));
    let id = o["capture"]["id"].as_str().unwrap().to_string();
    assert_eq!(decoders(&mut f, &id), before);
    assert_eq!(titles(&mut f, &id, "a-flash"), ANSWERS);
    assert_eq!(
        o["capture"]["notes"].as_array().unwrap().iter().filter(|n| n["level"] == "warning").count(),
        0
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_decoder_says_which_stacked_protocols_its_data_reads_as() {
    let mut e = Engine::new(EngineConfig::default());
    // adding the I2C decoder already says what it looks like, with the settings to add it with
    let c = open(&mut e, "3_I2C_bus.demo");
    let o = run(
        &mut e,
        &agent(),
        "decoder.add",
        json!({ "capture": c, "protocol": "i2c", "roles": { "scl": 1, "sda": 2 } }),
    );
    let i2c = o["decoder"]["id"].as_str().unwrap().to_string();
    let like = o["looksLike"].as_array().unwrap();
    assert_eq!(like.len(), 1);
    assert_eq!(
        (&like[0]["protocol"], &like[0]["name"], &like[0]["found"], &like[0]["decoder"]),
        (&json!("i2c-eeprom"), &json!("I2C EEPROM"), &json!(true), &Value::Null)
    );
    assert_eq!(like[0]["settings"], json!({ "memory": "24c32" }));
    assert!(like[0]["because"].as_str().unwrap().starts_with("0x50 answered 2 writes and 1 read;"));
    let stacks = |e: &mut Engine, c: &str, d: &str| {
        run(e, &agent(), "decoder.stacks", json!({ "capture": c, "decoder": d }))["stacks"].clone()
    };
    assert_eq!(stacks(&mut e, &c, &i2c), json!(like));
    // looking changes nothing and is not in the history: the file and the decoder are
    let history = run(&mut e, &Actor::User, "history.list", json!({}));
    assert_eq!(history["entries"].as_array().unwrap().len(), 2, "{history}");

    // once added it is named as the decoder that reads it, and it reads nothing itself
    let ee = run(
        &mut e,
        &agent(),
        "decoder.add",
        json!({ "capture": c, "protocol": "i2c-eeprom", "input": i2c, "settings": like[0]["settings"] }),
    );
    assert!(ee.get("looksLike").is_none(), "{ee}");
    let ee = ee["decoder"]["id"].as_str().unwrap().to_string();
    assert_eq!(stacks(&mut e, &c, &i2c)[0]["decoder"], json!(ee));
    assert_eq!(stacks(&mut e, &c, &ee), json!([]));

    // an SPI decoder in the wrong mode does not read as a flash, and says why; in the right one it does
    let c = open(&mut e, "4_SPI_wrong_mode.demo");
    let roles = json!({ "clk": 3, "miso": 4, "cs": 5, "mosi": 6 });
    let o = run(
        &mut e,
        &agent(),
        "decoder.add",
        json!({ "capture": c, "protocol": "spi", "roles": roles, "settings": { "mode": "0" } }),
    );
    assert!(o.get("looksLike").is_none(), "{o}");
    let spi = o["decoder"]["id"].as_str().unwrap().to_string();
    let s = stacks(&mut e, &c, &spi);
    assert_eq!((&s[0]["protocol"], &s[0]["found"]), (&json!("spi-flash"), &json!(false)));
    assert!(s[0]["because"].as_str().unwrap().ends_with("the SPI mode or bit order is wrong."), "{s}");
    run(
        &mut e,
        &agent(),
        "decoder.update",
        json!({ "capture": c, "decoder": spi, "settings": { "mode": "1" } }),
    );
    let s = stacks(&mut e, &c, &spi);
    assert_eq!(
        (&s[0]["found"], &s[0]["because"]),
        (
            &json!(true),
            &json!(
                "All 4 transfers start with a flash command (25-series) and have the bytes that command needs."
            )
        )
    );

    // a decoder nothing stacks on has no options; a missing one is an error
    let c = open(&mut e, "1_UART_easy.demo");
    let uart = run(
        &mut e,
        &agent(),
        "decoder.add",
        json!({ "capture": c, "protocol": "uart", "roles": { "data": 0 } }),
    );
    assert!(uart.get("looksLike").is_none());
    assert_eq!(stacks(&mut e, &c, uart["decoder"]["id"].as_str().unwrap()), json!([]));
    let (code, _) = fail(&mut e, "decoder.stacks", json!({ "capture": c, "decoder": "nope" }));
    assert_eq!(code, ErrorCode::NotFound);
}

#[test]
fn an_eeprom_decoder_reads_the_i2c_decoder_below_it() {
    let mut e = Engine::new(EngineConfig::default());
    let c = open(&mut e, "3_I2C_bus.demo");
    let i2c = run(
        &mut e,
        &agent(),
        "decoder.add",
        json!({ "capture": c, "protocol": "i2c", "roles": { "scl": 1, "sda": 2 } }),
    );
    let i2c = i2c["decoder"]["id"].as_str().unwrap().to_string();
    let o = run(
        &mut e,
        &agent(),
        "decoder.add",
        json!({ "capture": c, "protocol": "i2c-eeprom", "input": i2c, "name": "Settings" }),
    );
    let d = &o["decoder"];
    let id = d["id"].as_str().unwrap().to_string();
    assert_eq!(titles(&mut e, &c, &id), ["Write 11 bytes to 0x0010", "Read 11 bytes from 0x0010"]);
    assert_eq!((&d["channels"], &d["lanes"]), (&json!([1, 2]), &json!([2])));
    assert_eq!(d["notes"], json!(["1 write (11 bytes) and 1 read (11 bytes) at 0x50."]));
    // what was written is found by its text, with the stream named after the chip
    let found = run(
        &mut e,
        &agent(),
        "decoder.frames",
        json!({ "capture": c, "decoder": id, "packets": true, "text": "sesame" }),
    );
    assert_eq!(found["total"], 2);
    assert_eq!(found["packets"][0]["text"], "OPEN SESAME");
    assert_eq!(found["packets"][0]["packet"]["streams"][0]["label"], "Written to 0x50");
    // a setting of its own, with how the problems changed, and what the symptoms table says
    let o = run(
        &mut e,
        &agent(),
        "decoder.update",
        json!({ "capture": c, "decoder": id, "settings": { "pageSize": 8 } }),
    );
    assert_eq!(o["problemChanges"], json!([{ "code": "protocol", "before": 0, "after": 1 }]));
    let x = run(
        &mut e,
        &agent(),
        "decoder.frames",
        json!({ "capture": c, "decoder": id, "problems": true, "explain": true }),
    );
    assert!(
        x["frames"][0]["problems"][0]["message"]
            .as_str()
            .unwrap()
            .contains("8-byte page that starts at 0x0010")
    );
    assert!(
        x["explanation"]["causes"]
            .as_array()
            .unwrap()
            .iter()
            .any(|s| s["symptom"] == "The start of a page is overwritten")
    );
    // it cannot sit on an SPI flash decoder's kind of bus
    let p = run(&mut e, &agent(), "protocol.info", json!({ "protocol": "i2c-eeprom" }));
    assert_eq!(p["protocol"]["stacksOn"], json!(["i2c"]));
}

// ------------------------------------------------------------------ live

fn poll_until(e: &mut Engine, mut done: impl FnMut(&mut Engine) -> bool) {
    let t = Instant::now();
    while !done(e) {
        assert!(t.elapsed() < Duration::from_secs(5), "waited too long");
        std::thread::sleep(Duration::from_millis(20));
        e.poll();
    }
}

#[test]
fn a_stacked_decoder_follows_a_live_capture() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let at = listener.local_addr().unwrap().to_string();
    let mut cfg = logica_vla::Config::example();
    cfg.seed = Some(5);
    cfg.listen.clone_from(&at);
    std::thread::spawn(move || logica_vla::server::serve(listener, cfg, Arc::new(|_: &str| {})));
    let mut e = Engine::new(EngineConfig { vla_addresses: vec![at.clone()], ..EngineConfig::default() });
    let dev = format!("vla/{at}");
    run(&mut e, &agent(), "device.connect", json!({ "device": dev }));
    run(
        &mut e,
        &agent(),
        "device.configure",
        json!({ "device": dev, "config": { "channels": [3, 4, 5, 6], "sampleRateHz": 4e6, "samples": 240_000_000, "mode": "stream" } }),
    );
    let o = run(&mut e, &agent(), "capture.start", json!({ "device": dev, "title": "Live", "wait": false }));
    let c = o["id"].as_str().unwrap().to_string();
    poll_until(&mut e, |e| !decoders_or_null(e, &c).is_null());

    let roles = json!({ "clk": 3, "cs": 4, "mosi": 5, "miso": 6 });
    let spi =
        run(&mut e, &agent(), "decoder.add", json!({ "capture": c, "protocol": "spi", "roles": roles }));
    let spi = spi["decoder"]["id"].as_str().unwrap().to_string();
    let flash =
        run(&mut e, &agent(), "decoder.add", json!({ "capture": c, "protocol": "spi-flash", "input": spi }));
    let flash = flash["decoder"]["id"].as_str().unwrap().to_string();
    let packets = |e: &mut Engine, d: &str| {
        let all = decoders_or_null(e, &c);
        all.as_array().unwrap().iter().find(|x| x["id"] == d).unwrap()["packets"].as_u64().unwrap()
    };
    // it grows with the capture, one command per SPI frame, never ahead of the decoder it reads
    let first = packets(&mut e, &flash);
    poll_until(&mut e, |e| packets(e, &flash) > first + 5);
    assert!(packets(&mut e, &flash) <= packets(&mut e, &spi));
    let rx = e.subscribe();
    poll_until(&mut e, |_| {
        rx.try_iter().any(|ev| matches!(ev, Event::DecoderUpdated { decoder, .. } if decoder == flash))
    });

    run(&mut e, &agent(), "capture.stop", json!({ "device": dev }));
    poll_until(&mut e, |e| decoders_state(e, &c) != "capturing");
    // what was decoded live is what a decode of the finished capture gives
    let live = titles(&mut e, &c, &flash);
    assert_eq!(live.len() as u64, packets(&mut e, &spi));
    let again =
        run(&mut e, &agent(), "decoder.add", json!({ "capture": c, "protocol": "spi-flash", "input": spi }));
    let again = again["decoder"]["id"].as_str().unwrap().to_string();
    assert_eq!(titles(&mut e, &c, &again), live);
    let all = decoders_or_null(&mut e, &c);
    let of = |id: &str| all.as_array().unwrap().iter().find(|x| x["id"] == id).unwrap().clone();
    let (mut a, mut b) = (of(&flash), of(&again));
    for d in [&mut a, &mut b] {
        d.as_object_mut().unwrap().remove("id");
    }
    assert_eq!(a, b);
}

fn capture_or_null(e: &mut Engine, id: &str) -> Value {
    let s = run(e, &Actor::User, "session.get", json!({}));
    s["captures"].as_array().unwrap().iter().find(|c| c["id"] == id).cloned().unwrap_or(Value::Null)
}

fn decoders_or_null(e: &mut Engine, id: &str) -> Value {
    capture_or_null(e, id)["decoders"].clone()
}

fn decoders_state(e: &mut Engine, id: &str) -> String {
    capture_or_null(e, id)["state"].as_str().unwrap_or_default().to_string()
}

#[test]
fn renaming_a_decoder_renames_it_where_a_decoder_reading_it_says_why_it_is_empty() {
    // found by the model test of the undo history (tests/undo_model.rs)
    let mut e = Engine::new(EngineConfig::default());
    let (c, spi, flash) = flash_on_the_sample(&mut e);
    run(
        &mut e,
        &agent(),
        "decoder.update",
        json!({ "capture": c, "decoder": spi, "settings": { "wordSize": 16 } }),
    );
    let note = |e: &mut Engine| {
        let all = decoders(e, &c);
        all.as_array().unwrap().iter().find(|d| d["id"] == flash.as_str()).unwrap()["notes"].clone()
    };
    let before = note(&mut e);
    run(&mut e, &agent(), "decoder.update", json!({ "capture": c, "decoder": spi, "name": "Flash bus" }));
    let renamed = note(&mut e);
    assert!(
        renamed[0].as_str().unwrap().starts_with("Nothing is decoded since Flash bus changed:"),
        "{renamed}"
    );
    // decoded again after its clock channel is renamed, it says the same
    run(&mut e, &agent(), "channel.rename", json!({ "capture": c, "channel": 3, "name": "CLOCK" }));
    assert_eq!(note(&mut e), renamed);
    run(&mut e, &agent(), "history.undo", json!({}));
    run(&mut e, &agent(), "history.undo", json!({}));
    assert_eq!(note(&mut e), before);
}

#[test]
fn a_decoder_that_no_longer_fits_what_it_reads_comes_back_with_undo() {
    // found by the model test of the undo history (tests/undo_model.rs)
    let mut e = Engine::new(EngineConfig::default());
    let (c, spi, flash) = flash_on_the_sample(&mut e);
    run(
        &mut e,
        &agent(),
        "decoder.update",
        json!({ "capture": c, "decoder": spi, "settings": { "wordSize": 16 } }),
    );
    let before = decoders(&mut e, &c);
    run(&mut e, &agent(), "decoder.remove", json!({ "capture": c, "decoder": flash }));
    run(&mut e, &agent(), "history.undo", json!({}));
    assert_eq!(decoders(&mut e, &c), before);
    // a new one on it is still refused, with the reason
    let (code, why) =
        fail(&mut e, "decoder.add", json!({ "capture": c, "protocol": "spi-flash", "input": spi }));
    assert_eq!(code, ErrorCode::InvalidInput);
    assert!(why.contains("8 bits per word"), "{why}");
}
