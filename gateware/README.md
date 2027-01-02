# Gateware

**The capture design in `fast/`'s release builds, one for each model, ships in the DLA firmware
releases. The rest are designs for the bench, which are loaded into the FPGA without a flash write
and are not for installing, and parts of the capture design: the packer and the DDR3 controller and
PHY in `memory/`. The status list below says what each has been shown to do on a device.**

This folder holds Logica's own FPGA design for the FNIRSI DLA-16/32 Plus:
sampling, the capture memory, the trigger, the PWM outputs and the link to the MCU. The bootloader
and MCU firmware go in [`firmware/`](../firmware/README.md). Both live in the same repository as
the host software (ADR 0012). The capture design has the version of the DLA's firmware package,
not the app's (ADR 0022). The first release of that package, DLA firmware 0.1.0, is from
2026-12-31.

## Status

- [`blink/`](blink/README.md) is a first design of our own: it steps the light through its
  colours, to prove the tools, the oscillator and light pins and loading over JTAG. It is
  written in Verilog for Pango Design Suite and builds to a bitstream there (2026-12-11);
  loaded over JTAG from the bench it runs and steps the light; its check in a simulator passes.
- [`listen/`](listen/README.md) is a second small design: it drives none of the lines to the
  MCU, so that the bench can find out which MCU pin reaches which FPGA pin. Its check in a
  simulator passes (2026-12-13) and it builds to a bitstream (2026-12-15, with version
  2024.2-SP2 of the suite on Linux). Loaded over USB on a DLA-32 Plus it leaves every line
  to the MCU's pull (2026-12-15).
