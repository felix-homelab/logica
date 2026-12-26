# Testing and quality

## Definition of done (every change)

- Rust: `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test` clean.
- TypeScript: `npm run build`, `npm run lint`, `npm test` clean; for a change to the window also
  `npm run test:e2e`.
- New or changed behaviour has tests, including error cases and edge conditions (invalid input,
  boundary values, failure paths), not only the happy path.
- Anything not run or verified (for example "needs real hardware", "macOS untested") is stated
  plainly in the pull request or report.
- Drivers and third-party format importers have a `PROVENANCE.md` that lists only sources allowed
  by [clean-room.md](clean-room.md).

## Running without hardware

Set `LOGICA_USB=0` for anything you run where no analyser should be touched: the engine then
does not look for USB analysers at all (`crates/engine/src/engine.rs`; the app's own tests set
it). It is the rule for an assistant or CI run that is not the maintainer's bench session.

## Test layers

| Layer | Tool | What |
|---|---|---|
| Unit | `cargo test` | store, level of detail, ingest, protocols, engine logic, importers, query validation, `.lacap`, PNG rendering |
| Fixture | `cargo test` | every capture in `fixtures/captures/` detects and decodes to its answer key |
| Generated signals | `cargo test` | every protocol's generated example round-trips; wrong settings produce the expected problems; decoder output is identical for any batching and across snapshot and restore; every virtual analog source decodes its generated ramp and sine back within one LSB (ADR 0010) |
| Robustness | `cargo test` | `crates/protocols/tests/robustness.rs`: every decoder, stacked ones and custom protocols get random edge streams, valid traffic from the generators with edges dropped, added, jittered and cut off, and captures that start late; no panic, no runaway output or state, and the decode is identical for one batch, random batches, batches of a sample or an edge, and snapshot and restore between batches. Valid traffic decodes back to what was sent across settings. Hostile and mutated custom-protocol JSON is refused with a reason or works. A case is a seed (printed when it fails); `LOGICA_FUZZ_ITERS` sets the cases (12 by default), `LOGICA_FUZZ_SECONDS` runs for that long instead (a soak, see the file's header) |
| Scale | `cargo test` | a 5e9-sample, 8-channel synthetic capture is created, saved, reopened and queried with peak memory under 1 GB (into a working `.lacap` on disk with an 8 MB cache budget, so chunks are evicted while capturing; peak resident memory is read from `/proc/self/status`, Linux only, skipped with a message elsewhere); a signal straddling sample 2^32 decodes identically |
| Driver replay | `cargo test` | drivers against scripted USB traffic (below) |
| Live capture | `cargo test` | the engine captures from a real virtual analyser on a loopback port; a live decode matches a decode of the finished capture |
| Engine and API | `cargo test` | commands in-process; undo (every mutating command's inverse restores the state, redo reapplies it), leases (busy errors, take-over, release on disconnect), events; the generated contract is up to date; a model-based test of the history (`crates/engine/tests/undo_model.rs`): random sequences of every mutating command, undone and redone in any order, with failing commands and refused device commands, from seeds it prints when a case fails (a soak with `LOGICA_UNDO_SECONDS`, see below) |
| MCP | `cargo test` with an MCP client | tool schemas (snapshot), golden summaries of every fixture, HTTP security (token, `Origin`, 127.0.0.1, bad bodies), the stdio relay and headless mode, an end-to-end scenario; `crates/mcp/tests/hardening.rs` calls every tool and command with bad input and runs a long mixed loop (`LOGICA_MCP_SOAK_ITERATIONS`, see below) |
| Command line | `cargo test` | the `logica` binary's subcommands, messages and exit codes |
| Hardware in the loop | by hand | the driver against a real DLA-32 Plus (`dla_check`, below) |
| Benchmarks | `cargo bench` | ingest throughput, level-of-detail build, decode speed, and how long every MCP tool takes through a real client (`-p logica-mcp`); results in [benchmarks.md](benchmarks.md). Own harness (`harness = false`, best of 5), no benchmark crate |

The window ([ui.md](ui.md)) has unit tests of its pure logic (view arithmetic, the rows of the
waveform, the capture plan, settings, the navigation policy; `npm test`), Playwright tests of the
built app with the real engine and axe checks in both themes (`npm run test:e2e`), and a smoke
test of the packaged app (`npm run smoke -w apps/desktop`). They grow with the window.

## Replay testing for drivers

- A **replay transport** (`logica_device::usb::replay`) plays the device side from a script and
  asserts that the driver sends the expected requests, so drivers are tested without hardware in
  CI.
- Compact transcripts of real traffic are committed with the device, in
  `devices/<device>/fixtures/`; each says where it came from, the date, the firmware if known and
  the scenario. Full captures (hundreds of megabytes) stay local.
- A record transport that wraps a real one and writes a transcript is intended but not written.
- Never commit vendor binaries, installers, decompiled output or vendor application files.

What has been verified for the DLA-32 Plus, and on what basis, is in
[the device's page](../../devices/fnirsi-dla/README.md#what-has-been-verified).

## Fixtures

- `fixtures/captures/`: Signal Detective's generated captures (`1_UART_easy`,
  `2_UART_mystery_baud`, `3_I2C_bus`, `4_SPI_wrong_mode`, `mystery_A` to `mystery_D`) and both
  answer-key files, copied unchanged. Signal Detective is an earlier tool by the same author
  (ISC licence); its behaviour is the reference, and the expectations come from its answer keys
  and tests.
- **FNIRSI's example captures are local only.** `I2C.demo`, `SPI.demo` and `UART.demo` ship with
  DLA_Logic and are FNIRSI's; they must never be committed or published. They live in
  `fixtures/captures/local/`, which is git-ignored. Their tests run when the files are present and
  are skipped with a visible "skipped: FNIRSI example files not present" message otherwise (for
  example in CI).
- `fixtures/formats/`: `.sr` and VCD files for the importer tests, described in
  [fixtures/README.md](../../fixtures/README.md). Every new importer gets small fixtures made by
  the respective tool, with a note on how they were made. Malformed and truncated variants are
  made inside the tests.
- `crates/formats/tests/fuzz.rs` mutates valid inputs of every importer (bit flips, truncation,
  extension, copied and swapped ranges, hostile length fields) from a seeded generator and asserts
  that nothing panics, hangs or asks for an absurd allocation, and that every refusal has a
  reason. `LOGICA_FUZZ_ITERATIONS` (default 300), `LOGICA_FUZZ_SECONDS` and `LOGICA_FUZZ_SEED` set
  the run; a failure prints its seed. A soak:
  `LOGICA_FUZZ_SECONDS=14400 cargo test --release -p logica-formats --test fuzz`.
- `crates/core/tests/fuzz.rs` does the same for `.lacap` reading: valid files (several saves, a compact
  copy, a format 1.1 file with run records) are mutated, also with the index, a channel table, a
  run record or a table's record count, or a chunk changed and its checksum made right again, so
  the damage reaches the code behind the checks. It opens each file, reads every
  channel and saves it again. Same variables; a soak:
  `LOGICA_FUZZ_SECONDS=600 cargo test --release -p logica-core --test fuzz`.
- `devices/fnirsi-dla/protocol/tests/stream_fuzz.rs` takes the packed sample stream of our own gateware
  apart: random, quiet, toggling and long-run signals at 8, 16 and 32 channels (with drops, a trigger
  and a window that starts late) encode and decode back exactly, however the bytes are split;
  flipped bits, wrong checksums, missing, repeated, swapped and garbage blocks, cuts and shifted
  bytes are always refused or reported, with the gap at the right sample; blocks with a right checksum
  and hostile fields never panic. `devices/fnirsi-dla/driver/tests/stream_fuzz.rs` runs the same
  through the driver's feeder. `LOGICA_FUZZ_ITERS` (default 40), `LOGICA_FUZZ_SECONDS`,
  `LOGICA_FUZZ_SEED`; a soak: `CARGO_PROFILE_RELEASE_OVERFLOW_CHECKS=true LOGICA_FUZZ_SECONDS=600 cargo
  test --release -p logica-fnirsi-dla-protocol --test stream_fuzz -- --test-threads=4`.
- `devices/fnirsi-dla/protocol/tests/package_fuzz.rs` does the same for the firmware package: any
  package is read back, a damaged one is always refused, and hostile fields with right checksums
  never panic. Same variables (default 200 cases); a soak as above with `--test package_fuzz`.
- `crates/protocols/tests/robustness.rs`: the streaming decoders and custom protocols (row
  "Robustness" above). `LOGICA_FUZZ_ITERS` (default 12), `LOGICA_FUZZ_SEED`, `LOGICA_FUZZ_SECONDS`,
  `LOGICA_FUZZ_CASE_SECONDS` (the longest one case may take, default 180); a failure prints its seed and
  the command that replays it. A soak: `CARGO_PROFILE_RELEASE_OVERFLOW_CHECKS=true
  CARGO_PROFILE_RELEASE_DEBUG_ASSERTIONS=true LOGICA_FUZZ_SECONDS=14400 cargo test --release -p
  logica-protocols --test robustness -- --test-threads=4`.
- `crates/engine/tests/undo_model.rs`: the history against a model. `LOGICA_UNDO_CASES` (default 16)
  cases of `LOGICA_UNDO_STEPS` (default 40) steps, or `LOGICA_UNDO_SECONDS` for as many cases as fit;
  `LOGICA_UNDO_SEED` runs one case again, `LOGICA_UNDO_FIRST` sets the first seed. A soak of an hour:
  `LOGICA_UNDO_SECONDS=3600 LOGICA_UNDO_STEPS=200 cargo test --release -p logica-engine --test
  undo_model -- --nocapture`.
- `crates/mcp/tests/hardening.rs` (stdio and the tool list) and `crates/mcp/tests/http.rs` (the HTTP
  transport: token, `Origin`, content type, body size, bad JSON) send bad input and malformed
  frames and check that the server answers, says what was wrong and keeps working. Only the first
  has a soak: `LOGICA_MCP_SOAK_ITERATIONS` (default 300) sets the length of its mixed loop, which
  counts what the session holds; `LOGICA_MCP_FUZZ_MESSAGES=1` prints every distinct rejection. A soak:
  `LOGICA_MCP_SOAK_ITERATIONS=2000000 cargo test --release -p logica-mcp --test hardening -- long_mixed
  --nocapture`.
- `devices/fnirsi-dla/fixtures/`: the DLA's USB transcripts.
- `fixtures/formats/lacap/`: a `.lacap` file written by the released v0.2.0, which writes format
  1.0 (described in [fixtures/README.md](../../fixtures/README.md)). The `lacap` tests open it and
  compare its channels, samples and saved session; the other `.lacap` tests write their files with
  the build under test, so they cannot show that a newer build still reads an older file.

## CI (GitHub Actions)

- Rust: format, clippy and tests on Linux; tests also on Windows and macOS; `logica-core` and
  `logica-protocols` built for `wasm32-unknown-unknown`. The toolchain is pinned in
  `rust-toolchain.toml` and bumped deliberately.
- Repository rules ([CONTRIBUTING.md](../../CONTRIBUTING.md)): the workflow `pr-rules` checks
  every PR's title, branch name, commit headers and changelog entry, and reports its size; a job
  tests those scripts and checks that every file holds the same version. A release tag is checked
  before anything is built from it ([RELEASING.md](../../RELEASING.md)).
- The window: the npm job builds, lints and unit-tests it, and the desktop job packages it on
  Linux and Windows, runs the smoke test on the packaged app and the Playwright tests (under a
  virtual display on Linux).

## Manual tests

Checks a person runs by hand because they need a real agent client or hardware. Each says what to
do and what should happen; note the date, the versions and anything that differed in the pull
request that touched the area. The checks of the window (install and file associations, drag and
drop, native dialogs, live view, updates) are not written down yet for the redesigned window.

### A full disk during a capture

`crates/core/tests/write_failure.rs` fills a simulated disk on every run. The engine test
`a_full_disk_ends_the_capture_readable_and_saveable` (`crates/engine/tests/capture_end.rs`) fills a
real one and is ignored unless asked for. On macOS, with a 16 MiB disk image:

```sh
hdiutil create -size 16m -fs HFS+ -volname LogicaFull -layout NONE full.dmg
hdiutil attach full.dmg -mountpoint "$PWD/full" -nobrowse
LOGICA_FULL_DISK_DIR="$PWD/full" cargo test -p logica-engine --test capture_end full_disk -- --ignored
hdiutil detach full && rm full.dmg
```

The capture ends `aborted` with "No space left on device" in `failure`; detection and measurements
work on what was kept, and it saves to another disk. Never point it at a disk other programs use.

### Claude Code through `logica mcp`

Setup: `cargo build -p logica-cli`, then register the binary once:

```
claude mcp add logica -- /path/to/logica/target/debug/logica mcp --headless
```

Use a fresh data folder for a clean run: `LOGICA_DATA_DIR=/tmp/logica-manual claude`.

1. **Tools are offered.** `/mcp` lists `logica` as connected with 14 tools (session,
   list_devices, device, capture, open_file, save_capture, summarize, measure, decoder,
   get_decoded, search, render, show_user, run_command) and the prompts diagnose-bus and
   verify-expected.
2. **A recording.** Ask: "Open fixtures/captures/mystery_C.demo with Logica and tell me what is on
   the wire." Claude opens the file and calls summarize; its answer names I2C on CH4 (SDA) and CH5
   (SCL) at 400 kHz.
3. Ask: "Decode it and read what the EEPROM returned." Claude adds an I2C decoder and finds
   `CALIBRATED 2026` in the third transaction (about 660 ms).
4. Ask: "Mark that for me." Claude calls show_user; the answer gives the marker's time and sample.
5. Ask: "Rename the decoder to EEPROM, then undo that." The session afterwards shows the original
   name and the rename as undone.
6. **A picture.** Ask: "Show me the EEPROM read." Claude calls render and can describe the picture
   (rows from the top: time axis, the marker, CH4, CH5, the decoder).
7. **A device.** With `cargo run -p logica-vla` running, ask: "Capture one second from the virtual
   analyser on channels 0 to 7 and summarize it." Claude connects, captures and finds UART, I2C,
   SPI and PWM.
8. **Errors read as instructions.** Ask Claude to open a file that does not exist; the tool error
   says the file could not be opened and why.
9. **Two agents, one engine.** With the first session still open, start a second Claude Code (or
   another MCP client) with the same `LOGICA_DATA_DIR`. Its session tool shows the first session's
   capture and marker, and its own actions appear as `agent:<its name>`. Closing the first session
   ends the engine; the second then gets "cannot be reached". This is the known limit of a
   windowless engine: it ends with the agent that started it.
10. **Nothing left behind.** After both sessions end, `logica.lock` is gone from the data folder.

### The DLA-32 Plus

Setup: the device on WinUSB (Windows), with nothing to install on macOS, or with the udev rule
on Linux; DLA_Logic closed, PWM0 to PWM3 wired to IN0 to IN3.

0. **The probe.** `cargo run -p logica-fnirsi-dla --example dla_probe` prints the model, id,
   serial, firmware, port, link speed and channel count without starting a capture or switching
   an output. On 2026-12-06 a DLA-32 Plus printed `FNIRSI DLA-32 Plus`, serial
   `0123456789`, port `2`, 5 Gbit/s and id `usb/2`, which checks the placeholder-serial rule on
   hardware.
1. **The driver.** `cargo run --release -p logica-fnirsi-dla --example dla_check` runs Buffer and
   Stream at several rates and channel sets, the whole memory, triggers in both modes and the
   outputs, and reports each check.
2. **The capture before.** `cargo run --release -p logica-fnirsi-dla --example dla_stale`
   drives a different 4-bit code on PWM0 to PWM3 for each capture and says whether the capture is
   that code, with one process per capture or one open for all. On 2026-12-12 on macOS 153
   captures in separate processes and 20 with one open were fresh after the filler fix (#44);
   before it, about one capture in 40 read the one before.
3. **Through an agent.** With `logica mcp --headless`, ask: "List the devices, then capture 100 ms
   from the DLA-32 Plus on channels 0 to 3 at 10 MS/s." The device is listed with its model and
   firmware; the capture arrives. Ask the agent to switch on a PWM output: it is refused with the
   reason (only the person in the app can switch a hardware output).
4. **The vendor app has the device.** Start DLA_Logic, then list devices: no analyser is listed.
   On Windows with WCH's driver bound instead of WinUSB, the message says which driver is in the
   way and how to change it.
5. **Our firmware through an agent, for hours.** On our firmware with the sample-buffer design
   (gateware/memory, `CHECK = 3`) loaded by the bench tool (`dla_fw load`, `dla_fw usb3 stay`;
   the driver does not load a design yet), a script drives `logica mcp --headless` over stdio
   in a loop: `list_devices`, `device` connect (the lease), captures at each rate and width
   with `wait: false` and the session read once a second for the rate, one with a trigger and
   one stopped by hand, then for each capture its state, `failure` and notes (drops, losses,
   the start, the trigger), every channel's edge count from `measure` (`stats`, with `from`
   and `to`) against the design's test pattern (`packed::stream_pattern`) up to the first
   drop, the first edges of a channel by position, a decoder, a marker with undo and redo,
   save, reopen and compare, close; between cycles, with the lease let go, the bench tool's
   relays at the same rates. A drop note names its place in milliseconds to three decimals,
   so the check stops 1 µs before it. The harness lives outside the repository. On
   2026-12-19 (3 h, 73 cycles, 508 captures, 89.5·10⁹ samples, 75.5 GB saved and reopened,
   firmware 0.2.0, design build 96, `logica` from `dcee192`): every capture complete or
   stopped as asked with every edge where the pattern has it, every trigger at its place,
   every save and reopen and every undo and redo equal, no block lost, no resync, no engine
   restart; the engine took 17.6 MS/s at 32 channels, 25 at 16 and 50 at 8 (median), so at
   100 MS/s on 32 channels the analyser's memory held the first 2.5 s and 13.4 % of each
   capture of 3 s was dropped and said; at 16 and 8 channels (3 s each) and at 50, 25 and
   1 MS/s nothing was dropped. Before #183 the engine took under 1 MS/s; why it took no
   more was #203. After its fixes (#211, #214, #218 to #221), on 2026-12-20 with the same
   firmware and design and `logica` from `059ba66`, one capture of 60 s (6·10⁹ samples) at
   100 MS/s on 32, 16 and 8 channels each: every sample kept (none dropped, none lost), the
   session's count rising 99.99 to 100.01 MS/s every second, the edges of channels 0, 3, 12
   and 31 (those in the width) as the pattern has them; the engine used 1.4, 1.1 and 0.6 cores and at most 0.7 GB.

The DLA-16 Plus path is covered by the replay tests with a synthetic `DL16` reply (16 channels,
one trigger level, the 16-channel rate limits, the placeholder-serial identity and a full
16-channel Buffer capture). It has not been run on hardware. `dla_probe` should print
`FNIRSI DLA-16 Plus` and 16 channels; `dla_check` adapts to the model: the 32-channel and
two-level checks on a DLA-32 Plus, the 16-channel and one-level checks on a DLA-16 Plus. The
DLA-16 run is still to be done.
