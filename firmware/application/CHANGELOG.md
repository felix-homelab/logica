# Changelog of the DLA firmware package

What changes in the firmware packages for the FNIRSI DLA-32 Plus and DLA-16 Plus, the MCU firmware
and the FPGA design, for the people who put them on an analyser. It has a version of its own (ADR 0022) and is
released apart from Logica; how is in [RELEASING.md](../../RELEASING.md#dla-firmware-releases). The
format follows [Keep a Changelog 1.1.0](https://keepachangelog.com/en/1.1.0/).

The firmware supports both models. It has run on one DLA-32 Plus and, as a trial build from before 0.1.0, on one DLA-16 Plus.

## [Unreleased]

## [0.1.1] - 2027-01-01

For the DLA-32 Plus and the DLA-16 Plus. The microcontroller's firmware changes; the FPGA design is
built from the same sources as that of 0.1.0. Install it like any update, with "Update firmware…". It
needs the same Logica and bootloader as 0.1.0. Changing an output during a capture needs Logica 0.5.0
or later.

Tried on one DLA-32 Plus on 2026-12-31 and 2027-01-01, with a trial firmware (0.0.208) of the same
code as this release, under another version number: 4 hours 22 minutes of captures with 157,405
output changes and 1.46 trillion edges compared, none wrong; triggers and the threshold; the cable
pulled during a capture; the start after plugging in; and an output changed from Logica's window.
Not tried: the DLA-16 Plus with this version, a Mac that goes to sleep during a capture, and a block
of samples really lost inside an analyser.

Known limit that stays: on a busy signal, an earlier match of the trigger can show before the trigger
mark when the trigger fires right after the start (#491).

### Added

- You can change the PWM outputs while a capture runs, with Logica 0.5.0 or later. With an older
  Logica, and with firmware 0.1.0, such a change is refused and you make it again after the capture.
  If a change does not reach the FPGA, the capture ends and every output goes off. (#473)

### Changed

- The DLA-16 Plus's files are named like the DLA-32 Plus's, without `experimental`, and the firmware
  is no longer called experimental. What was tried on that model has not changed: a trial build from
  before 0.1.0 ran on one, no release's package has. (#475)

### Fixed

- A trigger on a busy signal no longer shows an earlier match of its condition before the trigger
  mark. A trigger right after the capture starts now has fewer than 32 samples before it. Not yet
  checked on a device. (#498)
- During a capture the PWM outputs go off 5 seconds after the computer falls silent, as they do
  without one. With 0.1.0 it took about 7 seconds, for example after Logica had been killed.
  With a trial image on one DLA-32 Plus it took 5 seconds. (#473)
- A request that opens or sets up the analyser on USB 3 no longer can meet an answer that is not
  ready yet. Found in a review of the code; not seen on an analyser. (#486)
- Loading an FPGA design over USB for a trial ends with an error after 8 seconds when the FPGA does not
  read it, instead of never. (#486)
- When the firmware crashes, the reason and the place are kept for `dla_fw usb3 failure`. (#486)
- When a block of samples is lost on the way from the FPGA to the MCU, the capture ends at once
  and the analyser says why. Before, it stood still, and Logica said after 3 seconds that the capture
  design had stopped sending. What came before is kept. No analyser has lost a block yet, so this is
  tested on the computer only. (#487)
- A frame of samples that arrives while the MCU sends a setting can no longer make the FPGA read
  that setting as a start or a stop. It was never seen on a device. (#492)
- During a capture the PWM outputs go off 5 seconds after the computer stops talking to the analyser,
  as they do without a capture. With 0.1.0 it took about 7 seconds, for example after Logica had been
  closed by force. (#473)
- When a block of samples is damaged or lost between the FPGA and the microcontroller, the capture
  ends at once and what came before is kept. Logica 0.5.0 and later say why. Before, the capture
  stood still until Logica gave up after 3 seconds. (#487)
- Opening or setting up the analyser can no longer meet an answer that is not ready yet. Found in a
  review of the code; not seen on an analyser. (#486)
- Loading an FPGA design over USB for a trial ends with an error after 8 seconds when the FPGA does
  not read it, instead of never. (#486)
- When the firmware crashes, the reason and the place are kept, for a bug report. (#486)

## [0.1.0] - 2026-12-31

### Added

- The first release: Logica's own firmware and FPGA design for the DLA-32 Plus. A capture is sent
  to the computer while it runs: 1 and 2 channels at 1 GS/s, 4 at 500 MS/s, 8 at 250 MS/s, 16 at
  125 MS/s and 32 at 50 MS/s, and lower rates. It starts by itself when the analyser is plugged
  in. It captures on USB 3 only and has no Buffer mode. The threshold is 1.6 V on a
  DLA-32 Plus, right for 3.3 V logic, and Logica 0.3.1 and later can set another from -5.1 V to
  +5.1 V. On a DLA-16 Plus it is fixed at about 0.9 V. (#436)
- The same release holds a package for the DLA-16 Plus. Experimental: this package has never run on a
  DLA-16 Plus. A trial build from the same sources ran on one, with another bootloader, tested by
  its owner on 2026-12-29. It needs Logica 0.4.0 or later. (#454)
- On an analyser that is neither a DLA-32 Plus nor a DLA-16 Plus the firmware switches nothing on.
  It still answers over USB, and Logica says why it cannot capture. (#455)
- The FPGA design says which model it is made for. The firmware switches a design for the other model
  off instead of sending samples from the wrong inputs. (#456)
- After plugging in, the firmware restarts the FPGA once, so that the inputs see a signal that begins
  later. The analyser is ready about 4 seconds after plugging in. Known limit (#449): a wire
  above about 2 V while the analyser starts can leave its input stuck HIGH, also with 2.5 V logic. Do
  not count on it to clear by itself or with the first signal. Plug the analyser in again with that
  wire off or at 0 V. (#458)
- With many inputs switching at once and the threshold set close to the signal's low or high level,
  short extra pulses can appear. Set the threshold near the middle of the signal. (#465)
- An update that stops can be run again. With the cable pulled at the start and at about half of
  writing the FPGA image, the analyser waited in the bootloader and the same update went through. A
  power cut while the MCU firmware or the bootloader's record of it is written, or during a start, has
  not been tried. (#465)

[Unreleased]: https://github.com/felix-homelab/logica/compare/dla-firmware-v0.1.1...HEAD
[0.1.1]: https://github.com/felix-homelab/logica/compare/dla-firmware-v0.1.0...dla-firmware-v0.1.1
[0.1.0]: https://github.com/felix-homelab/logica/releases/tag/dla-firmware-v0.1.0
