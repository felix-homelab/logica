# Fast: the inputs at 1 GS/s, every stock stream mode in plain blocks

**Simulated and built (2026-12-19), run on a device (2026-12-20). With the DDR3 in the path,
250 MS/s of 8 channels arrive without a drop from the first block: runs of 1 s to 60 minutes,
900 billion samples in the longest. Since the later 2026-12-20 the builds with the memory take
the mode from the start, every stock stream mode of the DLA-32 Plus and 32 channels at twice
stock's rate ("The modes", "The modes on a device"). For the bench; nothing here is for
installing.**

The first gateware step of issue #208 (modes up to 1 GS/s). The 32 inputs are deserialised in
the I/O at 1 GS/s, the lanes the start's lane map names are kept at the build's rate, packed into
one 32-bit word at a time on a 125 MHz word clock, and handed to the stream core on its 100 MHz
through a FIFO that counts what does not fit. The core sends plain blocks over the link, one in
each frame, as in every capture design ([gateware/stream](../stream/README.md)). Where it
stands in the whole is in [the gateware note](../README.md).

The builds without the memory have one mode: **8 lanes at 250 MS/s** (stock's 8-channel rate,
decided as the first bench target in #208), in plain blocks: 250 MB/s of samples, 256 MB/s in
blocks, within the link's 480 MB/s at 120 MHz. The two with the memory take the mode from the
start ("The modes"). No packer and no trigger.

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
  until a start duty 384, sign 0, right for 3.3 V logic). Its other bits are not read: **the four
  PWM outputs are held low** and nothing switches them on. Word 0 (rate and channels) and the
  trigger words are not read: the build fixes the rate and the lanes. A stop works as in the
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
(`rtl/fast_modes.v`): its width in bits 25:24, for 4 lanes the sample times a sample holds in bits
27:26, and the nanoseconds a sample takes in bits 23:0, read only where a width has two modes.
Every mode is a `fast_lanes` of its own, fixed by parameter; only the one asked for samples, and
the lanes are chosen once for all of them (the 16 of the start's lane map, and the 32 inputs as
they are). Until a start, 8 lanes.

| Mode | Channels | Rate | Start's word 0 | Blocks | Raw | |
|---|---|---|---|---|---|---|
| 0 | 8 | 250 MS/s | `0x0200_0000` | 8 lanes | 250 MB/s | stock |
| 1 | 16 | 125 MS/s | `0x0100_0000` | 16 lanes | 250 MB/s | stock |
| 2 | 32 | 62.5 MS/s | `0` (or 16 ns) | 32 lanes | 250 MB/s | stock is 50 |
| 3 | 4 | 500 MS/s | `0x0300_0000` | 4 lanes | 250 MB/s | stock |
| 4 | 2 | 1 GS/s | `0x0700_0000` | 4 lanes, 2 times of 2 channels | 250 MB/s | stock |
| 5 | 1 | 1 GS/s | `0x0B00_0000` | 4 lanes, 4 times of 1 channel | 125 MB/s | stock |
| 6 | 4 | 1 GS/s | `0x0300_0001` | 4 lanes | 500 MB/s | more than USB |
| 7 | 32 | 125 MS/s | `0x0000_0008` | 32 lanes | 500 MB/s | more than USB |

