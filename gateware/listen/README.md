# Listen: a design that drives none of the lines to the MCU

**Written and checked in a simulator. Never built and never loaded: Pango Design Suite is not
on the computer it was written on. Nothing here is for installing.**

A design for the FPGA of the FNIRSI DLA-16/32 Plus that makes every line between the FPGA and
the MCU an input. It is there for one job: finding out which MCU pin reaches which FPGA pin on
the DLA-32 Plus, which so far is only the open project's list for the DLA-16 Plus
([pinout.md](../../devices/fnirsi-dla/docs/pinout.md)). Our own link to the MCU cannot be
written against a guess.

## How it is used

1. The analyser runs our firmware ([firmware/application](../../firmware/application/README.md)),
   which gives the FPGA its supply and can pull single lines up or down (`0xD4`).
2. This design is loaded over JTAG from the bench
   ([bench/nucleo.md](../../devices/fnirsi-dla/bench/nucleo.md#loading-a-design-over-jtag)).
   The flash keeps FNIRSI's image; off and on brings it back.
3. For each MCU pin: pull it down (`dla_fw line PA18 down`), read the FPGA's pins over JTAG
   (`JTAG SAMPLE`), pull it up, read again. The FPGA pin that followed is the other end of
   that line. `dla_fw scan` first says which lines follow a pull at all.

FNIRSI's design and [blink](../blink/README.md) drive four of these lines (E7, B10, A10, E8),
and a pull cannot move a driven line. That is why this needs a design of its own.

## What the light shows

- **A short blue flash about every 1.3 s:** the design is loaded and the lines are still.
  FNIRSI's design shows a steady colour and blink steps through three, so neither can be
  mistaken for it.
- **Green for a third of a second after any line changed.** Pulling a line and seeing green
  says the pull reached the FPGA, before anything is read over JTAG. A light that stays green
  says a line floats near the threshold or the MCU is sending.

## What it drives, and what it leaves alone

- **The light**, pins C2, F4 and G4. Red is never on.
- **The four PWM outputs, held low**, which is off, as in blink.

Every line of the MCU link is an input: the 32 data lines, the five the MCU sends and the
four the FPGA sends in other designs. The memory, the inputs and the threshold are not named
and are left to the build's setting for unused pins, as in blink.

Two things are not known and decide how well the mapping works:

- **Whether the suite gives an input a pull of its own.** The constraints ask for none and do
  not name one, because we do not know how the suite's constraint files name it. If the FPGA
  pulls too, a line reads the stronger of the two pulls, and the first build's pin report has
  to be read for it.
- **How strong the MCU's pulls are.** Untried.

Our firmware drives six lines towards the FPGA low at rest (PA9, PA10, PA11, PA21, PB22,
PB23). Against an input that is harmless. For mapping those six, the firmware makes each an
input first (`0xD4`, mode 0) and then pulls it.

## Files

| File | What it is |
|---|---|
| [`rtl/listen_top.v`](rtl/listen_top.v) | the design, in Verilog |
| [`constraints/listen.fdc`](constraints/listen.fdc) | the pins and the clock |
| [`sim/listen_tb.v`](sim/listen_tb.v) | a check of the design in a simulator |
| [`build.tcl`](build.tcl) | the build, for the suite's shell |
| [`PROVENANCE.md`](PROVENANCE.md) | what was looked at to write this |

## Checking it in a simulator

With Icarus Verilog:

```text
iverilog -g2005 -o listen_tb.vvp gateware/listen/sim/listen_tb.v gateware/listen/rtl/listen_top.v
vvp listen_tb.vvp
```

It prints `PASS`, or the first thing that is wrong. It passes (2026-12-13, Icarus Verilog
12.0). It fails as it should for six copies of the design with one thing wrong each: a data
line left out, a PWM output high, a longer flash, lines that start high counted as a change,
blue during green, and red on.

## Building and loading it

As for blink, with the names changed:

```text
mkdir gateware\listen\build
pds_shell.exe -file gateware/listen/build.tcl -work_dir gateware/listen/build
powershell -File devices/fnirsi-dla/bench/nucleo/load-design.ps1 -File gateware/listen/build/generate_bitstream/listen_top.bin
```

**Not done yet.** The clock, the light and the PWM constraints are blink's, which build. The
41 input constraints are new and have the form of blink's clock input. What the first build
has to show: that the suite takes 41 inputs that feed only a comparison, and what it reports
for their pulls.

It is not to be written to the flash.
