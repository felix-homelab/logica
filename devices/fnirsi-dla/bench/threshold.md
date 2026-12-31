# Which voltage a threshold setting is

The analyser's threshold is set by a duty (0 to 2047) and a sign. This is the bench session that
measures which voltage each of them gives (#241, slice B2): known voltages on two inputs, a tool
that finds where the inputs flip, and a fit. **It has not been run as written here.** The tool and
the fit are tested on made-up levels.

**What was measured, in a smaller way** (2026-12-27, one DLA-32 Plus, input IN23, one evening): the
[test board](../../../bench/weact-h743/README.md) moved its analogue level until the input switched,
at 10 duties with sign 0. The board knows its level to about 7.5 mV; no multimeter was used.

| Duty | 0 | 64 | 128 | 192 | 224 | 256 | 320 | 384 | 448 | 512 |
|---|---|---|---|---|---|---|---|---|---|---|
| Rising, mV | 2584.5 | 2304.5 | 2024.0 | 1743.5 | 1610.5 | 1466.5 | 1182.5 | 905.5 | 627.5 | 344.5 |
| Falling, mV | 2587.5 | 2307.0 | 2035.0 | 1746.5 | 1607.5 | 1469.0 | 1197.0 | 905.5 | 627.5 | 347.5 |

- The line through them is **2587.1 mV - 4.3747 mV x duty**, at most 2.6 mV from their means. Duty 226
  is the nearest to 1.6 V; it switched at 1605 mV rising and 1597 mV falling.
- There is no hysteresis, but a band of noise of about 20 mV to each side.
- FNIRSI's firmware on the same input agrees with this scale within 20 mV.
- After a change the threshold is within 100 mV of its new level after 13 ms (from duty 384 to 226)
  and after 37 ms (from 2047).
- With sign 1 the input switched above 3.1 V at duty 100.

**Both signs** (2026-12-29, the same analyser and input, 0.2 to 3.1 V on the wire, at most 6 mV from the
lines):

| Sign | Line | Reach over the whole duty, by the line |
|---|---|---|
| 0 | 2.584 V - 4.369 mV x duty | from 2.58 V down, below 0 V from about duty 591 |
| 1 | 9.316 V - 4.382 mV x duty | 9.3 V to 0.35 V |

The inputs settle within 39 ms after the largest jumps, a change of sign among them. A change of sign
alone, at the same voltage, disturbs them for up to 22 ms. The driver waits 100 ms after every change of
duty or sign.

Logica offers -5.1 V to +5.1 V (#431): sign 0 up to 2.58 V, sign 1 from 2.59 V. **Below 0.2 V and above
3.1 V the voltage is calculated from the lines, not measured.** For sign 0 the driver keeps the line of
2026-12-27; at -5.1 V the two lines are 8 mV apart.

### One DLA-16 Plus

Measured by its owner on 2026-12-29 on input IN0, with our firmware and design (sign 0). The voltage came
from the DAC of a small board and was measured by that board's own ADC, not with a multimeter.

| Voltage | Flips at duty | The DLA-32 Plus's line at that duty |
|---|---|---|
| 0.990 V | 356.5 | 1.026 V |
| 1.655 V | 204 | 1.693 V |
| 2.014 V | 121 | 2.055 V |

The line through the three points is **2.541 V - 4.35 mV x duty**, against 2.584 V - 4.369 mV x duty
above: the same slope within 0.5 %, and about 40 mV lower. Whether that is the board, the input or the two
ways to measure is not known. It holds from 0.99 to 2.01 V, for one input of one analyser. A second search
gave the same duties within 1.

**Since 2026-12-31 Logica offers -5.1 V to +5.1 V on this model too** (#431), and 1.6 V, duty 216,
when none is chosen (`BOARD_THRESHOLD_DLA16`). Up to 0.4.0 it kept the duty at 384, which is 0.87 V
by this line.

| Part | What it is |
|---|---|
| Sign 0, 0.99 to 2.01 V | the line above, measured |
| Sign 0, -5.1 to 0.99 V and 2.01 to 2.54 V | the same line, calculated |
| Sign 1, 2.55 to 5.1 V | the DLA-32 Plus's line 40 mV lower (9.276 V - 4.382 mV x duty), calculated: sign 1 was not measured on this model, and that the offset holds for it is assumed |
| Time to settle | the DLA-32 Plus's 100 ms, not measured |

The DLA-16 design takes the same setting word, with the duty and the sign, on the same two pins (E1
and E2): it instantiates the release's module, and its build keeps every constraint but the inputs'.
The threshold chosen in volts has not run on a DLA-16 Plus.

### Still to measure

A known voltage on a wire, and the threshold at which the input switches. Rows are filled in when it
was done, with the date and what the voltage was measured with.

| Voltage on the wire | Sign | Duty by the driver | Duty at which it switched | Off by |
|---|---|---|---|---|
| about -5 V | 0 | | | |
| about -4.5 V | 0 | | | |
| about -3 V | 0 | | | |
| about -1.5 V | 0 | | | |
| about 4.5 V | 1 | | | |
| about 5 V | 1 | | | |

### With the driver

2026-12-29, the same analyser, the threshold chosen in volts. First with 0.35 V to 2.58 V offered (#444):

- 0.35 V and 2.58 V are taken; 0.2 V and 2.7 V are refused.
- 3.3 V reads HIGH and 0 V LOW on all 32 inputs, with no threshold chosen and at 0.5, 0.9, 1.6, 2.0 and
  2.5 V.
- IN23 reads right 50 mV and 100 mV to either side of five thresholds, 20 of 20. At 0.9 V it reads
  1.8 V as HIGH and 0.2 V as LOW.
- The first capture after a change is right from its first sample, 20 of 20.
- A start takes 114 to 124 ms with a changed threshold and 13 to 14 ms with the same one.
- 3.3 V signals at every top rate, at 1.6 V and with none chosen: 0 wrong of about 1.5 million edges.

Then with -5.1 V to +5.1 V (#453):

- -5.1 V and 5.1 V are taken; -5.11 V and 5.11 V are refused.
- IN23 reads right 50 mV and 100 mV to either side of 0.3, 0.35, 2.50, 2.58, 2.59, 2.70, 2.8 and 3.0 V,
  32 of 32. So the change of sign between 2.58 V and 2.59 V does not show.
- At -5.1 V all 32 inputs read HIGH and at 5.1 V all read LOW, each with 0 V and with 3.3 V on the wires.
  With 3.3 V on them they read right at 3.6 V and 4.5 V, with 0 V at -0.3 V and -1.5 V. That shows on
  which side the threshold lies, not where.
- The first capture after a change is right from its first sample, also from -5.1 V to 5.1 V and back
  (20 times) and between 2.58 V and 2.59 V.
- Signals at 1 GS/s on 2 channels and 50 MS/s on 32: 0 wrong of about 819,000 edges.

Still open:

- **Voltages in between are measured on IN23 only.** With the wire at 0 V and at 3.3 V all 32 inputs
  agree within 35 mV.
- **1.8 V logic was tested as a steady level,** not as a fast signal.
- What the session below is for: a second input in another bank, voltages below 0.2 V and above 3.1 V, a
  multimeter, and another DLA-32 Plus.

What the sweep of 2026-12-15 showed ([gateware/inputs](../../../gateware/inputs/README.md)): a larger
duty **lowers** the threshold, at both signs.

## What to have at hand

- The DLA-32 Plus with Logica's firmware, on USB 3, and the image of the **inputs** build of the
  release design (`fast_release_top`, not the pattern build).
- The [logic analyser test board](../../../bench/weact-h743/README.md) with its program. **6 wires** are enough: ground, two from
  its outputs, one from its analogue level and two to share that level.
- A multimeter that shows millivolts. Its error becomes the threshold's error: at 0.5 % that is
  17 mV at 3.3 V.
- A small breadboard and jumper wires, to bring one voltage to two inputs.
- For negative voltages and above 3.3 V: **three 1.5 V cells (AA) in a holder** with a tap after
  each, or three single holders. The board gives nothing below 0 V or above 3.3 V.

| Range | Source | Without it |
|---|---|---|
| 0 V and about 3.3 V | the board's outputs on IN17 and IN18 | |
| 0.5 to 2.8 V | the board's analogue level (PA5) | |
| about -1.5, -3 and -4.5 V | the cells, plus pole on ground | nothing below 0 V is measured, and the fit offers nothing there |
| about 4.5 V | the cells, minus pole on ground | nothing above about 3.3 V is measured or offered |

Three cells do not reach 5 V, and the fit takes a line to hold only 0.1 V past the last voltage that
flipped an input. The whole of -5 to +5 V needs a voltage within 0.1 V of each end, for example
from an adjustable supply whose output is not tied to earth. Whether the threshold reaches 5 V at
all is not known.

## What is safe

- **The analyser's inputs** are rated -40 V to +40 V with 250 kOhm in the maker's
  [manual V1.2](https://www.fnirsi.com.cn/uploads/file1/20260801/8b81a2843d4acfbf252eb971519e60f01785579063046.pdf):
  one figure in the specification table for the DLA-16 Plus and DLA-32 Plus, with the warning that
  more can damage the analyser for good. The manual does not say whether it holds for every input
  at once, for any length of time or with the analyser unpowered, and nobody here has tested it.
  Nothing here goes past 5 V, the end of the threshold range the same table gives (-5 V to +5 V).
- **The test board's pins** are not: a negative voltage or more than 3.3 V must never reach one. **Pull
  the wire at P2 pin 22 out of the board before a cell is connected**, and check that the board's own
  wires to IN16 and IN24 are out as well.
- The cells touch only the analyser's ground and the two inputs. With a 1 kOhm resistor in the
  wire to the inputs a slip shorts nothing; measure on the inputs' side of it.
- The tool switches no output of the analyser on, and does not begin while one is on.

## Wiring

Unpowered, ground first (P2 pin 43, `GND`, to the ground of the analyser's input connector).

1. If all 32 inputs are wired, pull the wires of **IN16** (P1 pin 4, `E0`) and **IN24** (P2 pin 31,
   `E8`), and anything else that feeds them, such as the Arduino's A0.
2. Join IN16 and IN24 on the breadboard, in a row called *level* here. The two are in different
   banks of the FPGA, so a difference between the banks shows.
3. P2 pin 22 (`A5`) to *level*.
4. P1 pin 3 (`E1`) to IN17 and P2 pin 3 (`E2`) to IN18.

## The commands, in order

Logica must be closed: only one program can use the analyser. `fw` stands for
`cargo run --release -p logica-fnirsi-dla --example dla_fw --`.

1. Load the design and go to USB 3:

   ```text
   fw usb3 leave
   fw load <fast_release_top.bin>
   fw usb3 stay
   fw design
   ```

   The first is only needed if the analyser is on USB 3. The last must name the release design,
   without "pattern".
2. In the board's serial terminal: `STOP`, `HELD` (IN17 and IN18 must not be held by
   anything else), `OUT 00060000`, `SET 17 0`, `SET 18 1`, `DAC 500`.
3. Measure IN17, IN18 and *level* against ground **at the analyser's connector**, and give what the
   meter shows, not what was asked for:

   ```text
   fw usb3 threshold t-0500.txt 16=<level> 24=<level> 17=<IN17> 18=<IN18>
   ```

4. The same with `DAC 1200`, `DAC 2000` and `DAC 2800`, a new file each, now with
   `16=<level> 24=<level>` only.
5. **`DAC OFF`, then pull the wire at P2 pin 22.** Minus pole of the cells to ground, plus pole of
   the third to *level*: about 4.5 V. Measure, run, a new file.
6. Turn the cells round: plus pole to ground, *level* to the minus pole after one, two and three
   cells: about -1.5, -3 and -4.5 V. Measure and run each time.
7. Take the cells off. Then the fit, which needs no analyser:

   ```text
   fw threshold fit t-*.txt
   ```

8. If it says that the range ends at a voltage because the other sign was not measured there, put
   the level near that voltage and run once more. The place where the two signs meet is not known
   beforehand. The cells and the DAC never together: the cells off before the DAC's wire goes
   back in, and the wire out before a cell is connected.
9. `STOP` on the board; put the wires of IN16 and IN24 back.

**How long:** about a minute for the file with four voltages and half a minute for the others,
reckoned from the tool's waits and not measured, so 5 minutes of measuring; with the wiring and the
meter, under 15.

If time is left: one voltage again after an hour, and once with `runs 10`. Given to the fit with
the others, they show whether warmth moves the threshold.

## What counts as good

The fit checks this and refuses otherwise, with every reason (exit code 1):

- each flip comes back within 2 duties in its direction;
- each point is at most 50 mV from its sign's line from 0 to 3.3 V, and 100 mV elsewhere;
- each sign flipped at three or more voltages, 0.2 V apart, over at least 1 V;
- an input that never flips is one the line says cannot;
- an input follows a jump within 0.2 s, which is what the tool waits before it reads.

The table of each run says more:

| Column | It means |
|---|---|
| *rising*, *falling* | the duty at which the input flipped as the duty went up, and as it went down. The difference is hysteresis, or a threshold that lags behind |
| *repeats within* | how far the flips of one direction lie apart |
| *noise* | over how many duties the input read neither clearly high nor clearly low |
| *reads high* | *above the flip* is expected at both signs, as a larger duty lowers the threshold |
| *never* | no duty of this sign reaches that voltage |
| *unclear* | several flips or too much noise: look at the wiring, then run again |

## Afterwards

Keep the files, and put them and the fit's output into #241. The fit ends with the values for the
design's report (tag 10). They go into `fast_release` in
[`protocol/src/design.rs`](../protocol/src/design.rs) and into the gateware's report
([gateware/fast](../../../gateware/fast/README.md)), which needs a new build. Only a design that
reports them lets the driver set volts.
