# Our own bootloader for the FNIRSI DLA-16/32 Plus: what is possible

Research from 2026-12-09, done at the maintainer's request. The desk research below (the chip, the
board, the open project's bootloader, what a bootloader of ours could do better) was written with
no device touched and no committed code. One thing was then **tried on hardware** the same day, at
the maintainer's request — whether FNIRSI's bootloader can be backed up by running our own read-out
code through it; it cannot (see [Tested on hardware](#tested-on-hardware-2026-12-09)). No bootloader
of ours exists yet; a skeleton written afterwards to measure its size became
[bootloader/](bootloader/README.md), which runs on one DLA-32 Plus since 2026-12-09. This note says what the chip and the board allow, what the open firmware
project's bootloader does and where it is weak, what a bootloader of ours could do better, and what
has to be measured on hardware before anything is installed.

The device facts are in [hardware.md](../devices/fnirsi-dla/docs/hardware.md),
[FIRMWARE.md](../devices/fnirsi-dla/docs/FIRMWARE.md) and
[mcu-firmware.md](../devices/fnirsi-dla/docs/mcu-firmware.md); the sources of this note are in
[PROVENANCE.md](../devices/fnirsi-dla/docs/PROVENANCE.md#bootloader-research-2026-12-09).

## Summary

- It is feasible. The open project already runs a 4 KiB bootloader on this board, and the
  CH569 has a factory bootloader of its own in a separate area that brings a board back when
  everything else is gone.
- A bootloader of ours can be more robust in ways that matter: it can check the whole image at
  every start, verify what it writes, survive a power cut during its own update with the case
  closed (to be confirmed on hardware), and be tested on the computer against a simulated flash.
- Installing any replacement bootloader erases FNIRSI's. Backing FNIRSI's bootloader up first
  by running our own read-out code through FNIRSI's bootloader **was tried on hardware on
  2026-12-09 and does not work**: FNIRSI's bootloader writes a foreign application to flash but
  does not run it (see [Tested on hardware](#tested-on-hardware-2026-12-09) below). The routes
  left are all case-open.
- Rust has no ready support for the CH569. Writing the few registers and the USB 2 device
  driver ourselves is a small job. A skeleton in Rust with start-up, USB 2, the code flash and
  the application update is 3,000 bytes of the 4,096 ([bootloader/](bootloader/README.md));
  the FPGA image and the improvements below still have to fit into the rest.

## What the chip gives us

The MCU is a WCH CH569 (RV32IMAC). From the datasheet (CH569DS1 V1.2) and WCH's evaluation
board manual, unless another source is named:

| Fact | Source |
|---|---|
| 512 KB of flash in four parts: code flash 448 KB, data flash 32 KB, **factory bootloader 24 KB**, information flash 8 KB | datasheet |
| RAM: `RAMS` 16 KB at `0x20000000`; `RAMX` 32, 64 or 96 KB at `0x20020000`. USB and HSPI DMA can only use `RAMX` | datasheet |
| The first 32, 64 or 96 KB of code are copied into RAM at power-on and run without wait states; code beyond that runs at about one eighth of the speed. The split between this and `RAMX` is the `USER_MEM` field of the configuration word | datasheet |
| Erase block 4,096 bytes, program page 256 bytes, smallest code write 4 bytes | WCH example header, HydraUSB3 support package |
| The internal flash is reached from running code through the SPI-ROM registers at `0x40001014`–`0x4000101A`, with a physical address that is the code address plus `0x8000`. Writes are unlocked through `R8_GLOB_ROM_CFG` behind the safe-access keys `0x57`, `0xA8` | HydraUSB3 support package, open project |
| Reset cause in `R8_RST_BOOT_STAT` bits 1:0: software, power-on, watchdog, reset pin | datasheet |
| `R8_GLOB_RESET_KEEP` (`0x40001007`) is one byte that only a power-on reset clears | datasheet |
| Watchdog: an 8-bit counter clocked at the system clock divided by 524,288, about 1.1 s at most at 120 MHz. Its reset enable can be switched off again; no lock is documented | datasheet (the time is our arithmetic) |
| Flash endurance and behaviour on power loss during an erase | **not documented** |

### The factory bootloader

| Fact | Source |
|---|---|
| At **power-on** the chip enters its factory bootloader when the boot pin is low **or the first 16 bytes of code flash are `0xFF`**. It leaves again after 10 s without a request | evaluation board manual; the 10 s also in the HydraUSB3 documentation |
| The boot pin is PA5 (HD0) by default; an option bit moves it to PA13 | datasheet, WCH-LinkE manual |
| On this board, bridging the two pads of **SW4** (bottom side, no button fitted) while plugging in brings it up; the open project installs through it and says it always works | open project README |
| On the maintainer's DLA-32 Plus SW4 works with the boot pin set to **PA13**, and with the pin set to PA5 the factory bootloader came up at every power-on with nothing bridged. So SW4 is PA13 on this board, and something holds PA5 low at power-on | measured, 2026-12-09 and 2026-12-10 ([bootloader/README.md](bootloader/README.md#on-a-device)) |
| It enumerates at USB 2 high speed as `4348:55e0`; it also listens on UART3 (PB3, PB4), baud rate not found | HydraUSB3 documentation, evaluation board manual |
| It can write and compare ("verify") code flash, and read the configuration. No tool reads code flash back through it | tool documentation |
| Whether the pin is also sampled after a software or watchdog reset is not stated; only power-on is described | |
| Whether the hardware stops running code from erasing the factory bootloader area is **not documented**. The open flash routines would pass such an address | HydraUSB3 support package |

### The configuration word

| Bits | Name | Factory default | Meaning |
|---|---|---|---|
| 31:30 | `USER_MEM` | `10` | split between `RAMX` and zero-wait code |
| 29 | `LOCKUP_RST_EN` | 0 | reset when the core locks up |
| 7 | `CODE_READ_EN` | 0 | 1 lets an external programmer read the flash |
| 6 | `BOOT_EN` | 1 | factory bootloader enabled |
| 5 | `DEBUG_EN` | 0 | 2-wire debug interface (PA10 clock, PA11 data) |
| 4 | `RESET_EN` | 0 | PB15 is the reset pin |

Two things follow for a bootloader of ours:

- **The word at offset `0x14` of the image at address 0 is live configuration.** WCH's start-up
  file holds `0xF7F9BF11` there as "not set", and WCH's option-bytes example rewrites that word
  from running code to change the reset pin, `USER_MEM`, the boot pin and a write-protect field
  in 4 KiB units. A word there is accepted only with fixed patterns and an inverted copy, so
  ordinary code is very likely ignored, but a bootloader should place a chosen value there on
  purpose. The open project's bootloader has ordinary code at that offset.
- The ways to lose the factory bootloader that the documents name: `BOOT_EN` cleared, the boot
  pin moved to PA13, and the debug interface switched on (the factory bootloader then refuses
  to program until it is switched off again). What the configuration of a factory DLA is has
  not been read.

### Debug access

The 2-wire debug interface is off by default and is switched on through the factory bootloader.
WCH-LinkE supports the CH569, and the Rust tool `wlink` (MIT or Apache-2.0) lists it as tested,
with a flash dump command. The tool documentation says a binary flashed before debug was
switched on "will not run correctly" afterwards and has to be written again; whether switching
it on erases the code flash is not stated. On the DLA-16 Plus board the 6-pin header P1 is labelled as
JTAG (`TDO`, `TCK`, `TMS`), which is the FPGA's port; where PA10 and PA11 can be reached is not
known ([hardware.md](../devices/fnirsi-dla/docs/hardware.md)).

## The flash layout in use today

From the vendor application and the open project
([mcu-firmware.md](../devices/fnirsi-dla/docs/mcu-firmware.md)):

| Range | Contents |
|---|---|
| `0x00000`–`0x00FFF` | the bootloader (FNIRSI's, or the open project's) |
| `0x01000`–… | the MCU application; the vendor's is 48,792 bytes; the open project allows up to `0x65000` |
| `0x65000` | a sector the open project's application uses for its own marks |
| `0x66000` | the settings block; byte 4 is the boot selection (1 = stay in the bootloader) |
| `0x6F000` | the factory block; bytes `0x18`, `0x19` select the model |
| U38, from 0 | the FPGA image, about 740 KiB of 16 MiB |

A bootloader that keeps the application at `0x1000`, honours the boot-selection byte and
answers `0x81`, `0x89` and `0x90` the same way runs FNIRSI's application unchanged. That is
what the open project does, and it is the reason its bootloader is limited to 4 KiB.

## What the open project's bootloader does

Read from its MIT source (`mcu/src/boot.c`, `boot_protocol.c`, `flash.c`, `settings.c`,
`spi_flash.c`, `usb2.c`, `installer.c`, the linker scripts and `tools/dla16_flash.py`). These
are the open project's choices, not FNIRSI's.

- **Size and build:** at most 4,096 bytes at address 0, C, `-Os` with link-time optimisation.
  About 900 lines with its own USB 2 high-speed device code (control endpoint plus one bulk
  pair, polled, no interrupts) and no library.
- **USB:** `1a86:5537` like the vendor, no strings, commands out on `0x02`, 64-byte replies on
  `0x82`.
- **Start decision:** the application is started unless the last reset was the watchdog, the
  boot-selection byte is 1, or the first word of the application is erased.
- **Watchdog:** started before the jump only when the application carries the open project's
  mark at `0x1004`. A hung application of theirs therefore ends in the bootloader. FNIRSI's
  application has no mark and gets no watchdog.
- **MCU image:** `0x82` (size) then `0x83` chunks of up to 508 bytes; each 4 KiB sector is
  erased as it is reached; the first word is written last. In the version read for this page
  chunks were not read back. **Version 0.91 (commit `f6f0607`, read on 2026-12-29) reads back
  every chunk** and the first word, and refuses the update when they differ. No checksum of the
  application is kept or checked.
- **FPGA image:** `0x85`, `0x86` in 256-byte pages into U38, each page read back; the first
  4 KiB are held in RAM and written last, so a half-written image is not loaded. `0xB2` returns
  a CRC-32 of a range, which the host uses to verify and to skip an image that is already there.
- **Own update:** an "installer" application that carries the new bootloader, checks its
  CRC-32, erases sector 0, writes it from the start, compares, tries three times, selects the
  bootloader and resets. A power cut after the erase leaves no bootloader; the case then has to
  be opened for SW4.
- **First installation:** through the factory bootloader with SW4 bridged. Its host script has
  its own implementation of that protocol (requests `0xA1`–`0xA7`, 56-byte chunks, data XORed
  with a key derived from the chip's ID). The script's message says it erases `0x0000`–`0x1FFF`;
  its constants say two units of `0x800`. Which is right is not known, so the first sector of
  the application may be erased as well.

What its script says about **FNIRSI's bootloader** (the open project's observations, not
measured by us): it answers `0x81` with a 512-byte reply whose byte 9 is 0; it takes the same
`0x82`/`0x83` and `0x85`/`0x86` sequence with a file name after the size; it installs MCU
firmware only together with an FPGA image; it takes an FPGA image only after the application
has run since power-up; and it cannot read the FPGA image back.

## Where a bootloader of ours could be better

| Area | Open project | Possible for ours |
|---|---|---|
| Image check at start | first word not erased | a commit record (length, CRC-32, kind) written last in a sector of the bootloader's own, and the CRC checked at every start. It also covers FNIRSI's application, which has no header: the record is made when it is installed |
| What was written | MCU chunks were not read back; since 0.91 at the latest they are | read back every chunk, and answer a CRC of the whole image before the commit record is written |
| Own update | erase, then write from the start | write the first 256-byte page **last**. Until then the first 16 bytes are empty, so after a power cut the factory bootloader should start by itself at the next plug-in, with the case closed. Needs a hardware check, and a host that speaks the factory bootloader's protocol |
| Request to stay in the bootloader | erases and rewrites the vendor's settings sector every time | for our own firmware a mark in `R8_GLOB_RESET_KEEP`, with no flash write. The vendor's byte is still honoured. The vendor application writes the model (`0xFA`, `0xFC`) into that register, so the mark has to be a value it cannot be mistaken for |
| Flash bounds | checked by the protocol code | hard limits inside the flash routine: never sector 0 through the update commands, never the factory block at `0x6F000`, never above the code flash |
| Configuration word at `0x14` | ordinary code | a chosen value, placed by the start-up file |
| Trial of a new application | watchdog only for its own firmware | the same, plus a count of failed starts in the reset-surviving byte, so a firmware that resets in a loop ends in the bootloader |
| FPGA update | in place; if it stops half way the analyser cannot capture until the host repeats it | the same is acceptable (the bootloader itself does not need the FPGA). U38 has room to stage an image and copy it with a resume mark, if "works again without a host" is wanted |
| Wrong FPGA image for the board | checked by the host script only | the bootloader reads the model bytes and refuses an image declared for the other model |
| Windows driver | WinUSB installed by hand with Zadig for each state; Windows switches back to WCH's driver | a product ID of our own and Microsoft OS 2.0 descriptors, so Windows binds WinUSB by itself. A hardware-ID match of WCH's installed driver outranks the descriptors, hence the separate ID. Size in 4 KiB to be seen |
| Identity | no strings | a serial from the chip's unique ID, and a version reply that says which bootloader, which protocol and what it can do |
| Tests | none in the repository | the decisions, the protocol and the layout as a `no_std` crate with the hardware behind a trait, tested on the computer against a simulated flash with a power cut after every single write: afterwards the device must hold the old image, the new image, or wait in the bootloader |

One limit stays: an application that hangs and has no watchdog (FNIRSI's) cannot be left
without SW4, because it starts again at every power-on. A short wait for a host request at
every power-on would close that gap, at the price of a slower start and of Windows seeing two
devices at each plug-in. Not decided.

## Constraints and choices

**Language.** The repository is Rust and the wire format is meant to be one crate shared by the
host and the firmware. For the CH569 there is only a register crate from 2022 (its register
description file has no stated licence), no hardware abstraction and no USB driver; `qingke-rt`
has not been shown to start a CH569, whose start-up is a table of jumps with the configuration
word at `0x14`. A bootloader needs about thirty registers, which can be written from the
datasheet, and a USB 2 device driver of the size of the open project's 200 lines. The target is
`riscv32imac-unknown-none-elf`. The trial of 2026-12-09 ([bootloader/](bootloader/README.md))
fits the base into 3,000 bytes, with no dependency and no register crate; whether the FPGA image
and the rest fit into the remaining 1,096 is not known. The alternatives are a two-stage design
(a 4 KiB first stage that checks and starts a larger loader kept higher in the code flash, which
may run slowly or from RAM) or C on the Apache-2.0 HydraUSB3 register header. WCH's own example code has no open licence (its headers restrict
use to WCH's chips, and its flash routines are a binary) and is not a basis.

**The host side of the factory bootloader.** The recovery path and a power-cut-safe bootloader
update both need the host to speak the factory bootloader's protocol. Every open tool for it is
GPL (`wchisp`, `wch-ch56x-isp`, `wch-isp`, `isp55e0`, `ch552tool`) and is not read; the open
project's MIT script implements it, but where its knowledge comes from is not stated. The
clean route is our own USB capture of WCH's tool, as for the driver.

**FNIRSI's bootloader is lost when ours is installed.** The open project says it cannot be read
out first. Its own installer, however, reads sector 0 from running code to compare it, and the
flash read routine takes any code address. A small application of ours, installed through
FNIRSI's bootloader, could therefore probably read sector 0 and send it out, with the case
closed. That is a read-out of vendor firmware: under the
[clean-room rule](../docs/development/clean-room.md#firmware-and-gateware) it is the
maintainer's decision, the dump stays on their machine, and it has not been started. Installing
through FNIRSI's bootloader is itself a path the open project has never tested.

**Rules of this repository.** Logica does not change what is on an analyser today
([README.md](README.md)); offering a bootloader needs a decision record. Flashing is an action
of the person in the app, never available through MCP, and nothing is released that can leave
an analyser unusable without a documented way back.

## What only hardware can answer

1. Does the factory bootloader start by itself after a replug when the first 16 bytes of the
   code flash are empty, on this board?
2. Can running code erase or write the factory bootloader area, or switch it off through the
   word at `0x14`? What exactly does the write-protect field do?
3. What is the configuration word of a factory DLA (debug, read protection, reset pin,
   `USER_MEM`, boot pin)?
4. Is SW4 PA5 to ground, and can the FPGA driving HD0 get in the way? **Answered:** SW4 is
   PA13, not PA5, and PA5 is held low at power-on by something on the board, so the boot pin
   has to be set to PA13 ([bootloader/README.md](bootloader/README.md#on-a-device)).
5. Does switching debug on erase the code flash, and where are PA10 and PA11 on the board?
6. What does the factory bootloader's erase request cover (the `0x1FFF` question above)?
   **Partly answered:** a download with WCHISPStudio left everything from `0x1000` to `0xFFFF`
   erased, so FNIRSI's application is gone after an installation; the settings and the factory
   block survived ([bootloader/README.md](bootloader/README.md#on-a-device)).
7. Can code beyond the zero-wait window run while the internal flash is being written?
8. Does a Rust build fit 4 KiB? Tried on 2026-12-09 without a device: the base does, in 3,000
   bytes ([bootloader/](bootloader/README.md)). **Answered since:** everything fits in 4,072
   bytes, and it runs on one DLA-32 Plus.

## Tested on hardware (2026-12-09)

Our own black-box USB test on a DLA-32 Plus on Windows 11, at the maintainer's request, with the
analyser on a USB 2 link throughout. No vendor binary was read for it; the facts below are what
the device did. The method used a small read-out application built locally on the open project's
MIT USB 2, flash and settings code and a host script that follows the open project's documented
update sequence (`0x82`/`0x83` MCU image, `0x85`/`0x86` FPGA image, `0x89` start selection,
`0x90` reset). Neither the application nor the script is in this repository, and nothing was
committed from the local workspace.

What was found about **FNIRSI's bootloader** (measured by us, not the open project's observations):

- **It writes the MCU image to flash.** During the `0x82`/`0x83` transfer every sixteenth
  256-byte chunk takes about 17 ms against about 2 ms for the others; sixteen chunks are one
  4 KiB sector, so the long chunk is a sector erase before the write. The FPGA transfer shows the
  same every-sixteenth pause on U38 (about 55 ms).
- **It does not run a foreign application.** After the whole read-out application was written and
  the bootloader was told to start the application (`0x89 00`, then `0x90`), **FNIRSI's firmware
  1.1 ran**, with its exact `0x81` reply `0a 81 01 61 01 01 01 00 01` and its `0x10` device-data
  reply naming `DL32` — never the read-out application. This was repeated, and the name sent with
  the image was changed (`MCU_V1.2.bin` instead of `MCU_V1.1.bin`) with no difference. Since the
  application region was erased and written (the timing above) yet FNIRSI's unchanged firmware
  still runs, the live application slot at `0x1000` is not replaced by the write: the bootloader
  keeps or promotes only an image that passes a check of its own, which our image fails. What the
  check is was not established.
- **The boot-selection byte is honoured.** A bare `0x90` reset with the selection byte left at 1
  stayed in the bootloader. The bootloader's `0x81` reply is `0a 81 01 62 00 00 01 00 00` (byte 3
  `0x62`, against `0x61` while an application runs; the two version bytes are zero), 512 bytes
  long.
- **Reinstalling FNIRSI's own V1.1 file through the bootloader works**, and a capture afterwards
  confirmed the rewritten FPGA image. So the way back from a failed experiment is proven on this
  unit. The analyser was unharmed throughout.

The consequence for a backup: running our own code through FNIRSI's bootloader to read the
internal flash out **is not a route**, because that code never runs. The CH569 bootloader lives
inside the chip, so a U38 SPI-flash dump would not contain it either. The remaining routes are
case-open and are in [DUMPING.md](../devices/fnirsi-dla/docs/DUMPING.md): the CH569 two-wire debug
interface, or the factory ISP through SW4 — and installing a replacement bootloader through SW4
destroys FNIRSI's, which is the opposite of a backup.

## Open decisions

1. Rust or C. The size trial of 2026-12-09 speaks for Rust so far: the base is 3,000 bytes.
2. Whether to back up FNIRSI's bootloader before anything is installed, and by which route. The
   case-closed read-out route was tried on 2026-12-09 and does not work (above); any backup now
   means opening the case, and may cost FNIRSI's bootloader in the process.
3. Whether the bootloader gets a USB product ID of its own, and from where.
4. Whether the bootloader waits for a host at every power-on.

## Ideas taken from elsewhere

Ideas only, no code: the USB DFU 1.1 state machine (a status poll between steps), MCUboot's and
embassy-boot's image header, trial start and confirmation, and the commit mark written last.
Signatures and a second application slot are not planned: the analyser is opened with a
screwdriver, and a failed update ends in the bootloader, which is enough.
