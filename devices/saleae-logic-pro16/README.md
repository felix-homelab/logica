# Saleae Logic Pro 16

What is known about the Saleae Logic Pro 16, and what Logica does with it today.

**Status: in progress.** The device is recognised and listed with the figures Saleae publishes;
the bitstream decision is made and the driver loads the bitstream and firmware from the installed
Logic 2. The driver runs the handshake, configuration and start and decodes the digital-only
stream for **D0 at 6.25 MS/s in Stream mode**. On the real device the session stops at the
application's live-pair traffic, so the capture start and stream are not verified on hardware;
other channels, rates and the mixed digital and analog stream return the reason from
`configure`. The analyser list marks the device **In progress**.

| Part | What |
|---|---|
| `protocol/` | `logica-saleae-logic-pro16-protocol`: the USB descriptors, the endpoints and the published hardware figures, as data with tests |
| `driver/` | `logica-saleae-logic-pro16`: identification, capabilities, the D0 capture path and the refusal for other settings; the engine adapter; the keyed command stream (`session`, tested) |
| `docs/PROTOCOL.md` | The protocol facts, each with its source, and the list of what is unknown |
| `docs/PROVENANCE.md` | Which sources were used, which were not, and how the traffic was observed |
| `docs/hardware.md` | What is known about the hardware itself |
| `docs/usb-spike.md` | How the vendor app's USB traffic was observed, to repeat or extend it |
| `fixtures/` | Our own descriptor transcript |

## What Logica does with the device today

- **Identification** from the standard descriptors: vendor id `0x21a9`, product id
  `0x1006`, product string "Logic Pro". The device id is `usb/<serial>`; the serial
  this unit reports is "SERNUM", and without one the physical port is used. The model shown is
  "Saleae Logic Pro 16", the channel count 16.
- **Capabilities** are the figures from Saleae's data sheet: the digital rate list, a 4-channel
  limit at 500 MS/s and 16 channels at 100 MS/s (the data sheet's examples, not the unpublished
  middle of its table), and Stream mode. The threshold is a choice of four levels, which the
  capability model cannot express as a range, so none is offered; no trigger or outputs are
  offered because the driver cannot program them.
- **A D0 6.25 MS/s Stream configuration is accepted.** Other channels, rates and the mixed
  digital and analog stream return the reason from `configure` before any hardware command is
  sent. The accepted path runs the session, configuration, start and digital decode; on hardware
  it stops at the application's live-pair traffic, so the capture start and stream remain
  unverified. The analyser list marks the device **In progress**.
- The device is listed by the app and by `device.list`; `device.configure` accepts D0 at
  6.25 MS/s and returns the reason for everything else.

## What the driver captures

The driver accepts **D0 at 6.25 MS/s in Stream mode** and runs the whole session itself: it reads
the bitstream image from the installed Logic 2 (ADR 0014), sends the keyed handshake, uploads the
frames, sends the recorded configuration, issues the start and decodes the digital stream into the
sink. Other channels, rates and the mixed digital and analog stream are refused with what is
missing. The capture path is unit-tested against a mock transport. On the real device the session runs the
handshake, all 410 frames and configuration commands 0–45 with their replies; it then stops at the
application's live-pair traffic (see `docs/PROTOCOL.md`), whose values the application generates per
session and whose transfer grouping could not be reproduced. The capture start and stream therefore
remain unverified on hardware; everything before the pairs is confirmed.

1. **The bitstream question is decided and its shape is known.** [ADR 0014](../../docs/adr/0014-saleae-bitstream-from-installed-logic.md)
   allows a driver to read the bitstream and firmware from the person's own Logic 2 installation at
   runtime. The Pro 16 image has been identified — the Lattice ECP5 LFE5U-45F
   "Logic_Pro16_Top_ADS528x" design, 418,198 bytes, bitstream CRC 0x13F5 — and the upload frames are
   1020-byte pieces of that image: the first frame's payload is the first 1018 bytes, every later
   frame carries two image bytes as the frame header's last bytes and then 1018 bytes. Rebuilding
   the image from a captured session matches it byte for byte. The **firmware loader is written and
   has run**: our tool downloads the FX3 firmware from the bootloader and the device comes up in app
   mode without the vendor application.
2. **The session is understood, and full sessions have run on hardware.** The first five-byte write
   is a token command (`[payload[0] XOR C][0x8E354B24 XOR token]`); every transfer after it is XORed
   with a 32-bit key that advances with a measured schedule. With the application's token our replay
   ran all 974 transfers on the device; with a token of our own (0x11223344) and a session template
   captured with that token it ran all 927 transfers. The device's replies are token-dependent.
   What is not yet known is the **exact start command** and the **capture loop** that follows it: the
   application re-sends configuration and status commands while streaming, and the 212,992-byte
   stream reads advance the key too.
