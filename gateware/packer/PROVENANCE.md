# Provenance: packer

Rule: [docs/development/clean-room.md](../../docs/development/clean-room.md#firmware-and-gateware).
Everything here is our own design under Apache-2.0, written new.

## What was looked at

Written on 2026-12-14 by an AI agent (Claude) at the maintainer's request (the finished
firmware and gateware are to have compression; "yes do it" to starting with it). No device
was touched for it and nothing was built. No vendor bitstream, dump or disassembly was read.

- **Our own layout of the packed stream**
  ([packed-stream.md](../../devices/fnirsi-dla/docs/packed-stream.md)) and its reference
  encoder in `devices/fnirsi-dla/protocol`, both written the same day. The Verilog follows
  that encoder's decisions and is checked against its output.
- **Nothing else.** The open firmware project's packer (`megabyte1024/fnirsi-dla-firmware`,
  MIT) is known to exist from what [fpga-design.md](../../devices/fnirsi-dla/docs/fpga-design.md)
  says about it (a delta and run-length mode per byte); its source was not opened for this,
  and our layout is a different one.

The encoder, the testbench and the vectors are ours.

## Placed and routed (2026-12-15)

The wrapper, the constraints and the build script in `fit/` were written by an AI agent
(Claude) at the maintainer's request and run on the maintainer's build server (Pango Design
Suite 2024.2-SP2 on Linux). The form of the constraints is that of
[blink](../blink/README.md)'s. Read for the README: the builds' logs and the suite's timing
reports, which are its output and are not committed. No device was touched.

## The packer at a word a clock (2026-12-20)

`rtl/word_packer.v`, `sim/word_packer_tb.v`, `sim/check_words.sh` and their reference in the
protocol crate (`packed::WordEncoder`, the example `packer_check`) were written by an AI agent
(Claude) for issue #208, from our own layout and our own encoders only; nothing else was looked
at. Built inside the fast design on the maintainer's build server (builds 135 and 136); read for
the README: those builds' figures and timing paths, the suite's output, not committed.

The words that begin a block (`in_cut`), the shorter paths, `sim/word_encoder_model.v` and
`sim/check_cut.sh` (2026-12-23, #241) were written the same way, the model after our own
`packed::WordEncoder`.

## The trial with blocks of changes (2026-12-23)

`rtl/changes_packer.v`, `sim/changes_packer_tb.v`, `sim/check_changes.sh`, `fit/words_fit_top.v` with
its constraints and scripts, and the example `changes_check` were written by an AI agent (Claude) for
issue #250, slice B4, from our own layout, our own `packed::ChangesEncoder` and our own
`word_packer`; no other encoder's source was looked at and nothing was taken from a patent. Built on the
maintainer's build server; read for the README: the builds' figures and timing paths, not committed.
No bitstream was made and no device was touched.

## The packer that sends 128 bits a clock (2027-01-02)

`rtl/wide_packer.v`, `rtl/wide_sender.v`, `rtl/changes_blocks.v`, `sim/wide_rate_tb.v`,
`sim/check_rate.sh` and `fit/wide_fit_top.v` with its constraints and script were written by an AI agent
(Claude) for issue #525, slice 1, from our own `changes_packer`, our own `packed::ChangesEncoder` and the
trial sources of builds 472 to 481, which are ours too. Nothing else was looked at. Built on the
maintainer's build server (482 to 485); read for the README: the builds' figures, not committed. No
device was touched.
