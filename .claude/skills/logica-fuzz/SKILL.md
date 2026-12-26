---
name: logica-fuzz
description: Run Logica's fuzz, robustness and model tests with their environment variables, replay a failing seed, run a timed soak, and turn a failure into an issue and a regression test.
---

# Fuzz and robustness tests

All are seeded and deterministic. At CI size they run with plain `cargo test`. The files:
`crates/formats/tests/fuzz.rs`, `crates/core/tests/fuzz.rs`, `crates/protocols/tests/robustness.rs`,
`devices/fnirsi-dla/protocol/tests/stream_fuzz.rs`,
`devices/fnirsi-dla/protocol/tests/package_fuzz.rs`, `devices/fnirsi-dla/driver/tests/stream_fuzz.rs`,
`crates/engine/tests/undo_model.rs`, `crates/mcp/tests/hardening.rs`, `crates/cli/tests/hardening.rs`.
Use `--release` for soaks and run a soak at low priority (`nice -n 10`).

| Test | Package and `--test` | Variables |
|---|---|---|
| importers | `-p logica-formats --test fuzz` | `LOGICA_FUZZ_ITERATIONS` (300), `LOGICA_FUZZ_SECONDS`, `LOGICA_FUZZ_SEED`, `LOGICA_FUZZ_DUMP=<dir>` |
| `.lacap` reader | `-p logica-core --test fuzz` | the same four |
| decoders | `-p logica-protocols --test robustness` | `LOGICA_FUZZ_ITERS` (12), `LOGICA_FUZZ_SEED`, `LOGICA_FUZZ_SECONDS`, `LOGICA_FUZZ_CASE_SECONDS` (180), `LOGICA_FUZZ_VERBOSE` |
| packed stream codec | `-p logica-fnirsi-dla-protocol --test stream_fuzz` | `LOGICA_FUZZ_ITERS` (40), `LOGICA_FUZZ_SEED`, `LOGICA_FUZZ_SECONDS` |
| firmware package | `-p logica-fnirsi-dla-protocol --test package_fuzz` | the same three (200 cases) |
| stream feeder | `-p logica-fnirsi-dla --test stream_fuzz` | the same three |
| WeAct replies and stream | `-p logica-weact-la-protocol --test robustness` | `LOGICA_FUZZ_ITERS` (2000), `LOGICA_FUZZ_SEED`, `LOGICA_FUZZ_SECONDS` |
| undo history | `-p logica-engine --test undo_model` | `LOGICA_UNDO_CASES` (16), `LOGICA_UNDO_STEPS` (40), `LOGICA_UNDO_SECONDS`, `LOGICA_UNDO_SEED`, `LOGICA_UNDO_FIRST` |
| MCP server | `-p logica-mcp --test hardening` | `LOGICA_MCP_SOAK_ITERATIONS` (300), `LOGICA_MCP_FUZZ_MESSAGES=1` |

## Run

- Quick: `cargo test -j 4 -p logica-formats --test fuzz` (and so on).
- Soak of N minutes: `LOGICA_FUZZ_SECONDS=$((N*60)) cargo test -j 4 --release -p <package> --test <test>`.
  For decoders and the stream tests keep the debug checks on:
  `CARGO_PROFILE_RELEASE_OVERFLOW_CHECKS=true CARGO_PROFILE_RELEASE_DEBUG_ASSERTIONS=true` before
  the command, and add `-- --test-threads=4`.
- Undo: `LOGICA_UNDO_SECONDS=$((N*60)) LOGICA_UNDO_STEPS=200 cargo test --release -p logica-engine
  --test undo_model -- --nocapture`.
- MCP long loop: `LOGICA_MCP_SOAK_ITERATIONS=200000 cargo test --release -p logica-mcp --test
  hardening -- long_mixed --nocapture`.

## A failure

It prints `seed=<n>` (the importer and `.lacap` tests add `importer=<name>`); the decoder and stream
tests also print the command that replays it. Replay one case:

- importers, `.lacap`: `LOGICA_FUZZ_SEED=<n> LOGICA_FUZZ_ITERATIONS=1 [LOGICA_FUZZ_DUMP=<dir>] cargo test -p ... --test fuzz`
- decoders and stream tests: `LOGICA_FUZZ_SEED=<n> LOGICA_FUZZ_ITERS=1 cargo test -p ... --test ...`
  (a case's seed is the first seed plus its number)
- undo: `LOGICA_UNDO_SEED=<n> cargo test -p logica-engine --test undo_model -- --nocapture`

## Turn it into an issue and a test

1. Replay it until it fails every time; with `LOGICA_FUZZ_DUMP` keep the input out of the repo
   until it is minimal and contains nothing from FNIRSI or a vendor.
2. Open a `type: bug` issue with the `area:` label: command, seed, the failure line, what the rule
   is (panic, hang, absurd allocation, a refusal with no reason), and the likely cause.
3. Branch `bugfix/<issue>-<desc>` (see `logica-pr`). Write the regression test first: a fixed-seed
   or a literal-bytes case in the same test file or the crate's own tests, that fails before the fix.
4. Fix, run the test in its short and soak forms, add the CHANGELOG entry.

A hang or panic found during someone else's task: report it, do not fold the fix into that PR.
