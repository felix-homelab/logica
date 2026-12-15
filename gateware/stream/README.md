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

- **Samples.** A sample every `DIVIDE` clocks of the board's 50 MHz (50 by default: 1 MS/s;
  2 gives 25 MS/s), 32 channels wide, from the first credit on. Sample n is
  `n[10] ? n[31:0] : {n[31:10], 10'd0}`: 1,024 samples that change at every sample, then
  1,024 that do not, so the packer makes plain blocks and blocks of runs in turn. The same
  function is `packed::stream_pattern` in `devices/fnirsi-dla/protocol`, which is what the
  host checks against.
- **Drops what cannot be taken, and says so.** When the packer cannot take a sample (both of
  its buffers full while the link waits), the sample is counted as dropped. The packer is
  told how many before it takes the next one, and the next block says where samples are
  missing and how many. That is how the stream is meant to report a full memory or a slow
  reader instead of passing on wrong samples.
- **Two buffers of a block each** between the packer and the link: one is filled while the
  other goes out. A block goes out when the MCU has given a credit and a buffer is full.
- **The link** is the send design's: a 25 MHz clock of its own, a header whose 26 free bits
  hold the count of frames sent, 256 payload words (one block), the CRC-32.
- **The light**: blue, on and off about every 0.7 s, while the design is loaded; green for
  about 0.3 s after a frame went out; red for as long after samples were dropped. The PWM
  outputs are held low.
- `PROBE` = 1 puts the design's state on the 32 data lines between frames instead of letting
  them go, for `dla_fw hspi lines` (the bits are in `stream_top.v`, at `probe`). The MCU only
  reads those lines, so nothing fights. It found the fault below; it is 0 by default.

## Files

| File | What it is |
|---|---|
| [`rtl/stream_top.v`](rtl/stream_top.v) | the design: the samples, the drops, the two buffers, the light |
| [`../send/rtl/hspi_sender.v`](../send/rtl/hspi_sender.v) | the sender, taken from the send design |
| [`../packer/rtl/packed_encoder.v`](../packer/rtl/packed_encoder.v) | the packer, 32 channels wide |
| [`constraints/stream.fdc`](constraints/stream.fdc) | the pins and the clock, as the send design's |
| [`sim/stream_tb.v`](sim/stream_tb.v) | the simulation, with a model of the MCU's block |
| [`sim/check.sh`](sim/check.sh) | runs it and hands the blocks to the reference decoder |
| [`build.tcl`](build.tcl) | the build with Pango Design Suite |
| [`PROVENANCE.md`](PROVENANCE.md) | what was looked at to write this |

## Checking it in a simulator

```text
bash gateware/stream/sim/check.sh
```

It needs cargo and Icarus Verilog. The testbench asks for frames faster than blocks fill, then
one at a time with long pauses, so that samples are dropped, then fast again. It checks each
frame as the MCU's block would (header, number, count, CRC) and writes the blocks to a file;
`stream_check` (an example of the protocol crate) then decodes them with the reference decoder
and checks that every block is good and in order and every sample is the pattern's. It runs
three times: a sample every 3 clocks, and every 2 clocks with the first credit at an even and
at an odd clock (see the fault below). Nine copies of the design with one thing wrong each
(drops not told, told in the wrong clock, samples taken before the drop is told, the buffers
mixed up or written over, the pattern or the index wrong) all fail it.

## Building it

```text
mkdir gateware\stream\build
pds_shell.exe -file gateware/stream/build.tcl -work_dir gateware/stream/build
```

The script takes the sender and the packer from their folders, so the archive for the build
server has to hold `gateware/send` and `gateware/packer` as well.

Built on 2026-12-15 with Pango Design Suite 2024.2-SP2: 891 registers, 1,244 LUTs and 3 block
RAMs of the PGL22G; 7.9 ns to spare of the 20 ns period. `stream_top.bin` (as committed,
1 MS/s) is 763,724 bytes, SHA-256
`42d545dbdb900e2631a2dbb2b1063a010c63daad3037fbc3107d5e0c9a21c146`; with `DIVIDE` 2,
`3233e3f0a47cf820d65a9221fe1445c297e6bc4968cc8f89f39bbf34462e470a`.

## On a device (2026-12-15)

Loaded with `dla_fw load` into the maintainer's DLA-32 Plus, which runs our firmware with the
HSPI receiver ([its results](../../firmware/application/README.md#the-link-to-the-fpga-2026-12-15)).
`dla_fw hspi blocks` switches the block on, takes blocks one frame at a time, reads each from
the MCU's receive buffer and checks it with the reference decoder, then asks for 255 frames at
once and checks one more block after them:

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

- **Every block was right and every sample in it the pattern's.** With the design as
  committed: 25 loads, 693 blocks read one at a time and checked, at 1 MS/s and at
  25 MS/s, plain blocks and blocks of runs. Before the fix below no block that came was
  wrong either.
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

## Not done

- **The inputs.** The samples are made here. Which pin of each input pair to sample, the
  threshold, and sampling faster than one sample in a clock are the next parts.
- **The MCU passing the blocks on over USB 3.** Here the host reads them out of the MCU's
  buffer one at a time over USB 2; at speed the firmware has to hand them on as they come.
- **Starting and stopping.** Sampling starts with the first credit and never stops; the
  packer's `finish` is not used; the frame numbers start at the load, so the MCU's block has
  to be switched on before the first frame (the bench command sets the block's number to
  the design's if it is not).
