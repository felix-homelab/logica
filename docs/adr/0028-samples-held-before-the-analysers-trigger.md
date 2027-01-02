# ADR 0028: The analyser's memory holds the newest blocks until the trigger

Status: accepted (2027-01-02, issue #509). The parts are built one after the other; until the last one no
released design does it and Logica does not ask for it. Buffer mode (#471), which can use the same ring,
gets ADR 0029.

## Context

With our FPGA design, a capture that waits for the analyser's trigger keeps 250 words of samples from
before it, and Logica shows 32 samples: 128 ns of 8 channels at 250 MS/s. The cause of what the trigger
found is usually earlier. The analyser has 512 MiB of memory, which a stream uses only to take up what
USB does not carry at once.

While such a capture waits, its samples are packed in blocks of 1,024 bytes
([packed-stream.md](../../devices/fnirsi-dla/docs/packed-stream.md)). A block holds 250 words of samples
or up to 131,072, and can be read without the ones before it.

## Decision

**While a capture waits, every block goes into the analyser's memory and none to the computer. What is
too old is dropped, a whole block at a time. When the trigger fires, the design says the trigger's sample
number in a block of its own, then sends the held blocks, oldest first, and goes on as a stream. Logica
cuts to the sample.**

- **Two limits decide what is too old**, and the first one reached drops the oldest block. *Room:* at
  most three quarters of the memory, so that the last quarter takes up what comes while the held part is
  sent. *Time:* 16 times in the time asked for, the design notes which block is being written, and drops
  what is older than the note 16 notes back.
- **The time kept is noted by the block that is being written, so that it is never less than asked for.**
  Every block before a note was whole at that moment. At the most a sixteenth of the time and one block
  more is kept.
- **Dropping moves a pointer.** No command goes to the memory, so waiting is the lightest work it has.
- **A block about the capture carries the trigger's number, because packed samples cannot be moved.** It
  holds no samples and is marked by flag bits 2 and 6 together, which every reader from before refuses.
  It comes before the samples, so Logica can cut at once. While the capture waits it also says how far
  the trigger is and how much of the time is there.
- **The trigger looks from the first sample on.** One that fires before the time asked for has passed
  starts the capture at once, and the capture says how much it kept.
- **A stop while waiting sends what is held,** with the state "stopped".
- **Without a calibrated memory** the design does not report the ring (tag 17), and the 250 words of today
  stay.
- **The person chooses the length before the trigger and the length after it.** Both share the memory. At
  the doubled rates (#525) not every signal is certain to fit, and Logica says before the start what is
  certain. When the memory is full it ends the capture early, with a note.
- **A start asks for it** with two more words; without them the design works as before.

## Alternatives

- **By room only, worked out by Logica.** About 130 LUTs fewer, and also never too little. But a quiet
  signal would then fill the room: 403 MB to send where 2 MB hold the 2 s asked for. It stays possible: a
  time of 0 in the start means this.
- **Samples unpacked in the ring,** cut to the sample in the design. A second layout to read, no
  checksum, and 1.6 s of everyday signals where packed blocks hold 5 to 21 s.
- **A block that begins at the trigger's word and says the place in it.** Little new logic, but the
  number is known only after all that was held, up to 403 MB, and that word can be one that was dropped.
- **The trigger's number in the status words.** They exist, but the firmware cannot ask the design while
  it passes a stream on.
- **Flag bit 7 for the block about the capture.** It is the last free one, and Buffer mode needs it to
  say which half of the channels a block holds.
- **Logica alone looks for the trigger** (#508). That exists beside this one. It needs every sample over
  USB while it waits; this does not.

## Consequences

- Any signal keeps at least 1.6 s at today's top rates, everyday buses 5 to 21 s and a quiet signal about
  7 minutes [calculated, #509].
- Every such capture lives in the memory, where most blocks go past it today. A fault of the memory would
  show as a gap, because each block has a checksum.
- A capture's first block can have any number, also one past 2^31 after 72 minutes of waiting at 512 MB/s.
  A reader has to be told the number; the block about the capture does that.
- Nothing breaks. Logica 0.4.0 and 0.5.0 and the firmware 0.1.0 and 0.1.1 read a report with the new field
  as if it were not there, and send 12 words. The interface number stays 2.
- The driver has to read on after a stop, where today it stops reading first.
- `.lacap`, the command API, MCP and the command line do not change with this record. The length before the
  trigger in the API belongs to #508.
