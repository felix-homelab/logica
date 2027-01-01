<p align="center">
  <img src="assets/logo/logica-icon.svg" width="88" height="88" alt="Logica logo: a signal trace that draws the letter L">
</p>

<h1 align="center">Logica</h1>

<p align="center">
  <b>An open-source logic analyser and protocol decoder, with an MCP server for AI agents.</b><br>
  Capture, decode and measure digital signals in a desktop app, on the command line,<br>
  or let an AI agent such as Claude Code do it next to you while you watch.
</p>

<p align="center">
  <a href="https://github.com/felix-homelab/logica/releases/latest"><img src="https://img.shields.io/github/v/release/felix-homelab/logica?label=release&color=4cc2a8" alt="Latest release"></a>
  <a href="https://github.com/felix-homelab/logica/actions/workflows/ci.yml"><img src="https://github.com/felix-homelab/logica/actions/workflows/ci.yml/badge.svg?branch=main" alt="CI status"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/licence-Apache--2.0-4cc2a8" alt="Licence: Apache 2.0"></a>
  <img src="https://img.shields.io/badge/runs%20on-Windows%20%C2%B7%20macOS%20%C2%B7%20Linux-4cc2a8" alt="Runs on Windows, macOS and Linux">
  <img src="https://img.shields.io/badge/engine-Rust-4cc2a8" alt="The engine is written in Rust">
</p>

<p align="center">
  <a href="#download"><b>Download</b></a> ·
  <a href="#try-it-in-two-minutes-without-hardware">Try it without hardware</a> ·
  <a href="#use-it-with-an-ai-agent-mcp">Connect an AI agent</a> ·
  <a href="#documentation">Documentation</a>
</p>

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: light)" srcset="docs/images/logica-capture-light.png">
    <img src="docs/images/logica-capture-dark.png" width="900" alt="The Logica logic analyser window: a capture with decoded protocol data under the signal traces">
  </picture>
</p>

## Why Logica

- **It tells you what is on the wires, and why.** Logica finds UART, SPI, I²C, CAN and more by
  itself and gives its evidence in plain words: "the shortest pulse is 8.68 µs, which is
  115200 baud; 43 frames, no framing errors".
