# Building

## What you need

- [Rust](https://rustup.rs) through rustup. The version is pinned in `rust-toolchain.toml`;
  `rustup toolchain install` in the repository installs it.
- For the WebAssembly check: `rustup target add wasm32-unknown-unknown`.
- For the bootloader and the firmware (`firmware/bootloader/README.md`,
  `firmware/application/README.md`):
  `rustup target add riscv32imac-unknown-none-elf`. Both targets are in `rust-toolchain.toml`.
- Nothing else for the engine: the USB library (nusb) is pure Rust and needs no C library.
- [Node.js](https://nodejs.org) 24 or newer for the window: `npm install`, then `npm start`
  builds the engine's Node-API module (`crates/node`) and opens the app; the first run downloads
  Electron. The engine, the command line and MCP need no Node.js.

## Build and run

```sh
cargo build                      # every crate
cargo build --release -p logica-cli   # the logica binary, in target/release
cargo run -p logica-cli -- inspect fixtures/captures/mystery_C.demo
cargo run -p logica-cli -- mcp --headless   # MCP over stdio on a windowless engine
cargo run -p logica-vla          # the virtual analyser, for live capture without hardware
```

## Checks

The checks every change must pass ([testing.md](testing.md)):

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test
cargo build -p logica-core -p logica-protocols --target wasm32-unknown-unknown
```

`logica-core` and `logica-protocols` do no I/O and must build for WebAssembly; the last command
checks that.

Test builds are optimised (`profile.dev` in the workspace `Cargo.toml`), so the scale test with
5e9 samples runs in plain `cargo test`.

## Benchmarks

`cargo bench` runs the project's own harness (best of 5, no benchmark crate). Record numbers in
[benchmarks.md](benchmarks.md) with the machine they were measured on.

## The command API contract

The command and event types are defined in Rust in `crates/engine`. A JSON Schema is generated
from them and checked in, and a test fails when it is stale. After changing a command's input or
output types:

```sh
LOGICA_UPDATE_CONTRACT=1 cargo test -p logica-engine --test contract
npm run generate -w packages/api
```

and commit both generated files. `packages/api` holds the schema and the TypeScript types and
client generated from it; `npm install`, then `npm run build`, `npm run lint` and `npm test` check
it. The window (`apps/desktop`) uses them.

## With a real analyser

```sh
cargo run --release -p logica-fnirsi-dla --example dla_check
```

checks the driver end to end against a DLA-16/32 Plus with PWM0 to PWM3 wired to IN0 to IN3;
it follows the model's channel count and trigger levels. `cargo run -p logica-fnirsi-dla
--example dla_probe` prints what the connected analyser reports without starting a capture or
switching an output on. The device needs the setup of
[the device's page](../../devices/fnirsi-dla/README.md#set-up) (WinUSB
on Windows, a udev rule on Linux). The engine looks for USB analysers unless `LOGICA_USB=0` is
set; the engine's tests leave USB off, so an attached analyser does not change what they see.

## Environment variables

| Variable | Meaning |
|---|---|
| `LOGICA_TEST_RELEASES` | A made-up GitHub for the end-to-end tests of the firmware check, with `LOGICA_TEST_SIGNER` as the public key it signs with; a packaged app reads neither. |
| `LOGICA_DATA_DIR` | The data folder (working captures, the lock file, logs) instead of the default |
| `LOGICA_USB=0` | Do not look for USB analysers |
| `LOGICA_GUARD` | The capture guard's limits in bytes, any of `memory-warn=…,memory-end=…,decoded-end=…,disk-warn=…,disk-end=…`; defaults: half and three quarters of the machine's memory, a quarter of it (at most 6 GB) for decoded data, 10 GB and 5 GB free on the working folder's disk |
| `LOGICA_INTAKE` | `poll`: take a running capture's data in between commands, as up to Logica 0.2, instead of on a thread of its own. Only for this release, if the thread causes trouble |
| `LOGICA_VLA` | Where to look for virtual analysers: comma-separated `host:port`; default `127.0.0.1:7171` to `7174` |
| `LOGICA_TEST_FIRMWARE_DEVICE=<ms>` | The app's engine offers a pretend analyser that waits for firmware, for tests of the update dialog; the number is how long a hundredth of its update takes |
| `LOGICA_TEST_DLA=<state>` | The app's engine offers a pretend DLA-32 Plus, for tests of what the window says about its firmware: `runs <firmware>` (`runs Logica 0.1.0`, `runs 1.3`), `usb2 <firmware>`, `no-design <firmware>` or `waits` (in its bootloader). With `dla16 ` before it, a DLA-16 Plus |
| `LOGICA_UPDATE_CONTRACT=1` | Let the contract test rewrite the generated contract |

## Versions

One version for everything, written in the files. Change it only with
`node scripts/set-version.mjs X.Y.Z` in a release pull request ([RELEASING.md](../../RELEASING.md)).
