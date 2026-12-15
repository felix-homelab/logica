# Provenance: tell

Rule: [docs/development/clean-room.md](../../docs/development/clean-room.md#firmware-and-gateware).
Everything here is our own design under Apache-2.0, written new.

## What was looked at

Written on 2026-12-15 by an AI agent (Claude) at the maintainer's request ("continue, you can
test on device"). No vendor bitstream, dump or disassembly was read.

- **The facts already written down in this repository:**
  [pinout.md](../../devices/fnirsi-dla/docs/pinout.md) for the pins of the MCU link, the
  oscillator, the light and the PWM outputs.
- **Our listen and blink designs** ([../listen](../listen/README.md), [../blink](../blink/README.md)):
  the build script, and the constraints, which are taken over: listen's for the clock, the
  light, the PWM outputs and the 37 inputs, blink's for the four lines the FPGA sends. What
  was looked at for those is in their `PROVENANCE.md`.

The design, the frame, the testbench and the reader of the frames are ours.

## On a device (2026-12-15)

Built on the maintainer's build server (Pango Design Suite 2024.2-SP2) and loaded by the same
agent over USB with `dla_fw load`, without a flash write, into the maintainer's DLA-32 Plus,
which runs our firmware 0.2.0. `dla_fw map` was run against it; afterwards the flash's design
was loaded again with `dla_fw supply reload`. The light was not looked at.
