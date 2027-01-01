# ADR 0021: Blocks of changes in the packed stream

Status: accepted (2026-12-26, issue #250). The maintainer decided that blocks of changes may be used in a
design that is released, and that the design for that is the one which sends them only when needed
(below). The bench ran it on 2026-12-27, beside one that always sends changes, as the reference: every
sample and edge right and nothing dropped at the release's rates. The release waits for a long run
and for a test with the app's window.

## Context

Our gateware sends its samples in blocks of 1,024 bytes, plain or as runs: a value and how often it
follows itself ([packed-stream.md](../../devices/fnirsi-dla/docs/packed-stream.md)). The link carries
about 268 MB/s through the relay, about 235 on a busy computer. Issue #250 simulated what runs cost:

- A run token has 16 to 32 bits for its count, where a busy signal needs 1 to 6, and at 32 channels it
  repeats all 32 levels for a change of one line. An isolated change costs 33 to 74 bits for 2 to 3
  bits of information (SPI at 10 MHz).
- A word of samples may hold at most two changes. On 4 and 8 channels signals such as SPI break that
  when their lines change a few nanoseconds apart, and the block goes out plain: 229 MB/s where 38
  would do.
- At stock's top rates SPI at 25 and 50 MHz, JTAG at 50 MHz, QSPI, SDIO and several buses at once are
  above 235 MB/s with runs.

## Decision

**A second kind of packed block, "changes", marked by flag bit 6 of version 1.** It holds the first
word of samples as it is and then only the words in which something changed: how many words lie
between, which groups of 4 bits of the word changed against the sample before, and those bits. The
layout, bit by bit with an example, is in packed-stream.md, "Blocks of changes".

- **Groups of 4 bits, not bits.** Codes are joined at a multiple of 4 bits, which keeps the shifter on
  the chip affordable, and the code does not depend on the number of channels. Only the comparison of
  a sample with the one before does.
- **A block says by itself how to read it.** The distance between the samples compared is in the
  block, so that a folded capture (1 or 2 channels in 4 lanes) compares sample times and the block
  can still be read alone.
- **The plain block stays the fallback**, and is sent as well where changes would save less than 4 %:
  it costs at most 0.4 % more blocks on the signals tried, and the densest blocks are the ones that
  are slowest to read as changes.
- **The encoder's rules are ones a clock of 8 ns can decide**: a block takes a change while the most
  one can take still fits, not while this one fits. Together with the rule above that
  costs 0.1 to 0.8 % more blocks than the model of #250, which looks at each change's length (on
  quiet signals one block at most).
- **Runs are still read**, by every reader, but no longer sent by a design that sends changes. Beside
  changes they never gave a smaller block in the model, except for a folded channel that toggles at
  exactly every sample.

Nothing sends the block before the host reads it. **A design says that it sends it with a field of its
own in its report** (tag 15, packed-stream.md; changed 2026-12-24) **and has interface number 2**
(tag 14; 2026-12-26). This record first asked for a new settings version. That is the version of
the settings frames, which stay the same; a driver from before does not look at it before a capture,
and our firmware switches the lights and the outputs off only on a design of version 1, so a new
one would take away the outputs' guard. The interface number does what was asked for: the firmware
says of a design with another number than its own that the two do not fit, and a Logica from before
says that sentence when the analyser is opened, before any capture. A Logica with the reader
asks the design for its report itself then, takes interface 2, and refuses a later one with the advice to
update. The firmware needs no change. With firmware that cannot say what design it found
(before `CAN_SAY_STATE`), an older Logica refuses each block during the capture instead.

**Changes when needed** (2026-12-26). A plain block costs the computer least to read, and a block of
changes the link. So the design for a release chooses for each block: plain while the link keeps up,
changes when it does not.

- **The measure is the memory.** The link counts as behind once the DDR3 holds 32 MiB of blocks, and
  as keeping up again under 4 MiB. Two levels, so that it does not go back and forth. The state is
  taken with a block's first word.
- **While it keeps up a block goes out plain from 1,024 groups of 4 bits** in its first 250 words, of
  the 2,000 a payload has, so when changes would save less than about half; else from 1,920, as before.
- **Without the memory, and until it is calibrated, the link never counts as keeping up.** The 8 KB
  before the memory fill in 32 us at 250 MB/s, too soon to turn back.
- **The three levels are settled for the release's rates** (2026-12-27): on the bench, going over sooner saved
  no drop and cost up to 1.8 times the processor time. They are parameters of the build, and a start can name
  others for its capture in word 1 (bits 27:14; the design says in its report that it takes them), as
  the bench does. The memory's levels are powers of two, which costs the chip next to nothing.
