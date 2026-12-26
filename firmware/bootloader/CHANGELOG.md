# Changelog of the bootloader

What changes in the bootloader for the CH569 of the FNIRSI DLA-16/32 Plus, for the people who
put it on an analyser. It has a version of its own (ADR 0017) and is released apart from
Logica; how is in [RELEASING.md](../../RELEASING.md#bootloader-releases). The format follows
[Keep a Changelog 1.1.0](https://keepachangelog.com/en/1.1.0/).

The bootloader is experimental, and installing it erases FNIRSI's bootloader for good
([README](README.md)).

## [Unreleased]

## [0.1.1] - 2026-12-26

The image that runs on one DLA-32 Plus since 2026-12-26 (4,092 bytes, CRC-32 `a2777cf7`). There it
wrote whole FPGA images into U38, and a hung firmware came back into it by the watchdog.

### Fixed

- Writes the flash with the FPGA image (U38). 0.1.0 cannot: it raised the flash's select line for
  too short a time between two commands, so the flash missed the erase or program after the write
  enable. A write of U38 with 0.1.0 is refused and changes nothing. Seen on a DLA-32 Plus on
  2026-12-26 (#240).

## [0.1.0] - 2026-12-13

The first release: the image that runs on one DLA-32 Plus since 2026-12-09 (4,072 bytes,
CRC-32 `709548a2`).

### Added

- Starts the application only if it is the one that was committed: a commit record holds its
  length and CRC-32, and the bootloader checks the flash against it at every start. Otherwise
  it waits for the computer and says why. (#38)
- Runs FNIRSI's application unchanged, and answers the commands that application and its
  update expect (`0x81`, `0x89`, `0x90`). (#38)
- Plain flash commands over USB 2 for the code flash: erase a sector, program up to a page, the
  CRC-32 of a range, commit. Everything programmed is read back and compared. (#38)
- The same commands for U38, the flash with the FPGA image, and a record that says whether
  that image is whole. (#39)
- Replaces itself with a newer bootloader of ours (`0xC5`). (#39)
- Microsoft OS 2.0 descriptors. (#39)
- A fixed serial number, "1337", the same on every unit, so that Windows knows the analyser
  again on every USB port. (#40)

[Unreleased]: https://github.com/felix-homelab/logica/compare/dla-bootloader-v0.1.1...HEAD
[0.1.1]: https://github.com/felix-homelab/logica/releases/tag/dla-bootloader-v0.1.1
[0.1.0]: https://github.com/felix-homelab/logica/releases/tag/dla-bootloader-v0.1.0
