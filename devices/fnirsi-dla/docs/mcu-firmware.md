# FNIRSI DLA-16/32 Plus: the MCU application, read closely

What the vendor's MCU application does, read from the firmware package studied locally, and what the
open firmware project's full source says about the same hardware. It extends
[FIRMWARE.md](FIRMWARE.md), which covers the package container and the two images at the file level.

Two kinds of fact are kept apart here on purpose:

- **Vendor (disassembly):** found by disassembling the vendor MCU application locally. These are facts
  about the firmware FNIRSI ships. Each gives the address it was read at.
- **Open project (source):** read from the MIT-licensed
  [fnirsi-dla-firmware](https://github.com/megabyte1024/fnirsi-dla-firmware) project, whose full source
  the maintainer asked to be read on 2026-12-07. That project is an independent re-implementation, not
  FNIRSI's code; its own choices (its version number, its added commands, its register bit patterns) are
  **not** vendor behaviour unless the vendor binary shows the same thing. Where both agree, it is said so.

No vendor binary, dump or disassembly is in this repository. The study was local, under the firmware
rule in [the clean-room note](../../../docs/development/clean-room.md#firmware-and-gateware); the
provenance is in [PROVENANCE.md](PROVENANCE.md).

## The application at a glance (vendor, disassembly)

- **Architecture and build:** 32-bit RISC-V with the compressed extension, built with *xPack GNU RISC-V
  Embedded GCC 8.2.0* (the compiler string is at `0x1418`). Linked at `0x1000`, 48,792 bytes, the same
  bytes in the 16- and 32-channel packages (see [FIRMWARE.md](FIRMWARE.md)).
- **Vector table:** jump instructions at `0x1000`. Word `0x1000` is `j` to the reset handler; further
  entries at `0x100c`, `0x1010`, `0x1034`, `0x103c` are the interrupt vectors (CH569 uses a jump-table
  vector layout).
- **No application marker:** the word at `0x1004` is `0x00000000`. The open project's bootloader stamps
  `0x43535442` ("BTSC") there to recognise its own firmware (`mcu/src/start.S`); the vendor firmware has
  no such mark. A tool that checks for "BTSC" at `0x1004` will not mistake vendor firmware for the open
  project's.
- **Almost no strings:** besides the GCC tag, the image carries only `WINUSB`, the USB descriptor
  strings, the model names and a block of float constants. There is no log text in the vendor
  application, unlike the open project, whose firmware prints to a serial console.

## USB descriptors (vendor, disassembly)

Read from the descriptor block at `0x9e64`–`0xa060`. The device answers as two different USB devices
depending on the link it trains to.

**USB 3 (SuperSpeed) device descriptor** (`0x9e7c`):
`12 01 00 03 ff 80 55 09 86 1a 37 55 00 01 01 02 03 01`

| Field | Value |
|---|---|
| bcdUSB | `0x0300` |
| bDeviceClass / SubClass / Protocol | `0xFF` / `0x80` / `0x55` (vendor-specific) |
| bMaxPacketSize0 | `0x09` → 512 bytes (SuperSpeed exponent) |
| idVendor : idProduct | `0x1A86` : `0x5537` |
| bcdDevice | `0x0100` |
| iManufacturer / iProduct / iSerialNumber | 1 / 2 / **3** |
| bNumConfigurations | 1 |

**USB 2 (High-Speed) device descriptor** (`0x9f9c`):
`12 01 00 02 00 00 00 40 86 1a 37 55 00 11 01 02 00 01`

| Field | Value |
|---|---|
| bcdUSB | `0x0200` |
| class / subclass / protocol | `0x00` / `0x00` / `0x00` |
| bMaxPacketSize0 | 64 |
| idVendor : idProduct | `0x1A86` : `0x5537` |
| bcdDevice | `0x0111` |
| iManufacturer / iProduct / **iSerialNumber** | 1 / 2 / **0 (none)** |

So the placeholder serial `0123456789` (string 3, UTF-16 at `0xa37a`) is reported **only over USB 3**;
in USB-2 fallback the device has no serial string at all. The product strings are `WCH USB3.0 DEVICE`
(`0x9e90`) and `WCH USB2.0 DEVICE` (`0x9fb0`); both device descriptors share the same string indices.

**Configuration** (one interface, class/subclass/protocol `FF/FF/FF`, bNumEndpoints 14): the interface
has **14 bulk endpoints in seven IN/OUT pairs**, `0x81`…`0x87` IN and `0x01`…`0x07` OUT. The high-speed
configuration (`0x9f28`) declares 512-byte bulk endpoints; the SuperSpeed configuration (tail at
`0x9e64`, each endpoint followed by a `0x30` SuperSpeed companion descriptor) declares **1024-byte**
bulk endpoints. This matches the endpoint layout in [hardware.md](hardware.md) and
[FIRMWARE.md](FIRMWARE.md), now with the per-speed packet sizes read from the image.

## The command dispatch (vendor, disassembly)

The application handles two shapes of message on its command endpoint, exactly as
[PROTOCOL.md](PROTOCOL.md) describes from the wire capture: short commands beginning `0x0A <cmd>`, and
longer frames.

**Top-level command byte** (handler at `0x2da0`; it reads `command[1]` and dispatches). The bytes it
recognises are:

| Byte | Seen to do (disassembly) | Open-project name |
|---|---|---|
| `0x0B` | fills the 512-byte reply buffer with `0xFF` | flush |
| `0x10` | reads the model register and builds the device-data reply (below) | device data |
| `0x20`, `0x21`, `0x22` | each queues FPGA register `0x20` / `0x21` / `0x22` = `1`, clears a done flag of its own and acknowledges | — (vendor-specific) |
| `0x23`, `0x24`, `0x25` | polls for the three above: the reply carries the command byte once the matching done flag is set, `0` before | — (vendor-specific) |
| `0x81` | version reply, built from the settings block (below) | version |
| `0x87` | when `command[2]` is `1`, queues FPGA register `0x42` = `5` | status light / "ready" |
| `0x89` | stores `command[2]` in byte 4 of the settings block and rewrites that flash sector | boot select |
| `0x90` | software reset through the safe-access keys and the reset-control register | reset |

This settles the open question in [FIRMWARE.md](FIRMWARE.md) and the `0x87` entry in
[PROTOCOL.md's Unknown list](PROTOCOL.md#unknown): **`0x87` is a status-light / ready command**, taking a
one-byte argument at `command[2]`. The open project's application treats `0x87` the same way — with
`command[2] == 1` it marks the FPGA "ready" / drives the status light (`app_protocol.c`,
`CMD_STATUS_LIGHT`). The vendor firmware sends `0x87` at start-up and before a manual Buffer stop
(observed earlier, [PROTOCOL.md](PROTOCOL.md)); that it is a light/ready signal, not the update command,
now has two independent sources.

**Frame sub-command byte.** Frames carry a second dispatch, a jump table at `0x9ee8` indexed by a byte
`0x10`…`0x19`:

| Sub-byte | Target | Meaning (open project) |
|---|---|---|
| `0x11` | `0x33d4` | capture parameters (rate index, threshold) |
| `0x12` | `0x31f2` | capture start |
| `0x13` | `0x31c6` | **vendor-only**: queues the threshold-register block (`0x35, 0x5e, 0x60, 0x63, 0x64`) and sets the "threshold applied" flag — a threshold/parameters frame the open project leaves unimplemented |
| `0x15` | `0x314e` | capture stop |
| `0x17` | `0x309c` | PWM / signal-generator output |
| `0x18` | `0x3080` | exit |
| `0x19` | `0x2f88` | threshold |

`0x11`, `0x12`, `0x15`, `0x17`, `0x18`, `0x19` match the frame marks the open project uses
(`app_protocol.c`) and the frame types [PROTOCOL.md](PROTOCOL.md) records from the capture. The vendor
has an extra handler at sub-byte `0x13` with no open-project counterpart; what it does is not yet traced.

The 50-entry jump table at `0x9bc0` is not part of this protocol: it is the **USB 3 control-endpoint
handler for standard requests**, indexed by `bRequest` (`0x00`–`0x31`). Entry 6 (`GET_DESCRIPTOR`)
switches on the descriptor type and returns the device descriptor (18 bytes), the configuration, the
strings and the 22-byte BOS descriptor; entries `0x30` and `0x31` are the USB 3 `SET_SEL` and
`SET_ISOCH_DELAY` requests.

**Reply format.** Short commands are acknowledged with `0A <cmd> 01` (`0x5d98`). The `0x87` light
command is confirmed by its effect: register `0x42` is the one the open project calls `REG_LIGHT`.

**No calls into the bootloader.** With every jump target resolved, the application makes no call to an
address below `0x1000`; its three indirect jumps are an interrupt-handler table and the computed jumps
of `memset`. An earlier note in [FIRMWARE.md](FIRMWARE.md) said the application calls fixed entry points
below `0x1000`; that was a misreading of relative jump offsets and has been corrected there.

## Model selection (vendor, disassembly + open project)

The `0x10` (device-data) handler at `0x2e2c` reads the 8-bit CH569 register at **`0x40001007`** and
compares it to **`0xFA`** and **`0xFC`**; only those two values produce a device-data reply. When it is
`0xFA` the reply names the device `DL32`, otherwise `DL16` (the model strings are at `0x9ff0` `DL32` and
`0x9ff8` `DL16`).

The open project reads the **same register** (`R8_GLOB_RESET_KEEP`, `0x40001007`) and uses the **same
two bytes** (`MODEL_DL32 = 0xFA`, `MODEL_DL16 = 0xFC`) in `model.c` and `app_protocol.c`. `0x40001007`
is a byte of CH569 RAM that survives a reset; the open project loads it once at boot from a "factory
word" it reads elsewhere and then keeps it across resets (`model_keep_over_reset`).

This answers part of open question 2 in [FIRMWARE.md](FIRMWARE.md): the **running** model is the byte in
`0x40001007` (`0xFA` = DLA-32 Plus, `0xFC` = DLA-16 Plus).

**Where it is loaded from.** A start-up routine (`0x5daa`) copies 64 bytes from flash address
**`0x6F000`** and takes the model from bytes `0x18` and `0x19` of that block: byte `0x19` is used unless
it is `0x00` or `0xFF`, in which case byte `0x18` is used. The result is written to `0x40001007`
(`0x5e0e`). The open project applies the same rule to the same two bytes (`model.c`). So the "factory
settings" that select the model are the two bytes at flash `0x6F018`/`0x6F019`, outside the application
and untouched by the update package. The rest of that routine was not traced.

## The settings block (vendor, disassembly)

The application keeps a `0x68`-byte settings block at flash address **`0x66000`**, with a working copy in
RAM at `0x2000211C`. It is read on demand, and written by erasing the 4 KiB sector and programming the
block again.

| Offset | Use |
|---|---|
| 4 | boot selection, set by command `0x89`. The version reply's byte 3 is `0x62` when this is `1`, else `0x61` |
| `0x0C`, `0x0E` | two 16-bit values returned (low bytes) as bytes 4 and 5 of the version reply |

The version reply (`0x81`, built at `0x5f32`) is `0A 81 01`, then byte 3 as above, bytes 4 and 5 from the
settings block, byte 6 = `1`, byte 7 = `0`, and byte 8 = `1` when the model register holds `0xFA` or
`0xFC`. The open project uses the same flash address and the same boot-selection byte (`settings.c`), and
builds its version reply the same way, so its bootloader hand-over matches the vendor's layout. The
device-data reply (`0x10`, at `0x5fd2`) sets byte 6 to `1`, byte 8 to `0x20`, and byte 7 to `2` or `3`
from a run-time flag; the open project fills the same byte with the USB generation. That is what the
vendor flag holds: on 2026-12-09 a DLA-32 Plus answered `01 03 20` on a USB 3 link and `01 02 20` on a
USB 2 link, with the same `0x81` reply (`… 01 01 …`, version 1.1) on both ([PROTOCOL.md](PROTOCOL.md)).
The "firmware 1.3.32" the driver showed until then was not a version.

The device-data reply itself is already documented from the wire in [PROTOCOL.md](PROTOCOL.md) (the
`0x10` answer carrying `DL32` and the bytes `01 03 20`). The open project builds
a byte-identical template (`app_protocol.c`, `device_data`): `0A 02 0D 00 FF 00 01 03 20 …` then the
model name — another independent confirmation of the captured reply.

## Threshold conversion constants (vendor, disassembly)

A block of IEEE-754 floats sits at `0xa028`–`0xa058`, used to turn a threshold voltage into the value
the hardware wants: `2.0`, `0.6667`, `9.9`, `2.439`, `0.25`, `3.3`, `0.1072`, the integer `1000000`, and
(just before, at `0x9fe0`) the double `0.01`. `3.3` is the reference rail; `0.01` and `1000000` are the
centivolt and micro- scalings. The exact formula is not reconstructed; the threshold **range and the
wire bytes** are already measured in [PROTOCOL.md](PROTOCOL.md), and the driver uses those, not these
constants.

## How the firmware uses the chip (open project, source)

The CH569 register names, addresses and the start-up sequence below are from the open project's source
(`ch569_regs.h`, `system.c`, `fpga_link.c`, `flash.c`, `spi_flash.c`). They describe the open firmware;
the vendor firmware runs on the same chip and board, so they are the best available map of the hardware,
but each is an open-project fact until the vendor binary is traced to confirm it.

- **Clock:** PLL with divide-by-4, clock source set to the PLL, behind the safe-access keys `0x57`/`0xA8`
  — a 120 MHz core (`system.c`, `clock_set_120mhz`).
- **Watchdog:** `R8_RST_WDOG_CTRL`; the application feeds it, and a watchdog reset is a signal the
  bootloader reads (`boot_protocol.c`) to stay in the bootloader rather than start a hung application.
- **FPGA control link (HSPI):** the FPGA is driven over the CH569 **HSPI** block (`0x40006000`), 32-bit
  words, hardware ACK, DMA. A register write is one 32-bit word `(reg << 16) | value`; a register read
  sets a one-bit "user field" flag, sends `reg << 16`, and the FPGA answers a 5-byte reply (a 32-bit word
  plus a status byte) with a CRC/sequence check. Side-band control pins: `PB22`/`PB23`/`PB24` out to the
  FPGA (PB24 gates FPGA power, with a 5 ms settle; PB23 is a reset/strobe), and the FPGA raises
  `PA18` (request) and `PA6` (data valid). The vendor firmware does not write these registers one at a
  time: its capture, PWM and threshold handlers **push `(register, value)` steps into a 2048-entry ring
  buffer** (RAM `0x20002118`; push at `0x64a4`, pop at `0x64e6`) that a runner drains over HSPI — the same
  queue-and-runner shape the open project uses (`fpga_steps.c`, 512 steps). The register numbers the
  vendor queues, and how they line up with the open project's map, are in [fpga-design.md](fpga-design.md).
- **MCU internal flash:** reached through the CH569 SPI-ROM registers (`R32_SPI_ROM_DATA32` `0x40001014`,
  `R8_SPI_ROM_DATA` `0x40001018`, `R8_SPI_ROM_CR` `0x4000101A`). Flash addresses are offset by `0x8000`
  physically; writes are unlocked through `R8_GLOB_ROM_CFG` behind the safe-access keys and a "code
  offset mode" bit blocks access while code runs from that area (`flash.c`).
- **FPGA image flash (U38):** a separate SPI flash bit-banged on `PA12` (CS), `PA13` (clock), `PA14`
  (data) through the CH569 SPI0 block (`0x40004000`), with the usual commands — `0x9F` JEDEC id, `0x03`
  read, `0x02` page program, `0x20` sector erase, `0x06` write-enable, `0x05` read-status (`spi_flash.c`).
  This is the U38 part [DUMPING.md](DUMPING.md) describes, and it is where the FPGA bitstream lives.

## The update / bootloader protocol (open project, source)

The vendor update path is not reconstructed from the vendor binary (the package replaces the application
and the FPGA image but not the first-4-KiB bootloader; see [FIRMWARE.md](FIRMWARE.md)). The open
project's **own** bootloader protocol, which it also uses to re-install FNIRSI firmware, is in
`boot_protocol.c`:

- Commands `0x82` (MCU image start, with a size) and `0x83` (MCU image chunk); `0x85` / `0x86` the same
  for the FPGA image; `0xB2` a CRC check of the written FPGA image; `0x89` boot-select, `0x90` reset,
  `0x81` version, `0x10` device data. Chunks are up to 508 bytes.
- The MCU application occupies `0x1000`–`0x65000`; a settings sector and "restart marks" sit above it.
  The FPGA image is written to the U38 SPI flash and read back to verify (the FNIRSI bootloader, by
  contrast, cannot read the FPGA image back — [DUMPING.md](DUMPING.md)).

These are the open project's command numbers. Some overlap the vendor top-level bytes above (`0x81`,
`0x82`, `0x89`, `0x90`, `0x10`), which is expected since the open firmware is built to talk to FNIRSI's
bootloader as well; it is **not** proof that the vendor bootloader uses the same numbers (what FNIRSI's
bootloader did with them in our own test is under "Still open", item 4). Logica sends none of these
commands: it updates only through its own bootloader, which has commands of its own (ADR 0016,
[firmware/bootloader/](../../../firmware/bootloader/README.md)).

## Still open

1. The vendor `0x20`–`0x25` commands and frame `0x13` are now known to queue FPGA register writes (above);
   the exact meaning of each register they touch is the FPGA-register question in
   [fpga-design.md](fpga-design.md).
2. What sets the done flags that commands `0x23`–`0x25` report, and what FPGA registers `0x20`–`0x22`
   start.
3. The rest of the start-up routine at `0x5daa` and the other fields of the settings block.
4. The vendor update/bootloader wire protocol — the package studied does not contain the bootloader.
   What the open project's install script says about how FNIRSI's bootloader behaves is in
   [bootloader-research.md](../../../firmware/bootloader-research.md#what-the-open-projects-bootloader-does);
   those are the open project's observations. Some of it is now **measured by us** on 2026-12-09:
   FNIRSI's bootloader takes the open project's `0x82`/`0x83` MCU and `0x85`/`0x86` FPGA sequence,
   writes the MCU image to flash (sector-erase timing), honours the `0x89` boot-selection byte, and
   answers `0x81` with `0a 81 01 62 …` while it waits — but it does **not** run a foreign
   application written through it; FNIRSI's own firmware runs instead
   ([bootloader-research.md, Tested on hardware](../../../firmware/bootloader-research.md#tested-on-hardware-2026-12-09)).
   What image check it applies, and where it keeps the running copy, is not known.
5. Everything FPGA-side is in [fpga-design.md](fpga-design.md): the bitstream is a Pango Logos image and
   cannot be turned back into a design; the FPGA **architecture** — capture core, DDR3 buffer, HSPI,
   stream packing, PWM, threshold — is known only from the open project's Verilog, its own design for the
   same board, not FNIRSI's. The vendor's FPGA capture-control register map is still to be established.
