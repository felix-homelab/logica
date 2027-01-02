# Stream: samples packed and sent to the MCU

**Built and run on one DLA-32 Plus (2026-12-15): the MCU's HSPI block receives the packer's
blocks, and the host decodes them with the reference decoder and finds every sample right.
The samples are a test pattern made in the FPGA, not the inputs. Nothing here is for
installing.**

A design for the FPGA of the FNIRSI DLA-16/32 Plus that is the capture path without the
inputs: it takes a sample at a fixed rate, packs the samples into the blocks of the packed
stream with the [packer](../packer/README.md), and sends one block in each frame over the
link to the MCU with the [send design's sender](../send/README.md), one frame for every
credit. Where it stands in the whole is in [the gateware note](../README.md).

## What it does

- **Samples.** A sample every `DIVIDE` clocks of the sampling clock (100 by default: 1 MS/s;
  1 gives 100 MS/s, a sample in every clock; a start from the MCU sets it, below), from the
  first credit on.
- **32, 16 or 8 channels**, as the start says: one packer for each width, the others held
  in reset. With 16 or 8 only the first lines go in a sample, and a block holds 500 or 1,000
  samples that all differ instead of 250, so the link carries 2 or 4 times the rate of
  signals that do not pack into runs.
- **The sampling clock** is 100 MHz from the FPGA's PLL (`rtl/sample_clock.v`, Pango's
  `GTP_PLL_E1`: the 50 MHz oscillator times 12 is the PLL's 600 MHz, divided by 6). Until
  the PLL says it has locked, the sampling side is held in reset. Before it the designs
  sampled on the oscillator, at up to 25 MS/s. The simulations have no model of the PLL and
  sample on the oscillator (`SAMPLE_PLL` = 0). Sample n is
  `n[10] ? n[31:0] : {n[31:10], 10'd0}`: 1,024 samples that change at every sample, then
  1,024 that do not, so the packer makes plain blocks and blocks of runs in turn. The same
  function is `packed::stream_pattern` in `devices/fnirsi-dla/protocol`, which is what the
  host checks against.
- **A window before the packer** (`rtl/sample_window.v`): a ring of 4,096 samples in block
  RAM. The packer may fall that far behind before a sample is lost, which absorbs the
  link's bursts.
- **Drops what cannot be taken, and says so.** A sample that finds the ring full is counted
  as dropped; the count goes into the ring with the next sample (an entry holds a sample and
  the drops before it, so a sample can come in every clock), and when the packer gets there
  it is told, and the next block says where samples are missing and how many. Once full,
  the ring drops until half of it is free: each drop ends a block, and taking a sample
  whenever one place came free put a drop before nearly every sample, a block for every few
  samples, and the link never caught up (on a device at 100 MS/s, half the samples were
  lost so). That is how the stream is meant to report a full memory or a slow reader
  instead of passing on wrong samples.
- **A trigger**, set with the start: the first sample that has a value on chosen lines and,
  if asked, changed on one of chosen lines since the sample before, and that has the samples
  asked for before it. A match sooner after the start is passed over, so a capture always
  holds all the samples before its trigger that it asked for. Until then the ring keeps the
  newest samples, up to 4,088, and nothing goes to the packer or the link. When it fires
  the capture begins with the samples kept (its first block says at which index, flag-free:
  the samples before are not part of it), and the block that starts with the trigger's
  sample carries flag bit 5 ([packed-stream.md](../../devices/fnirsi-dla/docs/packed-stream.md)).
  Without a trigger the capture begins with the first sample, as before.
- **Two buffers of a block each** between the packer and the link: one is filled while the
  other goes out. A block goes out when the MCU has given a credit and a buffer is full.
- **No block waits long.** When no block has ended for 2^17 clocks (1.3 ms), the packer is
  told to send the block in work as it is (its `flush`). Lines that stand still would
  otherwise make one run that keeps a block from ending for minutes, and the host would see
  nothing.
- **Settings from the MCU** (`SETTINGS` = 1, which needs the link on the MCU's clock). The MCU
  sends frames the other way, which the receiver of the hear design takes
  ([gateware/hear](../hear/README.md)); their 26 free bits say what they are
  (`devices/fnirsi-dla/protocol`, `fpga` module, has the same):
  - **start** (1): word 0 the clocks per sample in bits 23:0 (0 keeps `DIVIDE`) and the
    channels in bits 25:24 (0 all 32, 1 the first 16, 2 the first 8, 3 the first 4 for the
    fast designs; `fpga::rate_word`),
    word 1 a word for the top
    (the inputs design's threshold, sign, test outputs and sweep), and for a trigger words 2
    to 5: the lines that must match, their values, the lines of which one must change, and
    the samples to keep from before (`fpga::Trigger`). Everything starts again:
    nothing owed, the count of frames and the frames' numbers at 0, both buffers empty, the
    packer from its first block, the sample index at 0. Sampling begins at the next credit.
    So the MCU switches its block on (its number to 0), sends a start, and relays: no fresh
    load of the design before each capture, and any rate of 100 MHz / 2 to 16,777,215 without a
    build.
  - **stop** (2): no more samples; the block in work goes out as the capture's last. A stop that
    comes while a start is still being done ends that capture before its first sample, without a
    last block. A start takes under a microsecond, or with the memory until the memory is empty.
    Until 2026-12-23 such a stop was forgotten and the design sampled on.
  - **describe** (3), with `REPORT` = 1 (the fast design's builds with the modes,
    [gateware/fast](../fast/README.md), "The report"): the next credit gets the top's report
    as a frame of its own, before any block, and begins no sampling. The stream and inputs
    designs have `REPORT` = 0 and ignore it.
  - Anything else, and a frame whose CRC is wrong, changes nothing. With `FRAMES` = 1 (the fast
    design's builds with the modes) the top sees every frame too and takes those with other free
    bits, and its status words follow the report ([gateware/fast](../fast/README.md), "The
    settings and the status"); the other designs have `FRAMES` = 0.

  A frame from the MCU is taken only while none of ours is under way. One of ours that is
  asked for in the moment the MCU asks gives way, as the research note says the open
  project's design does (`hspi_sender`'s `yield`): it takes its request back and goes after
  the MCU's frame.
- **The link** is the send design's sender: a header whose 26 free bits hold bit 25, which says
  that a design sent the frame and no command has (#492), and below it the count of
  frames sent, 256 payload words (one block), the CRC-32. It runs on the clock the MCU's HSPI
  block puts out (120 MHz on D13, only while the block is on) and sends a word in each of
  its periods, **120 MHz**: 480 MB/s raw (`HALF` = 0). The clock goes back to the MCU inverted
  through an output register of the I/O that works on both edges, and the request, valid,
  the words and the data lines' drive leave through registers of the same kind, so all of
  them change where the clock to the MCU falls. `HALF` = 1 makes the link's clock at half
  the MCU's instead, 60 MHz, in plain logic, as it was until 2026-12-18. `MCU_CLOCK` = 0
  runs it on the oscillator instead. The MCU's request, valid and data are taken where the
  link's clock falls and handed on where it rises (2027-01-01, not yet run on a device;
  [the link's timing](../fast/README.md#the-links-timing)). With the output registers the probe is on the data
  lines only with `PROBE` = 2 (below).
- **Two clocks, crossed at the buffers.** Samples, packer and the filling of the buffers run
  on the sampling clock, the link on the MCU's clock. Each buffer has a toggle on each
  side ("filled", "gone out"), and each side sees the other's through two registers, so a
  buffer can only look full or empty later than it became so, never sooner.
- **The light**: blue, on and off about every 0.7 s, while the design is loaded; green for a
  moment after each frame, which looks like a glow while frames go; red for about 0.3 s after
  samples were dropped. The PWM outputs are held low.
- `PROBE` = 1 puts the design's state on the 32 data lines between frames instead of letting
  them go, for `dla_fw hspi lines` (the bits are in `stream_core.v`, at `probe`). The MCU only
  reads those lines, so nothing fights. It found the fault below; it is 0 by default.
  `PROBE` = 2 puts a word from the top (`top_probe`) there instead, on the plain path and,
  since 2026-12-20, through the output registers too ([gateware/fast](../fast/README.md),
  "With the memory").
- With `WORDS = 1` and `MEMORY = 1` the core gathers four of the top's 32-bit block words into
  each 128-bit word of the memory's stage, the first in the low bits.

## Files

| File | What it is |
|---|---|
| [`rtl/stream_top.v`](rtl/stream_top.v) | the design: the test pattern, on the core |
| [`rtl/sample_clock.v`](rtl/sample_clock.v) | the sampling clock: 100 MHz from the PLL |
| [`rtl/sample_window.v`](rtl/sample_window.v) | the ring before the packer, the trigger and its window, drops in their place |
| [`rtl/stream_core.v`](rtl/stream_core.v) | what every capture design shares: the sampling clock, the drops, the packer, the two buffers, the link, the light ([gateware/inputs](../inputs/README.md) uses it too); with `MEMORY = 1` the blocks go through the DDR3's FIFO between the packer and the buffers, or past it while it is empty ([gateware/memory](../memory/README.md), "Blocks through the memory" and "The way past the memory"); with `WORDS = 1` the top makes plain blocks of several samples a clock itself and the window and the packers stand idle, and a start of 9 words gives the top its lane map ([gateware/fast](../fast/README.md)) |
| [`../send/rtl/hspi_sender.v`](../send/rtl/hspi_sender.v) | the sender, taken from the send design |
| [`../hear/rtl/hspi_receiver.v`](../hear/rtl/hspi_receiver.v) | the receiver for the MCU's settings, taken from the hear design |
| [`../packer/rtl/packed_encoder.v`](../packer/rtl/packed_encoder.v) | the packer, once for each of 8, 16 and 32 channels |
| [`constraints/stream.fdc`](constraints/stream.fdc) | the pins as the send design's, and both clocks |
| [`sim/stream_tb.v`](sim/stream_tb.v) | the simulation, with a model of the MCU's block |
| [`sim/check.sh`](sim/check.sh) | runs it and hands the blocks to the reference decoder |
| [`build.tcl`](build.tcl) | the build with Pango Design Suite |
| [`PROVENANCE.md`](PROVENANCE.md) | what was looked at to write this |

## Checking it in a simulator

```text
bash gateware/stream/sim/check.sh
```

It needs cargo and Icarus Verilog. The testbench asks for frames faster than blocks fill, then
one at a time with long pauses, so that samples are dropped, then fast again. With the link on
the MCU's clock its model of the MCU then sends settings as the MCU's block does, and gives
our requests no ready while it wants to send, as the upper end: a start with a wrong CRC,
which must change nothing; a start with both buffers full and a credit right behind it, for
8 channels; a start for 16 channels while frames are owed, after which exactly the frames
asked for come (the decoder takes the width from the blocks and checks the pattern's low
bits); twelve frames of
ours asked for in the very period the MCU asks; and a stop, after which the last block comes
and nothing more. The blocks after each start go to their own file, and the decoder checks
each. It checks each
frame as the MCU's block would (header, number, count, CRC) and writes the blocks to a file;
`stream_check` (an example of the protocol crate) then decodes them with the reference decoder
and checks that every block is good and in order and every sample is the pattern's. The
testbench has its own 120 MHz MCU clock, unrelated to the oscillator. It runs seven times:
with the link on the MCU's clock a sample every 3 clocks, every 2 clocks with the first
credit at an even and at an odd clock (see the fault below), and in every clock; with the
link on the oscillator every 3, every 2 and in every clock; and twice with a flush after 1,024 clocks, in which a block must end
within that time whenever the packer could send one. Ten copies of the design with one thing
wrong each (drops not told, told in the wrong clock, samples taken before the drop is told,
the buffers mixed up, written over or let go too soon, the index wrong or handed on wrong)
all fail it, and so do 16 copies with the settings or the flush wrong (a start with a wrong
CRC taken; what was owed, the count, the frame number, the index or the buffers kept at a
start; every credit starting sampling; no last block at a stop; a stop or the rate ignored;
ours not giving way, or a frame that gave way not owed again; sending while the start
crosses; no flush, or one in a clock a sample is due). Two captures with a trigger follow
the stop, each into its own file: on a pattern (the low 12 bits `0xC00`, which sample 3,072
is first) with 1,000 samples kept before it and credits so slow that the ring overflows,
which the decoder must find as drops at their place, every sample the pattern's, from
sample 2,072 with the trigger at 3,072; and on a falling edge of line 10 (at every
2,048th sample) with 2,049 asked for before it, a sample in every clock: the edge at 2,048
has one too few before it and is passed over, so the trigger is at 4,096 and the capture
from sample 2,047. In the overflow at most three
drops may be told to the packer. Last come 40 stops, 0 to 39 of the MCU's clocks after a start,
with a credit in between, none of which may leave the design sampling, and two starts right
behind another, whose settings must hold and which must wait for a credit of their own. Fifteen wrong copies of the window fail (firing before the
samples asked for are there, or one sample sooner, discarding after
the trigger fired, no mark, no skip to the window's start, drops not told, one short, not
counted, told twice, or the count kept after it went in, the sample after a drop lost, the
edge ignored, the mark one sample late, a third entry held, no dropping until half free);
three pass, as guards the testbench cannot tell from the right design: finishing with
entries still in the ring (the read ahead keeps the head full then), firing on a sample
that was not kept (none is dropped before the trigger), and the index not moved by a drop
(drops come only after the trigger's sample, and after it the index is not used). Three copies pass, and why: a guard
against a credit and a start reaching the sampling side in the same clock, which the
testbench cannot time; ours starting while the MCU asks, which the giving way then takes
back; and the flush's timer not started again by a block, which only costs small blocks. What a
simulator cannot show is whether the crossing between the clocks is safe: that rests on
the two registers on each side and on the device.

## Building it

```text
mkdir gateware\stream\build
pds_shell.exe -file gateware/stream/build.tcl -work_dir gateware/stream/build
```

The script takes the sender, the receiver and the packer from their folders, so the archive
for the build server has to hold `gateware/send`, `gateware/hear` and `gateware/packer` as
well.

With the settings and the flush (2026-12-16): 1,162 registers, 1,520 LUTs and 3 block RAMs;
1.6 ns to spare. `stream_top.bin` is SHA-256 `6b3e2762…6476`; one build serves every rate.

Built on 2026-12-15 with Pango Design Suite 2024.2-SP2, after the core was split out: 890
registers, 1,228 LUTs and 3 block RAMs of the PGL22G; 1.2 ns to spare in the worse of the two
clocks (the MCU's 8.33 ns). `stream_top.bin` (as committed then, 1 MS/s, link at 60 MHz) is 763,724
bytes, SHA-256 `facc42f649d84e0ad6cabd14f5e51baffed628a6b91e400ce5b8b1031b620260`; with
`DIVIDE` 2, `8f553d2a49319050fa06d5a8b24d5b54d7f5af75a49d78f705f903c6e689b4d7`. Both were
loaded and relayed 16,384 blocks each over USB 3, every sample right.

## On a device (2026-12-15)

Loaded with `dla_fw load` into the maintainer's DLA-32 Plus, which runs our firmware with the
HSPI receiver ([its results](../../firmware/application/README.md#the-link-to-the-fpga-2026-12-15)).
`dla_fw hspi blocks` switches the block on, takes blocks one frame at a time, reads each from
the MCU's receive buffer and checks it with the reference decoder, then asks for 255 frames at
once and checks one more block after them:

First with the link on the oscillator at 25 MHz (`MCU_CLOCK` 0, which was then the only
clock):

```text
> dla_fw hspi blocks 8             (DIVIDE 2: 25 MS/s)
  block 0: samples 0 to 1147, runs
  block 1: samples 1148 to 1397, plain
  block 2: samples 1398 to 1647, plain
  block 3: samples 1648 to 1897, plain
  block 4: samples 1898 to 2146, plain
  block 5: samples 129865 to 130113, runs, 127718 samples dropped before it
  block 6: samples 273828 to 274076, plain, 143714 samples dropped before it
  block 7: samples 388710 to 388958, plain, 114633 samples dropped before it
  then 255 credits at once: 254 frames in 2.79 ms, 0 with a CRC error
  block 263: samples 1078165 to 1078413, plain, after 255 blocks that were not read
9 blocks read and right, 2 of them runs: 3143 samples, each the pattern's; 1075271 samples the design says it dropped.
```

- **Every block was right and every sample in it the pattern's**: 25 loads, 693 blocks read
  one at a time and checked, at 1 MS/s and at 25 MS/s, plain blocks and blocks of runs.
  Before the fix below no block that came was wrong either.
- **Drops are reported where they happen**: between two blocks read 25 ms apart the design
  drops what it cannot keep, and the next block says how many; the decoder's count and the
  pattern agree on every one.
- **At 25 MS/s the link is what holds it up**: 254 blocks of 1,024 bytes in 2.79 ms, about
  93 MB/s, which is all a 25 MHz link clock carries (100 MB/s raw). That is the limit of
  how the clock is made here (half the 50 MHz oscillator), not of the MCU's block: the open
  project runs the link at 120 MHz, and the stock analyser streams about 250 MB/s over USB 3.
  At 1 MS/s the same burst takes 103 ms: the samples are then what holds it up.
- The firmware's polling counts 254 of the 255 frames of a burst; the next block's number
  shows that all 255 went (the same as with the send design).

Then with the link on the MCU's clock at 60 MHz, the design as committed then:

- **Every block right again**: 17 loads, 637 blocks read and checked (one run of 301), at
  1 MS/s and 25 MS/s.
- **At 25 MS/s the link no longer holds anything up**: a burst of 255 now takes 4.17 ms,
  longer than at 25 MHz, because it waits for blocks to fill. With the slower link, samples
  were dropped all through the burst and every drop pushed out the block in work half
  full; now the link takes the blocks as fast as they fill, whole. What the link itself
  carries at 60 MHz was measured with frames of 4,096 bytes (below): 236 MB/s.
- The polling counts 252 of 255 frames in a burst: frames now come every few microseconds.

The 60 MHz link was tried first with the send design, clocked from the MCU's clock in a
build that is not committed: bursts of 255 frames of 4,096 bytes took 4.43 ms each,
**236 MB/s** (at 25 MHz: 98 MB/s), and 7,650 frames checked one at a time and 15,300 in
bursts were right, in five loads. In the very first run after the first load the first
frame was flagged for its CRC; that did not come back and is not explained. Before that a
build that only counts the MCU's clock against the oscillator showed it at 120.0 MHz
(2,516,717 periods in 2^20 periods of 50 MHz) while the MCU's block is on, and stopped while
it is off.

**A fault it found:** the first build hung in 10 of 15 loads at 25 MS/s, always at the first
frame after samples were dropped. Read through `PROBE`, the design was telling the packer of
one dropped sample every other clock without end: with a sample due every 2 clocks, the
packer ready every other clock and the two in step, the telling itself made the sample of
that clock miss. Whether they fall in step depends on the clock the first credit comes in,
which is always the same in the simulator and not on the device. Now the packer is never told
in a clock in which a sample is due, and the testbench starts at an odd clock as well, which
makes the old logic fail. After the fix: 15 loads of 15 right at 25 MS/s, and 8 of 8 at
1 MS/s.

The light was not looked at. Afterwards the flash's design was loaded again
(`dla_fw supply reload`).

**Over USB 3 as well:** with our firmware's relay the MCU hands the blocks on to its stream
endpoint as they come. 935,232 blocks at 25 MS/s reached the host whole, every sample
right and none dropped
([firmware/application](../../firmware/application/README.md#passing-the-fpgas-blocks-on-over-usb-3-2026-12-15)).

## On a device with settings (2026-12-16)

Loaded once into the maintainer's DLA-32 Plus (firmware 0.2.0 with the send commands), then
`dla_fw usb3 relay` again and again, each switching the block on and sending a start with its
rate: 262,144 blocks at 25 MS/s (107 M samples), then 8,192 each at 1, 5, 25 and 10 MS/s,
and 4,096 at 1 kS/s, every block and sample right and nothing dropped; before that, with
the first build of the settings, twenty runs of 2,048 blocks in turn at 5 and 25 MS/s, all
right. Before the settings, every run needed the design loaded again. At 1 kS/s the flush
sends a block every 1.3 ms with a sample or two in it: 0.8 MB/s for almost nothing.

## On a device at 100 MHz (2026-12-16)

The sampling on the PLL's 100 MHz: 1,205 registers, 1,558 LUTs, 3 block RAMs and the PLL;
1.0 ns to spare (the PLL's clock in a group of its own in the constraints: before that the
suite timed its crossings to the MCU's clock as if the two were related and found 1.6 ns
short). `stream_top.bin` SHA-256 `20b380b0…5b38`. Loaded once:

| Rate | Blocks | Samples | Every sample right | Dropped, and said so |
|---|---|---|---|---|
| 50 MS/s | 262,144 | 107,334,524 | yes | 8,698 (0.008 %) |
| 50 MS/s | 16,384 | 6,710,090 | yes | 1,306 |
| 25 MS/s | 16,384 | 6,711,146 | yes | 0 |
| 1 MS/s | 16,384 | 6,711,146 | yes | 0 |
| 1 kS/s, 2 kS/s, 10 kS/s | 256 each | 336 to 3,361 | yes | 0 |
| 100 S/s, 500 S/s | 128 and 512 | one in each block | yes | 0 |

At 50 MS/s the pattern's stretches that change at every sample come at 200 MB/s, close to
what the link carries (236 MB/s), and now and then a few samples are dropped; the blocks say
where and how many, and the host counted them. Below 1 kS/s every sample goes in a block of
its own (the flush), so the host's reads have to be small enough to fill in time:
`stream_relay` takes the fewest packets a second it can count on and sizes its reads to fill
in half a second of them. Before that, 512 blocks at 100 S/s failed with "nothing came for
3000 ms" although blocks were coming.

## On a device with the window and the trigger (2026-12-16)

1,843 registers, 2,224 LUTs, 11.5 block RAMs (8 of them the window) and the PLL; 0.84 ns to
spare. `stream_top.bin` SHA-256 `b67e1acc…`. The first build had the window's count of
dropped samples enabled through `tick`, which compared the divider with `divide - 1`; the
inputs design missed 100 MHz by 0.39 ns on that path (the suite's timing report named it), so
`divide - 1` is now a register set at the start. Loaded once, with the start's trigger words
from `dla_fw usb3 relay ... trigger <mask> <value> <edge> <before>`:

| Rate | Trigger | Blocks | Every sample right | Dropped | Begins at | Fired at |
|---|---|---|---|---|---|---|
| 50 MS/s | none | 262,144 | yes | 0 | 0 | |
| 1 MS/s | low 20 bits `0x80000`, 1,000 before | 4,096 | yes | 0 | 523,288 | 524,288 |
| 25 MS/s | line 10 falling, 4,000 before | 4,096 | yes | 0 | 0 | 2,048 (before the trigger waited for its samples; now 4,096, from 96) |
| 50 MS/s | low 24 bits `0x123456`, 4,088 before | 65,536 | yes | 0 | 1,188,958 | 1,193,046 |
| 10 kS/s | any change of line 0, 100 before | 8,192 | yes | 0 | 925 | 1,025 |

Whether the window takes the link's pauses at 50 MS/s is not settled: with the first build
(the same window, before the change to `tick`) two runs of 262,144 blocks still dropped 7,949
and 5,797 samples, about as many as without the window (the table above); with this build one
run dropped none. On that first build, the first run after the load dropped 3.9 million in
65,536 blocks at 50 MS/s, and one long run ended with the endpoint stalled; neither came
again in the runs after, and neither has been explained.

The inputs design (gateware/inputs) with the same core: 2,011 registers, 2,375 LUTs, 0.49 ns
to spare, `inputs_top.bin` SHA-256 `5ec1f58c…`. 142 million samples at 50 MS/s with none
dropped; a rising edge of IN0 (the 1 MHz test output) fired where the inputs went from
`fffffffe` to `ffffffff`, and IN3 falling with IN2 low where they went from `ffffffff` to
`fffffff0`.

## On a device at 100 MS/s (2026-12-16)

A sample in every clock, with the window's entries carrying the drops before their sample,
the ring dropping until half free once full, and the packer waiting only for a sample that
ends its block. Stream: 1,910 registers, 2,329 LUTs, 19.5 block RAMs (16 the window, whose
entries are 66 bits), 0.29 ns to spare, `stream_top.bin` SHA-256 `3d8d02aa…`. Inputs: 2,078
registers, 2,473 LUTs, 1.10 ns to spare, `inputs_top.bin` SHA-256 `bd08a704…`.

| Design | Rate | Samples | Dropped, and said so |
|---|---|---|---|
| inputs, the test outputs on IN0 to IN3 | 100 MS/s | 284,939,123 in 2.85 s, twice | 0 |
| inputs, IN1 rising with IN0 high, 1,000 before | 100 MS/s | 71,230,593 | 0 |
| stream, every sample checked | 100 MS/s | 104,144,600 in 262,144 blocks | 42,839,960 |
| stream, low 20 bits `0x80000`, 4,088 before | 100 MS/s | 1,641,379, from 520,200, trigger at 524,288 | 553,169 |
| stream | 50 MS/s | 107,374,442 in 262,144 blocks | 0 (86,153 in the run before) |
| stream | 1 MS/s, 1 kS/s | 6,711,146 and 336 | 0 |

The square waves on the inputs pack into runs and go whole at 100 MS/s. The stream's
pattern has stretches that change at every sample, 400 MB/s at 100 MS/s, more than the link
carries; 70.8 MS/s of it arrived, every sample right, and the rest was reported where it was
dropped.

Two steps there showed on the device first. Without dropping until half free, the inputs at
100 MS/s lost half their samples: a drop before nearly every sample, and as many short blocks.
With it, they lost 0.19 %, in 260 drops of about 2,050 samples spread evenly over the run;
with a ring twice as deep the same total in 126 drops of 4,100, so the packer was slower
than the samples on average, not held up now and then. The packer then waited 8 cycles in
every block (its README), and with that gone nothing is dropped.

## On a device with 16 and 8 channels (2026-12-16)

Three packers: stream 2,956 registers, 4,194 LUTs (24 %), 23.5 block RAMs, 0.50 ns to spare,
`stream_top.bin` SHA-256 `b7f55e47…`; inputs 3,124 registers, 4,307 LUTs, 0.33 ns to spare,
`inputs_top.bin` SHA-256 `e9dfb1b5…`. Loaded once each, with `channels <n>` on the bench
command:

| Design | Channels | Rate | Samples, each right | Arrived | Dropped, and said so |
|---|---|---|---|---|---|
| stream | 32 | 100 MS/s | 104,151,466 in 262,144 blocks | 70.9 MS/s | 42,558,662 |
| stream | 16 | 100 MS/s | 178,945,241 in 262,144 blocks | 99.3 MS/s | 1,083,924 |
| stream | 8 | 100 MS/s | 268,435,682 in 262,144 blocks | 99.9 MS/s | 0 |
| stream | 16 | 50 MS/s | 44,739,833 | 49.9 MS/s | 0 |
| stream | 8, low 8 bits `0x80`, 2,000 before | 100 MS/s | 4,194,530, trigger at 1,152 | | 0 |
| inputs | 32 | 100 MS/s | 284,939,114 | 2.85 s of signal | 0 |
| inputs | 16 and 8 | 100 MS/s | 569,878,283 and 569,878,209 | 5.70 s each | 0 |

The pattern's stretches that change at every sample are what fill the link: at 16 channels
they are half the bytes, at 8 a quarter, and at 8 channels 100 MS/s of them arrive whole.

## On a device with the trigger waiting for its window (2026-12-16)

Until this build the trigger fired on the first match, even when fewer samples than asked for
had come since the start: through the driver (`dla_capture`, 1 MS/s, a rising edge of input 2
with 4,088 before) it fired at sample 3. Now it waits for them. Stream `stream_top.bin`
SHA-256 `3a3ec5df…`, 0.40 ns to spare; inputs 3,137 registers, 4,376 LUTs, 0.43 ns to spare,
`inputs_top.bin` SHA-256 `bbc56d1f…`. Each loaded once:

| Design | Rate | Trigger | Begins at | Fired at |
|---|---|---|---|---|
| stream | 25 MS/s | line 10 falling, 4,000 before | 96 | 4,096 (2,048 passed over) |
| stream | 25 MS/s | line 10 falling, 2,049 before | 2,047 | 4,096 (2,048 passed over) |
| inputs, through the driver | 1 MS/s | input 2 rising, 4,088 before | | 4,088, on the edge |
| inputs, through the driver | 1 MS/s | input 3 falling, 2,000 before | | 2,000, on the edge |
| inputs, through the driver | 50 MS/s | input 1 falling, 4,088 before | | 4,088, on the edge |
| inputs, through the driver | 100 MS/s | input 0 rising, 4,088 before | | 4,088, on the edge |

Through the driver the capture's sample 0 is the window's first, so the trigger's place is
the samples before it; "on the edge" is the level of that input before and at the trigger.

## On a device with a flush taken with a sample (2026-12-17)

The packer takes its flush together with the sample of that clock
([gateware/packer](../packer/README.md)); before, each flush took the place of a sample, and
the inputs design dropped 61,470 samples in 86 s at 100 MS/s when its lines stood still. To
keep 100 MHz with that, the packer's ready no longer looks at the other commands, and the
window keeps three compares in registers of their own instead of making them in the clock
in which it offers the head: `missed == 0`, `head_index != 0`, and the head at the
trigger's index. That last one is worked out a clock ahead for each way the head can move
(it stays, it goes on by one, a gap's count is told), so that only the choice among the
three waits for the packer. Before it, with the memory's controller beside the core, the
64-bit compare and the commands after it missed 100 MHz by 62 ps, and only one of four
placements met it, by 2 ps. Stream: 2,821
registers, 4,893 LUTs, 0.46 ns to spare, `stream_top.bin` SHA-256 `e24746c8…`. Loaded once:

| Rate | Blocks | Samples | Arrived | Dropped by the design |
|---|---|---|---|---|
| 1 MS/s | 16,384, every one right | 6,711,146 | 1.0 MS/s | 0 |
| 25 MS/s | 16,384, every one right | 6,711,146 | 24.9 MS/s | 0 |
| 50 MS/s | 16,384, every one right | 6,711,146 | 49.6 MS/s | 0 |
| 100 MS/s | 16,384, every one right | 6,501,279 | 67.4 MS/s | 3,017,175 |
| 25 MS/s, line 10 falling, 2,049 before | 64, every one right | 26,475 | | 0; begins at 2,047, fired at 4,096 |
| 25 MS/s, line 10 falling, 4,000 before | 64, every one right | 26,378 | | 0; begins at 96, fired at 4,096 |

At 100 MS/s the pattern at 32 channels is more than the link carries, so the design drops
what does not fit, as before; through the memory it does not
([gateware/memory](../memory/README.md)). The inputs design: 0 dropped at 100 MS/s with
and without the memory ([gateware/inputs](../inputs/README.md)).

## The link at 120 MHz (2026-12-18)

`hspi_sender` takes `HALF = 0`: a word in every clock, the header, the payload and the CRC
as before, and `index` a word ahead, because the block RAM's word comes a clock after it is
asked for. The clock to the MCU is then not made by the sender; `stream_core` sends its
own clock back inverted through a `GTP_OSERDES` in the mode `ODDR` and every other line of
the link through one more each (what that mode does was seen on the suite's model,
[PROVENANCE.md](PROVENANCE.md)). The simulator has no model of them and gets plain logic
with the same edges (`IO_REGISTERS = 0`), so the registers themselves are checked only by
the build and the device.

In the simulator: `check.sh` runs five more times with a word in every clock (a sample every
3, 2 and 1 clocks, a short flush, and on the oscillator), and the memory's script four more
(`gateware/memory/sim/check.sh`); the decoder finds every block and sample right.

Built (one placement each, timing met): `stream_top` in build 61 with 0.75 ns to spare
(`stream_top.bin` SHA-256 `8a320674…3959`), the memory's bench design with `CHECK = 3` in
build 60 with 0.71 ns (`249e9a8a…90bc`).

On a DLA-32 Plus with firmware 0.2.0, loaded with `dla_fw load` and read with
`dla_fw usb3 relay`, every block and sample checked by the host:

| build | rate | blocks | arrived | dropped by the design |
|-------|------|--------|---------|-----------------------|
| 60, with the memory | 1 MS/s   | 16,384    | 1.0 MS/s   | 0 |
| 60 | 25 MS/s  | 16,384    | 24.8 MS/s  | 0 |
| 60 | 50 MS/s  | 262,144   | 50.0 MS/s  | 0 |
| 60 | 100 MS/s | 262,144   | 77–80 MS/s | 0, three times |
| 60 | 100 MS/s | 1,048,576 | 79 MS/s    | 0 (429 million samples) |
| 61, no memory | 1, 25, 50 MS/s | 16,384 to 262,144 | the rate asked for | 0 |
| 61 | 100 MS/s | 262,144 | 79 MS/s | 28 million of 135 million, said so |

A trigger begins at 2,047 and fires at 4,096 at 25 and at 100 MS/s. The settings the MCU
sends (start, rate, trigger) arrive as before. At 100 MS/s the relay then carried 197 to
200 MB/s (242 to 245 MB/s with reads of one burst, later the same day, `firmware/usb3-research.md`), where the 60 MHz link gave about 189 MB/s and 73 to 76 MS/s: the link no longer
holds anything up, the firmware's own test stream reaches 219 MB/s on the same port, and
what is left is USB.

Then 252 runs in a row, each design loaded anew before its share: 84 each of build 61,
build 60 and, for comparison, the 60 MHz build 55, at 1, 25 (with a trigger), 50 and
100 MS/s, up to 262,144 blocks a run. All were complete and right. With build 60, 12.9 GB
in two runs of 21 s and 43 s at 100 MS/s, the memory full: every block right, 174 and 626
million samples dropped and said so, no block lost.

Before those, in about a quarter of an hour with build 61 loaded, the analyser left USB 3
and came back on USB 2 four times: once in a run, 1 MB into it, twice between two commands
and once while nothing was asked of it for a minute or two. The firmware leaves USB 3 by
itself only when the link is lost (its 10 s limit ends with the first command). It did
not happen again: not in the 252 runs, and not in 44 pauses of 1 to 60 s with build 60 and
with build 61 loaded, before and after a run. What it was is not known; nothing ties it to
the link's rate, and nothing rules that out.

Built as committed (one placement each, timing met): the inputs design 0.14 ns to spare
(build 62), the inputs design with the memory 0.38 ns (63), the memory's bench design
0.65 ns (64), the send design 13.5 ns (65).

The inputs designs keep `HALF = 1`: they were built but not run at 120 MHz on a device.

## Not done

- **The inputs.** The samples are made here. Which pin of each input pair to sample, the
  threshold, and sampling faster than one sample in a clock are the next parts.
- **The flush's time** is fixed at 1.3 ms; at slow rates it could follow the rate, so that
  a block is not sent for a sample or two.
- **Faster than 100 MS/s**: one sample in a clock at most. The PLL can make faster clocks;
  the inputs' deserialisers are the way to 1 GS/s, with several samples in a clock through
  the window and the packer.
- **The PLL's own input pin.** The oscillator's pin, B15, is not among the pins the suite
  lists for the PLL it chose, so the oscillator reaches the PLL through the general routing
  (a note in the build log). That adds jitter to the sampling clock; how much has not been
  measured.
- **A stop while frames go**, on a device: the testbench has it, the bench commands send the
  stop after the relay ended.