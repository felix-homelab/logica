# Provenance: packer

Rule: [docs/development/clean-room.md](../../docs/development/clean-room.md#firmware-and-gateware).
Everything here is our own design under Apache-2.0, written new.

## What was looked at

Written on 2026-12-14 by an AI agent (Claude) at the maintainer's request (the finished
firmware and gateware are to have compression; "yes do it" to starting with it). No device
was touched for it and nothing was built. No vendor bitstream, dump or disassembly was read.

- **Our own layout of the packed stream**
  ([packed-stream.md](../../devices/fnirsi-dla/docs/packed-stream.md)) and its reference
  encoder in `devices/fnirsi-dla/protocol`, both written the same day. The Verilog follows
  that encoder's decisions and is checked against its output.
- **Nothing else.** The open firmware project's packer (`megabyte1024/fnirsi-dla-firmware`,
  MIT) is known to exist from what [fpga-design.md](../../devices/fnirsi-dla/docs/fpga-design.md)
  says about it (a delta and run-length mode per byte); its source was not opened for this,
  and our layout is a different one.

The encoder, the testbench and the vectors are ours.
