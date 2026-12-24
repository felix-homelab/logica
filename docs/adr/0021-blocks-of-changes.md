# ADR 0021: Blocks of changes in the packed stream

Status: proposed (2026-12-23, issue #250). The reference encoder exists, and a trial encoder for the
chip that met its limits. On 2026-12-24 the maintainer had a reader and a test design built, for testing
only: the reader takes the block only from a design that says it sends it, and no design that is
released does.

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

## Decision (proposed)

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
own in its report** (tag 15, packed-stream.md; changed 2026-12-24). This record first asked for a new
settings version. That is the version of the settings frames, which stay the same, and our firmware
switches the lights and the outputs off only on a design of version 1. A design that is released would
raise the interface number (tag 14) as well, so that an older firmware or host says so before a capture
instead of refusing the blocks; a test design does not.

**Not decided here:** whether the block may be used in a design that is released. Two patents that a
search found are described in section 10 of #250; that question is the maintainer's and is open.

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
  at any seed tried ([gateware/packer](../../gateware/packer/README.md), "Blocks of changes, a trial").
- `.lacap`, the command API, MCP and the command line do not change.
