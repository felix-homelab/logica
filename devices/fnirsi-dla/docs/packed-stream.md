# The packed sample stream of our own gateware

**Nothing produces this stream yet.** This is the layout that Logica's own FPGA design for the
FNIRSI DLA-16/32 Plus is to send its samples in, written down before the design exists so that
the host's decoder and the design's simulation are checked against one definition
(`devices/fnirsi-dla/protocol/src/packed.rs`). Until a design sends it on a device, the layout
may change; the version in each block says which one a block follows.

It serves two of the three things the finished design must do
([gateware/README.md](../../../gateware/README.md#what-the-finished-design-must-do)):
compression, and that nothing is lost without being seen. FNIRSI's own stream has neither.

## A block

The stream is a row of blocks of 256 words of 32 bits, little-endian: 1024 bytes, one USB 3
packet. A lost or damaged packet is therefore one block, and every block can be read without
the ones before it.

| Word | Content |
|---|---|
| 0 | bits 31:16 `0x4C50` ("LP"); bits 15:8 the version, 1; bits 7:0 the flags |
| 1 | the block's number: 0 for a capture's first block, one more for each block |
| 2, 3 | the index of the block's first sample, 64 bits, low word first |
| 4 to 253 | the samples: 250 words |
| 254 | bits 15:0 the words of 4 to 253 that are used; bits 31:16 the number of samples, in a plain block |
| 255 | the CRC-32 (as in zip and Ethernet) of words 0 to 254 as bytes |

Flags: bits 1:0 the channels of a sample (0: 8, 1: 16, 2: 32); bit 2 the samples are runs;
bit 3 this is the capture's last block; bit 4 the analyser dropped samples before this block;
bit 5 the block's first sample is the one the trigger fired on. The other bits are 0. Words
that are not used are 0.

The index of a sample counts from the start of the capture, one for each sample time. A
capture with a trigger holds only a window of that: some samples before the trigger and
everything after. Its first block (number 0) then begins at the window's first sample, not at
0; the samples before it are not part of the capture and are no gap.

## Samples

A block holds its samples in one of two ways.

- **Plain** (bit 2 clear): the samples one after the other, the first in the lowest bits of
  word 4. A block holds 1000 samples of 8 channels, 500 of 16 or 250 of 32; only a capture's
  last block, a block before dropped samples, a block before the trigger's sample and a block
  sent early so that it does not wait (when the lines stand still) may hold fewer.
- **Runs** (bit 2 set): each token is a value and how often it follows itself. With 8
  channels a token is one word, the value in bits 7:0 and the count less one in bits 31:8;
  with 16 channels the value in bits 15:0 and the count less one in bits 31:16; with 32
  channels two words, the value and then the count less one. A run longer than a token holds
  (2^24, 2^16, 2^32 samples) goes on in the next token.

## How the encoder chooses

For every block the encoder fills two buffers at once: the samples as they are, and the same
samples as runs. When the plain buffer is full and the runs for those samples did not fit
into 250 words, it sends the plain block. Otherwise it drops the plain buffer and goes on with
runs until those are full.

- A block of runs never holds fewer samples than a plain one.
- A signal that changes at every sample costs the 6 words of 256 that are not samples:
  2.4 % more than the samples alone, and never more.
- A signal that stands still costs almost nothing: one block of runs holds 16.4 million
  samples of 16 channels (16 ms at 1 GS/s), or 4.2 thousand million of 8.
- The choice needs two buffers of 250 words and no look ahead, which is what makes it
  something an FPGA can do. Whether the PGL22G does it at 1 GS/s, where several samples
  arrive in each clock cycle, is **not shown**; that is for the design and its simulation.

Runs of whole samples are the simplest thing that meets the goal. They do badly on a bus of
which one line toggles fast while the others rest. A later version may pack per line or per
byte; the version field is there for that.

## What the reader checks

- The mark, the version and the checksum. A block that fails is refused, and its samples
  show as a gap before the next good block.
- The block's number against the one before. Missing numbers are lost blocks; the index of
  the next block's first sample says how many samples they held. So a gap is reported with
  its place and its length.
- Bit 4: the analyser itself left samples out, as when its memory was full. The index says
  how many.
- A first sample that does not follow the block before, with no lost block and no bit 4, is
  an error in the stream, not a gap. Block 0 is the exception: it says where the capture
  begins.
- A block whose samples would run past the largest index (2^64 - 1) is refused.
- Bit 5: the trigger's sample is this block's first. A capture has one at most.

## Not decided

- How the stream is asked for and how a capture's settings travel (rate, channels, trigger):
  that belongs to the commands of our firmware.
- Whether the memory of the analyser holds blocks as they are sent, or samples packed in
  another way.
