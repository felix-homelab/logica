# memory (being built)

**The plan for using the board's DDR3 as the sample buffer, the facts it rests on, and its
first part: the controller, run against a model of the memory in the simulator. Nothing runs
on a device yet.** It was brought forward on the maintainer's question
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
  clock of the logic into four of the memory, which are 8 bits on a pin (1:8, so a burst of 8
  on 16 pins is one clock of the logic, 128 bits). A second memory clock a quarter period late
  is for the write strobe: the PLL sets an output's phase in eighths of its VCO's period, so
  from an 800 MHz VCO a 400 MHz output 90° late is a fine phase of 4.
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

1. **A model of the memory for the simulator, our own**, and the controller against it. Done
   for the commands (below); the pins, write levelling and a strobe delay the testbench sets
   come with the PHY.
2. **A bench design** that starts the memory, writes a pattern through all of it, reads it
   back and sends what it read through the stream core as samples, so that the host checks
   every word as it checks the stream design's pattern.
3. **The FIFO** in the capture designs, first with the way past it switched off, so that every
   block goes through the memory and every capture checks it; then the way past it, with the
   drops it saves measured on a device.
4. **Buffer mode**: the start says which mode; the host reads the memory out after the stop.

## The controller (rtl/ddr3_fifo.v)

A FIFO of 128-bit words: it starts the memory (RESET# 200 µs, CKE 500 µs, the four mode
registers, ZQ calibration), refreshes it every 7.8 µs, and turns the FIFO's writes and reads
into the memory's commands, one in each clock of the logic, for a PHY that is not written yet.
At DDR3-800 it sets CL 6, CWL 5, bursts of 8, the DLL on, 34 Ω drive, no termination.

- Consecutive words go to consecutive bursts: 128 fill a row of a bank, then the next bank,
  then the next row, so that the FIFO walks the banks. A row stays open until another row of
  its bank is due or the memory is refreshed.
- Writes and reads take turns in runs of up to 32 words, because each turn costs the memory
  time (13 memory clocks from a write to a read, 7 the other way).
- Read data comes back from the PHY a fixed time later into a queue of 16 words; a read goes
  out only when its word has room there, so the reader may stop at any time.

[sim/ddr3_model.v](sim/ddr3_model.v) is the memory for the simulator, our own, written from the
rules of DDR3: it takes the controller's commands, times each in the memory's clocks, keeps
the data written and hands it back on a read, and stops with the rule that was broken:
start-up and its waits, the mode registers the rest relies on, per bank tRP, tRC, tRCD, tRAS,
tRTP and write recovery, across banks tRRD, tFAW, tCCD and the turns between writing and
reading, and refresh (all banks closed, tRFC, never more than 8 owed).
[sim/ddr3_fifo_tb.v](sim/ddr3_fifo_tb.v) writes a counter with gaps a seed chooses and checks
that every word comes back in order:

```
bash gateware/memory/sim/check.sh
```

needs Icarus Verilog. Four runs (three seeds, read data after 3, 6 and 12 clocks), each about
half a minute:

- both sides at full speed: 0.90 words a clock together (9,003 in and 8,994 out in 20,000
  clocks), which at 400 MHz is 1.44 GB/s, 0.72 GB/s each way, against the link's 0.25 at most;
- filled to the top: exactly its size (16,384 words in the testbench), then no more;
- emptied: every word back, in order;
- with random gaps and the reader stopping for up to 8,000 clocks at a time: 177,000 to
  191,000 words through, every one in order, with 750 to 800 refreshes on the way.

Twenty-one wrong copies of the controller, each run against the model (2026-12-16): each
timing one clock of the logic short (tXPR, tMOD, tZQinit, tRCD, tRP, tRAS, tWR, tWTR, from a
read to a write, tRFC, tFAW, the reset and CKE waits), refresh a fifth too seldom, CL 5, the DLL
off, the row not compared, a refresh with banks open, the FIFO full a word late, the read
queue overfilled, the bank taken from the wrong bits. Nineteen fail, each with the rule it
broke or the word that came back wrong. Two pass, and are known to: tFAW, because a FIFO that
walks the banks in order never opens four rows within 50 ns; and the reset a clock short,
because the testbench holds the controller in reset for ten clocks first, which the memory
counts as RESET# low too. (tMRD and tRTP are one clock of the logic and cannot be shorter.)
The first run of these found every wait a clock longer than it needed to be; they were made
exact, which took the throughput from 0.87 to 0.90 words a clock.

## The PHY (next)

The part that drives the pins, from the facts in [PROVENANCE.md](PROVENANCE.md); not written
yet. Every pin goes through a serialiser (`OSER8`) or deserialiser (`IDES8`): a clock of the
logic is 8 bit slots on a pin, `DI[0]` and `DO[0]` the first.

- **CK, the commands, the address and DQS on the memory clock; DQ and DM on the one 90° late.**
  CK is `0,1,0,1,…`, so that it rises in the middle of the slot pair a command holds; a command
  fills the first pair of a clock of the logic and a NOP the other three. DQS's edges then fall
  on CK's grid and DQ's changes between them, so that each edge is in the middle of a bit, as
  a write needs.
- **Writes**: the data of a WR in clock n leaves CWL (5) memory clocks after it, in the slots
  of clocks n + 1 and n + 2; DQS with its preamble and postamble, and both driven only then.
  Where exactly the 90° serialiser's slots fall against the others' is learnt by writing and
  reading back, not assumed: a write delay in slots.
- **Reads**: DQ through a delay of its own (128 steps) into a deserialiser on the memory clock.
  A calibration with the memory's multi-purpose register (MR3, which answers a read with a
  fixed `0101…` and needs no write) finds for each pin the middle of its eye, and then where
  in two words of the logic a burst begins; DQS is not used for reading.
- **Write levelling** is left out at first: the memory is the only one on its bus, so CK and
  DQS reach it about together. If writes fail where reads pass, it comes in.
- For the simulator: stand-ins of our own for the serialiser, deserialiser and delay, made
  from the facts, and a model of the memory's pins, with the delays a board adds.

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
  wired: to be found with builds and the suite's models, and on a device. The first PHY takes
  the other way, the per-pin delays, because it needs no strobe circuit.
- **The board's traces** between the FPGA and the memory: whether they hold 400 MHz is shown
  only on a device; 333 MHz is the step back.

Where these facts on the suite's primitives come from is in [PROVENANCE.md](PROVENANCE.md).
