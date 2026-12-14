# packer

**Simulated only. This is a part, not a design to load: it has no pins, has never been built
for the FPGA, and takes one sample in a clock cycle, which is not enough for the analyser's
top rates.**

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
  next is filled. `in_ready` goes low only when a block is full while the one before is still
  being sent. A block is 256 words and can hold as few as 250 samples (32 channels, changing
  at every sample), so whoever takes the words must take them a little faster than samples
  come, or the samples have to wait.
- `finish` sends what is in work as the capture's last block. `drop` with `drop_count` says
  that samples were not taken; the next block carries the mark and starts that much later.
  That is how a full memory is to be reported, instead of wrong samples.

## Files

| File | What it is |
|---|---|
| [`rtl/packed_encoder.v`](rtl/packed_encoder.v) | the encoder, in Verilog |
| [`sim/packed_encoder_tb.v`](sim/packed_encoder_tb.v) | the check against the reference, in a simulator |
| [`sim/check.sh`](sim/check.sh) | runs that check for 8, 16 and 32 channels |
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
work. The testbench feeds them with pauses and takes the words with pauses, and compares
every word.

It passes for all three widths (2026-12-14, Icarus Verilog 12.0): 249, 267 and 611 blocks,
each word as the reference has it. It fails as it should for eight copies with one thing
wrong each: a run too many in a block, a run that does not end at its longest, the checksum
not inverted, a last plain sample that does not fit taken for one that does, the index after
dropped samples, the last word of a short plain block left out, no waiting for the block
being sent, and the mark for dropped samples.

## Not done

- **It has not been built.** Whether the suite turns the two buffers into block RAM, what the
  encoder costs and how fast it runs on the PGL22G are not known.
- **One sample in a cycle.** The analyser samples at up to 1 GS/s, several samples in each
  cycle of any clock the FPGA can run logic at. An encoder for that takes several samples at
  once and is a different piece of work; this one fixes the behaviour it has to match.
- A run of 8 channels longer than a token holds (2^24 samples) is not in the check: it would
  take the simulator too long. The same logic is checked with 16 channels.
- Nothing is connected to it: no sampling, no memory, no link to the MCU.
