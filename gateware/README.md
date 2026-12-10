# Gateware

**Reserved. Nothing is here yet.**

This folder is the planned home of Logica's own FPGA design for the FNIRSI DLA-16/32 Plus:
sampling, the capture memory, the trigger, the PWM outputs and the link to the MCU. The bootloader
and MCU firmware go in [`firmware/`](../firmware/README.md). Both live in the same repository as
the host software and are released with it (ADR 0012).

## Status

- No code, no hardware description language or toolchain chosen, no layout decided.
- The part is a **Pango PGL22G in the MBG324 package** (the open firmware project names it; the
  vendor bitstream's device ID `0x0303899` is shared with the PGL22GS), built for the 8-bit
  slave-parallel configuration interface (`AA 08` after `0xFF` padding). The two models use
  different images ([devices/fnirsi-dla/docs/FIRMWARE.md](../devices/fnirsi-dla/docs/FIRMWARE.md)).
- The board has **512 MB DDR3 at 100 MHz** for the sample buffer, and the FPGA sends samples to
  the MCU over **HSPI**; it also drives the four outputs, the input threshold and the RGB LED
  (open firmware project). The DDR3 part, the FPGA pinout, the clocking and the configuration
  memory are not yet known
  ([devices/fnirsi-dla/docs/hardware.md](../devices/fnirsi-dla/docs/hardware.md)). The pinout
  comes first, and it decides whether an open toolchain can be used at all.
- The open project builds its DLA-16 design with **Pango Design Suite 2022.2-SP3**. That is a
  candidate toolchain, not a decision. The maintainer has that version since 2026-12-10 and
  reports that it offers the PGL22G in MBG324; nothing has been built with it yet. Its RTL (MIT) was read on 2026-12-07 at the maintainer's
  request, as a source of facts about how the board is driven, not to copy: our gateware remains our
  own code written new. The vendor FPGA bitstream is a Pango Logos image and cannot be turned back
  into a design; what is known of the vendor's FPGA, seen from outside, and the open project's design
  for the same board are written up in
  [devices/fnirsi-dla/docs/fpga-design.md](../devices/fnirsi-dla/docs/fpga-design.md).
- What the vendor's design does, as seen from outside (rates, memory, trigger, data layout), is in
  [devices/fnirsi-dla/docs/PROTOCOL.md](../devices/fnirsi-dla/docs/PROTOCOL.md).

## The rule

- Everything committed here is our own design under Apache-2.0, written new.
- Reading out and studying the vendor bitstream of a device one owns, locally, is allowed as a
  source of facts. Bitstreams, dumps and anything derived from them by a tool are never committed,
  attached to issues or pull requests, or redistributed.
- Each part gets a `PROVENANCE.md` that records what was looked at and how.
- Vendor IP cores and generated files whose licence does not allow redistribution are not
  committed either; the build fetches or generates them.

The full rule, and the note that it is the maintainer's decision without legal review, is in
[docs/development/clean-room.md](../docs/development/clean-room.md#firmware-and-gateware) and
ADR 0009.
