# The bootloader: design

**Status: the maintainer said "go ahead" on 2026-12-09, and it is being built in the order
given under [Will it fit](#will-it-fit).** Building it is decided, and the maintainer installed
it on their own DLA-32 Plus on 2026-12-09; offering it to anyone is not decided (see
[Decisions](#decisions)). What is built, and what has run on that analyser, is in
[README.md](README.md). The facts it
rests on are in [bootloader-research.md](../bootloader-research.md); where it needs a fact that
nobody has measured, it says so and names the measurement. Offering a bootloader to anyone needs
a decision record first.

## What it is for

A bootloader of our own at the start of the CH569's code flash, so that the analyser can later
run our MCU firmware and FPGA design, and can always be brought back with the case closed.

It must:

1. **Run FNIRSI's application unchanged.** The first thing it replaces is only FNIRSI's
   bootloader. An analyser with our bootloader and FNIRSI's firmware 1.1 behaves as before.
2. **Never start an image that is not whole.** After a power cut at any moment the analyser
   holds the old image, the new image, or waits in the bootloader.
3. **Be reachable over USB whenever it does not start the application**, with no driver to
   install by hand on Windows.
4. **Stay small and stay put.** It is 4 KiB and is meant to be installed once. What can change
   lives outside it.

It does not: check signatures (the analyser is opened with a screwdriver), keep a second copy of
the application, or talk USB 3.

## The main idea: the check at start carries the safety

The open project's bootloader, and the skeleton, make an update safe by the *order* of the
writes: the first word last. That puts the knowledge of what an image is into the bootloader (an
image state machine, a 4 KiB buffer for the FPGA image's first sector), and it protects only
against an update that stops, not against flash that went bad.

This design turns it round:

- A **commit record** says which application is installed: its length and its CRC-32. The
  bootloader checks the application against the record **at every start** and starts nothing
  that does not match.
- Because of that, the update commands need no order and no state. They are plain flash
  operations: erase a sector, program a page, give the CRC of a range. The host decides the
  order. Whatever the host does, and wherever it stops, an application that is not the committed
  one is not started.
- The record is written by the bootloader itself, and only after **it** has computed the CRC of
  what is in the flash. A host cannot commit an image that is not there.

The bootloader gets smaller (no image state, no buffer) and the guarantee gets stronger. It is
also what lets FNIRSI's application, which has no header, be checked: its record is made when it
is installed.

## Flash layout

Unchanged from what the board's software uses today, with one sector taken for the record.

| Range | Contents |
|---|---|
| `0x00000`–`0x00FFF` | the bootloader |
| `0x01000`–`0x63FFF` | the application (was: up to `0x64FFF`); its last sector, `0x63000`–`0x63FFF`, is where a new bootloader waits while it is installed |
| `0x64000`–`0x64FFF` | **the commit records** (new) |
| `0x65000`–`0x65FFF` | left alone (the open project's application keeps marks here) |
| `0x66000`–`0x66FFF` | the settings block; byte 4 is the boot selection |
| `0x67000`–`0x6EFFF` | left alone; whether FNIRSI's application uses any of it is not known |
| `0x6F000`–`0x6FFFF` | the factory block; never written |

The record sector is the last one of the application's range because that range is the only one
known to be free: FNIRSI's application ends at `0xCE98`.

**To establish before it is fixed:** that FNIRSI's application writes nothing between `0x0D000`
and `0x65FFF`. Its settings and factory routines are traced; the rest of its start-up routine is
not ([mcu-firmware.md](../../devices/fnirsi-dla/docs/mcu-firmware.md), "Still open", 3).

### The commit records

The sector is a log. A record is 16 bytes and is appended to the first erased slot; the last
record whose own check is right is the one in force. The sector is erased only when it is full
(256 records); the new record is then the first one of the erased sector.

| Bytes | Field |
|---|---|
| 0–3 | length of the application in bytes |
| 4–7 | CRC-32 of the application |
| 8 | kind: 1 FNIRSI's application, 2 ours |
| 9 | flags: bit 0 "the FPGA image is whole", bit 1 "start the watchdog before the jump" |
| 10–11 | zero |
| 12–15 | CRC-32 of bytes 0–11 |

- No record in force, or a record that the application does not match: the bootloader waits.
- "The FPGA image is whole" is cleared by committing a record without it before U38 is touched,
  and set again by a new record after the image has been verified. An FPGA update that stops
  therefore also ends in the bootloader, where the host sees it and repeats it. The bootloader
  does not read the FPGA image at start: 740 KiB over a bit-banged bus is too slow.
- A power cut while a record is appended leaves a record with a wrong check, which is skipped.
  A power cut while the full sector is erased leaves no record: the bootloader waits, and the
  host commits again without writing the application. (To be shown by the simulator test.)

## The start decision

In this order; the first that applies wins.

1. The reset came from the watchdog → wait in the bootloader.
2. `R8_GLOB_RESET_KEEP` holds the stay mark → clear it and wait. This is how our own firmware
   asks for the bootloader, with no flash write. The mark must not be `0xFA` or `0xFC`, which
   FNIRSI's application keeps there for the model.
3. The boot selection byte at `0x66004` is 1 → wait. This is how FNIRSI's application asks.
4. No commit record in force, or the application does not match it → wait.
5. The record says the FPGA image is not whole → wait.
6. If the record asks for it, start the watchdog. Jump to `0x1000`.

The CRC is computed over what the flash holds, read through the flash registers, with the same
routine that checks a range for the host. Reading the application as memory would be less code,
but the chip runs the first part of the code from a copy in RAM, and a copy is not what has to
be checked.

**To measure:** how long the check takes (FNIRSI's application is 48 KiB; ours may be several
times that), and that a software reset copies the code into RAM again, so that what runs is what
was checked.

**Not in the first version:** a count of failed starts for our own firmware. It needs the
application's cooperation and is added with our firmware, in the reserved flag bits.

**Recommended for decision 4 of the research note (wait for a host at every power-on): no.** It
slows every start and shows Windows two devices at each plug-in, for a case (a hung FNIRSI
application whose CRC is right) that the check above makes unlikely and that SW4 still covers.

## USB

- USB 2 high speed, polled, one vendor interface, commands out on `0x02`, 64-byte replies in on
  `0x82`, as in the skeleton.
- **A product ID of our own** for the bootloader, with **Microsoft OS 2.0 descriptors**, so that
  Windows binds WinUSB by itself and WCH's installed driver does not claim the device. **The
  descriptors are built** (USB 2.01, BOS, compatible ID `WINUSB`; about 200 bytes) and not yet
  tried on Windows; a device interface GUID is not in them. Recommended source (decision 3): an ID from pid.codes (`1209:xxxx`), which gives
  them to open projects; until one is assigned, development uses `1a86:5537`.
- A serial number string from the chip's unique ID, so that two analysers can be told apart.
  **To find:** where the CH569 keeps its ID and whether it can be read without the factory
  bootloader. **Not built: the fact is missing, and 24 bytes are left.** What is built instead is a fixed
  serial number, "1337" on every unit: it does not tell two analysers apart, but Windows knows
  the analyser again on every USB port and keeps the driver it was given.

## Commands

A command is `0x0A`, a command byte and its arguments; the reply is 64 bytes: `0x0A`, the
command byte, a status (1 done; 0 refused, with a reason in byte 3), then the result. The three
commands FNIRSI's application and the existing tools rely on keep their numbers and meaning.

| Command | Meaning |
|---|---|
| `0x81` version | as today; byte 9 is 2 for this bootloader |
| `0x89` boot selection | as today: stores byte 4 of the settings block |
| `0x90` restart | as today, no reply |
| `0xC0` describe | bootloader and protocol version, what it can do, why it did not start the application (which rule above), the record in force. The JEDEC ID of U38 was planned here and is left out for size |
| `0xC1` erase | memory, address: erases one 4 KiB sector |
| `0xC2` program | memory, address, length, data: programs up to 256 bytes inside one page, reads them back and compares the CRC-32 |
| `0xC3` check | memory, address, length: the CRC-32 of the range |
| `0xC4` commit | length, CRC-32, kind, flags: computes the CRC of the application itself and appends the record if it matches |
| `0xC5` replace the bootloader | length, CRC-32: see below |

Memory 0 is the code flash, memory 1 is U38. Addresses and lengths are whole 32-bit words,
because that is how the chip reads and writes its flash: the host fills an image up to a
multiple of 4 bytes with `0xFF`, and the record holds that length. The bytes of each command
are in the head of `src/commands.rs`.

- **Bounds are in the flash routine, not in the commands.** Code flash: erase and program only
  inside `0x01000`–`0x63FFF`; the record sector only through `0xC4`, the settings sector only
  through `0x89`, sector 0 only through `0xC5`, the factory block never. U38: any address inside
  the part.
- There is no command that reads flash contents out. The CRC is enough to verify, and the
  bootloader is then not a way to read anything off a device.
- FNIRSI's image commands (`0x82`, `0x83`, `0x85`, `0x86`) are not answered. FNIRSI's updater
  therefore does not work against this bootloader; ours does the same job with FNIRSI's file.
  This is a consequence to state plainly in the app.

The wire format goes into `devices/fnirsi-dla/protocol` as a `no_std` module, so the host and
the bootloader share one definition (ADR 0012).

## An update, as the host does it

An application and an FPGA image only work as a pair, so both go in one order with one commit at
the end (`devices/fnirsi-dla/driver/src/boot/update.rs`). The host first compares both with
`0xC3` and leaves out what the analyser holds already.

| Step | A power cut, a failed write or a stopped host leaves |
|---|---|
| 1. If U38 differs: `0xC4` with the **present** application, its own flags and "FPGA whole" cleared | before the record is in: the old pair starts, or the bootloader waits for want of a record if the full sector was just erased. After: it waits, "FPGA image not whole" |
| 2. Erase and program U38, `0xC3` over it | it waits, same reason |
| 3. Erase and program the application, `0xC3` over it | it waits: the application does not match its record |
| 4. **One** `0xC4`: the new application, "FPGA whole", the flags of its kind | it waits, or the new pair starts once the record is in |
| 5. `0x89` if the boot selection says stay, `0x90` | the new pair starts, or it waits because it was asked to |

Step 1 is left out when no record is in force or the flash does not hold the application it
describes: the bootloader waits already. If the application written in step 3 is the one that
old record describes, it starts as soon as it is whole; U38 is right by then. In no state does a
new application start with an old FPGA image or the reverse, and the way on is always to run the
update again. Until December 2026 the host wrote the application first and committed it before it
touched U38, which left a moment in which a mismatched pair could start (#240).

When U38 reads as all ones or all zeros although the record in force vouches for an image in it,
the host refuses before step 1: a load over USB can leave the flash asleep, and it then takes no
write (`devices/fnirsi-dla/docs/package.md`).

An application alone (the flasher's `install`): step 3 and step 4, where the new record keeps what
the old one says about the FPGA image.

## Replacing the bootloader itself

Rare, and the only operation that can leave an analyser without a bootloader of ours.

The host programs the new bootloader into `0x63000`–`0x63FFF`, the last sector of the
application's part, with the ordinary erase and program commands, and sends `0xC5` with its
length and CRC-32. The bootloader checks the CRC-32 and the mark `LGCA` there, and only then
erases sector 0 and programs it **from the end, the first 256-byte page last**. The code that
does this runs from RAM, like all of the bootloader. An application shorter than `0x62000`
bytes is not touched by this and still starts afterwards.

The first design collected the new bootloader in RAM. Built that way it was about 250 bytes
larger and did not fit; from the flash it reuses the read, the CRC and the checked program that
are there anyway.

Between the erase and the last program, sector 0 holds no whole bootloader. If the chip's own
factory bootloader starts by itself when the start of the code flash is empty, a power cut in
that time leaves a way back over USB; if not, it means opening the case for SW4. A cut while
the first page itself is being programmed can leave a start that is neither empty nor whole.

**To measure before it is offered** (questions 1 and 6 of the research note): that the factory
bootloader really starts by itself on this board when the first 16 bytes are empty, and what its
erase covers. Without that, a power cut during `0xC5` means opening the case for SW4.

**To find out:** whether the write-protect field of the configuration word can lock sector 0
against everything but `0xC5` (question 2). If it can, a wild application cannot damage the
bootloader.

## Will it fit

Measured so far (2026-12-09), each step built and tested on the computer:

| Step | Image | Left |
|---|---|---|
| The size trial: start-up, USB 2, code flash, an image update with the first word last | 3,000 | 1,096 |
| 1 and 2: commit records, the check at start, the plain commands, the stay mark, the watchdog flag; the image update taken out | 3,620 | 476 |
| 3: U38 as memory 1 | 4,036 | 60 |
| Size work: one routine for erase and program of the code flash, the command arguments read once, our own `memset` | 3,744 | 352 |
| 4 and 5: Microsoft OS 2.0 descriptors, `0xC5`, the command code kept out of line | 4,044 | 52 |
| A fixed serial number string, "1337" | 4,072 | 24 |
| Time between two commands to U38 (0.1.1) | 4,092 | 4 |

**It fits, without the serial number.** The estimates were 450 bytes for U38 (it cost 416), 150
for the descriptors (about 200) and 250 for `0xC5` (about 350 as built, from the flash; about
600 from RAM, which is why that design was given up). What paid for it: 292 bytes of size work,
and about 270 from stopping the compiler from inlining the commands into `main`.

24 bytes are left. The serial number from the chip's ID (step 6) is not built; it needs a fact
first and then room; a fixed one, "1337", stands in for it. If something more is needed, the order in which things leave the 4 KiB stays: replacing
the bootloader becomes a small application of ours that carries the new bootloader (the open
project's way), then U38 moves into a helper loaded into RAM, which needs a fact we do not have
(whether code can run from `RAMX`).

What never leaves: the check at start, the code flash commands, and USB. Those are what bring an
analyser back.

## Recovery, from the mildest to the last resort

| Situation | Way back |
|---|---|
| An update stopped, or the application is damaged | the bootloader waits by itself; the host repeats the update |
| Our own firmware hangs | the watchdog resets it and the bootloader waits |
| The application runs but the host wants the bootloader | `0x89` and `0x90` to the application, as today |
| FNIRSI's application hangs at every start | SW4 at power-on (case open), then the factory bootloader |
| Replacing the bootloader was cut off | the factory bootloader starts by itself (to be measured); else SW4 |
| The bootloader is damaged | SW4 and the factory bootloader |

**FNIRSI's bootloader cannot be put back** unless it was read out before, which is only possible
with the case open through the debug interface, and may not be possible at all
([DUMPING.md](../../devices/fnirsi-dla/docs/DUMPING.md)). FNIRSI's application and FPGA image
can be put back at any time from FNIRSI's package.

## The first installation

Through the chip's factory bootloader, with SW4 bridged and the case open, like the open
project. This was done on 2026-12-09 with WCHISPStudio; the two settings of that tool that
have to be right for this board, and what the download erases, are in
[README.md](README.md#on-a-device). **Recommended:** the first version documents doing it with WCH's own WCHISPTool and the
image file our build writes, so that we need no code for the factory bootloader's protocol at
first. A host of our own for that protocol comes from our own USB capture of WCH's tool, and is
needed only for recovery without WCH's tool.

## Code

```
devices/fnirsi-dla/protocol   + boot: the commands and replies, no_std, shared with the host
firmware/bootloader/src
  lib.rs       the Hardware trait, grown by U38 and the reset-surviving byte
  layout.rs    the table above, and what each command may write
  record.rs    the commit records
  check.rs     CRC-32 and the start decision
  commands.rs  the commands
  usb.rs       descriptors and control requests
  sim.rs       both flashes on the computer, with a power cut after any write
  main.rs, start.rs, ch569.rs, usb2.rs, u38.rs   the chip
```

The split of the skeleton stays: everything that decides is in the library and runs on the
computer; the chip modules only move bytes.

**Tests on the computer.** For every update sequence the host can run (application, FPGA image,
both, record renewal, bootloader replacement), cut the power after each single flash write, then
start again: the device must start the old application, start the new one, or wait, and a
repeated update must then succeed. Also: every command with every address just inside and just
outside its bounds; a flash with a stuck bit; a host that sends the commands in the wrong order.

**CI** builds the image for the chip and fails over 4,096 bytes. That is a new job and a new
required check.

## On the host

Built so far: the wire format (`devices/fnirsi-dla/protocol/src/boot.rs`, `core` only; the
replace command `0xC5` is not in it yet), the update logic over a small link trait
(`devices/fnirsi-dla/driver/src/boot.rs`) and a standalone flasher
(`devices/fnirsi-dla/driver/examples/dla_boot.rs`, [README.md](README.md#the-flasher)). It has
not run against a device. The logic is tested against the bootloader's own command code on its
simulated flash (the `sim` feature of this crate).

What the host does beyond the steps above:

- It sends nothing that changes flash until `0x81` has answered with byte 9 equal to 2 and `0xC0`
  with protocol version 1; the type that can send erase, program, check and commit is made only
  by that check.
- It checks the whole range with `0xC3` after writing and compares it with its own CRC-32 before
  it commits; a difference ends the update without a commit.
- An application installed alone keeps the "FPGA whole" flag of the record in force, so that it
  does not claim that an FPGA image is whole when an FPGA update had stopped.
- The watchdog flag follows the kind of application and is never taken over from the record in
  force. A flag that was kept would start FNIRSI's application, put back after ours, with a
  watchdog that it may not feed, and it would be reset at every start.

Still fixed by the rules of this repository: updating is a command in the engine first (ADR
0001); it is started and confirmed by the person in the app and is never available through MCP;
the app says which bootloader and firmware it finds and keeps working with FNIRSI's. The
flasher is not that command.

## What has to be measured on a device, in this order

Where this stands on 2026-12-10 ([README.md](README.md#on-a-device)): the bootloader is
installed (step 2), it starts FNIRSI's application, and an application update and a
replacement of the bootloader (`0xC5`, part of step 5) have run without a power cut. Not done:
step 1 (nothing records that the factory analyser's configuration word was read before the
installation), the power-cut cases of step 4, an FPGA image update, the factory bootloader
with an empty first page, and step 6.

The first step on a device is already the one that cannot be undone: installing any bootloader
erases FNIRSI's. Everything before that is done on the computer.

1. Before installing: the configuration word of the factory analyser, read through the factory
   bootloader (question 3). It decides whether the debug interface or read protection is in the
   way of anything.
2. Install. Does it enumerate; does it start FNIRSI's application; does a capture work.
3. Does the check at start see what the flash holds after a software reset.
4. An update of the application and of the FPGA image, with the power pulled at chosen moments.
5. The factory bootloader with an empty first page (question 1), then `0xC5`.
6. The write-protect field (question 2), only once 5 works, because a mistake there needs SW4.

## Decisions

The maintainer's "go ahead" of 2026-12-09 covers the first; the third and fourth are built as
recommended and can still be changed; the second and fifth are open and only matter before
anything is installed.

1. **Go ahead on this design?** In particular the commit record and that FNIRSI's updater no
   longer works against our bootloader.
2. **Back up FNIRSI's bootloader first, or accept losing it** (decision 2 of the research note).
   This design does not need it.
3. **The USB ID**: apply to pid.codes, as recommended above?
4. **No wait for a host at power-on**, as recommended above?
5. **Which analyser** is the first to get it, given that step 2 cannot be undone.
