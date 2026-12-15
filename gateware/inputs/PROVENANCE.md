# Provenance: inputs

Rule: [docs/development/clean-room.md](../../docs/development/clean-room.md#firmware-and-gateware).
Everything here is our own design under Apache-2.0, written new.

## What was looked at

Written on 2026-12-15 by an AI agent (Claude) at the maintainer's request ("continue to make
fast progress"); the maintainer said yes to driving the PWM outputs on the bench. No vendor
bitstream, dump or disassembly was read, and no source file of another project was opened to
write it.

- **Our stream design's core** (`gateware/stream/rtl/stream_core.v`), which it uses unchanged,
  with our packer and sender.
- **[pinout.md](../../devices/fnirsi-dla/docs/pinout.md)**: the input pairs as measured on a
  DLA-32 Plus, and the threshold's two pins and the four PWM outputs from the open project's
  list, as recorded there.
- **[fpga-design.md](../../devices/fnirsi-dla/docs/fpga-design.md)**: that the threshold is an
  11-bit PWM filtered to a level and that the open design reads the inputs as 3.3 V CMOS, as
  recorded there.

The sweep, the layout of its samples, the test signals, the testbench and the host's counting
are ours.

## On a device (2026-12-15)

Built on the maintainer's build server (Pango Design Suite 2024.2-SP2) and loaded by the same
agent with `dla_fw load`, without a flash write, into the maintainer's DLA-32 Plus with PWM
outputs 0 to 3 wired to inputs 0 to 3, running our firmware with the relay. Read with
`dla_fw usb3 inputs`; afterwards the flash's design was loaded again with `dla_fw supply
reload`.
