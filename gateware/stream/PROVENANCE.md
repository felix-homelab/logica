# Provenance: stream

Rule: [docs/development/clean-room.md](../../docs/development/clean-room.md#firmware-and-gateware).
Everything here is our own design under Apache-2.0, written new.

## What was looked at

Written on 2026-12-15 by an AI agent (Claude) at the maintainer's request ("continue the
work"). No vendor bitstream, dump or disassembly was read, and no source file of another
project was opened to write it.

- **Our packer** (`gateware/packer`) and **our send design's sender** (`gateware/send`), which
  it uses unchanged, and the layout of the packed stream
  ([packed-stream.md](../../devices/fnirsi-dla/docs/packed-stream.md)).
- **[firmware/hspi-research.md](../../firmware/hspi-research.md)** and what the device showed
  of the link, as for the send design.
- **[pinout.md](../../devices/fnirsi-dla/docs/pinout.md)** for the pins; the constraints are
  the send design's.

The sampling, the test pattern, the counting and telling of dropped samples, the two block
buffers, the probe and the testbench are ours.

## On a device (2026-12-15)

Built on the maintainer's build server (Pango Design Suite 2024.2-SP2) and loaded by the same
agent over USB with `dla_fw load`, without a flash write, into the maintainer's DLA-32 Plus,
which runs our firmware with the HSPI receiver. The blocks were read with `dla_fw hspi blocks`
and the probe with `dla_fw hspi lines`; afterwards the flash's design was loaded again with
`dla_fw supply reload`. The light was not looked at.

Two builds that are not committed were loaded the same way: one that counts the MCU's clock
against the oscillator, and the send design clocked from the MCU's clock. To find the name of
Pango's output DDR primitive a build script that builds nothing listed the names of the
suite's files on the build server; no file of the suite was opened, and none of its guides
was read.

## The PLL (2026-12-16)

At the maintainer's word ("you can use the suites library files"), build scripts that build
nothing listed the suite's primitive files on the build server and printed, from the
simulation models of `GTP_PLL_E1` and `GTP_PLL_E3`, the lines that declare the module, its
parameters and its ports, and from `GTP_PLL_E1` the lines that relate the VCO's period to
the input's and the ratios. The models are Pango's and say that they are not to be
reproduced; nothing of them is in this repository. Facts taken: `GTP_PLL_E1` is the PLL of
the PGL22G (`SIM_DEVICE` "PGL22G"); the names of its parameters and ports; that the VCO's
period is the input's times `RATIOI` over the feedback divider, an output's the VCO's times
its own ratio, and a duty of the ratio half and half. That the result is 100 MHz the suite
itself confirmed: it inferred the clock on `CLKOUT0` with a 10 ns period. `sample_clock.v`
was then written from those facts; `GTP_CLKBUFG` (a global clock buffer, an input and an
output) is named after a model whose module line was read the same way.
