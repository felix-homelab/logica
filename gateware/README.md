# Gateware

**Reserved. Nothing is here yet.**

This folder is the planned home of Logica's own FPGA design for the FNIRSI DLA-32 Plus: sampling,
the capture memory, the trigger, the PWM outputs and the link to the MCU. The bootloader and MCU
firmware go in [`firmware/`](../firmware/README.md). Both live in the same repository as the host
software and are released with it (ADR 0012).

## Status

- No code, no hardware description language or toolchain chosen, no layout decided.
- Which FPGA is on the board, its pinout, its clocking and how it is configured are not yet known
  ([devices/fnirsi-dla/docs/hardware.md](../devices/fnirsi-dla/docs/hardware.md)). That comes
  first, and it decides whether an open toolchain can be used at all.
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