- **AI agents are first-class users.** A built-in [MCP](https://modelcontextprotocol.io) server
  gives an agent the same tools you have: capture, decode, search, measure, render a picture.
  It works in your session, every action is recorded under its name, and you can undo it.
- **Open software for the FNIRSI DLA-16 Plus and DLA-32 Plus.** Buffer and Stream capture up to
  1 GS/s, the hardware trigger and the PWM outputs, without the vendor program. An open
  bootloader, firmware and FPGA design are being built in this repository. All three are out as
  [releases](docs/user/dla-firmware.md), and support both models.
- **Long captures stay small and quick.** Captures are stored as changes, not samples: in our
  [benchmarks](docs/development/benchmarks.md) five billion samples on eight channels are a
  14.5 MB file.
- **Your existing captures open.** sigrok and PulseView `.sr`, VCD and FNIRSI `.demo` files, and
  Logica's own single-file `.lacap`.
- **No hardware needed to start.** A virtual logic analyzer generates UART, I²C, SPI, PWM and
  ADC signals to capture and decode.

## Features

| Area | What you get |
|---|---|
| **Protocol decoders** | UART, SPI, I²C, I²S, CAN, JTAG, SWD and PWM; NEC infrared, DHT sensors, WS2812 LEDs, 1-Wire and DMX512; your own protocols described as JSON. [Details](docs/user/decode.md) |
| **Detection and analysis** | Protocols found automatically, with the evidence in plain words; bus grouping; frequency, period, duty cycle and pulse widths; a byte analyser; search over edges, decoded data and values |
| **Virtual analog channels** | The quantity behind digital data as a curve: an ADC read over SPI, I²C or a parallel bus, a PWM level, a PDM bitstream, and math on those |
| **Live capture** | Capture and decode while the data arrives, from one device or several lined up in one capture. [Details](docs/user/capture.md) |
| **FNIRSI DLA-16/32 Plus** | Buffer and Stream capture from 1 MS/s to 1 GS/s, the threshold, a hardware trigger (16 levels on the DLA-32 Plus, one on the DLA-16 Plus) with a chosen position, and the four PWM outputs (switched only by the person). On Windows it needs the WinUSB driver. [Details](devices/fnirsi-dla/README.md) |
| **AI agents (MCP)** | Tools to open, capture, decode, search, measure, render a range as an image and point things out to you; every agent action is recorded and can be undone. [Details](docs/user/mcp.md) |
| **Desktop app** | A dark and a light theme, captures in tabs, decoded data inside the signal rows, cursors and markers, a minimap, a command palette (Ctrl+K) and a keyboard shortcut for everything |
| **Files** | Opens FNIRSI `.demo`, sigrok `.sr` and VCD; saves `.lacap`, a single-file format that survives an interrupted save. [Details](docs/formats/README.md) |
| **Command line** | `logica inspect`, `logica convert`, `logica open`, `logica mcp`. [Details](docs/user/cli.md) |

## Download

Get the latest release from the
[Releases page](https://github.com/felix-homelab/logica/releases/latest). Its version stands in the
file names where this table has `X.Y.Z`:

| System | Desktop app | Command line only |
|---|---|---|
| **Windows** (x64) | `Logica-Setup-X.Y.Z.exe` | `logica-X.Y.Z-windows-x64.exe` |
| **macOS** (Apple silicon) | `Logica-X.Y.Z-arm64.dmg` | `logica-X.Y.Z-macos-arm64` |
| **Linux** (x64) | `Logica-X.Y.Z.AppImage` | `logica-X.Y.Z-linux-x64` |

`SHA256SUMS` is there to check a download. The installers carry no certificate that says who made
them, so your system asks once whether you trust them; [install](docs/user/install.md) says what to
click, and how to set up the analyser (nothing on macOS, the WinUSB driver on Windows, a udev rule
on Linux).

## Try it in two minutes, without hardware

The repository holds practice captures, some of them puzzles. In a clone of it, ask Logica
what one of them is:

```console
$ logica inspect fixtures/captures/3_I2C_bus.demo
3_I2C_bus.demo
  Source     FNIRSI DLA_Logic .demo file, session "DLA32_Plus"
  Length     10,000,008 samples at 10 MS/s: 1 s
  Channels   2: CH1 (SCL), CH2 (SDA)
  In file    a i2c decoder (scl on CH1 (SCL), sda on CH2 (SDA)), set up in the program that saved it
```

For live signals, start the virtual analyser. It behaves like a streaming logic analyser and
generates UART, I²C, SPI, PWM, ADC readings, clocks and noise:

```sh
cargo run -p logica-vla
```

The app and any connected agent then find it as a device and can capture from it. Its signals
are configurable: [devices/virtual/analyser](devices/virtual/analyser/README.md).

## Use it with an AI agent (MCP)

Logica is an MCP server for hardware debugging. Add it to Claude Code, or to any MCP client that
can start a stdio server:

```sh
claude mcp add logica -- /path/to/logica mcp --headless
```

Then ask in your own words:

> Open fixtures/captures/mystery_A.demo, find out what is on the wires, decode it and tell me
> what is being sent.

The agent gets a small set of task-shaped tools (`list_devices`, `capture`, `summarize`,
`decoder`, `get_decoded`, `search`, `measure`, `render`, `show_user` and a few more), and answers
that lead with the result and include exact sample positions for the next step.

- `--headless` runs the engine without the window. Without it, `logica mcp` works in the running
  app, where you see every step and can stop the agent.
- An agent can capture, but it can never switch a hardware output: the PWM outputs are off by
  default and only the person at the app turns them on.
- The server listens on your machine only.

<p align="center">
  <img src="docs/images/logica-agent-activity.png" width="760" alt="Logica's activity panel listing what an AI agent did in the capture, with undo and a button to stop agent actions">
</p>

Details: [MCP](docs/user/mcp.md).

## Supported hardware and file formats

| | Supported |
|---|---|
| **Logic analysers** | **FNIRSI DLA-32 Plus**: tested for capture on Windows 11 and macOS (Apple silicon); Linux not yet run with this driver.<br>**FNIRSI DLA-16 Plus**: supported; with FNIRSI's firmware tested against recorded USB traffic, not yet on hardware; with Logica's, a trial build ran on one.<br>**Virtual analyser** `logica-vla`: every system |
| **Open** | `.lacap`, FNIRSI `.demo`, sigrok `.sr`, VCD |
| **Save and export** | `.lacap`; virtual analog values as CSV |

Logica writes firmware only to an analyser that has Logica's own bootloader, which Logica does not
install, and only when the person confirms it in the app (ADR 0016, 0019). What Logica's own
firmware is and takes: [the DLA-32 Plus page](docs/user/dla-firmware.md). What is known about the FNIRSI hardware (a Pango PGL22G FPGA
with 512 MB of DDR3), the official update package and the ways to dump the device is written
down: [firmware](devices/fnirsi-dla/docs/FIRMWARE.md) ·
[dumping](devices/fnirsi-dla/docs/DUMPING.md) · [USB protocol](devices/fnirsi-dla/docs/PROTOCOL.md).

Logica's own firmware and FPGA design against FNIRSI's on the DLA-32 Plus, in short. The full
comparison, with what was and was not measured, is in
[PERFORMANCE.md](devices/fnirsi-dla/docs/PERFORMANCE.md). Measured on one analyser: side by side on
2026-12-27 and 29 with an older image of ours, and the released DLA firmware 0.1.0 alone on
2026-12-30 and 31. The newest firmware is 0.1.1, with the same FPGA design as 0.1.0; it also takes a
PWM change during a capture.

| | FNIRSI's (as delivered) | Logica's own (0.1.0) |
|---|---|---|
| Loss with real signals, 2 to 32 channels | none | none |
| Stream, highest rate offered | 1 GS/s on 2 channels to 50 MS/s on 32 | the same |
| Loss reported | no | yes |
| Trigger edge in a stream | samples 1 to 31 in 37 of 40 captures, 3 without it at the start | sample 32 every time |
| Stop | 0.5 s (Logica's own wait) | 0.04 s at most (older image) |
| Threshold | -5 to +5 V | -5.1 to +5.1 V |
| Buffer mode, USB 2 | yes | no |
| PWM change during a capture | yes | yes from 0.1.1, with Logica 0.5.0 or later |
| DLA-16 Plus | yes (not run with Logica) | supported; the release's own package has not run on that model |
| Inputs stuck after plugging in | none in 8 of 8 | none in 10 of 10; a wire above about 2 V can still do it ([#449](https://github.com/felix-homelab/logica/issues/449)) |

Want another analyser supported? [Writing a driver](docs/development/drivers.md) says how; a
driver is one crate under `devices/`.

## How it works

```mermaid
flowchart LR
  P[You] --> W[Logica window<br/>Electron · React]
  A[AI agent] -->|MCP| E
  W --> E[Logica engine<br/>Rust]
  C[logica command line] --> E
  E --> F[Capture files<br/>.lacap · .sr · VCD · .demo]
  E --> D[Analysers<br/>FNIRSI DLA-16/32 Plus · virtual]
```

The window, the command line and every connected agent share one engine, so they see the same
captures, decoders and markers. Everything is a command in the engine first; the window and MCP
are clients of it ([architecture](docs/architecture.md)). The core of the engine does no I/O and
builds for WebAssembly.

## Command line

```sh
logica inspect capture.sr            # what a capture holds; --json for the full summary
logica convert capture.vcd out.lacap # any format Logica reads to .lacap
logica open out.lacap                # open it in the app
logica mcp --headless                # MCP over stdio for an agent
```

More in [docs/user/cli.md](docs/user/cli.md).

## Build from source

You need [Rust](https://rustup.rs) through rustup, and [Node.js](https://nodejs.org) for the
desktop app.

```sh
git clone https://github.com/felix-homelab/logica.git
cd logica
rustup toolchain install     # the Rust version pinned in rust-toolchain.toml
cargo build --release        # the engine and the logica command line
cargo test                   # the tests

npm install
npm start                    # the desktop app; the first run downloads Electron
```

More in [docs/development/building.md](docs/development/building.md).

## Questions

**Is Logica a replacement for FNIRSI's DLA_Logic software?**
For capturing and decoding with a DLA-16 Plus or DLA-32 Plus, yes: it drives the analyser's
own firmware over USB. It writes firmware only to an analyser that has
[Logica's own bootloader](docs/user/dla-firmware.md).

**Does it work with sigrok or PulseView captures?**
It opens `.sr` session files and VCD. Logica is its own code base under Apache-2.0 and shares no
code with sigrok, PulseView or DSView ([clean-room rule](docs/development/clean-room.md)).

**Which AI agents can use it?**
Any client that speaks the Model Context Protocol, over stdio or HTTP on the local machine. The
examples use Claude Code.

**Can an agent damage my board?**
An agent can read and capture. Everything that drives a pin is refused to agents by the engine
and needs your confirmation in the app.

**Does it work on Linux and macOS?**
The app, the decoders, the file formats and the virtual analyser do. Capture from the DLA-32
Plus is tested on Windows 11 and macOS (Apple silicon); Linux has not been run with this driver
yet, and reports from other systems are welcome.

## Repository layout

```
crates/      the engine: core, protocols, formats, device, engine, mcp, cli, node
devices/     one folder per device: fnirsi-dla, virtual, synthetic
apps/        the desktop app (Electron, React, TypeScript)
packages/    the generated TypeScript API and the UI components
firmware/    a bootloader and MCU firmware for the DLA
gateware/    FPGA designs for the DLA: the released capture design, and designs for the bench
bench/       a test board that gives an analyser known signals
fixtures/    capture files for the tests
docs/        user guide, architecture, file formats, development, decisions
```

## Documentation

- For users: [install](docs/user/install.md), [capture](docs/user/capture.md),
  [decode](docs/user/decode.md), [MCP](docs/user/mcp.md), [command line](docs/user/cli.md),
  [Logica's own firmware for the DLA-16 Plus and DLA-32 Plus](docs/user/dla-firmware.md).
- The devices: [FNIRSI DLA-16/32 Plus](devices/fnirsi-dla/README.md), its
  [firmware package](devices/fnirsi-dla/docs/FIRMWARE.md) and
  [dumping guide](devices/fnirsi-dla/docs/DUMPING.md).
- For developers: [architecture](docs/architecture.md), [file formats](docs/formats/README.md),
  [building](docs/development/building.md), [testing](docs/development/testing.md),
  [writing a driver](docs/development/drivers.md), [decisions](docs/adr/README.md).
- Where the project stands, as a tree: [progress](docs/progress.md).
- What changed: [CHANGELOG.md](CHANGELOG.md).

## Contributing and support

- Bugs and ideas: [open an issue](https://github.com/felix-homelab/logica/issues).
- Code and documents: [CONTRIBUTING.md](CONTRIBUTING.md) says how a change gets in. Drivers and
  file importers are built from documented facts only, never from GPL or vendor code
  ([clean-room rule](docs/development/clean-room.md)).
- Security vulnerabilities: report them privately, as [SECURITY.md](SECURITY.md) explains.

If Logica is useful to you, a star helps others find it.

## Licence

Logica is open source under the [Apache License 2.0](LICENSE). Logica is not affiliated with
FNIRSI; product names are used only to say what the software works with.
