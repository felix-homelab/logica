# Listen: a design that drives none of the lines to the MCU

**Built and loaded over USB on one DLA-32 Plus (2026-12-15), where every line of the MCU
link then followed the MCU's pull. Nothing here is for installing.**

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

Two things decide how well the mapping works:

- **Whether the suite gives an input a pull of its own.** By the first build's report it does
  not: the constraints name no pull, and the suite lists what it then chose for each of the
  41 lines and the clock as `BUS_KEEPER` `NONE` and no hysteresis. `BUS_KEEPER` is the suite's name for
  the setting; that `NONE` means neither a pull nor a keeper is our reading of the word and
  has not been measured on a pin.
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

On Linux the shell is `pds_shell`, with the same two arguments.

**It builds** (2026-12-15, Pango Design Suite 2024.2-SP2 on Linux, on the maintainer's build
server, from commit `e4e89fa`). What the first build showed:

- The suite takes the 41 inputs that feed only a comparison. The pin list it writes has every
  line of the MCU link as an input and seven outputs: the light and the four PWM pins.
- The design takes 175 registers and 84 LUTs, and the timing has 12.6 ns to spare in the
  20 ns clock period after placement.
- `generate_bitstream/listen_top.bin` is 763,724 bytes, SHA-256
  `d8cedc08a86a3e5bac5840814442e09bdb9bd17b161e84d497322ae326039866`. A second build of the
  same sources gave the same file, byte for byte. The `.sbit` beside it is the same image
  behind a 1,636-byte header that holds the time of the build, so it differs every time.
- The suite warns, and none of it needs an answer here: no timing constraint on the inputs
  and outputs (the lines are asynchronous and the outputs slow), no `BUS_KEEPER` set (above),
  pins with a second use while the FPGA is loaded
  ([what those uses are](../../devices/fnirsi-dla/docs/pinout.md#what-pangos-suite-calls-the-pins)),
  and the oscillator's pin B15 not being one of the part's clock pins, as in blink.
- Before it runs the script, the suite reads it once in a pass in which `[info script]` is
  empty. It then reports the design and the constraints as not readable (`Flow-0049`,
  `Flow-0163`, four lines that start with `E:`) and goes on; the run proper finds them.
  These four lines are in every build's log and are not a fault.

**It was loaded and does what it is for** (2026-12-15, one DLA-32 Plus with our firmware
0.2.0, over USB with `dla_fw load`, no JTAG reader connected). With FNIRSI's design
`dla_fw scan` finds lines that do not follow the MCU's pull: PA6, PA18 and PA23 are held
low, and PA19 reads high or follows, as a clock would. With this design loaded all 36 lines
that are scanned follow the pull. So the design drives none of them, the FPGA's inputs have
no pull that beats the MCU's, and the MCU's weak pulls are strong enough: the two questions
above are answered for this board. The light was not looked at. Reading the FPGA's side over
JTAG was not needed in the end: [tell](../tell/README.md) reports it over USB.

It is not to be written to the flash.
