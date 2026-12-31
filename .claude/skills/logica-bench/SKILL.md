---
name: logica-bench
description: Work with the FNIRSI DLA-32 Plus on the bench - probe it, load a gateware design, run the stream test - with the hard limits. Use for "probe the device", "load the design", "stream test", "bench", "hardware check".
---

# The DLA-32 Plus on the bench

Tools are bench examples of the driver, not engine commands and not reachable through MCP
(`firmware/application/README.md`, `docs/development/testing.md`). Only one program may use the
analyser at a time. First check no soak holds it: `pgrep -fl soak.py` must print nothing
(`logica-soak`).

## Hard limits

- **Never install, replace or erase a bootloader image.** Only the maintainer. `dla_boot` and
  `dla_fw bootloader` are for an approved installation of firmware or a design (next point).
- **Firmware install only after the maintainer's yes for that one installation**, in that
  conversation, naming the image (size, CRC-32) and what changed. Earlier yeses do not carry over.
  A subagent gets the yes from the main session's brief, with the maintainer's words.
- **PWM outputs may be switched for development and tests** (decided by the maintainer on
  2026-12-31), also with `dla_check`, `dla_stale`, `dla_rig` and `dla_fw usb3 inputs` (it always
  switches the inputs design's test signals on PWM0 to PWM3 on). First know what P0 to P3 are wired
  to: never onto a pin that something else drives. Switch all off at the end, also after an error,
  and read back that they are off. In the product nothing changes: there outputs are safety class
  `output`, switched only by the person in the app.
- **No Buffer mode work** unless the maintainer asks; the focus is the live stream.
- No `dla_fw line ...`, `supply off`, or other pin and supply commands unless the task is about them.
- Facts only; no vendor firmware or bitstream study (`docs/development/clean-room.md`).

## Steps

1. Probe, read only: `cargo run --release -p logica-fnirsi-dla --example dla_probe` (model, id,
   serial, firmware, port, link speed, channels; no capture, no output).
2. State of our firmware: `cargo run --release -p logica-fnirsi-dla --example dla_fw -- describe`.
3. Load a design over USB 2 (the load needs USB 2): `... --example dla_fw -- load <design.bin>`,
   then `... -- usb3 stay` to move to USB 3. To load again: `usb3 leave`, `load`, `usb3 stay`.
4. Stream test with every block and sample checked by the reference decoder:
   `... --example dla_fw -- usb3 relay [blocks] [packets] [rate]`, for example
   `usb3 relay 262144` (a test pattern), or `usb3 fast 65536` for the inputs with the fast design
   (`gateware/fast`), which leaves the outputs off. `dla_fw design` asks the design for its report.
   Use the release build for rates.
5. Report: blocks right, samples, "dropped by the design", "lost on the way", MB/s.

## Where designs live

Bitstreams are built on the build server (`logica-gateware-build`) and fetched to local disk, for
example `target/pds-build/<build>/<top>.bin` (git-ignored). Never commit a bitstream, vendor or
ours; the repository holds only the sources and `build.tcl`. Write the build number and SHA-256
into the note of what you ran.

## Known host limits

- A capture at 100 MS/s on 32 channels is 250 MB/s. Hosts take 226 to 312 MB/s depending on burst
  size and port (`firmware/usb3-research.md`, "Read on a device"); a slower host gets drops that the
  design reports as such. Dropped and said so is not a failure; a lost or wrong block is.
- The store holds at most 2^53 samples (`docs/architecture.md`).
- Results differ between a busy and an idle host: record what else was running.

Write what was measured, with date and build, into the device's docs in the same PR.
