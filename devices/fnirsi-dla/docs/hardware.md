# FNIRSI DLA-16/32 Plus: what is known about the hardware

This note is about the device itself: what it is made of and how it behaves at its connectors.
The bytes on the wire are in [PROTOCOL.md](PROTOCOL.md). It is the starting point for the planned
bootloader, firmware and FPGA design ([`firmware/`](../../../firmware/README.md),
[`gateware/`](../../../gateware/README.md)), and it says plainly what is **not yet known**: nothing
here is guessed.

Every fact names how it was learned: **observed** (our own USB observations and measurements,
recorded in [PROTOCOL.md](PROTOCOL.md) and [usb-spike.md](usb-spike.md)), **written** (the public
description listed in [PROVENANCE.md](PROVENANCE.md)), **firmware** (the official update package
the maintainer provided, studied locally; [FIRMWARE.md](FIRMWARE.md)), or **hearsay** (said in
public but not checked by us).

The case has not been opened. The board facts below come from outside it; the firmware facts are
in [FIRMWARE.md](FIRMWARE.md).

## USB

| Fact | Source |
|---|---|
| USB ID `1a86:5537`. `0x1a86` is WCH (QinHeng); the ID is shared with other WCH-based devices, so the device has to be identified by a request, not by the ID | written, observed |
| Enumerates as `WCH USB3.0 DEVICE`, USB 3 SuperSpeed; with a poor cable it fell back to USB 2 and came back to USB 3 with another | observed |
| The USB serial is `0123456789`, a placeholder, not unique per device | observed, firmware |
| The firmware's descriptors agree: `1a86:5537`, one vendor interface, 14 bulk endpoints, 1,024-byte packets on USB 3 and 512 on USB 2, manufacturer `WCH`, product `WCH USB3.0 DEVICE`/`WCH USB2.0 DEVICE`, serial `0123456789` | firmware |
| On macOS the device enumerates unconfigured and needs `SET_CONFIGURATION(1)`; on Windows the bound driver configures it | observed |
| Configuration 1 has one vendor-specific interface with 14 bulk endpoints in seven pairs, IN `0x81` to `0x87` and OUT `0x01` to `0x07`; max packet 1024 on USB 3, 512 on USB 2 | observed |
| Of those, three are known to be used: commands out on `0x02`, sample data in on `0x81`, MCU replies in on `0x82` | observed |
| The vendor's Windows installer binds WCH's `CH375_A64` driver ("USB CH372/CH375") | observed |

## Two parts answer on the wire

The traffic shows two kinds of packet, which the vendor app's own log calls MCU and FPGA:

| Fact | Source |
|---|---|
| **MCU packets**: 512 bytes, `0a <cmd> 00 00`, written to `0x02`, answered on `0x82`. Used for identification (`0x0b`, `0x81`, `0x10`) and for `0x87`, whose purpose is unknown | observed |
| **FPGA frames**: 8 zero bytes, a start marker, command, size, body, end marker and CRC, written to `0x02` in zero-padded 2048-byte writes; the sample data comes back on `0x81`. Setup, trigger, channels (which starts a capture), stop and PWM are such frames | observed |
| The `0x10` reply contains ASCII `DL32`, and bytes `01 03 20` that are read as firmware version 1.3.32; the application also carries `DL16`, expected on a DLA-16 Plus but not measured | observed, firmware |
| The application is 32-bit RISC-V code built with xPack GNU RISC-V Embedded GCC 8.2.0; the MCU is the WCH CH569 | firmware, written |
| The FPGA image is a Pango Logos **PGL22G/PGL22GS** bitstream (device ID `0x0303899`), built for the 8-bit slave-parallel configuration bus (`AA 08` after `0xFF` padding) | firmware, written |
| The application carries both `DL32` and `DL16`; the reply on a DLA-32 Plus contains `DL32` | firmware, observed |
| The application's rate table lists the same fifteen rates and indices as the driver (1 MS/s to 1 GS/s at indices 0-14) | firmware |
| The vendor app logs "MCU level 1, version 11, deviceVersion 1, FPGA version 100" at start-up; where it reads these from the replies is not worked out | observed |

## Capture hardware, as it behaves

