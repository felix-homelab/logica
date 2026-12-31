# Inputs: the analyser's inputs sampled and sent to the MCU

**Built and run on one DLA-32 Plus (2026-12-15; at 100 MS/s on 2026-12-16; without a dropped
sample at 100 MS/s, also through the DDR3, on 2026-12-17): the 32 inputs are sampled at up to
100 MS/s, packed, sent over the link at 60 MHz and passed on over USB 3 by our firmware; the host sees
the square waves it was given on the inputs. For the bench; nothing here is for installing.**

The first design that samples what is on the analyser's inputs. Everything behind the sample
is the stream design's core ([gateware/stream](../stream/README.md): sampling clock, packer,
two block buffers, the link on the MCU's clock); this design adds the inputs, the input
threshold and test signals on the four PWM outputs. Where it stands in the whole is in
[the gateware note](../README.md).

## What it does

- **Reads both pins of every input** as 3.3 V CMOS, through two registers on the sampling
  clock: 100 MHz from the PLL ([gateware/stream](../stream/README.md)), the oscillator before
  2026-12-16. `input_a` is the first pin of each pair in [pinout.md](../../devices/fnirsi-dla/docs/pinout.md#the-inputs-measured),
  `input_b` the second. Up to 100 MS/s (`DIVIDE` 1, a sample in every clock), 5 MS/s by
  default; all 32 inputs, or the first 16 or 8 as the start says (sweep needs all 32: its
  setting is in bits 16 to 27).
- **Sets the threshold**: an 11-bit PWM on `threshold_level` (E1) at 24.4 kHz, which the board
  filters to a level, and its sign on `threshold_sign` (E2).
- **Sweeps it**, with `SWEEP` = 1: 64 settings (both signs, the duty in steps of 64 from 32),
  each for 2^22 clocks (84 ms), and the setting is part of every sample: bits 3:0 inputs 0 to 3
  (first pin), 7:4 the same inputs' second pins, 15:8 inputs 4 to 11, 26:16 the duty, 27 the
  sign. The host can then say for each setting what the inputs did, from the samples alone.
- **Samples inputs 0 to 31**, first pin, with `SWEEP` = 0, at the threshold `DUTY` and `SIGN`.
- **Drives test signals** with `TEST_OUTPUTS` = 1: 1 MHz, 500 kHz, 250 kHz and 125 kHz on PWM
  outputs 0 to 3, for the bench where they are wired to inputs 0 to 3. These are outputs
  (safety class `output`): only on the bench, at the maintainer's yes, and 0 holds them low.
- **Takes its settings from the MCU** (the stream core's start, [gateware/stream](../stream/README.md)).
  The parameters hold until a start comes; then the start's rate and its word for the top
  decide: bits 10:0 the threshold's duty, 11 its sign, 12 the test outputs, 13 sweep
  (`fpga::InputsSetting` in `devices/fnirsi-dla/protocol`). So one build serves every rate
  and threshold, and its defaults are the safe ones: plain sampling at 5 MS/s, duty 384 and
  sign 0 (right for 3.3 V logic), the outputs low. `dla_fw usb3 inputs` sends the start, with
  the test outputs on.

## Files

| File | What it is |
|---|---|
| [`rtl/inputs_top.v`](rtl/inputs_top.v) | the design, on `gateware/stream/rtl/stream_core.v` |
| [`rtl/inputs_sampler.v`](rtl/inputs_sampler.v) | what both designs sample and put out: the inputs, the threshold, the test outputs |
| [`rtl/inputs_memory_top.v`](rtl/inputs_memory_top.v), [`constraints/inputs_memory.fdc`](constraints/inputs_memory.fdc), [`build_memory.tcl`](build_memory.tcl) | the same with every block through the DDR3 (below, "With the memory") |
| [`sim/inputs_tb.v`](sim/inputs_tb.v), [`sim/check.sh`](sim/check.sh) | the check, in sweep mode and plain |
| [`constraints/inputs.fdc`](constraints/inputs.fdc) | the stream design's pins and clocks, the threshold's two pins and all 64 input pins |
| [`build.tcl`](build.tcl) | the build in Pango Design Suite |
| [`PROVENANCE.md`](PROVENANCE.md) | what was looked at |

## Checking it in a simulator

```text
bash gateware/inputs/sim/check.sh
```

It needs Icarus Verilog. The testbench changes the inputs at every clock and checks that each
sample is what was on them two clocks before (in sweep mode with the setting in it), that the
threshold's PWM is high for as many clocks of 2,048 as the setting says, with its sign, and
that the test outputs change every 25, 50, 100 and 200 clocks. The link is not run here: the
core has its own check (`gateware/stream/sim/check.sh`). Seven copies of the design with one
thing wrong each (a register missing, the pins swapped, the duty or the sign wrong, the PWM a
clock long, an output at the wrong rate, the setting left out of the samples) all fail it.

## Building it

```text
mkdir gateware\inputs\build
pds_shell.exe -file gateware/inputs/build.tcl -work_dir gateware/inputs/build
```

The archive for the build server has to hold `gateware/stream`, `gateware/send`,
`gateware/hear` and `gateware/packer` as well. Built on 2026-12-15 with Pango Design Suite 2024.2-SP2: 932
registers, 1,265 LUTs and 3 block RAMs; 1.6 ns to spare in the worse clock. The sweep (as
committed, 5 MS/s) is 763,724 bytes, SHA-256
`7511bd68b35f3a0f10dadbc0137175a47ed9e686d55b5e262da15e9e94618e39`; plain at 25 MS/s,
`DUTY` 384 and `SIGN` 0, `b352dcf3299df37ad04ac7f38f8ae0c38c43be98eb3f426c892a68cf168fb8c7`.

## On a device (2026-12-15)

The maintainer's DLA-32 Plus with PWM outputs 0 to 3 wired to inputs 0 to 3, our firmware
with the relay, the design loaded with `dla_fw load`, then `dla_fw usb3 stay` and
`dla_fw usb3 inputs`, which relays the blocks, decodes them and counts, per input, samples
high and changes. In a sweep each setting is counted from 20 ms after it began.

The sweep at 5 MS/s, 10.75 s, nothing dropped (an excerpt; `a` and `b` are the two pins,
`1000k/40%` a change of a 1 MHz signal sampled every 200 ns):

```text
sign duty  IN0a      IN1a      IN2a      IN3a      | IN0b      IN1b      IN2b      IN3b      | IN4a-IN11a high
   0  224  1000k/40% 500k/50%  low       125k/50%  | 1000k/40% 500k/50%  low       125k/50%  | 00000000
   0  288  1000k/40% 500k/50%  high      125k/50%  | 1000k/40% 500k/50%  high      125k/50%  | 11111111
   0  416  1000k/50% 500k/50%  high      125k/50%  | 1000k/50% 500k/50%  high      125k/50%  | 11111111
   0  544  1000k/60% 500k/60%  high      125k/53%  | 1000k/60% 500k/60%  high      125k/53%  | 11111111
   0  672  high      high      high      high      | high      high      high      high      | 11111111
   1   32  1000k/40% 500k/20%  low       125k/2%   | 1000k/40% 500k/20%  low       125k/2%   | 00000000
   1 1504  1000k/40% 500k/50%  low       125k/50%  | 1000k/40% 500k/50%  low       125k/50%  | 00000000
   1 1824  1000k/40% 500k/50%  high      125k/50%  | 1000k/40% 500k/50%  high      125k/50%  | 11111111
```

(Input 2 was not connected in that run: a wrong cable, found afterwards.)

- **The inputs are sampled.** The three signals that were connected came through at their
  frequencies on their inputs and on no other.
- **Both pins of a pair read the same** at every setting, read as 3.3 V CMOS. Which one the
  threshold works on, if either, does not show this way.
- **A larger duty lowers the threshold, at both signs.** The table shows it: as the duty grows,
  an input reads high more of the time, which is what a falling threshold does to a signal that
  stays the same. With sign 0 the inputs with nothing connected read low up to duty 224 and high
  from 288; the 3.3 V square waves are high 40 % of the time at 224, 50 % at 416, 60 % at 544, and
  always from 672. With sign 1 the slowest square wave is high 2 % of the time at duty 32 and 50 %
  at 1,504, and the open inputs turn high between 1,760 and 1,824.
- **What that says about volts, and what it does not.** With sign 0 the low level of the signals,
  near 0 V, is passed between duty 544 and 672. With sign 1 their high level, near 3.3 V, lies
  close to duty 32. **No voltage was measured**: the levels at the inputs were not measured, and
  the level an open input floats at is not known, so its two points name no voltage. How many
  millivolts a step makes, whether the two signs' steps are the same size, and how far above 3.3 V
  and below 0 V the threshold reaches were open. Measured for sign 0 on 2026-12-27, 4.375 mV a step, in
  [bench/threshold.md](../../devices/fnirsi-dla/bench/threshold.md); the rest is still open.
  (Corrected 2026-12-24: this note said before that with sign 0 a larger duty raises the
  threshold, that sign 1 goes the other way, and that 0 V and 3.3 V lie at about 256 and 600 with
  10 mV a step. The table contradicts the first two, and the third rested on them.)

Plain at 25 MS/s, sign 0, duty 384, after the cable was changed: 71 million samples, nothing
dropped:

```text
IN0  1000k/52%  IN1  500k/52%   IN2  250k/51%   IN3  125k/51%   IN4  high       IN5  high       IN6  high       IN7  high
IN8  high       IN9  high       IN10 high       IN11 high       IN12 high       IN13 high       IN14 high       IN15 high
...
```

All four test signals at their frequencies on inputs 0 to 3, the 28 open inputs steady (high,
at that threshold). 52 % is the sampling grid: 25 samples to a microsecond. That was the last of
four runs from a fresh load each; in the three before it input 2 was still not connected,
and the rest was the same. Afterwards the analyser went back to USB 2 and FNIRSI's design was loaded
again (`dla_fw supply reload`), which leaves the outputs off.

With the settings (2026-12-16): 1,296 registers, 1,629 LUTs and 3 block RAMs; 1.6 ns to
spare; SHA-256 `74407df8…ab6b`.

## On a device with settings (2026-12-16)

Loaded once; `dla_fw usb3 inputs plain 16384 25000000` and `usb3 inputs sweep 16384 5000000`
after it, each with its start. Both ran without a drop: 539 M samples (21.6 s of signal) at
25 MS/s, and 108 M at 5 MS/s in the sweep, which the start switched on. The sweep showed
what it did the day before: open inputs switch between duty 224 and 288 with sign 0. Inputs
0 to 3 did the same as the open ones and showed no test signal. The day before's build, whose
outputs are on by its parameter, sent nothing at all that morning, which it does only when
every input stands still: the test signals did not reach inputs 0 to 3 that morning (the
cables, below).

The first build with the settings sent nothing either, for the same reason: with every input
standing still one run grew without end and no block was ever full. That is why the core now
flushes.

## On a device at 100 MHz (2026-12-16)

The same on the PLL's clock: 1,341 registers, 1,669 LUTs, 3 block RAMs and the PLL; 1.1 ns
to spare; SHA-256 `358f2a81…94a9`. Loaded once: plain at 50 MS/s, 4,303,355,776 samples
(86 s of signal) and nothing dropped, the open inputs steady; then the sweep at 5 MS/s,
whose threshold points came out as before (low to duty 224 with sign 0). The PWM of the
threshold runs at 48.8 kHz now, twice as fast, which the board's filter smooths better; the
points did not move.

Later that day, with the cables from the PWM outputs to inputs 0 to 3 seen to again, the same
build at 50 MS/s with the start's bit for the test outputs set:

```text
IN0  1000k/52%  IN1  500k/51%   IN2  250k/50%   IN3  125k/50%   IN4  high       IN5  high
```

36 million samples, nothing dropped. The build's own parameter holds the outputs low, so
this is the start's bit switching them on, on a device. The sweep at 5 MS/s with them on
gave the points of the day before: the square waves clean at duty 160 and 416 with sign 0,
high from 672.

## With the memory (2026-12-17)

`rtl/inputs_memory_top.v` is the same design with every block through the board's DDR3
([gateware/memory](../memory/README.md), "Blocks through the memory"): what it samples and puts
out is `rtl/inputs_sampler.v`, which both tops share; it samples on the memory's 100 MHz logic
clock (`gateware/memory/rtl/memory_buffer.v`: the memory's clocks, controller, PHY and the
calibration of its reads) instead of the PLL's, and its core has `MEMORY = 1`, so that the
512 MB take up what the link cannot carry at once. A block goes past the memory while it is
empty, and every block does until the memory has calibrated, a few milliseconds after
loading, or if it never does (gateware/memory, "The way past the memory"; with it the design
is build 56 of 2026-12-18, 0.57 ns to spare, `cb3a3950…cbfd`, not yet run on a device). Built with
`build_memory.tcl` and `constraints/inputs_memory.fdc` (the inputs design's pins with the
memory's clocks and pins): 7,712 LUTs, 4,876 registers, every I/O bank in use; 0.33 ns to
spare, SHA-256 `3494bd33…5efe`. Its timing is close enough that the placement matters: the
build server's seeds (several placements, the best kept) are worth asking for; this one came
from the second, the first stopped once it had met.

On a DLA-32 Plus, the inputs open (the cables from the PWM outputs did not reach inputs 0 to 3
that day: the design without the memory, built from the same sources, saw no square wave
either):

| design | rate | samples | dropped |
|---|---|---|---|
| with the memory | 50 MS/s | 4,303,355,774 (86 s) | 0 |
| with the memory | 100 MS/s | 8,601,221,882 (86 s) | 61,470 |
| without | 100 MS/s | 8,602,829,113 (86 s), twice | 61,470 each |
| without, a flush taken with a sample (`2049d0ee…`) | 50 MS/s | 4,303,355,774 (86 s) | 0 |
| without, a flush taken with a sample (`2049d0ee…`) | 100 MS/s | 8,606,711,548 (86 s), twice | 0 |
| with the memory, a flush taken with a sample (`3494bd33…`) | 50 MS/s | 4,299,161,534 (86 s) | 0 |
| with the memory, a flush taken with a sample (`3494bd33…`) | 100 MS/s | 8,598,323,068 (86 s), twice | 0 |

The threshold sweep at 5 MS/s gave the same points through the memory as without it (sign 0:
low to duty 224, high from 288; sign 1: low to 1760, high from 1824). The 61,470 samples at
100 MS/s were the same number with and without the memory, run after run: the core's own,
with a sample in every clock, not the link's. They were the packer's flushes, one every 2^17
clocks, each of which took the place of a sample (65,536 in 86 s, less the 4,096 the window
holds); since the packer takes a flush together with a sample
([gateware/packer](../packer/README.md)), none is dropped.

## Not done

- **Faster than one sample in a clock**: the 1 GS/s of the analyser needs the input
  deserialisers and a faster clock.
- **The threshold in volts, tried with this design**: the voltages are measured on a DLA-32 Plus by now
  ([bench/threshold.md](../../devices/fnirsi-dla/bench/threshold.md)), where the app can set them. The
  DLA-16 Plus is not measured.
- **Which pin of a pair is the one to sample**, if it matters; and the inputs of the
  DLA-16 Plus.
