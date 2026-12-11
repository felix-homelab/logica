# Provenance: blink

Rule: [docs/development/clean-room.md](../../docs/development/clean-room.md#firmware-and-gateware).
Everything here is our own design under Apache-2.0, written new.

## What was looked at

Written on 2026-12-11 by an AI agent (Claude) at the maintainer's request ("let's write the
first FPGA code"). No device was touched for it and nothing was built. No vendor bitstream,
dump or disassembly was read.

- **The facts already written down in this repository:**
  [pinout.md](../../devices/fnirsi-dla/docs/pinout.md) for the pins (the oscillator, the light,
  the PWM outputs, the lines to the MCU) and for which pins FNIRSI's design drives on a
  DLA-32 Plus; [fpga-design.md](../../devices/fnirsi-dla/docs/fpga-design.md) for the 50 MHz
  oscillator and for the light being on while its pin is low.
- **The open firmware project** `megabyte1024/fnirsi-dla-firmware` (MIT), from the maintainer's
  local clone, under the permission of 2026-12-07 to read its full source. Taken from it as
  facts about the tool: the commands its build script gives Pango Design Suite's shell
  (`add_design`, `add_constraint`, `set_arch`, `compile`, `synthesize`, `dev_map`, `pnr`,
  `report_timing`, `gen_netlist`, `gen_bit_stream` and their options, the part and the speed
  grade), and the form of a pin constraint in the suite's constraint files (`define_attribute`
  with `PAP_IO_DIRECTION`, `PAP_IO_LOC`, `PAP_IO_VCCIO`, `PAP_IO_STANDARD`, and `create_clock`).
  Its Verilog was not used: the design, the testbench and the choice of what to drive are
  ours.

Pango Design Suite's own documentation was not available where this was written, which is why
the README lists what has to be checked in the first build.
