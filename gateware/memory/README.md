# memory (planned)

**Nothing here is built yet. This is the plan for using the board's DDR3 as the sample buffer,
and the facts it rests on.** It was brought forward on the maintainer's question
(2026-12-16) whether the DDR3 should take up what the USB link cannot carry for a while, and
aimed at the memory's own speed on the next question: why run it at only 100 MHz.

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

## The memory, and why not 100 MHz

From [hardware.md](../../devices/fnirsi-dla/docs/hardware.md) and
[pinout.md](../../devices/fnirsi-dla/docs/pinout.md#the-memory-ddr3): a Micron
MT41K256M16TW-107:P, **16 bits wide**, 8 banks, 32K rows, 1K columns, bursts of 8, of the
speed grade DDR3-1866; its pins are known on the DLA-16 Plus (and very likely the same on the
DLA-32 Plus), SSTL 1.5 V in the open design.

The open project runs it at 100 MHz. That is possible only with the memory's DLL off, a mode
in which read data is not aligned with the clock (the strobe follows it by 1 to 10 ns) and
which Micron neither tests nor warrants with the normal timings; whether the memory may start
in it is not settled either. With the DLL on the clock period may be 3.3 ns at most: **303 MHz
and up is the memory as specified.** Ours aims there:

| Memory clock | Mode | Peak, 16 bits | What it allows |
|---|---|---|---|
| 100 MHz | DLL off, outside the normal warranty | 400 MB/s | a spill buffer only: writing and reading every byte of a 250 MB/s stream needs 500 MB/s |
| 333 MHz (DDR3-667) | DLL on, as specified | 1.33 GB/s | a FIFO that every block passes through; Buffer mode of raw 32-channel samples at 100 MS/s (400 MB/s) |
| 400 MHz (DDR3-800) | DLL on, as specified | 1.6 GB/s | the same with more room; DDR3's slowest speed bin |

Refresh (260 ns every 7.8 µs for a 4 Gbit part, about 3 %) and the turns between reading and
writing take a part of the peak; at 400 MHz well over 1 GB/s remain.

## The shape

One element, a **FIFO of packed blocks in the memory**, between the packer and the link, with a
**way past it while it is empty** (chosen with the maintainer, 2026-12-16):

- **A block goes straight to the link while the FIFO is empty**, its write queue included, and
  the link has room. When the link stalls, blocks go into the memory; from then on every block
  does, until the memory has been read out to the link, and then they go straight again. So
  the order of the blocks never changes, and only one condition decides it. Stalls of up to
  two seconds at the link's rate no longer drop anything; at 1 GB/s and more, writing and
  reading at once while it drains fits with room to spare.
- **Without the memory, as today.** If the memory does not start or does not calibrate, every
  block goes straight, and the capture works as it does now, with the window alone; the
  capture says so. A capture never depends on the memory for working at all.
- **Buffer mode** is the same FIFO with its reading held until the stop: the blocks go into
  the memory at whatever rate they come and are read out afterwards, in the same format and
  through the same decoder. 100 MS/s of 32 channels for seconds, and later rates the link
  could never carry.

Why not the two other shapes: a FIFO that every block passes through would make every capture
depend on a calibrated memory, and a spill buffer with a path of its own would need a second
mechanism to keep the order where the way past the FIFO needs one condition. The memory is
needed as a FIFO for Buffer mode in any case.

## The interface, our own

The open project shows that a controller without Pango's memory IP runs this memory on this
FPGA ([fpga-design.md](../../devices/fnirsi-dla/docs/fpga-design.md)); ours is written new,
from the data sheet and the facts below. The suite's hard memory controller and PHY
(`GTP_DDRC`, `GTP_DDRPHY`) are not used: their settings come from Pango's IP generator, whose
output is not ours.

- **Clocks**: the PLL makes the memory clock (333 or 400 MHz) for the I/O, through an I/O clock
  buffer, and a quarter of it for the logic; every pin's serialiser or deserialiser turns one
  clock of the logic into four of the memory (1:4, so a burst of 8 is two clocks of the logic
  on 16 pins, 64 bits a clock each way).
- **Commands and address**: from serialisers on the memory clock; the memory's clock from one
  as well, so that commands sit in the middle of its period.
- **Writes**: `dq` and `dm` from serialisers, `dqs` from others a quarter period earlier, so
  that the strobe's edges are in the middle of the data; write levelling for where `dqs`
  meets the clock at the memory.
- **Reads**: a bit lasts 1.25 to 1.5 ns. The I/O has memory modes for its deserialisers
  (`IMDDR`, `IMDES4`, `IMDES8`) and strobe circuits (`GTP_DDC_E1`, `GTP_DLL`) that take the
  data by the strobe; failing those, the per-pin delays (128 steps, 25 ps a step in the model,
  so 3.2 ns) set by a calibration that reads back a written pattern.
- **A fallback** if the fast interface stalls: the same controller at 100 MHz with the DLL off,
  reading by oversampling (1:8 at 400 MHz, a sample chosen in logic), as a spill buffer.

## Steps

1. **A model of the memory for the simulator, our own**: the timings at the chosen clock, CL
   and CWL, bursts of 8, the mode registers, refresh, write levelling, and a strobe delay that
   the testbench sets; the controller's start-up, write and read against it.
2. **A bench design** that starts the memory, writes a pattern through all of it, reads it
   back and sends what it read through the stream core as samples, so that the host checks
   every word as it checks the stream design's pattern.
3. **The FIFO** in the capture designs, first with the way past it switched off, so that every
   block goes through the memory and every capture checks it; then the way past it, with the
   drops it saves measured on a device.
4. **Buffer mode**: the start says which mode; the host reads the memory out after the stop.

## What a first build showed (2026-12-16)

A probe that is not committed (build 82, Pango Design Suite 2024.2-SP2) placed and routed on
the memory's pins: 1:8 deserialisers on `dq[0]` (T8), `dq[1]` (T6) and `dqs[0]` (N6) and an 8:1
serialiser on `ck` (U3), on a 400 MHz I/O clock from the PLL (800 MHz VCO) through
`GTP_IOCLKBUF`, the pins in `SSTL15_I` at 1.5 V. The suite accepted all of it. The 400 MHz
clocks were not constrained, so it says nothing yet of their timing.

## Not known

- **The memory's supply**: 1.35 V or 1.5 V decides the pins' standard (SSTL 1.35 or 1.5). The
  board has test points `DDR_VREF` (TP21) and `DDR_VTT` (TP22): half the supply on either,
  0.675 V or 0.75 V, would settle it. A measurement for the maintainer.
- **How fast the I/O goes** with the memory modes and the strobe circuits, and how those are
  wired: to be found with builds and the suite's models, and on a device.
- **The board's traces** between the FPGA and the memory: whether they hold 400 MHz is shown
  only on a device; 333 MHz is the step back.

Where these facts on the suite's primitives come from is in [PROVENANCE.md](PROVENANCE.md).