- **Above 250 MB/s of samples Logica names 1,920, so changes always.** These are the doubled rates, which it
  offers once a design lists them (#372; the designs' sources do since 2027-01-02). Plain blocks come faster there than the design hands them on, so captures
  dropped samples while the memory was nearly empty; with 1,920 none did. The rate decides in the
  driver and not in the design, so the image stays the one that was tested.
- A build that always sends changes where they save something stays beside it, as the bench's reference.

Any reader of blocks of changes reads both; the choice is in no field and needs none.

In a model of the memory and the link (six signals from an idle bus to noise at every top rate of the
stock analyser and at twice that, 100 to 300 MB/s of USB, stalls of 0 to 500 ms a second, 648 cases
of 2 s), none of ten settings with two levels dropped samples in a case where always sending changes did
not: what is held more is at most the upper level. The bytes are measured in the model's blocks, the
processor time is an estimate from the reader's measured cost per MB:

| Plain from | Upper, lower level | Stock's rates: MB/s more, processor s/s (mean, worst case) | Twice stock's: the same |
|---|---|---|---|
| 256 | 32, 16 MiB | +48, -0.08 (+0.22) | +48, +0.03 (+0.34) |
| 512 | 1, 0.5 MiB | +34, -0.08 (+0.14) | +14, -0.01 (+0.12) |
| 512 | 32, 4 MiB | +38, -0.09 (+0.14) | +17, -0.01 (+0.13) |
| 512 | 128, 16 MiB | +46, -0.12 (+0.14) | +24, -0.01 (+0.16) |
| **1,024** | **32, 16 MiB** | **+11, -0.09 (0.00)** | **0, 0.00 (0.00)** |
| 512, whatever the memory holds | none | +63, -0.16 (+0.14) | +54, -0.06 (+0.29), drops in 28 of 288 cases where changes have none |

The lower level hardly matters: with 512 an eighth of the upper one instead of half cost the same and
turned back less often, so the design has 4 MiB. 1,024 has nearly all of the saving for a third of the bytes, and no case in which it costs more.
That matters because a loaded computer has little room at 250 MB/s. That is not in the model; on the
bench none of 168 captures beside ten busy loops dropped samples, plain or as changes.

## Alternatives

- **Four changes a word in today's format** (option A of #250). Rejected by the maintainer on
  2026-12-23: it helps only on 4 and 8 channels, and only when lines change within the same few
  nanoseconds.
- **Shorter run tokens** (16 bits with an escape): about twice the bytes of changes for similar work.
- **Codes of any bit length** (Rice, Huffman, tANS): 0 to 26 % fewer bits, for 600 to 2,000 more LUTs
  [estimate], because up to 12 codes a clock are joined at any bit.
- **A stream for each line, with prediction of clocks:** the densest by far, at 2,000 to 3,000 LUTs
  [estimate] and with 32 encoders whose queues end in one block.
- **A dictionary of the last 16 changes:** 5 to 40 % fewer bytes on signals that already fit, for 400
  to 500 LUTs [estimate]. It could be added under another flag.
- **LZ4 and the like:** about 10,900 LUTs in a published design; it does not fit.

## Consequences

- About a third of the bytes of runs on 4 to 16 channels and down to a seventh on 32, so that most
  signals fit the link at twice stock's rates too [simulated, #250]. Noise costs what it does now.
- The host has to be updated before the design, and has two codes to read for good. The decoder needs
  its own fuzz targets, and its speed on dense buses is a gate of its own (#250, slice B6).
- The encoder on the chip takes the place of the runs. The trial stops if it needs more than 300 LUTs
  over them or leaves less than 0.5 ns on the word clock (#250, slice B4). It needs up to 96 LUTs and
  about 440 registers more in the release builds and leaves 1.0 to 1.6 ns there, no less than 0.5 ns
  at any seed tried ([gateware/packer](../../gateware/packer/README.md), "Blocks of changes").
- With changes when needed the computer reads a mixture of both kinds, and how much depends on how the
  link does. A measurement has to say how many blocks of each kind came: the driver counts them, and
  how often they took turns, from the blocks themselves.
- **A slow computer can stay behind.** If it takes plain blocks as fast as they come but changes more slowly
  than the signal, a pause of more than 0.1 to 0.2 s sends it over to changes and it does not catch up: the
  memory is full after some 10 to 35 s [model]. Seen on the bench with levels of 1 MiB and a program that
  judges every edge, not with the levels as built. Going back to plain sooner does not help, as the memory never empties to
  the lower level; a higher upper level bridges longer pauses. What helps is reading changes faster.
- A firmware package takes a design of interface 1 or 2 (2026-12-27); an older Logica refuses one with 2 and
  says to update.
- `.lacap`, the command API, MCP and the command line do not change.
