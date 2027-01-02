# Working on this repository

Read `README.md` and [docs/architecture.md](docs/architecture.md) before changing anything, and
the document of the area you touch. The docs say what the code does; if the code needs to differ
from them, update the doc in the same change and say why. Decisions are in `docs/adr/`.
[docs/progress.md](docs/progress.md) is the map of where the whole project stands; a change that
moves a line of it changes it in the same pull request.

## Layout

```
crates/core        data model, capture store, .lacap, measurements, value series (no I/O, wasm)
crates/protocols   bus grouping, detectors, streaming decoders, generators (no I/O, wasm)
crates/formats     importers (.demo, .sr, VCD, own ZIP reader) and files on disk (fs::StdFile)
crates/device      the driver interface, the USB transport (nusb) and its replay transport
crates/engine      sessions, the command API, events, undo history, device leases
crates/mcp         the MCP server    crates/cli   the logica binary    crates/node   Node-API module
devices/fnirsi-dla protocol/ (wire format, kept apart so that firmware can share it), driver/, docs/, fixtures/, bench/
devices/virtual    protocol/, driver/, analyser/ (the logica-vla program), docs/
devices/synthetic  the in-process test device
devices/weact-la/  protocol/ and docs/ of the WeAct Studio Logic Analyzer V2; no driver yet
firmware/          bootloader/ (for the DLA's CH569; installed only by the maintainer), application/ (the MCU firmware, released with the FPGA design as DLA firmware; captures on USB 3 with the design the analyser starts from its flash), emulator/ (runs the built firmware image on the computer without a device and fails when it is too slow for the stream; a step in CI)
gateware/          blink/ (a first FPGA design for the FNIRSI DLA; builds and runs when loaded over JTAG from the bench, not for installing), listen/ (a design that drives no line to the MCU, for mapping pins; built and loaded from the bench), tell/ (a design that reports the levels of the lines from the MCU back to it, which mapped the DLA-32 Plus's MCU pins over USB; built and loaded from the bench), send/ (a design that sends frames with known contents to the MCU over the link, for the firmware's receiver to be written against; built and loaded from the bench, where the MCU receives its frames), packer/ (the encoder of the packed sample stream; a part, simulated against the reference in `devices/fnirsi-dla/protocol`, runs inside stream; a second encoder takes a word of up to eight samples a clock, simulated, for fast; a version of it that sends 128 bits a clock into the memory, simulated, in no design yet), stream/ (a test pattern sampled, packed and sent to the MCU block by block, on a core every capture design shares; built and loaded from the bench, where the host checks every sample), inputs/ (the 32 inputs sampled on that core, with the threshold and test signals on the PWM outputs, also with every block through the DDR3; built and loaded from the bench), hear/ (receives frames from the MCU and echoes them, for the direction settings take; built and loaded from the bench), fast/ (the 32 inputs at 1 GS/s in the I/O, 8 lanes of them from the start's lane map at 250 MS/s, in plain blocks through a FIFO to the stream core, or through the DDR3 with the mode and rate from the start, with the test outputs held off; built and loaded from the bench, where every stock stream mode runs without a drop; its release build, and the DLA-16 Plus's in fast/dla16/, are the designs in the DLA firmware releases), memory/ (the DDR3 as the sample buffer: its controller, simulated against our model of the memory, its PHY, and bench designs that sweep the read settings or the strobes' delays, test the whole memory and send the stream design's blocks through it; built and loaded from the bench, where the memory runs at 400 MHz without a wrong bit); the rest reserved
bench/             weact-h743/ (the logic analyser test board: signals, levels and JTAG for any analyser on the bench; its program runs, all 32 outputs checked with a DLA-32 Plus)
apps/desktop       the Electron app: main process, preload, engine host, renderer
packages/api       generated TypeScript contract    packages/ui   tokens and components
```

## Rules

- The engine is Rust; the window is Electron with React and strict TypeScript (ADR 0002).
- `crates/core` and `crates/protocols` do no I/O of their own (no file system, network, threads or
  clock); what they need is passed in. They must build for `wasm32-unknown-unknown`.
- One crate per device, under `devices/<device>/` (ADR 0012). A driver depends on `logica-device`
  and `logica-core`, never on the engine, and never uses a USB library directly (ADR 0003).
