# memory (being built)

**The plan for using the board's DDR3 as the sample buffer, the facts it rests on, and its parts so
far: the controller, run against a model of the memory in the simulator; the PHY; and bench designs
with which the memory writes and reads every bit at 400 MHz on a DLA-32 Plus, 7.76 billion words
without a wrong one. Since then it is in capture designs: a build of [inputs/](../inputs/README.md)
and builds of [fast/](../fast/README.md).** It was brought forward on the maintainer's question
(2026-12-16) whether the DDR3 should take up what the USB link cannot carry for a while, and aimed
at the memory's own speed on the next question: why run it at only 100 MHz.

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
   drops it saves measured on a device. Both halves are in the stream core and the bench
   design (below, "Blocks through the memory" and "The way past the memory").
4. **Buffer mode**: the start says which mode; the host reads the memory out after the stop.

## The controller (rtl/ddr3_fifo.v)

A FIFO of 128-bit words: it starts the memory (RESET# 200 µs, CKE 500 µs, the four mode
registers, ZQ calibration), refreshes it every 7.8 µs, and turns the FIFO's writes and reads
into the memory's commands, one in each clock of the logic, for the PHY below (`rtl/ddr3_phy.v`), which drives the pins.
At DDR3-800 it sets CL 6, CWL 5, bursts of 8, the DLL on, 34 Ω drive, and 60 Ω termination
of writes (`RTT_NOM`; the PHY raises ODT around each write). Without the termination the upper
byte lost words ("Then the strobe sweep", below).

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

The choice of the command is the controller's longest logic, and two things keep it short
(2026-12-18). Whether words are in the memory that no read has asked for is a register, set by
a write and worked out anew by a read, as the count of free words already was. And the bank's
state (its row open, the row the same, its waits over) is looked up for the next word to read
and the next to write side by side, and the kind of run only chooses between the two answers,
where it chose the word first and the row compare came after it. What the controller does is
the same: the four runs give the figures above to the word, and the rest of `check.sh` passes,
the stream through the memory included (the build server's simulation 47 for the controller
and the long test, the stream on the computer). One placement each, from the same sources but
for `ddr3_fifo.v`:

| design | before | after |
|---|---|---|
| `memory_top` (build.tcl, as it is in the repository: `CHECK = 0`, the sweep) | 0.47 ns to spare (build 49) | 0.73 ns (build 45) |
| `inputs_memory_top` (gateware/inputs, build_memory.tcl) | 0.21 ns (build 50) | 0.30 ns (build 46) |

After it the bench design's worst path is in the packer (a token to the block's checksum), the
controller's own (a bank's wait to another's) has 0.87 ns. A placement moves these figures by
as much as the change does, so they say no more than that it did not cost anything; neither
image has run on a device yet.

Seven wrong copies of the changed lines (simulation 48): words taken for stored after the last
was read, for good or for one read more; the open row looked up for the write's word only, or not compared
for a read; the wait before a read or write, before closing and before opening a row taken
from the other word's bank. Six fail. The wait before closing a row taken from the write's
bank passes these runs. A row is closed only when the FIFO comes back to its bank, eight rows
on, and then that bank's wait is mostly long over or the write's word is in the same bank; that
it can never differ is not shown, and the testbench has no run that would catch it.

## The PHY (rtl/ddr3_phy.v, rtl/memory_clocks.v)

The part that drives the pins, from the facts in [PROVENANCE.md](PROVENANCE.md); written and
built, not yet simulated or run. Every pin goes through a serialiser (`OSER8`) or
deserialiser (`IDES8`): a clock of the logic is 8 bit slots on a pin, `DI[0]` and `DO[0]` the
first.

- **One memory clock, two I/O clock buffers.** Only the PLL's `CLKOUT0` reaches the I/O clock
  buffers, and a buffer drives the I/O of its own clock region only (builds 87 and 88). The
  memory's pins are in two regions: CK, the commands, the banks, DQ, DQS and DM in (X0,Y0),
  the address, CKE and RESET# in (X0,Y1); each gets a buffer of the same clock. A second clock
  90° late, which the plan first had for DQ, cannot reach the I/O: the strobe circuit
  (`GTP_DDC_E1`) would make one, but wants wiring into the strobe's I/O cells that its model
  does not show (builds 90 to 92).
