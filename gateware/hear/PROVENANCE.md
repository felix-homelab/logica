# Provenance: hear

Rule: [docs/development/clean-room.md](../../docs/development/clean-room.md#firmware-and-gateware).
Everything here is our own design under Apache-2.0, written new.

## What was looked at

Written on 2026-12-15 by an AI agent (Claude) at the maintainer's request ("continue to make
fast progress"). No vendor bitstream, dump or disassembly was read, and no source file of
another project was opened to write it.

- **[hspi-research.md](../../firmware/application/docs/hspi-research.md)**: how the CH569's
  HSPI block sends (request, ready, valid, the frame's words, the CRC, the clock's edges), from
  the chip's datasheet as recorded there.
- **Our send and stream designs** (`gateware/send/rtl/hspi_sender.v`, used unchanged, and the
  stream design's pins and clocks).

The receiver, the echo, the testbench and its model of the block are ours.

## On a device (2026-12-16)

Built on the maintainer's build server (Pango Design Suite 2024.2-SP2) and loaded by the same
agent with `dla_fw load`, without a flash write, into the maintainer's DLA-32 Plus, after the
maintainer said yes to installing the firmware with the send commands. Afterwards the flash's
design was loaded again with `dla_fw supply reload`. The results are in the README.
