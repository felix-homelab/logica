# Provenance: bootloader

Rule: [docs/development/clean-room.md](../../docs/development/clean-room.md#firmware-and-gateware).
Everything here is our own code under Apache-2.0, written new.

## What was looked at

Written on 2026-12-09 by an AI agent (Claude) at the maintainer's request ("build a minimal CH569
USB 2 bootloader skeleton in Rust for riscv32imac and see whether it fits 4 KiB"). No device was
touched, and no vendor firmware, dump or disassembly was read for it.

- **The facts already written down in this repository:**
  [bootloader-research.md](../bootloader-research.md) (the chip, the flash layout, the
  configuration word at `0x14`, the commands the board's bootloaders answer, the measured
  `0x81` reply of FNIRSI's bootloader) and
  [mcu-firmware.md](../../devices/fnirsi-dla/docs/mcu-firmware.md) (the settings block and the
  boot selection byte).
- **The open firmware project** `megabyte1024/fnirsi-dla-firmware` (MIT), from the maintainer's
  local clone, under the permission of 2026-12-07 to read its full source: `ch569_regs.h`,
  `start.S`, `system.c`, `flash.c`, `settings.c`, `usb2.c`, `boot.c`, `boot_protocol.c`, the
  bootloader's linker script and `CMakeLists.txt`. Taken from it as facts: which registers a
  bootloader on this board uses, the order of the steps for the clock, the software reset, the
  code flash (the serial flash commands behind the SPI-ROM registers, the `0x8000` offset) and
  the USB 2 device, and the command numbers and reply layout. No code was copied or translated;
  the structure (a hardware trait, the logic tested on the computer, the flash bounds, the
  read-back, the erase of every sector a piece reaches) is ours.
- **The HydraUSB3 support package** `hydrausb3/wch-ch56x-bsp` (Apache-2.0), `drv/CH56xSFR.h`,
  fetched on 2026-12-09: the names, addresses and bit meanings of the system-control, SPI-ROM
  and USB 2 registers. They agree with the values the open project uses.
- WCH's CH569 datasheet, through the facts in the research note.

For the size comparison in the README, the open project's bootloader was built locally from the
same clone with xPack GCC 15.2.0. Nothing from that build is in this repository.

From the same sources, for the steps after the size trial (2026-12-09, the maintainer's "go
ahead" on [DESIGN.md](DESIGN.md)): the watchdog register and its enable bit, and the
reset-surviving byte `R8_GLOB_RESET_KEEP`. The commit records, the check at start and the
commands from `0xC0` on are our own design.

For the FPGA image flash, the descriptors and the replacement (2026-12-09, the maintainer's
"try building the missing features"):

- From the open project's `spi_flash.c` (same clone, same permission), as facts: that U38 is on
  the CH569's SPI0 block with chip select on PA12, clock on PA13 and data out on PA14; the
  addresses of the port A and SPI0 registers and the values that set them up; the "free" flag
  that ends a byte exchange; the poll limits for an erase and a program. The serial flash
  commands are the standard ones. The routine in `src/u38.rs` is written new; no code was
  copied or translated.
- Microsoft's published specification of the OS 2.0 descriptors and the USB 3.2 specification's
  BOS descriptor: the layouts, the platform capability ID and the compatible ID `WINUSB`,
  written from memory of those public documents and not yet checked against a Windows host.
- Replacing the bootloader from a sector of the code flash, first page last, is our own design;
  that the first page goes last is also what the open project's installer does.

## Sources not used

- WCH's example code and libraries (no open licence), beyond the two facts the research note
  already records.
- The GPL tools for WCH's factory bootloader (`wchisp`, `wch-ch56x-isp`, `wch-isp`, `isp55e0`,
  `ch552tool`).
- The vendor's MCU application and its disassembly, and FNIRSI's bootloader, which has not been
  read out.

## Unverified

What has not run on a device: an update or a replacement that is cut off, and a
start without power before it. The rest has run on one DLA-32 Plus only
([README.md](README.md#what-is-not-verified)).