- **CK and each byte's DQS through an output delay** instead: the I/O delay sits in the output
  path too (build 93). The plan was a quarter clock for both (25 of the model's 25 ps steps),
  so that DQS's edges fall in the middle of DQ's bits; on the analyser that gave twenty times
  the bad words of no delay at all, and the cell adds a delay of its own even at 0 (the long
  test, below). A command holds slots 4 to 6 and a NOP the rest; CK's rise in slot 5 takes it.
- **Writes**: the data of a WR leaves CWL (5) memory clocks after it, in slots 15 to 22 of the
  write's clock and the next two; DQS with its preamble and postamble, and both driven only
  then. All on the one clock, so no write delay needs learning; a parameter is there if the
  memory proves otherwise.
- **Reads**: DQ through a delay of its own (128 steps) into a deserialiser on the memory clock,
  and each pin's burst taken from where in two words of the logic it begins (its slot), with
  one read latency for all. DQS is not used for reading. The delay turned out not to act (the
  bench design, below), so the reads are sampled where they arrive; the calibration finds the
  latency and the slots (the long test).
- **Built with the controller** (build 96, a top that writes a counter through the FIFO and
  checks it, not committed): every pin placed, 49 serialisers, 16 deserialisers, 22 delays;
  the logic meets timing at up to 108 MHz for its 100, the I/O at 400 MHz; 8 % of the
  FPGA's LUTs. The first build missed by 38 ps on the controller's choice of a command, which
  is why it counts its free words.
- **Write levelling** is left out at first: the memory is the only one on its bus, so CK and
  DQS reach it about together. If writes fail where reads pass, it comes in.
- For the simulator: stand-ins of our own for the serialiser, deserialiser and delay, made
  from the facts, and a model of the memory's pins, with the delays a board adds.

## The bench design (rtl/memory_top.v, rtl/memory_sweep.v)

The FIFO and the PHY on the memory, swept through the PHY's read settings, with the result
sent to the host through the stream design's core as a capture of 32 channels. For each
setting the sweep writes 32 words through the FIFO, reads them back and reports which of the
16 data pins gave back every bit:

```
31:29 101   28 direction   27:24 read latency   23:20 slot   19:16 delay / 8   15:0 pin n good
```

The settings run through both directions of the delays (which way `DIRECTION` counts is not
known), delays 0 to 120 for all pins alike, latencies 0 to 15 and slots 0 to 8, about 6 ms a
sweep; each sweep begins with `FACE_nnnn`. Built and loaded from the bench like the stream
design ([stream/README.md](../stream/README.md)), then read with

```
LOGICA_WORDS=5000 cargo run --release -p logica-fnirsi-dla --example dla_capture -- 100000000 2000000 31
```

which prints each change of the word with its sample. Where a pin is good at a latency and
slot over a run of delays is its read window; a latency and slot with all 16 pins good, at
some delay, mean that writes and reads both work.

### On a DLA-32 Plus (2026-12-16, build 98, SSTL 1.5)

**The memory runs at 400 MHz with the DLL on, writes and reads, on the first build.** Over
five sweeps, each the same:

- Every one of the 16 pins gives back every bit of every word, at read latency 6 and no other:
  pins 0 to 4 and 10 to 15 at slot 4 (`b643fc1f`), pins 5 to 9 at slot 6 (`b66303e0`). The
  second group comes a memory clock later; most likely their deserialisers began their words
  an I/O clock apart when reset let go. So each pin needs a slot of its own, which a
  calibration finds the way the sweep did.
- **The delays changed nothing**: in both directions, from 0 to 120 steps, every pin was good
  at the same latency and slot. By the suite's model (`MOVE` steps on its falling edge,
  `DIRECTION` 1 down, `LOAD_N` low loads; build 99) the sweep drove them as meant, and 120 of
  the model's 25 ps steps are 3 ns, more than two bits. A build with the reads' delays loaded
  at 64 steps instead of 0 (build 100) gave a bitstream identical to the byte, where a
  different output delay changes it (build 103): **the read delays, as wired, do not reach the
  chip**. Why is not known; the reads work without them, sampled where they arrive.

## The long test (rtl/memory_check.v)

The same top with `CHECK` set: it calibrates the reads (at each latency in turn, each pin takes
the first slot at which 32 words come back right; the first latency at which every pin has one
is kept, or if none has them all, the one where the most do), tries what it found on 65,536
words more and says whether they were right (`passed`; below, "Loads that go wrong"), then
fills the whole FIFO, 512 MB, and empties it again, over and over, checking
every word, about 95 million words a second. Its report shows eight words in turn, each for
655 µs, the word's number in its top four bits: the calibration (`8`), the pins that ever gave
a wrong bit (`9`), the bad words of pins 0 to 7 (`a`) and 8 to 15 (`f`), the words checked in
2^20s (`b`), and each pin's slot (`c` to `e`). `sim/memory_check_tb.v` runs it on the FIFO and
our model of the memory: no bad word in 147,547 when every bit is right, and with one bit of
pin 5 turned over, every word bad and pin 5 alone named, also when the bit is wrong from the
start so that pin 5 never finds a slot. With `CHECK = 2` it sweeps the output delays instead
(below, "Then the strobe sweep"); the test bench checks that its 128 settings come round, each
with every pin found and no bad word. With `CHECK = 4` it writes and reads at once (`MIXED`):
while it fills it also reads, and while it empties it also writes, each on a random half of
the clocks, so that the memory turns between writing and reading all the time, as under a
capture; filling and emptying whole do that only twice per 512 MB. The test bench checks
that it did both and found no bad word. Built from the same `build.tcl` with
`CHECK = 1` in `rtl/memory_top.v`, loaded like the sweep, and read with a longer capture:

```
LOGICA_WORDS=100000 cargo run --release -p logica-fnirsi-dla --example dla_capture -- 100000000 20000000 31
```

### On a DLA-32 Plus (2026-12-16, SSTL 1.5)

Each about a billion words (15 GiB) through the memory, read with `LOGICA_WORDS`:

| build | CK delay | DQS delay | latency | bad words, pins 0–7 / 8–15 | pins with a bad bit |
|------:|---------:|----------:|--------:|---------------------------:|---------------------|
| 102   | 25       | 25        | 6       | 261,146 (both)             | 1, 4, 6, 11 to 14   |
| 105   | 0        | 25        | 6       | 255,439 (both)             | 1, 4, 6, 11 to 14   |
| 106   | 25       | 0         | 6       | 15,750 (both)              | 11, 12, 14          |
| 103   | 0        | 0         | 6       | 12,081 (both)              | 11, 12, 14          |
| 109   | 0        | 2         | 6       | 0 / 24,311                 | 11 to 14            |
| 110   | 0        | 4         | –       | no latency found           |                     |
| 111   | 0        | 6         | 7       | 0 / 57,354                 | 11 to 14            |
| 112   | 0        | 8         | 6       | 379 / 87,681               | 1, 6, 11 to 14      |
| 107   | 0        | 12        | 7       | 4,877,602 (both)           | 1 to 14             |

- **The memory works and the errors are few**, but not none: at best one word in 80,000.
- The same build gives the same bad words on every run (the first at the same word), so
  they come from the data or the place, not from chance.
