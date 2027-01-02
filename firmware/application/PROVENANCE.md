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

For the FPGA's supply (2026-12-13, the same clone and permission): `fpga_link.c`, `delay.c`,
`ticks.h` and `ch569_regs.h`. Taken as facts: that PB24 switches the FPGA's supply and is
given 5 ms before anything is driven into the FPGA; which pins of ports A and B go to and
come from the FPGA; the addresses of the port and system timer registers; that the timer
counts down at an eighth of the system clock and how it is started. That the FPGA loads
itself once it has supply is our own measurement
([bench/nucleo.md](../../devices/fnirsi-dla/bench/nucleo.md#who-loads-the-fpga-2026-12-13)).
The code is written new.

For the lines (2026-12-13): the same files. Taken as facts: which pins of ports A and B the
open project treats as lines to the FPGA, which of them it drives, and the addresses of the
ports' level, output and pull registers. Which lines may be pulled or driven, and the
refusals, are our own design.

For the bus between the FPGA and its flash (2026-12-14): the SPI0 registers and their values
are those of our bootloader's `u38.rs`, whose sources are in its `PROVENANCE.md`. The flash's
commands `9F`, `B9` and `AB` and what deep power-down does are from Puya's data sheet of the
PY25Q128HA; that the FPGA starts with a fast read at 3.125 MHz is from Pango's configuration
guide UG020005 V2.3. Both were read for a study at the maintainer's request and are vendor
documentation. What the bus does on this board is our own measurement (`README.md`).

The commands from `0xD0` on, the mark `LGFW`, and remembering the boot selection instead of
storing it in the flash are our own design.

The load over USB (`0xD7`, `src/load.rs`, `load_fpga` in `src/ch569.rs`) is our own design.
The SPI block's slave mode, its FIFO direction, its DMA registers and their addresses are from
WCH's datasheet for the CH569 (chapter 6, read as text on 2026-12-14); that DMA runs round a
ring in slave mode without the byte counter, and what the FPGA does on the bus, were measured
on a device with our own blink bitstream. No vendor bitstream was opened for it.

Where the USB 3 block's registers are (`0xD8`) is from the HydraUSB3 support package
(Apache-2.0), read for facts as the maintainer allowed on 2026-12-14; what was read and what
was not is in `../usb3-research.md`.

The serial number (`src/serial.rs`, `unique_id` in `src/ch569.rs`): that the CH569 keeps an
eight-byte ID of its own in the flash, at `0x77FE4` as this firmware's `read_word` takes
addresses, is one fact from the HydraUSB3 code (Apache-2.0), found on 2026-12-23 and written
down in issue #268. No code was copied, and no WCH example or library was opened. The address
has never been read on our chip, so it is unverified.

How the ID becomes ten digits is ours, but for the mixing: its shifts and two factors are the last
step of SplitMix64, a published generator (Steele, Lea and Flood, "Fast splittable pseudorandom
number generators", 2014). They are written down from general knowledge; no code was opened.

The stream endpoint and its test pattern (`src/usb3_block.rs`, `0xDB`) are written new from
section 5.3 of `../usb3-research.md` and from what was measured on a DLA-32 Plus, which is
in that note under "Read on a device".

The try of the USB 3 link (`src/usb3_block.rs`) is written new from `../usb3-research.md`,
sections 1 and 3: the register places, the values that start and stop the block and what each
link flag asks for are facts from the HydraUSB3 code (Apache-2.0) and the open project (MIT).
That the USB 2 block needs its engine reset to come back was found on a device. The
SuperSpeed descriptors (`src/usb3_control.rs`) are written from the USB 3 specification's
rules as that note's section 4 lists them, and the control endpoint's handling from the same
section.

The receiver on the HSPI block (`src/hspi.rs`, the block's part of `src/ch569.rs`, `0xDC`) is
written new, on 2026-12-15 by an AI agent (Claude) at the maintainer's request ("continue
with the work"), from `../hspi-research.md` alone: the register places and bits, the order
of the start, and that the block can be polled. That note records its own sources (WCH's
datasheet, and the HydraUSB3 code and the open project for facts). No source file of another
project was opened to write this code. The frames it checks are those of our own send design
(`gateware/send`). What the block did on the device that day (README, "The link to the
FPGA") is our own measurement.

The relay that works its next burst out ahead (`Burst::chase` in `src/events.rs`) and the announced
burst of 4 or 5 (`src/usb3_control.rs`) are written new on 2027-01-02 by an AI agent (Claude) for #532.
Before that it read HydraUSB3's speed test (Apache-2.0) for facts, as the maintainer allowed that
day. Two facts led to this: their firmware does nothing between a burst's end and the next arming but
write the registers, and it announces the burst it uses. No code was copied or translated. Files and
commits are in `../usb3-research.md`, "Sources opened".

## Sources not used

- WCH's example code and libraries. The HydraUSB3 code was not used for anything but the
  facts about the USB 3 block, its speed test and the chip's ID named above.
- The vendor's MCU application and its disassembly, beyond the facts already in
  `mcu-firmware.md`.

## Unverified

Nothing here has run on a device ([README.md](README.md#what-is-not-verified)).
