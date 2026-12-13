# Provenance: firmware

Rule: [docs/development/clean-room.md](../../docs/development/clean-room.md#firmware-and-gateware).
Everything here is our own code under Apache-2.0, written new.

## What was looked at

Written on 2026-12-13 by an AI agent (Claude) at the maintainer's request (the next step after
the bootloader, issue #58). No device was touched, and no vendor firmware, dump or disassembly
was read for it.

- **Our own bootloader** (`firmware/bootloader`): its register code for the chip and its USB 2
  device are copied into `src/ch569.rs` and `src/usb2.rs`, and its library is used for the
  flash layout, the stay mark and the descriptors. What those rest on is in
  [its provenance](../bootloader/PROVENANCE.md).
- **The facts already written down in this repository:**
  [mcu-firmware.md](../../devices/fnirsi-dla/docs/mcu-firmware.md) (the commands FNIRSI's
  application answers, its version reply, the model bytes of the factory block and the rule
  for reading them) and the bootloader's [DESIGN.md](../bootloader/DESIGN.md) (the start
  decision, the stay mark, the commit record's kind and watchdog flag).
- **The open firmware project** `megabyte1024/fnirsi-dla-firmware` (MIT), from the
  maintainer's local clone at commit `bfe8fa8`, under the permission of 2026-12-07 to read its
  full source: `start.S`, `vectors.S`, `link/dla16_app.ld`, `system.c`, `interrupts.c`,
  `model.c`, the two headers under `src/port`, the head of `usb3.c` and the library lines of
  `CMakeLists.txt`. Taken from it as facts: that an application on this board has 16 KiB of
  RAM at `0x20000000` for its data and stack, that its start-up copies initialised data and
  clears the rest before `main`, that an image should end below 64 KiB, and that the project
  gets USB 3 from the HydraUSB3 library `wch-ch56x-lib`, which this firmware does not use. The
  start-up code and the linker script are written new; no code was copied or translated.

The commands from `0xD0` on, the mark `LGFW`, and remembering the boot selection instead of
storing it in the flash are our own design.

## Sources not used

- WCH's example code and libraries, and the HydraUSB3 library.
- The vendor's MCU application and its disassembly, beyond the facts already in
  `mcu-firmware.md`.

## Unverified

Nothing here has run on a device ([README.md](README.md#what-is-not-verified)).