- CK's delay changes little; the strobes' decides, which points at the writes.
- But not steadily: a strobe 4 steps late finds no latency at all where 2 and 6 work, and
  the latency moves between 6 and 7 from build to build, as the slots did between the sweep
  and the long test. What changes with every build is where the logic's clock, from the PLL
  over the clock network, meets the memory clock in each I/O cell, where the serialisers and
  deserialisers hand their words over. Where it meets close to an edge, a cell's words slip
  by an I/O clock (which the calibration takes up) or sit on the edge (which it cannot).
  So the logic's clock is now the memory clock divided by 4 in the I/O itself
  (`GTP_IOCLKDIV`), which keeps the two together in every build.

With the divided clock (builds 114 to 117, which meet timing by 513 ps):

| build | DQS delay | latency | bad words, pins 0–7 / 8–15 | pins with a bad bit |
|------:|----------:|--------:|---------------------------:|---------------------|
| 114   | 0         | 6       | 0 / 16,139                 | 11 to 14            |
| 115   | 2         | 6       | every word / 107,884       | 6, 9 to 14          |
| 116   | 4         | 6       | 0 / 43,611                 | 11 to 14            |
| 117   | 6         | 6       | 0 / 61,154                 | 11 to 14            |

- **Steady now**: latency 6 and every pin at slot 6 in all four, where the same delays had
  given 6, 7 or nothing.
- **The upper byte wants its strobe earlier**, not later: its errors grow with the delay. The
  strobe cannot leave before its own slot, but the bits can leave later: the next step moves
  each DQ pin's delay, which does nothing on the reads, onto its output.
- Build 115's pin 6 was wrong in every word after it passed the calibration: in 32 words in a
  row, the bits the pattern gives the higher pins hardly change, so a wrong slot can look
  right. The calibration needs a pattern in which every pin changes from word to word.

Then (builds 118 to 124):

- **A delay on a DQ pin's output takes the pin from its deserialiser.** With each DQ pin's
  delay moved to its output, no pin passed the calibration at any latency, whatever the delay
  (builds 118 to 121); the same PHY with the old pattern failed the same way (123). The suite
  packs such a pin as a different kind of I/O cell (`_DELO` where the working one is
  `_DELI`), and its deserialiser no longer sees the pin. The DQ pins keep their delay on the
  input, where it does nothing.
- **The new pattern** (beat b of a word: the count's low half turned left by 2b, its high half
  and a constant of the beat on top; every pin sees at least two bits that change among any
  32 words) calibrates on the merged PHY (122: latency 6), and finds more: 59,191 bad words on
  pins 11 to 14 where the old one found 16,139. It is the harder test, and kept.
- So the upper byte's strobe left a slot early (`DQS1_EARLY`, since removed) and its delay
  was to take it back in steps. Builds 125 to 128 (13 to 25 steps) and 129 to 132 (38 to 50)
  all left the upper byte broken, every word wrong; the lower byte, unchanged, had no bad word
  in a billion. The calibration had needed every pin to find a slot before it tested, so in
  the first four a broken byte hid the other; it now tests at the latency where the most pins
  found one.

Then the strobe sweep (builds 137 to 145, 2026-12-17). Ten minutes of building for four
settings is too slow to find a window whose step size is not known; with `CHECK = 2` the bench
design does it on the chip. The strobes' output delays take `MOVE` and `LOAD_N` from the logic,
and at each of the 128 settings the check calibrates from the start, writes and reads 32,768
words, and reports two words: `6 delay latency found[15:0] 0` and
`7 delay upper-found lower-found bad-upper[9:0] bad-lower[8:0]` (the counts stop at full). All
128 take about 100 ms.

- **The run-time controls act**: the bad words change with the setting (142), and with them
  tied off they do not (145).
- **The lower byte is clean from 0 to 10 steps and broken from 11**; the upper has a few bad
  words in 32,768 at 0 and 2, more at the odd settings and as the delay grows (1 to 154), and
  is broken from 11 as well. With the controls tied off, the upper has 0 to 10 at every
  setting: the rate of the long test.
- **A strobe a slot early is broken at every setting** (143, and two slots, 144). A slot is
  half the memory's clock, so a strobe a slot early has its rising edges where the falling
  ones belong; DDR3 wants the first rising edge within a quarter of a clock of the clock's
  (tDQSS). Moving the strobe by slots is no way to move it earlier.
- A first version found the slots again only at the latency it had calibrated, and failed every
  pin at every setting on the chip (137 to 141) though it passed the simulation, where the
  latency is 0. Calibrating from the start at each setting works.
- What the upper byte misses is either DQ against its strobe, or its strobe against CK (if
  its strobe arrives later than CK). Delaying CK was to tell them apart (`SWEEP_CK = 1` moves
  CK's delay instead of the strobes'), but **CK's delay did not reach the chip**: with CK at 16
  the bitstream was the same as at 0 (149 and 142), and sweeping CK changed nothing in 128
  settings (150). The suite had packed CK's delay with a buffer of its own making; with
  buffers in the PHY (`GTP_OUTBUF`) it does (153), and **16 steps of CK break every pin**, at
  every strobe setting: the read data follow CK, the reads have no delay that acts, and their
  slots move only by whole bits, so a CK moved part of a bit puts the reads' samples on the
  bits' edges. CK stays at 0.
