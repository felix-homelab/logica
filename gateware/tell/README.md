# Tell: a design that says what the FPGA sees on the lines to the MCU

**Built, loaded over USB and used on one DLA-32 Plus (2026-12-15), where it found which MCU
pin reaches which FPGA pin. Nothing here is for installing.**

A design for the FPGA of the FNIRSI DLA-16/32 Plus for one job: finding the wiring between the
MCU and the FPGA without the bench's JTAG reader. [listen](../listen/README.md) makes every
line an input and needs that reader to see what the FPGA sees. This design sends what it sees
to the MCU instead, over the four lines the FPGA sends on in every design, so a computer can
read it over USB.

## What it sends

The other 37 lines of the MCU link (the 32 data lines and the five the MCU sends) are inputs.
Their levels go out again and again as a frame of 48 bits, a bit every 10.5 ms, a frame in
half a second:

| Line | FPGA pin | What it carries |
|---|---|---|
| `to_mcu[0]` | E7 | changes at every bit |
| `to_mcu[1]` | B10 | high during a frame's first bit |
| `to_mcu[2]` | A10 | the bit |
| `to_mcu[3]` | E8 | the bit, inverted |

Bits 0 to 31 are `mcu_data[0]` to `mcu_data[31]`, bits 32 to 36 are `from_mcu[0]` to
`from_mcu[4]`, all as they were when the frame began. Bits 37 to 47 are a fixed mark
(`0x4D3`, lowest bit first). A reader takes a bit whenever the first line changes; the mark
and the inverted bit tell it that it has a whole frame and missed nothing. That is slow
enough for a computer asking the MCU for its pins' levels over USB, and no line of the four
needs to be known beforehand: they are told apart by what they do.

The light blinks blue, on for the first half of every frame. The four PWM outputs are held
low, which is off. The memory, the inputs and the threshold are not named and are left to the
build's setting for unused pins, as in blink.

## How it is used

1. The analyser runs our firmware ([firmware/application](../../firmware/application/README.md)).
2. The design is loaded over USB, without writing the flash:
   `cargo run -p logica-fnirsi-dla --example dla_fw -- load tell_top.bin`.
3. `cargo run -p logica-fnirsi-dla --example dla_fw -- map` pulls every line it may pull low,
   finds the four lines the frames come on, and then sets each line high alone (the MCU's
   weak pull, or its driver for the six lines it drives in every design) and prints which of
   the FPGA's pins went high with it. It takes about a minute and leaves the lines as it
   found them.
4. `dla_fw -- supply reload` brings the flash's design back.

The four lines the design drives are lines FNIRSI's design and blink drive too, and the MCU
has them as inputs, so nothing drives against anything.

## What it found

On one DLA-32 Plus, in three runs that agree line for line (2026-12-15): each of the 37 lines
followed exactly one MCU pin, and with every line low the FPGA saw every line low. The table
is in [pinout.md](../../devices/fnirsi-dla/docs/pinout.md#the-mcus-pins-measured-on-a-dla-32-plus).
In short: the FPGA's pins of the MCU link are the DLA-16 Plus's on the DLA-32 Plus too, and
PB22, which our firmware drives as a line to the FPGA, reaches none of them.

Twice a run stopped early, saying that the frames had stopped or the readings came too
slowly. In those runs the computer got about 1,000 readings of the pins a second where it
otherwise gets 6,000 to 9,000. Why is not known. A run that stops says so and gives no wrong
line; running it again worked.

## Files

| File | What it is |
|---|---|
| [`rtl/tell_top.v`](rtl/tell_top.v) | the design, in Verilog |
| [`constraints/tell.fdc`](constraints/tell.fdc) | the pins and the clock |
| [`sim/tell_tb.v`](sim/tell_tb.v) | a check of the design in a simulator |
| [`build.tcl`](build.tcl) | the build, for the suite's shell |
| [`PROVENANCE.md`](PROVENANCE.md) | what was looked at to write this |

The reader of the frames is in the driver crate (`devices/fnirsi-dla/driver/src/tell.rs`,
with its tests), and `map` is in the bench tool `dla_fw`.

## Checking it in a simulator

With Icarus Verilog:

```text
iverilog -g2005 -o tell_tb.vvp gateware/tell/sim/tell_tb.v gateware/tell/rtl/tell_top.v
vvp tell_tb.vvp
```

It prints `PASS`, or the first thing that is wrong. The testbench reads the four lines the
way the computer does and tries each of the 37 lines alone, high among low and low among
high. It passes (2026-12-15, Icarus Verilog 12.0). It fails as it should for eleven copies of
the design with one thing wrong each: the bit of the wrong number, lines taken at every bit
instead of at the frame's start, a wrong mark, the fourth line not inverted, the frame's mark
in bit 1, a data line left out, two lines swapped, blue for the whole frame, a PWM output
high, green on, and a frame of 47 bits. It does not notice a copy with one register fewer
between a pin and its use.

## Building it

As for blink, with the names changed:

```text
mkdir gateware/tell/build
pds_shell -file gateware/tell/build.tcl -work_dir gateware/tell/build
```

**It builds** (2026-12-15, Pango Design Suite 2024.2-SP2 on Linux, on the maintainer's build
server): 139 registers and 61 LUTs, and the timing has 15.7 ns to spare in the 20 ns clock
period after placement. `generate_bitstream/tell_top.bin` is 763,724 bytes, SHA-256
`663a428472d2dd6f32b4f296c6f4b6c788e10ac58982da4f6a9076c753988aa3`; that is the image that
was loaded. The suite's warnings are listen's.

It is not to be written to the flash.
