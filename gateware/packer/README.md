# packer

**Simulated, and placed and routed for its size and speed. This is a part, not a design to
load: it has no pins, no bitstream is made of it, and it takes one sample in a clock cycle,
which is not enough for the analyser's top rates.**

`packed_encoder` turns a row of samples into the blocks of Logica's packed sample stream
([packed-stream.md](../../devices/fnirsi-dla/docs/packed-stream.md)): compressed where the
signal stands still, each block with its number, the index of its first sample and a CRC-32.
It is the first part of the capture path of our own design
([what the finished design must do](../README.md#what-the-finished-design-must-do)).

## What it does

- It takes one sample of 8, 16 or 32 channels (`WIDTH`) in a cycle, when `in_valid` and
  `in_ready` are high.
- For each block it fills two buffers at once, the samples as they are and the same samples as
  runs, and sends the runs when they fit. That is the choice the reference encoder makes
  (`devices/fnirsi-dla/protocol`, `packed::Encoder`); the two give the same words.
- There are two pairs of buffers: one block is sent, word by word on `out_word`, while the
  next is filled. `in_ready` goes low only when the sample offered would end the block in
  work while the one before is still being sent. A block is 256 words and can hold as few as
  250 samples (32 channels, changing at every sample), so whoever takes the words must take
  them a little faster than samples come, or the samples have to wait. Until 2026-12-16 it
  went low whenever the plain buffer was one sample from full or the runs had no room for a
  new run, whatever the sample: at a sample in every cycle that cost 8 cycles in every block
  of runs (a block takes 256 cycles to send, and the plain buffer is full after 250), 0.2 %
  of the samples at 100 MS/s. Fed square waves in every cycle with the words always taken,
  it now waits in none of 2,000,000 cycles; it waited in 3,984 before.
- **Two words in a cycle, with `DOUBLE`** (2026-12-17): `out_word` is then 64 bits, the
  earlier word in the low half, and a block goes out in 128 cycles. A block of 32 channels
  that change at every sample holds 250 of them in 256 words, so with one word in a cycle
  the samples outrun the words by 2.4 % wherever every sample differs, which a signal of
  half the sampling rate on any one input does. Each buffer is kept as two memories, the
  even words and the odd ones, so that one read gives both; the CRC takes both words in the
  cycle, and the last pair is the trailer and the checksum over everything before it, the
  trailer included. The stream design uses it where the blocks go through the memory, whose
  words are 128 bits; without the memory the link takes a word at a time anyway.
- `finish` sends what is in work as the capture's last block. `drop` with `drop_count` says
  that samples were not taken; the next block carries the mark and starts that much later.
  That is how a full memory is to be reported, instead of wrong samples. `flush` sends what
  is in work now if it holds a sample, and goes on (`Encoder::flush` in the reference): for
  lines that stand still, whose one run would keep a block from ending for minutes. `skip`
  with `drop_count` says that the capture begins that much later, as a trigger's window does
  (no mark: those samples are not part of the capture). `trigger` sends what is in work, and
  the next block, which starts with the trigger's sample, carries flag bit 5.
- A command is taken when `cmd_ready` is high. It is low while a block is being sent, and
  for one cycle after a block went or samples were dropped: the index of the next block's
  first sample is summed in that cycle, not in the one that decides that a block goes.
- **A flush is taken with a sample** (2026-12-17): offered together, what is in work goes
  and the sample starts the next block, in one cycle; the other commands still take a cycle
  of their own. Before, every flush took the cycle of a sample, and at a sample in every
  cycle the samples never caught up again: lines standing still at 100 MS/s, flushed every
  1.3 ms, dropped 61,470 samples in 86 s, which is one for each of the 65,536 flushes less the
  4,096 the window before the packer holds.
- A sample is offered alone or with a flush, and a flush without the other commands; the
  packer does not check this (the stream design's window and core keep to it), so that
  neither `in_ready` nor the taking of a sample waits on the logic that makes the commands:
  the window's trigger compare and the core's end of a capture were too long a way at
  100 MHz once a flush could take a sample. For the same reason the count of a block's
  samples is only as wide as a block can need (`SAMPLE_BITS`, 40 bits at 32 channels) instead
  of 64: its carry comes after that decision.

## Files

| File | What it is |
|---|---|
| [`rtl/packed_encoder.v`](rtl/packed_encoder.v) | the encoder, in Verilog |
| [`sim/packed_encoder_tb.v`](sim/packed_encoder_tb.v) | the check against the reference, in a simulator |
| [`sim/check.sh`](sim/check.sh) | runs that check for 8, 16 and 32 channels, a word and two words in a cycle |
| [`fit/packer_fit_top.v`](fit/packer_fit_top.v) | the encoder between three pins, for the suite to place and time |
| [`fit/packer_fit.fdc`](fit/packer_fit.fdc) | the clock asked for and those three pins |
| [`fit/build.tcl`](fit/build.tcl) | the run of the suite, up to the timing report |
| [`PROVENANCE.md`](PROVENANCE.md) | what was looked at to write this |

## Checking it in a simulator

With cargo and Icarus Verilog on the path, from the repository's root:

```text
bash gateware/packer/sim/check.sh
```

For each width the reference writes about 520,000 samples and commands and the blocks it
makes of them (`packed_vectors`, an example of the protocol crate): stretches that change at
every sample, now and then, or not at all; dropped samples, also twice in a row and with a
count of 0; a run longer than a token of 16 channels holds; a first block whose last plain
sample is the one that does not fit the runs; three captures and a finish with nothing in
work; flushes; captures that begin later (`skip`, before the first sample and right after a
finish); triggers in the middle of a block, right after one ended and with nothing in work. The testbench feeds them with pauses and takes the words with pauses, and compares
every word.

It passes for all three widths (2026-12-14, Icarus Verilog 12.0): 249, 267 and 611 blocks,
each word as the reference has it (again on 2026-12-15, with the index summed a cycle
later). It fails as it should for nine copies with one thing wrong each: a run too many in a block, a run that does not end at its longest, the checksum
not inverted, a last plain sample that does not fit taken for one that does, the index after
dropped samples, the last word of a short plain block left out, no waiting for the block
being sent, the mark for dropped samples, and a command taken in the cycle in which the
index is summed.

With `DOUBLE` (2026-12-17) it passes for all three widths as well, against the same blocks
(273, 294 and 634 of them from the vectors written that day), and fails for two copies with
one thing wrong each: the checksum taking the pair's words the other way round, and the word
after a block's odd last word of payload not left empty.

The testbench now and then offers a flush together with the sample after it, as the stream
design does, and fails if only one of them is taken: 16 to 22 such pairs in each run, all six
passing; a copy that sends the block but leaves the sample out of the next one fails in all six.

## Building it for its size and speed

A part without pins cannot be placed, and the suite removes logic that reaches no pin. So
`packer_fit_top` feeds everything the encoder takes from a shift register on one pin and
folds everything it gives into one registered bit on another: every timed path starts and
ends in a register. With Pango Design Suite, from the repository's root:

```text
mkdir gateware/packer/build
pds_shell -file gateware/packer/fit/build.tcl -work_dir gateware/packer/build
```

The run ends with the timing report and makes no bitstream. The channels are the default of
`WIDTH` in `fit/packer_fit_top.v`, 32 as committed.

**It fits and is fast enough for one sample in a cycle at 100 MHz** (2026-12-15, Pango Design
Suite 2024.2-SP2 on the maintainer's build server; part PGL22G, speed grade -6, the slow
corner; one run for each width, asked for 100 MHz):

| Channels | Registers | LUTs | Block RAM | Reached |
|---|---|---|---|---|
| 8 | 633 | 797 | 2 of the part's 48 | 125 MHz |
| 16 | 633 | 774 | 2 of 48 | 119 MHz |
| 32 | 664 | 736 | 3 of 48 | 116 MHz |

- **Both buffers become block RAM**, one of 18 kbit each. With 32 channels the runs are
  twice as wide and the suite gives them two of 9 kbit; it can, we take it, because a run
  of 32 channels is two words, so only half of that buffer's addresses are ever used. No
  registers or LUTs hold samples.
- The figures include the wrapper: 114, 122 and 138 of the registers are its own. The
  encoder takes about 2 % of the part's registers and under 5 % of its LUTs.
- "Reached" is what the suite's timing report estimates for a build that was asked for
  100 MHz. The suite stops working on the timing once the request is met.
- **Asked for more, the encoder reaches about 160 MHz.** With 32 channels, a build asked for
  150 MHz reached 157 MHz, and one asked for 200 MHz reached 163 MHz and so missed what it
  was asked for. The other widths were not tried this way.
- It was slower at first: 110 to 113 MHz asked for 100 MHz, and 133 to 135 MHz at most. The
  slowest paths all ended in `first`, the 64-bit index of the block's first sample, which was
  summed in the cycle that decides whether a block goes. Now the sum is made a cycle later,
  from registers, and a command waits that one cycle (`cmd_ready`). That costs about 130
  registers and saves LUTs.
- What is slowest now, asked for 200 MHz: the way from the block RAM's output and from the
  word counter (`idx`) into the CRC of the block being sent, and from the run in work
  (`run_value`) into the block RAM. A design that needs more starts with a register behind
  the block RAM's output.
- The speed grade is the one the open project builds with and has not been read off our
  board ([blink](../blink/README.md#building-it)).

## Not done

- **One sample in a cycle.** The analyser samples at up to 1 GS/s, several samples in each
  cycle of any clock the FPGA can run logic at. An encoder for that takes several samples at
  once and is a different piece of work; this one fixes the behaviour it has to match.
- A run of 8 channels longer than a token holds (2^24 samples) is not in the check: it would
  take the simulator too long. The same logic is checked with 16 channels.
- No inputs and no memory. It runs on an FPGA inside the [stream design](../stream/README.md),
  32 channels wide, with a test pattern for samples and its blocks going to the MCU over
  the link; that is the only width that has run.
