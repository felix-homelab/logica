# Fast: the inputs at 1 GS/s, 8 channels at 250 MS/s in plain blocks

**Simulated and built (2026-12-19), not yet run on a device. For the bench; nothing here is for
installing.**

The first gateware step of issue #208 (modes up to 1 GS/s). The 32 inputs are deserialised in
the I/O at 1 GS/s, the lanes the start's lane map names are kept at the build's rate, packed into
one 32-bit word at a time on a 125 MHz word clock, and handed to the stream core on its 100 MHz
through a FIFO that counts what does not fit. The core sends plain blocks over the link, one in
each frame, as in every capture design ([gateware/stream](../stream/README.md)). Where it
stands in the whole is in [the gateware note](../README.md).

This build has one mode: **8 lanes at 250 MS/s** (stock's 8-channel rate, decided as the first
bench target in #208), in plain blocks: 250 MB/s of samples, 256 MB/s in blocks, within the
link's 480 MB/s at 120 MHz. No packer, no memory, no trigger.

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
  A word that finds it full is dropped and counted; the next place that comes free takes a mark
  with the count (the word of that clock included). `lost` counts every word dropped.
- **Makes plain blocks** (`rtl/plain_blocks.v`) as the layout says: header, number, the first
  sample's index, the samples, the count of words and samples, the CRC-32, worked out on the
  way and written straight into the core's two link buffers. A mark ends the block in work
  early (the rest 0) and the next block has flag bit 4, its index further on by the dropped
  words' samples: **every drop is said by the design**, where and how many. A stop ends the block
  in work, then an empty block with flag bit 3 goes as the capture's last.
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

### Other modes by parameter

`fast_design` takes `LANES` (4, 8, 16, 32) and `DIVIDE` (a power of two) as long as at most 32
bits come in a word clock (`LANES * 8 / DIVIDE <= 32`): 16 lanes at 8 (125 MS/s), 4 at 2
(500 MS/s), 4 at 1 (1 GS/s), and #208's doubled modes 8 at 2, 16 at 4, 32 at 8. The blocks'
width code and samples per word follow `LANES`. Only 8 at 4 is built and simulated. Modes above
the link's 480 MB/s need the memory, which is not in this design; 2 channels at 1 GS/s would ride
in the 4-lane width (W4, 500 MB/s plain) and so needs it too.

## Files

| File | What it is |
|---|---|
| [`rtl/fast_top.v`](rtl/fast_top.v), [`rtl/fast_pattern_top.v`](rtl/fast_pattern_top.v) | the two builds: the inputs, the test pattern |
| [`rtl/fast_design.v`](rtl/fast_design.v) | the design: clocks, inputs, lanes, FIFO, blocks, the stream core, the threshold |
| [`rtl/fast_clocks.v`](rtl/fast_clocks.v) | the 500 MHz I/O clocks and the 125 MHz word clock, and their start |
| [`rtl/fast_inputs.v`](rtl/fast_inputs.v) | the 32 deserialisers |
| [`rtl/fast_lanes.v`](rtl/fast_lanes.v) | lane map, rate, words; the test pattern |
| [`rtl/word_fifo.v`](rtl/word_fifo.v) | the FIFO from the word clock to the core's, with the count of what it drops |
| [`rtl/plain_blocks.v`](rtl/plain_blocks.v) | plain blocks from the FIFO's words, into the core |
| [`sim/fast_tb.v`](sim/fast_tb.v), [`sim/fast_inputs_tb.v`](sim/fast_inputs_tb.v), [`sim/fast_models.v`](sim/fast_models.v), [`sim/check.sh`](sim/check.sh) | the check, and our stand-ins for the suite's clock and I/O primitives |
| [`constraints/fast.fdc`](constraints/fast.fdc) | the inputs design's pins without the second pins, and the clocks |
| [`build.tcl`](build.tcl), [`build_pattern.tcl`](build_pattern.tcl) | the two builds in Pango Design Suite |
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

## Building it

```text
mkdir gateware\fast\build
pds_shell.exe -file gateware/fast/build.tcl -work_dir gateware/fast/build
```

`build_pattern.tcl` builds `fast_pattern_top` the same way. The archive for the build server
needs `gateware/fast`, `stream`, `send`, `hear` and `packer`.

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

## On the bench (next)

Not done yet. The test pattern needs nothing new in the firmware or in `dla_fw`:

```text
dla_fw load target/pds-build/106/fast_pattern_top.bin
dla_fw usb3 stay
dla_fw usb3 relay 262144 8 channels 8
```

`channels 8` makes the checker expect 8 channels; without a rate the start carries 0, which this
design ignores anyway. 256 MB/s of blocks is above what the relay passed on in earlier runs (197
to 245 MB/s, `firmware/usb3-research.md`), so drops said by the design are expected there and
are counted apart from blocks lost or wrong. The inputs build (`fast_top`) has its own start,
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

## Not done

- The bench, above; the skew between inputs and banks (an `IODELAY` sweep), and the input
  network at 1 Gb/s.
- The design's report ("describe", #208 step 1) and the start's rate and channels: the build
  fixes them.
- The trigger and the window at several samples a clock (#208 step 7), the packer's runs at K
  samples a clock (step 8), the memory in the path for the modes above the link's rate.
- A mark's count is 32 bits of words: a stall of more than 2^32 - 1 words (about 69 s at
  250 MS/s) in one stretch would say too few.
