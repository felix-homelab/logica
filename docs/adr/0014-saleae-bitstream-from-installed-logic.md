# ADR 0014: The Saleae bitstream and firmware are read from the installed Logic 2 at runtime

Status: accepted (December 2026; the owner's decision of 2026-12-05)

## Context

The Logic Pro 16 does not keep its FPGA bitstream in the device: the vendor software uploads it
on every connection (410 chunks of 1024 bytes, about 2.3 s), and on a cold power-up the FX3
enumerates as a Cypress bootloader and the app downloads its firmware first (about 15 ms). Both
images are Saleae's and may not be shipped in Logica (ADR 0009 and the clean-room rule).

We established that the bitstream and the firmware are embedded in the Logic 2 installation
itself (the app's own native library contains them), and a driver can drive the upload (see
devices/saleae-logic-pro16/docs/PROTOCOL.md).

## Decision

- A Logica driver may **read the bitstream and the FX3 firmware from the Logic 2 installation on
  the same machine at runtime**, from the copy the person has installed. The bytes are used only
  for the upload to the device.
- The bytes are **never** copied into this repository, into a release, or into any other
  distribution. Only the code that locates and reads them is ours.
- The driver **checks what it finds**: the app bundle's identifier and version, and the image's
  size and checksum, before uploading. If the installation is missing, incomplete or from an
  unknown version, it refuses capture and says what it looked for. It does not guess bytes.
- The same rule applies to the firmware download after a power cycle.
- The protocol facts stay clean-room: they come from our own USB captures, the data sheet and
  the firmware study recorded in the device's PROVENANCE.md, not from the vendor source.

## Consequences

- Capture can work after a power cycle without Logica shipping Saleae's data. The driver depends
  on the person having Logic 2 installed; that is stated in its refusal message and documentation.
- A Logic 2 update can move or change the images. The version check and the checksum catch that;
  the driver then refuses instead of uploading the wrong data.
- The read images live in memory only; they are not written next to the capture, logged or added
  to a fixture. Tests use synthetic bytes, not the vendor images.
- The clean-room position is unchanged: the images are vendor data read locally by the owner's
  software, and no vendor source is consulted.
