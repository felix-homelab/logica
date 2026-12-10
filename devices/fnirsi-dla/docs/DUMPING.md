# Dumping a DLA-16/32 Plus

What can be read from the analyser, what cannot, and how to dump each part for local study. These
steps have **not** been run by Logica on this device. They come from the open firmware project's
documentation, the WCH, Pango and Puya documentation, and public board reports. Read the whole
page before opening the case.

The clean-room rule allows reading out a device you own and studying the dump locally. The dump
stays on your machine, outside this repository; no dump, disassembly or vendor binary is ever
committed, pasted into an issue or attached to a pull request
([clean-room rule](../../../docs/development/clean-room.md#firmware-and-gateware)).

## Status (2026-12-06)

A **DLA-32 Plus** is connected on macOS and reports 32 channels, USB 3 at
5 Gbit/s, the placeholder serial `0123456789` and port `2`; the driver id is `usb/2`. **No
device dump has been taken**: the USB interface has no readback, and no SPI programmer or debug
probe is attached. The downloaded package and the device information are saved locally for a
comparison; no binary is committed. The first physical step is the U38 SPI read in Option A.

## Status (2026-12-10)

The maintainer's DLA-32 Plus no longer holds FNIRSI's bootloader: our own was installed on
2026-12-09 through the chip's factory bootloader, which erased FNIRSI's bootloader and
application unread ([firmware/bootloader/README.md](../../../firmware/bootloader/README.md#on-a-device)).
The application on it now is the one from FNIRSI's package, written through our bootloader. So
on this analyser there is nothing of FNIRSI's left in the MCU to dump except the settings and
the factory block, and Option B below matters only for an analyser that still has FNIRSI's
bootloader. U38 has not been read with a programmer, but our bootloader's CRC-32 over it equals
that of the 32-channel FPGA image in the package, so its contents are known. The case has been
opened and both sides photographed ([hardware.md](hardware.md#the-dla-32-plus-board)).

## What lives where

| Part | What it holds | How it can be read |
|---|---|---|
| **WCH CH569** internal flash | the FNIRSI bootloader and the MCU application, and probably factory settings | a 2-wire debug probe, if the debug interface can be enabled; **not** with WCHISPTool's user-code read (it has none) |
| **U38**, Puya 128 Mbit SPI flash | the FPGA bitstream, and probably factory/calibration data | an SPI clip or a programmer, the most practical dump |
| **Pango PGL22G** configuration memory | the FPGA design loaded at power-up from U38 | Pango JTAG readback (UG020005 §4), or read U38 instead |
| **DDR3**, 512 MB | the sample buffer, volatile | not firmware; it loses its contents at power-off |

The FPGA is a **Pango PGL22G in the MBG324 package**, the sample buffer is **512 MB of DDR3 at
100 MHz**, and the FPGA sends samples to the MCU over **HSPI** (open firmware project
`fpga/README.md`; the vendor bitstream's device ID matches the PGL22G). The MCU is a **WCH
CH569**.

## What cannot be read over USB

- **WCHISPTool does not read user code.** WCH's own forum says the ISP tool cannot read the user
  program; it can read the data flash. The CH569 chip bootloader is for writing, not for reading
  the application.
- **The FNIRSI bootloader cannot be read out of the chip first.** The open firmware project says
  this explicitly; installing its bootloader replaces the FNIRSI bootloader permanently, so it is
  not a way to back the vendor bootloader up. A gentler idea — write a small read-out application
  of our own through FNIRSI's bootloader, run it, and let it read the internal flash out with the
  case closed — **was tried on 2026-12-09 and does not work**: FNIRSI's bootloader writes a foreign
  application to flash but starts its own firmware instead, so our code never runs
  ([bootloader-research.md, Tested on hardware](../../../firmware/bootloader-research.md#tested-on-hardware-2026-12-09)).
  The internal flash, and with it the CH569 bootloader, is reachable only through the debug
  interface (Option B).
- **The FPGA image cannot be read back through the FNIRSI bootloader.** The project's update
  script says it cannot check the FPGA image when writing through the FNIRSI bootloader, because
  that bootloader has no readback.
- The vendor DLA_Logic firmware update writes; it does not read back.

So there is no USB-only full dump. The two practical routes are the SPI flash (the FPGA image
and whatever else U38 holds) and the CH569 debug interface (the MCU side); Pango readback is a
third, more involved route to the FPGA design.

## Option A: read U38, the SPI flash

This is the least invasive useful dump and the one to try first.

**What it gives:** the Pango bitstream and any data stored beside it (factory settings,
calibration, a second image). It does **not** give the CH569 bootloader or MCU application.

**What you need**

- A **3.3 V** SPI programmer. A CH341A with a 3.3 V modification or level shifter, a Raspberry Pi,
  a Bus Pirate, or a dedicated SPI flash programmer. The Puya PY25Q128HA family is 2.7-3.6 V; do
  **not** use a 5 V-only programmer.
- A **SOP-8 clip** of the right width (150 or 208 mil), a WSON clip, or the ability to desolder
  the flash. Confirm U38's package and pin 1 before buying a clip.
- `flashrom` or the programmer's own software.

**The part:** the forum reports U38 as a **Puya 128 Mbit** flash; the common 3.3 V SOP-8 part in
that family is the PY25Q128HA (2.7-3.6 V; SOP-8 150/208 mil or SOP16). **Confirm the marking on
U38**; do not assume the voltage or the package.

**Steps**

1. Unplug USB, probes and signals. Wait for the supplies to discharge. Touch something grounded
   before touching the board. Opening the case may void the warranty.
2. Open the case (the screws on the back) and find U38. Note the package and pin 1.
3. Power the board **off**. Clip the flash, or desolder it if the clip does not make reliable
   contact. With the board unpowered, the MCU and FPGA are off; the programmer powers the flash
   only. If the programmer back-powers the board through the flash's supply, stop and desolder.
4. Read the whole **16 MiB** (128 Mbit):
   ```sh
   flashrom -p ch341a_spi -r u38.bin
   ```
   The programmer name depends on the hardware; use its own tool if it is not CH341A.
5. Read it a second time and compare:
   ```sh
   flashrom -p ch341a_spi -r u38-second.bin
   shasum -a 256 u38.bin u38-second.bin
   ```
   The hashes must match. If they do not, reseat the clip, lower the SPI clock, or desolder the
   flash. Do not trust a dump from a flaky clip.
6. Power off, remove the clip, reassemble. Keep the dump outside the repository.

**What to look for**

- The bitstream starts with 100 `FF` words, `000000AA`, `08100020`, 10 `FF` words and the
  sync word `01332D94`; its device-ID packet has `00303899` (PGL22G/PGL22GS). The vendor
  package's FPGA images are described in [FIRMWARE.md](FIRMWARE.md).
- The image may be at offset 0 or after a header; a full dump lets you find it by the `AA 08`
  marker and the sync word.
- Anything else in the flash (settings, a second image, strings) is a fact to record, not to
  publish as a binary.

## Option B: the CH569 debug interface

This is the only route to the MCU application and bootloader, and it is **unverified on a FNIRSI
device**. The WCH ISP tool can enable the CH569's 2-wire debug interface; WCH-LinkE supports the
CH569 (SWDIO on PA11, SWCLK on PA10). The CH569 enters its chip bootloader when its download
pin is low at power-up; on this board bridging **SW4** does that (the open firmware project uses
it to install its bootloader). On the maintainer's DLA-32 Plus the pin behind SW4 is PA13, not
the chip's default PA5 ([firmware/bootloader/README.md](../../../firmware/bootloader/README.md#on-a-device)). The chip bootloader enumerates as `4348:55e0` ("USB CH372/CH375").

Possible route:

1. With the case open, bridge the SW4 pads and plug USB in, as the open project describes. The
   device should enumerate as `4348:55e0`.
2. Use **WCHISPTool** (Windows) to enable the 2-wire debug interface. The WCH-LinkE guide says
   this is required before Link can download or debug a CH569.
3. Connect **WCH-LinkE** to the CH569's debug pins, PA11 (SWDIO) and PA10 (SWCLK); ground and
   3.3 V are also needed. Where those pins can be reached on the board is **not known**. The
   6-pin header P1 is labelled as JTAG (`TDO`, `TCK`, `TMS`), which is the FPGA's port, not this
   one ([hardware.md](hardware.md#the-board)).
4. Use WCH's toolchain or OpenOCD to read the internal flash. Whether the FNIRSI firmware leaves
   the debug interface enabled, or whether the flash is read-protected, is **unknown**. Enabling
   debug may change option bytes; do not do this on a device you cannot afford to lose.

Do **not** install the open project's bootloader just to get a readback. It replaces the FNIRSI
bootloader for good (the project says there is no way back), and the FNIRSI firmware has to be
reinstalled afterwards. It is an alternative firmware, not a dump tool.

## Option C: Pango FPGA readback

Pango's UG020005 describes readback of the configuration memory over JTAG or the slave-parallel
interface. The FPGA is a PGL22G MBG324 and the vendor bitstream is plain (its device ID and
packets are visible), so readback may work. In practice the SPI flash dump already contains the
bitstream; use this only if U38 cannot be reached. The board's JTAG header/pinout and the Pango
cable are not documented in the sources we read. Not tried.

## After the dump

- Keep the dump outside the repository. Record its **SHA-256**, the chip marking, the board
  revision, the tool and version, the date and exactly what was read.
- Write the **facts** into [hardware.md](hardware.md) or [FIRMWARE.md](FIRMWARE.md), each with the
  method, in your own words. Do not paste the dump, a disassembly or a vendor binary.
- Compare the SPI image with the vendor package: the package's application is 48,792 bytes at
  `0x1000` and its FPGA images are 757,836 (16-channel) and 757,828 (32-channel) bytes at
  `0xd000`; the hashes are in [FIRMWARE.md](FIRMWARE.md). The SPI dump may hold a different
  vendor FPGA version or factory settings; it does not hold the CH569 bootloader or MCU
  application.

## References

- The [open firmware project](https://github.com/megabyte1024/fnirsi-dla-firmware) (MIT):
  `README.md` for the bootloader, SW4, chip bootloader and the no-readback statements, and
  `fpga/README.md` for the PGL22G MBG324, the 512 MB DDR3 and HSPI. Only these two documentation
  files were read; no source, tool script or generated bitstream was opened.
- [WCH-LinkE user guide](https://www.wch.cn/uploads/file/20240301/1709275859123690.pdf): CH569
  support, the 2-wire debug interface and the SWD pins.
- [WCH forum: can WCHISPTool read the user program?](https://wch.cn/bbs/thread-70584-1.html):
  the ISP tool cannot read user code.
- [Pango Logos Family FPGAs Configuration, UG020005 V2.3](http://www.pangomicro.com/en/uploads/87196503_1711095867.pdf):
  the bitstream format, device ID and readback.
- [Puya PY25Q128HA datasheet](https://item.szlcsc.com/6149699.html): the 128 Mbit, 2.7-3.6 V,
  SOP-8 package options (confirm the exact marking).
- The [EEVblog thread](https://www.eevblog.com/forum/testgear/fnirsi-dla-16-plus-dla-32-plus-logic-analyzer/):
  the U38/Puya report, the SW4/JTAG reports and the vendor update warning.
