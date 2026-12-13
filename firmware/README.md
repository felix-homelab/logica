# Firmware

**Nothing here is for installing without knowing the risk. There is an experimental bootloader,
released as an image of its own, and the skeleton of a firmware that cannot capture and has
not run on a device.**

This folder is the planned home of Logica's own bootloader and MCU firmware for the FNIRSI
DLA-16/32 Plus; the FPGA design goes in [`gateware/`](../gateware/README.md). Both live in the same
repository as the host software so that the two ends of the USB protocol are changed and released
together (ADR 0012): the wire format is one crate, `devices/fnirsi-dla/protocol`, meant to be used
by the firmware and the host driver alike.

## Status

- **The goal** (the maintainer's decision, 2026-12-10) is our own MCU firmware together with
  our own FPGA design, to get out of the analyser what its hardware can do. Most of its limits
  today sit in FNIRSI's FPGA design and cannot be lifted from the MCU or the computer: gaps in a
  stream that nothing reveals, a trigger that lands some samples off, a threshold that applies
  late, rate limits with many channels ([PROTOCOL.md](../devices/fnirsi-dla/docs/PROTOCOL.md)).
  An MCU firmware of ours for FNIRSI's FPGA design is not a goal.
- **The order of work:** find the FPGA pins of the DLA-32 Plus over JTAG (done for the 32
  inputs on 2026-12-11, [bench/nucleo.md](../devices/fnirsi-dla/bench/nucleo.md)); an MCU
  firmware skeleton (USB 3,
  identity, the way into the bootloader, the link to the FPGA); a first FPGA design (clock,
  light, the link to the MCU); then Stream, the trigger, the outputs, and the DDR3 buffer last.
- [`bootloader/`](bootloader/README.md) is a bootloader in Rust for the 4 KiB the board leaves
  for one, built after [bootloader/DESIGN.md](bootloader/DESIGN.md). It checks the application
  against a commit record at every start, takes plain flash commands over USB 2 for the code
  flash and the FPGA image flash, and can replace itself, in 4,072 bytes. It runs on one
  DLA-32 Plus since 2026-12-09, where the maintainer installed it and FNIRSI's firmware was
  put back through it. Installing it erases FNIRSI's bootloader for good, and Logica does not
  offer to. What has not run on a device is in its README.
- The bootloader is released apart from Logica, with a version of its own (ADR 0017): the
  first is **0.1.0**, the image that runs on that DLA-32 Plus, in the GitHub release "DLA
  bootloader 0.1.0" ([its changelog](bootloader/CHANGELOG.md)). It stays experimental.
- [`application/`](application/README.md) is the skeleton of the MCU firmware (2026-12-13):
  it starts under our bootloader, answers on USB 2, says its version and the analyser's
  model, and goes back to the bootloader when asked. It builds and its logic is tested on
  the computer; **it has not run on a device**. USB 3 and the link to the FPGA are not in it,
  so it cannot capture.
- **USB 3 is written by us, in Rust** (the maintainer's decision, 2026-12-13). The open
  project gets it from the HydraUSB3 library (`wch-ch56x-lib`); ours does not use that
  library. What the chip's USB 3 block needs from a device stack is not written down yet.
- **The firmware is to load an FPGA image over USB without writing the flash** (the
  maintainer's decision, 2026-12-13), so that trying a design does not need the case open
  for JTAG. Whether the board lets the MCU do that is not known; see "What will be asked of
  it".
- What a bootloader of ours could do, what the chip and the board allow and what has to be
  measured first is in [bootloader-research.md](bootloader-research.md) (2026-12-09).
- The MCU is a WCH CH569 (the vendor application is 32-bit RISC-V code; public reports name the
  part), and the vendor package, its bootloader boundary and the update risks are in
  [devices/fnirsi-dla/docs/FIRMWARE.md](../devices/fnirsi-dla/docs/FIRMWARE.md). Through our
  bootloader FNIRSI's firmware has been put on the board and started again; a firmware of ours
  has not been tried on it.
- Logica does not install the bootloader. It updates only an analyser that already waits in it,
  when the person asks for it in the app (ADR 0016).

## The rule

- Everything committed here is our own code under Apache-2.0, written new.
- Reading out and studying the vendor firmware of a device one owns, locally, is allowed as a
  source of facts. Dumps, disassembly and vendor binaries are never committed, attached to issues
  or pull requests, or redistributed. The vendor firmware is never patched and shipped.
- Each part gets a `PROVENANCE.md` that records what was looked at and how.

The full rule, and the note that it is the maintainer's decision without legal review, is in
[docs/development/clean-room.md](../docs/development/clean-room.md#firmware-and-gateware) and
ADR 0009.

## What will be asked of it

- A device can always be brought back: nothing is released that can leave an analyser unusable
  without a documented way to recover it.
- Flashing is an action of the person, started and confirmed by them in the app. It is never
  available to an agent through MCP, like hardware outputs.
- The host software says which firmware it finds and keeps working with the vendor's firmware.
- An FPGA design can be tried without writing it to the flash: our firmware is to take an
  image over USB and load that, so that U38 keeps a known good image and switching the
  analyser off and on brings it back, with the case closed. This is decided, not designed,
  and **it is not known whether the board allows it**, because it is not established who
  loads the FPGA at power-up (2026-12-13):
  - For the MCU: FNIRSI's image is marked for an 8-bit configuration bus, and Pango's guide
    (UG020005, 2.6, "Slave Parallel") draws just this arrangement, a host that reads an SPI
    flash and feeds the FPGA over `D[7:0]`, `CFG_CLK`, `CS_N` and `RWSEL`. U38 is on the
    MCU's SPI pins.
  - For the FPGA itself: the open project says the FPGA loads its image only at power-up,
    its application reads U38 nowhere, and our bootloader has no code that loads the FPGA,
    yet FNIRSI's firmware captures under it.

  If the MCU reaches the FPGA's configuration pins, the firmware can load any image. If the
  FPGA loads itself from U38, the MCU has no way in but the flash, and what is left is a
  second image higher up in U38 beside the known good one (the guide's "Multi-boot", 3.9),
  which writes the flash. What settles it: the levels of the FPGA's `MODE[2:0]` pins, and
  which balls of the MBG324 package carry `MODE`, `CFG_CLK`, `CS_N`, `RWSEL` and `D[7:0]`,
  set against [pinout.md](../devices/fnirsi-dla/docs/pinout.md). Until then it is done
  over the JTAG port from the bench
  ([bench/nucleo.md](../devices/fnirsi-dla/bench/nucleo.md)).
