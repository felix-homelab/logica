# The packed sample stream of our own gateware

This is the layout that Logica's own FPGA designs for the FNIRSI DLA-16/32 Plus send their samples
in. The host's decoder and the designs' simulations are checked against one definition
(`devices/fnirsi-dla/protocol/src/packed.rs`). On a device designs send it since 2026-12-15
([gateware/stream](../../../gateware/stream/README.md)), on the bench only; the version in each
block says which layout a block follows.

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

Flags: bits 1:0 the channels of a sample (0: 8, 1: 16, 2: 32, 3: 4); bit 2 the samples are
runs; bit 3 this is the capture's last block; bit 4 the analyser dropped samples before this
block; bit 5 the block's first sample is the one the trigger fired on; bit 6 the samples are changes
([Blocks of changes](#blocks-of-changes)). Bits 2 and 6 together are no samples but
[the block about the capture](#the-block-about-the-capture). Bit 7 is 0.
Words that are not used are 0.

Code 3, four channels, was added to version 1 (2026-12-19, issue #208) for the modes of up to
1 GS/s: it keeps four channels at 1 GS/s to 512 MB/s plain, where eight would be 1,024. All four
codes of the two bits now mean something, so a block's width is never "unknown". What a reader
that does not know a code does, and what a newer layout does, is in "Older and newer readers".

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
  word 4. A block holds 2000 samples of 4 channels, 1000 of 8, 500 of 16 or 250 of 32; only a capture's
  last block, a block before dropped samples, a block before the trigger's sample and a block
  sent early so that it does not wait (when the lines stand still) may hold fewer.
- **Runs** (bit 2 set): each token is a value and how often it follows itself. With 8
  channels a token is one word, the value in bits 7:0 and the count less one in bits 31:8;
  with 16 channels the value in bits 15:0 and the count less one in bits 31:16; with 4
  channels the value in bits 3:0 and the count less one in bits 31:4; with 32 channels two
  words, the value and then the count less one. A run longer than a token holds (2^28, 2^24,
  2^16, 2^32 samples for 4, 8, 16 and 32 channels) goes on in the next token.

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
  something an FPGA can do. At 1 GS/s, where several samples arrive in each clock cycle, the
  PGL22G does it a word at a time (below, "A word at a time").

### A word at a time

The fast design (`gateware/fast`) takes a word of K samples in each clock of 125 MHz (8 of 4
lanes, 4 of 8, 2 of 16, 1 of 32) and packs it in that clock (`gateware/packer/rtl/word_packer.v`,
since 2026-12-20, #208). Its blocks are blocks of this layout, read by every reader; only the
choice differs from the sample-at-a-time encoder's, and the reference for it is
`packed::WordEncoder` in the protocol crate:

- **A block holds whole words.** A block ends between two words, so its samples are a multiple
  of K (the last before a stop too). The plain buffer is the 250 words as they came.
- **At most two tokens a word.** A word in which the value changes twice or more (three runs
  begin in it) cannot be runs: the block in work goes on plain, or, already runs only, is sent
  and a new block begins with the word. Packing two tokens a clock is what the timing allows; a
  signal that busy packs into plain blocks no better than runs anyway.
- **The room for runs** is checked a word at a time: a word goes into the runs when the runs
  so far, the tokens it closes and the run it leaves fit in 250 words; otherwise it is the
  block's end, and the whole word goes into the next block. A run longer than a token holds is
  cut at the start of a word (once it holds more than the longest count less K).
- **A block goes out by time.** A quiet signal fills a block of runs only after 2^28 samples of
  4 lanes; the encoder sends the block in work before the next word once 2^17 clocks (1.05 ms)
  passed since its first word, so the host sees a quiet capture move every millisecond. The
  driver reads the link as if a block came at least every 1.3 ms.
- **A block before the trigger's word** (`word_packer`'s `in_cut`, #241): the word whose first
  sample the trigger fired on begins a block with flag bit 5, and the block in work goes out before
  it, as by time. A block still holds whole words: the design moves the samples so that the
  trigger's is a word's first. If that word is dropped, no block carries the bit. The fast design's
  release build drives it, in simulation. `packed::WordEncoder::cut` is the same in the reference.
- **Words dropped** (no room on the way to the link) are dropped between whole blocks: the block
  in work is sent first, the words are counted, and the next block's first index is further on
  by their samples with flag bit 4, as a plain design's whole blocks. No block is cut short and
  no number is skipped.

At a word in every clock the sender writes 256 words of a block while 250 come in: a signal that
changes at every sample (plain blocks only) drops a few words a block, said, before any limit of
the link.

Runs of whole samples are the simplest thing that meets the goal. They do badly on a bus of
which one line toggles fast while the others rest. A denser kind of block is written down below
and tried out; nothing sends it.

## Blocks of changes

**No design that is released sends them yet** (2026-12-26, issue #250,
[ADR 0021](../../../docs/adr/0021-blocks-of-changes.md)). The section fixes the format
for the reference encoder (`packed::ChangesEncoder`), the encoder on the chip and the
reader (`packed::Decoder::reading_changes`).

**A reader takes such a block only when the design says that it sends them**, with tag 15 of its
report ([The design reports itself](#the-design-reports-itself)). From any other design it is
refused as before, as a block that sets flag bits 0x40, which Logica does not know.

A block of changes has **flag bit 6** set and bit 2 clear, in version 1. Its other flags and words
0 to 3 and 255 are those of every block. It holds whole 32-bit words of samples, as the word at a
time encoder packs them (K samples of the block's width, the first in the lowest bits).

| Word | Content |
|---|---|
| 4 | the block's first word of samples, as it is |
| 5 to 253 | the changes: groups of 4 bits, the first in the lowest bits of word 5 |
| 254 | bits 7:0 the words of 4 to 253 that are used; bits 27:8 the words of samples the block holds, at most 131,072; bits 30:28 the distance (below); bit 31 0 |

**A word's change** is each of its samples xor the sample before it, the first one's with the
last sample of the word before. With `d` bits from a sample to the next it is
`w ^ ((w << d) | (before >> (32 - d)))`, and `w ^ before` with 32. The distance `d` is 2^(bits
30:28 of word 254): the block's width, except in a folded capture, where it is the real channels, 2
or 1, so that a sample time is compared with the one before it. A word in which nothing changes has
the change 0 and is only counted.

**Each word with a change** adds these groups, in this order:

1. **The gap**, the number of words without a change since the last word with one, or since the
   block's first word:

   | Gap | Groups |
   |---|---|
   | 0 to 11 | the gap |
   | 12 to 27 | 12, then gap - 12 |
   | 28 to 283 | 13, then gap - 28 in two groups, the low one first |
   | 284 to 65,819 | 14, then gap - 284 in four groups, the lowest first |
   | 65,820 to 131,355 | 15, then gap - 65,820 in four groups, the lowest first |

2. **What changed**, one group. A word is 8 groups, group 0 its bits 3:0:

   | Value | Meaning | Followed by |
   |---|---|---|
   | 0 | with a gap of 0: the changes end here | nothing; the rest of the block is 0 |
   | 1 | the same change as the block's last | nothing |
   | 2 | the same change as the one before the block's last | nothing |
   | 3 | two groups or more changed | a mask in two groups, the low one first (bit g: group g), and the changed groups, the lowest first |
   | 8 to 15 | only group 0 to 7 changed | that group's bits |
   | 4 to 7 | not used | |

   Value 1 goes before 2, and both before the others. The block's first word is not a change, and
   nothing is known of the block before.

The changes end at the first pair of zeros or at the end of word 253. The words of samples after
the last change, up to the count in word 254, have none. So a lone change costs 12 bits at every
width, a signal whose change repeats 8, and a word of noise 48.

**An example.** 8 channels, 4 samples to a word, a capture of 7 words: `00000000` three times;
`01010000` (channel 0 rises at the third sample); `01010101`; `00000101` (it falls at the third);
`11010101` (it rises at the first, channel 4 at the last).

| Word of samples | Change | Groups |
|---|---|---|
| `00000000` | the block's first | in word 4 |
| `00000000`, `00000000` | 0 | none, a gap of 2 |
| `01010000` | `00010000` | 2; 12 (group 4); 1 |
| `01010101` | 0 | none, a gap of 1 |
| `00000101` | `00010000` | 1; 1 (as the last) |
| `11010101` | `10000001` | 0; 3; 1, 8 (mask 0x81); 1, 1 |

The block is `4C500148 00000000 00000000 00000000 00000000 130111C2 00000118`, zeros up to word
253, `30000703` (3 words used, 7 words of samples, distance 2^3) and the checksum `3671880E`.

**How the encoder chooses** (`packed/changes.rs`), a word of samples at a time:

- **A block goes out when the next word does not go into it**, or at a cut, a drop or the
  capture's end, never sooner. So a capture's first block holds at least 250 words unless one of
  these or the flush ends it, and exactly 250 when a cut comes after 250.
- **Plain beside it.** The first 250 words are kept as they are as well. If their changes, with the
  first word, take 1,920 groups or more of the 2,000, the block goes out plain: it would save less
  than 4 %. On the signals of #250 that costs at most 0.4 % more blocks than going plain only when
  the changes do not fit. In return 22 to 66 % of the blocks of the three densest buses come plain
  instead of 2 to 39 %, and those are the slowest ones to read as changes.
- **Plain sooner while the link keeps up**, in a design built for it (2026-12-26; `fast_needed_top`,
  [gateware/fast](../../../gateware/fast/README.md#changes-when-needed)): a block whose first word came
  while the link to the computer kept up goes out plain from 1,024 groups. A reader sees no
  difference but how many blocks of each kind come.
- **Full by what is there.** After 250 words a word with a change goes in while fewer than 1,984
  groups are used; the most a word takes is 16. A word without a change always goes in.
- **By time** as the word at a time encoder, and at the latest at 131,072 words, for which the gap
  has a code. (2^17 clocks is the design's flush, so there the time comes first.)
- **Cuts and drops** as there: a cut begins a block with flag bit 5, a drop one with bit 4.

**The reader refuses a block that is not as this section says**, whole, before any of its samples
goes on, and says why (`packed/changes/read.rs`): runs and changes at once; more than 250 words
used, or more than 131,072 words of samples, or one of the two 0 and not the other; a distance that
is neither the width's nor, on 4 lanes, 1 or 2; an end before the last word that is used, or
anything but zeros after it; a change that runs past the words used or is of a word past the last;
values 4 to 7, or 0 after a gap; value 1 or 2 with no change to repeat; a mask of fewer than two
groups; a group that is named and has not changed. What lies past the words used is not looked at,
as in the other blocks.

## What is held before the trigger

**No design does this yet, and Logica does not ask for it** (2027-01-02, issue #509,
[ADR 0028](../../../docs/adr/0028-samples-held-before-the-analysers-trigger.md)). The section fixes what
the gateware is built to. The reference is `packed::Ring`, and for the start's words `settings::Keep`.

A start can ask the design to keep a chosen time from before its trigger (words 12 and 13, "Settings
frames"), when the design says that it can (tag 17). Then no block goes to the computer while the capture
waits. All of them go into the analyser's memory, where the newest stay:

- **By room:** at most word 12's blocks are held. One more, and the oldest is dropped.
- **By time:** every word 13 words of samples the design **notes** the number of the block that is being
  written. The start is a note too, of block 0. With each note it drops every block before the one noted
  16 notes earlier. A block before a note was whole when the note was taken, so all its samples are older.
  So 16 times word 13 are always there if the room allows it, and at most one time more and what the
  oldest block holds from before its note.
- Words that were left out because the memory was full count as words of samples here.
- The trigger looks from the first sample on. The design drops nothing more once it fires.

When the trigger fires, or a stop comes before it, the design sends the block about the capture, then the
blocks held, the oldest first, and after a trigger everything that follows, as any stream. No block
begins with the trigger's sample, and flag bit 5 is not used. A last block ends the capture as ever.

Logica asks for 1,024 words more than the person wants, because the design hears of the trigger a little
late and may drop a block more until then: word 13 is (words of samples in the time + 1,024) / 16, rounded
up.

### The block about the capture

Sent only when the start asked for samples to be kept. It holds no samples, **it is not in the row of
the blocks' numbers**, and it can come between any two blocks, also after the last one.

| Word | Content |
|---|---|
| 0 | as every block's, with flag bits 2 and 6 **both** set and the others 0: `0x4C500144` |
| 1 | its own count, from 0 with every start |
| 2, 3 | the sample times since the start, 64 bits, low word first |
| 4 | bits 1:0 the state: 1 waits, 2 fired, 3 stopped before it fired; bits 12:8 the trigger's levels that are complete (0 to 16); bits 23:16 the matches the level it waits at still needs |
| 5 | bits 15:0 the start's nonce; bits 20:16 how much of the time asked for is held, in sixteenths, rounded down (0 to 16; 0 when word 13 is 0) |
| 6 | the whole blocks held |
| 7 | the number of the first block of samples that follows, or that would follow now |
| 8, 9 | when it fired: the trigger's sample, counted in sample times since the start, 64 bits, low word first |
| 254 | 6, the words used from word 4 on |
| 255 | the checksum, as every block's |

- The sixteenths are those of the notes: n of them are there when the block noted n notes before the last
  one is held or still being written.
- **Sample times, not a block's samples:** in a folded capture a block's index counts samples of 2 or 4
  sample times (below).
- The trigger says the low 16 bits of its sample's number a little after the sample. The design puts the
  upper bits of its own 64-bit count in front, one less when the low bits are above the count's
  (`packed::trigger_sample`).
- **When it goes out:** whenever nothing else has gone to the computer for 2^17 clocks of 100 MHz
  (1.31 ms), and four times at once when the trigger fires or a stop comes. The firmware sends bursts of
  four blocks, and the blocks after the last one push that one out.

An example: start `0xA55A` fired at sample 6,604,701,987. The trigger had 3 levels, all the time is there,
and 393,216 blocks are held from block 2,147,483,649 on. It is the start's sixth such block, made when
6,604,705,263 sample times had passed.
`4C500144 00000005 89ABCDEF 00000001 00000302 0010A55A 00060000 80000001 89ABC123 00000001`, zeros up to
word 253, `00000006` and the checksum `2C274047`.

**The reader** (`packed::About`, `Reader::reading_about`) takes it only when it is told the nonce of a
start that asked for it. It refuses one of another start, one with any other flag, with fewer than 6 or
more than 250 words used, with state 0, or with more than 16 levels or sixteenths, and says why. The bits
without a meaning above, and words 10 to 253, are for a later design and not looked at. The golden words
are in `protocol/tests/golden/held.hex`.

## Older and newer readers

Nothing here changes version 1 for what is already sent: a block of 8, 16 or 32 channels is
what it was, and a reader from before code 3 reads every one of them.

- **An older host and a block of 4 channels** refuses it as a block with a width it does not
  know ("the width has no meaning", counted as one refused block; the capture goes on and ends
  after 1 MiB in a row that could not be read). It never meets one in practice: it does not ask
  a design for 4 channels, because it does not know the code. Nothing sends code 3 until a
  design reports that it can ([The design reports itself](#the-design-reports-itself)).
- **A host and a flag it does not know** (bits 7:6, or a later layout's) refuses the block and
  says so: "A block of the stream sets flag bits 0x80 that this version of Logica does not know,
  so it cannot be read. Update Logica to the version that matches the capture design in the
  analyser." (`PackedError::Unknown`). A block of another width than the capture asked for says
  how many channels it has.
- **The block about the capture** (bits 2 and 6) is refused by every reader that was not told of it: as
  a flag it does not know (`0x40`), or, where blocks of changes are read, because "it says that it holds
  runs and changes at once". It is counted as one refused block, and nothing else changes. No such reader
  asks for one.
- **Tag 17 and words 12 and 13** change nothing for a version from before them. The report of
  `held.hex`, with its status, was read by Logica 0.4.0 and 0.5.0 and by the firmware's readers of 0.1.0
  and 0.1.1, built from their tags (2027-01-02, on the computer): each reads the same as from a report
  without the field. Such a Logica sends 12 words, and a design that gets no words 12 and 13 keeps 250
  words as before.
- **A block of a later version** has another version number in bits 15:8 and is not found by
  the reader at all: it is skipped as bytes that are not a block, counted, and the capture ends
  with the reader's limits. That is unchanged; a version change is for what could not be read
  on at all.

## Which input each lane is

A sample of 4, 8 or 16 lanes need not hold inputs 0 to 3, 0 to 7 or 0 to 15. The person may
choose any N of the 32 inputs (decided 2026-12-19), and the start frame says which input each
lane carries: **words 6 to 8 of the start**, a lane map. The block carries no map: the host
knows what it asked for, and a block is read the same whichever inputs fill its lanes.

- Lane i is bit i of a sample, and `map[i]` is the input it is read from, 0 to 31, each input
  at most once. Five bits a lane, six lanes to a word, lane 0 in the lowest bits; a lane does
  not straddle two words and bits 31:30 are 0. Words: lanes 0 to 5, 6 to 11, 12 to 15 (the
  rest of the third word is 0). A map has 4, 8 or 16 lanes, the width of the block.
- With 32 lanes there is nothing to choose, and no map is sent.
- The trigger's mask, value and edge (words 2 to 5) name **lanes** when a map is sent. A start
  with a map and no trigger carries a trigger that waits for nothing (all four words 0), which
  fires at once.
- A start without words 6 to 8 (2 or 6 words, the start every design reads today) means lane i
  is input i: the first 4, 8, 16 or 32 inputs. The host omits the map when the inputs chosen
  are already the first ones, so a design that knows no map is sent what it knows.
- A design that has the map but is sent no words 6 to 8 reads the first inputs; a design that
  has no map ignores words past the ones it uses (the firmware passes the payload on as it is).
  The report says whether the design takes a map (`any inputs`); the host sends one only then.

## One and two channels: folded into 4 lanes

There is no width under 4 lanes: the two bits of a block's width are all used. So 1 and 2
channels at 1 GS/s ride in blocks of 4 lanes, **folded** (decided 2026-12-20, issue #208): each
sample of the block holds 2 sample times of the 2 channels, or 4 of the 1, the earliest in the
lowest bits. Lane `c + t * channels` is channel `c` at sample time `t`, so the 32-bit words are
those a width of 2 or 1 lanes would have, the first sample lowest. A block's index, its count of
samples and the samples said dropped count its 4-lane samples, each 2 or 4 sample times long.

| Channels | At 1 GS/s in blocks | With 4 lanes, 2 or 3 unused |
|---|---|---|
| 2 | 256 MB/s | 512 MB/s |
| 1 | 128 MB/s | 512 MB/s |

With lanes unused (the block layout as it is, nothing new to say) 1 GS/s would be 512 MB/s,
more than the link's 480 and the relay's 268: never without drops. Folded it is what 8 channels
at 250 MS/s is.

**This adds to the start, not to the block.** Bits 27:26 of the start's word 0 say the sample
times a 4-lane sample holds: 0 one (as before), 1 two (2 channels), 2 four (1 channel); bits
25:24 say 4 lanes (3) and the lane map has 4 lanes, of which the first 1 or 2 are the channels
(`fpga::fast_rate_word`, `fpga::fast_fold`, `LaneMap::folded`). A block of a folded capture is
a block of 4 channels in every respect; only the host, which asked for the fold, reads it
unfolded (`fpga::unfold`, `StreamCheck::folded`). A design that does not know the bits ignores
them and sends 4 channels; a host before the fold never sets them. Only the fast design's build
with its modes (`gateware/fast`, `fast_modes.v`) reads them so far, and its report says so
(bit 2 of the 4-lane width's flags, "The design reports itself").

## The design reports itself

A design answers a **describe frame** (free bits 3; its payload is ignored) with a report as a
frame of its own. A report starts with the mark "DR" (0x4452), not a block's "LP", so the two are
never taken for each other. The host builds the device's capabilities from it each time a
device is opened or a design loaded, and keeps nothing between sessions. A design that does not
answer with a report (every design before this one) gets today's fixed capabilities: the first 8, 16 or 32
inputs, 100 MS/s at most, clocks of 100 MHz.

A report is words, little-endian like a block's (`devices/fnirsi-dla/protocol`, `design`):

| Word | Content |
|---|---|
| 0 | bits 31:16 the mark 0x4452; bits 15:8 the version, 1; bits 7:0 0 |
| 1 | `F`, the words of fields that follow (at most 61) |
| 2 to 1+`F` | fields |
| 2+`F` | the CRC-32 of words 0 to 1+`F` (as a block's) |

A field is a header word, its tag in bits 31:16 and its body's length in words in bits 15:0,
then the body. A reader **skips a tag it does not know** and ignores words past the ones it
knows in a body, so a later design can add fields and grow a body without a new version; the
version changes only for what an old reader could not skip, and a reader that meets a later
version says to update Logica. Words after the checksum are ignored. A tag twice, a field that
runs past the end, a body shorter than its tag's, a checksum that does not fit are errors, each
with words that say what is wrong.

| Tag | Content | |
|---|---|---|
| 1 | name: UTF-8 bytes, low byte first, zero padded, at most 32 | |
| 2 | version: major bits 7:0, minor 15:8, patch 23:16 | |
| 3 | rates: word 0 the base rate in Hz (1,000,000,000 for the fast designs), word 1 the most base clocks a sample takes | required |
| 4 | widths, a word each: lanes in bits 7:0 (4, 8, 16, 32), flags in 15:8 (bit 0: needs the memory; bit 1: its top rate only; bit 2: folds 2 and 1 channels, 4 lanes only), the fewest base clocks a sample takes in 31:16 | required |
| 5 | inputs: how many in bits 7:0, bit 8 set when any inputs may be chosen (the lane map) | required |
| 6 | the window's depth in words of the ring | |
| 7 | the memory: word 0 flags (bit 0 present, bit 1 calibrated), word 1 its size in MiB | |
| 8 | rates that pack, a word for each width that has them, laid out as in tag 4 with flag bit 3 set ("gap-free only while the signal packs") and the fewest base clocks of those faster rates in 31:16 | |
| 13 | rates offered: one word, a bit for each entry of the stock's rate table (`PROTOCOL.md`, "Rate index"), bit 0 1 MS/s to bit 14 1 GS/s | |

| 15 | (#250) the blocks it sends besides plain ones and runs, a word of flags: bit 0 blocks of changes, bit 1 only when needed, by levels a start can name | |
| 16 | (#454) the analyser the design is made for: one word, the model byte in bits 7:0, `0xFA` DLA-32 Plus, `0xFC` DLA-16 Plus | |
| 17 | (#509) the ring for the time before the trigger: one word, in bits 11:0 the most it may hold in units of 256 blocks, 1 to 4,095. Left out while the memory is not calibrated | |

- A width's top rate is the base rate over its least divide: for the fast design 4 lanes at
  divide 1 (1 GS/s), 8 at 2 (500 MS/s), 16 at 4 (250 MS/s), 32 at 8 (125 MS/s). Every rate
  that is the base rate over a whole divide between that and the most is offered: 200 MS/s is
  divide 5. The start's word 0 counts these base clocks (1 ns for the fast design).
- **A width with bit 1 (its top rate only)** samples at its least divide and no other: the
  start's divide picks nothing else. The driver offers such a width only that rate, and takes a
  wider width that has the rate asked for (3 channels at 250 MS/s on 8 lanes when 4 lanes
  sample at 500 only). The fast design's widths were each one rate up to its version 0.1.0
  (`gateware/fast`, "The modes"); since 0.2.0 they divide down to 1 MS/s and none sets the bit
  ("The rates" there, word 1 of tag 3 then 1,000). **Bit 2 (folds)**, on 4 lanes only: the
  design also takes 2 and 1 channels at the base rate (1 GS/s), folded ("One and two
  channels"); the driver asks for it, below. Both bits added 2026-12-20 (#208), before any report had reached a host from a device:
  a reader that knows neither would offer rates such a design does not take.
- **Tag 8 (rates that pack)**, added 2026-12-20 (#208) for the fast design's packer: the width
  also samples from its plain top up to the faster top in this field, but there **only gap-free
  while the signal packs**: it changes seldom enough that its blocks of runs fit what the link
  and the host carry (the fast design: about 64 million changes a second on the bench,
  `gateware/fast`, "Packed"); a busier signal drops whole blocks, said, once the memory is
  full. A reader that does not know the tag skips it and offers the rates of tag 4, which are
  gap-free for any signal. The fast design's builds with the packer (version 0.3.0) say 4 lanes
  at divide 1 (1 GS/s), 8 at 2, 16 at 4, 32 at 8 (125 MS/s), each needing the memory. The
  driver offers those rates as the width's top and, after a capture there that dropped, says
  why in a note.
- **Tag 14 (interface number)**, one word, added 2026-12-24 (#240): changes when an older
  firmware or host could not use the design. A report without it is of interface 1. Our firmware
  says in its description when the number is not its own. Interface 2 (2026-12-26, #250) is a
  design that sends blocks of changes; for the firmware it is the same as 1. The firmware as it is
  says that it does not fit, so a version of Logica from before refuses it when the analyser is
  opened. One that reads the blocks asks the design for its report itself then, and refuses only
  what is above 2, with the advice to update.
- **Tag 16 (model)**, one word, added 2026-12-29 (#454): the two models have their inputs on other
  pins, so a design for the other one would show the wrong channels without a word. A report without
  the field is a DLA-32 Plus's, as every design from before it. The firmware compares it with the
  model of the analyser, takes the supply away from a design for the other one and says so in its
  description; Logica compares the two as well, for firmware from before. A reader that does not know
  the tag skips it, so the interface number stays. On the computer only; no build has it yet.
- **Tag 17 (ring)**, one word, added 2027-01-02 (#509): the design can hold blocks from before the
  trigger ("What is held before the trigger"), and a start may have words 12 and 13. Bits 31:12 are for
  the Buffer mode (#471) and not looked at. A design leaves the field out while its memory is not
  calibrated, and a reader does not believe it from one that reports an uncalibrated memory
  (`Report::ring`). No design has it yet.
- **Tag 15 (blocks)**, added 2026-12-24 (#250): with bit 0 set the host reads blocks of changes
  ("Blocks of changes"). Without the field, or with other bits only, it refuses them. It is a field
  of its own and not a new settings version (tag 12), because the settings frames are the same: our
  firmware sends the frames that switch the lights and the outputs off only to settings version 1,
  and a design of another version would lose them. A version of Logica that does not know the tag
  skips it and refuses the blocks, each with the sentence that says to update; tag 14 is what
  makes it refuse the design before a capture. **Bit 1** (2026-12-26): the design sends them only
  when needed, and bits 27:14 of the start's word 1, above the threshold's, can name the levels for
  that capture: 17:14 from how many groups of 4 bits, in units of 128, a block goes out plain while the
  link keeps up (15: always changes), 22:18 and 27:23 the memory's upper and lower level, n for 2^n
  words of 16 bytes. A field of 0 leaves the level the design was built with. The bench sets them
  (`fpga::LinkLevels`, `dla_flow`, `dla_accept`), and only for a design with the bit. Logica sends 0 up
  to 250 MB/s of samples, which are the release's rates, and 15 (always changes) above that
  (`LinkLevels::for_rate`, 2026-12-27): there plain blocks come faster than the design hands them on.
- **Tag 13 (rates offered)**, added 2026-12-23 (#241) for the fast design's release builds
  (`gateware/fast`, "The release build"): of the rates the widths allow, only those whose bit is
  set are to be offered. Those builds set all 15, so the rates the stock analyser lacks, such as
  62.5 MS/s, are left out at every channel count. A design without the field leaves the choice to
  the host; bits past the table are ignored, and a field with none of the table's bits is an
  error. The driver offers the rates of its own list that the field allows
  (`Report::offers_rate`), so the engine refuses any other before anything is sent. A version of
  Logica that does not know the field skips it and offers its own list within the widths. The
  words of the release's report are written by
  `design_report verilog release` (`design::fast_release`).
- A width that needs the memory (the plain stream is more than the link carries, 512 MB/s
  against the link's 480 MB/s raw) is **not offered** unless the report says the memory is
  present and calibrated (the trial of #134). A report with no memory field counts as no memory.
  With 4 channels not offered, 4 channels capture in the 8-channel mode, at 500 MS/s at most.
- With the choice of inputs, the rate depends on how many channels are chosen, not which. A
  design that offers only the first inputs (bit 8 clear) is asked for the width of the highest
  input, so that channels 0 and 20 take 32 lanes and 125 MS/s; the driver says so when that
  rate is asked for.

The driver (`devices/fnirsi-dla/driver/src/design.rs`) turns a report into the engine's
`Capabilities`: one `RateLimit` for each width offered (at most that many channels, the top rate
of that width), so the engine's existing check by the count of enabled channels is all that
"rates depend on the channel count" needs; the contract does not change. With a report the
driver picks the narrowest width that holds the number of channels, builds the lane map from
the inputs chosen (in order, with the lowest unused inputs filling the lanes left over, which
the capture ignores) and sends none when those are the first inputs. To a design that takes
them (tag 12, "Settings frames") the start also names the lanes in use in word 10, folded or not,
so that the spare lanes are 0; such a start has 12 words and carries the map even when it is the
first inputs. A trigger in the start's words on an input that is not read is refused (a trigger
table may name any input, "The trigger"). `OurAnalyser::with_report` takes a report.

**Trigger.** A design with a trigger table (tag 9) and settings (tag 12) is offered with the
table's levels; see "The driver's side of the table" below. Otherwise the driver offers one trigger
level when the report gives a window (tag 6, a depth above 0) and none when it does not, and then
refuses a trigger before anything is sent: a design without either does not read the start's
trigger words, so the capture would begin at once and only say that the trigger did not fire. A
design that did not report itself keeps its one level.

**The driver's side of the table** (#241, slice D1, added 2026-12-23; tested against the fake
firmware, and run on a DLA-32 Plus the same day: build 228, the fast release pattern, firmware of
#227 (it says 0.2.0), nothing wired, outputs off, the driver of `main` at `16b1c2c` changed locally,
not committed, to ask the design for its report twice. About 38,000 captures: the trigger on the
right sample in every one that ran; the pattern ignores the lane map, so that a trigger on an input
and the capture of that input agree is not shown. Four faults came out around it (#241), whose fixes
(#274, #275, #276, #277, #282, #285) ran on 2026-12-24 with firmware 0.1.0, builds 245 and 246 and
the driver of `main` at `2f89fa1`: none of the faults was seen again, though the stop is not proven
gone ([what ran](../../../firmware/application/README.md#installed-on-2026-12-24-what-ran)). Real
signals on the inputs and the lanes in use have not been checked). Before the start the driver sends
the table under a new nonce (counted on from a random one, never 0) and asks for the status: only
when a status gives that nonce back does a start follow, of 12 words, word 11 bit 0 set and the
nonce. A design that answers without the nonce gets a stop and the table once more, as it refuses a
table while a capture runs; if it is still not confirmed nothing is captured and the driver says so.
The bench saw a stop that did not end the capture (#241, 2026-12-23): the driver copes with that.
The likely cause found since is in the firmware (#282; a second fault of the same kind in the
design, #285); both ran on 2026-12-24, where no capture was affected in about 9,000 stops but the
design counted 2 refused frames of unknown type. The status after a capture without the trigger
counts only with that nonce as both the table's and the start's, so that one from before the start
does not say how far it got. The conditions name inputs, so inputs that are not captured and folded
captures can trigger where tag 9 says so. It reads the stream with `StartRule::BeforeTrigger` and
the report's 250 words, and **keeps the last 32 samples** before the trigger's (sample times, also
folded; fewer in a capture of 32 samples or less), so the trigger is at sample 32. A design that
fires before 250 words have come sends fewer words, and the trigger's sample, the first of the block
with flag bit 5, then has a smaller index: a capture that would begin behind it begins with it
instead, so it always holds the sample that met the condition (#491). A continuous
level, a count outside 1 to the report's most and two different conditions on one input are refused.
When a capture ends without the trigger, the driver asks once more and says which level was waited
for. The trigger position is not used in a Stream.

**What the driver puts right is counted** (`driver/src/tally.rs`, #300): the tables sent again
after a stop, and by how much the design's count of refused frames went up while the analyser was
open. Nobody in the app is told; `dla_trigger` prints both at its end. A table sent again means a
refused table or a stop that did not go; a refused frame without one is another frame, such as a
first copy the firmware repeated by itself (#282).

**A capture that ends because the program was held up says so.** When the driver took nothing of
the stream for 2 s or more, by the wall clock, and the stream then fails or stays silent, the error
gives that time and what the link said, instead of "the capture design stopped sending" (#300).
Tested against the fake firmware; not run on a device.

**A capture that ends because a block came damaged from the FPGA to the MCU says so** (#484). The
firmware halts the stream's endpoint then and says it in byte 15 of the description, which the driver
asks for when a stream has failed or fallen silent. What the failed read had brought by then is kept, with any failure
of the stream. Tested against the fake firmware. No device has lost a block, so this has not run on
one, and whether the computer hands over those bytes, up to 1 MB, is not known.

**Folded captures (1 and 2 channels).** A report with the folds flag makes the driver offer 1 GS/s
for up to 2 channels. When 1 or 2 channels are asked for at the base rate and no width takes
that rate as it is, the start carries the fold (`fpga::fast_rate_word`, divide 1) and the lane
map the channels first (`LaneMap::folded`); the blocks are 4 lanes wide. The feeder unfolds
them (`Feeder::folded`): every index, count, gap and trigger place the decoder gives is in
4-lane samples and becomes sample times, ×2 or ×4, so the capture's sample index and rate are
those of the unfolded stream (1 GS/s). A busy block goes into the byte buffer through a table of
the 16 values (each value's sample times as bytes, eight at a store, as an unfolded block's
runs), so a fold costs no more than the width it rides on; a run of one value whose sample times
differ is a periodic signal and is unfolded as far as the capture takes it (a run may be 2^32
samples). Dropped samples and lost blocks are counted and placed in sample times, and the
levels are held at the last sample time of the sample before. **A folded capture has no
trigger through a window:** that design compares whole 4-lane samples, and a channel's level is in one lane for
each sample time, so no mask says "this channel high"; the driver refuses a trigger with the
reason. A report without the flag offers no 1 GS/s for these channel counts (they capture at
500 MS/s in the 4-lane mode, not folded).

The report reaches the host through a command of the firmware's own, `0xDC` with 10 (decided
2026-12-20, `firmware/application/README.md`): the firmware sends the describe frame with one
payload word 0 (as the stop has; a frame of no words has not been tried on the block), gives one
credit, waits as long as the host says and passes back the first 56 bytes of the frame that
came; the driver reads the rest of a longer report from the same buffer. When the analyser is
opened (`OurAnalyser::opened`), a firmware that says it can (bit 2 of byte 12 of its describe
reply) is asked, with the HSPI block on for that only and 20 ms for the answer. A firmware that
cannot (every one before #227, also 0.2.0) is not asked. A design from before the report (every
one before the fast design's builds with the modes) either sends nothing, or, where a credit
alone starts it, answers with a block, which is not a report. A design that sends nothing or
takes no frame leaves the fixed capabilities; so does an answer that cannot be read as a
report. The first capture then says why in a note, and **a trigger is refused** when
configured: whether the design would wait is not known, and one that ignores the start's trigger
words would capture at once. Designs from before the report therefore take no trigger on a
firmware that can ask; on one that cannot, they do as before.

**Answers from before.** Firmware from before the fix of #276 often passes on an older answer, or a
block of a capture, instead of the answer to the frame it has just sent (#241), and the describe
frame carries nothing that an answer gives back. So the driver asks up to 4 times: for a report
until two answers in a row are the same (or takes the last that read), for a status until one holds
the nonce just sent. That firmware is tested against the driver and installed since 2026-12-20;
reports have been read on a device on 2026-12-23 (the fast pattern design, version 0.3.0, and the
release pattern builds 176 and 228, versions 0.4.0 and 0.6.0), and on 2026-12-24 (builds 246 and
245, version 0.9.0, firmware 0.1.0). A design ignores the describe frame's payload; the layout is
what the design's simulation and the driver are written against.

### Features and status words

Added 2026-12-23 (#241, [ADR
0020](../../../docs/adr/0020-one-capture-design-settings-and-report.md)). The fast design's builds
with the modes send tag 12 and the status words since version 0.5.0 of their reports, and take the
lanes in use since 0.6.0, in simulation ([gateware/fast](../../../gateware/fast/README.md), "The
settings and the status"), and its release build tags 9 and 11; no design sends tag 10 yet. On a
device the status words and tag 9 have been used with build 228 ("The driver's side of the table");
tag 11 and the lanes in use have not. The driver uses tags 9, 11 and 12, for the trigger, the
outputs ("The driver's side of the outputs") and the lanes in use, and tag 10 for the threshold in
volts once a design sends it ("The driver's side of the threshold"). A
field that is absent means the design does not have the feature.

| Tag | Content |
|---|---|
| 9 trigger | word 0: levels (1 to 16) in bits 7:0, the most count of a level in 15:8, flags in 23:16 (bit 0: sees inputs not captured; bit 1: works when folded). Word 1: words sent from before the trigger |
| 10 threshold | 8 words: the duty's steps (at most 2,048), the settling time in µs, the lowest and highest voltage, then for sign 0 and sign 1 the voltage at duty 0 and per step. Voltages are signed µV |
| 11 outputs | how many (1 to 4), the unit of period and high time in ps, the longest period in units |
| 12 settings | the settings version (1), how many status words follow the report (6 or more), flags (bit 0: the start's word 10 names the lanes in use) |

A value outside these limits, a field shorter than listed or there twice makes the report
unreadable; longer bodies are a later design's and their further words are ignored.

**Status words** follow the report's checksum, where a reader that does not know them ignores
them. Report and status fit one frame of 64 words.

| Word | Content |
|---|---|
| 0 | bits 31:16 `0x4453` ("DS"), bits 15:0 0 |
| 1 | the nonce of the start in force in 15:0, of the trigger table in 31:16 |
| 2 | the nonce of the outputs frame in 15:0, the outputs that are on in 19:16 |
| 3 | the trigger in bits 1:0 (0 none, 1 waiting, 2 fired), the level reached in 12:8 |
| 4 | frames refused: a wrong CRC, unknown free bits, or a settings frame that is not as below or for a feature the design does not report |
| last | the XOR of the status words before it |

A status without the mark or with a wrong XOR is not taken (`Report::status`), so zeros or an
old buffer do not pass for one.

### Settings frames

For a design that reports tag 12 (`protocol/src/settings.rs`). The fast design takes the start's
nonce and lanes in use, and its release build all three others. Each frame but the start says the
settings version (1) in bits 7:0 of its word 0 and a nonce in 31:16, which comes back in the status
words. A design takes a frame only when its CRC is right and its version is the design's; anything
else changes nothing.

| Free bits | Frame | Words |
|---|---|---|
| 1 | start | words 0 to 9 as before; word 10: the lanes in use, bit i for lane i of the map, or for channel i when folded (0: all; bits past the width mean nothing); the design sends the others as 0; word 11: bit 0 wait for the trigger table, 31:16 the nonce; words 12 and 13 (#509), only to a design with tag 17 and only with bit 0 of word 11: word 12 bits 11:0 the most blocks to hold in units of 256 (0: none, as without the words; the other bits 0), word 13 the words of samples between two notes (0: by room only). A start this long carries a lane map in words 6 to 8, which below 32 lanes must name the inputs |
| 4 | trigger table | word 0: levels (1 to 16) in 12:8; words 1 to 4: the 16 counts, a byte each (1 to 255 for the levels there are); then 4 words a level, 4 bits an input, input 0 lowest: low 0, high 1, off 2, rising 3, falling 4, either edge 5 |
| 5 | outputs | word 0: the outputs on in 11:8, align in 12; then for each of the four its period and high time in the design's units. A period of an output that is on is 1 to 2^28 - 1, the high time at most the period |
| 6 | light | word 0: the state in 11:8: off 0, ready 1, on USB 2 2, fault 3 |

Our MCU firmware sends the light by itself, and an outputs frame with every output off when the
host goes away, to a design that reports tag 12 and to no other
([the firmware](../../../firmware/application/README.md#what-it-does-today); capability bit `0x10` of the
describe reply's second byte). A host that keeps an output on has to send the firmware a
command, or take a running stream, at least every 5 s (`ours::HOST_SILENT_MS`; firmware 0.1.0 takes
about 7 s when the host stops in the middle of a stream, #470); otherwise the
firmware switches the outputs off, and ends a relay that runs. A frame that switches all off, as
at every opening, does not start that watch, so a program that is held up while its capture waits
keeps it when no output is on (#300; not run on a device). While a capture waits for its trigger that command is one
the relay refuses (`0xD3`), sent while the driver asks for nothing of the stream. The firmware's frames carry the nonce 0.

### No transfer while the stream is asked for

While a read of the stream (`0x81`) waits, nothing else may go to the analyser: no command, no read of
a reply, no control request. A transfer that meets a burst can be lost, or stop the stream for good
([measured](../../../firmware/usb3-research.md#another-transfer-beside-a-stream), #300). It is a
property of the link, not of a command, so it holds for every command that may be added.

- **The only exception is the command that starts the stream.** Its reads already wait then, but no
  burst runs before the firmware has the command.
- **A command into a quiet stream** goes through `UsbLink::speak`: the waiting reads are taken back,
  300 µs pass, then the command and its reply go, and the stream is asked for again.
- **A change of the outputs into a running stream** goes the same way, between two reads, also when
  the reads taken back had brought data ([below](#a-change-while-a-capture-runs)).
- **When a capture ends,** at its length, by the person or by an error, the reads are cancelled before
  anything is sent.
- **One owner.** The stream borrows the `Firmware` for as long as it runs, and the outputs' thread
  sends only when it can have it at once.

`driver/src/capture/tests/aside.rs` runs whole captures against a transport that panics when anything
breaks this. Another program that speaks to the analyser is not held off by it.

### The driver's side of the outputs

The driver (`driver/src/outputs.rs`, #241, slice D2, added 2026-12-24; tested against the fake
firmware and design; on a device, 2026-12-24, only the frame that switches all off at an opening has
run, and no output has been switched on) sets them between captures and, with firmware that passes
the frame on, while one runs ([below](#a-change-while-a-capture-runs)). Other firmware refuses the
frame then, 0.1.0 too: the driver offers no queue, and the engine refuses the change. It does not
keep it for later, and says that the output has to be set again once the capture has ended.

- **Offered** only with a design that reports tag 11 and settings version 1, and firmware with
  capability bit `0x10`, which switches them off when the computer goes away.
- **Values.** 1 Hz to 20 MHz and 0 to 100 percent, as for the stock analyser; anything else is
  refused with the reason. The period and the high time are rounded to the design's unit (5 ns),
  and the device list then holds what the output really does: 3 MHz is 67 units, 2.985 MHz, and at
  20 MHz (10 units) the duty moves in steps of 10 percent.
- **Confirmed.** An output counts as on only when the status gives the frame's nonce and the
  output's bit back, and as off only when it says off. A frame that is not confirmed is followed by
  one that switches all off; an off that is not confirmed is an error, the output stays listed as
  on, and the driver stops holding it on, so that the firmware's 5 s take effect.
- **Off** when the analyser is opened (which fails if that is not confirmed), closed or dropped,
  after a capture or a setting that fails, and by the firmware.
- **Held on** by a thread of the analyser's that asks for the MCU's ports (`0xD3`) once a second
  while an output is on and the analyser is idle. During a capture the stream does that and nothing is
  sent; a relay that has brought nothing for 2.5 s, as before a trigger, is sent the same command,
  which it refuses. A command beside a stream that is asked for breaks both
  ([measured](../../../firmware/application/README.md#the-input-decides-and-a-pause-makes-commands-safe-measured-later-on-2026-12-25),
  #300), and a quiet stream may begin at any moment, so the driver first takes its waiting reads back
  (`UsbLink::speak`). Leaving them to finish, as `dla_aside ... quiet` does, is no way there: a quiet
  stream finishes none. What they had brought is handed on, and then no command is needed. On a DLA-32
  Plus nothing was lost by it in 3,322 times in the middle of a stream, up to 8 channels at 250 MS/s;
  500 MS/s and 1 GS/s, and the command before a trigger itself, were not run.
- **Through a capture they stay on**: a start and a stop of the design leave them alone
  ([gateware/fast](../../../gateware/fast/README.md#the-outputs)), and the firmware switches them off
  only for the reasons above.

#### A change while a capture runs

With firmware that has capability bit `0x80` of the describe reply's second byte
(`ours::CAN_SET_OUTPUTS_RELAYING`, #470). **It ran on one DLA-32 Plus** with a trial of the next firmware
(0.0.208, 2026-12-31 to 2027-01-01): 14 captures of 60 s in six modes with a change every 100 ms, all
whole, none of 80.0 billion edges wrong, and each of the 8,190 changes seen on the pin, 17 ms after it
was asked for at most; and 100 of 100 captures changed before their trigger. A frame that does not go
out, a design that does not confirm and a change right as the capture ends were tested against the
fake firmware only. Not run on a DLA-16 Plus, from Logica's window, or in captures over 60 s.

- **What is asked for goes as one frame**, which sets all four outputs, at most every 20 ms: the
  stream stands still for about half a millisecond, and the analyser's memory has to empty again.
- **The firmware's reply** says whether the frame went out whole. If it did not, the capture ends with
  that reason, what came before is kept, and every output is switched off.
- **The design's word comes after the capture**: its status must give the last frame's nonce and
  outputs back. Until then an output that was switched off is not taken for off. If the status says
  something else, every output is switched off and the capture gets a warning; its samples are kept.
- **A change that comes as the capture ends** is made right after it. None lasts into the next capture,
  and switching all off forgets what is still queued.

**Where it differs from the stock analyser:** a running output keeps its phase across
captures; the 5 s guard; the rounding above (the stock firmware takes whole hertz and percent).

**After the computer slept.** The firmware then switched the outputs off and nobody heard it. So
when more than those 5 s lie between two commands that went through, by the wall clock (it counts
sleep, which Rust's `Instant` does not on macOS and Linux), the driver asks the design again before
it says anything of an output, and before it sends a setting: what the design says is off is listed
off and stays off. The design is asked for more than one answer and the last one counts. One that
does not answer is sent an off. The engine asks for this at every `device.list` and `session.get`
(`Device::refresh_outputs`), and the window says that an output went off and why. Against the fake
firmware and design; a sleeping computer has not been tried.

### The driver's side of the threshold

The driver (`driver/src/threshold.rs`, #241, slice D3, added 2026-12-24) sets the threshold in volts
by the voltages a design reports (tag 10), **which no design does**, or else by those measured on the
analyser's board (`design::BOARD_THRESHOLD`, #431). They were measured on one DLA-32 Plus and one
input, on 2026-12-27 and 2026-12-29: 2.5871 V less 4.375 mV for each step of the duty with sign 0, and
9.316 V less 4.382 mV with sign 1. That model offers -5.1 V to +5.1 V, with sign 0 up to 2.58 V and
sign 1 from 2.59 V, where both are measured. **Below 0.2 V and above 3.1 V the voltage is calculated
from the lines and not checked against a wire**
([bench/threshold.md](../bench/threshold.md#still-to-measure)). The DLA-16 Plus offers the same range
by lines of its own (`design::BOARD_THRESHOLD_DLA16`), measured from 0.99 to 2.01 V on one input and
calculated elsewhere ([bench/threshold.md](../bench/threshold.md#one-dla-16-plus)). On another model the driver says that
the threshold is fixed and sends duty 384 and sign 0 (`InputsSetting::UNMEASURED`), as up to Logica
0.3.0 on every model. On the DLA-32 Plus that is about 0.91 V. The driver's part ran on that DLA-32 Plus on
2026-12-29: 0.3 V to 3.0 V on one input, both ends, the first capture after a change and the signals
at the top rates were right ([bench/threshold.md](../bench/threshold.md)).

- **Offered**: the whole hundredths of a volt in the design's range, at most -5.1 V to
  +5.1 V, a little more than the stock analyser's -5 V to +5 V. Nothing is offered when a voltage in
  the range is one neither sign gives, when 1.6 V is not in it, when the duty has more than 2,048
  steps, or when settling takes more than 1 s.
- **Volts to a setting** (`ThresholdCaps::setting`): the nearest duty. Where both signs reach a
  voltage, the one with the finer steps is taken, sign 0 when they are alike. So the sign changes at
  one voltage only, where the finer line ends.
- **When none is chosen**: 1.6 V, as the stock driver.
- **What a capture says** of its threshold is the voltage the setting gives, to the hundredth: with
  steps coarser than 0.01 V not always the one asked for.
- **Settling**: a start sets the threshold at once, and sampling begins with the first credit
  ([gateware/stream](../../../gateware/stream/README.md)). When duty or sign differ from the last
  start's, or are not known (after opening, after a start that failed), the driver waits the
  settling time between the two: the report's, or 100 ms for a design that reports none. In a capture
  of several devices the others are started that much later (`Device::starts_after`), so the wait does
  not shift the DLA against them. The stock analyser takes the first 1,024 samples at
  the old threshold ([PROTOCOL.md](PROTOCOL.md)).

## The trigger

The rule of our capture design's trigger (#241, added 2026-12-23). The protocol crate's
`trigger::Trigger` is its reference. `crates/core/src/trigger.rs` has the same rule for a
trigger that Logica looks for, on every analyser (#508). The fast design's part for it
([`fast_trigger.v`](../../../gateware/fast/README.md#the-trigger)) agrees with it in simulation, and
its release build has the part in it, which ran on a DLA-32 Plus on 2026-12-23 (build 228, on the
test pattern, nothing wired: "The driver's side of the table") and on 2026-12-24 (builds 246 and
245), not yet on signals on the inputs.
The table is the settings frame's (above).

- It looks at the **samples the capture keeps** (after the divider), of **all 32 inputs**,
  whether they are captured or not.
- A sample matches a level when every condition holds. An edge compares with the kept sample
  before, so two edges in a level fall on the same sample, and the capture's first sample has no
  edge.
- A level is complete when it has counted to its count. The next one looks from the sample
  **after** it. The sample that completes the last level is the one the trigger fires on.
- A level with an edge condition counts every sample that matches. A level of low and high only
  counts each time it *becomes* true, and counts at once if it is true at the first sample it
  looks at. So a level with no condition is true once, and with a count above 1 never completes.
  The stock analyser's count was measured with edges only; for levels this is our choice.
- **What a capture that waits sends** (a start with word 11 bit 0): nothing until the trigger fires;
  then block 0 with the samples before the trigger's, 250 words of them (tag 9 says how many), and
  block 1, which begins with the trigger's sample and has flag bit 5. Index 0 is so the first of the
  samples before, not the first after the start. A stop before it fires gives an empty last block
  alone.
- **The order**: the table, then the start, then the start's first credit. A table that comes while a
  capture runs is refused and counted. The table in force stays for the next captures.
- It looks from a given sample on. The design is to look once it holds the block that comes
  before the trigger's, so from 250 times the samples in a word; an edge at that sample compares
  with the one before.

### The vectors

`cargo run -p logica-fnirsi-dla-protocol --example trigger_vectors -- <folder> [random cases]
[seed]` writes `vectors.hex` for the design's testbench: a directed set and 200 random cases, one
36-bit number a line for `$readmemh`, the kind in bits 35:32 and the value in 31:0. A case is its
lines of kind 1, 2, 3 and 4, in this order:

| Kind | Value |
|---|---|
| 1 | a word of the trigger table's frame, in order (5 words and 4 a level) |
| 2 | the first sample the trigger looks at |
| 3 | a kept sample, all 32 inputs, input 0 in bit 0; the first is sample 0 |
| 4 | the end of the case: the sample it fires on, `ffffffff` for none |
| f | the end of the file (value 0) |

At a divide above 1 the testbench gives each sample at the sample time the divide keeps, and the
opposite of every input at the others. `trigger_check
<vectors.hex> <fired>` takes a file with the sample the design fired on in each case, one a line
in hexadecimal, and compares it with the reference.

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
- Blocks held before the trigger (`StartRule::Held`): the first block can have any number, also one past
  2^31, which a reader that expects block 0 takes for an earlier one. So the block about the capture says
  the number, and the start is that block's first sample. Dropped samples that this first block speaks of
  are from before the capture and are no gap. If that block is lost, the start is **unknown** and the
  blocks missing before the first one that came are counted, but not their samples. If no block about the
  capture came, no loss before the first block can be told.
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

- What the analyser's memory holds in a Buffer mode, which is not started: blocks as they are
  sent, as in Stream, or samples packed in another way.
