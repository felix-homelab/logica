# FNIRSI DLA-16/32 Plus: what is known about the hardware

This note is about the device itself: what it is made of and how it behaves at its connectors.
The bytes on the wire are in [PROTOCOL.md](PROTOCOL.md). It is the starting point for Logica's own
bootloader, firmware and FPGA design ([`firmware/`](../../../firmware/README.md),
[`gateware/`](../../../gateware/README.md)), and it says plainly what is **not yet known**: nothing
here is guessed.

Every fact names how it was learned: **observed** (our own USB observations and measurements,
recorded in [PROTOCOL.md](PROTOCOL.md) and [usb-spike.md](usb-spike.md)), **written** (the public
descriptions listed in [PROVENANCE.md](PROVENANCE.md), including the open firmware project's
documentation), **firmware** (the official update package the maintainer provided, studied
locally; [FIRMWARE.md](FIRMWARE.md)), or **hearsay** (said in public but not checked by us).

What the boards look like is known from photos of both sides of each model, in
[The board](#the-board): a DLA-16 Plus from two public photos, and the maintainer's own DLA-32
Plus, opened on 2026-12-10. No trace on a board has been followed; what has been measured on one
is the FPGA's pins, read over its JTAG port on a DLA-32 Plus on 2026-12-11
([pinout.md](pinout.md)). The other board facts come from outside the case, and the firmware
facts are in [FIRMWARE.md](FIRMWARE.md).

## The board

Read from two photos of both sides of an opened board (**photo**), posted in the
[EEVblog thread](https://www.eevblog.com/forum/testgear/fnirsi-dla-16-plus-dla-32-plus-logic-analyzer/)
by megabyte, the author of the open firmware project. The maintainer saved them and they were
read on 2026-12-09; they are not ours and are not committed. They show that author's analyser, a
**DLA-16 Plus**. The DLA-32 Plus's board is in
[The DLA-32 Plus board](#the-dla-32-plus-board) below.

| Fact | Source |
|---|---|
| The board is marked `DLA-16-Logic-Main-V1.0` | photo |
| U13 is marked `PANGO PGL22G`, in a BGA package; U12 beside it is a Micron memory with the package code `D9SHD` | photo |
| **U38 is marked `PUYA PY25Q128HA`**, SOP-8. This confirms the reported part | photo |
| U11, a square package with pins on four sides next to the crystal X2 and the USB socket, is where the MCU sits; its marking cannot be read in the photo | photo |
| **P1**, a 6-pin header at the board edge, is labelled `3V`, `TDO`, `TCK`, `TMS`, `GND`, with one pin between `3V` and `TDO` unlabelled. These are JTAG names, so it is the FPGA's port (the CH569's debug interface has two wires) | photo |
| **The unlabelled pin of P1 is `TDI`**, the JTAG data input | the author of the open firmware project, to the maintainer (reported 2026-12-10); measured on a DLA-32 Plus on 2026-12-11: a pattern sent into it comes out of `TDO` behind the ID ([bench/nucleo.md](../bench/nucleo.md#what-has-been-measured)) |
| **P5**, a 3-pin header, is labelled `TX`, `RX`, `GND`: the serial console | photo |
| **SW4** is a button footprint with no button fitted, on the bottom side near the USB socket | photo, written |
| LED3 is labelled `CFG` and LED2 `INIT` (FPGA configuration signals by their names); LED1 sits by the USB socket | photo |
| Labelled test points: `MCU_1V2` (TP2), `MCU_V3V` (TP1), `+12V` (TP8), `-5V` (TP7), `-5V_OP` (TP19), `CAP_3V3` (TP6), `DDR_VTT` (TP22), `DDR_VREF` (TP21), `FPGA_R` (TP17), `ORI_STA` (P7) | photo |
| The USB socket is USB-C; the input connector U5 has two rows of pins | photo |
| The input parts: sixteen groups of four resistors and one capacitor (R28-R87 and R182-R185, eight groups on each side), and four 8-pin resistor arrays (R152-R154, R186), each beside a 6-pin part marked `V05` (D4-D6, D39). No comparator parts are visible | photo |
| U8, an 8-pin part by the test points `-5V` and `-5V_OP`, carries the 3PEAK logo | photo |

### The DLA-32 Plus board

Read from the maintainer's own photos of both sides of their opened DLA-32 Plus, taken on
2026-12-10 (**own photo**). The photos are kept outside the repository.

| Fact | Source |
|---|---|
| The board is marked `DLA-32-Logic-Main-V1.3`: a board of its own, not the DLA-16 Plus's with more parts fitted | own photo |
| The parts carry the same names as on the DLA-16 Plus: U13 (the FPGA), U12 (the memory), U38 (the flash), U11 (the MCU), the crystals X1 and X2, P1, P5, P7, SW4, LED1 to LED3 with `CFG` and `INIT`, and the same labelled test points | own photo |
| They sit in the same places relative to each other; the whole arrangement is the DLA-16 Plus's turned by a quarter, with the USB socket at the top and the input connector at the bottom | own photo |
| U12 is marked with the Micron logo and `D9SHD`, the same package code as on the DLA-16 Plus | own photo |
| U13 carries the same marking as on the DLA-16 Plus, a Pango PGL22G with `MBG324` in its second line: read on the board by the maintainer on 2026-12-10, as it does not show in the photos | observed |
| The markings of U38 and U11 cannot be read in the photos | own photo |
| P1 has the same labels in the same order: `3V`, an unlabelled pin (`TDI`, see the DLA-16 Plus's table above), `TDO`, `TCK`, `TMS`, `GND`; the square pad is `GND`. P5 is `TX`, `RX`, `GND` | own photo |
| The SW4 footprint is on the bottom side and looks unfitted | own photo |
| The input parts are doubled: thirty-two groups of four resistors and one capacitor (R28-R87 and R182-R185 on the top, R88-R151 on the bottom), and eight resistor arrays (R152-R158, R186), each beside a `V05` part (D4-D10, D39). No comparator parts are visible | own photo |
| The input connector U5 is longer than the DLA-16 Plus's | own photo |

What the photos do not show: which pins of the FPGA anything goes to. The same names and the
same arrangement make it likely that the MCU, the memory and the flash are connected to the FPGA
as on the DLA-16 Plus, but that is an inference, not a fact, until it is measured.

## USB

| Fact | Source |
|---|---|
| USB ID `1a86:5537`. `0x1a86` is WCH (QinHeng); the ID is shared with other WCH-based devices, so the device has to be identified by a request, not by the ID | written, observed |
| Enumerates as `WCH USB3.0 DEVICE`, USB 3 SuperSpeed; with a poor cable it fell back to USB 2 and came back to USB 3 with another | observed |
| The USB serial is `0123456789`, a placeholder, not unique per device | observed, firmware |
| The firmware's descriptors agree: `1a86:5537`, one vendor interface, 14 bulk endpoints, 1,024-byte packets on USB 3 and 512 on USB 2, manufacturer `WCH`, product `WCH USB3.0 DEVICE`/`WCH USB2.0 DEVICE`, serial `0123456789` | firmware |
| The open firmware project gives each analyser a serial from the CH569's unique ID, so the vendor's shared `0123456789` is a firmware choice, not a hardware limit | written |
| The connected DLA-32 Plus on 2026-12-06: 32 channels, USB 3 at 5 Gbit/s, serial `0123456789`, port `2`; the driver id was `usb/2` | observed |
| On macOS the device enumerates unconfigured and needs `SET_CONFIGURATION(1)`; on Windows the bound driver configures it | observed |
| Configuration 1 has one vendor-specific interface with 14 bulk endpoints in seven pairs, IN `0x81` to `0x87` and OUT `0x01` to `0x07`; max packet 1024 on USB 3, 512 on USB 2 | observed |
| Of those, three are known to be used: commands out on `0x02`, sample data in on `0x81`, MCU replies in on `0x82` | observed |
| The vendor's Windows installer binds WCH's `CH375_A64` driver ("USB CH372/CH375") | observed |

## Two parts answer on the wire

The traffic shows two kinds of packet, which the vendor app's own log calls MCU and FPGA:

| Fact | Source |
|---|---|
| **MCU packets**: 512 bytes, `0a <cmd> 00 00`, written to `0x02`, answered on `0x82`. Used for identification (`0x0b`, `0x81`, `0x10`) and for `0x87`, a status-light command ([mcu-firmware.md](mcu-firmware.md)) | observed, firmware |
| **FPGA frames**: 8 zero bytes, a start marker, command, size, body, end marker and CRC, written to `0x02` in zero-padded 2048-byte writes; the sample data comes back on `0x81`. Setup, trigger, channels (which starts a capture), stop and PWM are such frames | observed |
| The `0x10` reply contains ASCII `DL32`, and bytes `01 03 20` on USB 3 and `01 02 20` on USB 2 (the middle byte is the USB generation, not part of a version); the application also carries `DL16`, expected on a DLA-16 Plus but not measured | observed, firmware |
| The application is 32-bit RISC-V code built with xPack GNU RISC-V Embedded GCC 8.2.0; the MCU is the WCH CH569 | firmware, written |
| The FPGA is a **Pango PGL22G in the MBG324 package** (open firmware project); the vendor bitstream's device ID `0x0303899` is shared by the PGL22G and PGL22GS, and the image is built for the 8-bit slave-parallel configuration bus (`AA 08` after `0xFF` padding) | firmware, written |
| The FPGA sends samples to the MCU over **HSPI**; the MCU exposes USB. The FPGA also drives the four outputs, the input threshold and the RGB LED (open firmware project) | written |
| The application carries both `DL32` and `DL16`; the reply on a DLA-32 Plus contains `DL32` | firmware, observed |
| The application's rate table lists the same fifteen rates and indices as the driver (1 MS/s to 1 GS/s at indices 0-14) | firmware |
| The MCU firmware version is bytes 4 and 5 of the `0x81` reply: `01 01`, version 1.1, the same on USB 2 and USB 3 (2026-12-09) | observed |
| Over USB 2 the analyser enumerates as `WCH USB2.0 DEVICE` without a serial string, so Windows treats it as another device than the USB 3 one and binds a driver to it separately (2026-12-09) | observed |
| The vendor app logs "MCU level 1, version 11, deviceVersion 1, FPGA version 100" at start-up. "version 11" fits the `01 01` of the `0x81` reply; where the others come from is not worked out | observed |

## Capture hardware, as it behaves

| Fact | Source |
|---|---|
| 32 input channels on the DLA-32 Plus, 16 on the DLA-16 Plus | written, observed, firmware |
| Sample rates from 1 MS/s to 1 GS/s, chosen by an index; on the DLA-32 Plus Buffer captures are capped at 500 MS/s with 9 to 16 channels and 250 MS/s with 17 to 32, and on the DLA-16 Plus at 500 MS/s with all 16 | observed, firmware |
| Capture memory of 2^32 bits (4 Gbit) on both models: the board's **512 MB DDR3**, run at 100 MHz by the FPGA (open firmware project). 32 channels × 2^27 samples fill it exactly on the DLA-32 Plus; the DLA-16 Plus's 16 slots should give 2^28 (not measured) | observed, written, firmware |
| One input threshold shared by all channels, settable from -5.00 V to +5.00 V in hundredths of a volt | written, observed |
| A threshold change applies 1024 samples into the capture; the first 1024 samples use the previous one (2026-12-06) | observed |
| The DLA-32 Plus has a hardware trigger with 16 levels evaluated in order, conditions per channel on all 32 channels; the DLA-16 Plus has one level (versatile triggering), with the same kinds of conditions, not yet measured on a DLA-16 | written, observed, firmware |
| Streaming sustains 250 MB/s over USB 3; settings above that lose data without any sign in the data | observed |
| After a Buffer capture the device sends about 4 MiB more a little later, and ignores a new setup for roughly 150 ms after that; why is unknown | observed |
| A setup sent while the device is still busy with the frames of opening (a stop and the PWM-off frames) or of an output change is ignored, and the next capture runs with the settings from before; a wait of 0.3-0.5 s is enough (2026-12-06) | observed |
| A stopped Stream keeps sending for a while; a capture started immediately after one read the old stream's tail (2026-12-06) | observed |

## Outputs

| Fact | Source |
|---|---|
| Four PWM outputs, PWM0 to PWM3, 3.3 V | written, observed |
| 1 Hz to 20 MHz (measured from 5 Hz to 20 MHz); duty 0 to 100 %, where 0 holds low and 100 holds high | written, observed |
| The four outputs run phase-aligned | observed |
| A capture setup restarts the outputs' phase: an instant 2.5 s capture of a 1 Hz output has its first high phase 2.9 ms short, the same phase in every capture (2026-12-06) | observed |
| A setting of 3.333333 MHz comes out as a 300 ns period; 20 MHz comes out exactly. The clock the outputs are derived from is not known | observed |

## Not yet known

Everything a firmware or FPGA design needs first:

- **The parts.** The MCU is a WCH CH569 (firmware: 32-bit RISC-V code; public reports name the
  part). The FPGA is a **Pango PGL22G in MBG324** (open firmware project; the vendor bitstream's
  IDCODE is shared with the PGL22GS). The sample buffer is **512 MB DDR3 at 100 MHz** (open
  firmware project); the memory is a Micron part with the package code `D9SHD` on both boards
  (photos). Its full name is **Micron MT41K256M16TW-107:P** (the maintainer's report,
  2026-12-10). By Micron's part numbering that is a DDR3L memory (1.35 V, also usable at 1.5 V)
  of 256 M words of 16 bits, so 4 Gbit or 512 MB, in the 96-ball package, of the speed grade
  DDR3-1866 (1.07 ns clock period), without a temperature mark, so the commercial range (case
  0 °C to +95 °C). From Micron's data sheet addendum for the part ("4Gb: x4, x8, x16 DDR3L
  SDRAM Addendum", Rev. A 02/16, three pages, read 2026-12-10): the supply is 1.35 V nominal,
  allowed from 1.283 V to 1.45 V, and 1.5 V ±0.075 V is permitted as well; at 1866 MT/s the
  part is rated 13-13-13 (tRCD, tRP, CL; 13.91 ns each), and it also runs as DDR3-1600 (1.25 ns
  clock period) at 11-11-11 (13.75 ns each). It has 8 banks (`BA[2:0]`), 32K rows (`A[14:0]`)
  and 1K columns (`A[9:0]`), and wants 8192 refresh cycles in 64 ms up to +85 °C, in 32 ms
  above. **At 100 MHz the memory can only run with its DLL switched off**, by the full data
  sheet ("4Gb: x4, x8, x16 DDR3L SDRAM", Rev. P 5/17, the sections on the DLL disable mode and
  the timing tables, read 2026-12-10): with the DLL on, the clock period may be 3.3 ns at most
  (303 MHz at least); with it off, 8 ns to 7800 ns (125 MHz at most), and 3900 ns at most above
  +85 °C. With the DLL off the only latencies are CL = 6 and CWL = 6, read data starts one
  clock earlier (AL + CL - 1 after the command) and is no longer aligned with the clock: the
  strobe follows the clock by 1 ns to 10 ns (tDQSCK), which can be more than a clock period, so
  the controller has to capture read data by the strobe or by a calibrated delay. On-die
  termination must stay off, the write recovery time is the greater of 5 clocks and 15 ns, and
  Micron neither tests nor warrants the normal timings in this mode. The DLL bit is `MR1[0]`.
  On whether a design may start the memory at 100 MHz with the DLL off from the first mode
  register write, the data sheet says two things: its section on the DLL disable mode says the
  bit can be switched during initialization or later, and its section on the mode register
  says the DLL has to be on during power-up initialization; a change of clock rate between
  the two modes later on has to be made in self refresh. A summary of a search that the
  maintainer passed on (2026-12-10, not read here) reports the first wording in ISSI's data
  sheet too, the second in Winbond's, and Microchip's DDR controller documentation describing
  a start with the DLL off as a supported setting. So it is likely allowed and not settled;
  what the open project's design does at start has not been looked up. Which of the two
  supply voltages the board gives the memory has not been measured. The input and threshold circuit
  and the power supplies are not identified. U38 is a Puya PY25Q128HA, a 128 Mbit SPI flash, on
  the DLA-16 Plus board (photo); it holds the FPGA image from its first byte (measured on a
  DLA-32 Plus through our bootloader, [FIRMWARE.md](FIRMWARE.md#the-fpga-image)).
  The open project documents the DLA-16 Plus's board. The DLA-32 Plus's memory carries the same
  package code (own photo), its FPGA the same marking (read on the board) and its bitstream the
  same FPGA IDCODE; the marking of its flash has not been read.
- **The board.** The pinout of the FPGA is in [pinout.md](pinout.md): the DLA-16 Plus's from the
  open firmware project, the DLA-32 Plus's 32 inputs measured over JTAG, and its other pins,
  to the MCU and the memory among them, taken to be the DLA-16 Plus's without a test of each.
  Not known: what the driven pins A7, P8 and U4 are for; the input protection and level
  circuit; how the threshold voltage is generated; the power supplies.
- **Debug and programming access.** The MCU has a serial console that prints `BootLoader Init...
  Jump To User Code!` (hearsay); the header P5 is labelled for it, and P1 is the JTAG header
  ([The board](#the-board)). Which CH569 pins P5 goes to, its baud rate, and where the CH569's
  debug pins can be reached are not known. What the CH569's own factory bootloader and
  configuration allow is in
  [bootloader-research.md](../../../firmware/bootloader-research.md). The open firmware project installs its own
  bootloader by bridging **SW4** and entering WCH's chip bootloader
  `4348:55e0`; this **replaces the FNIRSI bootloader permanently**. The maintainer installed
  Logica's own bootloader on a DLA-32 Plus the same way on 2026-12-09. On that board SW4 is
  the chip's download pin **PA13**, not the default PA5 (HD0), which something on the board
  holds low at power-on
  ([firmware/bootloader/README.md](../../../firmware/bootloader/README.md#on-a-device)). WCH-LinkE can use the CH569's
  2-wire debug interface once WCHISPTool enables it (SWDIO PA11, SWCLK PA10), but the board header
  and read protection are not documented. **WCHISPTool cannot read the user code**, and the open
  project reports that the FNIRSI bootloader cannot be read out at all; the SPI flash and a
  possible debug read are the dump routes. See [DUMPING.md](DUMPING.md). Do not try a bootloader
  install on a device you cannot afford to lose.
- **How the vendor firmware starts the hardware**: the application switches the FPGA's supply on,
  and the FPGA then loads its design from the SPI flash by itself in about 1.85 s (measured
  2026-12-13, [bench/nucleo.md](../bench/nucleo.md)). In our bootloader the FPGA has no supply.
  What the application does after that, the register values and the clock setup, is not known.
- **Firmware updates**: the vendor app writes the package described in
  [FIRMWARE.md](FIRMWARE.md). FNIRSI's bootloader takes the command sequence the open project
  documents (our own test, 2026-12-09); what it checks is not known. An analyser with Logica's
  own bootloader is updated from the same package by the app (ADR 0016).
  The package does not contain the bootloader below the application. The open firmware project
  can put FNIRSI firmware back after installing its own bootloader, but cannot restore the FNIRSI
  bootloader.
- **The DLA-16 Plus**: the MCU application is the same; only the FPGA image differs (V2.0 for 16
  channels, V1.0.4 for 32). It has 16 channels and only the versatile trigger; advanced triggering
  is a DLA-32 Plus feature. Its `0x10` reply is expected to be `DL16` from the application's
  model table, but that has not been measured. The open firmware project is for the DLA-16 Plus
  and implements **Stream only**; that is its own limit, not evidence that the vendor DLA-16
  hardware lacks Buffer.
- The connector pinout and the electrical limits of the inputs and outputs, beyond what the
  product description says. Check the vendor's documentation before wiring anything.

The protocol-level unknowns (the start-up `0x17 14`, the trigger's continuous flag, the Loop
and Roll methods, USB 2 streaming) are listed in [PROTOCOL.md](PROTOCOL.md#unknown).

## Adding to this note

Facts found by opening the device, reading part markings, tracing the board, measuring, or by
studying a dump of one's own device locally go here, in your own words, each with how it was
found. Firmware facts go to [FIRMWARE.md](FIRMWARE.md); how to take a dump is in
[DUMPING.md](DUMPING.md). Dumps, disassembly and vendor binaries never go into the repository
([clean-room rule](../../../docs/development/clean-room.md#firmware-and-gateware)).
