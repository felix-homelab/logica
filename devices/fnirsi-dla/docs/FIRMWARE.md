# FNIRSI DLA-16/32 Plus: the official firmware package

What the vendor's update package contains, how the two models differ, and what that means for
Logica. The package was provided by the maintainer and studied locally at their request in
December 2026, under the firmware rule in
[the clean-room note](../../../docs/development/clean-room.md#firmware-and-gateware). No vendor
binary, dump or disassembly is in this repository; this note holds only facts, in our own words.

## The package

The maintainer downloaded the official ZIP on 2026-12-06:

| | |
|---|---|
| File | `f42fd117cf13ef3b8f8c60af582a3fb01787975944503.zip` |
| Size | 815,104 bytes |
| SHA-256 | `19c71f1f0f78ae066cfe96faf3fc49b68b01ca6d587f9cb3ba5174f1725d06dc` |

It holds two firmware files and a Chinese readme. The readme's changelog says the update fixes a
long-capture data overflow and updates the PDF manual. Its steps are: update DLA_Logic to the
latest Windows version, open **Device → Firmware Upgrade**, drag the `.bin` into the window, click
**Download**, and wait without unplugging the analyser. The LED is off while the update runs.

| File in the ZIP | Bytes | SHA-256 |
|---|---|---|
| `DLA32_V1.1_26052116.bin` (16-channel) | 815,104 | `ffabe34478ef69a8b7108b7f1862a7c203f4b71744d4812d8397d812ce30aa4a` |
| `DLA32_V1.1_26052132.bin` (32-channel) | 815,104 | `c5a630ef268f9fdd3abba0fdd39b320954a69a78d24e2cc5d1a5dbfbcb2d808e` |

The outer folder is version V1.0.2. The names inside are dated 260520 (application) and 260519
(FPGA), which look like 2026-05-20 and 2026-05-19. The file names say `V1.1`, and a DLA-32 Plus
answers version 1.1 in its `0x81` reply (measured 2026-12-09, [PROTOCOL.md](PROTOCOL.md)). The
`1.3.32` shown until then came from three bytes of the `0x10` reply that are not a version.

## The container

The `.bin` is not a flash dump. It is a small header followed by two images, with the rest zero
padding:

| Range | Length | Contents |
|---|---|---|
| `0x00000-0x00fff` | 4,096 | header; the first `0x58` bytes are used, the rest zero |
| `0x01000-0x0ce97` | 48,792 | MCU application, the same bytes in both files |
| `0x0ce98-0x0cfff` | 360 | zeros |
| `0x0d000-0x0c604b` (16 ch) | 757,836 | FPGA image |
| `0x0d000-0x0c6043` (32 ch) | 757,828 | FPGA image |
| after the FPGA image | | zeros to the 815,104-byte end |

The header holds two records of the same shape: a 32-byte name, a 32-bit offset, a 32-bit length
and the last offset of the image. The application record is identical in both files; the FPGA
record differs in its name, length and end. The application is linked at address `0x1000`
and the serial console reports a bootloader. The first 4 KiB therefore hold the bootloader (in
flash or ROM), and this package does not replace it. (An earlier version of this note said the
application calls fixed entry points below `0x1000`; the full disassembly shows it makes no such
call, see [mcu-firmware.md](mcu-firmware.md).) The
package header is not that bootloader: the updater reads it and writes the two images.

The application is byte-identical between the 16- and 32-channel packages. Only the FPGA image
and its header record differ. That matches the public report from the maintainer of an open DLA-16 driver that the MCU
code is the same and the two models differ in factory settings and in the FPGA image. For a later
comparison: the application region's SHA-256 is
`6a60ca338fd1a409bed11217f59e2da7cddcd7b7c61c8068ba03594c4ace1058`; the 16-channel FPGA image
is `ab83763664fc6a0bd6b94e2e2f9248373ca9d663166feea9ae668f4c3b2a505c` and the 32-channel image
`d55ece1409f4be3cc65abd45cda02f7a2ce6a953c88b82b9007d581e169cb709`.

## The MCU application

- **Architecture:** 32-bit RISC-V, built with *xPack GNU RISC-V Embedded GCC 8.2.0* (the compiler
  string is in the image). The MCU is the **WCH CH569** (the RISC-V code and the WCH USB
  descriptors are consistent with it; a public teardown and public reports of an open firmware
  name it).
- **USB descriptors:** one vendor interface, 14 bulk endpoints in seven IN/OUT pairs. The USB 3
  variant uses 1,024-byte packets and the USB 2 variant 512-byte packets. The device descriptor is
  `1a86:5537`, manufacturer `WCH`, and the product strings are `WCH USB3.0 DEVICE` and
  `WCH USB2.0 DEVICE`. The serial string is `0123456789`, the same placeholder the driver
  observes. These descriptors match the captured device in [hardware.md](hardware.md).
- **Model names:** the image carries both `DL32` and `DL16`. The `0x10` reply the driver
  captures on a DLA-32 Plus contains `DL32` and the bytes `01 03 20` (once read as firmware
  1.3.32; the middle byte is the USB generation, [PROTOCOL.md](PROTOCOL.md)). The application is the same in both packages, so the model is selected by data
  outside it (factory settings), not by a different application. **A DLA-16 Plus is expected to
  answer `DL16`, but that has not been measured on hardware.**
- **Rate table:** the image contains the same fifteen rates and indices the driver uses: 1, 2, 4,
  5, 10, 20, 25, 40, 50, 100, 125, 200, 250, 500 and 1,000 MS/s at indices 0 to 14. This confirms
  the driver's table and the setup byte 9 meaning.
- **Bootloader:** the application starts at `0x1000` and the package holds nothing below it. The
  application does not call into the bootloader; it hands over through the boot-selection byte in
  its settings block and a reset ([mcu-firmware.md](mcu-firmware.md)). The serial console prints `BootLoader Init... Jump To User Code!` (public
  report). The update package therefore replaces the application and the FPGA image, not the
  bootloader.

## The FPGA image

- **Vendor, part and configuration mode:** a Pango Logos bitstream for a **PGL22G in the MBG324
  package** (the open firmware project names the part; the bitstream's device ID is shared with
  the PGL22GS). The image follows Pango's general format (UG020005): 100 `FF` words,
  `000000AA`, `08100020` (the 8-bit bus), 10 `FF` words, the sync word `01332D94`, then
  Type 1 packets. The packet that writes the device ID register carries `00303899`; Pango's
  Table 3-8 lists the lower 28 bits `0303899` for both the PGL22G and PGL22GS, and the image
  size (about 740 KiB) is close to their 745 KiB uncompressed size. The two share a device ID, so
  the bitstream alone cannot distinguish them; the open project names the fitted part as PGL22G
  MBG324. The public thread reports a Pango FPGA.
- **Board context:** the open firmware project names the sample buffer as **512 MB DDR3 at
  100 MHz**, the FPGA-to-MCU link as **HSPI**, and the FPGA as the driver of the four outputs,
  the input threshold and the RGB LED. The 4 Gbit capture memory is that DDR3. The DLA-32
  Plus's board carries the same FPGA and the same memory marking
  ([hardware.md](hardware.md#the-dla-32-plus-board)).
- **Versions:** the 16-channel image is `FPGA_DLA32_V2.0_260519.bin` (V2.0) and the 32-channel
  image `FPGA_DLA32_V1.0.4_260519.bin` (V1.0.4). Both internal names say `DLA32`; only the
  outer ZIP names say 16 or 32. The package has no model selector; the device's factory settings
  choose the model, and the FPGA image has to match the board.
- **How the two images differ:** they share the first `0x1f759` bytes (128,857 bytes), then
  diverge. About 402,000 of the remaining bytes differ, and the 16-channel image is 8 bytes
  longer. Both end with 100 words of `0xA0` padding after their last data word. This is a
  different FPGA build for the channel count and pinout, not a different MCU application.
- **Where it lives:** the board carries a Puya PY25Q128HA, a 128 Mbit SPI flash (U38; the
  marking is on a public photo of a DLA-16 Plus board, [hardware.md](hardware.md#the-board)) that
  holds the FPGA image. The FPGA fetches it from there by itself once the MCU's firmware has
  switched the FPGA's supply on; the MCU does not send it (measured over JTAG on a DLA-32 Plus,
  2026-12-13, [bench/nucleo.md](../bench/nucleo.md)). On a DLA-32 Plus our
  bootloader's CRC-32 over U38, from address 0 and over the image's length, equals that of the
  package's 32-channel image (2026-12-09,
  [firmware/bootloader/README.md](../../../firmware/bootloader/README.md#on-a-device)). So the image
  lies at the start of U38; `0xd000` is only its place in the package file.

## Updating, and why Logica does not do it

For what an owner does and what it costs, see [Logica's own firmware](../../../docs/user/dla-firmware.md).

The official route is the DLA_Logic **Device → Firmware Upgrade** dialog, which writes the
`.bin` over USB. The package readme says not to unplug the analyser while it runs, and the
manual says the LED is off during an update.

The update is not risk-free:

- A public report says DLA_Logic 1.0.4 bricked a DLA-16 Plus during an update, leaving the LED
  off, and that a third-party tool recovered it. We have not reproduced this.
- The vendor application documents no recovery mode. FNIRSI's bootloader takes the open
  project's update commands and keeps FNIRSI's firmware running when it is given something
  else (our own test, 2026-12-09,
  [bootloader-research.md](../../../firmware/bootloader-research.md#tested-on-hardware-2026-12-09));
  what it checks is not known.
- The package header has no checksum that we found; the application and FPGA images have their
  own end markers. Writing the 16-channel image to a 32-channel board (or the other way round)
  leaves a device that cannot capture, and there is no published way back.
- The `0x87` MCU packet, sent at start-up and before a manual Buffer stop, is a status-light
  command and not the update command ([mcu-firmware.md](mcu-firmware.md)).

Logica does not use FNIRSI's update protocol, and should not until that protocol, the image
checks and a recovery path are known. What it does do (ADR 0016): an analyser that waits in our
own bootloader (`firmware/bootloader/`) is updated from this package, by the person in the app.
The driver reads the header described above (`driver/src/firmware.rs`), refuses a file whose
header is anything else, and writes an image only when the analyser does not hold exactly it
already. The driver also takes a package of our own firmware and FPGA design
([package.md](package.md#an-update-from-it)), which says which model it is for; both kinds of file
go through the same steps, tested in both directions against the bootloader's simulator. No update
from our package and no write of the FPGA image has run on a device. The FPGA image is written first, then the application, with one commit at the end, so an
update that stops never starts one with the other's old version
([DESIGN.md](../../../firmware/bootloader/DESIGN.md#an-update-as-the-host-does-it)).
The bootloader reads every write back and starts nothing that was not committed whole.
FNIRSI's file does not say which model it is for; when the FPGA image is written, the dialog names
the analyser's model and says that the file has to be the one for it.

The bootloader reads no flash out, but its check command (`0xC3`) gives the CRC-32 of any range,
and the CRC-32 of one 4-byte word can be run backwards. The driver asks for the word at
`0x6F018` and takes the model from it as the firmware does ([mcu-firmware.md](mcu-firmware.md),
"Model selection"). An analyser that waits in the bootloader is listed by that model. One whose
byte is neither `0xFA` nor `0xFC`, or that cannot be asked, is written no firmware file; one that
was sent into the bootloader for that update is restarted into its firmware. Tested against the
bootloader's simulator, and asked on the maintainer's DLA-32 Plus on 2026-12-24 with
`dla_boot describe`, which prints it and writes nothing: `00 fa 00 00`.

The firmware version the driver shows is bytes 4 and 5 of the `0x81` reply
([PROTOCOL.md](PROTOCOL.md)); the FPGA version is not read by the driver.

## The open firmware project

An MIT-licensed project, [fnirsi-dla-firmware](https://github.com/megabyte1024/fnirsi-dla-firmware),
provides its own bootloader and firmware for the DLA-16 Plus, with a Pango PGL22G design. Its
documentation says:

- It captures **Stream only**; it does not implement Buffer. That is the project's limit, not
  evidence that the DLA-16 Plus hardware lacks Buffer.
- It is **USB 3 only** and works with the project's `bitoscope` host, not FNIRSI's DLA_Logic.
  Logica's driver targets the vendor firmware and does not claim compatibility with it.
- It gives each analyser a serial from the CH569 unique ID; the vendor's shared `0123456789` is
  therefore a firmware choice.
- Installing its bootloader **replaces the FNIRSI bootloader permanently**; the project says there
  is no way back to the FNIRSI bootloader. It can install FNIRSI firmware again, but the FNIRSI
  bootloader itself stays gone.
- It confirms the hardware facts above (PGL22G MBG324, 512 MB DDR3, HSPI) and uses Pango Design
  Suite 2022.2-SP3 for the FPGA.

On 2026-12-06 we read only its `README.md` and `fpga/README.md`. On 2026-12-07, at the maintainer's
request and under the firmware rule, we read its full MIT source and disassembled the vendor MCU
application locally. The facts from both — the USB descriptors, the command and frame dispatch, the
model register and bytes, the `0x87` status-light command, the CH569 register use, the HSPI link and
the flash access — are in [mcu-firmware.md](mcu-firmware.md), with vendor-binary facts and
open-project facts kept apart. No disassembly, dump or vendor binary is committed.

## Dumping the device

There is **no USB-only dump** of the FNIRSI bootloader or MCU application: WCHISPTool cannot read
user code, and the open project reports that the FNIRSI bootloader cannot be read out. The
practical dump is the **U38 SPI flash** (the FPGA image and any data beside it); the CH569's
2-wire debug interface and Pango JTAG readback are research routes. The procedures, risks and
what each dump yields are in [DUMPING.md](DUMPING.md).

## Status and comparison (2026-12-06)

- The connected **DLA-32 Plus** reports 32 channels (and what was then shown as firmware
  `1.3.32`), USB 3 at 5 Gbit/s, the
  placeholder serial `0123456789` and port `2`; `dla_probe` gives it the id `usb/2`.
- The downloaded **32-channel** file is `DLA32_V1.1_26052132.bin`; its application region is
  48,792 bytes at `0x1000` (SHA-256 `6a60ca33...`) and its FPGA region is 757,828 bytes at
  `0xd000` (SHA-256 `d55ece14...`). The device family, USB descriptors, serial placeholder and
  32 channels match it.
- The device answers MCU version **1.1** in its `0x81` reply (2026-12-09), the same as the
  package's `V1.1`; the "1.3.32" of 2026-12-06 was not a version ([PROTOCOL.md](PROTOCOL.md)).
  The version reply is built from the settings block, not from the application's own bytes.
  FNIRSI's application as the analyser came was never read out, and it is gone since our
  bootloader was installed (2026-12-09). The FPGA image was compared: its CRC-32 on the
  analyser equals that of the package's 32-channel image.
- A local workspace outside the repository holds the downloaded ZIP and files, the device probe
  and USB information, a comparison report and a script. No dump was taken, and on this
  analyser there is no longer anything of FNIRSI's in the MCU to dump
  ([DUMPING.md](DUMPING.md#status-2026-12-10)). No vendor binary or dump is
  committed.

## What this changes in Logica

- The driver accepts `DL16` as well as `DL32`, reports 16 channels for a DLA-16 Plus, offers
  one trigger level (the DLA-16 Plus's versatile trigger) and drops the 32-channel rate limits.
  The advanced 16-level trigger stays a DLA-32 Plus capability.
- The serial `0123456789` is a placeholder on every unit. The driver uses the USB port path as
  the device id when the serial is that placeholder, so two analysers no longer share an id. On
  2026-12-06 the connected DLA-32 Plus reported `0123456789` on port `2`, and the driver id was
  `usb/2`; the rule is verified on hardware.
- Everything else is shared: USB ID, endpoints, frame layout, rates, threshold and the four PWM
  outputs.

## Open questions

1. Does a DLA-16 Plus answer `DL16`, and does the reply carry the same firmware bytes? Needs a
   DLA-16 Plus and a USB capture.
2. What exactly are the "factory settings" that select the model, and where do they live? Partly
   answered ([mcu-firmware.md](mcu-firmware.md)): the **running** model is the byte in CH569 register
   `0x40001007` (`0xFA` = DLA-32 Plus, `0xFC` = DLA-16 Plus), read by both the vendor binary and the
   open project. It is loaded at start-up from bytes `0x18`/`0x19` of a block at flash `0x6F000`,
   outside the application and not written by the update package.
3. The fitted part is a PGL22G in MBG324 on both models (the open project for the DLA-16 Plus;
   read on the board for the DLA-32 Plus, [hardware.md](hardware.md#the-dla-32-plus-board)). Its
   pinout on the DLA-32 Plus is still unknown. The DDR3 part is a Micron MT41K256M16TW-107:P
   ([hardware.md](hardware.md#not-yet-known)), with its rated supply and timing.
4. Can the CH569 2-wire debug read the FNIRSI MCU application, and does the SPI flash hold the
   factory settings as well as the FPGA image? See [DUMPING.md](DUMPING.md).
5. What is the update protocol, and is there a recovery path through the bootloader or JTAG?
   Partly answered: FNIRSI's bootloader takes the open project's command sequence
   ([mcu-firmware.md](mcu-firmware.md), "Still open", item 4), and the chip's factory bootloader
   is reached with SW4. What FNIRSI's bootloader checks before it starts an application is not
   known.
6. The `0x87` MCU packet is a **status-light / "ready" command** taking a one-byte argument at
   `command[2]` (answered in [mcu-firmware.md](mcu-firmware.md), from both the vendor binary and the
   open project). What the start-up `0x17 14` frame does is still open; the vendor has an untraced
   frame sub-byte `0x13` and a `0x20`–`0x25` command group.
7. Do the Loop and Roll capture methods use setup byte 2 values other than 0 and 2? The vendor
   manual lists Roll for both models.

## Sources

- The official ZIP named above, provided by the maintainer on 2026-12-06. It was unpacked and
  studied locally; the files stayed outside the repository and are not committed.
- [Pango Logos Family FPGAs Configuration, UG020005 V2.3](http://www.pangomicro.com/en/uploads/87196503_1711095867.pdf),
  for the configuration bus-width marker, the general bitstream format and the device ID table.
- The [FNIRSI DLA-16 Plus / DLA-32 Plus thread on EEVblog](https://www.eevblog.com/forum/testgear/fnirsi-dla-16-plus-dla-32-plus-logic-analyzer/),
  for the reported parts, the serial-console text, the update report, and the public statement
  that the MCU code is shared while the FPGA images differ. Prose only; no code or third-party firmware source was
  opened. Two board photos from the thread were read later, on 2026-12-09, for the markings
  ([hardware.md](hardware.md#the-board)).
- The [FNIRSI DLA-16/32 (Plus) manual V1.2](https://www.fnirsi.com.cn/uploads/file1/20260801/8b81a2843d4acfbf252eb971519e60f01785579063046.pdf),
  for the modes, the rates, the trigger capabilities and the update steps.
- The [open firmware project](https://github.com/megabyte1024/fnirsi-dla-firmware) (MIT): its
  `README.md` and `fpga/README.md` only, for the PGL22G MBG324, the 512 MB DDR3, HSPI, the
  bootloader replacement and the streaming-only limit. That was the state on 2026-12-06; its
  full source was read on 2026-12-07 (above, and [PROVENANCE.md](PROVENANCE.md)).
- [WCH-LinkE user guide](https://www.wch.cn/uploads/file/20240301/1709275859123690.pdf) and the
  [WCH forum on WCHISPTool readback](https://wch.cn/bbs/thread-70584-1.html), for the CH569
  debug/ISP limits; [Puya PY25Q128HA datasheet](https://item.szlcsc.com/6149699.html) for the
  likely SPI flash package and voltage. [DUMPING.md](DUMPING.md) has the dump procedures.
