# Firmware

**Installing what is here cannot be fully undone: the bootloader erases FNIRSI's for good. The
bootloader and the firmware package have releases of their own, for the DLA-16 Plus and the
DLA-32 Plus; [the page for owners](../docs/user/dla-firmware.md) says what was tried on which.**

This folder holds Logica's own bootloader and MCU firmware for the FNIRSI
DLA-16/32 Plus; the FPGA design is in [`gateware/`](../gateware/README.md). Both live in the same
repository as the host software so that the two ends of the USB protocol are changed
together (ADR 0012; the firmware and the bootloader have versions of their own, ADR 0017
and 0022): the wire format is one crate, `devices/fnirsi-dla/protocol`, meant to be used
by the firmware and the host driver alike.

## Status

- **The goal** (the maintainer's decision, 2026-12-10) is our own MCU firmware together with
  our own FPGA design, to get out of the analyser what its hardware can do. Most of its limits
  today sit in FNIRSI's FPGA design and cannot be lifted from the MCU or the computer: gaps in a
  stream that nothing reveals, a trigger that lands some samples off, a threshold that applies
  late, rate limits with many channels ([PROTOCOL.md](../devices/fnirsi-dla/docs/PROTOCOL.md)).
  An MCU firmware of ours for FNIRSI's FPGA design is not a goal.
- **The order of work**, as planned at the start (where it stands is in
  [progress.md](../docs/progress.md)): find the FPGA pins of the DLA-32 Plus over JTAG (done for the 32
  inputs on 2026-12-11, [bench/nucleo.md](../devices/fnirsi-dla/bench/nucleo.md)); an MCU
  firmware skeleton (USB 3,
  identity, the way into the bootloader, the link to the FPGA); a first FPGA design (clock,
  light, the link to the MCU); then Stream, the trigger, the outputs, and the DDR3 buffer last.
- [`bootloader/`](bootloader/README.md) is a bootloader in Rust for the 4 KiB the board leaves
  for one, built after [bootloader/DESIGN.md](bootloader/DESIGN.md). It checks the application
  against a commit record at every start, takes plain flash commands over USB 2 for the code
  flash and the FPGA image flash, and can replace itself, in 4,092 bytes. It runs on one
  DLA-32 Plus since 2026-12-09, where the maintainer installed it and FNIRSI's firmware was
  put back through it. Installing it erases FNIRSI's bootloader for good, and Logica does not
  offer to. What has not run on a device is in its README.
- The bootloader is released apart from Logica, with a version of its own (ADR 0017): the
  newest is **0.1.1**, the image that runs on that DLA-32 Plus since 2026-12-26, in the GitHub
  release "DLA bootloader 0.1.1" ([its changelog](bootloader/CHANGELOG.md)). 0.1.0 cannot write the
  FPGA's flash.
- [`application/`](application/README.md) is the MCU firmware: it starts under our bootloader,
  answers on USB 2 and USB 3, switches the FPGA's supply, loads an FPGA design over USB without
  a flash write, receives the design's blocks over the link and passes them on over USB 3, and
  goes back to the bootloader when asked. Its logic is tested on the computer, and **it runs on
  one DLA-32 Plus since 2026-12-14** ([what that showed](application/README.md#on-a-device)). It
  captures there with our capture design, which it starts from the analyser's flash; the two are
  released together as DLA firmware, the newest being 0.1.1 ([changelog](application/CHANGELOG.md);
  [what ran with 0.1.0](application/README.md#the-package-of-010-on-a-device)).
- **USB 3 is written by us, in Rust** (the maintainer's decision, 2026-12-13). The open
  project gets it from the HydraUSB3 library (`wch-ch56x-lib`); ours does not use that
  library. It runs on a device since 2026-12-14
  ([what was measured](application/README.md#the-usb-3-link-2026-12-14)).
- **The firmware loads an FPGA image over USB without writing the flash** (the maintainer's
  decision, 2026-12-13; done on a device since 2026-12-14), so that trying a design does not
  need the case open for JTAG. The board has no ready way for it, as the FPGA fetches its image
  from the flash itself; how it is done is in "What will be asked of it".
- What a bootloader of ours could do, what the chip and the board allow and what has to be
  measured first is in [bootloader-research.md](bootloader-research.md) (2026-12-09).
- What a USB 3 device stack of our own needs from the CH569 is in
  [usb3-research.md](usb3-research.md) (2026-12-14): WCH does not document the block, so the
  register facts come from Apache-2.0 and MIT example code, which the maintainer allowed as
  a source of facts that day. It also has what was read on a device since.
- What the link to the FPGA needs is in [hspi-research.md](hspi-research.md) (2026-12-15):
  the CH569's HSPI block is documented by WCH, and the note has the signals and their pins,
  the frame with its header and CRC, the handshake, the registers and what firmware does to
  receive and to send. The board wires the FPGA to exactly the block's pins. Receiving is
  tried on a device: the block takes frames from our designs at 25, 60 and 120 MHz
  (2026-12-15 and 2026-12-18; [application/README.md](application/README.md#the-link-to-the-fpga-2026-12-15)).
  Sending to the FPGA works too: 6,000 frames came back right (2026-12-16,
  [gateware/hear](../gateware/hear/README.md)).
- The MCU is a WCH CH569 (the vendor application is 32-bit RISC-V code; public reports name the
  part), and the vendor package, its bootloader boundary and the update risks are in
  [devices/fnirsi-dla/docs/FIRMWARE.md](../devices/fnirsi-dla/docs/FIRMWARE.md). Through our
  bootloader FNIRSI's firmware has been put on the board and started again, and ours runs on it.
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
  It lists an analyser that runs our firmware and can send it back into the bootloader. On
  USB 3, with a capture design of ours in the FPGA, it captures in Stream through the driver
  (`devices/fnirsi-dla/driver/src/capture.rs`); on USB 2 it says why it cannot.
- An FPGA design can be tried without writing it to the flash: our firmware is to take an
  image over USB and get it into the FPGA, so that U38 keeps a known good image and
  switching the analyser off and on brings it back, with the case closed. **It does so since
  2026-12-14** (the last point below), though the board has no ready way for it. Measured on 2026-12-13
  ([bench/nucleo.md](../devices/fnirsi-dla/bench/nucleo.md#who-loads-the-fpga-2026-12-13)):
  the FPGA has no power until the firmware switches it on, and then fetches its image from
  U38 itself, one bit at a time, in about 1.85 s. The MCU feeds it nothing. (An earlier
  version of this note said the MCU loads the FPGA.) What follows from that:
  - **The firmware decides when the FPGA loads**, by switching its supply. A new image in
    U38 needs no unplugging.
  - **Ways to give it an image that is not the one in U38**, as listed
    before any was tried: the MCU answers on the flash's bus in the flash's place, if its pins sit on
    the same lines and the flash can be kept quiet; four spare MCU pins wired to the JTAG
    header once, inside the case; or a second image higher up in U38 beside the known good
    one (Pango's "Multi-boot", UG020005, 3.9), which writes the flash but leaves the good
    image alone.

  - **The first of them was tried on 2026-12-14 as far as listening goes, and nothing speaks
    against it** ([what was measured](application/README.md#the-bus-between-the-fpga-and-its-flash-2026-12-14)):
    the MCU's pins PA12 to PA15 are on the flash's bus, the FPGA reads its image in one fast
    read from address 0 at 3.2 MHz, the flash goes deaf after its deep power-down command and
    comes back after the release, and an FPGA that gets no image keeps asking without a
    pause.
  - **And it works, the same day**
    ([what was measured](application/README.md#loading-an-image-over-usb-2026-12-14)): the
    firmware sends the flash to sleep, answers the FPGA as an SPI slave and passes on the
    image as it arrives over USB 2, 400,000 bytes a second for 1.9 s. Our blink design was
    loaded that way, with the case closed and the flash untouched; a restart of the firmware
    or unplugging brings FNIRSI's design back (the light and the unplugging were checked by
    the maintainer). It is a bench command (`dla_fw load`), not
    yet something the app offers.

  The JTAG port stays the way to read what the FPGA says about itself, with a firmware
  running that switches the FPGA's supply on, since the FPGA has no power in the bootloader.
