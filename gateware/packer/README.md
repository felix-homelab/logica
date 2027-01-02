# packer

**Simulated, and placed and routed for its size and speed. This is a part, not a design to
load: it has no pins, no bitstream is made of it. `packed_encoder` takes one sample in a clock
cycle; since 2026-12-20 `word_packer` takes a word of up to 8 samples a clock and runs in the
fast design at 1 GS/s ("At a word a clock").**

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

## At a word a clock

`word_packer` (`rtl/word_packer.v`, 2026-12-20, #208 step 8) packs a capture of the fast design
([gateware/fast](../fast/README.md), "Packed"): whole 32-bit words of K samples (8 of 4 lanes,
4 of 8, 2 of 16, 1 of 32) at up to one a clock of 125 MHz, 500 MB/s, into whole blocks of the
same layout at up to a word a clock. Its reference is `packed::WordEncoder` in the protocol
crate, which decides as `Encoder` does, a word at a time, with what a clock of 8 ns allows
([packed-stream.md](../../devices/fnirsi-dla/docs/packed-stream.md), "A word at a time"): at
most two run tokens a word, whole words in a block, a run too long for a token cut at a word,
and a block sent by time (2^17 clocks, 1.05 ms) so that a quiet capture moves.

- **Runs across and within words**: stage 1 compares each sample with the one before it in the
  word and the first with the last of the word before; stage 2 decides plain, runs or a new
  block from the count of changes and the room left, and works out the at most two tokens; stage
  3 writes them, the even and the odd tokens into two banks of block RAM, so a clock writes
  two.
- **Two slots of a block each**: one is sent while the next fills. The sender writes a block's
  256 words (header, number, first index, payload, count, CRC-32) only once the FIFO behind it
  says it has room for a whole block (`out_room`), so a block once begun is never cut short.
- **No room: words dropped between blocks.** A word that needs a new block while both slots are
  taken is dropped and counted (`lost`), and so is every word after it until a slot is free; the
  next block carries flag bit 4, its first index that many samples further on. Block numbers
  are given as blocks go out, so none is skipped.
- **A word can begin a block: `in_cut`** (2026-12-23, #241 slice G4, for the trigger). The block in
  work goes out before the word, by the way of the flush by time, and the word's block carries flag
  bit 5: its first sample is the one the trigger fired on. With nothing in work no empty block goes
  out. The mark is on whole words: whoever drives it moves the samples so that the trigger's is the
  first of a word (the trigger's gate, slice G5). A cut needs a free slot, as every block's end does:
  two in a row are both taken only if the block before the first has gone out; otherwise the word is
  dropped and said, and its mark goes with it, so that no later sample is called the trigger's. The
  fast design drives it in the first release's build
  ([its trigger](../fast/README.md#the-trigger-in-the-design)) and ties it to 0 in the others.
- `active` rising begins a capture (number and index 0, the width); 16 clocks after it falls,
  the block in work goes out as the last (an empty block of runs if there is none), and `done`
  says nothing of the capture is left.

**Checked** with `bash gateware/packer/sim/check_words.sh` (Icarus Verilog and cargo): for each
width, a bus-like signal (stretches that change at every sample, now and then, or stand still
for 140,000 samples), every sample changing, nothing changing, and a pattern with a period of
37 samples, with words that come with gaps or in every clock, and with stretches without room
behind it; and 16 lanes standing still for 300,000 samples with the real flush of 2^17 clocks
(runs cut at the longest token). `packer_check` (an example of the protocol crate) decodes every
block and compares each sample with the word that went in; with no word dropped the blocks must
be `WordEncoder`'s bit for bit, and every drop must be said. **All 29 runs pass** (2026-12-20,
Icarus Verilog 13, 48 s): the bus with gaps 185 blocks (54 of runs) and 800,000 samples of 4
lanes bit for bit; every sample changing at a word a clock drops a few words in each plain block
(256 words go out for 250 in: 4,264 words of 100,000 at 4 lanes), each drop said.

**Checked with cuts** (2026-12-23) by `bash gateware/packer/sim/check_cut.sh`, which needs Icarus
Verilog only. Every block is decoded and compared with the words that went in, and must be
[`sim/word_encoder_model.v`](sim/word_encoder_model.v)'s bit for bit, also where words are dropped:
the model is told which. A cut after every number of words from 1 to 270, at every width, on a
signal that changes at every sample, now and then, and as a bus; with the trigger's sample at each
of the K places of a clock's samples (the signal moved by 1 to K - 1 samples, as the trigger's gate
will move it); cuts on every word, a block's time apart and in every clock; at and beside the flush;
after exactly 250 words, plain and runs, at a word a clock; on a word of three changes; with nothing
in work. **All 76 runs pass, and ten copies with one fault each fail** (sims 184 and 183 on the build
server, and on the Mac with Icarus Verilog 13). `check_words.sh`'s 29 runs without a cut pass as before. Since `packed::WordEncoder::cut` (#241, P2)
`check_words.sh` also has 16 runs with cuts against the protocol crate. Without
a cut the packer gives what it gave before, clock for clock: 51 runs beside the packer of build 165
(sim 179; that comparison is not in the repository, as it needs the old file).

**The shorter paths** (2026-12-23, #241 slice G4). The word clock's worst paths were the packer's:
from the width register into the decision (13 levels at first, 10 in build 165), and from the
sender's word counter into the word it puts together (9 levels, 166). Four changes, none of which
moves a word by a clock:

- What the later stages need of the width is decoded into registers once.
- Whether the run is too long, and whether 1, 2 or 3 more tokens fit, are registers, worked out for
  the next word while this one is decided.
- What depends on whether the word begins a block is worked out for both cases beforehand.
- What the sender's next word is, is decided a clock before the word is put together.

**Built** in the fast design (Pango Design Suite 2024.2-SP2): the word clock had +0.541 ns at
125 MHz in build 135 and +0.609 ns in 136, both worst in the packer; since the shorter paths
+1.239 ns in 175 and +1.300 ns in 176 (148 and 149 MHz reached). Its LUTs are in the
[fast design's figures](../fast/README.md).

## Blocks of changes

`changes_packer` (`rtl/changes_packer.v`, 2026-12-23, #250 slice B4) is `word_packer` with blocks of
changes in place of blocks of runs
([packed-stream.md](../../devices/fnirsi-dla/docs/packed-stream.md), "Blocks of changes";
[ADR 0021](../../docs/adr/0021-blocks-of-changes.md)). It began as a trial of what the encoder costs
on the chip. Two of the fast design's builds have it: one that sends
[blocks of changes](../fast/README.md#blocks-of-changes) wherever they save something, and one that
does so [when needed](../fast/README.md#changes-when-needed). None is released yet.

It has `word_packer`'s ports, slots, drops, cut, flush and end of a capture, and one input more,
`fold`: with 1 or 2 channels in 4 lanes the samples compared are 1 or 2 bits apart. Its reference is
`packed::ChangesEncoder` in the protocol crate. What makes it fit in a clock of 8 ns:

- **Whether a word fits is known before it comes.** The format takes a change while fewer than 1,984
  of the payload's groups of 4 bits are used, whatever the change needs. So the test is a few bits of
  a register, and the only sum in the loop is that of the groups used.
- **The gap is counted in the form it is written in**, a class and the count within it, so nothing is
  subtracted.
- **A word writes at most 12 groups in a clock.** The most a change takes is 16 (a gap of 5, what
  changed, a mask of 2 and 8 groups), but a gap of 12 words or more means that the word before had
  nothing to write, so the gap goes a clock ahead.
- **The groups go to their places by four levels of 2-to-1 switches**, moving 1, 2, 4 and 8 places,
  the lowest bit first. In that order no two groups ever want the same way (every mask at every place
  was tried).

**Checked** with `bash gateware/packer/sim/check_changes.sh` (Icarus Verilog and cargo) for 4, 8, 16
and 32 channels and the folds of 2 and 1. The words of `changes_vectors` (an example of the protocol
crate, about 200,000 words a run, 31 captures, most words in consecutive clocks, with cuts) give the
reference's blocks bit for bit, about 850 a run, at a flush of 2^12 clocks, and at the real 2^17 for 8
and 2 channels. With a FIFO that has no room for stretches a quarter of the words are dropped; the
reference is told which (`changes_check`), and again every block is the same bit for bit. **All 14
runs pass and all 18 copies with one fault each fail** (2026-12-23, Icarus Verilog 13).

**Plain while the link keeps up** (2026-12-26, #250). `in_easy` says with a word that the link to the
computer keeps up. A block takes over what its first word says, and goes out plain from
`easy_from` times 128 groups of 4 bits in its first 250 words instead of from 1,920. The test is so
one of 4 bits; at 15, which is 1,920, `in_easy` does nothing.
The reference has the same rule (`ChangesEncoder::plain_when_easy` and `link_keeps_up`).
`check_changes.sh` runs it with limits of 128 to 1,920 on words that say in stretches of random length
that the link keeps up, also without room behind it: **all 26 runs pass and all 23 copies with one
fault each fail** (2026-12-26, on the build server, 306 to 308; five of the faults are in this rule. The
runs with a limit and those five were repeated once the limit had become an input, 324).

Inside the fast design the first block then came with unknown bits (2026-12-24). The registers that lead
the groups to their places had no value at the simulation's start, and the words being filled kept
that until a block ended; here a plain block ends first and hid it. They have one now. On the chip a
register starts at 0, so the trial builds below were not wrong.

**Built** for its size and speed, never as a bitstream (Pango Design Suite 2024.2-SP2; the word clock is
125 MHz). In the release rows `changes_packer` takes the place of `word_packer` in a copy of the fast
design, in the same archive but for that instance:

| Build | LUTs, runs | LUTs, changes | Word clock, runs | Word clock, changes |
|---|---|---|---|---|
| alone between three pins (208, 209) | 1,466 | 1,498 (+32) | +1.432 ns | +1.350 ns |
| `fast_release_top` (199, 200) | 6,597 | 6,599 (+2) | +1.239 ns | +1.533 ns |
| the same with the cut driven, by a stand-in (205, 206) | 6,553 | 6,602 (+49) | +1.062 ns | +1.618 ns |
| `fast_release_pattern_top` (201, 202) | 6,089 | 6,185 (+96) | +1.300 ns | +1.069 ns |

**The trial's gate is met**: at most 300 LUTs over the runs and at least +0.5 ns. It takes about 440
registers more, and at most one block RAM more (none in the release build, 199 and 200).
In the pattern build the word clock's worst path is not in the packer but in the sample divider. The
whole of each design met its timing.

With four seeds each of `fast_release_top` the worst clock of the whole design has +0.54 to +1.01 ns
with changes (207) and +0.82 to +1.14 ns with runs (210); the server gives each clock only for the
best seed (word clock +1.413 and +1.239 ns), so at the lowest seed the word clock is known to have
+0.535 ns or more.

## 128 bits a clock

`wide_packer` (`rtl/wide_packer.v`, 2027-01-02, #525 slice 1) is `changes_packer` with four slots in
place of two and a sender that puts out a block 128 bits at a time on a clock of its own, the memory's
100 MHz. **The fast design's builds for both models have it** since slice 2
([gateware/fast](../fast/README.md#the-wide-path)); it has run on no device. It is there because the
other path from the packer into the memory passes 400 MB/s, and a signal that does not pack needs 512
at the doubled rates (#513).

- **The blocks are the same.** `changes_blocks` decides and writes them; it is `changes_packer` without
  its RAMs and its sender, and nothing but the number of slots is changed. The two stand side by side
  so that the designs without the wide path build from unchanged sources. Built from shared parts, the release's
  design was placed differently: another bitstream (483 beside 482), and a block RAM more. A change to
  one of the two is a change to both, and the same check runs both.
- **The slots cross the clocks.** The packer fills one while the sender reads another. Each has a toggle
  in each clock, filled and sent, seen by the other side through two registers.
- **A block is 64 rows of four words**, in about 66 clocks: the header, the payload, and a last row with
  word 254 and the checksum. What each slot holds is in eight block RAMs of 32 bits, a pair for each
  place in a row: the words as they came and as changes.
- **The checksum in two steps.** It is linear, so what a row's 128 bits add is worked out a clock ahead,
  and only the checksum so far, 32 bits, runs in a loop. The words are taken one place late, so that the
  last row's sum is over exactly the words before the checksum.
- **No room:** rows wait in a queue of 16 (`out_ready`), then the slots fill, then words are dropped
  between whole blocks and said, as in `changes_packer`.
- **A restart** (`restart`) drops what is left of a capture, also in the middle of a block. `done` on the
  packer's clock and `out_idle` on the sender's say together that nothing of it is left. The next
  capture's blocks begin at number 0.

**Checked** (2027-01-02, Icarus Verilog 13):

- `bash gateware/packer/sim/check_changes.sh wide`: the runs of `changes_packer` for 4, 8, 16 and 32
  channels and both folds, with cuts, flushes and drops, and six more with a restart at a random place
  before each capture. **All 32 runs pass and all 38 copies with one fault each fail**, 15 of them with a
  fault in what is new here: a wrong step of the checksum, rows or words swapped, a slot freed as its
  block begins, a queue that runs over, a restart that leaves something behind.
- `bash gateware/packer/sim/check_rate.sh`: noise in every clock for 5 ms, through the memory's
  controller on a model of 2 MB, read again at 310 MB/s. **None of 625,000 words is lost
  at 4, 8, 16 or 32 channels**, with 511.8 MB/s into the memory. The path of 32 bits, as the check's
  counterpart, passes 398.3 MB/s and loses 20.4 %. The model has to hold what is not read, 1 MB here.
  With one of 32 KB, as an earlier simulation had, the memory is full at once and the reader sets the
  pace.

**Built** for its size and speed between four pins (`fit/build_wide.tcl`, build 485, Pango Design Suite
2024.2-SP2, one seed): 1,953 LUTs as mapped, 2,460 registers and 5.5 block RAMs, with +1.88 ns at
125 MHz and +1.90 ns at 100 MHz. The packer, FIFO and gathering of the other path take 1,538, 1,815 and 8 the same way
(473), so the path costs **415 LUTs more** and 2.5 block RAMs less. #525 expected about 430 in the
whole design; what it came to there is in [gateware/fast](../fast/README.md#building-it).

Not done: a device (#525, slice 3).

## Files

| File | What it is |
|---|---|
| [`rtl/packed_encoder.v`](rtl/packed_encoder.v) | the encoder, in Verilog |
| [`rtl/word_packer.v`](rtl/word_packer.v) | the packer at a word of K samples a clock, for the fast design |
| [`sim/word_packer_tb.v`](sim/word_packer_tb.v), [`sim/check_words.sh`](sim/check_words.sh) | its check against `packed::WordEncoder`, for every width |
| [`sim/check_cut.sh`](sim/check_cut.sh), [`sim/word_encoder_model.v`](sim/word_encoder_model.v) | its check with words that begin a block, against a model in Verilog; needs no cargo |
| [`rtl/changes_packer.v`](rtl/changes_packer.v) | the packer with blocks of changes |
| [`sim/changes_packer_tb.v`](sim/changes_packer_tb.v), [`sim/check_changes.sh`](sim/check_changes.sh) | its check against `packed::ChangesEncoder`, and its faulty copies; with `wide` those of `wide_packer` |
| [`rtl/wide_packer.v`](rtl/wide_packer.v), [`rtl/changes_blocks.v`](rtl/changes_blocks.v), [`rtl/wide_sender.v`](rtl/wide_sender.v) | the packer that sends 128 bits a clock: its slots, what makes the blocks, and its sender |
| [`sim/check_rate.sh`](sim/check_rate.sh), [`sim/wide_rate_tb.v`](sim/wide_rate_tb.v) | noise through it into the memory's controller, read at 310 MB/s; needs no cargo |
| [`sim/packed_encoder_tb.v`](sim/packed_encoder_tb.v) | the check against the reference, in a simulator |
| [`sim/check.sh`](sim/check.sh) | runs that check for 8, 16 and 32 channels, a word and two words in a cycle |
| [`fit/packer_fit_top.v`](fit/packer_fit_top.v) | the encoder between three pins, for the suite to place and time |
| [`fit/packer_fit.fdc`](fit/packer_fit.fdc) | the clock asked for and those three pins |
| [`fit/build.tcl`](fit/build.tcl) | the run of the suite, up to the timing report |
| [`fit/words_fit_top.v`](fit/words_fit_top.v), [`fit/words_fit.fdc`](fit/words_fit.fdc) | `word_packer` or `changes_packer` between three pins, at 125 MHz |
| [`fit/build_words.tcl`](fit/build_words.tcl), [`fit/build_changes.tcl`](fit/build_changes.tcl) | the run of the suite for each of the two |
| [`fit/wide_fit_top.v`](fit/wide_fit_top.v), [`fit/wide_fit.fdc`](fit/wide_fit.fdc), [`fit/build_wide.tcl`](fit/build_wide.tcl) | `wide_packer` between four pins, at 125 and 100 MHz |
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

- **One sample in a cycle** (`packed_encoder`). The fast design's `word_packer` takes several
  at once; the two are separate pieces, each with its reference.
- `word_packer` begins a block at a trigger's word (`in_cut`). A block that begins in the middle of a
  word is not provided for, and there is no skip: the fast design moves the samples instead.
- `changes_packer` has run on a device only inside the [fast design](../fast/README.md) ("On the bench:
  changes, and changes when needed").
- A run of 8 channels longer than a token holds (2^24 samples) is not in the check: it would
  take the simulator too long. The same logic is checked with 16 channels.
- No inputs and no memory. It runs on an FPGA inside the [stream design](../stream/README.md),
  32 channels wide, with a test pattern for samples and its blocks going to the MCU over
  the link; that is the only width that has run.
