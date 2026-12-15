# Blink: the first design of our own

**It builds and runs: loaded over JTAG on 2026-12-11, it steps the light, as the
maintainer saw. Its check in a simulator passes.
Nothing here is for installing.**

A design for the FPGA of the FNIRSI DLA-16/32 Plus that steps the light through red, green,
blue and off, about a third of a second each. It does nothing else. It is there to prove the
way from source to a running FPGA, one unknown at a time:

| What it proves | How you see it |
|---|---|
| The tools build a design for this part | a bitstream comes out |
| The oscillator is on pin B15 and runs at 50 MHz | the light steps at the right pace: four steps in about 1.3 s |
| The light's three pins, and that a colour is on while its pin is low | the order is red, green, blue, off |
| A design can be loaded without writing the flash | the analyser shows FNIRSI's steady light again after off and on |

FNIRSI's design shows a steady colour, so a stepping light cannot be mistaken for it.

## What it drives, and what it leaves alone

It drives only pins that FNIRSI's design was seen to drive on a DLA-32 Plus
([pinout.md](../../devices/fnirsi-dla/docs/pinout.md)), so it cannot push against another
part's output:

- **The light**, pins C2, F4 and G4.
- **The four PWM outputs, held low.** Low is off. An output of the analyser must not come on
  because a design forgot about it.
- **The four lines to the MCU besides data, held low**, which is how they rest. FNIRSI's
  firmware keeps running beside this design and would otherwise read pins that float.

It leaves alone: the memory, the 32 data lines to the MCU, the inputs and the threshold. The
memory's reset and clock-enable lines are not driven, so the memory is in no defined state;
that does it no harm and this design does not use it.

**To check in the first build:** what the suite does with the pins a design does not name. The
build script passes `-unused_io_status UNUSED` to the bitstream step, as the open project's
build does; what that setting makes of the pins (an input, with or without a pull) is not
known to us and has to be read in the suite's documentation before the first load.

## Files

| File | What it is |
|---|---|
| [`rtl/blink_top.v`](rtl/blink_top.v) | the design, in Verilog |
| [`constraints/blink.fdc`](constraints/blink.fdc) | the pins and the clock |
| [`sim/blink_tb.v`](sim/blink_tb.v) | a check of the design in a simulator |
| [`build.tcl`](build.tcl) | the build, for the suite's shell |
| [`PROVENANCE.md`](PROVENANCE.md) | what was looked at to write this |

## Checking it in a simulator

With Icarus Verilog:

```text
iverilog -g2005 -o blink_tb.vvp gateware/blink/sim/blink_tb.v gateware/blink/rtl/blink_top.v
vvp blink_tb.vvp
```

It prints `PASS`, or the first thing that is wrong. It passes (2026-12-11, Icarus Verilog
12.0), and it fails as it should for a copy of the design with the green step moved and for
one with a PWM output high.

## Building it

With Pango Design Suite (it needs Pango's licence). The work folder has to exist before the
shell starts, or the suite writes its files into its own program folder:

```text
mkdir gateware\blink\build
pds_shell.exe -file gateware/blink/build.tcl -work_dir gateware/blink/build
```

The bitstream is then in `gateware/blink/build/generate_bitstream/`. The work folder is
ignored by Git: nothing the suite writes is committed. The script sets the part to PGL22G,
package MBG324, speed grade -6; the speed grade is the one the open project builds with and
has not been read off our board.

**It builds** (the maintainer's runs of 2026-12-11 with version 2022.2-rc3). The suite writes
`generate_bitstream/blink_top.sbit`. The design takes 33 LUTs and 26 registers after place and
route, and the timing has 18 ns to spare in the 20 ns clock period. What the first run showed
and the second confirmed:

- Pin B15 is not one of the part's clock pins. Place and route refused it (`Place-0084`)
  until the constraints said that the plain route from B15 to the clock network is meant; it
  now only remarks on it. For a 50 MHz clock into a counter that route is good enough; a
  design that samples at speed will want to know what it costs.
- The suite wants a drive strength and a slew on every output. They are set: slow, 4 mA, and
  8 mA for the light.
- Most of the pins used are "share pins", pins with a second use while the FPGA is being
  loaded. The suite only notes it. The pin list it writes names the uses
  ([pinout.md](../../devices/fnirsi-dla/docs/pinout.md#what-pangos-suite-calls-the-pins)):
  the light and the PWM pins are data lines of the wide loading modes, which this board,
  loading from a serial flash, does not use.
- The eleven outputs have no timing constraint, which the suite warns about. They do not need
  one: seven never change and the light changes three times a second.

It also builds with version 2024.2-SP2 on Linux (2026-12-15, the maintainer's build server;
the shell is `pds_shell` there): `generate_bitstream/blink_top.bin` is 763,724 bytes, SHA-256
`9b4e53834a0ce92f063ddeebaeae2a23b4e5abc54503ea47131b59585082d9a2`, the same file from two
builds. That image has not been loaded; the one that ran on the analyser was built with
2022.2, and the two have not been compared.

Still open from the build: what the suite does with the pins the design does not name. Pango's
guide says they follow the bitstream setting "Unused IO Status". The suite offers `UNUSED`,
`PULLUP`, `PULLDOWN` and `KEEPER`; this build asks for `UNUSED`, which we take to mean an
input without a pull and have not confirmed. A design that uses the memory should decide this
on purpose: `PULLDOWN` would hold the memory's reset line low.

## Loading it

It is loaded over the JTAG port from the bench's Nucleo, so that the flash keeps FNIRSI's image
and switching the analyser off and on brings it back
([bench/nucleo.md](../../devices/fnirsi-dla/bench/nucleo.md#loading-a-design-over-jtag)):

```text
powershell -File devices/fnirsi-dla/bench/nucleo/load-design.ps1 -File gateware/blink/build/generate_bitstream/blink_top.bin
```

The first load, on 2026-12-11, worked: read back over JTAG, the FPGA drives the eleven pins
named here and the light's pins step red, green, blue, off, and the maintainer saw the light
do it.

It is not to be written to the flash: a design that has never run does not belong where only
a second flash write brings the analyser back.

## What comes after

The link to the MCU, then Stream, the trigger, the outputs, and the memory last
([firmware/README.md](../../firmware/README.md)). This folder stays as the smallest design
that is known to work, for trying a board or a tool.