- The renderer is sandboxed with context isolation and no Node; it reaches the engine only through
  the command API exposed by the preload script.
- Every capability is a command in the engine API first (ADR 0001). UI and MCP are clients. Outside
  the app, MCP over HTTP is the only protocol (ADR 0006).
- The command API contract (commands, inputs, outputs, events) is defined once; the TypeScript
  types are generated from it, never written by hand (docs/architecture.md).
- Every mutating command defines its inverse for the undo history; hardware commands need the
  device lease (ADR 0008).
- Time inside the engine is the sample index; seconds only at the edges.
- No new dependency (crate or npm package) without a sentence in the change explaining why.
- The UI is built on headless primitives with our own design tokens and CSS (ADR 0013); no
  ready-made visual theme.
- Copy is plain, sentence case, and explains; detections and problems always say why.
- Hardware outputs (PWM and similar) are safety class `output`: off by default, confirmed by the
  person in the app (never through MCP elicitation). Writing firmware is safety class `firmware`:
  only the person in the app, only to a device that waits in our own bootloader (ADR 0016).
  That is the product. On the development bench an AI agent may switch the DLA's PWM outputs with
  the bench programs, and may install application firmware and FPGA designs after the maintainer
  approved that installation; the bootloader stays the maintainer's (`.claude/skills/logica-bench`).
- Licence is Apache-2.0 (ADR 0009). Never copy, translate or port code from GPL projects
  (libsigrok, sigrok decoders, PulseView, DSView) or vendor software (DLA_Logic). Do not
  open or fetch their source files. Drivers and format importers follow the "facts only" rule in
  `docs/development/clean-room.md` and get a `PROVENANCE.md`.
- Firmware and gateware (`firmware/`, `gateware/`): everything committed is our own code under
  Apache-2.0. The maintainer may read out and study the vendor firmware or bitstream locally as a
  source of facts; dumps, disassembly and vendor binaries are never committed, pasted into
  issues or pull requests, or redistributed, and `PROVENANCE.md` records what was looked at and
  how (`docs/development/clean-room.md`, "Firmware and gateware"). An AI assistant does not start
  such a study on its own; it works from the facts the maintainer wrote down.
- FNIRSI's example captures (`I2C.demo`, `SPI.demo`, `UART.demo`) are local-only fixtures and
  must never be committed (docs/development/testing.md).

Claude Code skills and subagents that carry these rules are in `.claude/` (see
`.claude/README.md`); change them in the same PR as a rule or command they quote.

## Branches, commits and releases

[CONTRIBUTING.md](CONTRIBUTING.md) and [RELEASING.md](RELEASING.md) are the rules; this is the
summary, changed in the same PR as they are.

- Never push to `main` (a ruleset blocks it), never rewrite `main`, `release/*` or a tag, never
  force-push and never delete a remote branch. Bring a pushed branch up to date by merging `main`
  into it. Run the checks of what changed before the first push; until v1.0.0 fix what CI then
  finds with a further commit.
- Branches: `feature/<issue>-<desc>` and `bugfix/<issue>-<desc>` need a GitHub issue;
  `improvement/<desc>` (no behaviour change), `merge/<desc>`, `tmp/<desc>` (never merged).
  Lowercase, digits, `-`, `.`; at most 60 characters.
- Commits and PR titles: Conventional Commits, `<type>(<scope>)!: <subject>`, at most 72
  characters, lowercase subject without a period. Types `feat fix perf refactor docs test build ci
  chore revert`; scopes `core protocols formats device engine mcp node cli dla vla firmware
  gateware desktop ui api ops adr deps release`. The body says why. Substantial AI-written content
  carries a `Co-Authored-By:` footer. PRs are merged with merge commits, so every commit must
  build and have a valid header; fold fix-ups in before merging.
- Every PR adds a `CHANGELOG.md` entry under `## [Unreleased]` (user-facing, present tense, ends
  with the PR number) or carries the `no-changelog` label. Breaking changes (to `.lacap`, the
  command API and MCP, or the CLI) get `!`, a `BREAKING CHANGE:` footer and a `**Breaking:**`
  entry.