- [`tell/`](tell/README.md) is a third: it reads the lines of the MCU link and reports their
  levels to the MCU over the four lines the FPGA sends on, so the wiring between the two can
  be found over USB alone. Built, loaded and used on a DLA-32 Plus (2026-12-15): **every
  line between the MCU and the FPGA is now known for that board**
  ([pinout.md](../devices/fnirsi-dla/docs/pinout.md#the-mcus-pins-measured-on-a-dla-32-plus)).
- [`send/`](send/README.md) is the first that uses the link as the MCU's HSPI block wants it:
  for every change of the MCU's credit line it sends one frame with known contents, a header
  and a CRC-32, on a 25 MHz clock of its own. It passes its check in a simulator and was
  built and loaded over USB (2026-12-15). On the device a build with a 20 Hz link clock was
  read off the MCU's pins: 43 frames, each as intended. The MCU's HSPI block receives its
  frames with every word right, back to back at 98 MB/s.
- [`packer/`](packer/README.md) is the first part of the capture path: the encoder of the
  packed sample stream. It is a part without pins, not a design to load. In a simulator it
  gives the same blocks as the reference encoder, word for word (2026-12-14). Placed and
  routed for the PGL22G it takes under 5 % of the LUTs and two or three block RAMs and reaches
  116 MHz when asked for 100 MHz and about 160 MHz at most (2026-12-15); it takes one sample in a clock cycle. A second one,
  `word_packer`, takes a word of up to eight samples a clock, for `fast/` (2026-12-20,
  simulated; it has since run on a device inside `fast/`). `wide_packer` sends its blocks 128 bits a
  clock into the memory, for the doubled rates (2027-01-02, simulated; no design has it yet).
- [`stream/`](stream/README.md) puts the two together: a test pattern sampled at up to
  100 MS/s on 100 MHz from the FPGA's PLL, packed by the packer and sent one block in a frame over the link. The link
  first ran at 60 MHz (236 MB/s, measured 2026-12-15) and since 2026-12-18 runs at 120 MHz, the MCU's own
  clock (`stream/` and `memory/`; 197 to 245 MB/s relayed on a device, by the size of the host's reads, `firmware/usb3-research.md`). The `inputs/` designs still
  run it at 60 MHz (what each design uses: issue #200). On a DLA-32 Plus
  the MCU's block receives the blocks and the host's reference decoder finds every sample
  right, with dropped samples reported where they happened (2026-12-15). Its core
  (`stream_core.v`) is what every capture design is built on.
- [`inputs/`](inputs/README.md) samples the analyser's 32 inputs on that core, at up to
  100 MS/s, with the input threshold as a PWM, and can sweep the threshold. On a DLA-32 Plus the
  host saw the square waves the PWM outputs put on inputs 0 to 3, through our firmware's
  relay over USB 3 (2026-12-15).
- [`fast/`](fast/README.md) is the first step to rates up to 1 GS/s (issue #208): the 32 inputs
  deserialised in the I/O at 1 GS/s, 8 lanes chosen by the start's lane map kept at 250 MS/s
  and packed into words on a 125 MHz clock, a FIFO with a count of what it drops to the stream
  core's 100 MHz, and plain blocks over the link, 256 MB/s; a second build sends the test
  pattern on the same path, and two more builds send every block through the DDR3. Simulated
  with every sample checked and built with timing met; on a device (2026-12-20) the test pattern
  through the DDR3 arrived without a drop in runs of 1 s to 60 minutes. The builds through the
  DDR3 take the mode from the start: 1 to 32 channels, every stock stream mode, 1 and 2 channels
  at 1 GS/s folded into blocks of 4 lanes, and since builds 131 and 132 every width at any rate
  of 1 GS/s divided by a whole number down to 1 MS/s, without a drop on a device. Since
  builds 135 and 136 they pack every capture. The first release's build (issue #241) is that one,
  packer and DDR3, with a report that offers the stock analyser's stream rates and no more. Its test
  pattern build has run on a device, stock's rates and the trigger (2026-12-23,
  [fast/README.md](fast/README.md#the-release-build-on-a-device)). With real signals on the inputs
  the design of DLA firmware 0.1.0 ran on a DLA-32 Plus on 2026-12-30 and 31
  ([firmware/application](../firmware/application/README.md#the-package-of-010-on-a-device)).
- [`hear/`](hear/README.md) receives frames from the MCU and sends each back on the next
  credit, so that the host can check the direction that settings will take. On a DLA-32 Plus
  6,000 frames of 1 to 256 words went from the MCU to the FPGA and back, every word right
  (2026-12-16).
- [`memory/`](memory/README.md) is the DDR3 as the sample buffer: a FIFO between
  the packer and the link that blocks pass by while it is empty, for the link's stalls (Buffer
  mode is not started), on a controller of our own that runs the memory with its DLL on at 333 to
  400 MHz instead of the open project's 100 MHz (2026-12-16). The controller runs in the
  simulator against our own model of the memory; the PHY that drives the pins is written, and
  on a DLA-32 Plus the memory runs at 400 MHz without a wrong bit. A start-up fault in about
  one load in five was fixed by holding the I/O clocks at their buffers until the cells are let
  go (#178; [memory/README.md](memory/README.md)).
- The first release's capture design is `fast/`'s release build
  ([ADR 0020](../docs/adr/0020-one-capture-design-settings-and-report.md)), in Verilog and built
  with Pango Design Suite like the other designs here.
- The part is a **Pango PGL22G in the MBG324 package** (the open firmware project names it; the
  vendor bitstream's device ID `0x0303899` is shared with the PGL22GS), built for the 8-bit
  slave-parallel configuration interface (`AA 08` after `0xFF` padding). The two models use
  different images ([devices/fnirsi-dla/docs/FIRMWARE.md](../devices/fnirsi-dla/docs/FIRMWARE.md)).
- The board has **512 MB DDR3** for the sample buffer (the open project runs it at 100 MHz), and the FPGA sends samples to
  the MCU over **HSPI**; it also drives the four outputs, the input threshold and the RGB LED
  (open firmware project). Known since: the configuration memory is the SPI flash U38, the
  memory is a Micron MT41K256M16TW-107:P (marked `D9SHD`; DDR3L, 4 Gbit in 16-bit words,
  speed grade DDR3-1866; at 100 MHz it runs only with its DLL off, at CL = 6 and CWL = 6 and
  with read data that is not aligned with the clock), and the DLA-32 Plus's board has the same parts in the
  same arrangement as the DLA-16 Plus's
  ([devices/fnirsi-dla/docs/hardware.md](../devices/fnirsi-dla/docs/hardware.md)). The open
  project gives the clocking and the pinout of the DLA-16 Plus
  ([fpga-design.md](../devices/fnirsi-dla/docs/fpga-design.md)). **The FPGA pins of the DLA-32 Plus's 32 inputs are found** (2026-12-11, over the JTAG port,
  [fpga-design.md](../devices/fnirsi-dla/docs/fpga-design.md#the-inputs-of-the-dla-32-plus)),
  and its other pins are very likely the DLA-16 Plus's, which megabyte1024's open project
  made known; both lists are in [pinout.md](../devices/fnirsi-dla/docs/pinout.md). Not known: which
  supply voltage the board gives the memory (1.35 V or 1.5 V), what three more driven pins
  (P8, U4) are for. Where the FPGA's mode pins are and what A7 is (the suite's own name for
  it is `INIT_FLAG_N`) is known since 2026-12-15 from the pin list the suite writes with a
  build ([pinout.md](../devices/fnirsi-dla/docs/pinout.md#what-pangos-suite-calls-the-pins)).
  The MCU does not load the FPGA: it
  switches the FPGA's supply on, and the FPGA fetches its image from the flash by itself
  (measured 2026-12-13, [pinout.md](../devices/fnirsi-dla/docs/pinout.md)).
- The open project builds its DLA-16 design with **Pango Design Suite 2022.2-SP3**. That is a
  candidate toolchain, not a decision. The maintainer has that version since 2026-12-10 and
  reports that it offers the PGL22G in MBG324; the suite built [`blink/`](blink/README.md)
  on 2026-12-11; the designs since are built with 2024.2-SP2 on the maintainer's build server.
  The open project's RTL (MIT) was read on 2026-12-07 at the maintainer's
  request, as a source of facts about how the board is driven, not to copy: our gateware remains our
  own code written new. The vendor FPGA bitstream is a Pango Logos image and cannot be turned back
  into a design; what is known of the vendor's FPGA, seen from outside, and the open project's design
  for the same board are written up in
  [devices/fnirsi-dla/docs/fpga-design.md](../devices/fnirsi-dla/docs/fpga-design.md).
- What the vendor's design does, as seen from outside (rates, memory, trigger, data layout), is in
  [devices/fnirsi-dla/docs/PROTOCOL.md](../devices/fnirsi-dla/docs/PROTOCOL.md).

## The build for a release

`release.json` says which design a release carries and what its build must be like. Nothing else
names it: another design, build script, seed or interface number is a change to this file, in a
reviewed pull request. The project it names, `felix-homelab/logica-ci`, is for GitHub's release
runs and the maintainer's release path alone; trial builds and simulations go into
`felix-homelab/logica`. `node scripts/gateware-build.mjs --commit <commit> --out <folder>` has the
maintainer's build server build that commit, and keeps the bitstream only when all of this holds.
`release-dla16.json` says the same for the DLA-16 Plus's design, and
`--pins gateware/release-dla16.json` takes it instead:

| Entry | What the script checks |
|---|---|
| `project`, `git_url`, `script` | They were built, from the commit asked for, with exit code 0 |
| `suite` | Pango Design Suite's version was asked for and used, not taken from a default |
| `seeds` | How many placements were tried; the server takes a number of seeds, not a chosen one |
| `top`, `clocks` | The timing report is of this design and has exactly these clocks, each with its period in ns. No slack is negative, within a clock, between two or on a path |
| `usage_percent` | The most a design may use of a resource (70 % of the LUTs, #241) |
| `criticals` | No errors, and no critical message with another code or text, or more often than here |
| `bitstream` | There is one such file with this length, and it arrives with the SHA-256 the server lists |
| `interface` | Not checked here, because the server cannot know it: it goes into `design.json` for the package, whose writer refuses a number the firmware does not work with |

Since 2026-12-27 it is the design that sends blocks of changes when needed (#250,
[ADR 0021](../docs/adr/0021-blocks-of-changes.md)). It is tried with four placements, because the
image the bench tested is the best of four (build 320, and the same bytes again in build 334); one
placement gives another image.

**What the server does not say counts as a failure.** The clocks and critical messages are those of
build 254 of `fast_release_top` (2026-12-26); build 333 of this design, with one placement, has the same. With
several placements the server lists none of the critical messages, so the script cannot check them
then. Of `Place-2028` and `Route-2036`, two each, only one
text was at hand; if the other differs, the first real run stops and names it, and it is to be
looked at before it is added.

The folder gets the bitstream, which is never committed, and `design.json`: the commit, the
settings, the build's number, slack and usage, and the SHA-256 of the bitstream and of every file
that went into it. A bitstream that is already there is never replaced: a repeated run of the same
commit compares the two and fails when they differ. The sources are read from the build script, so
the script has to name each one in a line of its own; anything it cannot follow stops it. That holds
too for constraints that a script puts together from files, as the DLA-16 Plus's does.

How a release uses it, and what has to be set up, is in
[RELEASING.md](../RELEASING.md#the-dlas-fpga-design).

## What the finished design must do

Decided by the maintainer on 2026-12-14, for the gateware and the MCU firmware together: they
have **compression**, they are **more stable** than the stock device, and they are **better**
than it. A design that only equals FNIRSI's is not the goal. What that means for the work:

- **Compression.** The samples are compressed in the FPGA, before the memory and before the
  link to the MCU, so that both the 512 MB of memory and the USB link hold more time of a
  signal that is not changing all the time. A signal that changes at every sample must not
  take more room than it does uncompressed by more than a small, known amount. A first
  layout is written down in
  [packed-stream.md](../devices/fnirsi-dla/docs/packed-stream.md) and defined once in
  `devices/fnirsi-dla/protocol`, with a decoder and a reference encoder that the gateware's
  simulation is checked against. [`packer/`](packer/README.md) encodes it in a simulator and
  inside `stream/` on a device, where the host's decoder finds every sample right.
- **More stable.** Nothing is lost without being seen: the blocks of a capture are counted
  and checked, so a gap is reported with its place and length (the stock stream has gaps and
  no counter, [PROTOCOL.md](../devices/fnirsi-dla/docs/PROTOCOL.md)). A stream that the
  computer takes too slowly ends with a reason, not with wrong samples. A transfer that fails
  is recovered from without unplugging.
- **Better.** The stock device's figures are the bar, each measured on the same computer and
  port: its sustained stream of 250 MB/s, its rates and its depth. A fault of the stock device that is written
  down in [PROTOCOL.md](../devices/fnirsi-dla/docs/PROTOCOL.md) is not repeated in ours.

Each of these is open until it has been measured on a device and written down with the
measurement. None is met in full yet; how far each is, is in [progress.md](../docs/progress.md),
"The goal", and against FNIRSI's in
[PERFORMANCE.md](../devices/fnirsi-dla/docs/PERFORMANCE.md). For the stream
rate: our relay has carried 250 MB/s of a test pattern for 5.1 h and passes about 268 MB/s at
most, and the MCU firmware's own test stream has passed about 310 MB/s
([firmware/application/README.md](../firmware/application/README.md),
[firmware/usb3-research.md](../firmware/usb3-research.md)).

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
