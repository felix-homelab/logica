# Provenance: memory

Rule: [docs/development/clean-room.md](../../docs/development/clean-room.md#firmware-and-gateware).
Nothing of the design is written yet; this records where the facts of the plan come from.

## What was looked at (2026-12-16)

Written by an AI agent (Claude) at the maintainer's questions whether the DDR3 should buffer
what the link cannot carry, and why it should run at only 100 MHz. No vendor bitstream, dump or disassembly was read, and no source
file of another project was opened.

- **Our own documents**: [hardware.md](../../devices/fnirsi-dla/docs/hardware.md) for the
  memory part and what Micron's data sheet says of its DLL-off mode,
  [pinout.md](../../devices/fnirsi-dla/docs/pinout.md#the-memory-ddr3) for its pins,
  [fpga-design.md](../../devices/fnirsi-dla/docs/fpga-design.md) for what the open project's
  design is said to do (its source was not opened).
- **Measurements on a DLA-32 Plus** through the driver, the same day (`dla_capture` with the
  stream design; [the driver's capture](../../devices/fnirsi-dla/driver/src/capture.rs)).
- **The suite's simulation library on the build server**, at the maintainer's word ("you can
  use the suites library files"), as for the PLL ([stream/PROVENANCE.md](../stream/PROVENANCE.md)).
  Two build scripts that build nothing ran on the build server (Pango Design Suite
  2024.2-SP2): the first listed the names of the primitive files and printed, of those for
  input and output, the lines that declare the module, its parameters and its ports; the
  second printed lines with chosen words from the models of the I/O delay, the I/O clock
  buffer and delay, and the serialiser and deserialiser. The scripts and their output stayed
  in the agent's scratch folder; nothing of the models is reproduced here or in any file of
  this repository. Facts taken:
  - `GTP_ISERDES` has the modes `IDDR`, `IMDDR`, `IDES4`, `IMDES4`, `IDES7`, `IDES8` and
    `IMDES8`, the clocks `ICLK`, `DESCLK` and `RCLK`, and 8 outputs; in `IDES8` the input is
    sampled on both edges of `DESCLK` and 8 bits come out on `RCLK`.
  - `GTP_OSERDES` has the modes `ODDR`, `OMDDR`, `OSER4`, `OMSER4`, `OSER7`, `OSER8` and
    `OMSER8`, 8 data and 4 tristate inputs, the clocks `RCLK`, `SERCLK` and `OCLK`.
  - `GTP_IODELAY` has a 7-bit delay setting, loaded or moved up and down at run time; its
    model delays 25 ps a step.
  - `GTP_IOCLKBUF` buffers a clock for the I/O; `GTP_IOCLKDIV` divides one by 2, 3.5, 4 or 5;
    `GTP_IOCLKDELAY` delays one by an 8-bit setting and names the PGL family ("LOGOS").
  - `GTP_DDC_E1` and `GTP_DLL` are the strobe circuits of a memory interface, and `GTP_DDRC`
    and `GTP_DDRPHY` a hard controller and PHY; the plan uses none of them.

- **A probe build** (build 82, not committed) instantiated `GTP_PLL_E1`, `GTP_IOCLKBUF`,
  three `GTP_ISERDES` in `IDES8` and a `GTP_OSERDES` in `OSER8` on the memory's pins with
  `SSTL15_I`; the suite placed and routed it. The port and parameter names used are the ones
  printed above.

No guide of the suite was read. Which of these primitives the PGL22G has, and at which
clock rates, is to be confirmed by a build before the design depends on it.
