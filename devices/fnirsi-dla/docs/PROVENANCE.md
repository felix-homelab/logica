# Provenance: FNIRSI DLA-16/32 Plus driver

Clean-room rule: [docs/development/clean-room.md](../../../docs/development/clean-room.md) (facts only).

## Sources used

- The written description
  [`contrib/fnirsi-dla32.md`](https://raw.githubusercontent.com/sigrokproject/libsigrok/915aacd4ebcf921a4a9d113c2a31310f074a0b57/contrib/fnirsi-dla32.md)
  in libsigrok PR #311: transport setup, feature semantics, modes, threshold, triggering,
  PWM and stream limitations.
- The prose of [libsigrok PR #311](https://github.com/sigrokproject/libsigrok/pull/311),
  especially the packet-framing and advanced-trigger comment
  ([issuecomment-6406387974](https://github.com/sigrokproject/libsigrok/pull/311#issuecomment-6406387974))
  and the threshold packet mapping
  ([issuecomment-6391905845](https://github.com/sigrokproject/libsigrok/pull/311#issuecomment-6391905845)).
  Only prose and tables were read; links to commits or patches in those comments were not
  opened.
- Our own runtime observation of the native DLA-Logic 1.0.1 (macOS arm64) app on
  2026-12-02, via Frida user-mode hooks on its own libusb calls. This produced the real
  wire frames and the CRC algorithm recorded in [PROTOCOL.md](PROTOCOL.md) and
  `../fixtures/wire-frames-2026-12-02.jsonl`. The app's console messages
  (MCU/FPGA versions, "DL32", channel count) were also observed as behaviour. No vendor
  source file, binary content or decompiled output was read; the hooks only logged the
  arguments the app itself passed to libusb.
- A second Frida trace on 2026-12-03 captured the Device Config "Waveform Output" command: the
  app writes `0x17` with the PWM0 off body (channel, frequency and duty) and on body (the
  channel byte alone). The settings page was opened through the accessibility tree's button
  boxes; the app's console printed the PWM sync values. The raw trace stayed local; the frames
  are in [PROTOCOL.md](PROTOCOL.md) and byte-exact tests in the driver (`../driver/src/driver.rs`).
- Our own USB observations with nusb (descriptors, unconfigured state,
  `SET_CONFIGURATION(1)`, endpoints, stalls and timeouts), recorded in
  [usb-spike.md](usb-spike.md).
- Our own black-box measurements on Windows 11 on 2026-12-03, with the DLA's PWM0-PWM3 wired to
  inputs 0-3: our program (`../driver/examples/dla_lab.rs`, through WinUSB and nusb) sent settings and the
  captured data showed their effect. They established the rate index, the data layout, the
  Buffer capacity and filler, the Stream ceiling, the trigger order, position and codes, the
  threshold range and the PWM bodies, and corrected the first driver's readings of the captured
  frames. They are recorded in [PROTOCOL.md](PROTOCOL.md); `../driver/examples/dla_check.rs` repeats the
  essential ones through the driver. Only the device's behaviour was observed.
- The feature list in libsigrok PR #311's description and the
  [Core Electronics DLA-32 Plus product page](https://core-electronics.com.au/fnirsi-dla-32-plus-logic-analyser.html)
  (Roll, advanced triggers, four PWM outputs), used only to check that the written protocol
  description covers the same feature set.
- The official DLA-16/32 (Plus) update package V1.0.2, provided by the maintainer on 2026-12-06
  (ZIP SHA-256 `19c71f1f0f78ae066cfe96faf3fc49b68b01ca6d587f9cb3ba5174f1725d06dc`), studied
  locally at the maintainer's request. It yielded the container layout, the shared MCU
  application, the Pango FPGA image and the model table recorded in [FIRMWARE.md](FIRMWARE.md).
  The files stayed in `/tmp/dla_fw`, outside the repository; no dump, disassembly or vendor
  binary is committed.
- The public [EEVblog thread on the DLA-16 Plus / DLA-32 Plus](https://www.eevblog.com/forum/testgear/fnirsi-dla-16-plus-dla-32-plus-logic-analyzer/),
  prose only (the attached photos were not opened), for the reported Pango FPGA and Puya flash
  parts, the serial-console text, the DLA-16 advanced-trigger limitation and the report of a
  failed official update.
- [Pango Logos Family FPGAs Configuration, UG020005 V2.3](http://www.pangomicro.com/en/uploads/87196503_1711095867.pdf),
  for the bitstream format, the `AA` configuration bus-width marker and the device ID table.
- The [FNIRSI DLA-16/32 (Plus) manual V1.2](https://www.fnirsi.com.cn/uploads/file1/20260801/8b81a2843d4acfbf252eb971519e60f01785579063046.pdf),
  for the modes, the published rates and the update steps.
- The [open firmware project for the DLA-16 Plus](https://github.com/megabyte1024/fnirsi-dla-firmware)
  (MIT): its `README.md` and `fpga/README.md` on 2026-12-06, and its **full source** (the `mcu/`
  C and the `fpga/` Verilog) on 2026-12-07, both at the maintainer's request. The documentation
  yielded the **Pango PGL22G MBG324**, the **512 MB DDR3 at 100 MHz**, the **HSPI** link, the
  SW4/chip-bootloader route, the no-readback statements and the streaming-only limit. The source
  yielded the CH569 register use, the clock and watchdog set-up, the HSPI register protocol, the
  internal- and SPI-flash access, and the open project's own command and update numbering — written
  down as **open-project facts**, kept apart from vendor behaviour, in [mcu-firmware.md](mcu-firmware.md).
  The open project is an independent MIT re-implementation, not FNIRSI's code.
- The **vendor MCU application**, disassembled locally on 2026-12-07 under the firmware rule, at the
  maintainer's request. It is 32-bit RISC-V built with GCC 8.2.0; the study read the USB descriptors,
  the command and frame dispatch, the model register (`0x40001007`, bytes `0xFA`/`0xFC`), the `0x87`
  status-light command and the threshold float constants, recorded in [mcu-firmware.md](mcu-firmware.md).
  No disassembly, dump or vendor binary is committed; the files stayed in a local workspace outside
  the repository.
- [WCH-LinkE user guide](https://www.wch.cn/uploads/file/20240301/1709275859123690.pdf) and the
  [WCH forum on WCHISPTool readback](https://wch.cn/bbs/thread-70584-1.html), for the CH569
  two-wire debug and the fact that the ISP tool cannot read user code; the
  [Puya PY25Q128HA datasheet](https://item.szlcsc.com/6149699.html) for the likely SPI-flash
  package and voltage.
- A probe of the connected DLA-32 Plus on 2026-12-06 with the new `../driver/examples/dla_probe.rs`:
  model DLA-32 Plus, serial `0123456789`, port `2`, link 5 Gbit/s; the driver
  id was `usb/2`. This verified the placeholder-serial identity rule on hardware. No capture
  was started and no output was switched on.

## Sources not used

- No source file of libsigrok, sigrok decoders, PulseView or DSView.
- No code from whatshu's DLA-16 contribution or the TechBirdCompany overlay.
- For the **host driver**, no decompiled or disassembled vendor application was used. The vendor MCU
  application was disassembled on 2026-12-07, but only under the **firmware** rule and only for the
  firmware facts in [mcu-firmware.md](mcu-firmware.md); no disassembly or dump is committed, and the
  host driver still rests on the allowed sources listed above (the written protocol description, the
  PR prose, and the owner's own USB captures and measurements). The vendor manual bundled with the
  Windows app was found to be an encrypted container and was not read or used.
- No source file of the DLA-16 **sigrok driver**, whatshu's code or the TechBird overlay was opened.
  The open-source DLA-16 **firmware** project's full source was read on 2026-12-07 for firmware facts
  (above), under the firmware rule, not for the host driver. Only the EEVblog thread's prose was used.
- The Windows VM capture was attempted; USBPcap could not load and the vendor app failed to
  connect there. The CH375 app-level trace from that attempt was observed but it does not
  contain the wire framing; it is recorded only in [usb-spike.md](usb-spike.md). No vendor
  code or kernel driver was studied.

## Clean-room attestation

The owner has stated that they have not read the libsigrok DLA driver, whatshu's DLA-16
code, the TechBird overlay or decompiled vendor software. The AI agent has not opened any
of those either; for the host driver it read the written description and the PR prose only, and
the commits and patches linked from the discussion were deliberately not fetched. The firmware
study below is separate.

On 2026-12-06 the owner provided the official firmware package and asked for it to be studied.
The AI agent studied it locally under the wider rule for firmware and gateware; this was the
owner's decision, not the agent's own initiative. On that day the agent read only the open
project's `README.md` and `fpga/README.md`.

On 2026-12-07 the owner asked for the firmware to be reversed and said the agent was fully
allowed to read the provided source. Under the firmware rule, and at the owner's direction, the
agent then (a) disassembled the vendor MCU application locally and (b) read the open firmware
project's full MIT source. Both were used only for the **firmware** facts in
[mcu-firmware.md](mcu-firmware.md), written in the agent's own words, with vendor-binary facts and
open-project facts kept apart. No disassembly, dump or vendor binary was committed; the files
stayed in a local workspace outside the repository.

**Host-driver authorship (clean-room, case by case).** The agent has now read an independent
third-party firmware's full source and disassembled the vendor application. Per the clean-room
rule, whether the same author then writes host-driver code is judged case by case. The decision
here: these facts feed the **firmware and gateware** notes only; the **host driver** is not changed
from them, and any future driver behaviour drawn from a firmware fact must first be a written fact
in the device's docs with its source named (as the rule requires) and reviewed as such. The host
driver's own provenance (the sources listed above) is unchanged. The maintainer should confirm this
split is acceptable before firmware facts are used to change driver behaviour.

## The firmware version (2026-12-09)

Our own measurement on a DLA-32 Plus on Windows 11, at the maintainer's request: the three
identification packets the driver sends at every probe (`0x0b`, `0x81`, `0x10`) were sent once
over a USB 3 link and once over a USB 2 link, and the replies compared. Nothing else was sent.
The `0x81` reply was the same on both (`… 01 01 …`); the `0x10` reply had `01 03 20` on USB 3 and
`01 02 20` on USB 2. The driver now takes the version from the `0x81` reply.

The firmware study had suggested both readings first ([mcu-firmware.md](mcu-firmware.md)). The
driver change rests on sources the host-driver rule allows: this measurement, the `0x81` reply
already captured on 2026-12-02, the vendor app's start-up log ("version 11"), and the name of
the vendor package (`V1.1`). The maintainer asked for this change after seeing the measurement,
which is the confirmation the note above on host-driver authorship asks for, for this fact.

## Bootloader research (2026-12-09)

At the maintainer's request ("do research and see what is possible", nothing to be tested on a
device), an AI agent (Claude) wrote down what
[firmware/bootloader-research.md](../../../firmware/bootloader-research.md) and the board
section of [hardware.md](hardware.md#the-board) say. No code was written, no device was touched
and no vendor firmware was read or disassembled for it. Sources:

- The open firmware project's MIT source again, under the permission of 2026-12-07: its
  bootloader, installer, flash, settings and USB 2 files, its linker scripts, its README and
  `tools/dla16_flash.py`, from the local clone. The facts are written down as the open project's.
- Two photos of both sides of an opened DLA-16 Plus board, posted in the EEVblog thread by
  megabyte (the author of the open firmware project) and saved by the maintainer, read on
  2026-12-09 for the part markings and the printed labels only. Until then the thread's photos
  had not been opened (the entry above is from before that). The photos are not ours and are
  not committed.
- WCH's CH569 datasheet (`CH569DS1.PDF` V1.2), the CH565W/CH569W evaluation board manual and the
  WCH-LinkE manual.
- From WCH's example package (`openwch/ch569`, no open licence): the header `ISPEM569.h` and the
  option-bytes example's `Main.c`, read for facts only (flash sizes, the configuration word).
  Nothing from them is copied.
- The Apache-2.0 HydraUSB3 projects (`wch-ch56x-bsp`, `wch-ch56x-lib`, their documentation), and
  the READMEs and documentation of `wlink`, `wchisp`, `wch-ch56x-isp`, `isp55e0`, `ch552tool` and
  the Rust crates named in the note, for what they support and their licences.
- The EEVblog thread, prose only.

**One GPL file was opened by mistake.** While looking for the licence of
`hydrausb3/wch-ch56x-isp`, which has no licence file, the agent fetched the first 40 lines of
`wch-ch56x-isp.c`. They hold the notice `GPL-2.0-only`, includes and general macros. Reading
stopped there and nothing from it was used. No other source file of a GPL tool was opened; the
factory bootloader's protocol is to be learned from our own USB capture, not from those tools.

## Board photos of the DLA-32 Plus (2026-12-10)

The maintainer opened their own DLA-32 Plus and photographed both sides of the board. An AI
agent (Claude) read the two photos, and the two public DLA-16 Plus photos again beside them, for
the printed labels, the part names and the part markings only, and wrote
[The DLA-32 Plus board](hardware.md#the-dla-32-plus-board) and the two rows on the DLA-16 Plus's
input parts. The FPGA's marking does not show in the photos; the maintainer read it on the board
and reported it the same as the DLA-16 Plus's. Nothing was traced or measured. The photos are kept in the local workspace outside
the repository and are not committed.

## Pango's boundary-scan description (2026-12-10)

The maintainer installed Pango Design Suite 2022.2-SP3 and copied the boundary-scan
descriptions (`.bsm`) of the PGL22G that come with it to the local workspace. An AI agent
(Claude) read `PGL22G_MBG324.bsm` there for the length of the instruction register, the codes of
the standard instructions, the ID, the length and layout of the boundary register and the JTAG
pins, and wrote them into [fpga-design.md](fpga-design.md#the-jtag-port-pangos-description-of-the-part)
and the bench program (`bench/nucleo/`). The file carries an "all rights reserved" notice: it is
not committed, and the table of all cells and pins is not copied out of it. The lookup script
`bench/nucleo/bsdl-cells.mjs` reads the user's own copy at run time.

## The memory's data sheets (2026-12-10)

The maintainer reported the full name of the memory U12, Micron MT41K256M16TW-107:P, and put
two public Micron documents into the local workspace: the data sheet addendum for the part
("4Gb: x4, x8, x16 DDR3L SDRAM Addendum", Rev. A 02/16) and the full data sheet ("4Gb: x4, x8,
x16 DDR3L SDRAM", Rev. P 5/17). An AI agent (Claude) read the addendum's three pages for the
supply voltage, the speed grades, the addressing and the refresh, and in the full data sheet
the first page, the sections "DLL Disable Mode" and "DLL Enable/DLL Disable", the clock period
rows of the timing tables with their notes 9, 33 and 42, and the clock period limits of the
speed bin tables; the rest of its 200-odd pages was not read. The facts are in
[hardware.md](hardware.md#not-yet-known). The files are not committed.

## The JTAG port and the input pins of the DLA-32 Plus (2026-12-11)

Our own measurement on the maintainer's DLA-32 Plus with FNIRSI's firmware and design running,
through the header P1 and the input connector, with the bench program on a NUCLEO-H723ZG
(`bench/nucleo/`, written by an AI agent, Claude, and run by it with the maintainer doing the
wiring). Only instructions that read were sent: the ID register, and `SAMPLE`. The names of
the pins come from the maintainer's copy of Pango's boundary-scan description, looked up at
run time. That the unlabelled pin of P1 is TDI was first told to the maintainer by the author
of the open firmware project and then measured. The open project's constraints file (MIT) was
read for the pins of the DLA-16 Plus and compared with readouts. Its pin assignments are
written into [pinout.md](pinout.md) as facts, in tables of our own, with credit to its author
and its licence notice; no file or code of it is in this repository.
No vendor binary was read for this.

## Loading a design over JTAG (2026-12-11)

Written by an AI agent (Claude) at the maintainer's request. The instruction codes, the
loading steps, the state bits, the synchronisation word and the rule for unused pins are
facts from three guides Pango publishes on its site, read as published and retold in our own
words: UG020005 V2.3 (Logos configuration), UG040005 V1.3 (Logos2 configuration) and
UG030004 V1.7 (Compact CPLD configuration). The loader in the bench program and its host
script are our own code; Pango's example code (its note AN03008) was not looked at. The layout
of the suite's `.sbit` and `.bin` files was read off the two files of our own blink design.
The state bits were read from the maintainer's DLA-32 Plus with an instruction that changes
nothing. No vendor binary was read for this. The first load, of our own blink design, was run by the
agent on the maintainer's go-ahead.

## Bootloader read-out test (2026-12-09)

Our own black-box USB test on a DLA-32 Plus on Windows 11, at the maintainer's request, to see
whether FNIRSI's bootloader could be backed up by running our own read-out code through it with
the case closed. No vendor binary was read or disassembled for this; the facts recorded are what
the device did on the wire.

The method, kept entirely in a local workspace outside the repository and not committed: a small
read-out application built on the open firmware project's MIT USB 2, flash, settings and model
code (compiled with xPack GNU RISC-V GCC 15.2.0), and a host script that follows the open
project's documented bootloader update sequence (`0x82`/`0x83`, `0x85`/`0x86`, `0x89`, `0x90`).
FNIRSI's own FPGA image, carried in its V1.1 package, was sent unchanged alongside the read-out
application, because FNIRSI's bootloader takes an MCU image only together with one.

What it established, measured by us (not the open project's observations):

- FNIRSI's bootloader accepts the sequence and writes the MCU image to flash (a sector erase every
  4 KiB, seen in the per-chunk answer timing), but **does not run a foreign application** written
  through it: FNIRSI's firmware 1.1 runs instead, with its measured `0x81` and `0x10` replies. The
  image name made no difference.
- The `0x89` boot-selection byte is honoured; the bootloader's `0x81` reply is `0a 81 01 62 …`.
- Reinstalling FNIRSI's own V1.1 file through the bootloader works and was confirmed by a capture.

The facts are written up in
[firmware/bootloader-research.md](../../../firmware/bootloader-research.md#tested-on-hardware-2026-12-09),
[mcu-firmware.md](mcu-firmware.md) and [DUMPING.md](DUMPING.md). The read-out application and the
host script are MIT (building on the open project's code) but are not part of this repository; the
host driver is not changed by any of this.

## The suite's pin list (2026-12-15)

Pango Design Suite 2024.2-SP2 writes a list of the part's pins with every build: each ball,
its bank, Pango's name for it with its second uses, and the port of the design on it. The
list of our own `gateware/listen` build of 2026-12-15, made on the maintainer's build server,
was read by an AI agent (Claude) at the maintainer's request, as a source of facts about the
part. Taken from it: Pango's names of the pins for loading and of the data and address lines
of the wide loading modes, in [pinout.md](pinout.md#what-pangos-suite-calls-the-pins), set in
tables of our own. The list is the suite's output and is not committed. No vendor bitstream,
dump or disassembly was read for it.

## Unverified

The protocol note's [Unknown list](PROTOCOL.md#unknown) is the complete list. Nothing in this
driver may pretend those items are known.

## Written with AI assistance

Written with AI assistance (DeepSeek Harness) on 2026-12-02, with and for review by the
owner, and revised with AI assistance (Claude) on 2026-12-03 after the hardware measurements.
Neither agent opened the forbidden sources listed above. Revised with AI assistance (DeepSeek
Harness) on 2026-12-06 after the firmware package study, the open project documentation, the
DLA-16 support and the dump research. Revised with AI assistance (Claude) on 2026-12-07 after the
vendor MCU application was disassembled and the open project's full source read, both under the
firmware rule; the new facts are in [mcu-firmware.md](mcu-firmware.md).

## After the move (December 2026)

The driver was carried into this repository unchanged in what it does: the wire frames and MCU
packets became the crate `../protocol`, the rest the crate `../driver`. No new source was used for
that. The sources above are the host driver's. The firmware package and the open project's
documentation were studied under the wider rule for firmware and gateware
([clean-room rule](../../../docs/development/clean-room.md#firmware-and-gateware)); the facts the
driver uses were written down first, which is the route that rule allows. The hardware facts and
the dump routes are in [hardware.md](hardware.md) and [DUMPING.md](DUMPING.md).

On 2026-12-06 the driver gained the DLA-16 Plus model check, its 16-channel and one-trigger-level
limits and the placeholder-serial identity. Those facts come from the firmware package
([FIRMWARE.md](FIRMWARE.md)) and the public product description, and were written down before the
driver used them. The DLA-16 path has not been run on hardware.