| Fact | Source |
|---|---|
| 32 input channels on the DLA-32 Plus, 16 on the DLA-16 Plus | written, observed, firmware |
| Sample rates from 1 MS/s to 1 GS/s, chosen by an index; on the DLA-32 Plus Buffer captures are capped at 500 MS/s with 9 to 16 channels and 250 MS/s with 17 to 32, and on the DLA-16 Plus at 500 MS/s with all 16 | observed, firmware |
| Capture memory of 2^32 bits (4 Gbit) on both models; 32 channels × 2^27 samples fill it exactly on the DLA-32 Plus; the DLA-16 Plus's 16 slots should give 2^28 (not measured) | observed, written, firmware |
| One input threshold shared by all channels, settable from -5.00 V to +5.00 V in hundredths of a volt | written, observed |
| The DLA-32 Plus has a hardware trigger with 16 levels evaluated in order, conditions per channel on all 32 channels; the DLA-16 Plus has one level (versatile triggering), with the same kinds of conditions, not yet measured on a DLA-16 | written, observed, firmware |
| Streaming sustains 250 MB/s over USB 3; settings above that lose data without any sign in the data | observed |
| After a Buffer capture the device sends about 4 MiB more a little later, and ignores a new setup for roughly 150 ms after that; why is unknown | observed |

## Outputs

| Fact | Source |
|---|---|
| Four PWM outputs, PWM0 to PWM3, 3.3 V | written, observed |
| 1 Hz to 20 MHz (measured from 5 Hz to 20 MHz); duty 0 to 100 %, where 0 holds low and 100 holds high | written, observed |
| The four outputs run phase-aligned | observed |
| A setting of 3.333333 MHz comes out as a 300 ns period; 20 MHz comes out exactly. The clock the outputs are derived from is not known | observed |

## Not yet known

Everything a firmware or FPGA design needs first:

- **The parts.** The MCU is a WCH CH569 (firmware: 32-bit RISC-V code; public reports name the
  part). The FPGA is a Pango Logos **PGL22G or PGL22GS** (the bitstream's device ID `0x0303899`
  is shared by both; the image size fits their 745 KiB uncompressed bitstream, and public reports
  name Pango). Which variant and package is fitted, the memory, the clock source and the input and
  threshold circuit are not identified. The board is reported to carry a Puya 128 Mbit SPI flash
  (U38) that is reported to hold the FPGA image (hearsay).
- **The board.** The connections between the MCU, the FPGA and the memory; the pinout of the FPGA;
  the input protection and level circuit; how the threshold voltage is generated; the power
  supplies.
- **Debug and programming access.** The MCU has a serial console that prints `BootLoader Init...
  Jump To User Code!` and a JTAG port (hearsay). Whether the FPGA's configuration memory can be
  read or written in place, and whether a failed flash can be recovered, is unknown. Until this is
  known, **there is no safe way to put other firmware on the device**, and none should be tried on
  a device one cannot afford to lose.
- **How the vendor firmware starts the hardware**: the application configures the FPGA at power-on
  from the SPI flash; the order, the register values and the clock setup are not known.
- **Firmware updates**: the vendor app writes the package described in
  [FIRMWARE.md](FIRMWARE.md); the update protocol, its checks and a recovery path are not known.
  The package does not contain the bootloader below the application.
- **The DLA-16 Plus**: the MCU application is the same; only the FPGA image differs (V2.0 for 16
  channels, V1.0.4 for 32). It has 16 channels and only the versatile trigger; advanced triggering
  is a DLA-32 Plus feature. Its `0x10` reply is expected to be `DL16` from the application's
  model table, but that has not been measured.
- The connector pinout and the electrical limits of the inputs and outputs, beyond what the
  product description says. Check the vendor's documentation before wiring anything.

The protocol-level unknowns (the `0x87` packets, the start-up `0x17 14`, trigger counts, the Loop
and Roll methods, USB 2 streaming) are listed in [PROTOCOL.md](PROTOCOL.md#unknown).

## Adding to this note

Facts found by opening the device, reading part markings, tracing the board, measuring, or by
studying a dump of one's own device locally go here, in your own words, each with how it was
found. Firmware facts go to [FIRMWARE.md](FIRMWARE.md). Dumps, disassembly and vendor binaries
never go into the repository
([clean-room rule](../../../docs/development/clean-room.md#firmware-and-gateware)).
