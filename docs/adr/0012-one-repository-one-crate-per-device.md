# ADR 0012: One repository for host software, firmware and gateware; one crate per device

Status: accepted (December 2026)

## Context
The first code base kept every device in one `drivers` crate (the FNIRSI DLA, the virtual
analyser, the synthetic device and the USB transport together), the importers inside `core`, and
the virtual analyser program under `tools/`. The device boundary was a convention.

The project's main goal is now the FNIRSI DLA: software first, later an own bootloader, MCU
firmware and FPGA design. Firmware and host driver must agree on one wire protocol. Other devices
(FX2 analysers) remain possible.

## Decision
- **One repository** holds the host software, and later the firmware (`firmware/`) and the FPGA
  design (`gateware/`), each with its own toolchain and CI job. They share one version and one
  release (RELEASING.md).
- **One folder per device** under `devices/`, with up to three parts:
  - `protocol/`: the wire format as a small crate with no dependency on the rest of the
    workspace, so firmware can use the same definition as the host driver;
  - `driver/`: the host driver crate;
  - `docs/`: the protocol facts, the provenance note and what is known about the hardware; and
    `fixtures/` for the device's replay transcripts.
- **`crates/device`** (`logica-device`) holds what every driver needs: the driver interface, the
  USB `Transport` trait, the real transport and the replay transport. Drivers depend on it and on
  `logica-core`, never on the engine.
- **`crates/formats`** (`logica-formats`) holds the importers for other tools' files and the
  file access on real disks. `.lacap` stays in `logica-core`, because it is the capture store's
  own on-disk form (ADR 0005).
- `crates/core` and `crates/protocols` keep their rule: no I/O, and they build for WebAssembly.

Options considered: separate repositories for firmware and gateware (cleaner separation, but the
wire protocol would have to be kept in step across repositories and releases); one drivers crate
with devices behind cargo features (fewer crates, but the boundary stays a convention and firmware
cannot depend on one device's protocol alone).

## Consequences
- A new device is a new folder; nothing in the other devices changes. The engine registers each
  driver in one place.
- The DLA's protocol crate is the single definition of the frames for both ends once firmware
  exists. Today it is a normal `std` crate; making it `no_std` is part of the firmware work.
- More crates in the workspace, each small.
- `firmware/` (Rust) and `gateware/` (Verilog, Pango Design Suite) were empty when this was
  decided; what they hold now is in their READMEs.
- A person who only wants the host software still clones the firmware sources; accepted, they
  are small next to the fixtures.
