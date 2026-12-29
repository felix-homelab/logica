# Changelog of the DLA firmware package

What changes in the firmware package for the FNIRSI DLA-32 Plus, the MCU firmware and the FPGA
design, for the people who put it on an analyser. It has a version of its own (ADR 0022) and is
released apart from Logica; how is in [RELEASING.md](../../RELEASING.md#dla-firmware-releases). The
format follows [Keep a Changelog 1.1.0](https://keepachangelog.com/en/1.1.0/).

The firmware is experimental and has run on one analyser only.

## [Unreleased]

### Added

- On an analyser that is neither a DLA-32 Plus nor a DLA-16 Plus the firmware switches nothing on.
  It still answers over USB, and Logica says why it cannot capture. (#455)

### Fixed

- Inputs no longer stay HIGH when a signal begins after the analyser was plugged in. To free them, the
  firmware restarts the FPGA once after plugging in, so the analyser is ready about 2 seconds later
  than before. Known gap: an input whose wire is HIGH during this restart and is then taken off
  without going LOW can still stay HIGH; plugging the analyser in again with
  the wire LOW or open frees it. (#458)

## [0.1.0] - 2026-12-28

### Added

- The first release: Logica's own firmware and FPGA design for the DLA-32 Plus. A capture is sent
  to the computer while it runs: 1 and 2 channels at 1 GS/s, 4 at 500 MS/s, 8 at 250 MS/s, 16 at
  125 MS/s and 32 at 50 MS/s, and lower rates. It starts by itself when the analyser is plugged
  in. It captures on USB 3 only, has no Buffer mode, and its threshold is set for 3.3 V logic.
  (#436)

[Unreleased]: https://github.com/felix-homelab/logica/commits/main/firmware/application
[0.1.0]: https://github.com/felix-homelab/logica/releases/tag/dla-firmware-v0.1.0
