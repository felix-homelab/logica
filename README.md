# Logica

**An open-source logic analyser and protocol decoder.** Logica is built on two things of equal
weight:

- **First-class support for the FNIRSI DLA-16/32 Plus.** Open software for the analysers today;
  an open bootloader, firmware and FPGA design for them are planned in this same repository.
- **Built for AI agents.** A built-in [MCP](https://modelcontextprotocol.io) server lets an agent
  such as Claude Code capture, decode, search and measure in the same session as you, and you see
  what it does.

> [!NOTE]
> Logica is young and not released yet (version 0.1.0 is in preparation). This repository is a
> restructured continuation of the first code base: the engine, the decoders, the drivers, the MCP
> server and the command line are here and tested. **The desktop window is being rebuilt on a new
> design**: it captures from the FNIRSI DLA and the virtual analyser, opens captures, finds and
> shows protocols, lets you set up decoders, channels and markers, searches and measures,
> adds virtual analog channels, has a command palette and follows what an agent does; a few
> smaller things are still missing there ([what is built](docs/development/ui.md#built-so-far)) and work
> through MCP. Until a release is out, [build it from source](#build-from-source).

## What it does

| Area | What you get |
|---|---|
| **FNIRSI DLA-16/32 Plus** | Buffer and Stream capture from 1 MS/s to 1 GS/s, the threshold, a hardware trigger (16 levels on the DLA-32 Plus, one on the DLA-16 Plus) with a chosen position, and the four PWM outputs (switched only by the person). On Windows with the WinUSB driver. [Details](devices/fnirsi-dla/README.md) |
| **Saleae Logic Pro 16 (in progress)** | Recognised and listed with Saleae's published channels and rates. The driver loads the bitstream and firmware from your installed Logic 2, runs the session and configuration, and has a D0 6.25 MS/s Stream path; the capture start is not yet verified on hardware, and other settings are refused with the reason. [Details](devices/saleae-logic-pro16/README.md) |
| **Firmware and dumping** | The official update package, the PGL22G MBG324 / 512 MB DDR3 hardware and the ways to dump the device are documented; Logica does not flash. [Firmware](devices/fnirsi-dla/docs/FIRMWARE.md) · [Dumping](devices/fnirsi-dla/docs/DUMPING.md) |
| **Protocol decoders** | UART, SPI, I²C, I²S, CAN, JTAG, SWD and PWM; NEC infrared, DHT sensors, WS2812 LEDs, 1-Wire and DMX512; your own protocols described as JSON |
| **Detection and analysis** | Protocols found automatically, with the evidence in plain words; bus grouping; frequency, period, duty cycle and pulse widths; a byte analyser; search over edges, decoded data and values |
| **Virtual analog channels** | The quantity behind digital data as a curve: an ADC read over SPI, I²C or a parallel bus, a PWM level, a PDM bitstream, and math on those |
| **Files** | Opens FNIRSI `.demo`, sigrok `.sr` and VCD; saves `.lacap`, a single-file format that survives an interrupted save |
| **Live capture** | Capture and decode while the data arrives, from one device or several lined up in one capture; a virtual analyser to try it without hardware |
| **AI agents (MCP)** | Tools to open, capture, decode, search, measure, render a range as an image and point things out to you; every agent action is recorded and can be undone |
| **Command line** | `logica inspect`, `logica convert`, `logica open`, `logica mcp` |

## How it works

```mermaid
flowchart LR
  P[You] --> W[Logica window<br/>being redesigned]
  A[AI agent] -->|MCP| E
  W --> E[Logica engine<br/>Rust]
  C[logica command line] --> E
  E --> F[Capture files<br/>.lacap · .sr · VCD · .demo]
  E --> D[Analysers<br/>FNIRSI DLA-16/32 Plus · Saleae (in progress) · virtual]
```

The window, the command line and every connected agent share one engine, so they see the same
captures, decoders and markers. Everything is a command in the engine first; the window and MCP
are clients of it ([architecture](docs/architecture.md)).

## Supported hardware and file formats

| | Today | Planned |
|---|---|---|
| **Analysers** | FNIRSI DLA-16/32 Plus (the DLA-32 Plus tested for capture on Windows 11; its probe and identification run on macOS; Linux not yet run with this driver; the DLA-16 Plus is supported but not run on hardware); the Saleae Logic Pro 16 is **in progress** (recognised and listed, D0 path written, capture start unverified); the virtual analyser `logica-vla` | FX2 / fx2lafw analysers, as the second device |
| **Open** | `.lacap`, FNIRSI `.demo`, sigrok `.sr`, VCD | |
| **Save and export** | `.lacap`; virtual analog values as CSV | `.sr`, VCD and CSV export of captures and decoded data |

## Build from source

You need [Rust](https://rustup.rs) through rustup.

```sh
git clone https://github.com/felix-homelab/logica.git
cd logica
rustup toolchain install     # the Rust version pinned in rust-toolchain.toml
cargo build --release        # the engine and the logica command line
cargo test                   # the tests
```

More in [docs/development/building.md](docs/development/building.md).

## Use it with Claude Code

```sh
claude mcp add logica -- /path/to/logica/target/release/logica mcp --headless
```

Then ask, for example: *"Open ~/captures/board.sr, find the buses, decode them and tell me what
the microcontroller sends to the sensor."* `--headless` runs the engine without the window;
without it, `logica mcp` works in the running app, where you see every step. Details: [MCP](docs/user/mcp.md).

## Try it without hardware

The virtual analyser behaves like a streaming logic analyser and generates UART, I²C, SPI, PWM,
ADC readings, clocks and noise:

```sh
cargo run -p logica-vla
```

An agent connected through `logica mcp` then finds it as a device and can capture from it. Its
signals are configurable: [devices/virtual/analyser](devices/virtual/analyser/README.md).

## Command line

```sh
logica inspect capture.sr            # what a capture holds; --json for the full summary
logica convert capture.vcd out.lacap # any format Logica reads to .lacap
logica mcp --headless                # MCP over stdio for an agent
```

More in [docs/user/cli.md](docs/user/cli.md).

## Roadmap

In this order; nothing here has a date.

1. **The redesigned window** (in progress): the desktop app (Electron, React) on a new design,
   first with what the old window could do, then a device panel for the DLA, a workspace with tabs and dockable
   panels, and deeper analysis views.
2. **First release, 0.1.0**: installers for Windows, Linux and macOS.
3. **FX2 / fx2lafw analysers** as the second device.
4. **Open firmware for the DLA-16/32 Plus**: bootloader, MCU firmware and FPGA design, in
   [`firmware/`](firmware/README.md) and [`gateware/`](gateware/README.md).

## Repository layout

```
crates/      the engine: core, protocols, formats, device, engine, mcp, cli, node
devices/     one folder per device: fnirsi-dla, virtual, synthetic
firmware/    reserved: bootloader and MCU firmware for the DLA
gateware/    reserved: FPGA design for the DLA
fixtures/    capture files for the tests
docs/        user guide, architecture, file formats, development, decisions
```

## Documentation

- For users: [install](docs/user/install.md), [capture](docs/user/capture.md),
  [decode](docs/user/decode.md), [MCP](docs/user/mcp.md), [command line](docs/user/cli.md).
- The devices: [FNIRSI DLA-16/32 Plus](devices/fnirsi-dla/README.md), its [firmware package](devices/fnirsi-dla/docs/FIRMWARE.md) and [dumping guide](devices/fnirsi-dla/docs/DUMPING.md); [Saleae Logic Pro 16](devices/saleae-logic-pro16/README.md) (in progress).
- For developers: [architecture](docs/architecture.md), [file formats](docs/formats/README.md),
  [building](docs/development/building.md), [testing](docs/development/testing.md),
  [writing a driver](docs/development/drivers.md), [decisions](docs/adr/README.md).

## Contributing and support

- Bugs and ideas: [open an issue](https://github.com/felix-homelab/logica/issues).
- Code and documents: [CONTRIBUTING.md](CONTRIBUTING.md) says how a change gets in. Drivers and
  file importers are built from documented facts only, never from GPL or vendor code
  ([clean-room rule](docs/development/clean-room.md)).
- Security vulnerabilities: report them privately, as [SECURITY.md](SECURITY.md) explains.

## Licence

Logica is open source under the [Apache License 2.0](LICENSE). Logica is not affiliated with
FNIRSI; product names are used only to say what the software works with.
