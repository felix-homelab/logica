---
name: logica-decoder
description: Add or change a protocol decoder in crates/protocols - where the pieces go, the no-I/O and wasm rule, the tests and robustness test expected, and the clean-room rule. Use for "add a decoder", "new protocol", "fix the UART/I2C/SPI decoder".
---

# Adding or changing a protocol decoder

Read first: `docs/architecture.md` (the decoder section: streaming decoders, batching rules, stacked
decoders), `docs/user/decode.md` (what the person sees), ADR 0015 for stacked decoders.

## Where things go (`crates/protocols`)

- One module per protocol in `src/` (`uart.rs`, `i2c.rs`, `spi.rs`, `can.rs`, ...), declared in `src/lib.rs`
  and registered in `built_in()` there. It implements the `Protocol` trait in `src/protocol.rs`
  (id, name, group, `info`, `roles`, `settings`, `detect`, `decoder`; `stacks_on`, `stacked` and
  `recognise` for a stacked decoder, which reads another decoder, not channels).
- Simple pulse protocols can be data instead of code: a JSON file in `crates/protocols/data/` (see `ws2812.json`,
  `custom-template.json`) compiled by `src/custom.rs`.
- The decoder is a resumable streaming decoder (`src/stream.rs`): it buffers edges, stops before
  emitting when data has not arrived, releases edges it no longer needs, and gives the same frames
  for one batch, batches of 1 and 3 edges, and snapshot and restore between batches.
- A generator for valid traffic (`src/synth.rs`, `src/examples.rs`) so the decoder round-trips what
  it generates and the engine's virtual analyser can play it.
- Detection explains itself: every detection and rejection says why, in plain sentence-case text.

## Rules

- **No I/O** in this crate: no file system, network, threads or clock. It must build for
  `cargo build -p logica-core -p logica-protocols --target wasm32-unknown-unknown`.
- Decoders never truncate their output (paging belongs to the store). Time is the sample index.
- No new dependency without a sentence in the PR saying why.
- **Clean room.** Never read, fetch or recall libsigrok, sigrok decoders, PulseView or DSView source
  or vendor software (`docs/development/clean-room.md`). Work from the protocol's published
  specification, datasheets and our own fixtures; name the sources in the PR.

## Tests expected

- `crates/protocols/tests/protocols.rs` (generated signals round-trip; wrong settings give the
  expected problems), `samples.rs`, `live.rs` (live decode equals decode of the finished capture),
  `stacked.rs`, `custom.rs` as fit; fixtures in `fixtures/captures/` with their answer keys.
- Add the protocol to **`crates/protocols/tests/robustness.rs`**: random and corrupted input never
  panics, output stays bounded, batching does not change the result. Run it larger: `logica-fuzz`.
- Error and edge cases: bad settings, inverted lines, a signal straddling sample 2^32, empty input.
- If it changes a command's output, `logica-contract`; add the user text to `docs/user/decode.md` and
  a CHANGELOG entry (`feat(protocols): ...`).

## Check

`cargo test -j 4 -p logica-protocols`, the wasm build above, `cargo clippy --workspace --all-targets
-- -D warnings`, `cargo fmt --all --check`; for engine effects `cargo test -p logica-engine`.
