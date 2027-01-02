# Fast: the inputs at 1 GS/s, every stock stream mode, packed

**Simulated and built (2026-12-19), run on a device (2026-12-20). With the DDR3 in the path,
250 MS/s of 8 channels arrive without a drop from the first block: runs of 1 s to 60 minutes,
900 billion samples in the longest. Since the later 2026-12-20 the builds with the memory take
the mode from the start, every stock stream mode of the DLA-32 Plus and 32 channels at twice
stock's rate ("The modes", "The modes on a device"), and every width also at any lower rate of
1 GS/s divided by a whole number, down to 1 MS/s ("The rates"). Since builds 135 and 136 they
pack every capture at a word a clock, so each width also samples at twice its plain top (4
channels at 1 GS/s, 8 at 500 MS/s, 16 at 250, 32 at 125), gap-free while the signal packs:
about 64 million changes a second on the bench ("Packed"). The first release's build is these
builds with a report that offers the stock analyser's stream rates and no more ("The release
build"); its test pattern build has run on a device, stock's rates and the trigger ("The release
build on a device"). The release build ships in the DLA firmware releases; the other builds here are
for the bench.**

The first gateware step of issue #208 (modes up to 1 GS/s). The 32 inputs are deserialised in
the I/O at 1 GS/s, the lanes the start's lane map names are kept at the build's rate, packed into
one 32-bit word at a time on a 125 MHz word clock, and handed to the stream core on its 100 MHz
through a FIFO that counts what does not fit. The core sends plain blocks over the link, one in
each frame, as in every capture design ([gateware/stream](../stream/README.md)). Where it
stands in the whole is in [the gateware note](../README.md).

