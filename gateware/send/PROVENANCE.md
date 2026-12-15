# Provenance: send

Rule: [docs/development/clean-room.md](../../docs/development/clean-room.md#firmware-and-gateware).
Everything here is our own design under Apache-2.0, written new.

## What was looked at

Written on 2026-12-15 by an AI agent (Claude) at the maintainer's request ("continue the
work"). No vendor bitstream, dump or disassembly was read, and no source file of another
project was opened to write it.

- **[firmware/hspi-research.md](../../firmware/hspi-research.md)**, the facts about the MCU's
  HSPI block written down in this repository: the signals, the handshake, the frame, the
  CRC, the seven periods after the ready. Which sources those facts come from is recorded
  there. The CRC and the seven periods come from the open project's design alone.
- **[pinout.md](../../devices/fnirsi-dla/docs/pinout.md)** for the pins.
- **Our tell, listen and blink designs**: the build script and the constraints, which are
  taken over. The data lines are made outputs as well, with blink's drive and slew for the
  lines to the MCU.

The sender, the frames' contents, the credit counting and the testbench with its model of
the receiving end are ours.

## On a device (2026-12-15)

Built on the maintainer's build server (Pango Design Suite 2024.2-SP2) and loaded by the same
agent over USB with `dla_fw load`, without a flash write, into the maintainer's DLA-32 Plus,
which runs our firmware 0.2.0. The request and the ready were stepped through with
`dla_fw line` and `dla_fw ports`; afterwards the flash's design was loaded again with
`dla_fw supply reload`. The light was not looked at. The same day a build with a 20 Hz link
clock was loaded the same way and 43 of its frames were read off the MCU's pins with
`dla_fw sent`.