**1 and 2 channels are folded** ([packed-stream.md](../../devices/fnirsi-dla/docs/packed-stream.md),
"One and two channels"): there is no width under 4 lanes, so a 4-lane sample holds 2 sample
times of the 2 channels or 4 of the 1, the earliest lowest, which is what `fast_lanes` makes of
2 lanes or 1 at 16 or 32 samples a word. Blocks are 4-lane blocks in every respect; the start
says the fold, and the host reads them unfolded. With lanes unused instead, 1 GS/s would be
512 MB/s and never without drops. 32 channels at 100 MS/s is not a power-of-two divide of 1 GS/s
and is not here; 125 MS/s is (mode 7), and like 4 channels at 1 GS/s it is more than the core's
way to the link takes (about 320 MB/s in the simulation) and more than USB: it drops whole
blocks, said, from the start, and is here to show what those modes need (#208's packer).

The builds without the memory (`MODES = 0`) are as before: `LANES` and `DIVIDE` by parameter,
8 at 4 built.

### The report

The builds with the modes answer a describe frame with their report
([packed-stream.md](../../devices/fnirsi-dla/docs/packed-stream.md), "The design reports
itself"; `stream_core.v`, `REPORT = 1`), at the next credit, before any block; that credit begins
no sampling. The words are the protocol crate's (`design::fast`), written into
[`rtl/fast_report.v`](rtl/fast_report.v) by
`cargo run -p logica-fnirsi-dla-protocol --example design_report verilog` (`check.sh` fails when
the file is not what it writes): name `fast` or `fast pattern`, version 0.1.0, base 1 GS/s, most
divide 16, 32 inputs of which any may be chosen, the memory present with 512 MiB and calibrated
as `mem_ok` says when asked, and the widths:

| Lanes | Top rate | Flags |
|---|---|---|
| 4 | 500 MS/s (divide 2) | top rate only; folds 2 and 1 channels at 1 GS/s |
| 8 | 250 MS/s (4) | top rate only |
| 16 | 125 MS/s (8) | top rate only |
| 32 | 62.5 MS/s (16) | top rate only |

None needs the memory by the layout's measure (256 MB/s of blocks is within the link's 480), and
it is not that the design cannot run without it: past an uncalibrated memory the blocks go
straight, with the drops of a relay that has 4.6 % to spare. "Top rate only" and "folds" are
the two flags added to the layout for this design (packed-stream.md); without "top rate only"
the driver would offer 8 channels at 100 MS/s and get 250. Modes 6 and 7 (4 channels at 1 GS/s,
32 at 125 MS/s) are not reported: they drop. The driver (`driver/src/design.rs`) offers the four
rates and, for 1 and 2 channels, 1 GS/s folded (it asks for the fold since #231), and takes the 8-lane width for 3 channels at 250 MS/s.

Not tried on a device: the firmware installed (0.2.0) does not pass a describe frame on; the
one that does (#227) is built, not installed.

## Files

| File | What it is |
|---|---|
| [`rtl/fast_top.v`](rtl/fast_top.v), [`rtl/fast_pattern_top.v`](rtl/fast_pattern_top.v) | the two builds: the inputs, the test pattern |
| [`rtl/fast_memory_top.v`](rtl/fast_memory_top.v), [`rtl/fast_pattern_memory_top.v`](rtl/fast_pattern_memory_top.v) | the same with the DDR3 in the path |
| [`rtl/fast_design.v`](rtl/fast_design.v) | the design: clocks, inputs, lanes, FIFO, blocks, the stream core, the threshold |
| [`rtl/fast_clocks.v`](rtl/fast_clocks.v) | the 500 MHz I/O clocks and the 125 MHz word clock, and their start |
| [`rtl/fast_inputs.v`](rtl/fast_inputs.v) | the 32 deserialisers |
| [`rtl/fast_lanes.v`](rtl/fast_lanes.v) | lane map, rate, words; the test pattern |
| [`rtl/fast_modes.v`](rtl/fast_modes.v) | the modes in one build: a `fast_lanes` for each, the one the start asks for |
| [`rtl/word_fifo.v`](rtl/word_fifo.v) | the FIFO from the word clock to the core's, with the count of what it drops |
| [`rtl/plain_blocks.v`](rtl/plain_blocks.v) | plain blocks from the FIFO's words, into the core |
| [`sim/fast_tb.v`](sim/fast_tb.v), [`sim/fast_inputs_tb.v`](sim/fast_inputs_tb.v), [`sim/fast_models.v`](sim/fast_models.v), [`sim/check.sh`](sim/check.sh) | the check, and our stand-ins for the suite's clock and I/O primitives |
| [`sim/memory_stand_in.v`](sim/memory_stand_in.v) | the memory for the simulator: the controller on our model of the DDR3, without the PHY |
| [`constraints/fast.fdc`](constraints/fast.fdc), [`constraints/fast_memory.fdc`](constraints/fast_memory.fdc) | the inputs design's pins without the second pins, and the clocks; the same with the memory's pins and clocks |
| [`build.tcl`](build.tcl), [`build_pattern.tcl`](build_pattern.tcl), [`build_memory.tcl`](build_memory.tcl), [`build_pattern_memory.tcl`](build_pattern_memory.tcl) | the four builds in Pango Design Suite |
| [`PROVENANCE.md`](PROVENANCE.md) | what was looked at |

## Checking it in a simulator

```text
bash gateware/fast/sim/check.sh
```

It needs Icarus Verilog and cargo, and runs in a few seconds. The testbench runs the whole
design on its real clocks (500, 125, 100 and the MCU's 120 MHz), the primitives replaced by
stand-ins of our own, against the MCU's block as the stream design's testbench models it. Every
frame is checked as the block checks it, and every block as the layout says: mark, version,
plain 8 channels, the number, the first index where the last block ended (or further on with
flag bit 4), the count of words and samples, unused words 0, the CRC-32, the last block.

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

## Building it

```text
mkdir gateware\fast\build
pds_shell.exe -file gateware/fast/build.tcl -work_dir gateware/fast/build
```

`build_pattern.tcl` builds `fast_pattern_top` the same way, `build_memory.tcl` and
`build_pattern_memory.tcl` the two with the memory. The archive for the build server needs
`gateware/fast`, `stream`, `send`, `hear` and `packer`, and `memory` for the last two.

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


## Not done

- A signal on the inputs (the Nucleo or the loopback of PWM0 to PWM3, with the maintainer), the
  skew between inputs and banks (an `IODELAY` sweep), and the input network at 1 Gb/s.
- A faster relay (#208): with the memory nothing is dropped as long as the relay passes more than
  256 MB/s on average, and it has 4.6 % to spare. The memory holds two seconds of a host that
  takes nothing; longer gaps drop whole blocks, said.
- A stream that starts while the memory still holds a stopped capture's blocks waits for them to
  be thrown away (the first piece came after 102 to 354 ms when the memory had been full).
- The design's report ("describe", #208 step 1): it does not yet say its modes or that it
  folds 1 and 2 channels; the host has to know the build. The builds without the memory fix
  8 channels at 250 MS/s.
- 4 channels at 1 GS/s and 32 at 125 MS/s (500 MB/s) without drops: they need the packer at
  several samples a clock (#208 step 8), as does any capture faster than 268 MB/s of samples.
  Folded 1 and 2 channels are not packed either: the packer would see 4 lanes.
- The trigger and the window at several samples a clock (#208 step 7).
- A mark's count is 32 bits of words: a stall of more than 2^32 - 1 words (about 69 s at
  250 MS/s) in one stretch would say too few.