- **The memory had no termination of writes.** MR1 left Rtt_Nom off and the PHY held ODT low,
  so at 800 Mbit/s every write arrived on an unterminated line, where reflections give errors
  that depend on the data, as these do. The controller now takes `RTT_NOM` for MR1, and the
  PHY raises ODT for 12 of the memory's clocks from each write's command (ODTH8 is 6, ODTLon
  3; a read's data comes at least 16 later). Builds 154 to 156 sweep the strobes with 60, 120
  and 40 ohms; 157 with none, as the control:

| build | termination | settings clean, pins 0–7 | settings clean, pins 8–15 |
| ----- | ----------- | ------------------------ | ------------------------- |
| 157   | none        | 12 of 128 (broken from 12) | 1 of 128                |
| 155   | 120 Ω       | 49 of 128 (bad from 15)  | 128 of 128                |
| 154   | 60 Ω        | 128 of 128               | 128 of 128                |
| 156   | 40 Ω        | 128 of 128               | 128 of 128                |

- **The termination was what the upper byte missed.** With 60 or 40 ohms not one of the
  4 million words of either byte was wrong, at any of the strobe's 128 settings; without it
  the same build has the upper byte's few bad words from the first step and both bytes broken
  from the twelfth, as before.
- **The long test with 60 ohms** and the strobes at 0 (build 158): latency 6, every pin found,
  and **7.76 billion words (116 GiB) through the whole memory without a wrong bit**, where
  the same test without the termination had 59,191 bad words in a billion. With 40 ohms
  (159) as well: 6.06 billion words, none wrong. 60 ohms is the controller's default now; 40
  is left as the next step if a board needs more.

## Blocks through the memory (step 3, first half)

The stream core (`gateware/stream/rtl/stream_core.v`) takes `MEMORY = 1`: every block goes
through the FIFO between the packer and the two buffers the link reads. The packer's 32-bit
words are gathered four to a word of the FIFO (the first in the low bits), a block of 256
into 64; the FIFO's words are given back out a 32-bit word a clock into the buffers.

- **A block at a time.** The words go first into a stage of two blocks, and the FIFO is offered
  a block only once all 64 of its words are there. Offered a word every fourth clock, the
  controller turned between writing and reading after nearly every word, each turn costing
  clocks, and wrote too slowly: at 100 MS/s the window overflowed and 1.6 million samples were
  dropped in 16,384 blocks, with the memory nearly empty.
- **A start empties it.** The start waits until the FIFO and its way out are empty, taking and
  dropping the words; the stage and the gathering are cleared. A word the FIFO handed over in
  the very clock the start came must not land in the cleared buffers: once it did, every block
  after the start was a word off.
- **The bench design runs it**: `CHECK = 3` in `rtl/memory_top.v` is the stream design's test
  pattern (`gateware/stream`) with every block through the memory, once `memory_check` has
  calibrated the reads (with `HAND_OVER` it calibrates, then lets go of the FIFO). It is
  checked like the stream design, `dla_fw usb3 relay`, which checks every block and sample.
- **For a capture design**: `rtl/memory_buffer.v` is the memory as one part, its clocks,
  controller, PHY and the calibration of its reads, with the FIFO's side handed over once
  calibrated; the inputs design with the memory uses it (gateware/inputs, "With the memory").
- **In the simulator**: `sim/stream_memory_top.v` is the same with the controller on our model
  of the memory, with the parameters and ports of `stream_top`, so that the stream design's
  testbench runs it unchanged (`-DSTREAM_TOP=stream_memory_top`); `sim/check.sh` runs
  its cases and the reference decoder checks every sample of every capture.

On a DLA-32 Plus (2026-12-17), every block and sample right and none lost on the way:

| build | rate     | blocks  | arrived   | dropped by the design |
| ----- | -------- | ------- | --------- | --------------------- |
| 12    | 1 MS/s   | 16,384  | 1.0 MS/s  | 0                     |
| 12    | 25 MS/s  | 16,384  | 25.0 MS/s | 0                     |
| 12    | 50 MS/s  | 16,384  | 49.8 MS/s | 0                     |
| 12    | 100 MS/s | 16,384  | 70.8 MS/s | 1,625,761             |
| 13    | 50 MS/s  | 262,144 | 50.0 MS/s | 0, twice              |
| 13    | 100 MS/s | 16,384  | 71 MS/s   | 103,678, 9 times      |
| 13    | 100 MS/s | 262,144 | 71–74 MS/s | 1,725,155, 4 times   |
| 24    | 1 MS/s   | 16,384  | 1.0 MS/s  | 0                     |
| 24    | 25 MS/s  | 16,384  | 24.8 MS/s | 0                     |
| 24    | 50 MS/s  | 262,144 | 49–50 MS/s | 0, twice             |
| 24    | 100 MS/s | 262,144 | 76 MS/s   | 1,725,155, twice      |
| N8    | 1 MS/s   | 16,384  | 1.0 MS/s  | 0                     |
| N8    | 25 MS/s  | 16,384  | 24.9 MS/s | 0                     |
| N8    | 50 MS/s  | 262,144 | 50.0 MS/s | 0                     |
| N8    | 100 MS/s | 262,144 | 74–77 MS/s | 0, 3 times           |
| N8    | 100 MS/s | 1,048,576 | 76.4 MS/s | 0                    |
| N8    | 100 MS/s | 4,194,304 | 75.2 MS/s | 257,645,868, once the memory was full |
| N34   | 1 MS/s   | 16,384  | 1.0 MS/s  | 0                     |
| N34   | 25 MS/s  | 16,384  | 25.0 MS/s | 0                     |
| N34   | 50 MS/s  | 262,144 | 50.0 MS/s | 0                     |
| N34   | 100 MS/s | 262,144 | 67–71 MS/s | 0, twice             |
| N34   | 100 MS/s | 1,048,576 | 69.2 MS/s | 0                    |

Build 12 is without the stage, 13 with it, 24 with the stage in block RAM and the link's
settings a clock later (below). N8 (the new build server's build 8; it counts from 1 again)
has the packer giving two words in a clock. N34 takes a flush with a sample, and keeps the
window's compares in registers (gateware/stream, "On a device with a flush taken with a
sample"): 7,565 LUTs, 4,707 registers, the 100 MHz logic with 0.10 ns to spare on the first
placement, where the build before missed by 62 ps; `memory_top.bin` SHA-256 `1a4c8581…`. Its
worst path is now the FIFO's write pointer to the stage's address, no longer the window and
the packer. A trigger through it (line 10 falling, 2,049 before) begins at 2,047 and fires at
4,096, as without the memory. At 50 MS/s nothing is dropped, where the stream
design without the memory dropped 8,698 samples in as many blocks (gateware/stream): the
link falls behind now and then, and the memory takes up what it cannot carry.

At 100 MS/s builds 12 to 24 dropped what the packer could not put out: in the half of the
pattern that changes at every sample it gives a 32-bit word for each sample, and with a word
in a clock a block's few words besides its samples (about 1.6 %) did not fit; the count was
the same at every run, whatever the link did. With two words in a clock (gateware/packer,
`DOUBLE`) nothing is dropped: 429 million samples, 4.3 s of sampling, every one right. The
link carries about 76 MS/s of this pattern and the memory takes the rest, about 60 MB/s, so
it lasts about 8 s; a run of 17 s filled it, and from then on the design dropped what did not
fit and said so, every block that came still right.

Not yet explained: in the first session after build 13 was loaded, two runs at 100 MS/s of
the five each ended with a block whose checksum did not match its content. After loading it
again, 1.7 million blocks at 50 and 100 MS/s came right, and the memory itself was found right
under the same kind of traffic (`CHECK = 4`, below). `dla_fw usb3 relay` writes such a block,
and the one before it, to the file `LOGICA_DUMP` names, for the next time.

Build 13 missed the 120 MHz the constraints ask of the link's receiving side by 0.12 ns, on
paths from the receiver to the start's settings. The core now takes the receiver's words, and
what its frame was, a clock later; that alone made it worse (0.62 ns short, build 20), because
the stage of 128 words of 128 bits had become 1,167 cells of distributed RAM that crowded the
placement. Read a clock ahead it is block RAM (3 of them), and build 24 meets every clock,
120 MHz with 0.39 ns to spare and the 100 MHz logic with 0.26 ns. The build scripts copy the
timing report to a name ending in `.rpt`, so that the build server keeps it with the bitstream.

### Writing and reading at once (CHECK = 4, build 14, 2026-12-17)

The long test with `MIXED`: 4.78 billion words (71 GiB) checked, the memory turning between
writing and reading at random all the while, and not a wrong bit on either byte.

## The way past the memory (step 3, second half, 2026-12-18)

With `BYPASS = 1`, the stream core's default with the memory, a block goes straight from the
stage into a buffer of the link when three things hold as its last word reaches the stage: the
FIFO is empty with nothing on its way out, the buffer to fill is empty, and no word is on its
way into it. Otherwise it goes into the memory, and so does every block after it until the
FIFO has been read out: a block never overtakes one in the memory, and that the FIFO is empty
is the one condition that decides.

- **A block that goes straight never waits once begun.** It is chosen only for an empty
  buffer, which its 256 words fill exactly, a word of the stage every four clocks.
- **The stage has one way out**, so the block behind waits those 256 clocks. At two words a
  clock, where every sample differs, 128 of the stage's words come in that time and 64 leave:
  the stage's two blocks are just enough, and the packer does not stop.
- **Without the memory, as before it.** While the memory is not the design's (`mem_ok` low:
  its reads not calibrated yet, or never), every block goes straight and waits in the stage
  for a free buffer, as the packer waits for one in the design without the memory. A start no
  longer waits for the calibration. A capture then drops what the link does not carry and says
  so; it does not yet say that the memory is missing.
- **Every block through the memory** is still there, `BYPASS = 0`: each capture then checks
  the memory. `USE_MEMORY = 0` in the tops never gives the core the memory, for the bench.

Since 2027-01-02 the fast design's blocks can come four words a clock, one in 200 clocks (#525,
[gateware/fast](../fast/README.md#the-wide-path)). A block may then not go past the memory right
behind another, and by the second condition it does not.

In the simulator (`sim/check.sh`, the stream design's testbench on `sim/stream_memory_top.v`)
the tops count the blocks each way, and the testbench fails when a run's way was not taken:
a sample every 3 clocks sends 75 blocks past the memory and 153 through it, a sample in every
clock 42 and 189; with `BYPASS = 0` none goes past, with the memory never given all 162 do.
In these runs no block ever finds a buffer free while the memory holds words, the one case in
which the order depends on the condition. A further run holds the memory's reads up again and
again for up to 511 clocks, as a memory busy with other things would; then blocks do, and the
reference decoder finds every block in its place.

Six wrong copies, each through these runs and the decoder: a block sent straight whatever the
memory holds comes out of order in the run with the reads held up, and only there ("block 22
came where block 32 or a later one was due"); a word of the stage taken a clock early damages
a block; a buffer taken for free while it is full loses blocks. Three pass, and what they
leave out changes nothing: the stage's next word read a clock late (a word is taken only every
fourth clock), the buffer taken for free while a word is on its way into it (that is never so
when its count stands at 0), and the memory's words let into the buffers while a block goes
straight (none can come: the memory was empty and nothing is written meanwhile; the core does
not ask for this).

Built on the server, one placement each: the bench design (`CHECK = 3`) meets the 100 MHz
with 0.40 ns to spare (build 55, `memory_top.bin` SHA-256 `1f1cd659…29fb`), the inputs design
with the memory with 0.57 ns (build 56, `cb3a3950…cbfd`); the bench design with every block
through the memory had 0.07 ns from the same sources (build 52).

### On a DLA-32 Plus (2026-12-18)

Firmware 0.2.0, the design loaded with `dla_fw load`, then `dla_fw usb3 relay` at each rate;
every block and every sample checked by the host:

| build | rate | blocks | arrived | dropped by the design |
|-------|------|--------|---------|-----------------------|
| 55    | 1 MS/s   | 16,384    | 1.0 MS/s   | 0 |
| 55    | 25 MS/s  | 16,384    | 25.0 MS/s  | 0 |
| 55    | 50 MS/s  | 262,144   | 50.0 MS/s  | 0, twice |
| 55    | 100 MS/s | 262,144   | 73–76 MS/s | 0, twice |
| 55    | 100 MS/s | 1,048,576 | 73–75 MS/s | 0, twice (429 million samples each) |
| 53, the memory never given | 1 MS/s   | 16,384  | 1.0 MS/s  | 0 |
| 53    | 25 MS/s  | 16,384  | 24.9 MS/s | 0 |
| 53    | 50 MS/s  | 262,144 | 50.0 MS/s | 0, twice |
| 53    | 100 MS/s | 262,144 | 73 MS/s   | 38.7 million of 142 million, twice |

A trigger (line 10 falling, 2,049 before) begins at 2,047 and fires at 4,096 in both, at 25
and at 100 MS/s. Build 53 (`fd6a91ed…`) is the bench design with `USE_MEMORY = 0`, from the
source before one condition was taken out again: every block past the memory, on the same
core. It shows the second point of the shape, a capture that works without the memory, and
what the memory saves at 100 MS/s: 38.7 million samples in 1.4 s, which with it are none.
How many blocks go each way on a device is not seen from outside; the design does not report
it. The inputs design with the way past the memory (build 56) has not run on a device: its
bench command switches the test outputs on.

## Speed and stability, looked at again (2026-12-18)

With the link to the MCU at 120 MHz ([gateware/stream](../stream/README.md)), the three test
designs were built again from the same source (`CHECK` 1, 2 and 4 in `rtl/memory_top.v`;
builds 66, 67 and 68, timing met with 0.05, 0.18 and 0.65 ns to spare, one placement each),
loaded with `dla_fw load` and read with `dla_capture` and `LOGICA_WORDS` on one DLA-32 Plus
at room temperature:

| build | test | words checked | bad words | calibration |
|-------|------|---------------|-----------|-------------|
| 67 | the strobes' sweep, about 40 times through its 128 settings | 32,768 at each setting | 0 at every setting | latency 6, every pin found, in all 5,206 reports |
| 66 | the whole memory filled and emptied, 5.7 minutes | 16.4 thousand million (262 GB) | 0 | latency 6, every pin at slot 6 |
| 66 | loaded again, 1 minute | 2.9 thousand million | 0 | the same |
| 68 | writing and reading at once, 3.8 minutes | 10.0 thousand million | 0 | the same |
| 68 | loaded again, 1 minute | 2.6 thousand million | 0 | the same |

And as the sample buffer (build 60, `CHECK = 3`, the link at 120 MHz): 12.9 GB in two
captures of 21 s and 43 s at 100 MS/s with the memory full and wrapping the whole time,
every block and sample right, the dropped samples said, no block lost.

What that says and what it does not:

- **Speed is not the memory's to give.** It takes a 128-bit word in every 100 MHz clock,
  1.6 GB/s, and written and read at once 0.72 GB/s each way in the simulator; the long
  test checks 47 million words a second on the device. The stream needs 0.4 GB/s at most
  (two 32-bit words a clock in, one out). What holds a capture up is after the memory: the
  link, 480 MB/s since today, and then USB.
- **At room temperature, on this one device, nothing is wrong** in 32 thousand million
  words, and the calibration comes out the same on every load. (That was two loads of
  each build. Over many loads it is not so: the next section.)
- **How much room there is, is not known.** The strobes' window has no edge within the
  128 settings, and the read side cannot be moved at all (the delays on the inputs do not
  reach the chip, above). So a clean test says the settings work, not how far from failing
  they are. The one way left to find the read side's room is to move the memory's clock,
  which broke every pin at 16 steps.
- **Nothing follows the temperature.** The calibration runs once at the start; ZQ is
  calibrated once (no ZQCS afterwards); the refresh is the one for up to 85 °C. A design
  that has run for hours in a warm case was not tested, and a second device was not either.
- **A capture does not say what the calibration found.** The stream design leaves the
  report unconnected, so a memory that calibrates badly would show only as bad blocks.

## Loads that go wrong (2026-12-18)

The same evening, with the same builds loaded many times over, about one load in five did
not work, which two loads of each had not shown:

| build | loads | wrong | how |
|-------|-------|-------|-----|
| 60, the sample buffer | 30 | 8 | damaged blocks at 100 MS/s; right at 25 and 1 MS/s, where a block goes past the memory |
| 60 again | 46 | 8 | the same |
| 66, the long test | 24 | 5 | two calibrated nothing (no pin a slot at any latency); one found no slot for pins 0 to 7; two calibrated, every pin at slot 6, and then read about half of all words wrong on pins 6 and 8 to 12 |

A load that works, works: the long tests above ran on such loads. And a load that works
does not always calibrate alike: mostly every pin takes slot 6, now and then some take 4
(`4444466666444444`).

**What is done about it: a load that started wrong says so and is not used.** The
calibration tries what it found (`rtl/memory_check.v`): 65,536 words written and read
back. `passed` says that every pin found a slot and every one of those words was right;
only then is the memory given to the capture (`calibrated`). A capture on a load that did
not pass goes the way past the memory, as if there were none: every block right, and at
100 MS/s some samples dropped and said, where it used to be damaged blocks. The long
test's report has `passed` in bit 20 of its word `8`. `sim/memory_check_tb.v` turns a bit
over in the words of the trial only: every pin has a slot, the test finds no bad word, and
it must still not pass.

On the device (builds 91, 92 and 93: the long test, the sample buffer and the inputs
design with the memory; timing met with 0.61, 0.51 and 0.61 ns to spare):

| build | loads | result |
|-------|-------|--------|
| 60, the sample buffer before, again | 30 | 6 with damaged blocks or none |
| 92, the sample buffer | 40, each with two relays of 1 GB at 100 MS/s and one at 25 MS/s | every block of all 120 relays right, none lost; one relay, the first after its load, dropped 1.1 million samples of 430 million and said so |
| 91, the long test | 16 | 13 passed, and no bad word in their 0.33 thousand million each; 3 did not pass, and were the 3 with bad words (two with no pin a slot, one with pins 0 to 7 without) |
| 93, the inputs design | 1 | 4 s at 100 MS/s through the driver, all 400 million samples |

Whether the load that dropped was one without the memory is not seen from outside: the
design does not say to the MCU what its calibration found.

**What made a start go wrong was not known then, and starting again inside the design did
not cure it.** 32 words coming back right is not enough to tell (the two loads above that
calibrated and then read half their words wrong). Three ways of starting again when the
trial fails were built and loaded, each also in a build that makes the first trial count
as failed, so that a good start has to survive a new one:

| what a new start did | builds | from a bad start | from a good start |
|----------------------|--------|------------------|-------------------|
| reset the controller and the memory, not the PHY | 72 | 2 of 30 loads bad, both still bad after 15 new starts | not tried |
| the same and the PHY's serialisers and deserialisers | 70, 74; 76 forced | 4 of 30 loads bad, all 4 right after one (latency 7, not 6) | bad in 8 of 8 loads, after 15 new starts too: every pin a slot in 32 words, then every word wrong |
| the clock divider and the PHY's cells together, counted on the oscillator | 83 forced | not seen | bad in 10 of 10, always the same: pins 0 to 7 without a slot, 8 to 15 at slot 8 |
| the PLL reset, the divider and the cells let go with its lock | 87 forced | not seen | bad in 12 of 12: no pin a slot at any latency |

So a new start from inside is one fixed state for each way of doing it and each build,
good in one build and bad in the next, and never a new draw; what is drawn when the
design is loaded was not reproduced. The states it lands in are the ones the bad loads
show (no pin a slot; pins 0 to 7 without one), which points at the moment the PHY's cells
are let go relative to the I/O clock, but that is a guess. None of the three is in the
design. Two things were left to try: letting the cells go while the I/O clock is held
(`GTP_IOCLKBUF` has a gate), and the computer loading the design again when it did not
pass. The first was the cure (next section).

### The cause, and the start with the clock held (2026-12-19)

**What went wrong was the moment the PHY's cells were let go.** Every serialiser and
deserialiser has a counter of its own that counts the I/O clock's edges from the moment its
reset lets go, and hands its 8 bits to or from the logic at one count of it; the divider that
makes the logic's clock counts the same way (PROVENANCE.md, build 94). The reset was the
PLL's lock (and the global reset at the end of loading), let go while the 400 MHz clock ran,
and it reaches the 70-odd cells and the divider over the fabric at different times. When
that moment falls near an edge of the I/O clock, which it does at random on each load, some
cells start an I/O clock after the others: their words move by two slots against the rest,
or meet the logic's clock on its edge. On the read side the calibration takes that up (it is
why some loads put some pins at slot 4 and others at 6, two slots apart); on the write side,
the commands and the address nothing can: a byte's data two slots off its strobe, or a
command or a mode register taken wrong, which are the bad loads' states (nothing found, one
byte without a slot, or calibrated and then many words wrong). Starting again from inside
let the cells go at a time fixed by the build, hence one fixed state per build.

**What is done now** (`rtl/memory_clocks.v`, `GATED`): both I/O clock buffers use their gate.
On the oscillator, which runs on while the I/O clock is stopped, the start waits for the lock,
holds the I/O clock at the buffers, lets the divider and the cells go while no edge comes
(1.28 µs after the lock), opens the gates 320 ns later and tells the logic 320 ns after that:
every cell of a region and the divider take the same first edge. The controller and the rest
start on the logic's clock once told, so the memory's own start (RESET#, CKE, the mode
registers, ZQ) is unchanged. `sim/memory_start_tb.v` shows the difference on stand-ins of our
own (`sim/start_models.v`) that start as the facts say: eight serialisers whose resets reach
them 0.4 ns apart; with the old start 1,193 of 3,190 slots had the cells apart, with the
gated one none in 1,599. Two wrong copies (the gates always open; the cells let go after the
gates open) fail it; a third, the cells let go in the same oscillator clock as the gates are
told to open, passes, because a gate takes its order on two falling edges of the I/O clock,
later than the 2.8 ns over which the testbench's resets arrive.

What the memory's own start was checked against (JEDEC DDR3, as in PROVENANCE.md): RESET#
low 200 µs with CKE low, CKE high 500 µs after RESET#, the clock running before, tXPR
(270 ns) to the first mode register, MR2, MR3, MR1, MR0 (with DLL reset) 4 memory clocks
apart, tMOD (12) to ZQCL, and 512 clocks of ZQ calibration, which also cover the DLL's lock
(tDLLK, 512) before the first read; ODT low throughout. Nothing there is missing or short,
and the model of the memory checks each of these waits. Write levelling and a read strobe
gate are not used (the PHY reads without the strobe, and writes leave on the one clock).

On a DLA-32 Plus (firmware 0.2.0, each load `dla_fw load` and `usb3 stay`, then the long
test's report read with `dla_capture` and `LOGICA_WORDS`; a load counts as good when the
trial passed, every pin found a slot, and no word was wrong of the first 134 to 166 million
checked), the three builds loaded in turn:

| build | start | loads | bad | how the bad ones went |
|-------|-------|-------|-----|-----------------------|
| 91, the long test as it was | as it was | 65 | 12 | 6 found nothing at any latency; 2 found no slot for pins 0 to 7 (`88888888…`); 4 passed the trial, every pin at slot 6, and then read 2^27 words wrong on pins 6 and 9 to 11 (3 loads) or 5, 6 and 8 to 11 |
| 98, the same source as 95, `GATED = 0` | as it was | 25 | 3 | 2 found nothing; 1 found every pin and failed the trial, every pin with bad words |
| 95, the long test | gated | 105 | 0 | every load latency 6, every pin at slot 6, the trial passed, no bad word in at least 134 million words |

- **With the gated start every load came up the same**: latency 6 and every pin at slot 6,
  the trial passed, no bad word. Before it, the old build and the same source without the
  gate drew a bad load 15 times in 90 (one in six), and their good loads did not all
  calibrate alike (`4444444466444444`, `4644666666666666`, `4444466666444444`). At that
  rate 105 good loads in a row would come by chance less than once in a hundred million.
- **The trial of #134 did not catch every bad load.** Four loads of build 91 passed it and
  then read 2^27 words wrong on four to six pins (6, 9, 10 and 11, once also 5 and 8), so a
  capture on such a load would have had damaged blocks. The trial stays; with the gated
  start it has found nothing to refuse.
- The capture design with the gated start (build 96, `CHECK = 3`): 15 loads, each with a
  relay of 262,144 blocks at 100 MS/s (`dla_fw usb3 relay 262144 4 100000000`): every
  block and sample right, none dropped, none lost, 107 million samples each.
- Build 96 once more (2026-12-19, firmware 0.2.0, the same SHA-256, fetched from the server
  again), one load, no output switched on: it started right, and on that one load relays of
  262,144 blocks at 100 MS/s (twice, 250 MB/s), of 16,384 blocks at 25 MS/s with the
  trigger (line 10 falling, 2,049 before: begins at 2,047, fires at 4,096) and of 4,194,304
  blocks at 100 MS/s (five times, 4.3 GB each) had every block and sample right, none dropped
  and none lost. Captures through the driver, each edge of each channel checked against the
  pattern by a throwaway bench program: at 100 MS/s 2·10⁸ samples (three times) and 2·10⁹
  (twice) of 32 channels and 5·10⁸ of 16 and of 8, sample 0 at the pattern's index 0; at
  25 MS/s with line 10 falling and 4,000 before, 40,000 samples (four times) and 2.5·10⁷ (twice),
  the trigger at sample 4,000 and sample 0 at index 96. Every edge where the pattern has it,
  no other, no drop and no note.

Builds 95 (the long test, 0.60 ns to spare, `memory_top.bin` SHA-256 `a0ed48ac…11a6`), 96 (the
sample buffer, 0.40 ns, `29f89b56…d374`) and 97 (the inputs design with the memory, 0.54 ns; not
run: its bench command switches the test outputs on), all one placement; build 98 is the long
test from the same source with `GATED = 0` (0.74 ns, `332a9c11…56a4`), the control. The second
gate and the divider's region are one fact the build shows: both gates were placed
(`IOCKGATE` 2). Whether the two regions' gates open on the same edge is set by the placement,
not by the load: the address, CKE and RESET# then lie a whole I/O clock either way of the
commands at most, which leaves CK's edge inside their slots; every load of build 95 started
the same, which says it is right for that build, not for every one.

### Loaded again after three hours of streaming (2026-12-19)

Right after three hours in which build 96 streamed the test pattern at up to 250 MB/s
(docs/development/testing.md, "The DLA-32 Plus", 5; loaded three times in them), build 95
(the same SHA-256, fetched from the server again) was loaded 150 times in a row, 8 s apart,
each read as before (`dla_fw load`, `usb3 stay`, `dla_capture 100000000 200000000 31` with
`LOGICA_WORDS`), from 18:38 to 18:58, firmware 0.2.0. **All 150 came up like the 105 loads
before them**: latency 6, every pin found and at slot 6, the trial passed, no pin with a bad
bit and no bad word in the 134 million words each (20 thousand million in all). The gated
start is now 255 loads of build 95 without a bad one. The temperature of the board was not
measured, so this says the start holds after hours of work at room temperature, not what
heat at the board's limits does.

## What a first build showed (2026-12-16)

A probe that is not committed (build 82, Pango Design Suite 2024.2-SP2) placed and routed on
the memory's pins: 1:8 deserialisers on `dq[0]` (T8), `dq[1]` (T6) and `dqs[0]` (N6) and an 8:1
serialiser on `ck` (U3), on a 400 MHz I/O clock from the PLL (800 MHz VCO) through
`GTP_IOCLKBUF`, the pins in `SSTL15_I` at 1.5 V. The suite accepted all of it. The 400 MHz
clocks were not constrained, so it says nothing yet of their timing.

## Not known

- **The memory's supply**, 1.35 V or 1.5 V: the board sets it, for the memory and the FPGA's
  pins to it alike; the pins' standard in the constraints (SSTL 1.5 or 1.35) only tunes the
  FPGA's input threshold and drive to it, so either choice is safe and a wrong one costs read
  margin, about 75 mV of threshold. Settled by trying, as the maintainer proposed
  (2026-12-16): SSTL 1.5 first, which the open project's design runs on this board with; if
  the calibration finds the read windows narrow, a build with SSTL 1.35 to compare, and the
  wider windows decide. A measurement at `DDR_VREF` (TP21) would settle it as well (half the
  supply: 0.675 V or 0.75 V).
- **Whether the PHY works on the memory**: it meets timing in the suite, but which way the
  delays' `DIRECTION` counts, whether a serialiser's `TI` of 1 lets the pin go, and how many
  slots the serialisers and deserialisers add are not stated by the facts so far. A bench
  design and the calibration find them. The strobe circuit stays unused until its wiring is
  known.
- **The board's traces** between the FPGA and the memory: whether they hold 400 MHz is shown
  only on a device; 333 MHz is the step back.

Where these facts on the suite's primitives come from is in [PROVENANCE.md](PROVENANCE.md).
