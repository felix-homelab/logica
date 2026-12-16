# memory (planned)

**Nothing here is built yet. This is the plan for using the board's DDR3 as the sample buffer,
and the facts it rests on.** It was brought forward on the maintainer's question
(2026-12-16) whether the DDR3 should take up what the USB link cannot carry for a while.

## Why

Measured on a DLA-32 Plus through the driver (`dla_capture`, stream design, 2026-12-16), after
the host was made fast enough and its reads wait before a capture starts:

- About one capture in ten drops samples in its middle, seconds in, over many places: the
  link's rate sinks for a while (the open "why the stream's rate changes between runs" in
  [progress.md](../../docs/progress.md)). The host keeps up; the analyser does not have room.
- The only room today is the window before the packer (`gateware/stream/rtl/sample_window.v`):
  4,096 samples, 41 µs at 100 MS/s, and the MCU's ring of 16 KB.
- 100 MS/s of 32 channels that change often is more than the link carries (about 70 MS/s of
  the stream design's pattern arrive), and faster sampling later (the inputs' deserialisers,
  1 GS/s) more still.

The memory has 512 MB: at the link's rate, two seconds of stalls; in Buffer mode, seconds of
100 MS/s of 32 channels before a byte has to leave, more with the packed stream's compression.

## What the memory can do here

From [hardware.md](../../devices/fnirsi-dla/docs/hardware.md) and
[pinout.md](../../devices/fnirsi-dla/docs/pinout.md#the-memory-ddr3):

- Micron MT41K256M16TW-107:P, **16 bits wide**, 8 banks, 32K rows, 1K columns, bursts of 8.
- **At 100 MHz only with its DLL off** (8 ns to 7,800 ns clock period): CL = 6, CWL = 6, read
  data one clock earlier than CL and **not aligned with the clock**: the strobe follows it by
  1 to 10 ns (tDQSCK), which can be more than a period. On-die termination off; write
  recovery the greater of 5 clocks and 15 ns; 8,192 refreshes in 64 ms.
- Pins: clock, command, address, `ba[2:0]`, `dm[1:0]`, `dqs[1:0]` and `dq[15:0]` are known on
  the DLA-16 Plus (and very likely the same on the DLA-32 Plus), all SSTL 1.5 V in the open
  design.

At 100 MHz that is **400 MB/s at most**, less refresh (a 4 Gbit part needs 260 ns every 7.8 µs,
about 3 %) and the turns between reading and writing. The link carries 220 to 260 MB/s.

## The shape: a spill buffer, then Buffer mode

- **Not a FIFO that everything passes through.** Writing and reading every byte would need
  twice the link's rate from a memory that has 400 MB/s at most: the stream would be held to
  about 160 MB/s, less than today.
- **A spill buffer.** Samples go to the link as now. When the window fills, the packer's blocks
  go into the memory instead, and every block after them too, so that the order stays; when the
  link is free again the memory is read out to it while it is still written. That bridges
  stalls of up to seconds as long as what comes in and what goes out fit into the memory's
  rate together, which the packed stream's compression makes likely for most signals.
- **Buffer mode.** The packed blocks are written into the memory at whatever rate they come and
  read out afterwards, in the same format and through the same decoder: 100 MS/s of 32 channels
  for seconds, and later rates the link could never carry. The stock device's Buffer mode does
  the same with raw samples.

## The interface, our own

The open project shows that a controller without Pango's memory IP runs this memory on this
FPGA ([fpga-design.md](../../devices/fnirsi-dla/docs/fpga-design.md)); ours is written new,
from the data sheet and the facts below. The suite's hard memory controller and PHY
(`GTP_DDRC`, `GTP_DDRPHY`) are not used: their settings come from Pango's IP generator, whose
output is not ours.

- **Commands and address** from registers on the 100 MHz clock; the memory's clock from an
  output DDR register, so that commands sit in the middle of its period.
- **Writes**: `dq` and `dm` from output serialisers, `dqs` from others a quarter period
  earlier, so that the strobe's edges are in the middle of the data.
- **Reads by oversampling** instead of by the strobe or a delay line: each `dq` and `dqs` pin
  goes into a 1:8 deserialiser on a 400 MHz clock, so 8 samples of each pin come in every
  10 ns. After start-up a written pattern is read back and the sample in the middle of each
  bit is chosen in logic, and the read latency with it; tDQSCK of 1 to 10 ns is then a
  choice among samples, not an analog adjustment. Whether the deserialiser takes 400 MHz on
  these pins is to be checked with a build.

## Steps

1. **A model of the memory for the simulator, our own**: DLL-off timing, CL 6, CWL 6, bursts
   of 8, a tDQSCK that the testbench sets, refresh and the mode registers it is given; and the
   controller's start-up, write and read against it.
2. **A bench design** that starts the memory, writes a pattern through all of it, reads it
   back and sends what it read through the stream core as samples, so that the host checks
   every word as it checks the stream design's pattern.
3. **The spill buffer** in the capture designs, with the drops it saves measured on a device.
4. **Buffer mode**: the start says which mode; the host reads the memory out after the stop.

## Not known

- **The memory's supply**: 1.35 V or 1.5 V decides the pins' standard (SSTL 1.35 or 1.5). The
  board has test points `DDR_VREF` (TP21) and `DDR_VTT` (TP22): half the supply on either,
  0.675 V or 0.75 V, would settle it. A measurement for the maintainer.
- **Whether the memory starts with its DLL off from the first mode register write**: likely
  allowed, not settled ([hardware.md](../../devices/fnirsi-dla/docs/hardware.md)); step 2
  shows it.
- **The deserialiser and serialiser at 400 MHz** on the memory's pins, and the clock tree for
  them: to be checked with the suite before the design depends on it.

Where these facts on the suite's primitives come from is in [PROVENANCE.md](PROVENANCE.md).