- One logical change per PR; CI warns from 400 changed lines of production code.
- The version is one for everything and lives in the files: change it only with
  `node scripts/set-version.mjs X.Y.Z`, in a `chore(release)` PR. Tags `vX.Y.Z` and
  `vX.Y.Z-rc.N` are signed and made by the maintainer only. The DLA has two exceptions. Its
  bootloader's version is in `firmware/bootloader/Cargo.toml`, its changelog beside it, its
  tags are `dla-bootloader-vX.Y.Z` (ADR 0017); a change to its image changes both. Its firmware
  package's version is in `firmware/application/Cargo.toml` and changes in the PR that releases
  the package, its changelog is beside it, and its tags are `dla-firmware-vX.Y.Z` (ADR 0025).
- A PR that adds or renames a CI job updates the required checks in `.github/repo-settings.mjs`.

## Definition of done

- Rust: `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings` and `cargo test` clean.
- TypeScript: `npm run build`, `npm run lint` and `npm test` clean; for a change to the window
  also `npm run test:e2e`.
- Tests for new or changed behaviour, including error and edge cases.
- Report what was verified by tests, what only by eye, and what could not be run (for example
  "needs real hardware").

## Commands

Available: `cargo build`, `cargo test`, `cargo bench` (numbers for
`docs/development/benchmarks.md`), `cargo fmt --all --check`,
`cargo clippy --workspace --all-targets -- -D warnings`,
`cargo build -p logica-core -p logica-protocols --target wasm32-unknown-unknown`;
`cargo build -p logica-dla-bootloader --profile firmware --target riscv32imac-unknown-none-elf`
then `node scripts/firmware-image.mjs <elf> --limit 4096` (the bootloader image and its size,
`firmware/bootloader/README.md`; only the maintainer installs it, never an assistant);
`cargo build -p logica-dla-firmware --profile firmware --target riscv32imac-unknown-none-elf`
then `node scripts/firmware-image.mjs <elf> --limit 61440` (the firmware's image,
`firmware/application/README.md`; likewise installed only by the maintainer, or by an
assistant after the maintainer said yes to that one installation);
`cargo run -p logica-cli -- <subcommand>` (the `logica` binary: `inspect`, `convert`, `open`,
`mcp`; `logica mcp --headless` is MCP over stdio on a windowless engine);
`cargo run -p logica-vla` (a virtual analyser for live capture without hardware,
`devices/virtual/analyser/README.md`);
`cargo run --release -p logica-fnirsi-dla --example dla_check` (the driver against a real
DLA-16/32 Plus with PWM0-3 wired to IN0-3; the check follows the model's channels and trigger
levels and needs hardware); `cargo run -p logica-fnirsi-dla --example dla_probe` (what the
connected analyser reports, without a capture or an output). The toolchain is pinned in
`rust-toolchain.toml`.

Builds and simulations on pds-build go into `felix-homelab/logica`; `felix-homelab/logica-ci` is
for GitHub's release runs alone.

After changing a command's input or output types:
`LOGICA_UPDATE_CONTRACT=1 cargo test -p logica-engine --test contract`, then
`npm run generate -w packages/api`, and commit both generated files.

`npm install`, `npm run build` (also builds the engine's Node-API module and the `logica`
binary for the app), `npm run lint`, `npm test`, `npm start` (the desktop app; the first run
downloads Electron), `npm run test:e2e` (Playwright against the built app; `LOGICA_SHOTS=<dir>`
keeps screenshots), `npm run package` (installers for this OS), `npm run package:dir -w
apps/desktop` then `npm run smoke -w apps/desktop` (the packaged app starts and reaches the
engine). The window is being rebuilt: `docs/development/ui.md` says what it has.

`bash .github/scripts/test-checks.sh` tests the PR and release checks and the scripts in
`scripts/tests/` (a made-up build server on localhost);
`node .github/repo-settings.mjs` shows how the GitHub settings differ from CONTRIBUTING.md (the
maintainer applies them).

A signed tag `dla-bootloader-vX.Y.Z` builds a draft release with the bootloader image instead
(RELEASING.md, "Bootloader releases"); it is published without becoming the latest release.

Releases (RELEASING.md): the maintainer pushes a signed tag `vX.Y.Z` (or `vX.Y.Z-rc.N`) on a
`main` commit whose files hold that version and whose `CHANGELOG.md` has the dated section; the
release workflow checks that and builds a draft GitHub Release.