3. **Both stream shapes are decoded.** With only D0 enabled the `0x82` stream is bit-packed
   samples, eight per byte, most significant bit first, at about 25 MS/s for the app's 6.25 MS/s
   setting: a 1 kHz / 50 % signal is runs of `0xff` and `0x00` of about 1,562 bytes with rising edges
   3,123 to 3,131 bytes apart. The mixed digital and analog stream repeats a 32-byte block: twelve
   digital bytes, four packed analog pairs (two 12-bit samples per three bytes, the two channels
   interleaved) and eight padding bytes, at 6.25 MS/s for the digital side and 6.25/12 ≈ 520.8 kS/s per
   analog channel. The protocol crate decodes those blocks with a fixture test; the driver's mixed
   preset still needs that preset's configuration commands, which the captured session does not
   contain.

## What the investigation did establish

- The USB identity, descriptors and endpoints, read from our own device.
- How the vendor app drives the device on macOS (through which IOKit user clients, which pipe is
  which, how it uploads the bitstream and the configuration).
- The session key: the token command, the base 0x8E354B24, the per-transfer XOR and the measured
  key schedule (`key_step`/`key_update`), verified against thirteen measured transitions and the
  whole captured session (488/488 writes round-trip).
- The bitstream upload layout: the 410 frames and the 418,198-byte image, rebuilt byte for byte.
- The FX3 bootloader firmware download (32 vendor requests and a zero-length jump at 0x4000E020),
  and our own loader that uses it.
- The command framing flags, the capture loop's shape and the digital-only stream at the documented
  rate.

## Next steps

1. Find the application's exact capture-start command and the loop's schedule — a clean tap of a
   full session with our forced token, including the stream reads.
2. Port the session builder (protocol crate) and the loader into the driver, with replay-transport
   tests built from our own captures.
3. Capture digital-only through the driver and compare the packed samples with the vendor app's
   display for the same DLA signal.
4. Pin the stream-rate mapping at the other settings, then look at the mixed digital and analog
   buffer.

## What has been verified

| Item | Basis |
|---|---|
| Descriptor parsing, endpoint facts, the published figures, the digital unpacking, the key schedule, the token command, the image pieces and the frame builder | `cargo test -p logica-saleae-logic-pro16-protocol` (17 tests) |
| Identification, the refusal and its wording, the capabilities | `cargo test -p logica-saleae-logic-pro16` (10 tests, replay transport) |
| The descriptors of this unit | our own probe, 2026-12-05 (`fixtures/descriptors-2026-12-05.txt`) |
| Identification through the engine's own USB transport | `cargo run -p logica-saleae-logic-pro16 --example probe`: "Saleae Logic Pro 16 (driver saleae-logic-pro16, id usb/SERNUM)", 16 channels |
| The handshake and bitstream upload replay | our own libusb tool, 2026-12-05: all 410 chunks ACKed as in the app's session |
| The session encryption | our captures and hooks, 2026-12-05: 488/488 writes round-trip, thirteen measured key transitions |
| The firmware loader | our own tool, 2026-12-05: the device came up in app mode after the 32 bootloader requests and the jump |
| A full session with our own token | our replay tool, 2026-12-05: 927/927 transfers with T = 0x11223344, token-dependent replies |
| The configuration writes are word-chained | our differential traces, 2026-12-05: after undoing the chain the 33-byte write's plaintext is identical across sessions |
| Listing and the refusal through the command API | `logica mcp --headless` with `LOGICA_USB=1`: `list_devices` and `device.configure` as above |
| The digital-only stream is bit-packed samples | our own capture, 2026-12-05: runs of `0xff`/`0x00`, edges 3,123–3,131 bytes apart at 6.25 MS/s |
| A real capture outside the driver | our replay tool, 2026-12-05: with T = 0x11223344 and the real two-byte start, 972 transfers, the start acknowledged and 212,992 bytes of changing stream data (mixed preset) |
| Capture through the driver on hardware | **not run**: the D0 session and start are in the driver and unit-tested; the live-pair traffic is the remaining unknown |
| The analyser list | marked **In progress**; the capture path is not run through the window |

## A note on the connected unit

The command channel wedges when a session is left half-finished; the vendor app then reports
"Device is not responsive, please reconnect the device". A host-side `libusb_reset_device` usually
brings the unit back (to app mode, or to the FX3 bootloader, from which our own loader can start
it again); a physical replug is the fallback and the only guaranteed cold start.
