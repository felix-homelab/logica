# Firmware

**Nothing here is for installing. There is one size trial, and no firmware.**

This folder is the planned home of Logica's own bootloader and MCU firmware for the FNIRSI
DLA-16/32 Plus; the FPGA design goes in [`gateware/`](../gateware/README.md). Both live in the same
repository as the host software so that the two ends of the USB protocol are changed and released
together (ADR 0012): the wire format is one crate, `devices/fnirsi-dla/protocol`, meant to be used
by the firmware and the host driver alike.

## Status

- [`bootloader/`](bootloader/README.md) is a bootloader in Rust for the 4 KiB the board leaves
  for one, being built step by step after [bootloader/DESIGN.md](bootloader/DESIGN.md). Today
  it checks the application against a commit record at every start and takes plain flash
  commands over USB 2, in 3,620 bytes; the FPGA image update is not in it yet. It is tested on
  the computer against a simulated flash with the power cut at every write and **has never run
  on a device**. Installing it on an analyser is not decided.
- There is no MCU firmware.
- What a bootloader of ours could do, what the chip and the board allow and what has to be
  measured first is in [bootloader-research.md](bootloader-research.md) (2026-12-09).
- The MCU is a WCH CH569 (the vendor application is 32-bit RISC-V code; public reports name the
  part), and the vendor package, its bootloader boundary and the update risks are in
  [devices/fnirsi-dla/docs/FIRMWARE.md](../devices/fnirsi-dla/docs/FIRMWARE.md). Whether other
  firmware can be put on the board and taken off again safely is still unknown. That comes first.
- Logica does not change what is on your analyser.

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
- An FPGA design can be tried without writing it to the flash. The MCU is what loads the FPGA
  at power-up, from the flash U38; our firmware is to take an image over USB as well and load
  that instead, so that U38 keeps a known good image and switching the analyser off and on
  brings it back, with the case closed. This is planned, not designed: how the MCU loads the
  FPGA (the pins, the order, the timing) is not written down yet
  ([hardware.md](../devices/fnirsi-dla/docs/hardware.md#not-yet-known)). Until our firmware
  exists, the same is done over the JTAG port from the bench
  ([bench/nucleo.md](../devices/fnirsi-dla/bench/nucleo.md)).
