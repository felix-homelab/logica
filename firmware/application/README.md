# The firmware

It supports the DLA-16 Plus and the DLA-32 Plus. It has run on one DLA-32 Plus and, as a trial build,
on one DLA-16 Plus. With the FPGA
design of its package it captures on USB 3; [the page for owners](../../docs/user/dla-firmware.md) says
what was tried. This is Logica's own firmware for the CH569 of the FNIRSI DLA-16/32
Plus: the application that [our bootloader](../bootloader/README.md) starts. Where it is going,
and in which order, is in [the firmware note](../README.md).

FNIRSI's firmware is put back at any time through the bootloader, from FNIRSI's file, with
"Update firmware…" in the app (ADR 0016).

## What it does today

- **Starts under our bootloader.** It is linked at `0x1000`, where the bootloader enters the
  application, and is installed and committed like any application, with the record's kind
  "ours".
- **Starts on USB 3 and falls back to USB 2 by itself** (`src/link.rs`;
  [the rules](#which-usb-link-it-is-on)). Seen on 2026-12-25 after a restart at a USB 3 port
  ([below](#installed-on-2026-12-25-what-ran)); the fallback has not run on a device.
- **Answers on USB 2**, high speed, polled, with the bootloader's descriptors: the same IDs,
  commands out on `0x02`, 64-byte replies in on `0x82`. A computer so sees one device before
  and after the firmware starts and keeps the driver it has for it.
- **Has a serial number of its own**, on USB 2 and USB 3 alike: ten decimal digits, computed from
  the chip's eight-byte ID ([how](#the-serial-number)), which is read once at the start before USB
  (`src/serial.rs`). It only reads. If the flash cannot be read, or the ID is all `00` or all `FF`,
  it reports no serial number rather than one that every unit shares. Where the ID lies is a fact
  from another project's code (`PROVENANCE.md`). A serial number was there on the maintainer's
  analyser on USB 2 and USB 3, the same on both (2026-12-24,
  [below](#installed-on-2026-12-24-what-ran)); that image still gave the ID itself, as 16 hex
  digits. The bootloader still says `1337`, so an analyser changes its serial number while it is in
  the bootloader, and Logica finds it again by its USB port. To Windows the new number is a new
  device, which gets its driver by itself where nothing else claims the ID (not tried).
- **Sets the design's light and keeps outputs from being left on** (`src/commands/watch.rs`), only
  for a design that reports tag 12. It asks the design for its report itself, with the HSPI block,
  and leaves the block as it was. It is in the image installed on 2026-12-24, and the fast design's
  release builds, which have the light's and the outputs' part, ran beside it; nobody has seen the
  light, and no output was switched on
  ([gateware/fast](../../gateware/fast/README.md#the-release-build-on-a-device)). An exchange with a
  design that does not answer holds the loop up for about 12 ms, which a USB 3 link that trains does
  not bear, so nothing is sent from the start of USB 3 until the computer has set the device up and
  has either sent a command or had a second more. What is due waits, or goes out between two links.
  - Light: white (ready) on USB 3 with a design that can capture, yellow on USB 2, red for a
    fault (memory not calibrated, or no width left to offer; asked again for some seconds, as
    the memory takes a moment to calibrate). Nothing is sent while the host has the block, and
    nothing before a computer has set the device up, so with power only the design's own colour
    stays.
  - All outputs off when the stay on USB 3 ends (told to leave, link lost), when the computer
    sets the device up on either link, before a restart or the way into the bootloader,
    and when the host is silent for 5 s after it sent an outputs frame that switched one on.
    A
    frame that switches all off, as the driver sends at every opening, does not count, and after
    an output was on it counts as off once the host has read a status that says so of the very
    frame that switched it off. So a program that is held up for longer while its capture waits
    for a trigger loses it only with an output on (#300; until then with none on as well, which
    the bench saw on 2026-12-24). **So a host that keeps
    an output on must send a command or take a running stream at least every 5 s.** While a
    capture waits for its trigger there is no stream, so it has to send one the relay refuses
    (`0xD3` will do; `0xD0` would end the relay), and while it is on its way must not ask for the
    stream (#300). The driver does so every 2.5 s. A
    running relay is ended and its endpoint halted before "off" goes out. A command that ends a
    relay another program left behind switches the outputs off too. The design's status has to
    say that nothing is on; otherwise the frame is sent again every 100 ms, for as long as the
    host may have had one on. A program that reads its relay or speaks while it is quiet is
    heard, so the 5 s never end its capture; one that does neither for 5 s with an output on
    loses the relay and the outputs. In firmware 0.1.0 it took longer during a capture: 7.2 s with
    the program frozen and 7.1 s with it killed (on a DLA-32 Plus, one try each,
    [2026-12-31](#the-pwm-outputs-on-a-device-2026-12-31)), since
    giving up a stream that nobody took for 2 s counted as a word of the computer. And while a relay
    had nothing to send, each millisecond was counted a little late: 5.6 s in the emulator, not
    measured on a device. Both are changed since (#470): 5.0 s in the emulator, and on the device with
    a trial image in 6 of 6 tries, 3 frozen and 3 killed.
- **Says what it is.** The version request `0x81`, which FNIRSI's firmware and both
  bootloaders answer too, is answered with 3 in byte 9, where our bootloader has 2. The
  describe command `0xD0` gives the firmware's version, the analyser's model and the USB link.
  With bit 5 of byte 12 it also says in byte 13 what it knows of the design and in byte 14 why
  it is on USB 2 ([below](#what-describe-says-of-the-design-and-of-usb-2)). Byte 15 is 1 when the last
  relay ended because of a lost frame.
- **Reads the model** from the factory block of the code flash, the way FNIRSI's firmware does
  ([mcu-firmware.md](../../devices/fnirsi-dla/docs/mcu-firmware.md), "Model selection"). On
  any other model than the DLA-32 Plus and the DLA-16 Plus, and when the block cannot be read, it
  drives no line of the board and gives the FPGA no supply, as it does not know what the pins
  reach there. The byte is passed on as it is, USB answers, and describe says why (6 in byte 13).
  The commands that would switch the supply on, load a design or drive a line (`0xD2`, `0xD4` to
  `0xD7`) are refused with 9; the way into the bootloader stays open. Tested on the computer and
  in the emulator, not on a device (#454).
- **Goes back to the bootloader when asked**, without a flash write: `0xD1`, or the pair a
  host uses for FNIRSI's firmware, boot selection `0x89 01` and restart `0x90`. It leaves the
  bootloader's stay mark in the byte that survives a reset; the bootloader then waits and says
  that the firmware asked. Before every restart the firmware takes the FPGA's supply away and
  wakes the flash U38: a load over USB leaves it asleep, the bootloader does not wake it, and a
  flash that sleeps ignores every write (#240, fault 3).
- **Switches the FPGA's supply.** It is on from the start, as with FNIRSI's firmware, so the
  FPGA loads the image in its flash and its JTAG port answers: a design can be loaded from
  the bench while this firmware runs, which it cannot while the bootloader waits. `0xD2`
  switches the supply off, on, or off and on again; the last makes the FPGA load its image
  anew, for example after the bootloader has written another one, with no unplugging.
  Describe says whether the supply is on.
- **Reads its ports and sets single lines to the FPGA**, for finding out on the bench which
  MCU pin reaches which FPGA pin: `0xD3` gives the levels at ports A and B and which pins the
  MCU drives; `0xD4` makes one line an input, pulls it up or down, or drives it. Any line to
  the FPGA can be pulled, because the MCU's weak resistors cannot fight a pin that drives.
  Only the six lines the MCU drives in every design (PA9, PA10, PA11, PA21, PB22, PB23) can
  be driven, and only while the FPGA has its supply. Every other pin is refused, with the
  reason in the reply. With the JTAG reader of the bench on the FPGA's side, pulling one MCU
  pin and seeing which FPGA pin follows gives the board's wiring without opening anything.
- **Tries the bus between the FPGA and its flash**, for finding out whether the MCU can give
  the FPGA an image in the flash's place ([the firmware note](../README.md)). The MCU's pins
  PA12 to PA15 are on that bus. `0xD5` talks to the flash U38 while the FPGA has no supply:
  it reads its ID, sends it into deep power-down (it then ignores everything but the release,
  until it loses power) or releases it. `0xD6` switches the FPGA's supply off and on and
  listens while the FPGA starts, driving nothing on the bus: the first bits each way, how
  often and how long the flash is selected, and the clock edges. Nothing is written to the
  flash by either.
- **Loads an FPGA image over USB without writing the flash** (`0xD7`). It switches the FPGA's
  supply off, sends the flash into deep power-down, makes its SPI0 block a slave on the
  flash's bus and switches the supply on: the FPGA then asks for its image as always, and the
  MCU answers in the flash's place with the image the computer sends meanwhile. The image
  passes through 60 KiB of memory, so the computer has to keep up with the FPGA's 400,000
  bytes a second; the reply says how it ended and what was counted. The flash keeps its own
  image and stays asleep. It is woken before the FPGA next gets its supply from the firmware
  (`0xD2`) and whenever the firmware starts, so `supply reload` or unplugging brings the
  flash's image back. It has loaded our blink design on a device
  ([below](#loading-an-image-over-usb-2026-12-14)).
- **Reads out the USB 3 block** (`0xD8`): eight of its registers as they read, changing
  nothing. It was the first tool for writing a USB 3 device of our own
  ([usb3-research.md](../usb3-research.md#read-on-a-device)); the firmware now runs the block
  itself (below).
- **Tries the USB 3 link** (`0xD9`, and `0xDA` for what it saw). A device is never on USB 2
  and USB 3 at once, so for a try the firmware answers, leaves USB 2, switches the USB 3
  block on, does what the link asks of firmware for up to 5 s, switches the block off and
  comes back on USB 2. Asked to, the control endpoint answers, so that the computer
  enumerates the device. Asked to stay, it goes to USB 3 as at its start; asked to leave, it
  stays on USB 2 until it is told to stay on USB 3 or is unplugged. Asked for a survey, it brings the link up several times in a row and notes how
  each start went. After a try it stays on USB 2 too. On USB 3 it sends a test pattern on a stream endpoint when asked
  (`0xDB`), for measuring how fast data leaves. Written new and polled, without interrupts ([below](#the-usb-3-link-2026-12-14)). If the computer does not
  speak to the analyser within 3 s of USB 2 being on again, the firmware resets the chip;
  what the try saw is kept through that.
- **Receives frames from the FPGA, for the bench** (`0xDC`). It runs on the analyser
  ([below](#the-link-to-the-fpga-2026-12-15)). The host switches the chip's
  HSPI block on to receive and names its two configuration bytes; the firmware then gives
  the FPGA one credit after the other (a change of PB23), waits for the frame each brings
  and checks it: what the block says of it (CRC, number, overflow), that its count follows
  the one before, and its payload words. The frames are those of our send design
  ([gateware/send](../../gateware/send/README.md)). It can also give many credits at once
  and count the frames that come back to back, which is how the link's speed and what the
  block does between frames are found out. The host can also read the block's
  registers and the two receive buffers, and write the registers that cannot do harm: not
  the buffers' addresses, not the interrupt enables, not the bit that sends a frame. Polled,
  without interrupts. The block goes off before the FPGA loses its supply. What the block
  needs is in [hspi-research.md](../hspi-research.md); this command is how it gets tried.
  It can also send frames to the FPGA (`0xDC` with 7 to 9) as the datasheet's procedure has
  it: the words in a send buffer of 256 words in RAMX, both address and length registers and
  both free-bit fields set, then the block's send bit; it waits at most 10 ms for the block
  to say the frame went. A frame of up to 14 words goes in one command; a longer one is put
  into the buffer 14 words at a time and then sent. A frame that does not go in time (the
  design loaded takes none) would leave the block asking for ever, so the firmware then
  switches the block off and on again and says so. The FPGA must be ready to receive: our
  hear design ([gateware/hear](../../gateware/hear/README.md)) is, and sends each frame back
  on the next credit. The second capability byte of `0xD0` (byte 12) says that a firmware
  can send. On the analyser (2026-12-16) 6,000 frames of 1 to 256 words went to the hear
  design and came back right, and a frame the stream design did not take had the block
  switched off and on, after which it received as before.
- **Passes the FPGA's frames on over USB 3** (`0xDB` with byte 3 = 1, "relay"). It runs on
  the analyser ([below](#passing-the-fpgas-blocks-on-over-usb-3-2026-12-15)). On USB 3, with the HSPI block on and its two buffers in turn, the block
  writes each frame's 1,024-byte payload into the next slot of a ring of 48 in RAMX, and
  the stream endpoint sends bursts of up to 16 packets straight out of the ring: nothing
  is copied. A credit goes to the FPGA only once the block has been pointed at the frame's
  slot and that slot, and the 16 bytes behind it, are free; with two buffer registers at
  most two frames are on their way. Frames are counted by the block's receive number, not
  its flag, which polling can miss. With the stream design
  ([gateware/stream](../../gateware/stream/README.md)) loaded this is the capture path end
  to end, with a test pattern in place of the inputs. A frame the block finds bad is
  counted and not repeated; the host sees the gap in the blocks.
  A relay of 0 bursts has no count and runs until the host stops it, which a capture that
  runs until the person stops it needs: the relay with a count passes on at most 2^32 - 1
  packets, about 4.9 hours at the 250 MB/s of 100 MS/s on 32 channels. The host stops either
  by starting the stream endpoint again (a cleared halt); the relay ends at once and the next
  command is taken as ever. The relay's counts are 32 bits that wrap, and only their
  differences are compared, which stay within the ring; a frame's slot is followed on its own,
  as 48 slots do not divide 2^32 (`src/ring.rs`, tested from just below 2^32 across it). Bit 1
  of byte 12 of `0xD0` says that a firmware relays until stopped: the firmware installed before
  it says 0.2.0 as well and refuses 0 bursts, so the host asks the bit, not the version, and
  falls back to the relay with a count.
- **Arms the relay's next burst at once** (since 2026-12-20; measured on 2026-12-23: **it does
  not raise the relay's rate**, [below](#the-relays-short-path-and-asking-the-design)).
  When the host has taken a whole burst, another follows and its frames are all in the ring, the
  relay arms that one before it counts anything, as the test stream does: it reads the
  endpoint's register until two readings agree and at least 0.3 µs have passed since it saw the
  event (an address written sooner is at times taken bursts later, `../usb3-research.md`), writes
  the next slot's address, arms, acknowledges and tells the host, and only then does its
  bookkeeping. Otherwise it takes the long path as before. The loop looks at the stream's
  endpoint first and at the HSPI block only when no event waits. Byte 8 of `0xDB`, if sent, is
  the least time to that arming in tenths of a microsecond, for a sweep against the host's
  moments; 0 is the firmware's own 0.3 µs. Bit 3 of byte 12 of `0xD0` says that a firmware has
  this, so the host sends that byte only then. The counted relay and the relay until stopped are
  unchanged, and the counts still wrap at 2^32 (`src/ring.rs`, tested across the wrap).
- **Asks the design for its report** (`0xDC` with 10; since 2026-12-20, installed that day). It
  sends the design a describe frame (free bits 3 and one payload word 0, as the stop has: a frame
  of no words has not been tried on the block), gives one credit and waits as long as the host says, at most 100 ms. The
  reply says whether a frame came, which buffer it went to, and holds its first 56 bytes; the
  host reads the rest of a longer report from that buffer. A design from before the report
  takes the frame and sends nothing or, where a credit alone starts it, answers with a block,
  which the host refuses as not a report. One that takes no settings has the block switched off
  and on again, as any frame that does not go. Bit 2 of byte 12 of `0xD0` says that a firmware
  can; the host asks only then and otherwise keeps the fixed capabilities.
- **Feeds the watchdog**, which the bootloader starts before the firmware when the commit
  record asks for it. A firmware that hangs then ends in the bootloader.
- **Does not answer what it cannot do.** FNIRSI's request for the model name (`0x10`) gets no
  reply, so that software which knows only FNIRSI's firmware does not take this for a working
  analyser. Logica lists an analyser that runs it with its model and a badge; the release 0.2.0
  does not list it yet.
- **Carries a mark and its version** in its first bytes: `LGFW` at byte 4 and the version at
  byte 8 of the image. The bootloader's image has `LGCA` at byte 4, which is what the host
  asks of a file before it replaces the bootloader, so a firmware file is not taken for one.

The commands and their bytes are in the head of `src/commands.rs`.

## What it does not do

Sampling: the capture design in the FPGA samples the inputs and applies the threshold it is
sent; the firmware sends it frames (`0xDC` with 7 to 10: a start, a stop, the request for its
report) and passes its blocks on (the relay). The firmware has no command of its own for the
outputs, the light or a threshold: the host sends the design frames, and the firmware sends the
light and "outputs off" by itself (above). The lines it drives towards the FPGA rest low
unless the HSPI block is switched on. With FNIRSI's image in the flash, FNIRSI's design then
runs beside a firmware that, once a computer has set the device up, asks it for its report,
switches its supply off and on once when it stays silent and then says that it is silent
([below](#what-describe-says-of-the-design-and-of-usb-2)); what FNIRSI's design does with that
(its light, its outputs) has not been looked at.

## The serial number

Ten decimal digits, leading zeros kept, from the chip's eight-byte ID (#310). **The function must
never change after the first release,** because computers and Logica recognise an analyser by its
number. With all arithmetic modulo 2^64:

1. `x` is the eight bytes in the order they are read, as a little-endian number (the first byte is
   the lowest).
2. `x = (x xor (x >> 30)) * 0xBF58476D1CE4E5B9`
3. `x = (x xor (x >> 27)) * 0x94D049BB133111EB`
4. `x = x xor (x >> 31)`
5. The serial number is `x mod 10^10`, written with ten digits.

Steps 2 to 4 are the last step of the SplitMix64 generator: every bit of the ID reaches every digit,
so that chips of one batch, whose IDs may differ in a few bits only, get numbers far apart. Test
vectors, all with made-up IDs (`the_numbers_never_change` in `src/serial.rs`):

| ID, first byte first | Serial number |
|---|---|
| `01 02 03 04 05 06 07 08` | `5660805383` |
| `01 23 45 67 89 AB CD EF` | `5025903542` |
| `01 23 45 67 89 AB CD EE` | `7643895013` |
| `00 00 00 00 00 00 00 01` | `7780570806` |
| `01 00 00 00 00 00 00 00` | `7940578789` |
| `11 22 33 44 55 66 00 2A` | `0011906183` |
| all `00`, all `FF`, not readable | none |

- **Two analysers can share a number, which is unlikely:** the chance that any two do is about
  1 in 20,000 among 1,000 analysers and 1 in 200 among 10,000. It only matters when both are used
  on one computer, and for two given analysers it is 1 in 10^10. With eight digits it would be about
  1 in 200 among 1,000 and 2 in 5 among 10,000.
- **The number does not show the chip's ID,** but this is not a security feature: the function is
  public, and who has a guess at an ID can check it.
- **An analyser that had the 16 hex digits** (a firmware from before this) counts once as a new
  device: another device id in Logica, another device for Windows. The app keeps its settings by
  model, so they stay.
- One chip in 10^10 gets `0123456789`, which FNIRSI's firmware reports on every unit. Logica then
  knows it by its USB port, as it does those.

## How it is built

```
src/lib.rs       the Hardware trait: the reset-surviving byte, the restart, the FPGA's supply, waiting, the ports
src/identity.rs  the version and the model
src/fpga.rs      the FPGA's supply: on, off, off and on again
src/bus.rs       the bus between the FPGA and its flash: what is recorded while listening
src/link.rs      which USB link it is on: the start, the fallback, the last way out
src/lines.rs     which pins are lines to the FPGA, and what may be done with each
src/commands.rs  the commands
src/commands/watch.rs  the light, and outputs off when the host goes
src/commands/health.rs  what is known of the design and of why it is on USB 2
src/design.rs    what is read of a design's report, and the two frames sent to it
src/serial.rs    the serial number, and the USB descriptors that depend on the chip or the model
src/names.rs     the names on USB, and the device descriptor for USB 2
src/load.rs      an FPGA image loaded over USB: the request and how it ended
src/hspi.rs      the HSPI block: its registers, the frames and their counts
src/ring.rs      the relay's ring: which slot the next frame goes to and when it is free
src/doubt.rs     what of the link's reports and values ends a relay: only what stands
src/stall.rs     when a stream that is not taken is given up
src/events.rs    the order in which the USB 3 block's events are handled, and how a lost one is found
src/failure.rs   what is kept of a failure of the USB 3 link, and the behaviours the bench compares
src/usb2_events.rs  the order in which the USB 2 block's events are handled, and the control requests
src/usb3.rs      what a try of the USB 3 link keeps, and what a stream is to send
src/usb3_control.rs  the control requests on USB 3
src/bench.rs     the hang command of a bench build (feature `bench-hang`)
src/main.rs      the image: start-up, the command loop, the panic handler   (chip only)
src/start.rs     the first bytes of the image and the code before main      (chip only)
src/ch569.rs     registers, clock, restart, watchdog, reading the code flash, timer, supply pins (chip only)
src/usb2.rs      the USB 2 device registers                                  (chip only)
src/usb3_block.rs  the USB 3 block and the stream endpoint                   (chip only)
firmware.ld      the linker script
```

As in the bootloader, everything that decides something is in the library and does not touch
a register; the tests run it on the computer (`cargo test -p logica-dla-firmware`). One of
them hands the mark this firmware leaves to the bootloader's own start decision. The program
is built for the chip only and is empty on the computer.

```
cargo build -p logica-dla-firmware --profile firmware --target riscv32imac-unknown-none-elf
node scripts/firmware-image.mjs target/riscv32imac-unknown-none-elf/firmware/logica-dla-firmware --limit 61440 --symbols
```

An image with the record of a failure and names on USB is a little over 53,000 bytes of the 61,440 the
limit allows (2026-12-25, not installed). The one before it had 54,532 bytes: what runs only when a
link starts or stops, or a design is loaded, is no longer copied into every place that uses it. The
stream's loop, in RAM, is not touched by that. (The script prints the size of yours, and [how to
tell images apart](#two-images-that-both-say-010) lists some.) That one is on the analyser since
2026-12-25. Before it was one of 43,832 bytes, built from an older `main` ([installed on
2026-12-24](#installed-on-2026-12-24-what-ran)), and before that one of 36,556 bytes (2026-12-20,
with the relay's short path and asking the design. 35,732 with the relay until stopped, which was
installed before it; 35,136 before that, and 35,080 before a stream test whose packet count wraps
32 bits was refused as malformed). It is built for speed, where
the bootloader, in the same profile, is built for size: built for size (20,016 bytes) the stream's
loops were slow enough to miss the moments at which the host takes a burst, and a relay carried 226
to 245 MB/s where it now carries the 250 MB/s a capture at 100 MS/s gives
(firmware/usb3-research.md, "Read on a device"). The limit is what runs fast: with the memory split
this board needs, code above 64 KiB runs several times slower
([bootloader/README.md](../bootloader/README.md#on-a-device)), and the link fails above it. The
version is the DLA firmware package's own (0.1.0, ADR 0022), not the app's. The images recorded
below say 0.2.0, but for the one of 2026-12-24: they took the app's version of the time.

The flash layout, the stay mark and the USB descriptors are taken from the bootloader's
library, so the two cannot disagree. The device descriptor is not: it has names, which the
bootloader's has not (`src/names.rs`), and a test holds the rest of it against the bootloader's. The register code for the chip and the USB 2 device
(`src/ch569.rs`, `src/usb2.rs`) is a copy of the bootloader's, because the bootloader's is
part of its program and its released image is not to change for this. A crate for the chip
that both use is the way out of that. One thing is no longer the same: the order in which USB 2
events are handled ([below](#a-request-that-comes-while-the-loop-is-away)). The bootloader still has
the old one.

### Whether an image keeps up with a stream

```
node scripts/firmware-image.mjs target/riscv32imac-unknown-none-elf/firmware/logica-dla-firmware --bin fw.bin
cargo run --release -p logica-dla-emulator -- fw.bin
```

`firmware/emulator` runs the image itself on a model of the CH569: the core, the USB 3 block with
a host behind it and the HSPI block with a design behind it. It brings the image up on USB 3,
starts a relay and the test stream, and fails when fewer than 95 % of the whole bursts are
followed on the short path, when a relay is slower than frames that come at 256 MB/s, when a
burst is armed with the wrong packet, or when a command beside a stream gets no reply. Outputs
frames that are sent beside a relay must reach the design whole and as outputs frames, and a design
that takes none must end the relay. In three runs the design sends one frame with a wrong CRC: the
whole bursts before it have to come, then the endpoint has to be halted and the description has to
say why. A frame that is reported as damaged and then comes must end nothing, unless it comes to the
wrong buffer and stays there. Nor may a value of the receive sequence register that is there for a
moment only: in three runs its number and its buffer move one after the other, in both orders. It
also starts the image with a model byte it does not know and
with an empty factory block: it must answer and drive none of the MCU's port pins. With an output
on, the outputs must begin to go off 5 s after the computer's last word, whether the relay runs or
waits for a trigger, and stay on for a computer that takes each burst 1.9 s late. With no output
on, a computer that stops taking the stream must have the design told to stop 2 s later, and one
that falls silent while there is nothing to send must not. After a hot reset and after a new
configuration in the middle of a relay the design must be told to stop at once; a warm reset is
not modelled. The relay's runs are
repeated with the behaviour `quick-relay` and with bursts of five. CI runs it on every image. It is there because the relay once lost a tenth of its rate while every unit test
passed ([#356](https://github.com/felix-homelab/logica/issues/356)): each function was right, and
the loop around them was too slow.

Its times are the measured ones: 13.3 µs from a "ready" to the event at the burst's end, and
register accesses that cost 8 cycles more than an instruction to read from the USB block. A link
flag that needs no answer is raised once a burst, since that alone made the model show what a
trace on the analyser showed; which flag it is there is not known. So the model finds a loop that
is too slow and says nothing of the real link: the rates that count are the ones measured on the
analyser.

## Which USB link it is on

The firmware decides it by itself (`src/link.rs`, a state machine without registers, #240). The
times are proposals, to be set on the device.

| It is | It leaves when | And goes to |
|---|---|---|
| starting | the FPGA's supply is on (it does not wait for the FPGA) | USB 3 |
| on USB 3, nothing there that speaks USB 3 | 300 ms are over | USB 2 |
| on USB 3, not enumerated | 3 s are over | USB 2 |
| on USB 3, enumerated | the link is lost, or the computer resets it and does not set it up again in 3 s | USB 3 again, up to 3 tries that start within 5 s of the loss, then USB 2. A stay of 10 s gives the tries back |
| on USB 2, not enumerated | 5 s are over | USB 3 |
| on USB 2, enumerated, after USB 2 was once left with nobody there | 200 ms are over without a command | USB 3, once |
| on USB 2, enumerated | unplugged, or told to (`usb3 stay`), or the computer resets it and does not set it up again in 5 s | USB 3 |
| told to be on USB 2 (`usb3 leave`, or after a try) | told to stay on USB 3, or unplugged. Not enumerated in 5 s, it starts USB 2 again | USB 3 |
| not enumerated on either link while a computer keeps trying | 60 s are over | our bootloader, which waits and has a USB 2 stack of its own. Unplugging starts the firmware again |

- **Enumerated** means that the computer gave it an address and read its configuration. No
  program has to speak to it, so an analyser plugged in before Logica starts stays on USB 3.
- **A computer keeps trying** when it resets the device or sends it requests, with no pause of 20 s.
  That something speaks USB 3 at the other end is not enough: a hub, or a computer that sleeps,
  shows that too, and must not send the analyser into the bootloader.
- **The way to the bootloader** is open in every state: enumerated, it takes `0xD1`; not
  enumerated, a time limit brings the next link, and the last line ends in the bootloader. With
  nobody there it goes on alternating.
- **A computer that comes back** (it slept, or was off) often finds the analyser in one of the 5 s
  on USB 2, where it cannot capture. So after USB 2 was once left because nobody enumerated it,
  the next computer that does sees the firmware look for USB 3 once more, 200 ms after. A command
  in that time means a program uses it, and it stays.
- **Otherwise, once enumerated on USB 2 it stays there.** Plugged into a port or with a cable
  that only does USB 2, the analyser does not switch at all: the look at the start was made with
  that computer there. After a sleep, such a computer sees the analyser go and come once.
- `dla_fw load` needs USB 2, so from now on the order is `usb3 leave`, `load`, `usb3 stay`.
- `usb3 last` (`0xDA`) says what the last stay on USB 3 that had a host reported, also when the
  firmware went back to USB 3 by itself after a loss.
- On USB 2 describe says why it is there.

## What describe says of the design and of USB 2

Bit 5 of byte 12 says that bytes 13 and 14 mean something; older firmware has 0 in all three, and
a driver from before ignores them.

| Byte 13 | The design |
|---|---|
| 0 | the FPGA has no supply |
| 1 | starting: it loads its image, has not been asked yet, or the [inputs are being freed](#freeing-the-inputs-at-the-start) |
| 2 | answered with a report of interface 1 |
| 3 | silent, also after one reload |
| 4 | its report names another interface (tag 14, [packed-stream.md](../../devices/fnirsi-dla/docs/packed-stream.md)) |
| 5 | answered with something that is not a report |
| 6 | the analyser's model is not known, so the FPGA has no supply |
| 7 | its report names another model than the analyser's, so the firmware took its supply away |

| Byte 14 | On USB 2 because |
|---|---|
| 0 | on USB 3 |
| 1 | nothing answered on USB 3 |
| 2 | the USB 3 link came up and did not hold |
| 3 | it was told to (`usb3 leave`, or after a try) |

The design is asked with the light's exchanges: only once a computer has set the device up, never
while the host has the HSPI block or a link trains. A report counts at once. Silence, or an answer
that is no report, counts only from 2.5 s after the design started and three times in a row, and
never against a design that has answered since its supply came on.
A report the host asks for (`0xDC` with 10) counts too. A silent design gets its
supply switched off and on **once** for each start of the firmware; after that the firmware says
silent. There is no such reload after a command that takes the supply or the FPGA in hand (`0xD2`,
`0xD4`, `0xD5`, `0xD6`, `0xD7`), so a design loaded from the bench stays. A command that needs the
supply while the reload is under way waits for its end.

A design for the other model (tag 16; without the tag it is a DLA-32 Plus's) has its inputs on other
pins. As soon as its report says so, a relay is refused with 10, and the supply goes once the host
does not have the HSPI block. It stays off until a command or a load starts a design, which is then
looked at anew. Such a design is not sent the frame that frees the inputs (below), nor restarted for
it. The FPGA loads its design by itself, so it does run for the moment until it answers;
both models' designs drive the same pins and start with the outputs off (#454). Tested on the
computer only.

The driver turns these into the sentence in the device list and at opening (`driver/src/why.rs`);
an analyser whose design is starting, silent, of another interface, for another model or not reporting is listed as
one that cannot capture.

### Freeing the inputs at the start

An input pin that is high when the FPGA's supply comes on is held high afterwards: at rest it ignores
its wire and the threshold, and a fast signal on it may not be seen at all
([#449](https://github.com/felix-homelab/logica/issues/449)). After plugging in that is the state of
all 32 inputs, presumably because no design drives the threshold yet and the open inputs then rest
high. So the firmware
restarts the FPGA once, at the highest threshold, which pulls the pins low (`src/commands/free.rs`):

1. Once a computer is there, it asks the design for its report, from 1.8 s after the supply came on.
2. It sends a start frame with duty 0 and sign 1, the highest threshold there is, about 9.3 V. Nothing
   is captured, as sampling begins with the first credit and none is given.
3. After 0.2 s it switches the supply off, and after 0.2 s on again. The design loads anew and has its
   normal threshold from then on.

Describe says "starting" until the second start has answered, 4.15 s after plugging in instead of
about 2 s. It happens once for each start of the firmware, and once more after
the reload of a silent design. It is never done over and over: a design that stays silent is asked 16
times and then left to the check above. A design of an interface above 2 is sent nothing. The release
design has interface 2, so after the restart describe says 4 and the host asks the design itself, as
before.

Beside commands of the host:

- A host that has the link to the FPGA, or an output on, keeps the design as it is. The restart comes
  when it has left the design alone for 1 s.
- `supply off`, `supply reload` and `0xD6` have the highest threshold set first, so their own restart
  frees the inputs too. They take 0.2 s longer. With 10 s between
  `supply off` and `supply on` it still works: wires that were HIGH and came off 1 s before `supply on`
  left no input silent (one round; 25 with the firmware from before).
- A command that takes the supply or the FPGA in hand ends the firmware's own restart, as what the
  host loads next would be lost. If it comes before the design has answered, in the first 2 s, the
  inputs stay held until the next `supply reload`. Logica sends one only when asked
  (`device.reload`, which the window offers for inputs that are held), long after those first seconds.
- A command for the link during the restart waits until the supply is back, not until the design has
  loaded, about 1.9 s later. A capture sent in that time finds no design. Only a host that had the link in
  the first seconds and then left it for 1 s can meet this.

Measured on 2026-12-29 with the design `4e2f4f03` on one DLA-32 Plus, by commands from the computer
with the same two times. All 32 inputs were held before each round. The numbers are the inputs without
an edge from a 20 M steps/s signal, and the rounds; sign 0 with duty 0 was tried first and is about
2.6 V:

| The wires during the restart | Sign 1, duty 0 | Sign 0, duty 0 | Normal threshold |
|---|---|---|---|
| open | 0, 5 of 5 | 0, 12 of 12 | 24, 4 of 4 |
| LOW | 0, 5 of 5 | 0, 12 of 12 | 24, 3 of 3 |
| HIGH, then open before the supply returns | 0, 5 of 5 | 0, 12 of 12 | 24, 2 of 2 |
| HIGH until the signal begins, as an idle UART (10 k to 20 M steps/s) | not run | 0, 12 of 12 | 0, 2 of 2 |
| on a weak pull-up until the first LOW, as I2C (100 k and 400 k steps/s) | not run | 0, 6 of 6 | 0, 2 of 2 |
| **HIGH throughout, then open, then the signal** | **24, 3 of 3** | **24, 2 of 2** | 24, 1 of 1 |

- **Sign 1 frees more:** one input (IN23) whose wire rested at 1.0, 1.2 or 1.8 V through the restart came
  out free with sign 1 and held with sign 0. At 2.2 V and more it was held with both. A real signal of
  1.8 or 2.5 V was not tested, as the test board cannot switch such levels fast.
- **Known gap:** a wire above about 2 V during the restart can leave its input held, also with 2.5 V
  logic ([at a level](#an-input-at-a-level-while-plugging-in)). In these rounds the first edge of a
  3.3 V signal that drove the wires to 0 V freed them. When they came off without going LOW they stayed
  held. With sign 0, going down to 0.2 V did not free an input that had rested at 1.2 to 3.1 V. So the
  remedy is to plug in again with that wire off or at 0 V, and not to wait for a signal. **The design after
  0.1.1 closes this gap itself:** it pulls its input pins LOW for 1 us after it has started
  ([gateware/fast](../../gateware/fast/README.md#inputs-held-high)). The restart stays, for designs
  without that.
- **From outside** a held input is freed by a wire that is driven HIGH, for a millisecond or a second, and
  then switches without being let go: 0 silent in 20 of 20 rounds. A HIGH that is let go, or a LOW
  alone, did not free them. A fast signal alone is not reliable (2026-12-30, below).
- After the restart all 32 inputs read 0 V and 3.3 V right, 15 of 15 with sign 1 and 40 of 40 with
  sign 0. In the first capture that is possible, about 2.07 s after the supply returned, 1.5 V read
  HIGH and 0 V LOW, as at the normal threshold: 5 of 5 after sign 0 and 3 of 3 after sign 1.
- The shortest times that worked were 20 ms at the high threshold and 50 ms without the supply; the
  shortest cut two commands can make, about 10 ms, did not work. Duty 200 did not work either.
- Cutting the first load short does not help: the design has to run with the high threshold.

**By itself, in real pulls** (2026-12-29, one DLA-32 Plus): a trial image of this firmware, 0.0.202 with
the design `4e2f4f03`, was plugged in cold 14 times. No input was silent in the first signal, and all 32
read 0 V and 3.3 V right every time:

| The wires while plugging in | Pulls | First signal, steps/s | Silent inputs |
|---|---|---|---|
| open | 6 | 20 M (4), 8 M, 10 k | 0 |
| LOW | 4 | 20 M (3), 8 M | 0 |
| HIGH, open 0.5 s and 2 s after USB came up | 2 | 20 M | 0 |
| HIGH until the first edge, as an idle UART | 2 | 20 M, 8 M | 0 |

- With the wires open, IN2 (once IN6 too) still read HIGH at rest at a raised threshold, as a held input
  does. It saw the first signal all the same. The test board pulls IN2 up with 47 kOhm, so its wire
  rests at 2.6 to 2.8 V when the board lets it go.
- The known gap, HIGH throughout and then open, was not among the pulls. By `supply off` and
  `supply on` with the same image it left 25 inputs silent, 2 of 2 rounds, and none when the wires
  stayed HIGH until the first edge.
- Logica 0.3.1, asked right after plugging in, said that the design is still starting; the next connect
  went through (2 pulls).
- Unit tests cover the steps with a made-up chip; the emulator only checks the stream.

#### An input at a level while plugging in

Measured on 2026-12-30 on one DLA-32 Plus with firmware 0.0.203, a trial image with this restart, and the
release's design (CRC-32 `c3d1d354`). IN23 was at the level, the other wires were let go. "Held" means that
the input reads HIGH at the highest threshold and stays HIGH when its wire goes to 0 V.

| Level on IN23 | Plugged in | Restarted by command (`supply off`, 1 s, `supply on`) |
|---|---|---|
| 0 V | free, 2 of 2 | free, 3 of 3 |
| 1.2 V | free, 3 of 3 | free, 3 of 3 |
| 2.5 V | **held, 1 of 1** | free, 3 of 3 |
| 3.1 V | not run | held, 3 of 3 |
| 3.3 V | not run | held, 3 of 3 |

- **A restart by command is milder than plugging in,** so a level that is free there can still be held after
  plugging in. `supply reload` held nothing at any level, one round each.
- **IN2 was held after plugging in too,** at the 2.6 to 2.8 V of its pull-up.
- **A fast signal does not free a held input reliably.** About 0.3 s into 20 M steps/s IN23 still had no edges, 6
  of 6. After the signal it was free in 4 of 6 and held in 2; one slow pulse of 3.3 V and back to 0 V then
  freed those two. A wire driven from 3.3 V straight to 0 V freed it at once, the one time it was tried.

### The package of 0.1.0 on a device

On 2026-12-30 and 31 on one DLA-32 Plus, with the images of the release workflow's trial run (firmware
CRC-32 `4fd0ac6c`, design `c3d1d354`), installed through Logica 0.4.0's window. One input of the test analyser
was recorded but not judged, so 31 inputs were compared at 32 channels, and one in the 12-hour run's part
with 2 channels.

| What | Result |
|---|---|
| 2 channels at 1 GS/s, 4 at 500 MS/s, 8 at 250, 16 at 125, 32 at 50, 8 s each; ten lower rates, 3 s each | no drop, no wrong edge |
| **12 hours in a row,** streams at 24 M steps/s: 32 channels at 50 MS/s for 4.5 h, 8 at 250 for 2 h, 16 at 125 for 1 h, 4 at 500 and 2 at 1 GS/s for 45 min each; then 363 captures with random settings in 3 h | no finding, no drop reported; every input's edges compared every 10 s |
| Triggers on an edge, 4 to 32 channels, up to 500 MS/s | 39 of 39 |
| Triggers at 1 GS/s, 1 and 2 channels: edges, levels, an input that is not captured, a wait for a single edge | 208 of 208 captures right. With the input that is not captured (20), the moment of the trigger cannot be seen in the data |
| Triggers at 1, 2 and 5 MS/s, 1 to 32 channels | 72 of 72 |
| 2 to 16 trigger levels in turn, the signal stepped by the program | 24 of 24, at the last step and not before |
| Short captures with changing settings, some stopped early or while waiting for the trigger | 240 of 240 |
| The FPGA restarted by command with signals running | 20 of 20, all 32 inputs right in the first capture |
| Threshold on IN23 | 0.8, 1.5, 2.2 and 2.9 V met within 9 mV |
| All wires switching between 0 and 3.3 V | every edge right at 0.9 to 2.0 V. At 0.5, 2.5 and 2.9 V extra short pulses, no edge missing |
| Cold starts | 10 of 10, ready after 4.2 to 4.3 s, no silent input |
| The cable pulled while Logica 0.4.0 wrote the FPGA image, at its start and at about half | the bootloader waited ("the FPGA image is not whole"); the same update then went through, 2 of 2 |

- **The extra pulses** come with the other wires' edges and grow with the number of wires that switch: none with
  4 at once. Whether the wires, the test board or the analyser's input circuit cause them is open.
- **On a busy signal the trigger is not always the first match:** an earlier one can lie in the 32 samples
  before it (seen in 8 captures). The cause is where the design of this package begins to look
  ([gateware/fast](../../gateware/fast/README.md#the-trigger), #491); a later design begins earlier.
- **Not run:** a power cut while the MCU firmware or the record is written, or during a start; cold starts on
  another port or after 10 minutes without power; another computer. The PWM outputs ran later (below).

### The PWM outputs on a device, 2026-12-31

On one DLA-32 Plus with firmware 0.1.0, design "fast needed", on USB 3: the driver of v0.4.0 through a
bench tool, not through Logica's window, P0 to P3 measured by the test board.

| What | Result |
|---|---|
| All four after opening, and the wiring | off; only the pin of the output switched on moved |
| 1 Hz to 20 MHz, duty 0 to 100 %, all four with different settings and each alone | every pulse of 25 ns and longer right (112 of 112), 0 % low and 100 % high (16 of 16). Of 20 readings with pulses of 10 and 20 ns, 9 were wrong; not judged, as the board is not shown to see them |
| Switched off, and disconnected | low at the first reading |
| Program frozen or killed while idle | off after about 4.25 s |
| Program frozen, and killed, during a 1 GS/s capture (once each) | off after 7.2 and 7.1 s |
| Beside captures: 32 channels at 50 MS/s and 2 at 1 GS/s, 8 s each | frequency and duty stayed; the inputs' edge counts as without PWM |

- **Off took longer during a capture** than the 5 s meant: the 2 s after which the firmware gives a stalled
  stream up, plus the 5 s. The code says so and the emulator shows it. It is changed in the firmware after
  0.1.0, in 0.1.1 (#470), and took 5.0 s with a trial image there, 6 of 6.
- **A change during a capture** was not run: with 0.1.0 the driver offers no way to take one, and by the
  code the engine refuses it with the reason. It is not made after the capture. Firmware 0.1.1
  passes one on (#470).
- **Not tested:** the cable pulled with an output on, a computer that really sleeps, the outputs from
  Logica's window, aligned outputs, the state right after power-on and after loading the design, pulses
  under 25 ns, the outputs' voltage.

### Two images that both say 0.1.0

The version stayed 0.1.0 up to the first release, so an analyser with an image from before this
change and one with it say the same. Tell them apart by the image, not by the version:

| Image | Bytes | CRC-32 | After power-on at a USB 3 port |
|---|---|---|---|
| `main` at `5f01a4b`, before this change ([installed](#installed-on-2026-12-24-what-ran), built at `6d1c96e`) | 43,832 | `0x1f5bb15f` | USB 2 |
| with USB 3 at start (#240, slice 4) | 47,876 | `0x9b4d17a7` | USB 3 |
| with the design's state (#240, slice 5) | 49,044 | `0xb140965f` | USB 3, and `dla_fw describe` says what the design is |
| with the second look for USB 3 (#240) | 49,116 | `0xf8fdb5e5` | USB 3, also after a sleeping computer woke |
| with commands beside a stream (#300) | 53,640 | `0x6def96e6` | USB 3; not installed |
| `main` at `b849cb5` ([installed](#installed-on-2026-12-25-what-ran)) | 54,532 | `0x34badaf8` | USB 3 |

`dla_boot verify firmware.bin`, in the bootloader, compares a file with what is installed and prints
the file's size and CRC-32; the image script prints the size only. Without the bootloader: unplug
the analyser, plug it into a USB 3 port and ask `dla_fw describe` at once. Later images have other
numbers: build the commit in question.

## Installing it

Only the maintainer does, or an assistant the maintainer has told to for that one
installation, on an analyser that has our bootloader, with the flasher
(`--kind ours` writes the record's kind; `--bin` of the image script writes the file):

```
node scripts/firmware-image.mjs target/riscv32imac-unknown-none-elf/firmware/logica-dla-firmware --bin firmware.bin
cargo run -p logica-fnirsi-dla --example dla_boot -- enter --write
cargo run -p logica-fnirsi-dla --example dla_boot -- install firmware.bin --kind ours --write
cargo run -p logica-fnirsi-dla --example dla_boot -- leave --write
cargo run -p logica-fnirsi-dla --example dla_boot -- restart --write
```

`leave` is needed because FNIRSI's firmware, asked for the bootloader by `enter`, stores that
in the flash. The way back is the same with FNIRSI's firmware, from the app or the flasher.
From our own firmware it is shorter: `dla_fw bootloader`, then `install` and `restart`.

If the firmware does not answer, the analyser does not come back by itself: the flasher asks for
the watchdog only with `--watchdog`. With it a hung firmware came back into the bootloader within
2 s (2026-12-26); an update from a package switches it on. Without it the
bootloader is reached with SW4 and the chip's factory bootloader, with the case open
([bootloader/README.md](../bootloader/README.md#on-a-device)).

**A bench build** (`--features bench-hang`) has one command more, `0xDF` with the words
`LOGICA-BENCH-HANG`, with which it hangs, so that the watchdog can be tried
([first-flash-write.md](../../devices/fnirsi-dla/docs/first-flash-write.md), step 3;
`dla_boot hang --write` sends it). Without the feature the image has no such command and is the
same byte for byte as before the feature existed; CI looks that the words are not in it.

## From the computer

Logica lists an analyser that runs this firmware with its model and the firmware's version, and
offers "Update firmware…", which sends it into the bootloader and writes FNIRSI's firmware (the
driver's `adapter.rs`). On USB 3 it is listed with its channels and captures in Stream (the driver's
`capture.rs`). The FPGA has to hold a capture design of ours (`gateware/inputs` or a build of
`gateware/fast`, loaded with `dla_fw load` and moved to USB 3 with `dla_fw usb3 stay`); a start it
does not take is refused with that sentence. What the analyser offers comes from the design's report
when it is opened (below, and the driver's `design.rs`): its rates, how many channels at which rate,
any choice of inputs where the design has the lane map, trigger levels and, with firmware that
switches them off when the computer goes away, outputs. Without a report it offers what the designs
from before it take: 100 MHz divided by a whole number, 8, 16 or 32 channels as the highest enabled
one needs, one trigger level of levels and one edge, up to 4,088 samples before it. Captures through
the driver on a design's report ran on a DLA-32 Plus on 2026-12-23: about 38,000 on the report of
the fast design's release pattern build 228, the firmware of #227 installed (it says 0.2.0), nothing
wired and the outputs off, with the driver of `main` at `16b1c2c` changed locally (not committed) to
ask for the report twice
([gateware/fast](../../gateware/fast/README.md#the-release-build-on-a-device)). The driver's fixes
since (#275, #277) ran on 2026-12-24 with firmware 0.1.0 and builds 245 and 246, nothing wired and
no output switched on ([what ran](#installed-on-2026-12-24-what-ran)). Outputs, the
lanes in use on their own and real signals have not been checked on a device. On USB 2
the list says why it cannot capture, and opening it is refused with the same sentence. A firmware
that relays until stopped is asked for a relay without a count, which the capture's end or the
person's stop ends; on the firmware before it the relay has the most packets it counts, and a
capture it cuts short says so in a warning. `dla_probe` says which relay the firmware has, `dla_fw
describe` too. When the analyser is opened, a firmware that can ask the design for its report (bit 2
of byte 12) is asked to, with the HSPI block on for that only and at most about 30 ms of waiting;
what the analyser offers then comes from the report (`devices/fnirsi-dla/docs/packed-stream.md`,
"The design reports itself"). Firmware from before #227 cannot, and a design that does not answer
(every one from before the report) leaves the fixed capabilities above; a report that cannot be read
leaves them too, and the first capture says why. `dla_fw design` asks by hand.

For the bench there is a tool of its own, which is not an engine command and not reachable
through MCP:

```
cargo run -p logica-fnirsi-dla --example dla_fw -- describe
cargo run -p logica-fnirsi-dla --example dla_fw -- design
cargo run -p logica-fnirsi-dla --example dla_fw -- supply on|off|reload
cargo run -p logica-fnirsi-dla --example dla_fw -- ports
cargo run -p logica-fnirsi-dla --example dla_fw -- line PA18 float|down|up|low|high
cargo run -p logica-fnirsi-dla --example dla_fw -- scan
cargo run -p logica-fnirsi-dla --example dla_fw -- map
cargo run -p logica-fnirsi-dla --example dla_fw -- sent [frames] [words]
cargo run -p logica-fnirsi-dla --example dla_fw -- flash id|sleep|wake
cargo run -p logica-fnirsi-dla --example dla_fw -- listen
cargo run -p logica-fnirsi-dla --example dla_fw -- load <image.bin>
cargo run -p logica-fnirsi-dla --example dla_fw -- usb3
cargo run -p logica-fnirsi-dla --example dla_fw -- usb3 try [seconds]
cargo run -p logica-fnirsi-dla --example dla_fw -- usb3 enumerate
cargo run -p logica-fnirsi-dla --example dla_fw -- usb3 stay
cargo run -p logica-fnirsi-dla --example dla_fw -- usb3 survey [cfg] [starts] [tenths on] [tenths off]
cargo run -p logica-fnirsi-dla --example dla_fw -- usb3 stream [megabytes] [packets]
cargo run -p logica-fnirsi-dla --example dla_fw -- usb3 relay [blocks] [packets] [rate] [counted]
cargo run -p logica-fnirsi-dla --example dla_fw -- usb3 inputs <sweep|plain> [blocks] [rate] [duty] [sign]
cargo run -p logica-fnirsi-dla --example dla_fw -- usb3 fast [blocks] [rate] [duty] [sign] [lanes <list>|channels <n>]
cargo run -p logica-fnirsi-dla --example dla_fw -- usb3 leave
cargo run -p logica-fnirsi-dla --example dla_fw -- usb3 away [engine|chip]
cargo run -p logica-fnirsi-dla --example dla_fw -- usb3 last
cargo run -p logica-fnirsi-dla --example dla_fw -- usb3 failure [now|forget]
cargo run -p logica-fnirsi-dla --example dla_fw -- usb3 behaviour [usual|<name>...]
cargo run -p logica-fnirsi-dla --example dla_fw -- recover [all]
cargo run -p logica-fnirsi-dla --example dla_fw -- hspi
cargo run -p logica-fnirsi-dla --example dla_fw -- hspi on [cfg] [aux]
cargo run -p logica-fnirsi-dla --example dla_fw -- hspi frames [count] [words] [ms]
cargo run -p logica-fnirsi-dla --example dla_fw -- hspi burst [credits] [ms]
cargo run -p logica-fnirsi-dla --example dla_fw -- hspi buffer [0|1] [offset] [bytes]
cargo run -p logica-fnirsi-dla --example dla_fw -- hspi blocks [count]
cargo run -p logica-fnirsi-dla --example dla_fw -- hspi echo [count]
cargo run -p logica-fnirsi-dla --example dla_fw -- hspi send [words]
cargo run -p logica-fnirsi-dla --example dla_fw -- hspi lines
cargo run -p logica-fnirsi-dla --example dla_fw -- hspi set <offset> <value>
cargo run -p logica-fnirsi-dla --example dla_fw -- hspi off
cargo run -p logica-fnirsi-dla --example dla_fw -- bootloader
```

`recover` is for an analyser that is on USB and answers no command (#300): it clears the halts of
its endpoints, then resets it over USB, asks after each step and stops at the first that helps. It
writes nothing, and an FPGA image loaded over USB stays. **Use it only when the analyser is the only
device with USB ID `1a86:5537` plugged in.** It cannot ask first who it talks to, and its filter goes
by the names in the computer's list: a DLA with FNIRSI's firmware passes it, and so does another
maker's device that has no name. Such a device is sent the command, and is reset when it does not
answer as ours does.

`scan` pulls every line the MCU does not drive down and up and says which follow the pull;
a line that does not is held by the FPGA. The command bytes are in the protocol crate
(`devices/fnirsi-dla/protocol/src/ours.rs`) and the driver's client in `driver/src/ours.rs`,
which is tested against this firmware's own command code.

**Its names on USB** are "Logica" and "Logica DLA-32 Plus", or its model's, on USB 2 and USB 3
(#326, [ADR 0023](../../docs/adr/0023-usb-names-of-our-own.md); not run on a device). Firmware from
before has none, and the bootloader has none. The ID is still WCH's `1a86:5537`. Logica takes a device
with that ID for a DLA when it is called so, is called WCH, or has no name (the driver's `find.rs`).
Logica 0.1.0 and 0.2.0 look at the ID alone and find it too; a build between #325 and #326 leaves a
named analyser out.

On Windows the tool needs the WinUSB driver for the device. Windows chooses by the ID, not by the
name, and binds WCH's CH375 driver to the firmware and the bootloader where that driver is installed
(seen 2026-12-14 on a DLA-32 Plus and 2026-12-29 on a DLA-16 Plus); Zadig gives the device WinUSB.

## The relay's short path and asking the design

The image of #227 (36,556 bytes, CRC-32 `0x7bbe10b2`, rebuilt from `main` at
`581cd47` byte for byte) **is installed on the maintainer's DLA-32 Plus since 2026-12-20**
([what that showed](#the-relays-short-path-installed-2026-12-20)). **It does not raise the
relay's rate** ([measured 2026-12-23](#the-relays-short-path-measured-2026-12-23)): what was
expected of it, below, did not happen. On firmware from before it (bits 2 and 3 of byte 12
clear) the host falls back to what that can do.

**What it was expected to change, and why** (#208, 2026-12-20, before the measurement): at its ceiling the relay passed
267.7 to 268.3 MB/s in bursts of 4 where the test stream passed 309 to 310. The firmware's own
counts gave 13.4 µs from an arming to its event and 1.7 µs from the event to the next arming
for the relay, 12.0 and 0.6 µs for the test stream: 2.5 µs more a burst of 4,096 bytes, the
whole difference. The short path takes the 1.7 µs down to about the test stream's 0.6 (at least
0.33 µs of it is the wait the block's registers need). If the host then takes the burst at the
test stream's moment too, the relay comes close to 310 MB/s; if only the 1.1 µs goes, about
290 MB/s. The host takes bursts at moments about 3 µs apart, so an arming that falls on such
an edge can make it worse (`../usb3-research.md`): the arming time (`LOGICA_RELAY_ARM`) is
there to find the best one without another installation. Bursts of 5, where the host stops a
burst in five and the relay re-arms through its long path, are not changed.

**How it is installed** (only by the maintainer, or by an assistant the maintainer has said yes
to for that one image), with our firmware running and on USB 2:

```
cargo build -p logica-dla-firmware --profile firmware --target riscv32imac-unknown-none-elf
node scripts/firmware-image.mjs target/riscv32imac-unknown-none-elf/firmware/logica-dla-firmware --limit 61440 --bin firmware.bin
cargo run -p logica-fnirsi-dla --example dla_fw -- usb3 leave
cargo run -p logica-fnirsi-dla --example dla_fw -- bootloader
cargo run -p logica-fnirsi-dla --example dla_boot -- install firmware.bin --kind ours --write
cargo run -p logica-fnirsi-dla --example dla_boot -- verify firmware.bin
cargo run -p logica-fnirsi-dla --example dla_boot -- restart --write
```

For that image the file is 36,556 bytes with CRC-32 `0x7bbe10b2`, built from `main` at
`581cd47`; a later `main` builds another one. **The commands that check it**, with the
memory's pattern build of the fast design (gateware/fast, build 114) as in #208, run on
2026-12-23 ([results](#the-relays-short-path-measured-2026-12-23)):

```
cargo run --release -p logica-fnirsi-dla --example dla_fw -- describe
cargo run --release -p logica-fnirsi-dla --example dla_fw -- load target/pds-build/114/fast_pattern_memory_top.bin
cargo run --release -p logica-fnirsi-dla --example dla_fw -- usb3 stay
cargo run --release -p logica-fnirsi-dla --example dla_fw -- design
LOGICA_RELAY_PAUSE=1000@100 cargo run --release -p logica-fnirsi-dla --example dla_fw -- usb3 relay 4000000 4 channels 8
LOGICA_RELAY_ARM=10 LOGICA_RELAY_PAUSE=1000@100 cargo run --release -p logica-fnirsi-dla --example dla_fw -- usb3 relay 4000000 4 channels 8
cargo run --release -p logica-fnirsi-dla --example dla_fw -- usb3 relay 1000000 4 channels 8 counted
cargo run --release -p logica-fnirsi-dla --example dla_fw -- usb3 stream
cargo run --release -p logica-fnirsi-dla --example dla_fw -- usb3 leave
```

**The reads that wait** (#255). `LOGICA_READS_WAITING=<n>` keeps `n` reads waiting, 1 to 1,024,
instead of the driver's own number (256 on macOS, 4 elsewhere; on Linux the system limits what
they may hold together, and reads there are large). The minute line and the end of `usb3 relay`
count the gaps between two pieces that were longer than the waiting reads last at 268 MB/s,
their sum and the longest gap. That time grows with the reads (about 0.5 ms with 32, 4 ms with
256), so counts from two settings do not measure the same length. A gap includes what the
reading thread did with the piece before (and `LOGICA_RELAY_PAUSE`); in a stream far below the
relay's rate the reads last longer than the count assumes.

`LOGICA_RELAY_PAUSE=1000@100` stops reading for a second after 100 MB, so that the memory fills
and the relay then passes as fast as it can; `LOGICA_RELAY_ARM` is the arming time in tenths of
a microsecond, from 3 to 20. `design` answers that build 114's answer is not a report: the
design is from before the report and starts at a credit, so what comes back is a block.

## On a device

Installed on a DLA-32 Plus on 2026-12-14 through our bootloader 0.1.0, at the maintainer's
request, as image 0.2.0 of 2,812 bytes (CRC-32 `0x5f0b7a3f`, record kind "ours"). What it
showed:

- **It starts and answers on USB 2.** Describe gives version 0.2.0, the model byte `0xFA`
  (DLA-32 Plus, so the factory block reads from the application), link 2 and both
  capabilities. The driver lists it as "FNIRSI DLA-32 Plus", firmware "Logica 0.2.0", with
  the sentence that it cannot capture.
- **The way back works.** `0xD1` ends in the bootloader, which says it waits "because
  firmware asked for the bootloader before it restarted the chip"; a restart from there starts
  the firmware again. The boot selection was left alone.
- **The supply command and the ports work.** With the supply off PB24 reads low and the four
  lines of port A are no longer driven; with it on they are driven again.
- **Lines follow the MCU's pulls, and the FPGA's own outputs do not.** Right after the first
  start every line of the open project's list followed a pull down and a pull up, except
  PA6, PA18 and PA23 (held low) and PA19 (held high): the four lines that list says the FPGA
  drives. A line towards the FPGA (PA9) was driven high and low and read back so. PA13 and
  a drive on PB0 were refused, as they should be.
- **After the supply was off and on, and after every later start, the picture differs:** PA19
  follows the pull, and PA4, PA5, PA17, PA20, PA22, PB0 to PB7, PB9, PB11, PB12 and PB14 to
  PB16 read high even when pulled down. Something on those lines pulls up harder than the
  MCU pulls down. Whether the FPGA holds FNIRSI's design then, or waits without one, is not
  known: it takes the JTAG reader, which was not connected that day. Until that is read, do
  not rely on "off and on again" reloading the FPGA.
- With the supply off, PA10, PA11, PB8, PB10, PB13, PB18 and PB19 stay low against a pull up.

On Windows the device first came up with WCH's CH375 driver, as expected; with the WinUSB
driver (Zadig) `dla_fw` and the driver's list work. The installation itself was done through
WCH's driver library with a tool outside the repository, which ran this repository's update
logic unchanged.

### On a DLA-16 Plus, a trial build (2026-12-29)

One DLA-16 Plus, tested by its owner: image 0.0.204 (CRC-32 `315371d7`) with the design of build 391,
under **another bootloader, not ours**. The image is this firmware with an addition for that
bootloader, which is not in the repository. It took the model from the factory block, gave the FPGA its
supply, passed on every sample at the top rates, and switched the outputs. What was measured is in
[gateware/fast](../../gateware/fast/README.md#on-a-dla-16-plus-2026-12-29). **Not shown there: our
bootloader and the release's package on this model.**

### The relay's short path, installed (2026-12-20)

The image of #227 (36,556 bytes, CRC-32 `0x7bbe10b2`) was installed with `dla_fw usb3 leave`,
`dla_fw bootloader`, `dla_boot install --kind ours --write`, `dla_boot verify` and `dla_boot
restart --write`. Only the application area was written (9 sectors from `0x1000`). The record in
force before was our application of 35,732 bytes (CRC-32 `0x97dce72e`); afterwards the record
and `dla_boot verify` gave 36,556 bytes and `0x7bbe10b2`. The firmware came back as 0.2.0 on
USB 2, and `dla_fw describe` now says that its relay has the short path and that it asks the
design for its report; before the install it said that it cannot ask.

- Asked for its report, a design from before the report (build 96) gives no answer,
  and the analyser goes on as before: 44 times in 90 s
  ([below](#staying-on-usb-3-2026-12-20)).
- Not recorded that day: a relay's rate, the sweep of the arming time, the firmware's own
  times, and a design that answers with a report. They were measured on 2026-12-23 (below).

### The relay's short path, measured (2026-12-23)

**Found on 2026-12-25 (#356): the short path was hardly ever taken, since nobody had looked
whether the frames had come. With the image of `ec9a748` the relay passes 302 to 307 MB/s**
(`../usb3-research.md`, "Who looks at the relay decides its rate"). What follows is the older
image.

On the installed image, the test pattern only, nothing wired to the inputs, no loss on USB 3 in
any run. With build 114 (`4297f8f5...`), 8 channels, bursts of 4, the reading paused once:

- **The relay passed about 268 MB/s at most**, the same as before the short path, not the 290
  to 310 hoped for. At the firmware's own arming time (0.3 µs) and at 0.4: 268.0 MB/s (268.1
  in one second); 0.5: 266.4; 0.6 to 1.2: 262; 1.4: 258.6; 1.6: 256.4; 1.8: 249.9; 2.0: 246.6.
  Every block right, none lost.
- **The test stream**, which does not use the FPGA, passed 295.6 MB/s the same day.
- **The firmware's own times** after a counted relay: 13.3 µs from an arming to its event and
  1.1 µs from the event to the next arming (before the short path: 13.4 and 1.7).
- `design` said that build 114's answer is not a report (it starts with `0x4c500100`, a
  block's).

With build 135 (`534f86e4...`), `design` read the design's report: version 0.3.0, the plain
rates and the rates that pack, the memory calibrated. What the fast design captured through
this relay is in [gateware/fast](../../gateware/fast/README.md).

### The relay until stopped (2026-12-19)

The image of `main` at `c925dd8` (#194; 35,732 bytes, CRC-32 `0x97dce72e`, rebuilt from that
commit byte for byte) was installed by an AI assistant (Claude), which the maintainer had allowed
for this one installation: `dla_fw usb3 leave`, `dla_fw bootloader`, `dla_boot install --kind
ours --write`, `dla_boot verify`, `dla_boot restart --write`. Only the application area was
written (9 sectors from `0x1000`). The record in force before was our application of 35,136
bytes (CRC-32 `0x037b1e2a`); afterwards the record and `dla_boot verify` gave 35,732 bytes and
`0x97dce72e`. The firmware came back as 0.2.0 on USB 2; `dla_probe` and `dla_fw describe` now say
"relay: until stopped" where they said "with a count" before. With the memory design
(`gateware/memory`, build 96) loaded and `usb3 stay`, on the MacBook:

- Before the install, the host of #194 on the firmware installed then fell back to the relay
  with a count: `usb3 relay 262144 4 100000000`, every block right at 249.9 MB/s.
- `usb3 relay 16384 4 25000000 trigger 0x400 0 0x400 2049`, twice in a row: every block right,
  the trigger 2,049 samples after the start; each relay stopped by the host, the next taken.
- `usb3 relay 16777216 4 100000000` (32 channels, 17 GB): every block right at 250.0 MB/s, none
  dropped, none lost.
- The relay with a count still works: `usb3 relay 1048576 4 100000000 counted` (250.0 MB/s)
  and the 25 MS/s trigger run with `counted`, every block right.
- Through the driver (`dla_capture 100000000 1000000000000 31`, `LOGICA_STOP_AFTER=5`), four
  captures in a row asked for the relay until stopped; each ended 1 ms after the stop was asked
  for, with about 500 million samples.
- **Past 2^32 packets:** `usb3 relay 4500000000 4 100000000`, 32 channels, ran 18,432 s (5.1 h)
  and passed 4,500,000,000 blocks, every one and every sample checked: 250.0 MB/s (249.9 to
  250.1 in each of its 307 minutes), none dropped, none lost, none wrong. The firmware's 32-bit
  counts of frames and the design's block number both wrapped on the way, at about 4 h 53 min.

### The image built for speed, with the stream guard (2026-12-19)

The image of `main` at `189b0d4` (35,136 bytes, CRC-32 `0x037b1e2a`, rebuilt from that commit
byte for byte) was installed by an AI assistant (Claude), which the maintainer had allowed for
this one installation: `dla_fw usb3 leave`, `dla_fw bootloader`, `dla_boot install --kind ours
--write`, `dla_boot restart --write`. The record in force before was our application of
35,080 bytes (CRC-32 `0x1a184ac1`); after the install `dla_boot verify` found the flash equal
to the file. The firmware came back as 0.2.0 on USB 2, took the memory design
(`gateware/memory`, build 92) with `dla_fw load` and went to USB 3 at 5 Gbit/s with `usb3
stay`. On the MacBook:

- `usb3 relay 16384 4 25000000 trigger 0x400 0 0x400 2049`: every block right, the trigger
  2,049 samples after the start, twice.
- `usb3 relay 16777216 4 100000000` (32 channels, 17 GB): every block right at 250.0 MB/s,
  none lost; 296,936 samples the design says it dropped. `usb3 relay 1048576 5 100000000`:
  250.0 MB/s, none dropped, none lost.
- A stream request whose packets times bursts wraps 32 bits (16 × `0x10000000`, 2 ×
  `0x80000000`, 16 × `0xFFFFFFFF`) is refused as malformed, and no byte is streamed. The
  host's sentence for that refusal speaks of "a port, pin or setting that does not exist",
  which does not fit a stream test. A relay after it ran as before.

### The link to the FPGA (2026-12-15)

The image with the receiver (17,780 bytes, CRC-32 `0xe6e08cb9`) was installed by an AI
assistant (Claude), which the maintainer had allowed for this one installation, with this
repository's tools over WinUSB: `dla_fw bootloader`, `dla_boot install --kind ours --write`,
`dla_boot restart --write`. The flash held the image of `main` before (14,560 bytes, CRC-32
`0xf5d1d4ee`), which `dla_boot verify` confirmed against a build of it.

Then the [send design](../../gateware/send/README.md) was loaded with `dla_fw load` and the
block switched on. **The first frame arrived as sent**, and so did every one after it:

```text
> dla_fw hspi frames 1
1 of 1 frames arrived, 1 of them with nothing wrong, in 0.00 s.
Their counts run from 0 to 0. From the credit to the block's flag: 11 to 11 us.
> dla_fw hspi burst 255 20        (the build with frames of 1,024 words)
255 of 255 frames arrived back to back, 255 of them taken by the block with their counts in order.
Their counts run from 200 to 454. From the first credit to the last frame: 10.620 ms; the longest time between two: 0.042 ms.
```

What the runs showed:

- **The block takes the frames of our design**, on a 25 MHz clock the FPGA makes by itself,
  32 bits wide, with the header's two top bits 0, seven periods between the ready and the
  header, and the CRC as the open project's design makes it. No frame was flagged for its
  CRC, its number or an overflow. The data pins were floating inputs and the four lines
  to the FPGA outputs, as the firmware has them anyway; with the block on, it is the block
  that answers a request with the ready on PA10. Whether it would take pins that are not
  set up so was not tried.
- **It takes them back to back without firmware doing anything in between**: 255 credits at
  once, 255 frames. With frames of 1,024 payload words that took 10.62 ms every time, which
  is **98 MB/s** (4,096 bytes every 41.6 µs; the frame itself is 1,033 periods of 40 ns).
  With 256 words, 2.79 ms for 255 frames, 94 MB/s.
- **Both buffers work.** With the receive toggle in `CFG` (`0x4B`) the frames go to buffer 0
  and buffer 1 in turn; without it (`0x0B`) every frame lands in buffer 0 and buffer 1 is
  never written, and the block raises no overflow when a frame replaces one nobody read.
- **Soak:** 15,300 frames of 4,096 bytes in bursts and 10,200 of them one at a time with
  every payload word compared (42 MB): none wrong. The FPGA's count at the end, 26,465
  frames since it was loaded, is what the firmware had asked for.
- **Facts about the block**, for [hspi-research.md](../hspi-research.md), which has them
  under "What the device showed": the length register reads the payload's bytes plus one
  (1,025 for 1,024 bytes, 1 for 4,096); behind the payload the block writes the CRC word
  and twelve bytes of zero; the address registers read back bits 16 to 0 of what was
  written; the two user-field registers follow the low bit of the frame's number, not the
  buffer; a frame with a number the block did not expect is stored all the same, flips the
  buffer and is flagged, and the number stays.
- **Switching the block on again sets its number to 0 while the FPGA counts on**, so every
  frame after a second `hspi on` is flagged for its number until the FPGA is loaded anew
  or the number is written to the FPGA's (`dla_fw hspi set 0x2b <number>`). A capture
  design has to start its numbers when the MCU says so.
- **The polling loop misses a flag now and then when frames are short**: with 256-word
  frames (11 µs each), each burst of 255 showed one gap of 33 µs and counted 254 or 253
  flags; the block's number and the FPGA's count say all 255 arrived. With 1,024-word
  frames (42 µs) none was missed.

Later the same day the link ran at **60 MHz**, from the MCU's own HSPI clock, which a design
measured at 120.0 MHz on the FPGA's side: frames of 4,096 bytes back to back at 236 MB/s, and
the stream design's blocks, every sample right
([gateware/stream](../../gateware/stream/README.md#on-a-device-2026-12-15)).

Afterwards the block was switched off and FNIRSI's design loaded again
(`dla_fw supply reload`).

### Passing the FPGA's blocks on over USB 3 (2026-12-15)

Installed on the maintainer's DLA-32 Plus through our bootloader at the maintainer's yes, as
an image of 18,808 bytes (CRC-32 `0x403810ae`). The stream design
([gateware/stream](../../gateware/stream/README.md)) with its link at 60 MHz was loaded over
USB 2 before each run; then `dla_fw usb3 stay` and `dla_fw usb3 relay`, which switches the
HSPI block on with its two buffers in turn, has the firmware relay the blocks and checks
every block and every sample in it with the reference decoder:

```text
> dla_fw usb3 relay 262144         (the design at 25 MS/s)
262144 blocks, 268.4 MB in 4.30 s in bursts of 4: 62.4 MB/s.
262144 blocks right, 52429 of them runs: 107374442 samples, each the pattern's (25.0 MS/s arrived); 0 the design says it dropped; 0 blocks lost on the way.
```

- **The capture path runs end to end, without a loss**: at 25 MS/s, eight runs from a fresh
  load each, 935,232 blocks and 383 million samples of 32 channels, every one right, none
  dropped by the design and no block lost on the way; at 1 MS/s 4,096 blocks the same.
  The samples are the design's test pattern, not the inputs.
- **The FPGA is what holds it up, not the relay**: in 32,121 of the 32,768 bursts of the
  last run the relay had all it could send and waited for the next frames. The blocks of
  runs are small, so 25 MS/s of 32 channels is 62 MB/s on the wire, a quarter of what
  the endpoint carries.
- **The block reported no bad frame and no overflow** in any run (the firmware counts the
  flags it sees).
- **Bursts of 16 packets failed at the first read** ("endpoint stalled" from WinUSB), with
  the test pattern too; bursts of 4 never did. That is what
  [usb3-research.md](../usb3-research.md) already says of this firmware's streams since the
  handler runs from RAM. The relay asks for bursts of 4.

Afterwards the analyser went back to USB 2 and FNIRSI's design was loaded again
(`dla_fw supply reload`).

### The bus between the FPGA and its flash (2026-12-14)

With an image that had `0xD5` and `0xD6` (4,332 bytes):

- **Listening with the flash awake**, twice with the same result: the FPGA selects the flash
  12.8 ms after its supply comes on, once, for 1,874 ms, and 6,063,281 clock edges were
  counted in that time: 3.235 MHz and 757,910 bytes, where FNIRSI's image file has 757,828.
  One read from start to end, no second command. On PA14 the recording shows `16 00 00 00`,
  which is the fast read `0B 00 00 00` one bit late: the recording starts after the first
  clock edge. The flash answers on PA15, with `FF` from the first data bit on. So PA14 is the
  line to the flash and PA15 the line from it.
- That also says that the FPGA reads its whole image again after the supply was off and on.
  Whether it then runs the design still takes JTAG.
- **The flash, with the FPGA off:** its ID is `85 20 18`. After the deep power-down command
  the ID request gives `FF FF FF`, twice.
- **Listening with the flash asleep hung the first image that had the command.** The FPGA
  went on clocking, and the listening loop looked at the time only when the clock stopped;
  the firmware did not answer for 40 s, until the analyser was unplugged. The loop now looks
  at the time every 65,536 edges (image of 4,396 bytes), and that has run.
- **With the flash asleep the FPGA does not give up and does not start again:** it sends the
  same fast read, gets `FF`, and keeps the flash selected and the clock running without a
  pause for the 4 s the firmware listens (12.9 million edges), and by the hang above for at
  least 40 s. It seems to wait for the start of an image for as long as it takes.
- **The way back works:** supply off, release, and the ID is `85 20 18` again; the next start
  is the 1,873 ms read as before. Unplugging does the same.
- **A start after power-on works** (the replug above): the firmware answers on USB 2 without
  the bootloader having used USB first.
- After such a reload the lines follow the MCU's pulls again, PA6, PA18 and PA23 stay low and
  PA19 changes by itself between two readings: it carries a clock. That is how a running
  design looked after the first start, and it explains the differing readings of PA19 above.
  It is not a proof that the design runs; that is still JTAG's to give.

### Loading an image over USB (2026-12-14)

With an image that had `0xD7` (6,680 bytes in the end; four versions were installed while it
was found out), and the bitstream of our own blink design (`gateware/blink`, 763,724 bytes,
built on the maintainer's computer), sent with `dla_fw load`:

- **The SPI0 block answers as a slave from memory without help.** In data stream mode, with
  its FIFO set to output and DMA round a ring of memory, it puts out the ring's bytes for as
  long as the FPGA clocks, at the FPGA's 3.2 MHz. The byte counter, which the datasheet says
  is not for slave mode, stays 0 and is not needed. The first byte out is the ring's first:
  the "preset" byte is not sent in this mode. (Seen by sampling the pins: `A1 A2 A3 A4 A5`
  came out during the FPGA's five command bytes, then the image.)
- **This bitstream makes the FPGA read twice.** It reads 468 bytes from address 0, lets go of
  the flash, and 4 µs later sends the fast read command for address 0 again and reads to the
  end. (FNIRSI's image is read in one go.) The first version of the loader went on from
  where it was at the second read, and the FPGA then clocked on until the 8 s limit: 3.2
  million bytes, none of them where it expected them. Now the firmware does nothing else
  while the first read is shorter than 4,096 bytes, and at a release starts the block again
  at the ring's first byte. Nothing new is put into the ring before that, so the start of
  the image is still there.
- **With that the FPGA takes the image:** it clocks out 763,337 bytes in 1.9 s and lets go of
  the bus by itself; the firmware was never less than 60,896 bytes ahead, so USB 2 keeps up
  with room to spare. Twice in a row, with the same counts.
- **What the MCU sees of the result:** PA19, which carries a clock while FNIRSI's design
  runs, stays low after the load, and PA6, PA18 and PA23 stay low. After a restart of the
  firmware, which wakes the flash and switches the supply, PA19 carries its clock again:
  the FPGA is back on the flash's image, without unplugging.
- **The design runs, and unplugging brings FNIRSI's design back.** The firmware cannot see
  either; the maintainer saw both on the analyser the same day: the blink design's light
  after the load, and FNIRSI's design after the analyser was unplugged and plugged in.

### The USB 3 link (2026-12-14)

On a DLA-32 Plus at a USB 3 port of a Windows computer, with `dla_fw usb3 try`:

- **Leaving USB 2 and coming back needs the USB 2 block's engine reset.** Switched off by
  clearing its control register alone, as the firmware first did it, the device did not come
  back when it was switched on again: three times, the analyser had to be unplugged. With
  "clear all" and "reset the engine" written while it is off, it comes back (`usb3 away
  engine`), and so it does by a reset of the chip (`usb3 away chip`). The firmware now always
  resets the engine. The first attempt's self-recovery did not work either, because the block
  reported a bus reset with no host there; only a request counts now.
- **The link comes up.** The block reports Rx.Detect and the host's termination at once, the
  end of the Polling handshake after 7 ms and the link ready (U0) after 12 ms. The host's
  port configuration packet arrives in the same millisecond and is answered; timestamp
  packets arrive. All of it polled from the main loop, with the block's interrupts off.
- **Then the host gives up on a device that says nothing:** after 624 ms the link goes to
  Recovery, SS.Inactive and a warm reset, and trains again. That is what a host does when
  its first request gets no answer, and no endpoint answers yet.
- At the end the link status read `0x00000109` and the link configuration `0x00000142`.
- One try, one computer, one cable.
- **With the control endpoint answering, the computer enumerates the analyser at SuperSpeed**
  (`dla_fw usb3 enumerate`, the same day, first try). Link ready after 6 ms; from 110 ms on
  the host sets the address, reads the device, configuration and object store descriptors,
  fetches Microsoft's descriptor set, reads the strings, sends Set Isochronous Delay and
  Set SEL (a request with data from the host), asks for the status, sets the configuration
  and sets a feature; all done 182 ms after the block was switched on, and no reset of the
  link follows. The descriptors are in `src/usb3_control.rs`: the USB 2 device's IDs and
  serial number, 512-byte control packets, 1,024-byte bulk packets with their companions.
  The two bulk endpoints did not answer in that version.
- **The commands run over USB 3** (`dla_fw usb3 stay`, the same day). The firmware goes to
  USB 3 and stays; the computer finds the analyser there, and `0x81`, `0xD0`, `0xD3` and
  `0xD8` are asked and answered over the command and reply endpoints, one packet each way,
  also after 8 s without traffic. `usb3 leave` brings it back to USB 2. It also goes back
  by itself when the link is lost or when no first command came within 10 s, which is what
  happened on the first attempt; once a command came, it stays however long the host is
  quiet (more than 9 minutes without one on 2026-12-20, below). Since #240 being enumerated
  counts, not the first command ([the rules](#which-usb-link-it-is-on)). A try of the link and the FPGA load are refused on USB 3.
- **The link comes up cleanly every time** (`dla_fw usb3 survey`, the same day), after two
  faults were found with it. At first about one start in two was unclean: the link went to
  Recovery right after it reported ready and the host reset it, or the host stopped in the
  middle of the enumeration for more than a second. A survey brings the link up again and
  again and notes how each start went; a trial with the control endpoint now keeps the last
  sixteen events of that endpoint. What was changed: a handler makes its endpoint quiet, acknowledges the event and only
  then arms the endpoint again, so that an event which follows is neither wiped nor
  reported twice; and the control
  endpoint remembers what it waits for, so that a second report of an event it has handled
  no longer sends the host a "ready" and arms the endpoint in the middle of a transfer.
  Since then 128 starts in a row were clean, with 0.3, 1 and 3 s between them, and four of
  four stays on USB 3. Which of the two changes cured which fault is not separated: the
  rates also moved from one build to the next. The transmitter's de-emphasis and the
  receiver's equalisation made no difference. A pause of 200 µs in the loop right after the
  link is ready makes every start fail: the block has to be served quickly.
- **A stream leaves at 186 MB/s** (`dla_fw usb3 stream`, the same day). A third endpoint,
  `0x81`, sends a test pattern in bursts; the computer reads it, checks every word and says
  how fast it came: 99 MB/s one packet at a time, 128 to 177 MB/s with two, 186 MB/s with
  four. 2 GB in one run and 5 GB in ten more were right to the last word. The computer's
  controller takes four packets of a burst and then stops it, so longer bursts are cut
  into fours and bring nothing here. Two faults were found on the way. After a stopped
  burst the block's count of unsent packets is sometimes one too high, which sent a packet
  twice (or one from behind the buffer): the firmware counts by the sequence number now.
  And a "ready" the host has missed is sent again after 5 ms.
- **220 to 227 MB/s, at times 260** (the same day, the analyser plugged into the computer's own
  port; through a hub it was 202). The stream's polling and its handler run from RAM, and
  the usual case takes one write and 0.3 µs from a burst's end to the "ready" for the
  next. FNIRSI's firmware sustains 250 MB/s. For about 8 GB this firmware gave 259 to
  266 MB/s; later the same image gave 220 to 228. About 90 more streams gave 219 to 262 MB/s
  with every image tried: the rate holds for some streams and then changes, whatever
  the firmware, a restart, a new link or unplugging. The difference is in how soon the
  computer answers, not in the firmware (`firmware/usb3-research.md`, "Read on a
  device"). 32 GB went without a wrong word.
- The firmware measures where the time goes: 0.3 to 0.4 µs are its own, the rest of the
  17 µs a burst of four takes is the computer's answer and the packets. The computer cuts
  every burst after four packets, also on its own port. Bursts of sixteen that are
  continued after each cut reach 242 MB/s but often end in a failed transfer.
- **A stream that fails does not block the next one** (the same day). When a stream ends
  early for any reason, the driver cancels its reads and starts the endpoint again, which
  the firmware is told of and ends its stream on; a stream right after a failed one then
  arrives whole. Before, every further stream failed until USB 3 was left. A stream that
  the computer stops reading is given up by the firmware after two seconds, and the record
  (`0xDA`) says which of the two ended it.
  Giving it up halts the endpoint, so that a program that was only frozen has its read fail. A
  program that was killed never reads that, and the halt stays until the host clears it: the next
  capture then failed at once with "endpoint stalled", 6 of 6 times when it began more than two
  seconds after the kill (2026-12-25, #353). The driver now clears the endpoint once before the
  first read of each stream it starts: after a pause of 2.5 or 4 s, 4 of 4 next captures then
  worked on the same analyser and firmware. `dla_fw recover` says when the endpoint is halted, and
  clearing it was the step that helped.
- **A frame from the FPGA that is lost** ends the relay (#484). The block does not count a frame with a
  wrong CRC or number, so after a lost one every later frame has a wrong number and nothing more can
  be passed on. In 0.1.0 the relay then stood still, and the driver said after 3 s that the design
  had stopped sending. Now the firmware gives no more credits, passes on the whole bursts from before
  the frame, halts the stream endpoint and says 1 in byte 15 of the description until the next stream
  starts. Up to three good frames before the lost one go with it, when they fill no burst. An
  overflow alone is only counted.

  The block's report alone ends nothing (`src/doubt.rs`). On one DLA-32 Plus on 2026-12-31 a trial image
  (0.0.206) that ended the relay at the first report ended captures while outputs were changed. In all
  ten whose replies were recorded the last change had taken two copies, and with the second the block
  reported a frame that had come since, with a right CRC and the number that was due: nothing was lost.
  A later image (0.0.208), which only counts the reports, had 17 of them in 10,015 changes at 32
  channels and 20 MS/s, and every one of those captures was whole with no edge wrong. (The count has
  overflows in it too; it does not tell them apart.) So reports without a loss are measured; why
  they come is not. One way would be that the design asks to send in the same moment as the MCU, takes
  its request back and sends the block again under the same number
  (`gateware/send/rtl/hspi_sender.v`; only then does it use a number twice).

  So a frame counts as lost when the last one that came had a wrong number, the receive number then
  stands for 1 ms and the FPGA neither sends nor asks to. When the number moves on, the frame that
  was due has come. When nothing follows, or the block's status is gone, the relay waits; if it is
  ended then, as the driver does after 3 s, the description says 1 as well.

  **A buffer that does not fit the number** is judged the same way. The next trial image (0.0.207)
  compared the two at each look and ended the relay when a second read did not fit either. On the
  same analyser each of 48 captures then ended before its first block, with two good frames in the
  link and no error. The cause is measured since: while a frame comes in, the block moves the buffer
  bit of `RX_SC` before the number (0.0.208, `firmware/hspi-research.md`, section 9). Now the firmware
  compares them once a millisecond and ends the relay only when the same value stands for 1 ms, no
  good frame came meanwhile and the link is quiet. While frames come, a block in a wrong place is the
  driver's to find, by its number and checksum. `dla_fw usb3 leave` says after a relay how many looks
  met a value that did not fit and was gone at the next, out of how many, and the first one with the
  value after it. The relay's fast path does nothing for this.

  With these rules the same analyser ran 48 of 48 short captures whole in six modes, with the driver of
  this change and with that of Logica 0.4.0, and 14 captures of 60 s with outputs changed every 100 ms,
  with none of 80.0 billion edges wrong (2026-12-31 to 2027-01-01). **Not tested on a device:** a frame
  that is really lost, and with it the halt and its reason, as that needs a design that damages one on
  purpose; the relay's highest rate with that image; a DLA-16 Plus; captures over 60 s.
- **What ends a relay.** The two seconds count only while a burst is armed and the computer
  does not take it. While there is nothing to send, as while a capture waits for its trigger,
  the relay waits as long as the host does. Until 2026-12-23 that time counted too, and a
  capture whose trigger took longer than two seconds got no samples. A relay also ends when
  the host starts the endpoint again (how the driver stops), on a reset of the link, when the
  link is lost, after its bursts, after a lost frame, and at a command that shows that a new program has begun or
  this one is leaving: the version or the description (identifying), a new stream, loading a
  design, a restart, and leaving USB 3 (`ENDS_A_RELAY` in `src/commands.rs`). The design's
  stop frame is sent on as before, and since #470 its outputs frame too (below). Every other
  command, the other frames to the design among them, is refused with reason 8 and the relay runs
  on. After giving a stream up the firmware halts the stream endpoint, so that a program that was only frozen gets a failed read and does
  not wait for ever. A program that dies while nothing is armed may end nothing: the relay then
  stays until the next program identifies the analyser, at which the firmware also tells the
  design to stop, or until the trigger fires and nobody takes the burst. Tested on the computer
  as far as it can be (the count, what each command does and the stop frame). On the analyser
  (2026-12-24, [what ran](#installed-on-2026-12-24-what-ran)) the wait, the refusal of
  other commands (up to 10 MS/s on 32 channels, not above), the next capture after a killed
  program and the failed read of a frozen one were seen; a reset or loss of the link and a first
  burst after a long sleep of the link have not been tried.
- **When the firmware ends a capture by itself** (#504, not yet in a released firmware, not run on
  a device). Whenever the firmware halts a relay, no read gets anything more of that capture, so
  it also tells the design to stop: its light goes from purple back to the MCU's, and the next
  start finds it idle. The HSPI block stays on, so a driver that comes back can still send its own
  stop. The outputs are the watch's, 5 s after the computer's last word as before.

  | Case | Rule | Why |
  |---|---|---|
  | A burst is ready and the computer takes none of it | halted and stopped after 2 s | The stream's give-up since 0.1.0, unchanged, so no capture that lasted before ends now |
  | Nothing to send: a trigger not met, or a burst of a slow stream not yet full | goes on, however long | A computer that sleeps or a stopped program looks like one that is gone |
  | A frame was lost, or "all outputs off" is due | halted as before, and now stopped | The capture was over already |
  | A hot or warm reset of the link, the device set up again, or the link left for USB 2 | the relay ends as before, and the design is now stopped | The capture was over already |

  Recovery of the link (U0, Recovery, U0) is none of these: the relay stays. A halt the computer
  clears is how it stops its own stream, and the firmware adds no stop to it. After a reset the
  stop waits until the computer has set the device up again, or the stay on USB 3 is over: before
  that the link trains, and a design that takes no frame would hold the loop for 10 ms each time.
  No command arrives before the setup, so the stop never overtakes the start of the next capture.

  **A stop that is not taken is sent once more**, at once. The block has just been switched off
  and on, which can be what lets the second one through, and after this nobody else sends one. A
  design that takes neither does not receive, and a third try would not change that.

  **Why 2 s.** The firmware sees a pause only once the computer has used up the reads it has
  waiting (`READS_WAITING` in the driver): 256 of one burst each on macOS, 4 of up to 1 MiB or
  half a second of the stream each elsewhere. A program may stand still that long and 2 s more.
  At the relay's highest rate, about 240 MB/s, 2 s are about 480 MB, nearly all of a 4 Gbit
  DDR3, after which the design drops samples anyway; at lower rates the memory is far from full
  and the limit is the halt itself, which makes the driver's reads fail. A computer that sleeps
  for longer with data to send loses the capture, as it did before.

  **A capture that waits is not ended.** All the firmware sees of the computer is its commands,
  the bursts it takes and the state of the link. A waiting read does not show: the computer asks
  once and then waits to be told. A killed program leaves the link up. The driver of Logica 0.3.0
  to 0.5.0 sends `0xD3` every 2.5 s while a relay is quiet, and that stops when the program is
  killed, but it stops the same way when the computer sleeps or the program is paused, after
  which the capture goes on today. So it stays, purple, until the trigger fires (then the first
  case), or the next program identifies the analyser or starts a capture. To end it sooner a
  driver would have to ask for it: say a number of seconds with the relay (a byte of `0xDB`
  after the arming time, 0 or absent for never) after which silence may end it. Released drivers
  send 0 there and would be unaffected. Neither side does this yet.

  A driver that comes back after a give-up finds the stream endpoint halted: its read fails, it
  does not hang, and the next stream starts after it clears the halt, as Logica 0.4.0 and 0.5.0
  do before each one. It is told no more of the reason than that.
- **Open:** with bursts of sixteen, two of about ten runs of 512 MB ended with the computer
  reporting a failed transfer, at a place where the firmware had noted nothing unusual.
  With bursts of four this was not seen. The pattern comes from memory; nothing is sampled
  yet.
- That firmware started on USB 2 and went to USB 3 only when asked. Since #240 it starts on
  USB 3 ([the rules](#which-usb-link-it-is-on)).

### Staying on USB 3 (2026-12-20)

After the install of the short path (36,556 bytes, CRC-32 `0x7bbe10b2`) the analyser was found
on USB 2 again some minutes after `usb3 stay`, with "waits" in the app's list. The MacBook's
USB log gave the reason: its Type-C port reported a cable change and powered off three times
(at 11:41:25, 11:42:04 and 11:42:06), and each time the analyser came back on USB 2. Unplugged,
the analyser loses its supply: the firmware starts again on USB 2, and the FPGA loads the image
from its flash. Afterwards `usb3 last` said that nothing had been tried since the start, and
`design` got no answer from the FPGA, where build 96 had sent frames. Neither the firmware nor
the app moved it. Then with build 96 loaded and `usb3 stay`, on the same port:

- It stayed on USB 3 for 3 min 35 s with no command at all, then through 44 `dla_fw design`
  in 90 s (every 2 s, each opening the analyser and asking the design), then through 50 lists
  of the devices in 100 s by the engine (`device.list` through `logica mcp --headless`, as the
  window asks every 2 s). It was still on USB 3 11 minutes after the stay.
- No time limit ends the stay once a command came: only `usb3 leave`, a lost link, or no first
  command within 10 s. `usb3 stay` asks two at once. (The firmware of that day; since #240 the
  limit of 10 s is gone and a lost link is tried again on USB 3.)

### Which buffer holds the design's answer (fixed 2026-12-23)

After a capture, opening the analyser often found no report, or old settings (#241). A relay
gives the FPGA its credits two ahead, and the design still holds what is left over: it answers a
describe frame at once, before the firmware has given a credit for the answer. The firmware read
the receive toggle only then, after it had moved, and so read the other buffer. It now clears the
received flag before it sends the frame and tells the buffer from the toggle after the last
frame. Found by reading the code and tested against a stand-in for the link; not tried on the
analyser. A block held over from a capture can still come first: the driver asks again.

### A frame to the design while a block comes in (fixed 2026-12-23)

A stop sometimes left the design capturing (#241). The user field a frame goes out with and
the one of a frame that comes in share two registers (`UDF0`, `UDF1`), so a block that ends
while our frame is being sent can put its own number in place of the frame's kind: the CRC is
right, the block reports the frame as sent and the design refuses it. Found by reading the code
and in simulation (#241); **when the block writes the registers is not documented and was not
measured**. The firmware now looks for a frame that came in meanwhile (the received flag and
the receive sequence) and then sends again, up to 8 times, for the capture design's frames
(1 to 6). A second copy of one that had arrived does no harm: a stop or a light state changes
nothing; a start begins again before any credit for it was given; a trigger table is taken
again, or refused if a capture runs, and stays in force; a describe brings a second report, of
which the last is read; an outputs frame sets the same outputs, and with "align" restarts
their phases once more, microseconds after the first. Frames of other kinds, for bench
designs that answer them, go once.

**Since 2026-12-31 the firmware also waits for a quiet link first.** With outputs changed during a
relay, the count of refused frames rose on the device (below): sending again made up for the lost
copies, but each was one the design refused. Before it writes the user field the firmware now waits
until the FPGA's request and valid lines (PA18, PA6) have been low for half a microsecond, at most 1 ms;
nothing is asked of the FPGA meanwhile, so it takes no longer than the two blocks that are owed. A
block can still begin right after the last look, so sending again stays. When all 8 copies met a
block, the reply no longer says that the frame went: nobody knows. The HSPI block and the relay go on.
In the emulator, with blocks at 80 MB/s (32 channels at 20 MS/s), 11 copies of 1,333 frames met a block
instead of 181, and with blocks at 256 MB/s none of 571 instead of 67. On one DLA-32 Plus (trial
0.0.208, 2026-12-31) the count of refused frames then rose by 0 or 1 for 585 changes in each of six
modes, instead of by up to 29. In 10,015 changes at 32 channels and 20 MS/s it rose by 29, about 1
in 345.

The design can still ask to send its next block in the very moment in which the MCU asks. It then takes
its request back and sends the same block after our frame (`gateware/send/rtl/hspi_sender.v`). The
emulator has a run in which that happens at every tenth frame, with the request that went away
reported by the MCU's block as a damaged frame. That is the emulator's assumption. On the device the
block does report frames of which none is lost, seldom and only seen beside changes (#484); why it does
was not measured.

### The outputs while a relay runs

An outputs frame (`0xDC` 7 with free bits 5) goes to the design while a relay runs (#470); bit 7 of
byte 12 of the describe reply says that the firmware does this. The relay's loop does no more work
for it: the frame is sent where the command is handled, and the block's receive side is left alone.
At most two blocks are owed then, so it is sent three times at most. The host has to take its reads
back first, as for any command beside a stream (below).

A frame that does not go within 10 ms has the HSPI block switched off and on again. A relay cannot
go on after that, as the block's numbers and buffers begin anew, so it ends: the host gets the reply
that says so, the stream's endpoint is halted, the design is told to stop and the outputs go off.
The same now holds for a stop frame that does not go.

On the computer: unit tests, the emulator (outputs set with the reads taken back, 99 of 99
frames right; beside bursts with frames at 256 MB/s, 571 of 571; a design that takes no frame, where
the relay ends), and the design in simulation ([gateware/fast](../../gateware/fast/README.md#the-outputs)).

On one DLA-32 Plus on 2026-12-31, with a trial image (0.0.205) from before the wait for a quiet link:
a change every 100 ms for 60 s in each of six modes, 3,510 changes and 29.3 billion edges, each edge at
its place; 740 of 740 switchings seen on the pin; 100 of 100 captures changed while they waited for
their trigger. The design's count of refused frames rose by 4, 10 and 29 for 585 changes at 32
channels and 50, 10 and 20 MS/s, not at 8, 4 and 2 channels, and not without changes or without a relay.

On the same analyser with trial 0.0.208 (2026-12-31 to 2027-01-01), which has the wait and the rest of
the code of 0.1.1 (another version number): 14 captures of 60 s with a change every 100 ms, 8,190 changes in six modes, 7 of
the captures at 32 channels and 20 MS/s. All were whole, with 80.0 billion edges and none wrong, and
each change was seen on the pin, after 7 ms as a rule (median) and 17 ms at most. 5,920 more changes at
20 MS/s ended no capture either. Changed before a trigger: 100 of 100. The outputs went off 5.0 s after a
program was frozen or killed in a capture, and 3.0 s before a trigger, which was about 5 s after the
driver's last word; one try each.

Later on 2026-12-31 and 2027-01-01 with the same image, from the driver of `main`:

- **4 h 22 min in one capture after the other,** up to an hour each, in seven modes, an output changed
  every 100 ms: 157,405 changes, all seen on the pin (31 ms at most), 1.46 trillion edges and none
  wrong, no early end, no drop. The link reported 367 refused frames and 168 bad frames or
  overflows, none of which cost a block.
- **The relay rate:** 301.2, 304.6 and 305.2 MB/s with the release pattern design, every block right.
- **After the analyser was unplugged and plugged in:** the four outputs low before any command to
  the analyser, and captures right on all 32 inputs in six modes.
- **A change from Logica's window** (the app of 0.5.0) in a 60 s capture at 32 channels and 50 MS/s:
  on, another frequency, another duty and off, each seen on the pin. Its edges were not compared.
- **The cable pulled during a capture** with two outputs on: the capture ended, the outputs were low
  by the time the computer saw the analyser gone, and after plugging in again they stayed off and
  two captures were right.

**Not tested:** a DLA-16 Plus, a computer that sleeps during a capture, and a block really lost on a
device.

### A command while a stream runs (changed on 2026-12-24, still breaks the stream)

**The change below did not cure it.** On 2026-12-25 commands at any moment of a burst broke 6 of 6
streams of 32 channels at 10 MS/s, and after that the analyser answered nothing on USB 3
([what ran](#installed-on-2026-12-25-what-ran)). The cause given here is not the cause of that: in two
of three captures read out no event had met another and none was lost, and a status request on
endpoint 0 breaks a stream just as well ([measured](#what-breaks-a-stream-measured-on-2026-12-25)).
How fast it breaks depends on the signal, and a command while the stream is not asked for is safe
([measured](#the-input-decides-and-a-pause-makes-commands-safe-measured-later-on-2026-12-25)).
What is known of the cause, and why the firmware does not repair it, is in
[usb3-research.md](../usb3-research.md#another-transfer-beside-a-stream).

On 2026-12-24 a command during a stream of 32 channels at 20 or 50 MS/s broke the stream, 10 of 10
(#300). The block says in one register (`USB_STATUS`) that a transaction has ended and on which
endpoint, and a write to it clears what it says. The firmware read a command's event, handled it
and wrote; a burst of the stream that ended in between was cleared with it, unseen, and nothing
armed the next one. The same can happen to a command, or to the taking of its reply, while the
stream's event is handled.

What speaks for it is the time at which each of the 27 streams died in the bench's logs. In 10 the
command and its reply were done, and the read failed 30.1 or 30.2 ms after the command: 5 ms until
the firmware tells the host again of a burst that has gone long ago, then 25 ms until the host
gives a transaction up that nobody answers. In 15 the command or its reply was still open, and that
took the 25 ms alone. (The other 2 failed within 0.1 ms.) Up to 10 MS/s nothing broke, though the
fault is the same there: the test sent each command a fixed time after a burst, and there the next
burst came later than that. **That is a conclusion from the code and the logs, not a measurement**,
and how the block keeps two events is not documented.

- **Acknowledged only when named.** The register is written only while it names the event that is
  handled. If it names any event afterwards, one of the same endpoint may come a second time; such a
  report finds nothing gone, or a burst that is still on its way, and changes nothing.
- **Found without an event.** An endpoint whose sequence number says that its packets have gone is
  handled as if the event had come: a burst that went whole after it has stood for 5 µs, one the host
  stopped in the middle after 50 µs, a command or a taken reply at the second look, 50 µs apart. For
  commands that runs without a stream too, as nothing else would arm the endpoint again before the
  link comes up anew. A control request is not looked for: the host repeats it.
- **What a lost event costs.** In the simulation a whole burst goes on less than 30 µs after its end
  and one the host stopped after up to 110 µs. The relay's ring holds 190 µs of blocks at 250 MB/s, so
  the second, with a long command on top, can use most of that and is a **possible cause of dropped
  blocks** at the highest rates.
- **What a burst costs.** In a relay's usual case 9 accesses to the block's registers from the look
  that finds the event to telling the host, where it was 7: two more reads of `USB_STATUS`. Every
  eighth look that finds nothing reads the timer, and the endpoint's register once a burst has been
  out for 16 µs. Whether that costs throughput has to be measured.
- `usb3 last` says after a stay how often another event was there after one was acknowledged, and how
  often one was lost and found. Both at 0 after commands that broke a stream would mean that the
  cause is another one. Many of the first in a stream without a command would mean that the register
  is slow to clear, which does no harm.

The order of these steps is in `src/events.rs`, with the registers behind a trait, and the chip and
the tests run the same code. The tests put a simulated host behind four stand-ins for the block: one
that keeps the newest event only, one that keeps one of each endpoint, and two that keep all and show
the oldest or the newest first. The host sends commands at any moment, stops bursts, and checks that
every packet comes once and in order and that nothing is written to an endpoint whose packets are on
their way. With the steps as they were before, the stream and the commands stand still there. What the
tests do not run is `src/usb3_block.rs` itself, which joins the steps to the registers and the relay.

### What is kept of a failure of the USB 3 link

When the link fails, the analyser often answers nothing afterwards, and unplugging it clears what it
knew. So the firmware keeps the first failure (`src/failure.rs`, #300). **Nothing of this has run on
a device.**

`dla_fw usb3 failure` says in words what is kept: why the record was made; where the firmware
believed the stream, the command's and the reply's endpoint to be and what the block's registers
said of each; the counts of events that met, were lost or were held; the turns of the loop and the
longest one; and the last 32 steps on the command endpoints and of the link, with their times.

**A crash.** When the processor stops on an exception, the trap handler (`src/start.rs`) notes its
cause (`mcause`) and address (`mepc`) as the last step, on a fresh stack, and stops until the watchdog
restarts the chip. The start after that makes the record, over any record from before, and
`dla_fw usb3 failure` names the cause and the address (#485). The emulator raises an exception in the
middle of a relay and looks for the note; the start after it is covered by unit tests only.

**When a record is made**, and what replaces it:

| Sign | Replaced by |
|---|---|
| nothing of a burst taken for 5 ms, so that the host is told again | nothing. If the host takes it after all, the record is dropped and counted: the computer was slow |
| a reply not taken for 10 ms while a stream runs | nothing. Dropped in the same way when it is taken |
| the command endpoint without a buffer for 10 ms | nothing |
| the host started the command's or the reply's endpoint again, as after a transfer that failed | nothing |
| the link reset or gone under a stream | nothing |
| the chip started again without the firmware having asked for it (watchdog, a panic, an exception) | nothing. One of an exception replaces any other |
| something waited for the host and nothing was heard on any endpoint for 1 s; only with `restarts-silent`, and only when none of the signs above was there first | nothing |
| the link reset with no stream running; kept only when nothing is held | any of those above |
| the host stopped a stream, or stopped one whose burst had waited | any other, and the next stop: every program does that. But not a reset with no stream running, which `dla_fw recover` makes. Followed by a sign of a failed transfer within 2 s, or by a cleared halt before another reply was taken, it is the failure itself and stays |

`usb3 failure forget` drops it, so that the next failure makes one.

**How it is read: after the stream, never beside one.** On the bench on 2026-12-25 any transfer beside
a stream could break it, status requests on endpoint 0 too (#340), and when the analyser hung,
endpoint 0 was silent as well. So the order is:

1. The stream has ended or broken: `dla_fw usb3 failure`.
2. No answer: `dla_fw recover` (#339), which resets the analyser over USB. That ended both hangs in
   0.5 s. Then `dla_fw usb3 failure`.
3. Only then unplug it, which clears the record.

Read it before anything else is tried: the reset does not replace the record of a stopped stream, but
one thing can. When the analyser went on answering commands after the stop, and more than 2 s later
the computer starts the command's or the reply's endpoint again, as `dla_fw recover` does before the
reset, that counts as a new failure. The record is then of that moment, without the stream. In a hang
where endpoint 0 is silent too, those requests do not reach the firmware.

On USB 3 it is read with the vendor request `0x4C` on endpoint 0 (`bmRequestType` `0xC0`):
value 0 gives the record, 512 bytes, and value 1 (`usb3 failure now`) the state of that moment. That
needs no other endpoint and changes nothing in the analyser. The command `0xDD` gives the same in pieces of 56 bytes, on USB 2 too, and
is refused while a relay runs.

**What it outlasts.** A reset over USB: the firmware runs on, and its handling of one writes nothing
over the record (from the code; the recorder's part is tested, a real reset is not). A move to USB 2 and
back, in the same way. **A restart of the chip too, as far as is known:** the record lies in 960 bytes of RAMX, from `0x20020C40`, that neither this
firmware nor the bootloader uses for anything else and that no start-up code clears. A mark and a
checksum tell whether it is whole. That RAMX keeps its content through a restart the firmware asks
for is known from the 64 bytes just before it: the try of USB 3 that is kept there was read back
after one (`usb3 away chip`, [2026-12-14](#the-usb-3-link-2026-12-14)). For these addresses, for a
restart by the watchdog and for the way through the bootloader it is concluded from that, not
measured. Losing the supply clears it.

**What it costs.** 960 bytes of RAMX and 8 of RAM. A burst of a stream is not noted, so its usual
path has the same nine accesses to the block's registers (tested) and, by the length of the code, at
most about 40 instructions more, with every behaviour off, under 0.4 µs of the 16 µs a burst has at 250 MB/s. A command beside
a stream is noted twice, after the host has been told. Making the record is estimated at 20 to 40 µs,
once, where the relay's ring holds 190 µs. None of these times is measured.

**Behaviours to compare.** `usb3 behaviour <name>...` switches exactly the named ones on, until the
firmware starts again; `usual` switches all off, which every start does too. None is a proven cure,
so none is the default. A stream takes them from its start on, as the command is refused while a
relay runs.

| Name | What is different | For the question |
|---|---|---|
| `no-search` | an event that never came is not looked for. One that came and was held still is | does the search of #301 act on an endpoint in the middle of a packet? A lost event then ends the stream: in the simulation it does with three of the four stand-ins for the block |
| `between-bursts` | an event of endpoint 0 or of the command endpoints is acknowledged at once, and handled only when no burst is out, after 1 ms at the latest. So these endpoints are armed, and the host told of them, only between two bursts | does it matter that another endpoint is served while endpoint 1 sends? The host still chooses when it sends: a command's packet, a request and the fetching of a reply can meet a burst. An event found by the search is still handled at once |
| `spaced-ready` | at least 2 µs between two writes to `USB_FC_CTRL`, whichever endpoint they are for | is a "ready" lost when another follows it too soon? |
| `held-looks-again` | an event of the command endpoints that is held for a second report counts after all when the block has no buffer left there, and the host is told again when it has | does holding an event leave endpoint 2 without a buffer? |
| `restarts-silent` | when a burst or a reply waits for the host and no endpoint had an event for 1 s, the firmware takes the link for lost: it switches its USB 3 block off, waits 100 ms and starts it again, up to 3 times within 5 s, then it goes to USB 2. Outputs go off, as whenever the host goes | does the block come back without the host's reset? |
| `quick-relay` | a relay that has half its ring or more waiting for the host looks at nothing but its burst when that is about to end, for 5.5 µs at most, with the next one worked out before. It acknowledges the end before it waits for the register to be steady | how much faster is a relay that arms about 1 µs sooner (#532)? |
| `announces-4`, `announces-5` | the stream's endpoint is announced with bursts of 4 or 5 packets and not 16. The computer reads that when USB 3 starts, so `usb3 leave` and `usb3 stay` come after it. Only one of the two can be on | does the host stop fewer bursts when it knows their length? |

**What they cost in stream rate**, from the code and the simulation, not measured:

- `between-bursts`: nothing while nothing comes beside the stream. The next burst waits until the
  event is handled, about 6 µs of sending for each command in the simulation, where a command takes up
  to 10 µs to handle: 0.1 % at 200 commands a second, 5 % at the 8,000 a second of the simulation. A
  request on endpoint 0 has three such events, not simulated.
- `spaced-ready`: under 1 % in the same simulation.
- `quick-relay`: it is there to gain. In the emulator a relay goes from 267 to 286 MB/s, and beside
  commands that come all the time from 229 to 224. What is expected on the analyser, and the plan to
  measure it, are in [usb3-research.md](../usb3-research.md#how-fast-it-could-be-and-what-hydrausb3-does).
- `restarts-silent`: nothing. It is looked at once in a millisecond, not at a burst. What it costs is
  the connection when it is wrong: a program that is frozen for 1 s with a burst waiting, or that ended
  without taking its reply, looks the same from the analyser as a stuck block, and then the analyser
  leaves the computer for a moment. Without it such a stream is given up after 2 s and the connection
  stays. A block that goes silent while nothing waits is not noticed.

The tests run the first four and `quick-relay` with the same simulated host as above: no packet and no
command is lost or repeated by them, but for the stop named with `no-search`. Of `restarts-silent` they run when a silence has
lasted (`src/stall.rs`) and what the link does then (`src/link.rs`). The recorder, the
command and the words are tested on the computer against the firmware's own code; the hooks in
`src/usb3_block.rs`, and with them endpoint 0 between bursts, are read, not run.

**The watchdog** would end a hang of the loop and would leave a record that says where the loop was.
It is not switched on by this. What it needs first is in
[first-flash-write.md](../../devices/fnirsi-dla/docs/first-flash-write.md), step 3: its path has never
run on a device, and it ends in the bootloader, which waits there for the host. Nor would it help
against a hang in which the loop goes on turning, which the record's count of turns tells.

## A request that comes while the loop is away

On USB 2 the firmware looks at the block's flags at every turn of its loop. When the loop is away
for some milliseconds, two events can wait at once: the end of the last transfer and the
computer's next request. The firmware handled the request first and prepared its answer; the older
end of a transfer, handled second, made the control endpoint quiet and took that answer away. The
analyser then said "busy" until the computer gave the request up, which takes seconds. Now what has
ended comes first, then a bus reset, then the request (`src/usb2_events.rs`, #313).

**It is the likely cause of the late start of 2026-12-24, inferred from the code and not measured.**
The image of `6d1c96e` asked the FPGA's design for its report in the same turn in which it took "set
configuration", about 12 ms with a design that does not answer, while the computer still sends
requests, and ten times in all in about 1.1 s. A few requests lost that way could add up to the 15
to 20 s. Since #240 the firmware asks nothing until 1 s after the enumeration or the first command, so
the start is less exposed; a request in any later pause could still be lost.

The tests run the chip's own order of steps against a stand-in for the block, with the loop held up
at every moment of an enumeration. Not known, and the same as before:

- Whether the block takes a request while an ended transfer waits, as USB asks of a device. No
  document of ours says it. If it does not, the two events never wait together, and the late start
  has another cause.
- Whether the block still names the ended transfer when a request comes on top of it. For the
  control endpoint both cases are tested. If it names the request instead, a command that arrived
  just before is lost, and the driver sees a command without a reply.
- Whether the block takes back a refusal ("stall") by itself when the next request comes. If not, a
  request right after a refused one, with the loop away, is refused too.

## Installed on 2026-12-24: what ran

The image of `6d1c96e` (the same bytes as `main` at `5f01a4b` builds: 43,832 bytes, CRC-32
`0x1f5bb15f`, record kind "ours", watchdog off) was installed on the maintainer's DLA-32 Plus
through the bootloader on 2026-12-24, and `dla_boot verify` found the flash to match (#241). The
bench check ran the driver of `main` at `2f89fa1`, with builds 246 (test pattern) and 245
(release) of [gateware/fast](../../gateware/fast/README.md#the-release-build-on-a-device) loaded
over USB into the FPGA's memory, nothing wired and no output switched on. It did not write the
FPGA's flash.

**The first start was late.** The computer connected the analyser at once after the restart, but
it answered only between 15 and 20 s after it, on USB 2. The image before took under 5 s
(2026-12-20). The likely cause is a request whose answer was lost
([above](#a-request-that-comes-while-the-loop-is-away)); the fix has not run on a device.

| Checked | Result |
|---|---|
| `dla_fw load`, twice, and `usb3 stay`, twice | loads of 2 s; off USB for 0.12 and 0.14 s at the move |
| Serial number, `dla_probe` | there on USB 2 and USB 3, the same; "Logica 0.1.0" |
| Triggers after 1.05 to 10.5 s; triggers that never come, stopped after 0.7 to 10 s | 6 of 6 and 13 of 13 right |
| A program killed while waiting or streaming; frozen 6 s while streaming | the next captures right (5 of 5); a failed read, then right (2 of 2) |
| A command during a stream of 32 channels, up to 10 MS/s | refused with reason 8, 20 of 20 captures right |
| The design's report at each opening | there at each of 716 |
| Stops, each followed by a trigger table: 4,325, and about 5,000 more | none failed; see below |

What this says of the faults of 2026-12-23:

| Fault | Fix | Seen on 2026-12-24 |
|---|---|---|
| An old or missing report | #276 (firmware), #277 (driver) | not seen |
| An edge lost after 16,384 busy samples | #275 (driver) | not seen in 6,437 captures of 1 channel at 1 GS/s |
| A stop that does not end the capture | #282 (firmware), #285 (design) | no capture affected, **not proven gone** (below) |
| A relay ended after 2 s without blocks | #274 (firmware) | not seen |

The driver sends a refused trigger table again by itself, so that a stop that failed could stay
unseen there. In the further 5,000 stops the design's count of refused frames went up by 2 (1 in
2,487 stops at 1 channel and 1 GS/s, 1 in 603 at 4 channels and 500 MS/s, 0 in 1,965 at 32
channels and 10 to 40 MS/s); the count does not say which frame it was.

**Found in this run:**

- A command during a stream of 32 channels at 20 or 50 MS/s breaks the stream (10 of 10; without
  commands 6 of 6 right). The driver sends none while samples come. **Changed in code since,
  and it still breaks** (2026-12-25): the supposed cause is in the firmware
  ([above](#a-command-while-a-stream-runs-changed-on-2026-12-24-still-breaks-the-stream), #300).
- A program frozen for 6 s while its capture waits for a trigger loses the capture, with the
  message that the capture design stopped sending (2 of 2; frozen 1 and 3 s: right). **Fixed in
  code since, not run on a device:** the firmware took the all-off frame of every opening for one
  that may have switched an output on, and ended the relay after 5 s of silence (#300). In a test
  the capture is lost before the change and kept after it.
- One capture of 61 right after a killed program was not right, with no reason printed; not seen
  again in 10 repeats.

Not run: outputs, signals on the inputs (a capture right with nothing wired does not show that
the inputs are captured right), a replug or a cold start, sleep, long runs, the light seen by
anyone, and the newer firmware of `main`, which starts on USB 3.

## Installed on 2026-12-25: what ran

The image of `main` at `b849cb5` (54,532 bytes, CRC-32 `0x34badaf8`, SHA-256 `5ad20176...`, record
kind "ours", watchdog off) was installed on the maintainer's DLA-32 Plus through the bootloader over
the image of 2026-12-24, and `dla_boot verify` found the flash to match. The FPGA's flash was not
written and no output was switched on. Whether the inputs were unwired is not confirmed. Host: macOS,
load average 4.7, another USB analyser connected to another port.

**What failed, and what it stopped.** With build 246 (the release pattern build, `f25e7ddd...`)
loaded over USB, `dla_aside 32 10 10 2` sent commands at any moment of a burst during a stream of 32
channels at 10 MS/s (40 MB/s):

- Captures 1 to 6 broke after 2.6 to 7.3 MB, with "not responding" (`0xe00002ed`). Of 171 commands
  168 were refused with reason 8 as they should be; the last one of captures 2, 4 and 6 had no answer.
- Captures 7 to 10 failed at once with "endpoint stalled", before a command was sent.
- After that every command failed with `0xe00002ed`, still so 5 minutes later, while the computer went
  on listing the analyser on USB 3. Nothing more could be run, and nothing was tried to bring it back:
  it has to be unplugged.

On 2026-12-24 20 of 20 captures at 10 MS/s were right with the image before, but the commands then
followed the end of a burst by a fixed time, so the two runs do not say that the new image is worse.
There was no run of the same capture without commands. `usb3 last`, which would say whether events met
or were lost, needs a command and could not be read.

| Checked | Result |
|---|---|
| Which link after the restart | USB 3 (5 Gbit/s) by itself, in the computer's list 0.09 s after it |
| Time from the restart to the first answer | 4.2 s; the image before took 15 to 20 s, on USB 2. One restart |
| What it waited for | not a request without an answer: the firmware's list has every request of the enumeration done at 120 ms and the next one at 4,236 ms, when the tool opened it. Before that the tool did not find it in the computer's list. Why is not known |
| Serial number | `0119074154`, the same on USB 2 and USB 3; `1337` in the bootloader |
| `usb3 leave` | on USB 2, first command answered; describe gives "asked" as the reason |
| The design in the flash | "starting" at 4 s, "silent" at 16 s; `dla_probe` says it does not answer, also after the reload |
| `dla_fw load` of build 246, then `usb3 stay` | loaded, on USB 3, the design's report there, 32 channels offered |

Not run, because the analyser stopped answering: commands at 20 and 50 MS/s, a program frozen for 6 s
while it waits for a trigger, and triggers and stops with this image. Not run, because it needs hands:
a replug or a cold start, a USB 2 port or cable, sleep. #313 is about a start on USB 2, which did not
happen here, so its fix has still not been tried. What was run after a replug the same evening is
in the next section.

## The relay looked at in time: measured on 2026-12-25

The image of `ec9a748` (52,720 bytes, CRC-32 `0x5ef420b6`, SHA-256
`27f9c571ca06550b4533f35468ed19e101a4bba9138d7b2c842c9d1b1b662731`) is installed on the
maintainer's DLA-32 Plus since 2026-12-25 (#356; why it was slow before is in
`../usb3-research.md`, "Who looks at the relay decides its rate").

- **The test pattern**, build 246, relays of 262,144 blocks in bursts of 4: 302.4, 306.0, 307.2 and
  307.2 MB/s, every sample right and no block lost. The test stream: 311.6 and 311.5 MiB/s, which
  is 326.7 and 326.6 MB/s.
- **Real inputs**, build 245, idle, 10 s each, every one as fast as the signal: 8 channels at
  250 MS/s 255.5 MB/s, 4 at 500 MS/s 244.3, 16 at 125 MS/s 135.3, 32 at 50 MS/s 180.2, 1 at 1 GS/s
  127.7.
- **Every step of a counting signal**, 40 s each: 953,693,919 steps at 24 million a second (8
  channels, 250 MS/s) and 1,192,304,809 at 30 million (4 channels, 500 MS/s). None wrong, missing
  or doubled.
- **While the computer is busy**, the same signal: 150 s under memory load at 4 channels and 500 MS/s
  (244.4 MB/s) and at 8 and 250 MS/s (255.5), 60 s under disk load at 8 and 250 (255.5), 60 s under
  processor load at 4 and 500 (244.3). No drop, and no run took longer than its signal.
- **Commands beside a stream**, one every 5 ms, 3 captures of 4 s in each of three modes (8 channels at
  250 MS/s, 32 at 50, 4 at 500): with the reads taken back first, as the driver does it, all 9 were
  whole. Without that each mode broke in its first capture, as before (#300).

## What breaks a stream: measured on 2026-12-25

The same analyser and image, after a replug; 19:09 to 19:20. Host: a MacBook with macOS 27.4 on its
own port, load average 1.4 to 1.9, another USB analyser on another port. Build 246 over USB, no output
on, no flash written, nothing installed. 32 channels, commands about 5 ms apart from the second
MiB on, unless it says otherwise. The captures here were checked for their length and the messages of
the driver, those with `dla_trigger` also sample by sample.

**Anything sent beside a fast stream breaks it; alone it runs.** "Not responding" is `0xe00002ed`, which
macOS logs as "transaction error": the analyser did not answer the computer within 25 ms.
Commands were tried at every rate; the packets and the status requests only at 10 MS/s and beside the
test pattern.

| Beside the stream | Rate | Broke | Sent |
|---|---|---|---|
| nothing | 10, 20, 50 MS/s | 0 of 39 captures | |
| commands | 1 MS/s, 10 s each | 0 of 3 | 4,680 |
| commands | 2 MS/s, 4 s each | 0 of 3 | 1,988 |
| commands | 5 MS/s | 3 of 3 | 319 |
| commands | 10 MS/s | 46 of 46 | 974 |
| commands | 20 MS/s | 3 of 3 | 34 |
| commands | 50 MS/s | 3 of 3 | 13 |
| two bytes on `0x02` that are no command, so without a reply | 10 MS/s | 6 of 6 | 179 |
| status requests on endpoint 0 | 10 MS/s | 6 of 6 | 99 |
| commands, relay in bursts of 1 packet instead of 4 | 10 MS/s | 5 of 5 | 68 |
| commands, bursts of 2 packets | 10 MS/s | 5 of 5 | 197 |
| nothing, the firmware's own test pattern | as fast as it goes | 0 of 6 streams of 256 MiB | |
| any of the three, the firmware's own test pattern | as fast as it goes | 8 of 8 | 21 |

A ninth stream of the test pattern failed at its start with "endpoint stalled", before anything was
sent beside it; the stream before it had just broken.

**Which endpoint fails first: either.** Of the 46 at 10 MS/s it was `0x02`, the command's write, in
21, and `0x81`, the stream, in 25; `0x82` never. With status requests it was endpoint 0 in 3 of 6. In
50 of the 55 captures from 5 to 50 MS/s the failure came 25.1 to 25.4 ms after the last command, so the
transfer that failed was started with it; in the other 5 it came after 30.2 ms, which is the 5 ms until
the firmware tells the host again and the 25 ms. When the command failed (24 of the 55), **the stream
was not broken**: all 256 reads that still waited were filled, and in the capture read out the count
of bursts was right to the byte. The driver took that for a broken stream. Once, at 50 MS/s, the reply
to a command came a second time instead of the next one's.

**What the firmware noted** (`usb3 last`, three captures at 10 MS/s): no event met another's in any of
them, and in one of the three one event had been lost and found.

**The hang is the whole USB block, and a USB reset ends it.** The tool as it was in the first run
(which starts only `0x81` again) hung the analyser at its fifth failure. Endpoint 0 was then silent
too. `dla_fw recover` cleared no halt, as that needs endpoint 0; its reset over USB brought the
analyser back in 0.5 s, on USB 3 and with build 246 still in the FPGA, and captures without commands
were right after it. The firmware's clock had run on through the hang, so the firmware did not restart
and its loop did not stand still for good.

Starting `0x02` and `0x82` again too (the driver does since) makes it rarer at most: the same tool on
that driver hung once in three runs of 15 captures, at the twelfth failure, and the reset helped again.
In both hangs `0x02` and `0x81` had failed in the same millisecond; that also happened three times
without a hang. After each of the 92 single runs with a failure (one failure to a run) the
analyser answered: the 85 in the table that broke, the ninth stream of the test pattern, and 6 with the
relay in bursts of 8 packets. Those 6 are not in the table because they show nothing about what is
sent beside a stream: each failed after 8,192 bytes, before anything was sent, also the one where
nothing was to be sent. Why is not known.

**What is left as the cause.**

- Not the reply, not endpoint 2, not the relay, the FPGA's link or bursts of several packets: each was
  taken away and it still broke. Not lost events alone.
- *Inferred:* the block does not answer a request on one endpoint when it comes while data of the
  stream is on the wire. From 10 MS/s on, the failures per command times the time between two
  bursts give 7 to 8 µs; four packets are on the wire for about 8 µs at 5 Gbit/s. The counts at 20 and
  50 MS/s are small. It then stays silent on that endpoint, as the computer's further tries within
  25 ms had no answer either.
- *Not explained:* the same sum gives some 20 failures at 1 MS/s and at 2 MS/s, and there were none.
- *Not excluded:* the computer's side. Only one computer was used.

**Also run, all right:** 5,259 captures with `dla_trigger` at 10 and 50 MS/s before this and 793 after
it, none wrong; 9 waits for a trigger that never comes, stopped, each followed by two right captures; in
three of those the program was frozen for 6 s while it waited, which lost the capture on
2026-12-24.

**For the next image.** Built since, not run on a device
([the record and the behaviours](#what-is-kept-of-a-failure-of-the-usb-3-link)):

- A record that freezes at the first trouble and lives through a USB reset. The list of 16 entries
  does not: the requests of the new enumeration push everything out. It should hold `USB_STATUS`, the
  control registers of endpoints 0, 1 and 2, `LINK_STATUS`, `LINK_ERR_CNT`, what the firmware believed of
  each endpoint, and the last steps with their times.
- It must be read **after** the stream, not during it: a request on endpoint 0 breaks a stream too.
- Two behaviours to choose from at the relay's start, to compare without another installation: as now,
  and with endpoints 0 and 2 armed or told only while no burst is out.
- A way out of the hang by itself: when nothing at all has ended for some time although the host is
  there, start the USB 3 block again, which is what the reset does.

Until the cause is found the rule stays: nothing is sent while the computer asks for the stream.

### The input decides, and a pause makes commands safe: measured later on 2026-12-25

The image of `cfa4b52` with the record and the behaviours, design build 245, 32 channels, commands
about 1 ms apart, the STM32H743 board as the signal on the inputs, the record cleared
(`dla_fw usb3 failure forget`) after every reading.

| The inputs | How the commands went | Rate | Runs that broke | Commands |
|---|---|---|---|---|
| still | beside the stream | 10 MS/s | 0 of 5 | 3,235 |
| still, the computer's processors loaded | beside the stream | 10 MS/s | 0 | 9,283 |
| 500,000 new values a second | beside the stream | 10 MS/s | 0 of 5 | 13,919 |
| 5 million new values a second | beside the stream | 10 MS/s | 5 of 5, after 5 to 41 commands | 85 |
| 5 million, in a second session | beside the stream | 10 MS/s | 3 of 3 | 24 |
| 5 million | with the stream not asked for | 10 MS/s | 0 of 12 captures | 9,962 |
| 5 million | with the stream not asked for | 50 MS/s | 0 of 12 captures, nothing dropped | 11,539 |
| 5 million, each behaviour alone and three together | beside the stream | 10 MS/s | 18 of 18 | 20 to 72 a run |

- **What the stream carries decides.** A signal that hardly packs fills the link, and then a few
  commands are enough. A test of commands beside a stream says nothing without the signal it had.
- **None of the behaviours is the cure:** no-search, between-bursts, spaced-ready, held-looks-again,
  and the last three together.
- **A pause is.** `dla_aside ... quiet` queues no new read, lets the queued ones finish, waits 300 µs,
  sends the command, takes its reply and only then asks for the stream again; the analyser's DDR3
  keeps what comes meanwhile. How long the queued reads take depends on the signal: up to 34 ms with 8
  of them and still inputs, which fill a read slowly.
- **The driver keeps to it** (tested against a replay; the command before a trigger was not run on a
  device). While samples flow it
  sends nothing: taking the stream keeps the outputs on. The one command it sends beside a stream is
  the `0xD3` into a relay that is quiet, as before a trigger. It goes every 2.5 s, half the firmware's
  limit, and not every 250 ms as before, and only after the driver has taken its waiting reads back. If
  these had brought something, the trigger has fired and no command is sent.
- **Reads that are taken back lose nothing,** measured the same night with 5 million new values a second
  and `dla_aside ... back`, which has the driver take its waiting reads back every 5 ms in the middle of
  the stream: 14 of 14 captures right and complete, 4 each with 32 channels at 10 and at 50 MS/s, 3 each
  with 16 at 125 MS/s and 8 at 250 MS/s. That was 3,322 times, and 53 of the reads had brought a part of
  theirs. Not run at 500 MS/s and 1 GS/s.
- **Two repairs in the firmware were tried and failed** (#348, closed without merging): arming anew what
  rests for 5 ms, and counting a last packet that stands as taken. With commands 1 ms apart beside the
  stream at 10 MS/s all 16 runs broke, 4 each: 76 commands without them, 85 and 56 with either, 71
  with both. What was found of the cause since is in
  [usb3-research.md](../usb3-research.md#another-transfer-beside-a-stream): no write of the firmware's
  breaks the stream, so none is planned to repair it.
- Stopping a capture early with this signal gave no warning in 36 of 36: the driver cancels its reads
  before it sends the stop.

## After the installation: what the bench must look at

What the image of 2026-12-24 [showed](#installed-on-2026-12-24-what-ran) is marked "seen on
2026-12-24". The rest has not been seen on a device, and much of it needs a newer image than that
one.

- What `dla_fw describe` says of the design: starting just after plugging in and answered a few
  seconds later, with our design in the flash; silent about 10 s after plugging in with FNIRSI's
  image there, with the FPGA's supply switched off and on exactly once; a design loaded from the
  bench is not reloaded.
- After an installation and after `0x90`, on a USB 2 port and with a design that does not answer:
  the computer has the analyser within 5 s, 10 of 10 times (#313, not run).
- **The relay's rate, after every installation**, with the design of build 246 loaded and on USB 3:
  `dla_fw usb3 relay 262144 4 100000000 counted` three times and `dla_fw usb3 stream` once. Each run
  at least 280 MB/s. `usb3 leave` then says how often the host stopped a burst and how many of a
  thousand events were answered on the short path: with S stops in 65,536 bursts at least
  990 x 65,536 / (65,536 + S). An image below that is not kept: one that passed every other step had
  lost a tenth of its rate unnoticed (#356). Seen on 2026-12-25: 291.7 and 326.6 MB/s, 7,130 stops
  and 901.
- On a USB 2 port, a USB 2 cable and after `usb3 leave`, describe gives the reason that fits, and
  the app shows its sentence.
- A computer that wakes after a minute and after an hour, the analyser on USB 3 before: on USB 3
  afterwards, also when it was found on USB 2 first; how often the device is seen to come and go.
  On a USB 2 port and cable: no switching at plug-in, once after a sleep. Whether the computer
  complains about a device that leaves 200 ms after it was enumerated (Windows above all).
- With an output on and a capture waiting for its trigger for a minute, the capture goes on; with
  the program stopped in a debugger, the relay ends and the outputs go off after 5 s (with 0.1.0
  about 7 s in all on a device, 2026-12-31).
- With an output on and samples coming, at 1 GS/s: the program frozen, and killed, 3 times each:
  off 5 s after its last read (7 s with 0.1.0).

- Triggers that come after 3 and after 10 s give their captures, and a stop after such a wait
  ends the capture. Seen on 2026-12-24.
- A program killed while its capture waits: the next one identifies the analyser and captures,
  with and without a trigger, without replugging. Seen on 2026-12-24 with a trigger (without:
  not tried), but for one capture that was not right.
- A command during a capture (a stream that runs): refused with reason 8, the capture goes on.
  Seen on 2026-12-24 up to 10 MS/s on 32 channels; at 20 and 50 MS/s the stream broke. On
  2026-12-25, with the change of #300, it broke at 10 MS/s with commands at any moment of a burst
  (`dla_aside`), and the same evening from 5 MS/s on; at 10 MS/s also with a packet that has no reply
  or a status request on endpoint 0 ([measured](#what-breaks-a-stream-measured-on-2026-12-25)).
- A program frozen for a minute while its capture waits, no output on: the capture goes on (#300;
  for 6 s seen on 2026-12-25, 3 of 3; a minute not run).
- A program frozen for more than 2 s while samples come gets a failed read, not a wait. Seen on
  2026-12-24.
- After each of 50 captures, the next opening has the design's report. Seen on 2026-12-24.
- The serial number has ten digits and is there on USB 2 and on USB 3, the same (seen on
  2026-12-25), and the app finds the analyser again by it (not tried).
- The analyser says "Logica 0.1.0" to `dla_probe` (seen on 2026-12-24) and in the app, and the
  app and an update take it over an installed 0.2.0 without calling it older or newer.
- The light: white on USB 3 with the design loaded, yellow on USB 2, red with a fault, and the
  design's own colour with power only.
- With an output on (a meter or the inputs on it): off 5 s after the program is killed, on
  unplugging the data link, on leaving USB 3 and before a restart; it stays on while the program
  sends commands.
- Which link it comes up on, each time read with `dla_fw describe`, and `usb3 last` for what the
  link reported ([the rules](#which-usb-link-it-is-on)):
  - a cold start on a USB 3 port: USB 3, with no program running, and still there after ten
    minutes;
  - on a USB 2 port, and on a USB 3 port with a USB 2 cable: USB 2 within a second or so, and it
    stays;
  - through a USB 3 hub and through a USB 2 hub;
  - a computer that sleeps and wakes, for a minute and for an hour, with the analyser on USB 3 and
    on USB 2 before: which link it is on afterwards, and that it is not in the bootloader;
  - replugging: slowly, quickly, at the computer's and at the analyser's end;
  - 50 starts in a row, by unplugging and by `0x90`: how many come up on USB 3, and how long each
    takes. Four losses of the link within minutes of plugging in are not explained (#200): note
    each loss with `usb3 last`.
  - a hub with its own supply whose computer is off, for an hour, then on: found within some
    seconds, and not in the bootloader.
- The way to the bootloader (`dla_fw bootloader`) from each state: on USB 3 after the start; on
  USB 2 after a fallback; after `usb3 leave`; after `load`; during a capture. The minute without
  an enumeration needs a bench build whose control endpoint does not answer.
- After `load` and `bootloader`, without unplugging: the flash U38 is awake
  (`dla_boot` reads it; a flash that sleeps gives only `FF`).
- `usb3 leave`, `load` and `usb3 stay` were seen on 2026-12-24 with the driver of `main`; still to
  see: `usb3 leave`, `load`, `usb3 stay` and every `usb3` try work as before, with the driver and
  app from before this change too: they find the analyser on USB 3 after plugging in, and capture.
- The relay's rate is the one from before (268 MB/s at its ceiling): the loop beside the stream
  has a little more to do.
- With a design that does not answer (FNIRSI's image in the flash) the start on USB 3 is as clean
  as with ours: `usb3 last` shows no reset in the first seconds.
- Many stops at 10 to 40 MS/s and at 1 GS/s, each followed by a trigger table: none refused. Seen on
  2026-12-24: no capture failed, but 2 frames were refused
  ([above](#installed-on-2026-12-24-what-ran)).

## What is not verified

- **Why the short path did not raise the relay's rate** ([measured
  2026-12-23](#the-relays-short-path-measured-2026-12-23)): the event to the next arming fell
  from 1.7 to 1.1 µs, the rate stayed at 268 MB/s. (Captures through the driver on a design's
  report have run since, on 2026-12-23: [From the computer](#from-the-computer).)

- **Of the link to the FPGA: everything but receiving good frames at 25, 60 and 120 MHz
  (120 MHz since 2026-12-18, `gateware/stream/README.md`), passing them on to USB 3 and
  sending frames (`gateware/hear/README.md`).**
  Not tried: a frame with a wrong CRC that is really lost (the relay then ends, #484), the acknowledge
  mode, fewer than seven periods after the ready, and interrupts instead of polling. What holds the polling loop up for a few tens of microseconds
  about once in 3 ms is not known either.

- **Everything about USB 3 at the start, the fallback and the last way out**
  ([the rules](#which-usb-link-it-is-on)) on a device: the rules are tested with made-up
  computers and a made-up clock; the times, what the block reports with a USB 2 cable, a hub or a
  sleeping computer, and whether the bootloader's write to a woken flash works are not known.
- That the copy of initialised data and the clearing of static data in the start-up code are
  right: nothing uses them yet, so the first run does not show it.
- How long the watchdog gives the firmware. The loop feeds it at every turn.
- The FPGA's supply: that PB24 switches it, the 5 ms before the lines to the FPGA are driven
  and the pins are the open project's; that 200 ms without supply make the FPGA forget its
  design is our guess. Whether the system timer counts was not measured in the first run: the
  commands that wait came back, which they also do when it does not count. Whether the FPGA
  loads its image again after the supply was off and on has to be read over JTAG, and the
  bench's reader was not connected.
- The load over USB: it was tried with bitstreams of our own designs, on one analyser. An image
  the FPGA reads in one go (as it reads FNIRSI's) has not been loaded this way, nor one that
  makes it let go later than 4,096 bytes in, which the firmware cannot answer. What the FPGA
  does with an image that arrives damaged was not tried. The times the firmware allows (3 s
  to fill, 1 s to be selected, 8 s in all, 100 ms for a second select) are generous guesses.
- The lines: which pins go to the FPGA was the open project's list for the DLA-16 Plus. On
  one DLA-32 Plus it is measured since 2026-12-15
  ([pinout.md](../../devices/fnirsi-dla/docs/pinout.md#the-mcus-pins-measured-on-a-dla-32-plus)):
  every pin the firmware takes for a line reaches the FPGA pin the list gives, a pulled line
  shows at the FPGA, and **PB22 is the one exception: the firmware drives it as a line to
  the FPGA and it reaches no pin of the link**. The firmware is unchanged by this; what PB22
  is for is open.
