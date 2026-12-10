# The three bootloaders compared

As of 2026-12-09. The three are known to very different depths, and the table is only as good
as its sources:

- **FNIRSI's** has never been read out. What is here comes from our own black-box USB test on a
  DLA-32 Plus and from the open project's observations
  ([bootloader-research.md](../bootloader-research.md#tested-on-hardware-2026-12-09)).
  "Unknown" means nobody has measured it.
- **The open project's** (`megabyte1024/fnirsi-dla-firmware`, MIT) is known from its source and
  from a local build ([bootloader-research.md](../bootloader-research.md#what-the-open-projects-bootloader-does)).
  We have not run it.
- **Ours** is the one in this folder. It runs on one DLA-32 Plus since 2026-12-09, where it has installed and started
  FNIRSI's firmware and replaced itself ([README.md](README.md#on-a-device)); what was not tried
  there (a cut-off update, the watchdog, writing U38) is what the code and its tests on the
  computer do.

| | FNIRSI | Open project | Ours |
|---|---|---|---|
| How we know | black-box test, the open project's observations | its source, built locally | built and tested on the computer; runs on one DLA-32 Plus |
| Proven on hardware | yes | in use by that project; not run by us | on one DLA-32 Plus since 2026-12-09: it starts FNIRSI's application, installed it and replaced itself. Not the cut-off cases, the watchdog or writing U38 |
| Language and size | unknown; in the same 4 KiB | C, 3,724 of 4,096 bytes | Rust, 4,072 of 4,096 bytes |
| Licence | proprietary, not redistributable | MIT | Apache-2.0 |
| Tests | unknown | none in the repository | 42 on the computer, with the power cut at every single write |
| USB | `1a86:5537`, 512-byte replies | `1a86:5537`, 64-byte replies, no strings | `1a86:5537` for now, 64-byte replies, a serial number string |
| Windows driver | WCH's installed driver | WinUSB installed by hand; Windows switches back | Microsoft OS 2.0 descriptors. Windows fetches them, but with the same IDs WCH's installed driver still wins, so WinUSB was set by hand once (2026-12-09) |
| Check before the application starts | one of its own, not established; a foreign application never ran | the first word is not erased | CRC-32 of the whole application against a commit record, at every start |
| Runs FNIRSI's application | yes | yes | yes, on the device; its record is made when it is installed |
| Runs another application | no | yes | yes, once it is committed |
| Says why it waits | no | no | yes, six reasons |
| Request to stay in the bootloader | the boot selection byte in the settings sector | the same byte; the sector is rewritten each time | the same byte, and a mark in the reset-surviving register that needs no flash write |
| Watchdog for the application | unknown | only for its own firmware (mark at `0x1004`) | for any application whose record asks for it |
| Writing the MCU image | `0x82`, `0x83`, with a file name | `0x82`, `0x83`, chunks of up to 508 bytes | erase `0xC1`, program `0xC2`, check `0xC3`, commit `0xC4`; `0x82` and `0x83` are not answered |
| Reads back what it writes | unknown | MCU chunks no, FPGA pages yes | everything, by CRC-32 |
| Power cut during an MCU update | the old firmware kept running in our test | the first word is written last, so it waits | the old record no longer matches, so it waits; tested at every write |
| Writing the FPGA image (U38) | `0x85`, `0x86`; only after the application has run since power-up (the open project's observation) | `0x85`, `0x86`, 256-byte pages | memory 1 of the same erase, program and check commands |
| Power cut during an FPGA update | unknown | the first 4 KiB are held in RAM and written last, so a half image is not loaded | a record flag says "FPGA image not whole" before and "whole" after; in between it waits |
| Checks which part U38 is | unknown | reads its ID | no, left out for size |
| CRC of a range for the host | cannot read the FPGA image back | `0xB2` | `0xC3`, for both memories |
| Reads flash contents out | no | not checked | no command for it, only the CRC |
| Flash bounds | unknown | checked by the protocol code | in the flash routine: the application's range only; records, settings and sector 0 each through one command; the factory block never |
| Replacing itself | not known to be possible | a separate installer application: erase, write from the start, three tries | built in (`0xC5`): the new one waits at `0x63000`, CRC-32 and mark are checked, the first page is written last |
| Power cut while it replaces itself | — | no bootloader; the case is opened for SW4 | the start of the flash is empty until the last page; whether the chip's factory bootloader then starts by itself is not measured |
| Works with FNIRSI's updater | yes | answers the same commands; not tried by us | no |
| Configuration word at `0x14` | unknown | ordinary code lies there | placed on purpose (`0xF7F9BF11`) |
| Serial number | unknown | none | a fixed one, "1337", the same on every unit: where the chip keeps its ID is not known |

## Wear on the flash

Flash wears from erasing and programming, not from reading. What ours does to the flash at each
event, by design and by the tests on the computer; nothing here is measured on a device.

| Event | What ours does | Wear |
|---|---|---|
| Every start | reads the boot selection byte, scans the commit records, sums the application | none: reads only |
| Our firmware asks to stay in the bootloader | a mark in the reset-surviving register | none: no flash write |
| FNIRSI's application asks to stay (`0x89`) | erases and rewrites the settings sector, and only if the value changes | one erase per change |
| A watchdog reset, waiting for the host, USB traffic | nothing | none |
| An MCU update | each sector of the image erased once and programmed once, then a 16-byte commit record appended | as with any bootloader, plus the record |
| An FPGA update | each sector of U38 erased once and programmed once, and two commit records, before and after | as with any bootloader, plus two records |
| The read-back after every program | a CRC-32 over what was written | none: reads only |
| Replacing the bootloader | one erase and program of the sector at `0x63000`, one of sector 0 | two erases; rare |

Against the other two:

- **The commit records are the only wear ours adds.** They are appended, and their sector is
  erased only when its 256 places are full: at three records for an update of both images, one
  erase in about 85 updates.
- **Staying in the bootloader costs less than with the open project's**, which rewrites the
  settings sector at every request. Ours writes it only when the value changes, and our own
  firmware needs no flash write at all.
- **The check at every start costs time, not wear.** How long it takes on the chip is not
  measured.
- What FNIRSI's bootloader writes and when is unknown, beyond erasing each sector of an image
  as it is written.

Not looked up: how many erase cycles the CH569's code flash and U38 are rated for, so there is
no lifetime figure here. No bootloader of the three limits how often a host may erase; a host
tool that erased in a loop would wear the flash with any of them.

## What follows from it

- **FNIRSI's** is the only one proven on an analyser of ours, and reinstalling FNIRSI's own
  file through it works. It is closed, it does not run another application, and installing
  either of the others erases it. It cannot be backed up with the case closed.
- **The open project's** is the mature open one: smaller and simpler than ours, and with a
  better answer to a half-written FPGA image (ours waits for the host; theirs never loads half
  an image). It does not check the application or read back what it writes to the code flash,
  and a power cut while it is replaced means opening the case.
- **Ours** is the strictest as written: a checked start, checked writes, bounds inside the
  flash routine, a reason for waiting, and tests. Against that: it has run on one
  device only and a cut-off update was never tried there, 24 bytes are left, its serial number is the same on every unit, it has no check of U38's ID, and it needs a
  host tool of its own because FNIRSI's updater does not work against it.

This is a comparison of what each one does, not a recommendation to install ours. Installing
and offering it are open decisions ([DESIGN.md](DESIGN.md#decisions)).
