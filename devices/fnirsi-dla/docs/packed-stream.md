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

## How long a capture can be

Nothing in the stream counts samples: the start command carries no count, the design runs
until the host stops it, and the index in words 2 and 3 is 64 bits. So on this path the driver
reports no limit of the device (`capture.rs`, `MAX_SAMPLES`): the longest capture is the
capture store's, 2^53 samples less one (2.85 years at 100 MS/s). The stock protocol's five-byte
count (2^40 - 1, 3 h 3 min at 100 MS/s) is the vendor device's field and applies only to the
stock firmware (`PROTOCOL.md`). "Until I stop it" in the window asks for the store's ceiling on
this path and says nothing of a limit.

The counters that are narrower than 64 bits, and what each does at its end:

- The block number (word 1) is 32 bits and wraps from 2^32 - 1 to 0 (4 TiB of blocks). The
  decoder reads it with a wrapping difference, so a lost block before or after the wrap is
  counted as one, and a jump of more than 2^31 blocks is out of order. Block 0 after the wrap
  does not set the capture's start again. Tested by `the_block_number_wraps_...` in
  `driver/src/capture/tests.rs` (blocks hop over declared losses to get there, because 2^32
  blocks are not played in a test).
- The relay in the firmware runs until the host stops it, when the firmware says it can (bit 1
  of byte 12 of its describe reply, `CAN_RELAY_UNTIL_STOPPED`): the driver then asks for a relay
  of 0 bursts, and only the capture's end or the person's stop ends it. Its counts are 32 bits
  that wrap and are only compared by their differences (`firmware/application/src/ring.rs`), so
  2^32 packets are not a limit. The firmware installed before it (also 0.2.0) has only the relay
  with a count, at most 2^32 - 1 packets, and the host asks it for 2^32 - 4 (`RELAY_BURSTS`).
  When they have all been sent that relay ends, and a capture that is not yet complete ends
  with it: at 32 channels on the link's measured 250 MB/s that is about 4.9 hours; quiet
  signals make far fewer blocks. The driver says so in a warning note ("the analyser's relay
  passes on ... blocks at most in one run"), on that firmware only.

When a sample count ends a capture (the length asked for, or a ceiling), the capture carries an
info note that says so, on this path and on the stock one.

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
  show as a gap before the next good block (see "Finding the next block" below).
- The block's number against the one before. Missing numbers are lost blocks; the index of
  the next block's first sample says how many samples they held. So a gap is reported with
  its place and its length.
- Bit 4: the analyser itself left samples out, as when its memory was full. The index says
  how many.
- A first sample that does not follow the block before, with no lost block and no bit 4, is
  an error in the stream, not a gap. Block 0 is the exception: it says where the capture
  begins (and if it is lost, see "Where the capture begins" below).
- A block whose samples would run past the largest index (2^64 - 1) is refused.
- Bit 5: the trigger's sample is this block's first. A capture has one at most.

## Finding the next block

The stream has no framing of its own: the reader finds blocks by their mark, version and
checksum. `packed::Reader` (in `protocol/`, used by the driver's `capture::Intake`) takes bytes
in pieces of any length.

- A piece that ends inside a block is held and joined to the next one, so a transfer that
  returns short loses nothing.
- When the 1,024 bytes in front are not a block (the mark or version is wrong, or the checksum
  does not agree) the reader passes on to the next byte where mark and version are, and tries
  again there. A place is taken only if the checksum over the 1,020 bytes before it agrees too,
  so a look-alike inside a payload or in garbage (about 2^-56 by chance) is not a block. The
  bytes passed over are counted as skipped; the block that was cut or damaged is lost and shows
  as a gap by its number, with the samples the next good block says are missing.
- A whole block that the decoder refuses although its checksum agrees (a repeat, another
  width) is passed over as one block and counted as refused.
- The capture goes on. It ends, with a reason, only when 1 MiB (1,048,576 bytes) in a row could
  not be read, or when more than 1,024 separate stretches could not (a stretch is the bytes
  between two good blocks). Scanning is linear in what arrives, so no input makes it spin; the
  limits end a capture whose design sends nothing that is a block. A capture that lost
  something says so in a note: how many samples in how many places, how far in the first was,
  which block numbers did not arrive, how many bytes were passed over and why whole blocks were
  refused.
- What the reader cannot do: tell a lost block from a block that was never sent, or say what a
  lost block held beyond its samples' number (that comes from the next block's first sample).

## Where the capture begins

Block 0 says where the capture's first sample is. If it is lost, the host works it out from
what it asked for (`packed::StartRule`), and says so when it cannot instead of guessing.

- No trigger: the capture begins at index 0. This is settled from the gateware sources: every
  start clears the index counter (`gateware/stream/rtl/stream_core.v`, `next_index <= 0`), the
  packer's first block takes it as its first index (`gateware/packer`), and
  `gateware/inputs` instantiates the same `stream_core`. It has not been read back from a
  bench capture of the inputs design, only from the sources and the simulation. The blocks
  before the first one that came are a gap from 0, at their place.
- A trigger, with `n` samples asked for before it: the design keeps exactly those `n` before
  the trigger's sample (a match sooner is passed over), so the start is the index of the block
  with flag bit 5 less `n`. Blocks that come before the trigger's wait, unplaced, until it
  does. The whole window before it, from its start to the first block that came, is a gap.
- Block 0 and the trigger's block both lost: the start is **unknown**. A block never holds the
  trigger's sample in its middle, so a block before it never holds more than the `n` samples
  asked for; once the samples that came, with no trigger block among them, are more than `n`,
  the trigger's block is lost (or was never to come). The samples that did come keep their own
  indices; the capture's start, the trigger's place and the samples before the first block
  are not given, no samples before it are counted as dropped, and a note says why.

On a device (2026-12-19, DLA-32 Plus, firmware 0.2.0, the memory's sample buffer, build 96,
which has the stream design's core): captures through the driver with the reader and the
start rules above gave every edge where the test pattern has it, with sample 0 at index 0
without a trigger (at 100 MS/s, 8, 16 and 32 channels, up to 2·10⁹ samples) and the trigger
at the 4,000 samples asked for before it at 25 MS/s; no sample dropped, no note
([gateware/memory](../../../gateware/memory/README.md)). So a capture that loses nothing is
unchanged, and the start at index 0 is read back from a bench capture of the stream core.
The paths for a lost block 0 or bytes that are no block were not taken there: on a device
no block was lost or damaged on the way in any capture, and nothing on the bench makes one
be; they are covered by the tests in `protocol/` and the driver only.

## Not decided

- How the stream is asked for and how a capture's settings travel (rate, channels, trigger):
  that belongs to the commands of our firmware.
- Whether the memory of the analyser holds blocks as they are sent, or samples packed in
  another way.