The builds without the memory have one mode: **8 lanes at 250 MS/s** (stock's 8-channel rate,
decided as the first bench target in #208), in plain blocks: 250 MB/s of samples, 256 MB/s in
blocks, within the link's 480 MB/s at 120 MHz. The two with the memory take the mode from the
start ("The modes") and pack every capture ("Packed"). Only the first release's build and its
pattern twin have a trigger ("The trigger in the design").

## What it does

- **Samples every input at 1 GS/s** (`rtl/fast_inputs.v`): the first pin of each input, 3.3 V
  CMOS, through a `GTP_IODELAY` (held at 0 steps) into a `GTP_ISERDES` in `IDES8` on a 500 MHz
  I/O clock, both edges: 8 sample times of 1 ns per 125 MHz word clock. Inputs 0 to 6, 8 and 16
  to 23 (bank R1) take the I/O clock through one I/O clock buffer, the others (R2) through a
  second, as in the timing probes 102 to 104 of #208.
- **Clocks** (`rtl/fast_clocks.v`): a PLL makes 1,000 MHz from the 50 MHz oscillator and
  500 MHz from that; the word clock is the I/O clock divided by 4 in the I/O. The start is the
  memory's (gateware/memory, #178): the I/O clocks are held at their buffers while the
  deserialisers and the divider let go of their reset, so they all take the same first edge. The
  reset comes from the oscillator's clock, which is not timed against the 500 MHz one, unlike the
  probes' reset that failed there. The core runs on 100 MHz from a second PLL
  (`gateware/stream/rtl/sample_clock.v`).
- **Chooses the lanes** (`rtl/fast_lanes.v`): lane i of a sample is input `map[i]`, from words 6
  to 8 of the start ([packed-stream.md](../../devices/fnirsi-dla/docs/packed-stream.md), "Which
  input each lane is"); a start without them reads inputs 0 to 7. The choice is made after the
  I/O cells, so it adds no skew.
- **Keeps one sample time in DIVIDE** (4: 250 MS/s) and packs K = 32 / LANES samples (4) into a
  word, the first in the low bits, as a plain block holds them: a word every second clock.
- **Crosses to the core** (`rtl/word_fifo.v`): 2,048 words in block RAM, Gray-coded pointers.
  **It drops whole blocks** (since 2026-12-20): at the first word of each block of 250 (one
  plain block's samples) it decides whether that block goes in whole. It drops the block when
  words are already owed or when fewer than 254 places are free by its own (slightly old) view
  of the reader, so a block it takes always fits. A dropped block's words are counted, and the
  mark with the count goes in at the next block's first word, between two blocks. `lost` counts
  every word dropped; `overrun` says a word of a block it had taken found it full, which the
  check makes sure never happens. Before, a single word was dropped when the FIFO was full and
  the mark ended the block in work early: a short block still took a whole frame of the link
  and a USB packet, so a drop made the next blocks cost more and the drops fed themselves at a
  small margin (on the bench below: 80,000 short blocks in a million at bursts of 5).
- **Makes plain blocks** (`rtl/plain_blocks.v`) as the layout says: header, number, the first
  sample's index, the samples, the count of words and samples, the CRC-32, worked out on the
  way and written straight into the core's two link buffers. A mark between blocks makes the
  next block's flag bit 4, its index further on by the dropped words' samples: **every drop is
  said by the design**, where and how many, and every block but the last before a stop is full.
  (A mark in the middle of a block would still end it early, the rest 0; the FIFO no longer
  writes one.) A stop ends the block in work, then an empty block with flag bit 3 goes as the
  capture's last.
- **Takes the start** through the core (`stream_core.v`, `WORDS = 1`): word 1 sets the
  threshold (bits 10:0 the duty of 2,048, bit 11 the sign, as in [gateware/inputs](../inputs/README.md);
  until a start duty 384, sign 0, about 0.91 V). Its other bits are not read: **the four
  PWM outputs are held low** and no start switches them on; in the first release's build an outputs
  frame does ("The outputs"). Word 0 (rate and channels) and the
  trigger words (2 to 5) are not read: the build fixes the rate and the lanes. A stop works as in the
  stream design.

`fast_top` samples the inputs; **`fast_pattern_top`** is the same path with the stream design's
test pattern in place of the inputs (sample n is `n[10] ? n : {n[31:10], 10'd0}`, its low 8 bits,
`packed::stream_pattern`), so that the host checks every sample with the existing checker.
The pattern enters after the deserialisers: in that build they have nothing to drive and the
suite removes them, so it proves the word clock, the FIFO, the blocks and the link, not the
I/O cells.

### With the memory

**`fast_memory_top`** and **`fast_pattern_memory_top`** are the same two builds with every
block through the board's DDR3 (`MEMORY = 1`): the memory's core from
[gateware/memory](../memory/README.md) (`memory_buffer`: its clocks, the controller, the PHY
and the check that hands it over), unchanged, and the stream core's way through it
(`stream_core.v`, `MEMORY = 1`, `BYPASS = 1`), as in the inputs design's memory build. The core,
the blocks and the FIFO's reading side then run on the memory's 100 MHz logic clock in place of
their own PLL's. While the memory is empty, blocks go past it; once the link falls behind they
go into it and come out in order. 512 MB are two seconds of 256 MB/s with nothing taken, so the
slow start of a USB stream and its short dips drop nothing. Until the memory has calibrated
(about a second after the load), and if it never does, every block goes past it as without it.

For this the stream core gathers four words of a `WORDS = 1` block into one 128-bit word of its
stage, the first in the low bits (the memory's word, as the packer's two words a clock fill
it), and has `PROBE = 2`: between frames the data lines show a word from the top for
`dla_fw hspi lines`, also on the link's I/O registers (before, the probe was on the plain path
only). The fast design's word:

| Bits | What |
|---|---|
| 31 | the memory is calibrated |
| 30 | samples were dropped since the start |
| 29:26 | `1010`, the word's mark |
| 25:0 | the most 16-byte words the memory held since the start: its high-water mark |

Designs without `WORDS` or with `PROBE` 0 or 1 are unchanged: the stream, memory and inputs
simulations pass as before (below).

### The modes

The builds with the memory (`MODES = 1`) take the mode from the start's word 0
(`rtl/fast_modes.v`): its width in bits 25:24, for 4 lanes the sample times a sample holds in
bits 27:26, and the nanoseconds a sample takes in bits 23:0. One divider (`rtl/fast_divide.v`,
"The rates") says for every mode which sample times are kept, and hands on up to 8 samples a
clock, each of all 32 inputs; `fast_modes` then chooses the lanes from them (by the start's lane
map, or the 32 inputs as they are), lays them side by side at the mode's width and gathers them
into words, one path for all modes. So whatever else looks at the samples, as the trigger of
issue #241 will, takes them from the same place and at every rate and channel count sees the
samples the capture keeps, those of inputs not captured included. Until a start, 8 lanes at 250
MS/s. The table is each width at its top rate (bits 23:0 0) and the two rates above it that the
first builds had as modes 6 and 7, now the 4-lane and 32-lane widths at 1 and 8 ns.

| Mode | Channels | Rate | Start's word 0 | Blocks | Raw | |
|---|---|---|---|---|---|---|
| 0 | 8 | 250 MS/s | `0x0200_0000` | 8 lanes | 250 MB/s | stock |
| 1 | 16 | 125 MS/s | `0x0100_0000` | 16 lanes | 250 MB/s | stock |
| 2 | 32 | 62.5 MS/s | `0` (or 16 ns) | 32 lanes | 250 MB/s | stock is 50 |
| 3 | 4 | 500 MS/s | `0x0300_0000` | 4 lanes | 250 MB/s | stock |
| 4 | 2 | 1 GS/s | `0x0700_0000` | 4 lanes, 2 times of 2 channels | 250 MB/s | stock |
| 5 | 1 | 1 GS/s | `0x0B00_0000` | 4 lanes, 4 times of 1 channel | 125 MB/s | stock |
| (3) | 4 | 1 GS/s | `0x0300_0001` | 4 lanes | 500 MB/s | more than USB |
| (2) | 32 | 125 MS/s | `0x0000_0008` | 32 lanes | 500 MB/s | more than USB |

**1 and 2 channels are folded**
([packed-stream.md](../../devices/fnirsi-dla/docs/packed-stream.md), "One and two channels"):
there is no width under 4 lanes, so a 4-lane sample holds 2 sample times of the 2 channels or 4
of the 1, the earliest lowest, at 16 or 32 sample times a word. Blocks are 4-lane blocks in every
respect; the start says the fold, and the host reads them unfolded. With lanes unused instead, 1
GS/s would be 512 MB/s and never without drops. The folds sample at 1 GS/s whatever bits 23:0
say. 32 channels at 125 MS/s, like 4 channels at 1 GS/s, is more than the core's way to the link
takes (about 310 MB/s in the simulation) and more than USB: it drops whole blocks, said, from the
start, and is here to show what those rates need (#208's packer).

The builds without the memory (`MODES = 0`) are as before: `LANES` and `DIVIDE` by parameter,
8 at 4 built.

### The rates

Since builds 131 and 132 (the report's version 0.2.0) every width samples at **any rate of
1 GS/s divided by a whole number** of nanoseconds, from its top rate down
(`rtl/fast_divide.v`): the start's bits 23:0 are the divide, 0 the width's top. It keeps every
divide-th sample time of 1 ns, the first at time 0, so the top rates keep the sample times
they kept before, sample for sample. A clock of the word clock holds 8 sample times; with a
divide under 8 it keeps 1 to 4 of them (8 for 4 lanes at 1 ns), at 8 or more one in every
divide / 8 clocks, and they are packed as before, K samples to a word. The folds take every
sample time (divide 1). A divide smaller than a
width can take in one word a clock (8 lanes 2, 16 lanes 4, 32 lanes 8, 4 lanes 1) is taken as
that.

| Lanes | Top (divide) | Offered (the report) | Faster, taken but not offered |
|---|---|---|---|
| 4 | 500 MS/s (2) | 500 MS/s down to 1 MS/s | 1 GS/s (1) |
| 8 | 250 MS/s (4) | 250 MS/s down to 1 MS/s | 500, 333 MS/s (2, 3) |
| 16 | 125 MS/s (8) | 125 MS/s down to 1 MS/s | 250 to 143 MS/s (4 to 7) |
| 32 | 62.5 MS/s (16) | 62.5 MS/s down to 1 MS/s | 125 to 66.7 MS/s (8 to 15) |

The faster ones are more than 250 MB/s of samples, the most the relay passes with room
(268 MB/s at most): they drop whole blocks, said, as soon as the memory is full.

**Which rates.** The design takes every whole divide from the top to 2^24 - 1 ns; which of
those a person is offered is the driver's list (`driver/src/design.rs`, `RATES_HZ`): the
1-2-5 steps (500, 200, 100, 50, 20, 10, 5, 2, 1 MS/s) and the powers of two above them (250,
125, 62.5 MS/s), 25 MS/s, and the stock analyser's 40 and 4 MS/s (25 and 250 ns), as far as
a width's top allows. Every entry from 1 GS/s down is a whole number of nanoseconds, so no
step needed a divider of its own. `check.sh` also runs 25 and 250 ns, on 8 and 32 lanes. The
report says 1,000 as the most divide (1 MS/s, `design::FAST_MOST_DIVIDE`): the floor this step
was asked for, and the slowest rate tried on a device. Slower would only need a larger number in the report; a block of 4 lanes
at 1 MS/s already takes 2 ms to fill, at 1 kS/s it would take 2 s, which the host's stop and
live view have not been tried with.

**Plain blocks, not the packer.** A divided rate keeps plain blocks, also where its raw rate
(at most 100 MB/s under the tops) would let the stream core's packer run: every rate the
report offers is at most 250 MB/s of samples, which the memory and the relay carry without a
drop (below), and a lower rate only needs less. The packer takes one sample a clock of 100 MHz
on the core's side, where the fast design hands over words of up to 32 samples; putting it
there is the packer at several samples a clock (#208 step 8), which is what the rates above
the tops need, not these. So the blocks a divided rate sends are the blocks the host's checker
and the driver already read, and the only new thing on the way is which samples are kept.

**32 channels at 100 MS/s is not offered.** It is 400 MB/s of plain samples: the core's way to
the link passes about 310 MB/s in the simulation (77.9 MS/s of 32 channels) and the relay
268 MB/s at most on a device, so it drops whole blocks, said, on every host. The 125 MHz word
clock is not the limit: a word a clock is 500 MB/s, and 100 MS/s is a word in 10 ns. It
needs the packer (#208 step 8), and until then the inputs design's packed 100 MS/s is the way
to it. A start that asks for it gets it, with the drops said (below).

### The report

The builds with the modes answer a describe frame with their report
([packed-stream.md](../../devices/fnirsi-dla/docs/packed-stream.md), "The design reports
itself"; `stream_core.v`, `REPORT = 1`), at the next credit, before any block; that credit begins
no sampling. The words are the protocol crate's (`design::fast`), written into
[`rtl/fast_report.v`](rtl/fast_report.v) by
`cargo run -p logica-fnirsi-dla-protocol --example design_report verilog` (`check.sh` fails when
the file is not what it writes): name `fast` or `fast pattern`, version 0.1.0, base 1 GS/s, most
divide 16, 32 inputs of which any may be chosen, the memory present with 512 MiB and calibrated
as `mem_ok` says when asked, and the widths. Since version 0.2.0 (builds 131, 132) the most
divide is 1,000 and no width is "top rate only" ("The rates"); builds 126 and 127 said version
0.1.0, the most divide 16 and every width "top rate only":

| Lanes | Top rate | Flags |
|---|---|---|
| 4 | 500 MS/s (divide 2) | folds 2 and 1 channels at 1 GS/s |
| 8 | 250 MS/s (4) | |
| 16 | 125 MS/s (8) | |
| 32 | 62.5 MS/s (16) | |

None needs the memory by the layout's measure (256 MB/s of blocks is within the link's 480), and
it is not that the design cannot run without it: past an uncalibrated memory the blocks go
straight, with the drops of a relay that has 4.6 % to spare. "Top rate only" and "folds" are
the two flags added to the layout for this design (packed-stream.md); without "top rate only"
version 0.1.0 would have been offered 8 channels at 100 MS/s and sent 250. The rates above the
tops (4 channels at 1 GS/s, 32 at 125 or 100 MS/s) are not reported: they drop. The driver
(`driver/src/design.rs`) offers, for version 0.2.0, the rates of its list from 500 MS/s down
to 1 MS/s, each on the narrowest width that holds the channels and takes it (3 channels at
200 MS/s on 4 lanes, at divide 5), and for 1 and 2 channels also 1 GS/s folded (it asks for
the fold since #231); for version 0.1.0 the four tops and the fold only. No protocol addition:
the report's layout already says a width that divides (no flag) and the most divide.

**Read on a device on 2026-12-23**, from build 135 through the firmware of #227: name `fast
pattern`, version 0.3.0, base 1 GS/s, most divide 1,000, the four widths, the four rates that
pack, 32 inputs of which any may be chosen, the memory present with 512 MiB and calibrated
(`dla_fw design`). No capture through the driver was run on that report; captures on the release
pattern build's report followed the same day ("The release build on a device"). The inputs builds'
reports have not been read on a device.

**The threshold in volts (tag 10) is not in any report yet** (#241, slices B2 and D3). Until it is, the
driver takes what was measured on the DLA-32 Plus (`BOARD_THRESHOLD`), and Logica offers a threshold on
that model only. `dla_fw usb3 threshold` measures it and `dla_fw threshold fit` gives the values
([bench/threshold.md](../../devices/fnirsi-dla/bench/threshold.md)). What it takes to
put it into the report:

- `design::fast_release` gets them as `features.threshold` and the next version number;
  `design_report verilog release` then writes `rtl/fast_release_report.v` anew. No other source
  changes: the start's word 1 sets duty and sign already.
- 9 more constant words in each of the four reports: 44 with the checksum in the inputs build and 46
  in the pattern build, 50 and 52 with the six status words, of the 64 a frame holds.
- The words are constants behind the core's word select: some LUTs, no register, no block RAM and
  no new path to the pins. How many LUTs and what it does to the slack is **not built**, so not
  known. It needs a new build, and with it the checks of a new release image.

### The settings and the status

Since version 0.5.0 of their reports (#241, slice G2) the builds with the modes say in the report
that they take settings frames of version 1 (tag 12), and send six **status words** after the
report's checksum: which settings are in force
([packed-stream.md](../../devices/fnirsi-dla/docs/packed-stream.md), "Features and status words",
"Settings frames"). [`rtl/fast_settings.v`](rtl/fast_settings.v) has both. It sees every frame of
the MCU as the core's receiver gives it (`stream_core.v`, `FRAMES = 1`), on the link's clock.

- **A frame takes effect as a whole or not at all**: only when its CRC and its version are right,
  it has all its words, and each value is one the protocol crate's reader takes (1 to 16 levels,
  each counting to at least 1, the six conditions; a period of at most 2^28 - 1 units, no high time
  over it; the light's four states). Its words wait in a shadow until then: for a trigger table the
  half of a RAM that is not in force, for the outputs registers.
- **A frame that is not taken changes nothing but the count of frames refused**, in status word 4.
  So are frames with a wrong CRC and with free bits nobody knows counted.
- **What a design cannot do it does not confirm**: it refuses those frames. `TAKES` in
  `fast_design.v` switches each kind on: the trigger table, the outputs and the light's states, all
  three in the first release's build and its pattern twin and none elsewhere. The nonce
  of the start (its word 11) comes back in status word 1 in every build with the modes; a start of
  fewer than 12 words has none, and 0 comes back.
- **A trigger table that comes while a capture runs is refused** too, since the trigger reads the
  one in force until the capture ends. The host sends the table before the start.
- **How far the trigger got** is in status word 3: none in this capture, waiting or fired, and the
  levels completed. It holds after the capture until the next start, so a host can still ask after
  a stop which level was never reached. The word is looked at once, as the describe frame comes, and
  stands still while the status goes out.

The stream, inputs and memory designs and the builds without the modes have `FRAMES = 0`: the core's
expressions are then the ones from before, and the stream design maps to the same number of LUTs and
registers. Its bitstream is not bit for bit the same, as it is placed differently.

### The lanes in use

A width has 4, 8, 16 or 32 lanes, so 3 channels take 4 and 17 take 32, and the spare lanes carry
inputs nobody asked for. In a packed block a busy one ends the runs of the others. A start's word 10
names the lanes in use, bit i for lane i of the map (for channel i when folded); 0, or a start of
fewer than 11 words, is all of them. Bits past the width mean nothing. Every build with the modes
takes it and says so in tag 12, since version 0.6.0 of the bench builds' report and 0.9.0 of the
release's (#241, slice G8).

- **A lane that is not in use is 0 in every sample** (`rtl/fast_modes.v`), so it ends no run. The
  pattern builds do the same with the pattern's bits.
- **The trigger still sees its input**: it looks at the divider's samples, before the lanes.
- **The driver names them** (slice D5) to a design whose tag 12 says it takes them, against the
  fake firmware only; without word 10 every block is as before.

### Packed

Since builds 135 and 136 (2026-12-20, the report's version 0.3.0) the builds with the memory
**pack every capture** (`PACKED = 1`): the words of `fast_modes` go through the packer at a word a
clock ([gateware/packer](../packer/README.md), `word_packer.v`), which makes whole blocks of the
packed layout on the word clock; the blocks cross to the core in a FIFO of whole blocks
(`rtl/block_fifo.v`, 2,048 words) and go into the core's link buffers as they are
(`rtl/block_pass.v`), past the memory or through it as before. `word_fifo.v` and
`plain_blocks.v` stay for the builds without the memory (`PACKED = 0`, unchanged).

That makes **each width's top twice its plain one**, a word in every clock: 4 lanes at 1 GS/s,
8 at 500 MS/s, 16 at 250, 32 at 125 (and 100) MS/s, 500 MB/s of samples each. Those are
gap-free **only while the signal packs**: what the link carries is about 64 million changes of
the value a second (a token a change, 4 bytes, 8 for 32 lanes; "Packed, on a device"), and the
memory takes up what is more for as long as it has room (512 MiB: two seconds of a signal that
changes at every sample). Under the plain tops every signal is gap-free, as before.

- **Packed always, not only above the plain tops.** One path for every mode and rate: the packer
  never costs more than a plain block (the six words of a block that are not samples), a quiet
  signal costs almost nothing (a block a millisecond, about 1 MB/s at 1 GS/s), and there is no
  switch between two kinds of blocks to get wrong. The divided rates under the tops pack too.
- **The worst case** (a signal that changes at every sample, at a word a clock): the blocks are
  plain, and the sender writes 256 words of a block while 250 come in, so the packer drops a few
  words in every block; the core takes a word in each of its clocks of 100 MHz (400 MB/s), less
  than the 500 MB/s that come; and what the core passes on the memory takes up until it is full.
  Every drop is between whole blocks, counted, and said in the next block (flag bit 4, the
  index further on): **no block is cut short, no number skipped, never a wrong sample.**
- **The test pattern with a period.** The pattern build takes the start's word 9 (bits 23:0)
  as the samples the value holds: sample n is `n / period` (its low bits, the lanes'),
  `packed::period_pattern`. 0 is the stream pattern of before, 1 a change at every sample (the
  worst case), more a signal that changes every so many samples; a period must be 1 or at least
  K (the samples of a word; `fast_divide` makes at most one change a clock otherwise). The
  inputs build does not read word 9. The core keeps a start's words 0 to 9 (`stream_core.v`,
  `start_more`); its other users read words 0 to 8 as before.
- **The report** says the faster rates in a field of their own (tag 8, "rates that pack",
  [packed-stream.md](../../devices/fnirsi-dla/docs/packed-stream.md)), each needing the memory,
  so that a host from before reads the plain tops of version 0.2.0 and nothing else. The driver
  offers them as each width's top, marks the plan (`Plan::packs`), and when such a capture
  dropped, says why in a note: above the plain top, gap-free only while the signal packs.
- **No trigger in the bench builds**; the first release's has one ("The trigger in the design").
  A trigger is not honoured by the others: the design reports no window (tag 6 absent), but the driver
  does not yet read that as "no trigger" and would send one (to be decided: refuse a trigger
  for a report without a window).

### The release build

**`fast_release_top`** (`build_release.tcl`) is the capture design of the first release (issue
#241, slice R1), and **`fast_release_pattern_top`** (`build_release_pattern.tcl`) the same with
the test pattern, for long runs on the bench without a signal source. They are
`fast_memory_top` and `fast_pattern_memory_top` with one parameter more (`RELEASE = 1`), and
that changes one thing, the report:

| Channels | Offered up to | Divide | Samples | When the signal does not pack |
|---|---|---|---|---|
| 1 | 1 GS/s, folded | 1 | 125 MB/s | 128 MB/s in blocks |
| 2 | 1 GS/s, folded | 1 | 250 MB/s | 256 MB/s |
| 3 to 4 | 500 MS/s | 2 | 250 MB/s | 256 MB/s |
| 5 to 8 | 250 MS/s | 4 | 250 MB/s | 256 MB/s |
| 9 to 16 | 125 MS/s | 8 | 250 MB/s | 256 MB/s |
| 17 to 32 | **50 MS/s** | 20 | 200 MB/s | 204.8 MB/s |

and below each the stock's other rates down to 1 MS/s, 40 and 4 MS/s included.

- **The packer and the DDR3, together, for every capture.** The issue first planned plain blocks
  for the release; the maintainer decided for the packer on 2026-12-23. The rates offered are
  gap-free for any signal, as in plain blocks, because none is more than 256 MB/s when nothing
  packs. What packing adds is room: an ordinary signal needs far less of the link, and the
  memory then bridges a much longer stall.
- **The memory is one FIFO over all of the 4 Gbit** (2^25 words of 16 bytes, 512 MiB). With a
  signal that does not pack it bridges a link that takes nothing for **2.1 s** at 250 MB/s of
  samples (256 MB/s in blocks), 2.6 s at 32 channels and 50 MS/s, 4.2 s with 1 channel. After
  that whole samples are dropped, counted and said.
- **The limit is the report's, not the design's** (`rtl/fast_release_report.v`): name
  `fast release` or `fast release pattern`, version 0.9.0 (0.4.0 until
  the status words, 0.5.0 until the trigger, 0.6.0 until the outputs, 0.7.0 until the light, 0.8.0 until the
  lanes in use), its trigger in tag 9 (16
  levels, a count up to 255, inputs not captured, folded too, 250 words before), its four outputs in
  tag 11, 32 lanes at divide 20 at the least, no faster rates for a signal that packs (tag 8), and tag 13, the stock's rate table
  ([packed-stream.md](../../devices/fnirsi-dla/docs/packed-stream.md)). A start that asks for a
  faster rate still gets it, so the bench can use the same image for more, and lifting the limit
  later changes the report only.
- **What the host does with it.** The driver reads tag 13 and offers the stock's 15 rates and no
  others: 62.5 MS/s is refused at every channel count, and 32 channels stop at 50 MS/s. A
  version of Logica from before it read the tag skips it and also offers 62.5 MS/s up to 16
  channels. `rtl/fast_release_report.v` is written by `design_report verilog release` from
  `design::fast_release`, and `check.sh` fails when the file is not what that writes; the
  testbench also reads it field by field.

**The trigger through the driver.** With `fast_release_pattern_top` loaded and the analyser on
USB 3, the driver's [`dla_trigger`](../../devices/fnirsi-dla/driver/examples/dla_trigger.rs)
takes random triggers and compares where each fired, and every captured sample, with the protocol
crate's reference and the pattern. No output is switched on, and nothing needs to be wired.

```text
cargo run --release -p logica-fnirsi-dla --example dla_trigger -- <channels> <MS/s> [seconds] [seed]
cargo run --release -p logica-fnirsi-dla --example dla_trigger -- never <channels> <MS/s> [seconds]
```

The second form waits for triggers that never come and stops them. A pattern ignores the lane map,
and with 1 to 8 channels its lines repeat every 2,048 samples, so neither shows here. The program
builds and its checks of its own comparing run with `cargo test`; on a device it ran on 2026-12-24
(below). **Open:** with fewer than 14 channels and other inputs than the first ones it reports wrong
samples, because it compares by channel number while the pattern ignores the lane map. That is a
fault of the tool.

### The release build on a device

Two runs on the maintainer's DLA-32 Plus on 2026-12-23, both with a test pattern build, our
firmware of #227 installed (it says 0.2.0), USB 3 at 5 Gbit/s, nothing wired, the outputs off, the
design loaded into volatile memory (#241).

- **Stock's rates, build 176** (`e9dd71a9...`, report 0.4.0), read with `dla_fw` from `c4af2f5`,
  every block and sample checked: 2 channels at 1 GS/s, 4 at 500 MS/s, 8 at 250, 16 at 125 and 32
  at 50 MS/s, 60 s each and the last two also with a change at every sample, and 32 at 40 and
  4 MS/s, 20 s each. Nine runs, 102.5 million blocks, none lost or wrong, no sample dropped. 1
  channel, the other rates, long runs, the inputs build and captures through the driver were not
  run.
- **The trigger through the driver, build 228** (`d7ea1b84...`, report 0.6.0), with the driver of
  `main` at `16b1c2c` changed locally (not committed) to ask the design for its report twice.
  About 38,000 captures at 1 to 32 channels, from 1 MS/s to 1 GS/s, each with its trigger table and
  a start with settings that named no lanes in use: the trigger's place and every sample compared
  with the reference. The trigger fired on the right sample in every capture that ran; 47 captures
  of 1 channel at 1 GS/s had a wrong sample from a fault of the driver. The pattern ignores the lane
  map, so that a trigger on an input and the capture of that input agree is not shown, and with 1 to
  8 channels a trigger off by a multiple of 2,048 samples would not show.

Four faults came out around the trigger: the first answer to a describe frame was often an old one
(#276, #277), an edge was lost after 16,384 busy samples (#275), a stop sometimes did not end the
capture (#282, #285), and a relay ended after 2 s without blocks while a capture waited (#274).
The fixes had not run on a device then.

**With firmware 0.1.0, builds 246 and 245, 2026-12-24** (#241). The release builds of `main` at
`5f01a4b`, with the gateware's fix: 246 (`fast_release_pattern_top`, `f25e7ddd...`, slack
+0.862 ns) and 245 (`fast_release_top`, `e960c839...`, slack +0.936 ns). Firmware
[installed that day](../../firmware/application/README.md#installed-on-2026-12-24-what-ran), the
driver of `main` at `2f89fa1`, USB 3 at 5 Gbit/s, nothing wired, no output switched on, loaded over
USB into the FPGA's memory.

- Both load, report themselves (0.9.0, memory calibrated) and capture.
- **Build 246:** triggers for 55 s at each of 1 channel at 1 GS/s, 4 at 500 MS/s, 8 at 250, 16
  at 125 and 32 at 50, 10, 20 and 40 MS/s, 47,804 captures in all, every one right with no drops.
  The rows of 1, 4 and 8 channels come from a bench program that compares by position: the pattern
  does not go through the lane map, and `dla_trigger` compared by the channel's number then, which
  gave errors of its own below 14 channels (corrected since, #300).
- **Build 245:** 0.5 s at every offered rate for 1, 2, 4, 8, 16 and 32 channels, 77 of 77
  complete with no drops. The inputs stood high, so this shows no signal.
- The four faults of 2026-12-23 were not seen again, with one reservation: the stop is not proven
  gone. The design counted 2 refused frames of unknown type in about 5,000 stops, which the driver's
  retry would hide. New faults came out around a command during a stream and a program frozen while
  it waits ([the fault by fault
  account](../../firmware/application/README.md#installed-on-2026-12-24-what-ran)).

Not run: the outputs, the light seen by anyone, the lanes in use on their own, long runs, and
real signals on the inputs.

### Blocks of changes

`fast_changes_top` (`build_changes.tcl`) and `fast_changes_pattern_top` (`build_changes_pattern.tcl`)
are the two release builds with [`changes_packer`](../packer/README.md#blocks-of-changes) in the
place of `word_packer` (`CHANGES = 1` in `fast_design.v`, 2026-12-24, #250;
[ADR 0021](../../docs/adr/0021-blocks-of-changes.md)). They send changes wherever that saves something,
and are the bench's reference for the builds of the next section, which are the ones meant for a release
(maintainer, 2026-12-26).

- **All else is the release's**: modes, trigger, gate, memory, settings, outputs, light. A block
  begins at the trigger's word, block 0 of a triggered capture has exactly 250 words, and what does
  not pack goes as plain blocks.
- **The packer is told the fold.** With 1 or 2 channels in 4 lanes the samples to compare are 1 or 2
  bits apart; the packer of runs has no use for that.
- **The report tells it apart**: name `fast changes test` or `fast changes pattern`, tag 15, which
  says that blocks of changes come, and interface 2 (tag 14), with which a Logica from before refuses the
  design when the analyser is opened. `rtl/fast_changes_report.v` is written by
  `design_report verilog changes` from `design::fast_changes`; `check_changes.sh` fails when the file
  is not what that writes.
- **The release build does not change by it.** `fast_release_top` and `fast_release_pattern_top` built
  from the sources of 2026-12-24 (247, 250) have the bitstreams of 243 and 244, byte for byte.

### Changes when needed

`fast_needed_top` (`build_needed.tcl`) and `fast_needed_pattern_top` (`build_needed_pattern.tcl`,
2026-12-26, #250) choose for each block: plain while the link to the computer keeps up, because the
computer reads a plain block with least work, and changes once it does not
([ADR 0021](../../docs/adr/0021-blocks-of-changes.md), "Changes when needed", has the reasons and
the model's figures). This is the design to be released. Three parameters of the top say when:

| Parameter | Value | Meaning |
|---|---|---|
| `PLAIN_FROM` | 1,024 | while the link keeps up, a block whose first 250 words need this many groups of 4 bits or more goes plain (of 2,000; a multiple of 128). 1,920 or more: always changes where they save something |
| `PRESSED_LOG` | 21 (32 MiB) | the link counts as behind from 2^21 words of 16 bytes held in the DDR3 |
| `EASED_LOG` | 18 (4 MiB) | it counts as keeping up again under 2^18 |

- **The pattern build has 256** for the first, because the pattern needs 280 to 720 groups: with
  1,024 it would never go out plain.
- **The link counts as behind** until the memory is calibrated, and always in a build without one.
- **What the memory holds is counted on its clock** and crosses to the packer's as one bit through two
  registers. A block goes by what that bit says with its first word.
- **The report's name** is `fast needed` or `fast needed pattern` (`rtl/fast_needed_report.v`, from
  `design::fast_needed`); its interface is that of the section before, and tag 15 says besides that the
  levels can be named. What they are is not in it.
- **A start can name other levels for its capture** (2026-12-26), so that the bench needs no build for
  each: bits 27:14 of its word 1, above the threshold's, each field 0 for what was built. 17:14 is
  `PLAIN_FROM` / 128, where 15 sends changes always, as the builds of the section before do; 22:18 and
  27:23 are the two logarithms. `dla_flow` and `dla_accept` set them (`--plain-from`, `--pressed-mib`,
  `--eased-mib`). Logica names only the first, 1,920, and only above 250 MB/s of samples ("On the bench"
  below); `dla_fw` names none.
- **What a capture did can be seen afterwards**, without anything new in the stream: every block says its
  kind, so the driver counts the plain ones and the changes and how often they took turns, and the
  memory's high-water mark is on the data lines between frames as before ("With the memory" above).
  `dla_flow` and `dla_accept` print both. A turn of the link's word that no block shows, because
  the signal needs less than `PLAIN_FROM` anyway, is not counted.

### Inputs held high

An input pin whose wire is HIGH when the FPGA gets its supply is held HIGH from then on: it ignores its
wire and the threshold ([#449](https://github.com/felix-homelab/logica/issues/449)). The level in the
first 5 ms or so of the supply decides, long before a design is loaded, and no pull, keeper or hysteresis
setting of the pins changed it ([on the bench](#on-the-bench-inputs-held-high-2027-01-02)). So the two
designs that are released pull all their input pins LOW once, which lets a held pin go:

- **One window of 1 us, 1 ms after the clocks run** (`rtl/input_release.v`, `rtl/pin_release.v`). Before
  and after it the pins are inputs. The value driven is a constant 0 and the enable is 0 from the
  configuration on.
- **Nothing opens it again** until the FPGA loads a design anew: no command, no start of a capture, no
  reset. A capture that started in the design's first millisecond would record it as 1 us of LOW.
- **A stopped clock ends it.** The window is counted on the board's 50 MHz, its permit on the FPGA's own
  oscillator (`GTP_OSC_E1`, about 10 MHz), and either ends it when the other stops. If both stopped in
  that same microsecond the pins would stay LOW, at the current below.
- **What a connected circuit sees:** its wire pulled towards 0 V for 1 us through about 95 kOhm: some 35 uA
  from a wire at 3.3 V. The resistance is measured on one DLA-32 Plus; the most the FPGA's pin has to take,
  with the threshold's network and the hold, is calculated at 0.4 mA a pin and 13 mA for all 32. The drive is
  the weakest there is (4 mA) and the slew slow.
- **The second pins** of the inputs are not driven.

The bench builds (`fast_release_top`, `fast_changes_top`, the patterns) do not have it.

### The DLA-16 Plus

`fast_dla16_top` (`build_dla16.tcl`, #454) is the design of the section before for the other model,
which has 16 inputs, on other pins. **It has run on one DLA-16 Plus, its owner's
([below](#on-a-dla-16-plus-2026-12-29)); nobody on the project has one.** What
differs is in [`dla16/`](dla16/), so that the release's build takes no file that this one changed:

- **The inputs.** `dla16/dla16_inputs.v` has 16 deserialisers and is built in the place of
  `rtl/fast_inputs.v`, under its module name. The design's inputs 16 to 31 read 0. The pins are facts from
  the open firmware project for the DLA-16 Plus
  ([pinout.md](../../devices/fnirsi-dla/docs/pinout.md#credit)); the design samples the first pin of
  each pair, as that project does.
- **Every other pin** is the release's: the build script takes the release's constraints without their
  inputs and adds `dla16/constraints.fdc`. `sim/check_dla16.sh` compares them all with the DLA-16
  Plus's list, and CI runs that part of it.
- **The report** is `fast dla16`, from `design::fast_dla16`: 16 inputs, no mode with 32 channels, and
  the DLA-16 Plus as the model it was made for, so that Logica refuses it on a DLA-32 Plus and the
  release's on a DLA-16 Plus. The rates are the release's: 1 and 2 channels at 1 GS/s, 4 at 500, 8 at
  250 and 16 at 125 MS/s.

All 16 pin pairs are inputs of the DLA-32 Plus too (IN6 to IN13 and IN22 to IN29), so the sampling can be
tried on that model from the bench. On 2026-12-29 build 391 ran there, loaded and not installed: each
channel follows its own input and none of the other 16, and 10 s at each top rate and at 16 channels
and 50 MS/s dropped nothing and had no wrong edge in the parts that were compared. That says nothing
about the DLA-16 Plus's board; the next section does.

#### On a DLA-16 Plus (2026-12-29)

**One DLA-16 Plus, tested by its owner**, on Windows 11 and USB 3. It ran build 391 of this design
(CRC-32 `1fa6ccd7`), from its own flash, with firmware 0.0.204, a trial build, under **another
bootloader. Not the release's package, and not our bootloader.** The design itself is the release's:
build 395, made from `main` at 0720818f, has the SHA-256 of build 391 (`12303163...e1925`). The numbers are from the tester's output
files; what only the tester saw is marked so.

| What | Result |
|---|---|
| The report | `fast dla16` 0.9.0, 16 inputs, memory present and calibrated, 512 MiB; asked for in two starts |
| The inputs | 16 of 16 in the right order: 1, 2, 3 and 5 kHz on four inputs at a time, only those four channels moved, each with its exact number of edges in 1 s |
| Top rates, 10 s each: 1 and 2 channels at 1 GS/s, 4 at 500, 8 at 250 and 16 at 125 MS/s | every sample, no drop, 20,000,000 of 20,000,000 edges of 1 MHz on IN0; the other wired inputs exact too |
| 16 channels at 125 MS/s for 600 s | every sample, no drop. The edges stop after 442 s, when the wires were taken off (the tester's word), and fit up to there |
| Trigger | 40 of 40: 16 channels rising and falling, 4 at 500 MS/s and 2 at 1 GS/s rising. One more waited 10 s for its edge |
| Cold starts | 10 of 10, five of them with 1 kHz on an input while plugging in |
| The four outputs | each alone and all together right on a second analyser, off when switched off, and off after unplugging while one was on |
| The light | orange, then white, purple while capturing (seen by the tester; not noted for each start) |
| The threshold, IN0 | flips at duty 356.5, 204 and 121 with 0.990, 1.655 and 2.014 V ([the line](../../devices/fnirsi-dla/bench/threshold.md#one-dla-16-plus)) |

**One input stayed HIGH** after an earlier start with a wire on it, until the next one
([#449](https://github.com/felix-homelab/logica/issues/449)).

What it does not show:

- **A capture's blocks through the memory.** Blocks go past it while the link keeps up, and also when it is
  not calibrated. "Calibrated" means that the memory gave back a written pattern with the write
  timing found on a DLA-32 Plus.
- **That the sampling clock is right:** the signals of the first four rows came from the design's own
  outputs, on its own clock.
- **Signals on IN4 to IN15 at the top rates.** They had theirs at 1 MS/s.
- The outputs in volts, USB 2, or a second DLA-16 Plus.

### On the bench: changes, and changes when needed

On 2026-12-27 the bench ran `fast_needed_top`, `fast_needed_pattern_top` and `fast_changes_top` (builds
320 to 322) and today's `fast_release_top` (`e960c839...`) beside them, on a DLA-32 Plus with the test
board and one MacBook (M5). Each was loaded, not installed.

- **Every sample was right with the pattern**: 19.4 million blocks at the release's rates, also over
  pauses of the program, through the turns between plain and changes, and with captures that ended on
  the way.
- **At the release's top rates every edge was right and the analyser dropped nothing** in `dla_accept`
  and `dla_flow`, on 1 to 32 channels, with the levels as built and others. Beside ten busy loops, 168
  captures at 8 channels dropped nothing either, with any of the three designs.
- **What the memory held at most** is within 7 MiB of what the length of a pause gives.
- **Every kind of signal took the kind of block the rule says.** The test board's `loop` at 24 million
  steps a second, in MB/s over USB:

| Channels, rate | `fast_release_top` | `fast_changes_top` | `fast_needed_top` |
|---|---|---|---|
| 1, 1 GS/s | 85 | 18 | 18 |
| 2, 1 GS/s | 255 | 32 | 32 |
| 4, 500 MS/s | 247 | 55 | 55 |
| 8, 250 MS/s | 256 | 97 | 97 |
| 16, 125 MS/s | 218 | 146 | 256 |
| 32, 50 MS/s | 205 | 204 | 205 |

- **The levels stay as they are built for these rates.** Going over to changes sooner saved no drop, as
  there was none, and cost processor time: random levels at 40 million steps a second on 8 channels
  took 4.7 s of it for 8 s of signal as built, and 8.5 s with `--plain-from 1920` or 1536, beside the
  ten busy loops.
- **At twice the release's rates** (4 channels at 1 GS/s to 32 at 125 MS/s, which Logica does not offer,
  #372) plain blocks come faster than the design hands them on: with the levels as built a busy signal
  dropped samples on 8 and 32 channels, on 8 while the memory was nearly empty. With `--plain-from 1920`
  nothing was dropped, 60 s on 4, 8 and 16 channels and 10 s on 32, also beside ten busy loops.
  `fast_release_top` drops there on 4, 8 and 32 channels. So the driver now sends 1,920 itself above 250 MB/s of
  samples; the image is the one that was tested. That the driver does it has been tested without the
  analyser only.
- **An older Logica** refuses the design when the analyser is opened, but says that it does not fit
  the firmware. Later ones say to update Logica (#401).

**When the computer is the slow part.** In 2 of 7 captures of 16 channels with the levels 128, 1 and
1 MiB, the memory was full at the end: `dla_accept`, which judges every edge, took 12 s for 8 s of
signal. The design samples on until it is stopped, so the memory filled after the last sample that was
asked for, and nothing was missing. A model of the memory shows why it does not recover: a computer that takes
plain blocks as fast as they come but changes more slowly than the signal goes on falling behind once
the design has gone over to them. With the built levels that takes a pause of more than 0.1 to 0.2 s first;
with 1 MiB, 20 ms are enough. The lower level does not matter for it, as the memory never empties that
far; a higher upper level bridges longer pauses.

To run it again, with programs built from these sources (`usb3 leave` first if the firmware is on
USB 3):

```text
dla_fw load fast_needed_pattern_top.bin
dla_fw usb3 stay
dla_fw usb3 relay 1048576 4 250000000 channels 8 fast changes
dla_fw usb3 relay 262144 4 125000000 channels 16 fast period 16 changes

dla_fw load fast_needed_top.bin             # then the same with fast_changes_top.bin, without levels
dla_fw usb3 stay
dla_fw usb3 fast 1048576 250000000 channels 8 changes
dla_flow --channels 8 --rate 250000000 --seconds 60
dla_accept loop 24000000 1 --rate 250000000 --channels 8 --seconds 60
dla_accept loop 24000000 1 --rate 250000000 --channels 8 --seconds 60 --plain-from 128 --pressed-mib 1 --eased-mib 1
```

`dla_accept` needs the test board and its wiring
([bench/acceptance.md](../../devices/fnirsi-dla/bench/acceptance.md)). `dla_trigger`, `dla_flow`,
`dla_accept` and Logica itself read tag 15, so they need no word for it. For the way to changes and
back, hold the program for about 0.3 s while it reads (`kill -STOP`, then `kill -CONT`); the last line's
levels make the design go over and back often. What is still to be tested:

- **A long run**, an hour or more at the release's top rates.
- **The app's window** with this design, idle and while it draws a busy capture.

### On the bench: inputs held high (2027-01-02)

One DLA-32 Plus with firmware 0.1.1 and the test board at 3.3 V, each design loaded over USB and not installed:
build 540 (`76087bb3...`, `fast_needed_top` with the release of held inputs) and its control, `main` without it
(504, `aa0a671b...`). IN21 is left out, its wire is swapped with IN22's. Every start: the supply off for 1.2 s, then the load,
with 1 to 6 wires at random HIGH throughout, HIGH and let go 0.6 s into the load, LOW, or all open. "Held" is
HIGH at the highest threshold, 9.3 V. The two designs took turns in random order. So that the threshold at the
start counts too, both were also built with it at -5 V (541, 552) and at 9.3 V (549, 553), there with the window after 100 ms.

| Threshold at the start | Wires | With it: starts with a held input | `main`: starts with a held input (inputs) |
|---|---|---|---|
| 0.9 V, as released | HIGH throughout | **0 of 20** | 20 of 20 (56 of 66) |
| | HIGH, let go | **0 of 20** | 19 of 20 (45 of 56) |
| | open; LOW | 0 of 20; 0 of 20 | 0 of 20; 0 of 20 |
| -5 V | HIGH throughout | **0 of 20** | 5 of 6 (16 of 22) |
| | HIGH, let go | **0 of 20** | 6 of 6 (13 of 15) |
| | open; LOW | 0 of 20; 0 of 20 | 0 of 6; 0 of 6 |
| 9.3 V | HIGH throughout | **0 of 20** | 5 of 6 (16 of 22) |
| | HIGH, let go | **0 of 20** | 6 of 6 (15 of 19) |
| | open; LOW | 0 of 20; 0 of 20 | 0 of 6; 0 of 6 |

**All 31 wires at once:** brought HIGH just before the supply returned, after 1.5 s without it, no input was held in
20 of 20 starts with it, and 150 of 155 in 5 of 5 with the control. (HIGH all the time while the supply is off, 12
wires or more leave no input held with either design, up to 15 s: presumably they feed the FPGA, so that its supply
never goes away. Those starts say nothing about the change.)

- **It stays free.** Each input was looked at with its wire as it was during the start and once more after
  the wire was let go. After every start all inputs followed 0 V and 3.3 V at a threshold of 1.6 V.
- **The threshold is where it was:** at 16 settings from -5.1 to 5.1 V the other 30 inputs read 0 V and 3.3 V right, and
  IN23 turns over at the same duty as with the control, within one step (4.4 mV), at nine levels from 0.3 to
  3.1 V; two rounds each, in turn.
- **The edges are where they were:** the board's `loop` at the release's top rates, 1 and 2 channels at
  1 GS/s, 4 at 500, 8 at 250, 16 at 125 and 32 at 50 MS/s, with up to 30 million steps a second, 2.6 s each, twice: `PASSED` 12 of 12 with it and 12 of 12 with the control.
- **Settings of the pins do not help.** With the keeper, the pull-down or hysteresis on the inputs or on the unused
  second pins, wires HIGH at the start were held as before (12 of 20 inputs with the pull-down on both). With the pull-up on the inputs (538) or on the unused pins (550)
  every input reads HIGH at every threshold, also with its wire at 0 V: unusable.

**Not tried:** a start from the flash and a real plug-in, signals of 2.5 V or 1.8 V, any source but the test board, the
samples in the first milliseconds after the window, and a DLA-16 Plus, for which this was simulated and built only.

### The trigger

[`rtl/fast_trigger.v`](rtl/fast_trigger.v) (#241, slice G3) is the trigger as a part of its own.
The first release's build has it in ("The trigger in the design"). It takes up to 16 levels that complete in order, each
with a condition on every one of the 32 inputs, captured or not, and a count of 1 to 255
([the rule](../../devices/fnirsi-dla/docs/packed-stream.md#the-trigger)), and is exact to the sample
at every divide.

- **It looks at the divider's samples**, up to 8 a clock, not at the lanes. So neither the width nor
  the fold of the capture matters to it.
- **One level is compared at a time, and nothing is missed between two.** The samples go through a
  buffer of 512 clocks in block RAM. When a level completes, the next one's conditions are loaded
  and the reading goes back to the entry where that happened, to look from the sample after.
- **Going back takes 9 clocks a level**, so 16 levels completed on 16 samples in a row leave 143
  entries in the buffer at most, and it cannot fill. #241 estimated 8 clocks and 128 entries.

What the design around it has to know:

| Port | |
|---|---|
| `active` | high from before the capture's first sample until its end; one clock of low starts it again. Without a trigger wanted, keep it low |
| `from` | 250 times the samples in a word: 1,000 with 8 lanes, 500 with 16, 250 with 32, 2,000 with 4, 4,000 and 8,000 for the folds of 2 and 1 channels |
| `count`, `samples` | `fast_divide`'s outputs, which `fast_modes` hands out |
| `table_at`, `table_word` | the table in force as `fast_settings` gives it, a clock after its place (#261). It is read as the levels come up, so a new table must not take effect while `active` is high |
| `fired`, `fired_at` | high until `active` falls, at most 146 clocks after the divider gave the sample; the low 16 bits of the sample's number. Divided by the samples in a word it is the word, which is told apart in a ring of up to 2,048 words, and the rest is the place in it |
| `level` | the levels completed, for the status words |

**What it costs** (2026-12-23, build 203, `fit/build_trigger.tcl`, the part between three pins,
archive SHA-256 `0fe97112...`; the numbers are the whole top's, with the shift register and folding
around the part):

| | Build 203 | #241's budget |
|---|---|---|
| LUTs | 721 | 900 |
| Registers | 711, about 375 of them the part's | none given |
| Block RAMs | 8 | 9, one of them for the table, which `fast_settings` has |
| Setup slack at 125 MHz | +1.678 ns (158 MHz), from the count left to the way back | at least +0.3 ns in the design |

A trial of it in the release build with the settings frames of #261, its outputs read by the probe
word only (build 204, not in the repository), routed with 7,522 LUTs (43 %) and 20 block RAMs, 856
and 9 more than build 194 without it: the trigger, the divider's outputs that only it reads and the
table. The budget for these is 1,200 and 9. The word clock had +1.033 ns to spare, as before
(+1.036), and its worst path was in the packer. The ring, the funnel and the cut are not in that.

### The trigger in the design

`fast_release_top` and `fast_release_pattern_top` have the trigger (`TAKES[0]` in `fast_design.v`,
#241, slice G5); the pattern build fires on the test pattern, so the bench can check it without a
wire. The builds without the memory have none and say so.

**A capture that waits.** The host sends the trigger table, then a start of at least 12 words whose
word 11 has bit 0 set. The capture samples from the first credit on, but no block goes out until the
trigger fires. Then:

- **Block 0 is the 250 words before the trigger's sample**, as runs or plain as they pack, and
  **block 1 begins with that sample** and carries flag bit 5. So index 0 of the capture is 250 words
  of samples before the trigger, whatever the mode: 250 samples at 32 channels, 8,000 at 1.
- **The trigger looks from the first of the 32 samples the driver keeps**, 32 samples before 250
  words have come, so no match of a level with a count of 1 is shown before the one it fired on
  (issue #491). A sample before those is not looked at. A trigger that fires in those 32 samples has
  fewer than 250 words before it: block 0 holds the words from the capture's first on (218 at the
  least), and what the driver shows before the trigger is shorter, by whole words, down to nothing.
  A condition that is already true when the capture begins is so marked at the first sample shown.
  Logica 0.4.0 and 0.5.0 place such a capture right, except one of fewer than 33 samples that
  fires there, whose mark is then at its first sample; later versions place that one right too
  (#510). Designs up to the DLA firmware 0.1.1 look from 250 words on, so an earlier match can lie
  in the 32 samples. Simulated ([`sim/early_tb.v`](sim/early_tb.v)), and run on a DLA-32 Plus from
  the bench on 2027-01-01: on a signal that never rests none of 4,471 captures in the six modes
  showed an earlier match, where the design of 0.1.0 showed one in 1,942 of 4,858.
- **Everything from there on is as in a capture without a trigger**: gap-free as long as the link,
  or the memory, takes it.
- **A stop while it waits** gives the empty last block, number 0, alone. The status says which level
  it had reached.
- **A start that waits without a table** since the design was loaded waits until the stop.
- **A stop after the trigger** ends the capture up to a few words earlier than without one: what the
  ring still holds is not sent.

[`rtl/trigger_gate.v`](rtl/trigger_gate.v) does this between the words and the packer, whose insides
it does not know: only the words, `active` and the `in_cut` that begins a block. It keeps the last
1,024 words in a ring, reads from 250 before the trigger's (or from the capture's first word when it has fewer), and moves every sample by the same
number of bits, so that the trigger's is the first of a word. It then has some 400 words to catch up
on. It hands on at most 15 words in 16 clocks, because the packer writes 256 words for 250 that do
not pack, and would drop words at one in every clock. At the rates above the plain tops, which the
release does not offer, words come faster than that: from 768 waiting on it hands on every clock,
and the packer drops what is too much and says so.

Without a trigger the words pass the gate three clocks later, `active` with them.

**The start's word 11 is what turns it on**, so a host from before, whose start has fewer words,
gets a capture without a trigger, as until now.

### The outputs

`fast_release_top` and `fast_release_pattern_top` have the four signal outputs (`TAKES[1]` in
`fast_design.v`, #241, slice G6); every other build holds PWM0 to PWM3 low.
[`rtl/fast_outputs.v`](rtl/fast_outputs.v) takes what `fast_settings` hands over from an outputs
frame ([the frame](../../devices/fnirsi-dla/docs/packed-stream.md#settings-frames)) and makes four
square waves in units of 5 ns, each with a period of 1 to 2^28 - 1 units and a high time of 0 to its
period: 1 Hz is 200,000,000 units, 20 MHz is 10 with a true half high. The report says this in tag
11. The driver sends the frame between captures (slice D2,
[packed-stream.md](../../devices/fnirsi-dla/docs/packed-stream.md#the-drivers-side-of-the-outputs)),
against the fake design only.

- **Off after load, and off is low.** Only an outputs frame that is right as a whole switches an
  output on or off. A start, a stop or a frame that is refused changes nothing: an output that is
  off stays off, and one that is on keeps running in its phase.
- **A frame sets all four, but disturbs only what it changes.** An output whose period and high time
  stay the same goes on without a step. One that is new or changed is low for a moment, then begins
  with its high time, at most 300 ns after the frame's last word. With the align bit all that are
  on begin again in the same 5 ns.
- **A frame is taken while a capture runs** too, or waits for its trigger, unlike a trigger table
  (#470; in simulation, and on a DLA-32 Plus with the published design, 2026-12-31).
- **The design does not notice when the host goes away.** An output that is on then keeps running
  until a frame switches it off, another design is loaded or the power goes. Switching them off is
  the firmware's work (#241, slice E1), in the image installed on 2026-12-24 but not tried with an
  output on, so do not rely on it yet.

**What it costs** (2026-12-23, build 231, `fit/build_outputs.tcl`, the part on the output pins with
a shift register around it, archive SHA-256 `a8bb28cd...`):

| | Build 231 | #241's budget |
|---|---|---|
| LUTs | 620 | 450 |
| Registers | 859, 231 of them the shift register's | none given |
| Setup slack at 100 MHz | +4.374 ns (177 MHz), in one output's counter | at least +0.3 ns in the design |

**It is 170 LUTs over its budget**, 1 % of the device; a first version had 676 (build 230). In the
release's build it costs 814 LUTs and 1,136 registers with the outputs frame's 230 bits held on
both clocks (236 against 227): 49 % of the LUTs are in use, of the 70 % it may use.

### The light

`fast_release_top` and `fast_release_pattern_top` have the light of
[`rtl/fast_light.v`](rtl/fast_light.v) (`TAKES[2]` in `fast_design.v`, #241, slice G7); every other
build has the stream core's. The MCU says the base state in a light frame
([the frame](../../devices/fnirsi-dla/docs/packed-stream.md#settings-frames)); over any of these,
off included, the design shows what only it knows. From the lowest to the highest:

| State | Light | Who says it |
|---|---|---|
| no light frame yet: just started | orange | the design |
| off | off | the MCU |
| ready | white | the MCU |
| on USB 2, cannot capture | yellow | the MCU |
| fault | red | the MCU |
| capturing | purple | the design |
| waiting for the trigger | blue, blinking | the design |
| samples dropped | red for 0.34 s after the last drop | the design |

It costs 77 LUTs and 76 registers with +7.006 ns to spare at 100 MHz (2026-12-23, build 235, the part
alone with six registers in front, archive SHA-256 `cdb40bec...`, whose top is not in the repository).
In the release's build it takes the place of the core's, and the LUTs do not change (238 against 236).

**Our firmware sends the light frame** (slice E1,
[firmware/application](../../firmware/application/README.md#what-it-does-today)); the owner of a
DLA-16 Plus saw orange, white and purple (2026-12-29). The design shows
"waiting" only while the capture runs: a capture stopped before its trigger goes back to the MCU's state. The report has no field for the light;
version 0.8.0 is the first with it.

**Only waiting for the trigger blinks**, 0.34 s on and 0.34 s off. The light has only on and off per
colour, so orange is red with a green that is on for a quarter of the time, 24,000 times a second;
no other state is dimmed. The colours and that share (`GREEN_SHARE`) stand at the head of
`fast_light.v` and nowhere else in the design. `sim/light_tb.v` says them a second time, so a change
has to be made on purpose.

## Files

| File | What it is |
|---|---|
| [`rtl/fast_top.v`](rtl/fast_top.v), [`rtl/fast_pattern_top.v`](rtl/fast_pattern_top.v) | the two builds: the inputs, the test pattern |
| [`rtl/fast_memory_top.v`](rtl/fast_memory_top.v), [`rtl/fast_pattern_memory_top.v`](rtl/fast_pattern_memory_top.v) | the same with the DDR3 in the path |
| [`rtl/fast_release_top.v`](rtl/fast_release_top.v), [`rtl/fast_release_pattern_top.v`](rtl/fast_release_pattern_top.v) | the first release's build, and the same with the test pattern |
| [`rtl/fast_release_report.v`](rtl/fast_release_report.v) | the release's report: the stock's stream rates |
| [`rtl/fast_changes_top.v`](rtl/fast_changes_top.v), [`rtl/fast_changes_pattern_top.v`](rtl/fast_changes_pattern_top.v), [`rtl/fast_changes_report.v`](rtl/fast_changes_report.v) | the build with blocks of changes, the same with the test pattern, and their report |
| [`rtl/fast_needed_top.v`](rtl/fast_needed_top.v), [`rtl/fast_needed_pattern_top.v`](rtl/fast_needed_pattern_top.v), [`rtl/fast_needed_report.v`](rtl/fast_needed_report.v) | the same with changes when needed |
| [`dla16/fast_dla16_top.v`](dla16/fast_dla16_top.v), [`dla16/dla16_inputs.v`](dla16/dla16_inputs.v), [`dla16/dla16_report.v`](dla16/dla16_report.v), [`dla16/constraints.fdc`](dla16/constraints.fdc) | the build for the DLA-16 Plus: its top, its 16 inputs, its report and its input pins |
| [`rtl/fast_design.v`](rtl/fast_design.v) | the design: clocks, inputs, lanes, FIFO, blocks, the stream core, the threshold |
| [`rtl/fast_clocks.v`](rtl/fast_clocks.v) | the 500 MHz I/O clocks and the 125 MHz word clock, and their start |
| [`rtl/fast_inputs.v`](rtl/fast_inputs.v) | the 32 deserialisers |
| [`rtl/fast_lanes.v`](rtl/fast_lanes.v) | the builds without the memory: lane map, rate, words; the test pattern |
| [`rtl/fast_modes.v`](rtl/fast_modes.v) | the modes in one build: the lanes and the words of the mode the start asks for, from the divider's samples |
| [`rtl/fast_divide.v`](rtl/fast_divide.v) | the one divider: the samples kept at any rate of 1 GS/s divided by a whole number, of all 32 inputs, up to 8 a clock; the test pattern |
| [`rtl/fast_trigger.v`](rtl/fast_trigger.v) | the trigger of 16 levels, on the divider's samples |
| [`rtl/trigger_gate.v`](rtl/trigger_gate.v) | the gate that holds the words back until the trigger fires, and moves its sample to the start of a word |
| [`rtl/fast_settings.v`](rtl/fast_settings.v) | the settings frames and the status words |
| [`rtl/fast_outputs.v`](rtl/fast_outputs.v) | the four signal outputs |
| [`rtl/fast_light.v`](rtl/fast_light.v) | the status light's states |
| [`rtl/input_release.v`](rtl/input_release.v), [`rtl/pin_release.v`](rtl/pin_release.v), [`constraints/input_release.fdc`](constraints/input_release.fdc) | the input pins LOW once after the start, the window for it, and the pins' settings |
| [`rtl/word_fifo.v`](rtl/word_fifo.v) | the FIFO from the word clock to the core's, with the count of what it drops |
| [`rtl/plain_blocks.v`](rtl/plain_blocks.v) | plain blocks from the FIFO's words, into the core |
| [`rtl/block_fifo.v`](rtl/block_fifo.v) | packed: the FIFO of whole blocks from the word clock to the core's, which says when a whole block fits |
| [`rtl/block_pass.v`](rtl/block_pass.v) | packed: the blocks from that FIFO into the core, as they are |
| [`sim/fast_tb.v`](sim/fast_tb.v), [`sim/fast_inputs_tb.v`](sim/fast_inputs_tb.v), [`sim/fast_models.v`](sim/fast_models.v), [`sim/check.sh`](sim/check.sh) | the check, and our stand-ins for the suite's clock and I/O primitives |
| [`sim/modes_tb.v`](sim/modes_tb.v), [`sim/check_modes.sh`](sim/check_modes.sh) | the check of the modes and the divider on their own, and of copies with a fault |
| [`sim/trigger_tb.v`](sim/trigger_tb.v), [`sim/check_trigger.sh`](sim/check_trigger.sh) | the check of the trigger against the protocol crate's reference, and of copies with a fault |
| [`sim/gate_tb.v`](sim/gate_tb.v), [`sim/check_gate.sh`](sim/check_gate.sh) | the check of the gate behind the modes and the trigger, and of copies with a fault |
| [`sim/outputs_tb.v`](sim/outputs_tb.v), [`sim/check_outputs.sh`](sim/check_outputs.sh) | the check of the outputs behind the settings frames, and of copies with a fault |
| [`sim/light_tb.v`](sim/light_tb.v), [`sim/check_light.sh`](sim/check_light.sh) | the check of the light behind the settings frames, and of copies with a fault |
| [`sim/release_tb.v`](sim/release_tb.v), [`sim/input_release_tb.v`](sim/input_release_tb.v), [`sim/check_pin_release.sh`](sim/check_pin_release.sh) | the check of that window with either clock stopped, of the pins as both tops have them, and of copies with a fault |
| [`fit/outputs_fit_top.v`](fit/outputs_fit_top.v), [`fit/outputs_fit.fdc`](fit/outputs_fit.fdc), [`fit/build_outputs.tcl`](fit/build_outputs.tcl) | the outputs on their pins, for their size and speed; makes no bitstream |
| [`fit/trigger_fit_top.v`](fit/trigger_fit_top.v), [`fit/trigger_fit.fdc`](fit/trigger_fit.fdc), [`fit/build_trigger.tcl`](fit/build_trigger.tcl) | the trigger between three pins, for its size and speed; makes no bitstream |
| [`sim/settings_tb.v`](sim/settings_tb.v), [`sim/check_settings.sh`](sim/check_settings.sh) | the check of the settings frames on their own, and of copies with a fault |
| [`sim/check_release.sh`](sim/check_release.sh) | the check of the release's build, and of copies with a fault |
| [`sim/check_changes.sh`](sim/check_changes.sh), [`sim/changes_spy.v`](sim/changes_spy.v) | the check of the builds with blocks of changes, always and when needed, against the protocol crate's reference, and of copies with a fault |
| [`sim/check_dla16.sh`](sim/check_dla16.sh) | the check of the build for the DLA-16 Plus: its pins, its runs, and copies with a fault |
| [`sim/memory_stand_in.v`](sim/memory_stand_in.v) | the memory for the simulator: the controller on our model of the DDR3, without the PHY |
| [`constraints/fast.fdc`](constraints/fast.fdc), [`constraints/fast_memory.fdc`](constraints/fast_memory.fdc) | the inputs design's pins without the second pins, and the clocks; the same with the memory's pins and clocks |
| [`build.tcl`](build.tcl), [`build_pattern.tcl`](build_pattern.tcl), [`build_memory.tcl`](build_memory.tcl), [`build_pattern_memory.tcl`](build_pattern_memory.tcl), [`build_release.tcl`](build_release.tcl), [`build_release_pattern.tcl`](build_release_pattern.tcl) | the six builds in Pango Design Suite |
| [`build_changes.tcl`](build_changes.tcl), [`build_changes_pattern.tcl`](build_changes_pattern.tcl) | the two builds with blocks of changes |
| [`build_needed.tcl`](build_needed.tcl), [`build_needed_pattern.tcl`](build_needed_pattern.tcl) | the two builds with changes when needed |
| [`PROVENANCE.md`](PROVENANCE.md) | what was looked at |

## Checking it in a simulator

```text
bash gateware/fast/sim/check.sh
```

It needs Icarus Verilog and cargo, and takes minutes, two of them for the trigger and three for the outputs. The testbench
runs the whole design on its real clocks (500, 125, 100 and the MCU's 120 MHz), the primitives
replaced by stand-ins of our own, against the MCU's block as the stream design's testbench models
it. Every frame is checked as the block checks it, and every block as the layout says: mark,
version, plain 8 channels, the number, the first index where the last block ended (or further on
with flag bit 4), the count of words and samples, unused words 0, the CRC-32, the last block.

- **The test pattern** (`PATTERN = 1`): credits ahead of the blocks for 60 blocks, then none for
  60 us, then one every 20 us, then ahead again for 40, then a stop. The reference decoder
  (`stream_check`, `devices/fnirsi-dla/protocol`) checks every sample, and that the samples it
  finds dropped are those the design said, 4 for each word the FIFO counted.
- **The inputs** (`PATTERN = 0`): a walking one in steps of 4 ns over the 32 inputs, and a start
  with the lane map 5, 31, 0, 17, 9, 2, 24, 12 (both banks; the words `0x049883E5`, `0x198`, `0`,
  as `fpga::LaneMap::words` packs them). Every lane must be high exactly when its input is.
  The same test with one lane of the expected map changed fails at the first block.

2026-12-19, locally (Icarus Verilog 12) and on the build server (sims 107 and 108, archive
SHA-256 `f85f3172...`), the same:

```text
part 1: 59 blocks in 236.0 us, 250.0 MS/s; the FIFO held 5 words at most of 2048
PASS: 114 blocks, 13 of them after drops; the FIFO dropped 13709 words, the blocks said 54836 samples dropped
PASS: 114 blocks (0 of them runs), 110988 samples, 54836 dropped by the design and said so, 8 channels
part 1: 59 blocks in 236.0 us, 250.0 MS/s; the FIFO held 5 words at most of 2048
PASS: 62 blocks, 0 of them after drops; the FIFO dropped 0 words, the blocks said 0 samples dropped
```

So at the full 250 MS/s the FIFO never held more than 5 words of its 2,048 and dropped none while
frames were owed; with the link stalled it dropped, and every dropped sample was said, at its
place. The third line is the reference decoder on build 107's `blocks.hex`, fetched from the
server. What the simulation does not show: the real deserialisers (their word boundary against
the word clock, the skew between inputs and banks), the input network at 1 Gb/s, and anything
of USB.

**Whole blocks dropped, and the memory** (2026-12-20). `check.sh` now runs four: the two above
and both again with `MEMORY = 1`, the memory's controller (`gateware/memory/rtl/ddr3_fifo.v`) on
our model of the DDR3 (`gateware/memory/sim/ddr3_model.v`) in place of the memory's core, made
small (2,048 words of 16 bytes, 32 blocks) so that it fills. Every run checks besides the above
that a block is short only right before the capture's last, that the samples dropped at a place
are whole blocks (a multiple of 1,000), that the FIFO never found itself full within a block it
had taken, and that the two ends never drive the data lines at once. With the memory: the start
waits for the calibration; after the stall, no drop once the memory takes the blocks (60 µs
on), only once it is full; blocks have gone both past it and through it; and the probe word
between frames is the one the design means, its high-water mark at least 31 blocks for the
test pattern. Locally (Icarus Verilog 13), and sim 113 on the server with the same figures:

```text
PASS: 114 blocks, 13 of them after drops; the FIFO dropped 13750 words, the blocks said 55000 samples dropped
PASS: 114 blocks (0 of them runs), 112640 samples, 55000 dropped by the design and said so, 8 channels
PASS: 62 blocks, 0 of them after drops; the FIFO dropped 0 words, the blocks said 0 samples dropped
the memory: 62 blocks went past it, 85 through it; it held 2048 words of 16 bytes at most (32 blocks)
PASS: 147 blocks, 6 of them after drops; the FIFO dropped 5500 words, the blocks said 22000 samples dropped
PASS: 147 blocks (0 of them runs), 145840 samples, 22000 dropped by the design and said so, 8 channels
the memory: 62 blocks went past it, 1 through it; it held 64 words of 16 bytes at most (1 blocks)
PASS: 63 blocks, 0 of them after drops; the FIFO dropped 0 words, the blocks said 0 samples dropped
```

The same 114 blocks carry 112,640 samples where they carried 110,988 when single words were
dropped: no block is short. The FIFO of before (`word_fifo.v` from `main`) fails the new check
("samples were dropped that are not whole blocks", at frame 71).

**The modes** (2026-12-20, later). `check.sh` runs 18: the four above (the two with the memory
now through `fast_modes.v`, mode 0) and, with the memory, the test pattern and the inputs in each
of modes 1 to 7 (`FAST_MODES=old` runs only the four). The testbench takes the mode's start
word, checks the width and the samples a word, and that drops are whole blocks of the mode; the
inputs' walking one steps every 4 ns, or every sample where a sample is longer, and each channel
must be high exactly when its input is, in folded blocks each sample time on its own. The
reference decoder checks every sample of the pattern, folded (`stream_check <file> 2|4`) for 1
and 2 channels. Modes 6 and 7 must drop from the first part on, and say every drop. Locally
(Icarus Verilog 13), 73 s; the pattern runs:

```text
mode 1, 16 at 125 MS/s:  part 1 125.0 MS/s, FIFO 5 words at most; 147 blocks, 72920 samples, 11000 dropped and said, 16 channels
mode 2, 32 at 62.5 MS/s: part 1 62.5 MS/s, 5 words;   147 blocks, 36460 samples, 5500 dropped and said
mode 3, 4 at 500 MS/s:   part 1 500.0 MS/s, 5 words;  147 blocks, 291680 samples, 44000 dropped and said, 4 channels
mode 4, 2 at 1 GS/s:     part 1 1000.0 MS/s, 5 words; 147 blocks, 291680 samples, 44000 dropped and said, 2 channels
mode 5, 1 at 1 GS/s:     part 1 1000.0 MS/s, 1 word;  144 blocks, 285840 samples, 2000 dropped and said, 1 channels
mode 6, 4 at 1 GS/s:     part 1 623.5 MS/s, 1840 words; 155 blocks, 56 after drops, 316000 dropped and said
mode 7, 32 at 125 MS/s:  part 1 77.9 MS/s, 1840 words;  155 blocks, 56 after drops, 39500 dropped and said
```

(Samples count a block's samples: in modes 4 and 5 each is 2 or 4 sample times.) Every inputs
run passed, 62 or 63 blocks without a drop (modes 6 and 7: 85 blocks, 15 after drops). Mode 0
gave the figures above to the block.

**The report** (2026-12-20, later): every run with the modes sends a describe frame and one
credit before its start, once with the memory told it is not calibrated (the stand-in
calibrates at once) and once as it is; the report's frame says 3 in its free bits, its CRC is
right, no block comes and sampling does not begin. `design_report check` reads both with the
reader the driver uses (`Report::decode`) and compares them with `design::fast`:

```text
22 words, read: "fast pattern" 0.1.0: 4 lanes at 500 MS/s only, folds 2 and 1, 8 lanes at 250 MS/s only, 16 lanes at 125 MS/s only, 32 lanes at 62.5 MS/s only; 32 inputs, any; memory Some(Memory { present: true, calibrated: false, mebibytes: 512 }). PASS
20 words, read: "fast" 0.1.0: ... calibrated: true ... PASS
```

The blocks of every run are as before the report, to the block. On the build server, sims 118 (mode 4, the pattern) and 119
(mode 5, the inputs), archive SHA-256 `15397097...`, the same; sim 118's `blocks.hex` is the
local one byte for byte, and the decoder passes it folded.

**The rates** (2026-12-20, later). `check.sh` runs 41: the 18 above, modes 6 and 7 now the
4-lane width at 1 ns and the 32-lane width at 8 ns, and 23 at lower rates (`fast_tb.v`'s `DIV`,
the start's bits 23:0): 8 lanes at 5, 6, 10 and 1,000 ns, 16 at 9, 10 and 1,000, 32 at 20, 1,000
and 10 (100 MS/s, more than the core's way), 4 at 3, 4, 5, 7, 100 and 1,000, the test pattern
and for 1-2-5 steps also the inputs. Every run checks the blocks as before, that part 1's
blocks come at the rate asked for to 1 % (`part 1: ... MS/s`, since #208's packer by the samples
the blocks say they hold, so that blocks of runs are checked too), that a rate over the core's way
comes slower and drops whole blocks, said, and the reference decoder every sample of the
pattern. The inputs' walking one steps every sample where a sample is 4 ns or longer or does
not divide 4 ns, and each lane must be high exactly when its input is. Runs whose block takes
over 10 µs (from 100 MS/s down at 4 lanes) take 3 blocks in part 1 and go to the stop, with no
part 2: their credits would not fall behind. Locally (Icarus Verilog 13), 10 min 42 s; the
pattern runs at lower rates:

```text
8 lanes,  5 ns: part 1 200.001 MS/s, FIFO 4 words at most; 144 blocks, 142276 samples, 16000 dropped and said
8 lanes,  6 ns: part 1 166.665 MS/s, 3 words; 143 blocks, 141892 samples, 10000 dropped and said
8 lanes, 10 ns: part 1 100.000 MS/s, 1 word;  166 blocks, 164136 samples, 11000 dropped and said
8 lanes, 1 us:  part 1 1.000 MS/s (2 blocks in 2,000 us); 5 blocks, 3004 samples, none dropped
16 lanes, 9 ns: part 1 111.113 MS/s; 145 blocks, 71652 samples, 8500 dropped and said
16 lanes, 10 ns: part 1 100.000 MS/s; 144 blocks, 71136 samples, 8000 dropped and said
16 lanes, 1 us: part 1 1.000 MS/s; 5 blocks, 1504 samples
32 lanes, 20 ns: part 1 50.000 MS/s; 144 blocks, 35568 samples, 4000 dropped and said
32 lanes, 1 us: part 1 1.000 MS/s; 5 blocks, 755 samples
32 lanes, 10 ns: part 1 77.861 MS/s (100 asked; the FIFO 541 words); 155 blocks, 38336 samples, 24000 dropped and said
4 lanes,  3 ns: part 1 333.330 MS/s; 143 blocks, 283784 samples, 20000 dropped and said
4 lanes,  4 ns: part 1 250.002 MS/s; 144 blocks, 285840 samples, 2000 dropped and said
4 lanes,  5 ns: part 1 200.001 MS/s; 166 blocks, 328272 samples, 22000 dropped and said
4 lanes,  7 ns: part 1 142.846 MS/s; 5 blocks, 6728 samples
4 lanes, 100 ns: part 1 10.000 MS/s; 5 blocks, 6048 samples
4 lanes, 1 us:  part 1 1.000 MS/s (2 blocks in 4,000 us); 4 blocks, 6000 samples
```

(The drops are part 2's, with the link stalled, every one said.) The top rates give the
figures of before, block for block and drop for drop; the samples of the block a stop ends are
a word more (145,844 in place of 145,840 for 8 lanes), as `fast_divide` takes one clock longer
from the inputs to a word. Every inputs run passed, 62 or 63 blocks without a drop (3 to 5 at
the slow rates). A divider that keeps the right count of samples from the wrong times of a
clock (`at + 1`) fails the inputs' check at the first block; a shift of every sample by the
same time does not, and is not an error (the walking one has no time 0).

**Packed** (2026-12-20, later): the runs with the modes are the builds with the memory, so they
now go through the packer, and the testbench reads blocks of runs too (it counts their samples
from the tokens, and for the inputs walks the runs). A sixth field of a run is the pattern's
period (word 9 of the start); the target modes at a word a clock (4 lanes at 1 ns, 8 at 2, 16
at 4, 32 at 8 and 10) each with periods 1, 16 and 100,000 and with the inputs, checked by
`stream_check ... period <n>` run by run. The checks of part 1's rate and of drops in parts 2
and 3 hold for plain blocks; with a pattern that packs the memory may never fill, which is
right, and those checks are left out for it. All 61 runs and the two reports pass (Icarus
Verilog 13, 15 min 28 s, beside the bench), for example:

```text
4 lanes, 1 ns, period 16:  62 blocks (62 of runs), 247,728 samples, 0 dropped
4 lanes, 1 ns, period 1:   156 blocks (0 of runs), 310,248 samples, 314,984 dropped and said
1 lane folded, 1 GS/s:     125 blocks (125 of runs), 1,017,744 sample times, 0 dropped
8 lanes, 2 ns, period 1:   156 blocks, 155,136 samples, 157,484 dropped and said
16 lanes, 4 ns, period 100,000: 61 blocks of runs, 493,452 samples, 0 dropped
```

The drops at period 1 are the worst case's: a word every clock in, the core's 100 MHz out, and
part 2's stalled link; every one said, between whole blocks. The stream, hear, inputs and
memory checks pass as before with the core's tenth start word (`start_more`, read only with
`WORDS`).

**One divider** (2026-12-23, #241): the modes had a divider and a word path each, six in all; now
one `fast_divide` serves them. `check_modes.sh`, which needs no cargo and runs first in `check.sh`,
checks `fast_modes` on its own against the rule written out sample by sample (`modes_tb.v`): every
mode, every divide from its least to 40 ns and 100, 250, 1,000 and 1,013 ns, random inputs that
change every nanosecond, random lane maps and stops, and the test pattern with random periods;
every bit, the clock each word comes at, and no word missing. Then six copies of the two files
with one fault each (a divide of 3 that goes on a nanosecond late, a sample lost at 4 to 7, a
wrong time, words that start again, folds a clock late, lanes of the wrong sample) must fail,
and do.

On the build server the 61 runs of `check.sh` were run on the design from before and on this one:
every run passes and gives **the same blocks, byte for byte**, those with drops included, as a word
leaves `fast_modes` in the same clock as before (sims 147, 148). So do 39 runs with the modes in
plain blocks (`PACKED = 0`: every mode, and the lower rates; sim 149, which the server's time
limit ended, and 151 with the rest). The whole of `check.sh`, with the reference decoder and the
reports, then ran on the Mac (Icarus Verilog 13): all 61 runs pass, and so do the six at 40 and
4 MS/s that came with #249.

**The release build** (2026-12-23, #241): `check_release.sh`, which needs no cargo, runs
`fast_tb.v` with `RELEASE = 1`: the packer, the DDR3's controller on our model of the memory (32
blocks here, not 512 MiB) and the release's report. `check.sh` runs it too, and hands the
pattern's blocks to the reference decoder. Every top the release offers runs with each of these:

- **A signal that does not pack** (`NOISE`): all 32 inputs change at random every nanosecond, and
  every sample of every channel must be what its input was. The link stalls, then takes too
  little: the memory fills to its 32 blocks, and the samples the blocks say were dropped are
  exactly those the packer dropped.
- **A stalled link that recovers** (`RECOVER`): the link takes nothing for 24 blocks' time, less
  than the memory holds, then goes on. Nothing may be dropped, the memory must run empty, and the
  blocks after that must go past it again.
- **The walking one** through the lane map, and **the test pattern**, which packs in part; at the
  tops of 4 to 32 channels also the pattern that changes at every sample, and at every 16th,
  which packs.

Then the stock's rates below the tops, 40 and 4 MS/s among them. The report is read field by
field as the design sends it, against the stock's table. The testbench now checks every sample of
the pattern itself, in every run, so that a run without the reference decoder finds a wrong one.
At 32 channels and 50 MS/s, whose map to the inputs the walking one and the noise check for all
32 (the pattern leaves the upper lanes at 0 in so short a run):

```text
noise, 20 ns: 59 blocks in 295.0 us, 50.000 MS/s; 145 blocks, 36,094 samples of 32 channels right,
              3,604 dropped by the packer and said, the memory full (32 blocks)
stall, 20 ns: the link stalled for 120.0 us, the memory held 23 of 32 blocks and ran empty again;
              137 blocks, 34,136 samples right, 0 dropped
```

Eight copies with one fault each must fail, and do: 62.5 MS/s offered at 32 channels, a rate left
out, a wrong checksum, a sample every 21 ns instead of 20, two inputs swapped, a lost bit, a drop
the block does not say, and a memory that is written on when it is full. A ninth came with the model
in the report (#456): a report for the other model.

All of it ran on the build server: the eight faults and 8 of the runs in sim 167, the other 36 in
168 to 170. Then 12 of the bench builds' runs, packed and plain, with the testbench as it is now
(sim 172). The whole of `check.sh` then ran on the Mac (Icarus Verilog 13), and the reference
decoder reads every block of the pattern's 16 release runs; the six bench runs of #249 pass too.
`check.sh` also compares `fast_release_report.v` with what `design_report verilog release` writes.

**Blocks of changes** (2026-12-24, #250): `check_changes.sh` (Icarus Verilog and
cargo) runs `fast_tb.v` with `CHANGES = 1`, which has a reader of its own for the format and compares
every sample with the inputs or the pattern, as for the release. 62 runs: every top the release offers
with a signal that does not pack, a stalled link that recovers, the walking one, the test pattern and
the trigger at every place in a word; periods of 1 and 16 samples, lower rates, lanes in use. Two
comparisons come on top. **Every block the packer made is the protocol crate's reference's, bit for
bit**: `changes_spy.v` writes down the packer's words clock by clock and `changes_check` packs them
again (5,423 blocks, 1,430 of them of changes). And the pattern's blocks, as they came over the link,
go through the host's decoder. All 62 runs pass, and 7 copies with one fault each are found.
`check_release.sh`, not changed, passes with the same testbench.

**Changes when needed** (2026-12-26, #250): 25 runs more of `check_changes.sh`, with `PLAIN_FROM` from
128 to 1,024 and a memory that counts as filled from 8 of the simulation's 32 blocks and as emptied
under 2. The testbench keeps its own count of what the memory holds and compares in every clock when the
link counts as behind; it checks that the packer is told within three of its clocks; and the
reference, told the same with each word, must give every block bit for bit. In six runs, one for
each width and fold, the link stops for the time of 48 blocks: the pattern's blocks come plain,
then as changes, and plain again once the memory has emptied, no sample is dropped and the host's
decoder reads every one. Two more runs have a design built with other levels and take them from the
start.

**The turns themselves** (`SWITCH = 1` in `fast_tb.v`): five runs of 48 captures each, on 1, 4, 8, 16
and 32 channels, in which the link's word turns all the time, by the memory with levels of one block,
and by force at any clock: every one to three clocks, every few dozen, or every block or two. Each
capture is stopped at a random moment, two after the link took nothing until samples were dropped.
Every sample is checked against the pattern, every block's number and first sample
against the block before, the dropped samples against what the blocks say, and every block against the
reference. A run counts only when the word turned both ways at a capture's second block, at its last,
within a block and back, and between the stop and the end; since #456 it goes on past the 48
captures, to 144 at most, until it has. Nothing is lost, repeated or moved in the
240 captures and their 1,489 blocks (sim 331).

Twelve copies with a fault in this rule are found, among them one level in place of two, a memory that
is not calibrated counted as empty, a block that asks at its end instead of its beginning, levels of a
start that are not taken, a word lost where the link's word turns, and a block that says a first sample
one word late there. The runs were made on the build server, their blocks compared on the Mac with
`changes_check` and `stream_check`. Of the runs of the builds that always send
changes 47 were repeated and passed (sim 315), before the packer took its level from a start; five of
them again after that. `trigger_noise` on one channel was not repeated: it takes longer than the 30
minutes the server allows a run, and last passed on 2026-12-24.

**The settings frames** (2026-12-23, #241): `check_settings.sh`, which needs no cargo, sends 3,000
frames at random through the design's receiver into `fast_settings` (`settings_tb.v`), about half
of them with one thing wrong: the CRC, the version, a word too few, a value nobody takes, free bits
nobody knows; some with words too many, and pauses between the words. After each frame the status,
the trigger table read back on another clock, the outputs and the light must be what the rule says,
and nothing may move while a frame comes. Three kinds of frame are made on purpose: a table and an
outputs frame a word short whose CRC would pass for the missing word, and a table of 17 levels. Once with every part and once with none. Then,
with a trigger, a table while a capture runs, which must be refused, and the trigger's state, which
must stand still in the status. Then 20 copies with one fault each must fail, and do. `check.sh` hands the frames to
`settings_check`, which reads them with the protocol crate's own readers (`TriggerTable`,
`Outputs`, `Light`, `Status`): **the design takes the same frames and says the same status**, 3,000
of 3,000 both times.

Through the whole design (`fast_tb.v`): every run with the modes sends a table, outputs, a light
frame, a start with a wrong CRC and a table of version 2 before its start, and reads the status
three times; in one run every part takes its frames (`TAKES = 7`) and the nonces come back.
`check_release.sh` has two more faults for it, a status that begins a word early and a report
without its status, and finds both.

The outputs run through every run of the release's build: outputs 0 and 2 are switched on before the
first start (1 MHz), and every 5 ns their pins must be where the first rise puts them, through the
describes, starts, stops, triggers and drops of the run, with 3 low, until a last frame switches all
off. While a capture runs or waits for its trigger, frames switch 2 off and 1 on and back (#470): 0
must go on without a step, every block must be right as before, and the status after the capture
must hold the last frame's nonce. The builds without them must hold all four low. Five faults for it are found: the
pins held low, a start or a capture's end that switches them off, one high from load to the first
start, and a report with another unit.

The light runs through them too, with a blink of 256 clocks on: orange until the light frame, white
after it, purple while it captures, blue or dark while that waits for the trigger, red for 256
clocks from a drop on, each looked at on every clock but the few after a change; a run must have
shown every state it goes through. Six faults for it are found: no waiting, waiting that stays after
a stop, no drop, no capture, the MCU's state not taken, and the core's light in its place.

The lanes in use: `check_modes.sh` captures a third time at every mode and divide with a random word
10, and finds three more faults (a spare lane let through, 16 lanes masked as 8, a fold as 4 lanes).
In `check_release.sh` 3 channels run on 4 lanes, 5 on 8, 9 on 16, 17 on 32 and 1 on a fold of 2,
each with the inputs of the spare lanes low and again with noise on them: **the blocks are the same
to the byte**. The trigger fires on input 3 with its lane not in use. Three more faults are found: a
word 10 that is not taken, one of 0 that means none, and a trigger that no longer sees the input.

**The trigger on its own** (2026-12-23). `check_trigger.sh` runs `fast_trigger` behind the real
divider at divides 1, 2, 3, 5, 8 and 25 over the cases of `trigger_vectors`, with other random
tables at each: 740 cases, 334 of which fire, all on the reference's sample. Among them are a match
at each of the 8 places of a clock, 16 levels on 16 samples in a row while the capture goes on,
counts to 255, and every code at once on inputs far apart. The sample times a divide does not keep
hold the opposite of every input, and every case begins after a capture stopped somewhere in its
first 63 clocks. Cases the testbench makes itself cover a wait past the 16 bits of `fired_at`, an
edge on one input that counts samples in a row, and a first sample that differs from the last
capture's end. All 20 copies with a fault fail: going on from the wrong sample, an edge across clocks
lost and a count one off among them.

**The trigger's gate** (2026-12-23). `check_gate.sh` needs no cargo. It runs `trigger_gate` between
the modes and the trigger, wired as in the design (`gate_tb.v`), and compares every word it hands on
with the capture's, moved by the trigger's place: every mode, at a word in every clock, at the plain
top, at a rate between two and at 40 MS/s; the trigger's sample at every place in a word, on the
first sample it may fire on, later, and after 16 levels on 16 samples in a row. Also a stop while it
waits, a stop at each clock around the trigger's word, the next capture after each, a wait of
more words than the ring holds and than are told apart (2,048), and a ring that fills because words come in every
clock. Without a trigger every word must come out as it went in, three clocks later. 10 copies with a
fault fail.

**The trigger through the whole design** (2026-12-23). `check_release.sh` has 26 runs with
`TRIGGER = 1` in `fast_tb.v`, on the test pattern and on the inputs, in every mode and fold at its top
rate and at rates below. Each makes one capture for every place the trigger's sample can have in a
word: block 0 must be the 250 words before it, as runs or plain (both come up), block 1 must begin
with it and carry flag bit 5, no block may say a drop. For the pattern's captures the reference
decoder checks every sample too (`stream_check ... from <n>`). Besides, each run has

- a table sent while a capture runs: refused, and the trigger as before;
- a stop while it waits for a second level: the empty last block alone, and the status says waiting,
  one level reached;
- with signals that do not pack, a trigger right after a capture that left the memory full: none of
  that capture's blocks come, and none of the new one's are missing;
- at the end a capture without a trigger, whose status says none.

Eight more copies with a fault fail for it, and one for the report's new field. **Without a trigger the
blocks are the ones from before**: three runs of the pattern on the source before this change and after
it (16 channels, 4 channels that do not pack, 32 that do) give the same blocks word for word up to the
first drop or the stop, which fall up to 3 words apart, since every word comes three clocks later.

**The outputs on their own** (2026-12-23). `check_outputs.sh` sends frames through the real receiver
and `fast_settings` to `fast_outputs`, and compares each of the four pins, every 5 ns, with what the
last right frame says. Its frames set 20 MHz, 3.333 MHz, 1 kHz and 1 Hz, high times of none, half
and all of the period, and periods of 1 unit and of the longest; then come 1,500 frames at random,
917 of them outputs frames and the others starts, stops, damaged and refused ones, and 300 groups
of frames close behind each other. For 1 Hz and the longest periods the testbench sets the counter
to near the period's end, so a whole second is not simulated. It uses plain logic in place of the
pins' output cells (`GTP_OSERDES`), so **which half of the clock a pin gives first is not checked
there**. All 17 copies with a fault fail, among them one that is on after load, one that takes a
frame with a wrong CRC, one that takes a stop for an outputs frame and one that starts all four again
at every frame.

**The light on its own** (2026-12-23). `check_light.sh` sends frames through the real receiver and
`fast_settings` to `fast_light`, with a blink of 512 clocks on in place of 2^25 and a dimmed green
of 256 clocks a period in place of 2^12. No frame yet and each of the four states, with every mix of
capturing, waiting and dropping, must show their colour and no other over four blinks, steady or as
long on as off; then 150 rounds at random. Orange must have its red without a gap and its green on
for a quarter of every period, and no other state may be dimmed. Red must begin with the drop and
end 512 clocks after the last one, also when the capture ended before. Starts, stops, damaged light
frames, ones of another version or an unknown state, and other frames must change nothing. All 30
copies with a fault fail, one or more for each line of the table among them. How the colours look on
the device can only be judged by eye and is not checked: whether orange can be told from yellow
(USB 2) and from red above all, and how white and purple look.

## The link's timing

The link to the MCU (issue #489) is timed in every build of the memory design
([constraints/fast_memory.fdc](constraints/fast_memory.fdc)). The CH569's datasheet gives no
setup or hold time and no output delay for its HSPI block
([hspi-research.md](../../firmware/hspi-research.md), section 4), and nothing was measured on the
board, so **the figures are assumed**. They say what the FPGA is built to allow:

| Figure | Assumed | Source |
|---|---|---|
| The link's clock | 120 MHz, 8.333 ns | the MCU's system clock (datasheet); our firmware runs at 120 MHz |
| The MCU changes its request, valid and data | from 1.0 ns before to 2.0 ns after its clock falls, at the FPGA's pins | falls: `TCK_MOD` = 1 in `R8_HSPI_AUX` (`0x21`, our firmware); the window: assumed |
| The MCU takes our request, valid and data | where our clock rises | `RCK_MOD` = 0 (the same register) |
| The MCU needs them | 2.0 ns before that rise and 1.0 ns after it, skew between the board's traces included | assumed |

**From the MCU** the design takes the three in registers where the link's clock falls and hands
them to the logic where it rises (`../stream/rtl/stream_core.v`). Before, they went from the
pins through the receiver's CRC logic into a register on the rising edge, and the assumed window
was missed: setup -0.877 ns in a DLA-32 Plus build that met all timing without the constraints.
The receiver now sees the MCU's lines one clock later, which the handshake does not mind.

**To the MCU** the output registers change the lines where our clock falls, half a period before
the MCU takes them. The suite analyses them as if they could change at both edges, so the
falling one is a false path: the register puts the same bit out for both halves.

Not timed: the MCU's ready and the credit line (false paths, each goes through two registers
first), and our ready has only a longest delay, 16.666 ns, as the MCU waits for it.

The release builds run [check_link.tcl](check_link.tcl) after the timing report. It fails the
build when the suite names a port of the link without a constraint (other than the three above),
when no path to the MCU was timed against our clock, and when any timing is missed. The report
also lists the setup, hold and clock-to-out of every port (`report_timing
-report_io_datasheet`). The bench designs that use `constraints/fast.fdc`, and `stream/`,
`hear/`, `send/` and `inputs/`, have no delays on the link and no check.

Slack in nanoseconds, the worst of both corners, four placements a build, on 2027-01-01:

| Setup / hold | main, no delays on the link (403, 404) | delays added, logic as on main (406, 407) | this design (414, 415) |
|---|---|---|---|
| from the MCU, within `mcu_clk`: DLA-32 Plus | not analysed; `mcu_clk` 0.962 / 0.200 | -0.314 / 0.202 | 0.838 / 0.203 |
| the same: DLA-16 Plus | not analysed; `mcu_clk` 1.153 / 0.204 | -0.542 / -1.753 | 1.163 / 0.208 |
| to the MCU (`link_out_clk`), both models | not analysed | 0.765 / 2.276 | 0.765 / 2.276 |
| `logic_clk`, DLA-32 and DLA-16 Plus | 1.156 / 0.200, 0.988 / 0.197 | 1.070 / 0.070, 1.314 / 0.021 | 0.839 / 0.202, 1.146 / 0.199 |
| `word_clk` | 1.330 / 0.194, 1.224 / 0.185 | 1.397 / 0.190, 1.331 / 0.093 | 1.390 / 0.200, 1.170 / 0.200 |
| `clk_50m` | 16.845 / 0.318, 16.442 / 0.318 | 16.938 / 0.318, 17.088 / 0.403 | 17.153 / 0.319, 16.645 / 0.319 |

The numbers in brackets are builds on the build server. What the ports of this design accept,
from the report's list of every port, the worst of both models: the MCU's lines may change from
2.9 ns before to 3.3 ns after its clock falls (assumed: -1.0 to 2.0). To the MCU, the slack
leaves it up to 2.7 ns of setup and 3.2 ns of hold (assumed: 2.0 and 1.0).

For comparison, the same list for main's sources (builds 420 and 421, no constraints) gives the
MCU's lines, in the slow corner, only from 1.2 to 2.2 ns after the fall on a DLA-32 Plus and from
1.2 to 2.6 ns on a DLA-16 Plus (fast corner: from 0.0 to 2.7 and -0.1 to 3.1). Those releases
do take the MCU's frames, so its lines probably change about there; this design accepts all of
that range and more.

Drive and slew of the lines stay at 4 mA and slow (issue #489): choosing them needs the lines
looked at with an oscilloscope.

On 2027-01-01 the design ran on a DLA-32 Plus from the bench, in a trial with the changes of #491
and #492: 12,294 captures started with random triggers, no settings frame refused, and 1,048,576
blocks in each of the six modes, every sample right, nothing dropped or lost. Not tried: a DLA-16
Plus, another analyser, other temperatures, a long run.

## Building it

```text
mkdir gateware\fast\build
pds_shell.exe -file gateware/fast/build.tcl -work_dir gateware/fast/build
```

`build_pattern.tcl` builds `fast_pattern_top` the same way, `build_memory.tcl` and
`build_pattern_memory.tcl` the two with the memory, `build_release.tcl` and
`build_release_pattern.tcl` the release's. The archive for the build server needs
`gateware/fast`, `stream`, `send`, `hear` and `packer`, and `memory` for the last four.

2026-12-19, Pango Design Suite 2024.2-SP2, both from the archive above, timing met on the first
seed:

| Build | Top | Setup slack (worst clock) | Word clock 125 MHz | Core 100 MHz | Link 120 MHz | LUTs | FFs | Block RAMs | BKCL | Bitstream (`.bin`) SHA-256 |
|---|---|---|---|---|---|---|---|---|---|---|
| 105 | `fast_top` | +1.380 ns (link) | +1.417 ns (est. 152 MHz) | +1.642 ns (120 MHz) | +1.380 ns (144 MHz) | 1,703 (9.7 %) | 1,347 | 5 | 4 of 6 | `8cd5d442...` |
| 106 | `fast_pattern_top` | +1.491 ns (link) | +2.024 ns (167 MHz) | +2.342 ns (131 MHz) | +1.491 ns (146 MHz) | 1,401 (8.0 %) | 937 | 5 | 4 of 6 | `f63dd232...` |

Hold slack at least +0.212 ns. PLLs 2 of 6, I/O clock gates 2 of 12 (1 in 106, whose
deserialisers are removed), I/O clock dividers 1 of 12. Nothing failed, unlike the probes 102
to 104, whose reset into the deserialisers was timed at 500 MHz: here it comes from the
oscillator's clock, in a group of its own. The worst word-clock path is the FIFO's count of
dropped words into the mark it writes.

The stream core's `WORDS` mode changes nothing for the designs without it: built the same day
from `main` and from this change, the stream design took 4,902 and 4,906 LUTs, 2,828 registers
and 24 block RAMs each, with +0.752 and +0.627 ns to spare (builds 109, 110), and the inputs
design 5,069 and 5,039 LUTs, 2,998 registers, +0.138 and +0.628 ns (builds 111, 112); the
differences are placement's. Their simulations (`gateware/stream/sim/check.sh`, 14 runs, and
`gateware/inputs/sim/check.sh`) pass unchanged.

2026-12-20, whole blocks dropped and the memory, one archive (SHA-256 `cb5d1dc2...`), timing met
on the first seed:

| Build | Top | Setup slack (worst clock) | Word clock 125 MHz | Core 100 MHz | Link 120 MHz | LUTs | FFs | Block RAMs | Bitstream (`.bin`) SHA-256 |
|---|---|---|---|---|---|---|---|---|---|
| 116 | `fast_pattern_top` | +1.626 ns (link) | +1.787 ns (161 MHz) | +2.039 ns (126 MHz) | +1.626 ns (149 MHz) | 1,438 (8.2 %) | 970 | 5 | `78a20d44...` |
| 117 | `fast_top` | +1.417 ns (link) | +2.020 ns (167 MHz) | +1.587 ns (119 MHz) | +1.417 ns (145 MHz) | 1,764 (10.1 %) | 1,380 | 5 | `da0fd59f...` |
| 114 | `fast_pattern_memory_top` | +1.029 ns (memory's logic clock) | +1.309 ns | +1.029 ns | +1.605 ns | 4,304 | 2,987 | 7 | `4297f8f5...` |
| 115 | `fast_memory_top` | +1.102 ns (memory's logic clock) | +1.613 ns | +1.102 ns | +1.501 ns | 4,590 | 3,397 | 7 | `4db9cb23...` |

2026-12-20 (later), the modes in the builds with the memory, the others unchanged but for
`plain_blocks.v`'s width as an input; one archive (SHA-256 `4fdbef43...`; the committed sources
differ from it in comments only), timing met on the first seed:

| Build | Top | Setup slack (worst clock) | Word clock 125 MHz | Core 100 MHz | Link 120 MHz | LUTs | FFs | Block RAMs | Bitstream (`.bin`) SHA-256 |
|---|---|---|---|---|---|---|---|---|---|
| 122 | `fast_pattern_memory_top`, modes | +0.841 ns (memory's logic clock) | +2.008 ns (167 MHz) | +0.841 ns (109 MHz) | +1.325 ns (143 MHz) | 4,661 | 3,418 | 8 | `1aff7a88...` |
| 123 | `fast_memory_top`, modes | +1.084 ns (memory's logic clock) | +1.315 ns (150 MHz) | +1.084 ns (112 MHz) | +1.403 ns (144 MHz) | 5,072 | 4,261 | 7 | `3ede5387...` |
| 126 | `fast_pattern_memory_top`, modes and the report | +0.886 ns (memory's logic clock) | +1.430 ns (152 MHz) | +0.886 ns (110 MHz) | +1.440 ns (145 MHz) | 4,759 | 3,453 | 8 | `cce685f0...` |
| 127 | `fast_memory_top`, modes and the report | +1.055 ns (memory's logic clock) | +1.453 ns (153 MHz) | +1.055 ns (112 MHz) | +1.227 ns (141 MHz) | 5,195 | 4,293 | 8 | `6f911a6b...` |

Hold slack at least +0.184 ns (122), +0.203 ns (123), +0.202 ns (126), +0.203 ns (127). The
one-mode builds from the 122 archive, 124 (`fast_pattern_top`) and 125 (`fast_top`), met timing
with +1.522 and +1.539 ns. Builds 126 and 127 add the report (archive SHA-256 `6a70a4f4...`):
98 and 123 LUTs, 35 and 32 registers, in 127 one block RAM more, timing as before. Sim 128 on
the build server (the inputs, mode 3, with the memory; archive `8f744075...`) passed, and its
two reports are the local ones byte for byte and pass `design_report check`.

**What one build for every mode costs**, against the one-mode builds 114 and 115: 357 LUTs and
431 registers more with the test pattern, 482 LUTs and 864 registers more with the inputs (the
16 mapped lanes and all 32 registered once for every mode, and eight `fast_lanes`), 27 to 29 %
of the device's LUTs in all. The worst path stays the memory's (its FIFO into its write word,
+0.841 ns, or the high-water mark's counter, +1.084 ns); the word clock, where the modes are,
has +1.3 to +2.0 ns. One bitstream per mode would save those LUTs and cost a load (about 0.7 s
over USB 2) whenever the channels change; the modes cost nothing at run time.

Hold slack at least +0.200 ns. With the memory, the core's clock is the memory's logic clock
(400 MHz divided by 4 in the I/O), which `constraints/fast_memory.fdc` names in place of the
core's own PLL; the memory's pins are those of the inputs design's memory build. The worst
word-clock path is now the FIFO's place in the block into the address of its write.

2026-12-20 (later), the rates (`fast_divide.v`) in the builds with the memory, the others
unchanged; timing met on the first seed. Builds 129 and 130 are from a first archive
(`90552fe6...`), 131 to 134 from the committed sources (`d57b02be...`), which differ from it
in `fast_divide.v` only: the lanes are taken from `fast_modes.v`'s registers instead of a copy
of them, and the sample time is chosen from a lane's byte (the first version made the suite
warn 64 times that an index might be out of range; it never is). 131's bitstream is 129's,
byte for byte:

| Build | Top | Setup slack (worst clock) | Word clock 125 MHz | Core 100 MHz | Link 120 MHz | LUTs | FFs | Block RAMs | Bitstream (`.bin`) SHA-256 |
|---|---|---|---|---|---|---|---|---|---|
| 129, 131 | `fast_pattern_memory_top`, the rates | +0.993 ns (memory's logic clock) | +1.516 ns (154 MHz) | +0.993 ns (111 MHz) | +1.137 ns (139 MHz) | 5,623 | 4,000 | 7 | `8a826770...` |
| 130 | `fast_memory_top`, the rates (first archive) | +1.305 ns (memory's logic clock) | +1.374 ns (151 MHz) | +1.305 ns (115 MHz) | +1.342 ns (143 MHz) | 6,939 | 5,393 | 7 | `dc23ba8f...` |
| 132 | `fast_memory_top`, the rates | +1.057 ns (word clock) | +1.057 ns (144 MHz) | +1.247 ns (114 MHz) | +1.070 ns (138 MHz) | 6,912 | 5,025 | 7 | `734f7a05...` |

Hold slack at least +0.185 ns (129, 131), +0.209 ns (130), +0.201 ns (132). The one-mode
builds from the same archive, 133 (`fast_pattern_top`) and 134 (`fast_top`), met timing with
+1.640 and +1.632 ns (124 and 125: +1.522 and +1.539). **What the rates cost**, against 126 and
127 (the modes and the report): 864 LUTs and 547 registers more with the test pattern, 1,717
LUTs and 732 registers more with the inputs, 32 and 39 % of the device's LUTs in all. With the
inputs, each width chooses for every lane of every sample it may keep in a clock (32 lanes'
worth a width, 128 in all) one of the clock's 8 sample times, and packs a varying number of
samples into words; the top rates had fixed places for both. The worst path of 132 is the
word FIFO's (its count of words owed into the address of its write), not the divider's.

2026-12-20 (later), the packer (`PACKED = 1`, "Packed") in the builds with the memory, from one
archive (`4950989c...`); timing met on the first seed:

| Build | Top | Setup slack (worst clock) | Word clock 125 MHz | Core 100 MHz | Link 120 MHz | LUTs | FFs | Block RAMs | Bitstream (`.bin`) SHA-256 |
|---|---|---|---|---|---|---|---|---|---|
| 135 | `fast_pattern_memory_top`, packed | +0.541 ns (word clock) | +0.541 ns (134 MHz) | +0.763 ns (108 MHz) | +1.073 ns (138 MHz) | 7,308 | 5,030 | 10 | `534f86e4...` |
| 136 | `fast_memory_top`, packed | +0.556 ns (memory's logic clock) | +0.609 ns (135 MHz) | +0.556 ns (106 MHz) | +1.075 ns (138 MHz) | 7,820 | 5,803 | 10 | `3031c12a...` |

Hold slack at least +0.202 ns (135), +0.151 ns (136). **What the packer costs**, against 131
and 132: 1,685 and 908 LUTs, 1,030 and 778 registers, 3 block RAMs (the packer's plain buffers
and runs in two slots, and the FIFO of whole blocks in place of the word FIFO), 42 and 45 % of
the device's LUTs in all. The word clock's worst path is now the packer's: from the capture's
width register into the count of run words (13 levels) in 135, into the run's count in 136.
The builds without the memory are unchanged (`PACKED = 0`).

2026-12-23, one divider for every mode (#241), from one archive (`3ac841b9...`); timing met on the
first seed. Builds 142 and 143 are `fast_memory_top` with `PACKED = 0`, set in the archive only;
143 has the sources from before:

| Build | Top | Setup slack (worst clock) | Word clock 125 MHz | Core 100 MHz | Link 120 MHz | LUTs | FFs | Block RAMs | Bitstream (`.bin`) SHA-256 |
|---|---|---|---|---|---|---|---|---|---|
| 141 | `fast_memory_top`, packed | +0.541 ns (word clock) | +0.541 ns (134 MHz) | +0.784 ns (109 MHz) | +1.189 ns (140 MHz) | 6,575 (37 %) | 5,046 | 10 | `2d59e092...` |
| 144 | `fast_pattern_memory_top`, packed | +0.389 ns (word clock) | +0.389 ns (131 MHz) | +1.024 ns (111 MHz) | +1.091 ns (138 MHz) | 6,133 (35 %) | 4,421 | 11 | `7eb608bf...` |
| 142 | `fast_memory_top`, plain | +1.203 ns (link) | +1.581 ns (156 MHz) | +1.449 ns (117 MHz) | +1.203 ns (140 MHz) | 5,733 (33 %) | 4,269 | 7 | |
| 143 | the same, before | +0.794 ns (memory's logic clock) | +1.371 ns (151 MHz) | +0.794 ns (109 MHz) | +1.352 ns (143 MHz) | 6,934 (40 %) | 5,026 | 7 | |

Hold slack at least +0.200 ns (143: +0.178). **What one divider saves**: 1,245 LUTs and 757 registers
in the packed build (against 136), 1,175 in the pattern's (135), 1,201 and 757 in the plain one
(143). Two things save it: the lanes are chosen from the samples kept, 64 choices of one input in
32 where there were 128, since only the 4-lane widths keep more than 4 samples a clock; and one
set of words is gathered, not six. The divider's outputs that no mode reads (the inputs past the
lanes of slots 1 to 7) are removed by the suite today; a part that reads them all, as the trigger
will, brings them back. The packed builds' worst paths are inside the packer, which this does not
touch.

2026-12-23 (later), the release build (#241, R1), from one archive (`c1b01135...`); timing met on
the first seed:

| Build | Top | Setup slack (worst clock) | Word clock 125 MHz | Core 100 MHz | Link 120 MHz | LUTs | FFs | Block RAMs | Bitstream (`.bin`) SHA-256 |
|---|---|---|---|---|---|---|---|---|---|
| 165 | `fast_release_top` | +0.530 ns (word clock) | +0.530 ns (134 MHz) | +0.843 ns (109 MHz) | +0.890 ns (134 MHz) | 6,634 (38 %) | 5,051 | 11 of 48 | `76821739...` |
| 166 | `fast_release_pattern_top` | +0.421 ns (word clock) | +0.421 ns (132 MHz) | +0.761 ns (108 MHz) | +1.501 ns (146 MHz) | 6,143 (35 %) | 4,424 | 9 of 48 | `857ca104...` |

Hold slack at least +0.155 ns (165), +0.195 ns (166). `fast_memory_top` and
`fast_pattern_memory_top` built from the same change have the bitstreams of 141 and 144, byte for
byte (builds 158, 159): the new parameter does nothing where it is not set.

**What is left for the rest of #241.** Its limits are 70 % of the LUTs and +0.3 ns. The LUTs are
no worry: 5,641 to that limit, 37 block RAMs free. The issue's first estimate, for the packed
design, was about 2,400 LUTs and 11 block RAMs for the trigger with the packer's `cut`, the
settings, the outputs and the light (the threshold needs no gateware but its report), which comes
to about 9,000 LUTs (52 %) and 22 block RAMs. **The word clock is what is tight**: 0.23 ns above
the limit with the inputs and 0.12 with the pattern, all of it inside the packer, which the `cut`
has to change. Those are single seeds; more were not tried. (The next builds gave the word clock
0.7 to 0.9 ns more.)

2026-12-23 (later still), the packer with the trigger's `cut` and shorter paths (#241, G4;
[packer](../packer/README.md#at-a-word-a-clock)), from one archive (`e004e5b1...`); timing met on
the first seed:

| Build | Top | Setup slack (worst clock) | Word clock 125 MHz | Core 100 MHz | Link 120 MHz | LUTs | FFs | Block RAMs | Bitstream (`.bin`) SHA-256 |
|---|---|---|---|---|---|---|---|---|---|
| 175 | `fast_release_top` | +1.135 ns (link) | +1.239 ns (148 MHz) | +1.282 ns (115 MHz) | +1.135 ns (139 MHz) | 6,597 (38 %) | 5,075 | 10 of 48 | `473bea8b...` |
| 176 | `fast_release_pattern_top` | +1.103 ns (core) | +1.300 ns (149 MHz) | +1.103 ns (112 MHz) | +1.246 ns (141 MHz) | 6,089 (35 %) | 4,448 | 9 of 48 | `e9dd71a9...` |

Hold slack at least +0.200 ns. The cut is tied to 0 in these, so the suite removes its few
registers. **With the cut in use** (`in_cut` from a register fed by the samples, set in the archive
only, a trial and not a design to load): +1.037 ns on the word clock and 6,589 LUTs with the inputs
(177), +0.933 ns and 6,105 LUTs with the pattern (178). One seed each. The blocks are those of 165
and 166, clock for clock, in simulation; of these builds only 176 has run on a device, later that
day ("The release build on a device"). The bench's
packed builds (`fast_memory_top`, `fast_pattern_memory_top`) share the packer and so no longer give
the bitstreams of 141 and 144; they were not built again.

Later on 2026-12-23, **with the settings frames and the status words** ("The settings and the
status"), from one archive (`8df5a699...`); timing met on the first seed:

| Build | Top | Setup slack (worst clock) | Word clock 125 MHz | Core 100 MHz | Link 120 MHz | LUTs | FFs | Block RAMs | Bitstream (`.bin`) SHA-256 |
|---|---|---|---|---|---|---|---|---|---|
| 194 | `fast_release_top` | +0.738 ns (core) | +1.036 ns (144 MHz) | +0.738 ns (108 MHz) | +1.128 ns (139 MHz) | 6,666 (38 %) | 5,196 | 11 of 48 | `34fa937f...` |
| 195 | `fast_release_pattern_top` | +0.856 ns (word clock) | +0.856 ns (140 MHz) | +1.089 ns (112 MHz) | +1.222 ns (141 MHz) | 6,207 (35 %) | 4,578 | 11 of 48 | `507a9ea8...` |

Hold slack at least +0.202 ns. That is 69 and 118 LUTs more than 175 and 176. **With every part
switched on** (`TAKES = 7`, and the table, the outputs and the light read by logic set in the
archive only, a trial and not a design to load; from the source before its last tidy-up): +0.968 ns
on the word clock and 7,238 LUTs with the inputs, that logic included (191). None of these builds
has run on a device. `fast_top` without the modes (187, against 188 from before) and the stream
design (192, 193) meet their timing as before.

Later on 2026-12-23, **with the trigger in** ("The trigger in the design"), from one archive
(`ceba9aaa...`); timing met on the first seed:

| Build | Top | Setup slack (worst clock) | Word clock 125 MHz | Core 100 MHz | Link 120 MHz | LUTs | FFs | Block RAMs | Bitstream (`.bin`) SHA-256 |
|---|---|---|---|---|---|---|---|---|---|
| 227 | `fast_release_top` | +0.957 ns (word clock) | +0.957 ns (142 MHz) | +1.018 ns (111 MHz) | +1.108 ns (138 MHz) | 7,796 (44 %) | 5,856 | 21 of 48 | `5d6628b7...` |
| 228 | `fast_release_pattern_top` | +0.648 ns (word clock) | +0.648 ns (136 MHz) | +1.094 ns (112 MHz) | +1.056 ns (137 MHz) | 7,674 (44 %) | 5,415 | 21 of 48 | `d7ea1b84...` |

Hold slack at least +0.189 ns. The trigger, its table, the gate and the status cost 1,130 LUTs, 660
registers and 10 block RAMs with the inputs (against 194), 1,467, 837 and 10 with the pattern (against
195), whose generator then makes all 32 bits of every sample. The word clock's worst path is in the
packer with the inputs and in the pattern's generator with the pattern, in the trigger or the gate in
neither. Build 228 ran on a device later that day ("The release build on a device"); 227 has not.

Later on 2026-12-23, **with the outputs in** ("The outputs"), from one archive (`c999ff64...`);
timing met on the first seed:

| Build | Top | Setup slack (worst clock) | Word clock 125 MHz | Core 100 MHz | Link 120 MHz | LUTs | FFs | Block RAMs | Bitstream (`.bin`) SHA-256 |
|---|---|---|---|---|---|---|---|---|---|
| 236 | `fast_release_top` | +0.788 ns (core) | +0.974 ns (142 MHz) | +0.788 ns (108 MHz) | +1.071 ns (137 MHz) | 8,610 (49 %) | 6,992 | 22 of 48 | `0997da8d...` |
| 237 | `fast_release_pattern_top` | +0.763 ns (word clock) | +0.763 ns (138 MHz) | +1.218 ns (113 MHz) | +0.828 ns (133 MHz) | 8,495 (48 %) | 6,552 | 21 of 48 | `b9faed73...` |

Hold slack at least +0.182 ns. The worst path on the core's clock is in the memory's FIFO, not in the
outputs. Neither build has run on a device.

Later on 2026-12-23, **with the light in** ("The light"), from one archive (`ed0b2aa4...`); timing
met on the first seed:

| Build | Top | Setup slack (worst clock) | Word clock 125 MHz | Core 100 MHz | Link 120 MHz | LUTs | FFs | Block RAMs | Bitstream (`.bin`) SHA-256 |
|---|---|---|---|---|---|---|---|---|---|
| 238 | `fast_release_top` | +1.000 ns (core) | +1.211 ns (147 MHz) | +1.000 ns (111 MHz) | +1.038 ns (137 MHz) | 8,611 (49 %) | 7,007 | 21 of 48 | `68d2c0cc...` |
| 239 | `fast_release_pattern_top` | +0.791 ns (word clock) | +0.791 ns (138 MHz) | +0.960 ns (110 MHz) | +0.920 ns (134 MHz) | 8,483 (48 %) | 6,565 | 22 of 48 | `586c7007...` |

Hold slack at least +0.198 ns. Neither build has run on a device.

Later on 2026-12-23, **with the lanes in use** ("The lanes in use"), from one archive
(`5b35b4e6...`); timing met on the first seed:

| Build | Top | Setup slack (worst clock) | Word clock 125 MHz | Core 100 MHz | Link 120 MHz | LUTs | FFs | Block RAMs | Bitstream (`.bin`) SHA-256 |
|---|---|---|---|---|---|---|---|---|---|
| 240 | `fast_release_top` | +0.920 ns (word clock) | +0.920 ns (141 MHz) | +1.028 ns (111 MHz) | +1.090 ns (138 MHz) | 8,765 (50 %) | 7,167 | 21 of 48 | `a1fedaad...` |
| 241 | `fast_release_pattern_top` | +0.581 ns (word clock) | +0.581 ns (134 MHz) | +1.095 ns (112 MHz) | +1.238 ns (140 MHz) | 8,645 (49 %) | 6,728 | 20 of 48 | `dee34ec0...` |
| 242 | `fast_memory_top` | +1.067 ns (word clock) | +1.067 ns (144 MHz) | +1.189 ns (113 MHz) | +1.260 ns (141 MHz) | 6,831 (39 %) | 5,357 | 10 of 48 | `313e60bb...` |

Hold slack at least +0.172 ns. The lanes in use cost 154 LUTs and 160 registers with the inputs (240
against 238). The word clock's worst path is in the packer, the pattern's generator and the divider,
not in the lanes. None of these builds has run on a device.

Later on 2026-12-23, **with a stop kept that comes while a start is being done**
([gateware/stream](../stream/README.md), "stop"), from one archive (`8a9fb996...`); timing met on
the first seed. The report's version stays, since what the design offers is the same:

| Build | Top | Setup slack (worst clock) | Word clock 125 MHz | Core 100 MHz | Link 120 MHz | LUTs | FFs | Block RAMs | Bitstream (`.bin`) SHA-256 |
|---|---|---|---|---|---|---|---|---|---|
| 243 | `fast_release_top` | +0.936 ns (link) | +1.402 ns (151 MHz) | +0.952 ns (110 MHz) | +0.936 ns (135 MHz) | 8,761 (50 %) | 7,169 | 21 of 48 | `e960c839...` |
| 244 | `fast_release_pattern_top` | +0.862 ns (word clock) | +0.862 ns (140 MHz) | +1.227 ns (113 MHz) | +1.225 ns (140 MHz) | 8,605 (49 %) | 6,729 | 21 of 48 | `f25e7ddd...` |

Hold slack at least +0.143 ns. Neither build has run on a device.

2026-12-24, **blocks of changes** ("Blocks of changes"; before the report had interface 2), from
one archive (`84e28d47...`); timing met on the first seed:

| Build | Top | Setup slack (worst clock) | Word clock 125 MHz | Core 100 MHz | Link 120 MHz | LUTs | FFs | Block RAMs | Bitstream (`.bin`) SHA-256 |
|---|---|---|---|---|---|---|---|---|---|
| 251 | `fast_changes_top` | +1.063 ns (core) | +1.536 ns (154 MHz) | +1.063 ns (111 MHz) | +1.301 ns (142 MHz) | 8,822 (50 %) | 7,605 | 22 of 48 | `7ad775e4...` |
| 252 | `fast_changes_pattern_top` | +0.698 ns (word clock) | +0.698 ns (136 MHz) | +1.025 ns (111 MHz) | +1.287 ns (141 MHz) | 9,074 (52 %) | 7,165 | 22 of 48 | `49c61d6e...` |

Hold slack at least +0.197 ns. Against the release's builds (243, 244) that is 61 LUTs, 436
registers and 1 block RAM more with the inputs, 469, 436 and 1 with the pattern. The word clock's
worst path is in the packer with the inputs and in the divider with the pattern. Neither has run on a
device.

2026-12-26, **changes when needed**, with levels a start can name, and the builds that always send changes,
with interface 2; from one archive (`7decd8e3...`), four seeds each, of which the suite keeps the best.
**Every seed of every build met timing.** The usage is that after placement (LUTs of 17,536):

| Build | Top | Setup slack of the four seeds (worst clock) | Best: word clock 125 MHz | Core 100 MHz | Link 120 MHz | LUTs | FFs | Bitstream (`.bin`) SHA-256 |
|---|---|---|---|---|---|---|---|---|
| 320 | `fast_needed_top` | +0.935, **+0.967**, +0.924, +0.952 ns | +1.428 ns | +0.979 ns | +0.967 ns | 8,233 (47 %) | 7,710 | `248dae7a...` |
| 321 | `fast_needed_pattern_top` | +0.539, +0.836, **+0.837**, +0.806 ns | +0.837 ns | +1.196 ns | +1.175 ns | 8,563 (49 %) | 7,271 | `fe716465...` |
| 322 | `fast_changes_top` | +0.801, +0.895, **+1.072**, +0.943 ns | +1.553 ns | +1.072 ns | +1.095 ns | 8,232 (47 %) | 7,605 | `ff8c7e48...` |
| 323 | `fast_changes_pattern_top` | +0.734, +0.781, +0.756, **+0.862** ns | +0.862 ns | +0.900 ns | +1.105 ns | 8,392 (48 %) | 7,165 | `5c3ce39c...` |

Hold slack at least +0.119 ns. Each takes 19.5 of the 48 block RAMs, as the release's build does. That one
from the same day (312, four seeds, +0.914 to +0.989 ns) has 8,131 LUTs and 7,169 registers, so
changes when needed cost 102 LUTs and 541 registers over it. Without the levels in the start (309 and
310, earlier that day) it was 8,136 LUTs and 7,614 registers at +0.950 to +1.165 ns, so naming them costs about
100 of each and no slack that matters. None of these builds has run on a device.

2027-01-02, **with the release of held inputs** ([above](#inputs-held-high)), and the same builds from `main` at
9f80368b beside them, four seeds each. **Every seed met timing.** Usage after the mapping:

| Build | Top | Setup slack of the four seeds | Hold, the four seeds | LUTs | FFs | Bitstream (`.bin`) SHA-256 |
|---|---|---|---|---|---|---|
| 556 | `fast_needed_top` | +0.842, +0.898, +1.051, **+1.089** ns | +0.118, +0.100, +0.203, +0.194 ns | 8,294 | 7,750 | `527a106a...` |
| 563 | the same, `main` | +0.823, +0.855, +0.880, **+0.962** ns | +0.171, +0.169, +0.197, +0.194 ns | 8,242 | 7,710 | `3db2679c...` |
| 557 | `fast_dla16_top` | +1.059, +1.000, +0.975, **+1.078** ns | +0.118, +0.120, +0.123, +0.189 ns | 7,746 | 7,448 | `d6140c11...` |
| 564 | the same, `main` | +0.865, +0.899, +0.823, **+0.988** ns | +0.190, +0.187, +0.188, +0.185 ns | 7,676 | 7,408 | `12303163...` |

It costs 52 LUTs and 40 registers, 70 and 40 on the DLA-16 Plus. The setup slack is no worse; the hold slack of
some seeds is up to 0.07 ns smaller and still met. The build's log has the input pins, and no others that were
not so before, as bidirectional (`GTP_IOBUF`: 84 and 68 with the MCU's and the memory's data lines). Merged with
the open changes of #497, #498 and #499 it builds too, with the link check of #497 (569 and 570, one seed each,
+0.765 ns both).

## On the bench

The test pattern needs nothing new in the firmware or in `dla_fw`:

```text
dla_fw load target/pds-build/106/fast_pattern_top.bin
dla_fw usb3 stay
dla_fw usb3 relay 262144 4 channels 8
```

The `4` is the packets in a USB burst: 6 or more fail on the Mac (`0xe00002ed`,
`firmware/usb3-research.md`), and a first try with 8 did, after 8 blocks. `channels 8` makes
the checker expect 8 channels; without a rate the start carries 0, which this design ignores
anyway. Drops said by the design are counted apart from blocks lost or wrong. The inputs build (`fast_top`) has its own start,
`usb3 fast`: it sends the threshold's word and a lane map and **never** the inputs design's test outputs (word 1 bit 12), so PWM0 to PWM3
stay off; it does not go through `usb3 inputs`, which switches them on. Eight inputs, as in the
simulation's map, or the first eight:

```text
dla_fw load target/pds-build/105/fast_top.bin
dla_fw usb3 stay
dla_fw usb3 fast 65536 250000000 384 0 lanes 5,31,0,17,9,2,24,12
dla_fw usb3 fast 65536            # inputs 0 to 7
```

The arguments are the blocks to pass on, the rate for the report (the build fixes its own),
the threshold's duty and its sign. `channels 4` or `channels 16` with or without `lanes` takes
other widths, though this build makes only 8 lanes. The run says, for each lane's input, low,
high or the frequency it changes at, so a signal on an input shows on the lane that the map
gives it, and no other. The start's words are tested against the protocol crate
(`fpga::start_fast`): word 0 no divider and the lanes' width, word 1 the threshold only, words
2 to 5 no trigger, words 6 to 8 the map's.

### Measured on a device, 2026-12-20

The maintainer's DLA-32 Plus on the MacBook's USB 3 port (Apple M5, 16 GB), our firmware 0.2.0
that relays until stopped (PR #194), `dla_fw` built from `059ba66` (release). Builds 106
(`f63dd232...`) and 105 (`8cd5d442...`), loaded over USB 2. The machine otherwise idle but for
its own indexing (Spotlight, media analysis: 11 % of the CPU on average, at most 54 % for a few
seconds); no build or simulation ran.

The test pattern (build 106), every block and sample checked by the reference decoder:

| Run | Bursts of | Blocks | MB/s | MS/s arrived | Dropped, said by the design | Lost or wrong |
|---|---|---|---|---|---|---|
| 1 s | 8 | 8, then the transfer failed | - | - | 0 | 0 |
| 1 s | 4 | 262,144 | 254.6 | 247.8 | 2,093,300 (0.8 %) | 0 |
| 1 s | 5 | 262,145 | 230.3 | 208.7 | 47,841,400 (16 %) | 0 |
| 8 s | 4 | 2,097,152 | 255.8 | 249.7 | 1,965,820 (0.09 %) | 0 |
| 8 s | 5 | 2,097,155 | 231.4 | 210.4 | 367,391,520 (16 %) | 0 |
| 1 min | 4 | 15,000,000 | 256.0 | 249.9 | 3,490,420 (0.02 %) | 0 |
| 5 min | 4 | 75,000,000 | 256.0 | 250.0 | 372,224 (5·10⁻⁶) | 0 |
| 15 min | 4 | 225,000,000 | 256.0 | 250.0 | 792,032 (4·10⁻⁶) | 0 |

The FIFO's count of words it could not take is the samples said dropped divided by 4 (four
samples of 8 channels to a word): 198,008 words in the 15 minutes. In the 15-minute run all of
them were in the first minute and none in the 14 after it; in the 5-minute run 244,608 samples
in the first minute and 127,616 in the fourth, at no time the host was busy (the host's CPU over
20 % only in the second minute, without a drop). Short runs show where the start's drops are:
64 blocks (the first 0.26 ms) never had one, of two runs of 1,024 blocks (4 ms) both had
0.4 million samples dropped, of two of 16,384 one had 3.8 million and one none.

Where it is limited, from these and the firmware's own test stream (no FPGA) in the same hour:

- **Not the design's FIFO, not the link.** The link carries 480 MB/s; the FIFO (2,048 words,
  33 µs) dropped only when the blocks were not taken, said every drop at its place, and in
  14 minutes on end took everything.
- **Bursts of 5 are slower on the relay, not on USB.** The test stream gives 300.6 to 300.9 MB/s
  in bursts of 5 and 295.3 to 295.8 in bursts of 4; the relay 230 to 231 and 255 to 256. The
  relay's handling of bursts the host stops early (about one burst of five in five) is what
  costs; 6 or more packets fail.
- **The relay in bursts of 4 has little to spare at 256 MB/s.** Once running it passes the
  250,000 blocks a second the design makes (256.0 MB/s), and in the runs that dropped no more
  (below); how much more it could pass this design cannot show. [I] From an event to the next
  arming the relay takes 1.6 to 1.7 µs where the test stream takes 0.4
  (`firmware/usb3-research.md`); 1.3 µs more on 14.4 µs a burst gives about 261 MB/s, a margin
  of 2 %.
- **The start of a stream is slower than its middle.** The test stream's first 1 MB arrives at
  233 to 243 MB/s, below the 256 needed, its first 4 MB at 262 to 290, 16 MB and more at 295.
  That is where the start's drops are.
- **A drop costs a block.** A drop ends the block in work, so blocks keep coming at the same
  rate with fewer samples in them (the inputs build's runs of 65,536 blocks took 0.26 s with
  and without drops). [I] With a margin this small that can keep a run dropping for a while:
  some runs dropped in about one block in five from start to end, others never.

The inputs build (105), with nothing wired to the inputs and PWM0 to PWM3 off: the first eight
inputs and the lane map 5, 31, 0, 17, 9, 2, 24, 12 were each started 65,536 and 1,048,576
blocks long. Every block was well formed, the lanes reported were the inputs the map names, and
every lane read high throughout (threshold duty 384, sign 0). The runs of 1,048,576 blocks gave
1,048,576,000 samples in 4.19 s, 250.0 MS/s, none dropped; of five runs of 65,536, three dropped
5.7 to 9.4 million samples (9 to 14 %) in 12,484 to 13,576 places all through the run, two none.
With every input at one level the lane map is accepted, not proven: that needs a signal.

### Whole blocks and the memory, measured on a device, 2026-12-20 (later)

The same analyser, port and firmware; `dla_fw` from this change (release), which adds to
`usb3 relay` a line with the places the design dropped at, the plain blocks that came short of
full (not counting the one a stop ends), when the first piece came and the rate of the first
1 and 4 MB; and `LOGICA_RELAY_PAUSE=<ms>@<MB>`, which stops reading once for that long after
that many MB (at most 1,900 ms), and then gives the rate of each of the next ten seconds. Builds
116 (`78a20d44...`), 114 (`4297f8f5...`) and 115 (`4db9cb23...`) as above, 106 for comparison.
On the host another agent's checks and these simulations ran for the first half hour (load
1.6 to 3.0, up to three cores busy), then nothing but `dla_fw` (load 1.4 to 1.8); `dla_fw` took
about 70 % of a core while it read. 01:24 to 02:57 local time.

**A drop made the next blocks cost more: measured.** A million blocks each (4 s), three runs a
row, in bursts of 5 (where the relay is short of 256 MB/s) and of 4:

| Build | Bursts of | MB/s | MS/s arrived | Dropped, said by the design | Places | Short blocks | Lost or wrong |
|---|---|---|---|---|---|---|---|
| 106, words dropped | 5 | 249.4 to 250.7 | 233.7 to 235.2 | 60.2 to 66.7 million | 78,209 to 82,012 | 76,896 to 80,534 | 0 |
| 116, whole blocks | 5 | 248.1 to 249.7 | 242.3 to 243.8 | 25.0 to 31.5 million | 15,757 to 17,392 | 0 | 0 |
| 106, words dropped | 4 | 255.7, 256.0, 256.0 | 249.5, 250.0, 250.0 | 1,669,124, 0, 0 | 1,298, 0, 0 | 1,267, 0, 0 | 0 |
| 116, whole blocks | 4 | 256.0 (3 runs) | 250.0 | 0 | 0 | 0 | 0 |

At the same rate of blocks, 8 % of the blocks came short and 4 % fewer samples arrived; with
whole blocks dropped every block is full, and half as many samples are dropped. That ends the storm, not the drops:
without the memory a stream still drops wherever the relay is short of 256 MB/s.

**With the memory (build 114), bursts of 4**, every block and sample checked; the high-water mark
read with `dla_fw hspi lines` after each run (bit 31 set: calibrated; bit 30 clear: nothing
dropped):

| Run | Blocks | MB/s | MS/s arrived | Dropped, said | Lost or wrong | First MB | The memory held at most |
|---|---|---|---|---|---|---|---|
| 1 s, 5 times | 250,000 | 255.8 to 255.9 | 249.8 to 249.9 | 0 | 0 | 160.7, then 255 | 1.31 MB right after the load, then 36 to 41 KB |
| 1 min | 15,000,000 | 256.0 | 250.0 | 0 | 0 | 156.3 | 1.19 MB |
| 5 min | 75,000,000 | 256.0 | 250.0 | 0 | 0 | 158.9 | 122.8 MB |
| 15 min | 225,000,000 | 256.0 | 250.0 | 0 | 0 | 254.5 | 0.51 MB |
| 60 min | 900,000,000 | 256.0 (3,600.03 s) | 250.0 | 0 | 0 | 256.9 | 11.8 MB |

Zero drops in every run, the short ones included. In the 5-minute run the host took nothing for
about half a second once (123 MB held), which without the memory would have dropped.

**The relay's ceiling.** With reading paused for 1 s after 100 MB the memory held 261 to 262 MB
and nothing was dropped; while it emptied the relay passed **267.7 to 268.3 MB/s** in bursts of 4
(262.1 with the firmware's counts on), 4.6 % more than the 256 needed. In bursts of 5 only 227
to 231: the memory filled to its 512 MiB (bit 30 set) and the design dropped whole blocks, said,
none lost. The firmware's test stream in the same minutes: 294.9 to 296.0 MiB/s (309 to 310 MB/s)
in bursts of 4, 298.7 to 300.6 MiB/s in bursts of 5. Why, from the firmware's own counts
(a counted relay, then `usb3 leave`):

| | From an arming to its event | From an event to the arming | The host stopped a burst |
|---|---|---|---|
| test stream, bursts of 4 | 12.0 µs | 0.6 µs | 14,879 times in 262,144 bursts |
| relay at its ceiling, bursts of 4 | 13.4 µs | 1.7 µs | 65,535 or more (the count's top) in 2,500,000 |

The relay takes 1.1 µs longer to arm the next burst and the host 1.4 µs longer to take it: 2.5 µs
more for each, which is the difference in rate. The firmware's proposal is in #208.

**The slow first MB is the idle computer.** A second of relay right after another: the first MB
at 255.8 to 256.5 MB/s. After 20 s with nothing running: 115 to 116 MB/s (the first 4 MB at 145
to 150). After 20 s with one core kept busy (`yes`): 157 to 162 (184 to 196). The memory holds
what that start leaves behind (1.2 to 1.3 MB); the FIFO's 8 KB could not.

**The inputs with the memory (build 115)**, nothing wired, PWM0 to PWM3 off, the lane map 5, 31,
0, 17, 9, 2, 24, 12: runs of 65,536, 1,048,576 and 15,000,000 blocks (60 s, 15 billion samples)
and one of the first eight inputs, every block well formed, every lane the map's input and high,
none dropped; the memory held at most 2.17 MB (right after the load), then 28 to 33 KB.

### The modes, measured on a device, 2026-12-20 (later)

The same analyser, port and firmware (0.2.0, relay until stopped); `dla_fw` from this change
(release); build 122 (`1aff7a88...`, the test pattern, the modes, no report) loaded over USB 2,
then `usb3 stay`; bursts of 4, every block and sample checked by the reference decoder, folded
for 1 and 2 channels (`StreamCheck::folded`). The high-water mark read with `dla_fw hspi lines`
after each run (bit 31 calibrated, bit 30 clear: nothing dropped since the start, in every run
below). 03:41 to 05:07 local time; on the host another agent's firmware work (no device), this
work's builds and from 04:37 to 05:01 its simulations (load 1.4 to 3.4).

```text
dla_fw load target/pds-build/122/fast_pattern_memory_top.bin
dla_fw usb3 stay
dla_fw usb3 relay 250000 4 channels 16      # 1 s; 125000 for 1 channel, 128 MB/s
```

| Channels | Rate | Run | Blocks | MB/s | MS/s arrived | Dropped, said | Lost or wrong | The memory held at most |
|---|---|---|---|---|---|---|---|---|
| 16 | 125 MS/s | 1 s, 5 times | 250,000 | 255.8 | 124.9 | 0 | 0 | 43 to 726 KB |
| 16 | | 1 min | 15,000,000 | 256.0 | 125.0 | 0 | 0 | 45 KB |
| 16 | | 15 min | 225,000,000 | 256.0 | 125.0 | 0 | 0 | 212.7 MB |
| 4 | 500 MS/s | 1 s, 5 times | 250,000 | 255.8 | 499.7 | 0 | 0 | 49 to 164 KB |
| 4 | | 1 min | 15,000,000 | 256.0 | 500.0 | 0 | 0 | 189 KB |
| 4 | | 15 min | 225,000,000 | 256.0 | 500.0 | 0 | 0 | 84.9 MB |
| 2, folded | 1 GS/s | 1 s, 5 times | 250,000 | 255.8 to 255.9 | 999.3 to 999.4 | 0 | 0 | 40 to 54 KB |
| 2 | | 1 min | 15,000,000 | 256.0 | 1,000.0 | 0 | 0 | 431 KB |
| 2 | | 15 min | 225,000,000 | 256.0 | 1,000.0 | 0 | 0 | 1.9 MB |
| 1, folded | 1 GS/s | 1 s, 5 times | 125,000 | 127.9 | 999.3 to 999.4 | 0 | 0 | 5 to 7 KB |
| 1 | | 1 min | 7,500,000 | 128.0 | 1,000.0 | 0 | 0 | 6 KB |
| 1 | | 15 min | 112,500,000 | 128.0 | 1,000.0 | 0 | 0 | 5 KB |
| 32 | 62.5 MS/s | 1 s, 5 times | 250,000 | 255.8 | 62.5 | 0 | 0 | 43 to 57 KB |
| 32 | | 1 min | 15,000,000 | 256.0 | 62.5 | 0 | 0 | 51 KB |
| 32 | | 15 min | 225,000,000 | 256.0 | 62.5 | 0 | 0 | 3.9 MB |
| 8 | 250 MS/s | 1 s, 5 times | 250,000 | 255.8 | 249.8 to 249.9 | 0 | 0 | 43 to 54 KB |
| 8 | | 1 min | 15,000,000 | 254.7 | 248.7 | 0 | 0 | 79.1 MB |

Zero dropped, lost or wrong in every run: 900 billion sample times in the 15 minutes of 2
channels. Where the memory held tens of MB the host had stopped reading for a while (the
16-channel 15 minutes in its first minute, 255.6 MB/s in it; the 8-channel minute ran 60.31 s
while a build ran); without the memory those runs would have dropped. The first 1-channel and
2-channel tries checked folded samples too slowly on the host (203.7 MB/s, the memory filling
to 65 MB, nothing dropped); `StreamCheck` now looks the folded pattern up instead.

**More than USB, said** (build 122, 1 s each): 4 channels at 1 GS/s
(`usb3 relay 250000 4 1000000000 fast channels 4`) gave 250,000 blocks right at 216.4 MB/s and
143,198,000 samples dropped and said, the memory 194 MB full when stopped; 32 channels at
125 MS/s (`... 125000000 fast channels 32`) 229.5 MB/s, 17,899,750 dropped and said, 137 MB held.
None lost or wrong: the drops are whole blocks at the word FIFO, before the memory.

**With the report** (build 126, `cce685f0...`, the test pattern; 05:08 to 06:06, load 1.3 to
2.9, the other agent's firmware work and this PR's CI elsewhere): one second in each mode, then
an hour of 2 channels at 1 GS/s, the mode that asks most of the host's checker:

| Channels | Run | Blocks | MB/s | MS/s arrived | Dropped, said | Lost or wrong | The memory held at most |
|---|---|---|---|---|---|---|---|
| 8, 16, 4, 2, 32 | 1 s each | 250,000 | 255.7 to 255.8 | 249.7, 124.9, 499.7, 999.3, 62.5 | 0 | 0 | 41 KB to 2.5 MB |
| 1 | 1 s | 125,000 | 127.9 | 999.4 | 0 | 0 | 5 KB |
| 2, folded | 60 min | 900,000,000 | 256.0 (3,600.03 s) | 1,000.0 | 0 | 0 | 4.7 MB |

3.6 trillion sample times of 2 channels in the hour, every one checked, none dropped.

**The inputs with the report** (build 127, `6f911a6b...`), nothing wired, PWM0 to PWM3 off
(`usb3 fast` never switches them on; `usb3 inputs` was not run): in each mode the first inputs
for 1 s (`usb3 fast 250000 channels 16`, 125,000 blocks for 1 channel), and the lane maps 5, 31,
0, 17, 9, 2, 24, 12, 1, 30, 16, 8, 23, 7, 15, 22 (16), its first 8 and first 4, 30, 7 (2) and 19
(1); a minute of 32 channels and one of 30, 7. Every block well formed, every lane the input the
map names and high throughout, 0 dropped, the memory at most 0.9 MB. The first try of 8 and 32
channels failed on the host: `usb3 fast` read the start's channels code as a block's width code
(`OtherWidth`); `fpga::width_of` now reads it.

### The rates, measured on a device, 2026-12-20 (later)

The same analyser, port and firmware (0.2.0, relay until stopped); `dla_fw` from this change
(release); build 131 (`8a826770...`, the test pattern) loaded over USB 2, then `usb3 stay`;
bursts of 4, every block and sample checked by the reference decoder. For each width its top
rate, one in the middle (a divide under 8 for 4 lanes) and 1 MS/s, 1 s three times and then a
minute; the high-water mark read with `dla_fw hspi lines` after each minute (bit 31 set, bit 30
clear: nothing dropped since the start). 06:47 to 07:00 local time; on the host a software
soak (the virtual analyser, `logica-local/soak-2026-12-20-software`), this work's simulations
until 06:54 and one `cargo clippy`: load 2.9 to 5.2 (the figure at each run's start is in the
raw files).

```text
dla_fw load target/pds-build/131/fast_pattern_memory_top.bin
dla_fw usb3 stay
dla_fw usb3 relay 100000 4 200000000 fast channels 4      # 1 s of 4 channels at 200 MS/s
```

| Channels | Rate (divide) | Runs | Blocks | MB/s | MS/s arrived | Dropped, said | Lost or wrong | The memory held at most (the minute) |
|---|---|---|---|---|---|---|---|---|
| 4 | 500 MS/s (2) | 1 s ×3, 1 min | 250,000 a second | 255.8; 256.0 | 499.6 to 499.7; 500.0 | 0 | 0 | 134 MB |
| 4 | 200 MS/s (5) | 1 s ×3, 1 min | 100,000 a second | 102.3; 102.4 | 199.9; 200.0 | 0 | 0 | 3 KB |
| 4 | 1 MS/s (1,000) | 1 s ×3, 1 min | 500 a second | 0.5 | 1.0 | 0 | 0 | 880 bytes |
| 8 | 250 MS/s (4) | 1 s ×3, 1 min | 250,000 a second | 255.8 to 255.9; 256.0 | 249.8 to 249.9; 250.0 | 0 | 0 | 1.6 MB |
| 8 | 100 MS/s (10) | 1 s ×3, 1 min | 100,000 a second | 102.3; 102.4 | 99.9; 100.0 | 0 | 0 | 4 KB |
| 8 | 1 MS/s (1,000) | 1 s ×3, 1 min | 1,000 a second | 1.0 | 1.0 | 0 | 0 | 880 bytes |
| 16 | 125 MS/s (8) | 1 s ×3, 1 min | 250,000 a second | 255.8 to 255.9; 256.0 | 124.9; 125.0 | 0 | 0 | 38 KB |
| 16 | 50 MS/s (20) | 1 s ×3, 1 min | 100,000 a second | 102.3; 102.4 | 50.0 | 0 | 0 | 3 KB |
| 16 | 1 MS/s (1,000) | 1 s ×3, 1 min | 2,000 a second | 2.0 | 1.0 | 0 | 0 | 880 bytes |
| 32 | 62.5 MS/s (16) | 1 s ×3, 1 min | 250,000 a second | 255.8 to 255.9; 256.0 | 62.5 | 0 | 0 | 44 KB |
| 32 | 10 MS/s (100) | 1 s ×3, 1 min | 40,000 a second | 40.9; 41.0 | 10.0 | 0 | 0 | 880 bytes |
| 32 | 1 MS/s (1,000) | 1 s ×3, 1 min | 4,000 a second | 4.1 | 1.0 | 0 | 0 | 880 bytes |
| 2, folded | 1 GS/s | 1 s | 250,000 | 255.8 | 999.4 | 0 | 0 | |
| 1, folded | 1 GS/s | 1 s | 125,000 | 127.9 | 999.4 | 0 | 0 | |

Zero dropped, lost or wrong in all 50 runs: 78 billion sample times in the minutes. The 134 MB
of the 4-channel minute is a stop of the host's reading (the soak and the simulations ran);
without the memory that minute would have dropped. **32 channels at 100 MS/s**
(`usb3 relay 250000 4 100000000 fast channels 32`, 1 s): 250,000 blocks right at 268.2 MB/s,
65.5 MS/s arrived, 1,755,250 samples dropped and said (bit 30 set, the memory 124 MB full),
none lost or wrong: the relay's ceiling, as expected ("The rates").

**The inputs** (build 132, `734f7a05...`), nothing wired, PWM0 to PWM3 off (`usb3 fast`, which
never switches them on; `usb3 inputs` was not run), 07:01 to 07:03, load 2.9 to 3.3, the soak
still running: every width
at the same three rates for 1 s (`usb3 fast 100000 200000000 384 0 channels 4`), the lane maps
5, 31, 0, 17 at 200 MS/s and 5, 31, 0, 17, 9, 2, 24, 12, 1, 30, 16, 8, 23, 7, 15, 22 at
50 MS/s, a minute of 32 channels at 1 MS/s and one of 8 at 100 MS/s (6 billion samples). Every
run took its samples in the time the rate gives (1.00 s, 60.00 s), every lane the input the
map names and high throughout, 0 dropped. With every input at one level that proves the blocks
and the lanes, not which sample time a lane keeps: that needs a signal.

Afterwards build 96 was loaded again and the analyser left on USB 3.

### Packed, on a device, 2026-12-20 (later)

The same analyser, port and firmware (0.2.0, relay until stopped); `dla_fw` from this change
(release), which has two words more for `usb3 relay`: `period <n>` starts the pattern build with
the pattern that changes every n samples (`fpga::start_pattern`: word 0 the mode, word 9 the
period, no top word, no trigger, no map; nothing switched on) and checks every run whole
(`StreamCheck::with_period`), and `seconds <s>` stops the relay after that long, however many
blocks came. Build 135 (`534f86e4...`, the test pattern) loaded over USB 2, then `usb3 stay`;
bursts of 4, every block and sample checked by the reference decoder, the high-water mark read
with `dla_fw hspi lines` after each run. On the host the software soak
(`logica-local/soak-2026-12-20-software`), this work's simulations (07:51 to 08:15) and test
builds: load 3.7 to 6.0, the figure at each run's start in the raw files
(`logica-local/bench-2026-12-20-fast-packed`).

```text
dla_fw load target/pds-build/135/fast_pattern_memory_top.bin
dla_fw usb3 stay
dla_fw usb3 relay 16384 4 1000000000 fast channels 4 period 13 seconds 60
```

Three patterns for each mode: **quiet** (period 2^24 - 1: a change every 16.8 million samples),
**typical**, a change about as often as #208's estimate of a busy bus, 77 million a second (the
period nearest it that the mode takes), and the **worst**, a change at every sample (period 1).
1 s five times, then a minute; MB/s on the wire, MS/s arrived (the samples checked over the
time), what the design said it dropped (per second for the seconds, in all for the minute), the
high-water mark; each cell the five seconds, then the minute:

| Channels | Rate | Pattern | MB/s | MS/s arrived | Dropped, said | Lost or wrong | The memory held at most | Load |
|---|---|---|---|---|---|---|---|---|
| 4 | 1 GS/s | quiet | 0.6 to 1.0; 1.0 | 645 to 999.4; 1,000.0 | 0 | 0 | 0 | 4.1 to 4.3 |
| 4 | 1 GS/s | typical, 13 (76.9 M/s) | 259.5 to 266.6; 259.5 | 820.7 to 843.3; 820.7 | 0; 8.63 billion | 0 | 46 to 49 MB; 537 MB (full) | 4.3 to 4.4 |
| 4 | 1 GS/s | worst, 1 | 169.3 to 252.4; 256.1 | 330.7 to 493.0; 500.2 | 93 to 138 M/s; 27.8 billion | 0 | 89 to 124 MB; full | 4.3 to 4.4 |
| 8 | 500 MS/s | quiet | 0.6 to 1.0; 1.0 | 323 to 499.6; 500.0 | 0 | 0 | 0 | 5.0 |
| 8 | 500 MS/s | typical, 7 (71.4 M/s) | 259.3 to 266.6; 266.4 | 441.9 to 454.4; 454.0 | 0; 1.74 billion | 0 | 25 to 29 MB; full | 4.4 to 4.5 |
| 8 | 500 MS/s | worst, 1 | 173.0 to 249.1; 262.8 | 169.0 to 243.2; 256.6 | 47 to 68 M/s; 13.5 billion | 0 | 85 to 130 MB; full | 4.8 |
| 16 | 250 MS/s | quiet | 0.6 to 1.0; 1.0 | 161 to 249.8; 250.0 | 0 | 0 | 0 | 4.8 to 5.0 |
| 16 | 250 MS/s | typical, 3 (83.3 M/s) | 223.8 to 244.4; 235.6 | 163.9 to 179.0; 172.3 | 0; 4.07 billion | 0 | 89 to 97 MB; full | 4.9 to 5.0 |
| 16 | 250 MS/s | worst, 1 | 157.6 to 221.4; 235.2 | 76.9 to 108.1; 114.9 | 22 to 30 M/s; 7.51 billion | 0 | 101 to 153 MB; full | 5.7 |
| 32 | 125 MS/s | quiet | 0.6 to 1.0; 1.0 | 81 to 124.9; 125.0 | 0 | 0 | 0 | 5.4 to 5.5 |
| 32 | 125 MS/s | typical, 2 (62.5 M/s) | 239.3 to 261.5; 258.2 | 58.4 to 63.8; 63.0 | 16 to 18 M/s; 3.45 billion | 0 | 124 to 138 MB; full | 5.0 to 5.1 |
| 32 | 125 MS/s | worst, 1 | 164.9 to 241.8; 256.6 | 40.3 to 59.0; 62.7 | 11 to 17 M/s; 3.47 billion | 0 | 93 to 134 MB; full | 5.4 to 5.5 |
| 32 | 100 MS/s | quiet | 0.6 to 1.0; 1.0 | 65 to 99.9; 100.0 | 0 | 0 | 0 | 5.7 to 5.8 |
| 32 | 100 MS/s | typical, 2 (50 M/s) | 238.5 to 261.7; 258.1 | 58.2 to 63.9; 63.0 | 1.4 to 1.5 M/s; 2.00 billion | 0 | 125 to 138 MB; full | 5.5 |
| 32 | 100 MS/s | worst, 1 | 165.5 to 242.1; 256.7 | 40.4 to 59.1; 62.7 | 1.0 to 1.4 M/s; 2.02 billion | 0 | 93 to 133 MB; full | 5.6 to 5.7 |

**Not one block lost or wrong** in the 75 runs: every block that came was checked whole, every
drop was said by the design (flag bit 4) and fell between whole blocks. The low first second of
each pattern (645 MS/s, 169 MB/s and the like) is the start waiting for what the full memory of
the run before still held to be thrown away ("Not done"); the others are the steady figures.

- **Quiet:** a block of runs a millisecond (the flush), about 956 a second, 1.0 MB/s for any
  width and rate; the memory never held a block. The inputs build, nothing wired, below.
- **Typical (77 million changes a second, near the estimate):** gap-free for as long as the
  memory takes what the link does not (a second: 25 to 97 MB held), then whole blocks dropped,
  said: above what the link carries. 32 lanes at period 2 do not pack at all (a run of 2 costs
  two words, as two samples do) and drop from the start, like the worst case.
- **Worst:** plain blocks; the core takes a word in each of its clocks of 100 MHz, where 125
  million a second come, and the link about 256 MB/s of that: a quarter to a half of the samples
  arrive in the first second while the memory fills, half (4 and 8 lanes), 46 % (16) or half of
  125 (32) over the minute. Every drop said.
- **The limit for gap-free capture**, 20 s at periods around it (load 5.6 to 6.0 then: the
  simulations ran) and earlier 10 s of 4 lanes (load 3.7 to 4.0): what the relay passes, about
  64 million changes a second at 4, 8 and 16 lanes (a token of 4 bytes a change) and 32 million
  at 32 lanes (8 bytes):

| Channels | Rate | Period (changes a second) | Run | MB/s | MS/s arrived | Dropped, said | The memory held |
|---|---|---|---|---|---|---|---|
| 4 | 1 GS/s | 16 (62.5 M) | 1 s ×5, 20 s | 255.8; 255.1 | 999.4; 996.4 | 0 | 0 to 1.7 MB; 2.6 MB |
| 4 | 1 GS/s | 15 (66.7 M) | 10 s | 265.9 | 970.3 | 0 | 81 MB, growing 8 MB/s |
| 4 | 1 GS/s | 13 (76.9 M) | 10 s | 265.3 | 839.2 | 0 | 491 MB, nearly full |
| 4 | 1 GS/s | 10 (100 M) | 10 s | 257.4 | 625.7 | 1.42 billion | full |
| 8 | 500 MS/s | 8 (62.5 M) | 20 s | 235.5 | 459.9 | 0 | 320 MB (the host slower: load 6) |
| 8 | 500 MS/s | 6 (83.3 M) | 20 s | 236.3 | 345.8 | 1.84 billion | full |
| 16 | 250 MS/s | 4 (62.5 M) | 20 s | 235.9 | 230.4 | 0 | 310 MB (load 6) |
| 32 | 125 MS/s | 4 (31.3 M) | 20 s | 253.4 | 123.7 | 0 | 1.2 MB |
| 32 | 125 MS/s | 3 (41.7 M) | 20 s | 259.0 | 94.7 | 0.35 billion | full |
| 32 | 100 MS/s | 4 (25 M) | 20 s | 201.2 | 98.2 | 0 | 22 KB |
| 32 | 100 MS/s | 3 (33.3 M) | 20 s | 267.9 | 98.1 | 0 | 104 MB, growing 5 MB/s |

With the host busy (load 6) the relay passed 235 MB/s, not 256 to 266, and 62.5 million changes
a second of 8 or 16 lanes filled the memory at 15 MB/s: the limit is the host's as much as the
design's.

**15 minutes of each target mode and pattern** (08:13 to 11:13, the same commands with
`seconds 900`; load 1.4 to 7.8 at the starts, the software soak running throughout, this work's
simulations until 08:17). Not one block lost or wrong in 2.12 billion blocks; the memory full
(537 MB) in every typical and worst run, never used in the quiet ones:

| Channels | Rate | Pattern | Blocks | MB/s (each minute) | MS/s arrived | Dropped, said |
|---|---|---|---|---|---|---|
| 4 | 1 GS/s | quiet | 857,964 | 1.0 | 999.6 | 0 |
| 4 | 1 GS/s | typical, 13 (76.9 M/s) | 235,602,068 | 268.1 (266.7 to 268.3) | 848.0 | 134 billion |
| 4 | 1 GS/s | worst, 1 | 235,303,536 | 267.7 (267.3 to 268.0) | 522.9 | 427 billion |
| 8 | 500 MS/s | quiet | 857,964 | 1.0 | 499.8 | 0 |
| 8 | 500 MS/s | typical, 7 (71.4 M/s) | 235,581,712 | 268.0 (266.4 to 268.3) | 456.8 | 37.7 billion |
| 8 | 500 MS/s | worst, 1 | 235,597,984 | 268.1 (267.3 to 268.3) | 261.8 | 213 billion |
| 16 | 250 MS/s | quiet | 857,964 | 1.0 | 249.9 | 0 |
| 16 | 250 MS/s | typical, 3 (83.3 M/s) | 234,835,356 | 267.2 (259.7 to 268.3) | 195.4 | 48.7 billion |
| 16 | 250 MS/s | worst, 1 | 235,681,180 | 268.2 (267.7 to 268.3) | 130.9 | 107 billion |
| 32 | 125 MS/s | quiet | 857,964 | 1.0 | 124.9 | 0 |
| 32 | 125 MS/s | typical, 2 (62.5 M/s) | 235,593,808 | 268.1 (266.7 to 268.3) | 65.4 | 53.3 billion |
| 32 | 125 MS/s | worst, 1 | 235,687,420 | 268.2 (267.7 to 268.3) | 65.5 | 53.3 billion |

On the quieter host the relay passed 268 MB/s steadily: at the typical bus 4 lanes kept 85 % of
1 GS/s, 8 lanes 91 % of 500 MS/s, every drop between whole blocks and said.

**An hour of 16 channels at 250 MS/s at period 4** (62.5 million changes a second, at the limit),
from 11:13 (load 5.2): **gap-free for the 19 minutes it ran**, 285 million blocks right,
250 MS/s, 0 dropped, 254.5 to 256.0 MB/s each minute. The maintainer stopped all bench runs at
11:33 for a firmware installation, so the hour was not finished, the minute at each period
around the limit on a quieter host was not run, and build 96 was not loaded again: the analyser
was left as it was, build 135 on USB 3.

**The inputs** (build 136, `3031c12a...`), nothing wired, PWM0 to PWM3 off (`usb3 fast`, which
never switches them on; `usb3 inputs` was not run), 08:08 to 08:15, load 4.0 to 5.1, the soak
running: 4 channels at 1 GS/s, 8 at 500 MS/s, 16 at 250, 32 at 125 and at 100 MS/s, each 1,000
blocks (1 s) and 60,000 (a minute), `usb3 fast 60000 1000000000 384 0 channels 4`. Every run took
its samples in the time the rate gives (1.05 s, 62.92 s for 62.91 s of signal: 62.9 billion
samples of 4 channels in the minute), every lane high throughout, 0 dropped, the memory never
used (high-water 0): **inputs that stand still pack to a block a millisecond, about 1 MB/s**, at
every width and rate.

### Packed, with the relay's short path, 2026-12-23

The same analyser; the firmware of #227, whose relay has the short path; build 135
(`534f86e4...`, the test pattern), nothing wired to the inputs. `usb3 relay ... period <n>
seconds 60` in bursts of 4, the four modes of "Packed" with four patterns each: quiet (period
2^24 - 1), at the limit (16, 8, 4 and 4: 62.5 million changes a second, 31.3 million at 32
channels), typical (13, 7, 3 and 2) and worst (1). Each cell is the samples that arrived in
MS/s, then what the design said it dropped:

| Channels | Rate | Quiet | At the limit | Typical | Worst |
|---|---|---|---|---|---|
| 4 | 1 GS/s | 1,000.0; 0 | 1,000.0; 0 | 846.0; 7.23 billion | 508.5; 27.1 billion |
| 8 | 500 MS/s | 497.0; 0 | 500.0; 0 | 455.8; 1.65 billion | 259.2; 13.3 billion |
| 16 | 250 MS/s | 248.5; 0 | 250.0; 0 | 195.5; 2.77 billion | 129.7; 6.63 billion |
| 32 | 125 MS/s | 124.3; 0 | 125.0; 0 | 65.3; 3.33 billion | 64.9; 3.31 billion |

In the 16 runs, 184.9 million blocks, **none was lost or wrong**, and USB 3 lost none. A quiet
signal and one at the limit dropped nothing; busier than that, whole blocks were dropped, all
of them said by the design. The relay carried 1.0 MB/s when quiet, 256.0 at the limit and 260
to 268 above it: the short path does not raise what passes
([the firmware](../../firmware/application/README.md)). The quiet runs of 8, 16 and 32 channels
show less than the rate because their first block came 0.36 s after the start ("Not done"). 32
channels at 100 MS/s were not run.

**One hour of 16 channels at 250 MS/s at period 4** (at the limit): 899.3 million blocks, none
lost or wrong. In one minute, the third, in which a build loaded the computer, the design
dropped 612 million samples and said so; in the other 59 minutes it dropped none. A repeat of
the hour was still running when this was written, so no full hour without a drop is recorded.

## Not done

- The release's package for the DLA-16 Plus on that model. This design ran on one, byte for byte the
  release's, but with a trial firmware and another bootloader
  ([above](#on-a-dla-16-plus-2026-12-29)).
- The release build on a device with signals on the inputs, its outputs, light and lanes in use,
  and long runs of it ("The release build on a device").
- A signal on the inputs (the test board, `bench/weact-h743`, or the loopback of PWM0 to PWM3, with the maintainer), the
  skew between inputs and banks (an `IODELAY` sweep), and the input network at 1 Gb/s.
- A faster relay (#208): with the memory nothing is dropped as long as the relay passes more than
  256 MB/s on average, and it has 4.6 % to spare; the firmware's short path did not add to
  that. The memory holds two seconds of a host that takes nothing; longer gaps drop whole
  blocks, said.
- A stream that starts while the memory still holds a stopped capture's blocks waits for them to
  be thrown away (the first piece came after 102 to 354 ms when the memory had been full).
- The inputs builds' reports on a device. The builds without the memory fix 8 channels at 250 MS/s.
- Rates under 1 MS/s (the design takes up to 2^24 - 1 ns; the report stops at 1,000), and
  folded 1 and 2 channels at lower rates (the driver captures them in the 4-lane width).
- A signal on the inputs at a divided rate: which sample time each lane keeps is checked in
  simulation only.
- Gap-free above about 64 million changes a second (32 million at 32 lanes): the relay's 256 to
  268 MB/s is the limit; a faster relay or a denser packing (per line, per byte: the layout's
  version field) would raise it. A signal that changes at every sample at a word a clock drops
  also at the core (100 MHz, a word a clock) before the link.
- Folded 1 and 2 channels pack as 4 lanes: a run is of the 4-lane value, so a fold packs only
  where all its sample times hold.
- A signal on the inputs at the packed rates (the test board or the loopback, with the maintainer);
  the inputs build was run with nothing wired only.
- An hour of 16 channels at 250 MS/s at the limit without a drop (the one run whole dropped in
  one minute, under a build on the host), and a minute at each period around the limit on a
  quiet host.
- The trigger on the inputs (#241, B3; on the pattern it has run), and proof on a device that the
  stop fault is gone.
- A mark's count is 32 bits of words: a stall of more than 2^32 - 1 words (about 69 s at
  250 MS/s) in one stretch would say too few.
