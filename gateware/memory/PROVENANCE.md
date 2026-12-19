# Provenance: memory

Rule: [docs/development/clean-room.md](../../docs/development/clean-room.md#firmware-and-gateware).
This records where the facts of the plan come from, and how the controller and the model of
the memory were written.

## The controller and the model (2026-12-16)

`rtl/ddr3_fifo.v` and `sim/ddr3_model.v` were written by an AI agent (Claude) from the rules of
DDR3 as JEDEC's standard for it states them (the commands, the start-up, the mode registers'
fields, the timings of DDR3-800 and of a 4 Gbit part with a 2 KB page) and from the facts of
the part in our own documents. No controller or model of another project, and none of the
suite's, was opened; the two check each other, and the testbench checks the data.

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
    and `GTP_DDRPHY` a hard controller and PHY; the plan does not use the last two.

- **A probe build** (build 82, not committed) instantiated `GTP_PLL_E1`, `GTP_IOCLKBUF`,
  three `GTP_ISERDES` in `IDES8` and a `GTP_OSERDES` in `OSER8` on the memory's pins with
  `SSTL15_I`; the suite placed and routed it. The port and parameter names used are the ones
  printed above.

- **Three more lookups** (builds 83 to 85) printed, of the PLL's model `GTP_PLL_E1`, its
  parameter lines and the lines of its first output divider where the phase is applied; of
  `GTP_OSERDES` its parameter lines. Facts taken: an output's fine phase (`STATIC_PHASEn`,
  0 to 7) picks one of eight phases of the VCO, so it moves the output in eighths of the VCO's
  period; its coarse phase (`STATIC_CPHASEn`, 2 to 513) holds the output's divider back by
  that many VCO periods less 2; and the phase is applied only with `PHASE_ADJUSTn_EN` set.
- **A lookup of the serialiser and deserialiser** (build 86) printed chosen line ranges of the
  models of `GTP_OSERDES` and `GTP_ISERDES` where the bits are shifted. Facts taken: in
  `OSER8` the eight bits leave two in each period of the I/O clock, `DI[0]` first and `DI[7]`
  last, and `TI[k]` holds the tristate of bits 2k and 2k+1; in the memory modes the bits leave
  on a separate `OCLK`. In `IDES8` the input is taken on both edges of `DESCLK` and the first
  bit taken comes out at `DO[0]`.
- **A lookup of the strobe circuit** (build 89) printed, of `GTP_DDC_E1` and `GTP_DLL`, the
  lines that assign their clock outputs. Facts taken: `WCLK` is the write clock's source
  through a delay line of 128 taps at `DELAY_STEP0`; `WCLK_DELAY` the same source delayed by
  `DELAY_STEP1` (the DLL's) and an offset; the source is `CLKB` in full rate and the I/O clock
  on `CLKA` otherwise; `DQSI_DELAY` is the read strobe through such a line.
- **Trial builds of our own design** (builds 87, 88 and 90 to 96, not committed), whose
  messages and reports from the suite gave: an I/O clock buffer drives the I/O of its own clock
  region only, and the memory's pins lie in two, (X0,Y0) and (X0,Y1), whose rows the suite's
  clock report lists; only the PLL's `CLKOUT0` reaches the I/O clock buffers (`CLKOUT1` is
  refused), and one output may feed two; the strobe circuit's `WCLK` may drive only a
  serialiser's `OCLK`, and its `GATE_IN` and `GATE_OUT` must both be wired, `GATE_OUT` to an
  I/O cell; the I/O delay may sit in an output's path, between a serialiser and the pin.
- **A lookup of the I/O delay** (build 99) printed its model's lines 40 to 90. Facts taken:
  `LOAD_N` low loads `DELAY_STEP`; a falling edge of `MOVE` moves the delay a step, down with
  `DIRECTION` 1 and up with 0, and not past its ends; `DELAY_DEPTH` is 7 or 4.
- **A lookup of the PLL** (build 104) printed its model's parameter and port lines: each
  output's phase can move while running (`DYNAMIC_PHASEn_EN`, `PHASEn[2:0]` in eighths of the
  VCO's period, `CPHASEn[9:0]` in whole periods). Not used yet.
- **A lookup of the I/O's clock primitives** (build 113) printed the parameter and port lines
  of the suite's `GTP_IOCLK*`, `GTP_DLL*` and `GTP_DDC*` models. Fact taken and used:
  `GTP_IOCLKDIV` divides an I/O clock by 2, 3.5, 4 or 5 (`DIV_FACTOR`), with `CLKIN`, `RST_N`
  and `CLKDIVOUT`; builds 114 to 117 placed it (`IOCKDIV_6_65`) on the memory clock's buffer.
- **The bench design on a DLA-32 Plus** (build 98, loaded from the bench as the other designs
  are): the sweep in README.md, read through the driver's `dla_capture`.

- **A lookup of how the I/O cells start** (2026-12-19, build 94 of the new build server, at
  the maintainer's word that the suite's library files may be read for facts) printed, of the
  models of `GTP_IOCLKBUF`, `GTP_IOCLKDIV`, `GTP_OSERDES` and `GTP_ISERDES`, the lines that
  declare them and the lines with chosen words (reset, count, gate, the clocked blocks). The
  script and its output stayed in the agent's scratch folder. Facts taken and used for the
  gated start (`rtl/memory_clocks.v`) and the stand-ins in `sim/start_models.v`, which are our
  own: the serialiser and the deserialiser each count the edges of their I/O clock (`SERCLK`,
  `DESCLK`) in a counter of their own, cleared while `RST` is high (and by the global reset),
  armed by the first rising edge after it lets go and counting from the next; in 1:8 they
  take their word at one count of it (the serialiser from what `RCLK` registered). The
  divider counts its `CLKIN` the same way from `RST_N`, asynchronously cleared. With
  `GATE_EN` "TRUE" the I/O clock buffer takes `DI` on falling edges of `CLKIN` through two
  registers and lets `CLKIN` through while they hold it high.

No guide of the suite was read. Which of these primitives the PGL22G has, and at which
clock rates, is to be confirmed by a build before the design depends on it.
