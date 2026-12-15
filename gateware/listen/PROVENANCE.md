# Provenance: listen

Rule: [docs/development/clean-room.md](../../docs/development/clean-room.md#firmware-and-gateware).
Everything here is our own design under Apache-2.0, written new.

## What was looked at

Written on 2026-12-13 by an AI agent (Claude) at the maintainer's request ("let's work more on
the firmware and gateware"). No device was touched for it and nothing was built. No vendor
bitstream, dump or disassembly was read.

- **The facts already written down in this repository:**
  [pinout.md](../../devices/fnirsi-dla/docs/pinout.md) for the pins of the MCU link, the
  oscillator, the light and the PWM outputs. The pins of the MCU link are the open project's
  list for the DLA-16 Plus; checking them on a DLA-32 Plus is what the design is for.
- **Our blink design** ([../blink](../blink/README.md)): the build script, and the constraints
  of the clock, the light and the PWM outputs, which are taken over as they are. What was
  looked at for those is in its `PROVENANCE.md`.
- **The open firmware project** `megabyte1024/fnirsi-dla-firmware` (MIT), from the maintainer's
  local clone, under the permission of 2026-12-07: the port list of its top module, for which
  of the link's lines the FPGA sends and which the MCU sends. Its Verilog was not used.

The design, the testbench and what the light shows are ours.

## The first build (2026-12-15)

Built by an AI agent (Claude) at the maintainer's request on the maintainer's build server,
which runs Pango Design Suite 2024.2-SP2 on Linux, from commit `e4e89fa`; nothing in the
design was changed for it. Read for the README: the build's log, and the reports the suite
wrote beside the bitstream (the pin list, and the list of port settings it chose itself).
The reports and the bitstream are the suite's output and are not committed. No device was
touched.

## On a device (2026-12-15)

Loaded by the same agent, at the maintainer's request ("continue, you can test on device"),
over USB with `dla_fw load`, without a flash write, into the maintainer's DLA-32 Plus, and
`dla_fw scan` run against it. The light was not looked at.
