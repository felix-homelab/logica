# The Nucleo on the bench

> **The bench's board until 2026-12-25.** New work uses the
> [logic analyser test board](../../../bench/weact-h743/README.md), with other pins. This page stays as
> the record of how the Nucleo was wired and what was measured with it.

**Stages 1 and 2 are wired and work (2026-12-11): the program reads the FPGA's ID and its
pins over P1 and drives all 32 inputs, and the FPGA pins of all 32 inputs are found. Stage 3
is planned; nothing of it is wired or measured.**

An ST NUCLEO-H723ZG is the board that new bench work is built on. It is wired to the analyser
in three stages, each useful on its own:

| Stage | Wires | What it gives |
|---|---|---|
| 1. [JTAG](#stage-1-jtag) | 5 | Read the FPGA's ID, find which FPGA pin each input goes to, and later load a design of ours without writing it to the flash |
| 2. [Inputs](#stage-2-the-32-inputs) | 33 | A signal generator for all 32 inputs |
| 3. [The rest](#stage-3-outputs-console-and-an-analogue-level) | 7 | Measure the four PWM outputs, read the serial console, set an analogue level |

Only stage 1 is needed to start.

## Why this board and not the Arduino

- Its pins work at **3.3 V**, like the analyser's JTAG port, console and PWM outputs. The
  Arduino UNO R4 of [README.md](README.md) has 5 V pins and would need level shifters there.
- It has enough pins for **all 32 inputs**. The Arduino drives 18.
- It needs only its USB cable to the computer: that carries the commands and takes a new
  program by drag and drop.

The Nucleo takes the Arduino's place on the inputs. Both boards must never drive the same input.

## Rules before connecting anything

1. Set jumper **JP5** on the Nucleo to `3V3`. The board can also run at 1.8 V.
2. Connect **ground first**, with both boards unpowered.
3. Connect **signals and ground only**, never a supply pin. The `3V` pin of P1 stays open.
4. **One driver per line.** Where a line has two possible sources below, plug in one.
5. Before wiring P1 and P5, **measure each of their pins** against ground with the analyser
   running. They are expected to carry 3.3 V signals; nobody has measured it.

Connector and pin numbers are the ones printed on the Nucleo (CN7 to CN10). The last column is
the microcontroller's own name for the pin, which the program uses.

Finding the four connectors, on the maintainer's board (marked `NUCLEO-H723ZG`, `NUH723ZG$AT2`,
`MB1364E`; from their photo of 2026-12-10), held with the two USB sockets of the short edges
left and right and the ST-LINK part on the right:

| Connector | Where | Printed beside it |
|---|---|---|
| CN8, 16 pins | top right | `IO`, `SDMMC` |
| CN9, 30 pins | top left | `SAI_B`, `SAI_A`, `USART` |
| CN10, 34 pins | bottom left | `TIMER`, `QSPI`, `ADC_IN` |
| CN7, 20 pins | bottom right | `SPI_B`, `I2S_B`, `I2S_A` |

The printed words name what ST meant the pins for; here they are used as plain pins. Which end
of a connector is pin 1 cannot be read from the photo: take it from the marking on the board.

## Stage 1: JTAG

| P1 on the analyser | Nucleo connector | Pin | Microcontroller | Direction |
|---|---|---|---|---|
| `GND` | CN8 | 11 | | |
| `TCK` | CN8 | 2 | PC8 | to the analyser |
| `TMS` | CN8 | 4 | PC9 | to the analyser |
| `TDO` | CN8 | 8 | PC11 | from the analyser |
| the unlabelled pin (`TDI`) | CN8 | 6 | PC10 | to the analyser; **connect it only in step 2 below** |

A 100 ohm resistor in each of the four signal wires is a precaution, not a need: it does not
disturb the signals and it limits the current if a wire ends up on the wrong pin. The first
run was wired without them. P1 has no header fitted, and a jumper pin in a bare hole makes
poor contact: on the first run the TDI wire did not touch until it was reseated.

Seen from the back of the board, with the USB socket at the top, P1 is at the left edge, in
the same order from top to bottom as on the front: `3V`, TDI, `TDO`, `TCK`, `TMS`, `GND`.

The unlabelled pin is TDI, the data input: the author of the open firmware project confirmed
it to the maintainer (reported 2026-12-10, [hardware.md](../docs/hardware.md#the-board)), and
the test of step 2 passed on our board. The test costs nothing, so the port is still brought
up in steps:

1. **Read the ID**, with the unlabelled pin left open. After a reset of the port the FPGA sends
   its ID without being asked, so this needs only TCK, TMS and TDO. The answer is known: the
   lower 28 bits are `0x0303899` ([FIRMWARE.md](../docs/FIRMWARE.md)). It proves those three
   wires and that the port is switched on. It says nothing about the unlabelled pin.
2. **Prove the data input.** Connect the unlabelled pin. The ID comes out of a register that
   only passes bits through, so whatever is sent into the data input comes out of TDO right
   behind the 32 bits of the ID. If a pattern sent in comes back, the pin is TDI. Nothing in the
   FPGA changes during this test, whatever the pin really is. A data input idles high when
   nothing drives it, so the pin should have read high in rule 5.
3. **Read the pins.** One JTAG instruction, `SAMPLE`, reads the state of every FPGA pin and
   changes nothing. Drive one input, see which bit changes, and look up which pin that bit is.
   Which bit is which pin comes from Pango's description of the part (a BSDL file,
   [fpga-design.md](../docs/fpga-design.md#the-jtag-port-pangos-description-of-the-part)).
4. **Load a design**, later. See [Loading a design over JTAG](#loading-a-design-over-jtag).

Two limits:

- **Use only the instructions that read.** JTAG also has instructions that drive the FPGA's
  pins from outside (`EXTEST`). With the memory and the MCU connected to those pins, that could
  do damage. The program must not offer them.
- **Step 3 may not show the inputs.** The boards have no comparator parts
  ([hardware.md](../docs/hardware.md#the-dla-32-plus-board)), so the FPGA probably compares each
  input with the threshold itself, on a pair of pins. `SAMPLE` reads each pin of the pair on its
  own, and the level there may never look like a clear 0 or 1. If so, the pins are found with a
  small design of our own that reports what it sees.

## Stage 2: the 32 inputs

One wire per input, to the analyser's input connector, and one ground wire (CN9 pin 12). No
resistors: they would slow the edges.

| Input | Nucleo connector | Pin | Microcontroller | Note |
|---|---|---|---|---|
| IN0 | CN9 | 25 | PD0 | or the analyser's P0, see below |
| IN1 | CN9 | 27 | PD1 | or the analyser's P1 |
| IN2 | CN8 | 12 | PD2 | or the analyser's P2 |
| IN3 | CN9 | 10 | PD3 | or the analyser's P3 |
| IN4 | CN9 | 8 | PD4 | |
| IN5 | CN9 | 6 | PD5 | |
| IN6 | CN9 | 4 | PD6 | |
| IN7 | CN9 | 2 | PD7 | |
| IN8 | CN10 | 18 | PE8 | |
| IN9 | CN10 | 4 | PE9 | check first, see below |
| IN10 | CN10 | 24 | PE10 | |
| IN11 | CN10 | 6 | PE11 | |
| IN12 | CN10 | 26 | PE12 | |
| IN13 | CN10 | 10 | PE13 | |
| IN14 | CN10 | 8 | PE14 | |
| IN15 | CN10 | 30 | PE15 | |
| IN16 | CN9 | 21 | PF0 | or the analogue level, stage 3 |
| IN17 | CN9 | 19 | PF1 | |
| IN18 | CN9 | 17 | PF2 | |
| IN19 | CN7 | 20 | PF3 | |
| IN20 | CN10 | 7 | PF4 | check first |
| IN21 | CN10 | 9 | PF5 | check first |
| IN22 | CN10 | 11 | PF6 | check first |
| IN23 | CN9 | 26 | PF7 | |
| IN24 | CN10 | 33 | PE0 | |
| IN25 | CN9 | 30 | PG1 | |
| IN26 | CN10 | 25 | PE2 | check first |
| IN27 | CN9 | 22 | PE3 | |
| IN28 | CN9 | 16 | PE4 | |
| IN29 | CN9 | 18 | PE5 | |
| IN30 | CN10 | 28 | PE6 | check first |
| IN31 | CN10 | 20 | PE7 | |

- **"Check first"** (six pins): on the Nucleo these reach the connector through a solder bridge
  that can also be set another way, and the manual did not let us read how a new board is set.
  Before using one, check with a continuity tester that the connector pin really goes to that
  microcontroller pin.
- **IN0 to IN3 have two possible sources.** The checks of [README.md](README.md) need them fed
  by the analyser's own PWM outputs (P0 to IN0, and so on). The pin search and patterns on all
  32 channels need them fed by the Nucleo. Plug in one or the other.
- **Why these pins:** inputs that sit on the same port (the letter in the microcontroller's
  name) can be changed at exactly the same instant. IN0 to IN7 are one such group, IN16 to IN23
  another, and IN8 to IN15 with IN24 to IN31 a third, except IN25. IN25 is on another port
  because the pin that would fit, PE1, is the Nucleo's own LED.

## Stage 3: outputs, console and an analogue level

**The four PWM outputs**, so the Nucleo can measure them with a clock that is not the
analyser's. These Nucleo pins only listen, so the wires can stay in while P0 to P3 also feed
IN0 to IN3.

| Analyser | Nucleo connector | Pin | Microcontroller |
|---|---|---|---|
| P0 | CN10 | 21 | PD12 |
| P1 | CN10 | 19 | PD13 |
| P2 | CN7 | 16 | PD14 |
| P3 | CN7 | 18 | PD15 |

**The serial console** (P5), for the log of our own firmware later.

| P5 on the analyser | Nucleo connector | Pin | Microcontroller |
|---|---|---|---|
| `GND` | CN7 | 8 | |
| `TX` | CN7 | 11 | PC7 |
| `RX` | leave open | | |

`RX` stays open because nobody knows what FNIRSI's firmware does with a byte it receives. When
our own firmware listens there, it goes to CN7 pin 1 (PC6). The speed of the console is not
known yet.

**An analogue level**, for threshold tests: CN7 pin 17 (PA4) to IN16, **in place of** the wire
from CN9 pin 21. It reaches 0 to about 3.3 V; the analyser's threshold goes from -5 V to +5 V,
so only that part of the range can be tested. Its accuracy depends on the Nucleo's own 3.3 V
supply, which has to be measured before a level is trusted. The session that uses it, with cells for
the voltages the Nucleo does not have, is [threshold.md](threshold.md).

## Acceptance run

The test Z1 of issue #241: the Nucleo drives known signals on the inputs for hours, and
[`dla_accept`](../driver/examples/dla_accept/main.rs) captures them through Logica's driver and
checks every wired input. **Nothing of it has run on hardware:** the checker is tested on
made-up captures; the `PAT` commands have not been compiled.

### The signals

Time on the Nucleo is a *step*. The level of each input at step `k` follows from the start value
alone, so the computer works out the same levels
([`pattern.rs`](../driver/examples/dla_accept/pattern.rs), [`pattern.h`](nucleo/dla_bench/pattern.h)).
Step 0 raises every driven input, after 100 ms of all low. The first second is busy on every
input whatever the kind: that is where the checker learns how fast the two clocks run against
each other.

| Kind | After the first second |
|---|---|
| `busy` | every input at random, anew at each step |
| `slow` | the same, a new value every 64 steps |
| `burst` | 1,024 busy steps, then held until step 65,536 comes round |
| `one<n>` | only INn at random, the others low (`one0` with one wire) |
| `rare` | all low, but every 5 s each input pulses for 4 steps, IN0 first: the events for a trigger |

TIM1 and DMA write the ports, so no interrupt shifts an edge. The inputs lie on four ports (D:
IN0-7; E: IN8-15, IN24, IN26-31; F: IN16-23; G: IN25). The inputs of one port switch together;
the ports are served one after the other. How far apart is **not measured** (tens of
nanoseconds are expected). The checker allows 500 ns (`--tolerance-ns`) and its summary says
where each port's edges really were.

### Wiring

Unpowered, JP5 on `3V3`, the [rules](#rules-before-connecting-anything) above. **Ground first:**
CN9 pin 12 to the ground of the analyser's input connector. Nothing of the analyser's PWM
outputs goes to an input the Nucleo drives.

- **One wire:** CN9 pin 25 (PD0) to IN0.
- **All 32:** the table of [stage 2](#stage-2-the-32-inputs), IN0 to IN31.

### The commands, in order

1. Build the sketch and copy the `.bin` onto the Nucleo's drive.
2. Start the analyser with Logica's firmware and the capture design, on USB 3
   ([gateware/fast](../../../gateware/fast/README.md)).
3. Open the Nucleo's serial port at 921600 baud, for example
   `screen /dev/cu.usbmodem<number> 921600`. What is typed is not shown; the reply is.
4. In it: `PING`, then `HELD` (before anything is driven: a set bit means another driver on that
   line, so find it first), then `OUT 00000001` for one wire or `OUT ffffffff` for all.
5. On the computer, in a second terminal, the checker with the same kind, rate and start value
   as the pattern will have:

   ```text
   cargo run --release -p logica-fnirsi-dla --example dla_accept -- busy 100000 1 --wired 1 --seconds 300 | tee accept.log
   ```

   Without `--wired`, every captured channel is checked. `--channels` (32) and `--rate`
   (50,000,000) choose the mode, for example `--channels 8 --rate 250000000`.
6. When it says `Capturing`, in the serial terminal: `PAT busy 100000 1`.
7. When it has ended: `PAT STOP`, `STOP`.

**First the short run**, five minutes each of `busy`, `slow`, `burst`, `one0` and `rare`, first
with one wire, then with all 32. Each must end in `PASSED`. **Then the long one**: the same
command with `--seconds 43200` (12 h).

For a trigger: `PAT rare 100000 1` first, then the checker with `rare 100000 1 --trigger`. It
waits for a rising edge on the first wired input and checks from there.

### Reading the result

A line a minute of signal says the steps judged, how far the clocks are apart and the counts so
far; faults are listed as they are found (the first 40). At the end each wired input has a line,
then the held, missing and doubled stretches, then the verdict.

| It says | It means |
|---|---|
| steps *wrong* | the level at the middle of a step was not the pattern's, or an edge too many |
| edges *out of place* | the right edge, further from its step than the tolerance |
| *not connected* | not one edge on that input |
| *carries the signal of INj* | two wires are swapped |
| *held* | no edge where some were due: what a drop looks like. An error unless the analyser reports at least as many places and samples |
| *missing*, *doubled* | the pattern goes on elsewhere: samples left out of the capture, or sent twice, with about how many |
| *not found* | the next edges are nowhere within 65,536 steps: check kind, rate and start value |

`PASSED`, exit code 0: nothing wrong and nothing dropped. `FAILED`, 1. Exit code 2: the only
fault is a drop the analyser reported.

What it cannot see: the analyser says how much it dropped but not where, so held stretches are
matched to its report by their number and length; a missing or doubled stretch shorter than the
tolerance passes for jitter; `rare` repeats every 5 s, so a stretch of exactly that length is
invisible in it (and `slow` and `burst` hold still for long). A capture that a firmware's relay
ends early is `FAILED` with the count of samples it reached.

## Loading a design over JTAG

A design loaded over JTAG lives in the FPGA only until the analyser is switched off. The flash
keeps its known good image, so off and on brings the analyser back. That is what makes it the
safe way to try a design of ours.

**The loader works: it loaded our blink design on 2026-12-11** (below, "What has been
measured"). `JTAG LOAD` in the bench
program resets the FPGA, shifts the configuration data in and wakes the design; the steps and
where they come from are in
[fpga-design.md](../docs/fpga-design.md#loading-over-jtag-pangos-guides). The host side is
[`nucleo/load-design.ps1`](nucleo/load-design.ps1):

```text
powershell -File devices/fnirsi-dla/bench/nucleo/load-design.ps1 -File <design.bin>
```

It takes the `.bin` file Pango Design Suite writes next to the `.sbit` file, and sends it in
blocks of 4096 bytes, each with a CRC-32 that the Nucleo checks before it shifts the block in.
A load of the 763,724 bytes takes 14 seconds: the design's bits go out at about 1.1 MHz, with
direct writes to the port instead of the careful clock of the other commands. `-Slow` (`JTAG
LOAD <bytes> SLOW`) shifts at that careful 100 kHz instead and takes 72 seconds; it is for
wiring the fast clock is too much for. A load that arrives damaged does not start: the FPGA
checks the design's own checksum and the loader then says so.

Before a load:

- **Read what the design does with every pin**, the ones it names and the ones it does not
  (the design's README). The loader checks the wire and the part; it knows nothing about the
  design.
- **Run `STOP` or `HELD` first** if the Nucleo drives inputs: one driver per line holds for a
  new design too.
- **A load that fails leaves the FPGA without a design**, all pins let go, with FNIRSI's
  firmware still running beside it. Switch the analyser off and on.

**The FPGA has no power while the analyser waits in our bootloader** (measured 2026-12-13,
[below](#who-loads-the-fpga-2026-12-13)): the JTAG port does not answer there, so a design
cannot be loaded over JTAG in that state. FNIRSI's firmware switches the FPGA on when it
starts.

What is not known yet:

- **What FNIRSI's firmware does when the design beside it changes.** It would talk to our
  design as if it were FNIRSI's. That is harmless for a first design that only blinks the LED;
  anything that talks to the MCU needs our own firmware.

Pango Design Suite will not use the Nucleo as its cable; the suite's own load button and signal
viewer need Pango's cable. Its conversion into an SVF file ("Generate Chain Svf File") refuses
this part: it is for Pango's CPLDs only (the maintainer's try, 2026-12-11). An image that is to
stay is written to the flash over USB by our bootloader.

JTAG was the only way until our own MCU firmware did it: since 2026-12-14 that loads an image
it receives over USB, with the case closed
([firmware/README.md](../../../firmware/README.md#what-will-be-asked-of-it)).

## What the Nucleo cannot do

- Pull the analyser's USB plug, for a hot-unplug test.
- Give an exact voltage or frequency: its supply and its clock are ordinary ones and are not
  calibrated.

## The program

[`nucleo/dla_bench`](nucleo/dla_bench/dla_bench.ino) is a sketch for the STM32 Arduino core
(board "Nucleo-144", part "Nucleo H723ZG"). It builds with version 3.1.0 of that core and is
installed by copying the built `.bin` onto the drive the Nucleo shows on the computer. The
commands marked "not run" below have not been tried. It takes one command per line on the ST-LINK's serial port at
921600 baud (115200 until 2026-12-11) and answers one line, `OK ...` or `ERR ...`, like the Arduino sketch
([README.md](README.md#the-sketch)).

| Command | What it does |
|---|---|
| `PING`, `ID` | says it is there |
| `JTAG ID` | step 1: reads the FPGA's ID and says whether it is the PGL22G's |
| `JTAG TDI` | step 2: proves the data input, and drives that wire from then on |
| `JTAG WIRE` | says what holds the TDI wire while nobody drives it, by reading it against the Nucleo's own weak pull-down and pull-up: high both times means connected, following the pulls means no contact |
| `JTAG IRLEN` | measures how long the FPGA's instruction register is; refuses before `JTAG TDI` has passed |
| `JTAG SAMPLE` | step 3: the state of every FPGA pin, as 494 characters `0` or `1` |
| `JTAG FIND <n>` | step 3: toggles INn twelve times and names the cells that follow it |
| `JTAG STATE` | the ten state bits the FPGA shows whenever an instruction is loaded; sends the ID instruction, which changes nothing |
| `JTAG LOAD <bytes>` | **replaces the design in the FPGA** with the data that follows, until the next power-up (above). `SLOW` after the number shifts at 100 kHz |
| `JTAG RESET`, `JTAG OFF` | resets the port; lets go of its pins |
| `OUT <hex>` | which inputs the Nucleo drives, bit n for INn; all others are left alone |
| `HELD` | looks for another driver on the inputs the Nucleo does not drive, by reading each against the Nucleo's own weak pull-up and pull-down; run it before `OUT`. It drives nothing |
| `SET <n> <0 or 1>`, `SETM <hex>`, `ALL0` | levels on the driven inputs (`SET` and `ALL0` not run) |
| `PAT <kind> <steps/s> <start value>` | drives the pattern of [`pattern.h`](nucleo/dla_bench/pattern.h) on the inputs `OUT` named, until stopped ([Acceptance run](#acceptance-run)); **not compiled, not run** |
| `PAT STOP`, `PAT STATUS` | ends it, the inputs going low; the steps computed and the late refills. `OUT`, `SET`, `SETM`, `ALL0`, `STOP` and `JTAG FIND` end it too |
| `DAC <mV>`, `DAC OFF` | a steady level of 200 to 3,100 mV on PA4 for IN16 and IN24 ([threshold.md](threshold.md)), about as exact as the board's 3.3 V supply; refused while `OUT` names either input, and `OUT` refuses them while it is on. `DAC OFF` and `STOP` let go of the pin; **not compiled, not run** |
| `STATUS`, `STOP` | what is driven; let go of everything |

### What has been measured

2026-12-11, one DLA-32 Plus started normally, the five wires of stage 1 without resistors,
Windows 11:

- `JTAG ID`: `OK ID 20303899: the PGL22G, revision 2`, the same on every read.
- `JTAG TDI`: with the TDI wire not touching, the FPGA returned all ones behind the ID and the
  command refused; `JTAG WIRE` read 0 against the pull-down and 1 against the pull-up. With the
  wire reseated, `JTAG WIRE` read 1 both times and both patterns came back behind the ID.
- `JTAG IRLEN`: 10, as Pango's description says.
- `JTAG SAMPLE`, twice: 494 bits each time, differing in a few places, as pins that carry
  signals would. Through `bsdl-cells.mjs`: `CFG_DONE` reads 1, 46 pins are driven by FNIRSI's
  design and 194 are inputs. The readouts are not kept here.
- `JTAG FIND 4`, with IN4 wired to CN9 pin 8 and `OUT 00000010`: `OK FIND 4 cell 367 cell 369`,
  the same twice. By Pango's file those are the pads `R1_PAD23` and `R1_PAD22`, the pins
  **K17 and K18**, neighbours in bank R1. Both follow the input the same way round, neither
  inverted. So the pin search works with `SAMPLE` on FNIRSI's design, and an input reaches the
  FPGA on two neighbouring pins, as the open project's `input_p` and `input_n` suggest
  ([fpga-design.md](../docs/fpga-design.md)). Both read the same level because both are
  plain inputs to the same signal: the open design gives both the 3.3 V input standard. The
  threshold in force was whatever the analyser had, and the input was driven with 0 V and
  3.3 V. `JTAG FIND` on an input
  that `OUT` does not name refuses, as meant.
- All 32 inputs wired as in the stage 2 table, `OUT ffffffff`, `JTAG FIND` for each: 31 found
  their pair of pins, each a pair of neighbouring pads in bank R1 or R2 with both pins
  following the input the same way round; the table is in
  [fpga-design.md](../docs/fpga-design.md#the-inputs-of-the-dla-32-plus). IN27 found no cell at
  first: its wire made no contact. Reseated, it found its pair too, and `SETM 08000000` and
  `f7ffffff` read as that in captures. The six "check first" pins are all connected at
  their CN10 positions on this Nucleo.
- `HELD` before driving: no line held on the first run. On the second it reported IN31 held
  low, which was a wire on the wrong pin; the search ran without IN31 until that was fixed.
- The channels in the software, with all 32 inputs driven and the driver example
  `dla_levels` (`cargo run --release -p logica-fnirsi-dla --example dla_levels`; one Buffer
  capture of 32 channels at 1 MS/s, 100,000 samples, threshold 1.65 V, the analyser opened
  anew each time). 272 captures: a walking one over all 32 inputs five times, a walking zero
  twice, and twelve patterns that give each channel its own code four times. **198 read
  exactly the pattern that was driven, with every channel steady; 74 read the pattern of the
  capture before; none read anything else.** So input n at the connector is channel n in the
  software, for all 32. (IN27 read low until its wire was reseated.)
- **About one capture in four returns the data of the capture before** (74 of 272; the
  finding above, counted). The levels had been steady for more than half a second before
  each capture started, and a wrong capture never showed anything but the previous pattern,
  so the samples are old ones, not noise. In such a capture some channels are also neither
  low nor high throughout, always the same ones when the old pattern was all low (CH0, 1, 3,
  7 to 11, 13 to 15, 17), as if a fixed word stood among the samples. Seen on Windows 11 with
  WinUSB, with FNIRSI's firmware. It is the Buffer filler read as the next capture: after a
  short capture it arrives about a second later, after the previous process had stopped reading,
  and the next open read it as its own first samples (reproduced on macOS 27.3, Apple M5, on
  2026-12-12 with PWM0-3 wired to IN0-3 instead of the Nucleo, about one capture in 40). The
  driver now reads the filler before it lets go of the analyser (#44), so the next open starts
  clean; the analyser kept open between captures was fresh in 20 of 20. The Windows bench has
  yet to repeat these runs with the fix.
- The analyser stayed on USB throughout, and captures ran with all wires in.

How it keeps to the rules above:

- **After a reset it drives nothing.** Every pin towards the analyser is an input until a
  command asks. `OUT` names the driven inputs one by one, so IN0 to IN3 and IN16 stay free for
  their other source: `OUT fffefff0` drives all inputs except those five.
- **All of it only reads, except `JTAG LOAD`**, which resets the FPGA and loads a design. That
  command refuses unless the data-input test passes and the ID is the PGL22G's.
- **It has no command that sends a JTAG instruction of the host's choosing.** `JTAG LOAD` sends
  four fixed ones (`JRST`, `CFGI`, `JWAKEUP`, `IDCODE`); `JTAG STATE` sends `IDCODE`. `JTAG ID` and
  `JTAG TDI` use the register a reset selects; `JTAG IRLEN` ends with the one instruction that
  is the same on every JTAG device and does nothing (`BYPASS`); `JTAG SAMPLE` and `JTAG FIND`
  send `SAMPLE`, which only reads.
- **It guards against `EXTEST`, whose code is one bit away from `SAMPLE`'s.** `SAMPLE` is sent
  only right after the data-input test has passed again. And the data sent in behind it says
  "output off" for every pin, so if the instruction ever did arrive as `EXTEST`, the FPGA
  would let go of its pins, not drive them, until the reset that follows. The analyser would
  then need switching off and on; that this is all that happens rests on Pango's description
  and has not been tried.

**From a cell to a pin.** [`nucleo/bsdl-cells.mjs`](nucleo/bsdl-cells.mjs) looks the answer up
in your own copy of Pango's file, which is not in this repository:

```text
node devices/fnirsi-dla/bench/nucleo/bsdl-cells.mjs <path>/PGL22G_MBG324.bsm cells 461 15
node devices/fnirsi-dla/bench/nucleo/bsdl-cells.mjs <path>/PGL22G_MBG324.bsm sample <the 494 characters>
```

The first form names the pad and the pin of each cell. The second lists every pin of one
`JTAG SAMPLE` reply with its level and whether the FPGA drives it, which also shows what
FNIRSI's design uses as outputs. Both forms have run, the second on readouts from the
analyser.

Not in it yet: measuring the PWM outputs, the console, and the protocols of
the Arduino sketch.

It keeps off the pins the Nucleo uses itself: the LEDs (PB0, PE1, PB14), the button (PC13), the
serial port to the computer (PD8, PD9), USB (PA9 to PA12) and Ethernet (PA1, PA2, PA7, PB13,
PC1, PC4, PC5, PG11, PG13).

**The state bits (2026-12-11).** With FNIRSI's design running, `JTAG STATE` reads `0001110001`
every time (three readings, one of them after a `JTAG SAMPLE`). By the layout Pango documents
for its CPLDs that is: wake-up over, `INIT_FLAG_N` high, initialised, nothing else set, and the
`01` every JTAG device ends with. It is what a running design should show, so the layout
seems to hold for this part. The loader waits for the `INIT_FLAG_N` bit and judges a load by
the wake-up bit.


**The first load (2026-12-11).** `load-design.ps1` loaded `blink_top.bin`, our blink design as
built by the maintainer, into the DLA-32 Plus with FNIRSI's firmware running, on the first
try. The state bits read `0001110001` before, `0000110001` once the FPGA was reset and ready
(wake-up no longer over), and `0001110001` after the wake-up. Eight `JTAG SAMPLE` readouts
afterwards show:

- **The FPGA drives exactly the eleven pins the design names, and A7.** The seven outputs that
  are to stay low read low every time. P8 and U4, which FNIRSI's design drove, are inputs now.
  A7 is driven high as before, so it is the part's own doing and not a design's; what it is
  for is still open.
- **The light's three pins step:** red, green, green, blue, off, off, red, green over the
  eight readouts, never two colours at once. That is the design's order.
- `CFG_DONE` reads high.

So Pango's steps for its CPLDs hold for the PGL22G, the high bit of each byte goes first, and
the suite's `.bin` file is what to send. Not looked at: what FNIRSI's firmware made of it, and
the pins the design does not name (built with "Unused IO Status" `UNUSED`; the suite's other
choices are `PULLUP`, `PULLDOWN` and `KEEPER`).


**The faster loader (2026-12-11).** The first load took 132 seconds, at 115200 baud, blocks of
1024 bytes and 100 kHz. With 921600 baud, blocks of 4096 bytes and the fast clock, five loads
of the blink design in a row took 14 seconds each at a measured 1130 kHz, and each ended with
the FPGA reporting a running design. One load at a measured 2543 kHz worked too (11 seconds);
the slower setting was kept for margin on jumper wires. One `SLOW` load: 95 kHz, 72 seconds.


### Who loads the FPGA (2026-12-13)

The same DLA-32 Plus, with our bootloader and FNIRSI's firmware 1.1, the five wires of stage
1. The analyser was sent into the bootloader (`dla_boot enter`), read over JTAG there, and
sent back (boot selection 0 and restart) while the Nucleo read the ID, the state bits and
`SAMPLE` about every 25 ms. Done twice; the second run gave 349 readouts, 73 of them before
the FPGA was configured. Only reading instructions were used.

- **In the bootloader the JTAG port does not answer:** `JTAG ID` reads all zeros, TDO stays
  low. The FPGA has no supply there. Our bootloader does nothing with the FPGA, so it is the
  firmware that switches it on.
- **When FNIRSI's firmware starts, the FPGA answers at once and is not configured:** state
  bits `0000110001` (`INIT_FLAG_N` high, initialised, no wake-up), `CFG_DONE` low. One readout
  before that the ID read all ones.
- **About 1.85 s later it is configured:** state bits `0001110001`, `CFG_DONE` high (1.86 s
  in the first run, 1.85 s in the second).
- **In those 1.85 s the FPGA fetches its image itself, one bit at a time.** Of the 240 pins
  it drives three: **C9**, which reads high in half of the readouts, as a clock does; **B8**,
  low throughout, as a chip select does; and A7, high, which it drives under every design.
  One input carries data: **A4** reads high in 10 of 73 readouts, as the data of an image
  that is mostly zeros would. No other pin changes but B15, the oscillator, and A15, which
  goes high 0.13 s after the start and stays. Eight data lines and a clock from the MCU,
  which the image's marker for an 8-bit bus suggested, are not there.

So the FPGA loads itself from U38 as the master of a serial flash bus (Pango's "Master SPI",
UG020005, 2.2), every time the firmware gives it power, and the MCU feeds it nothing. The
three pins are not named in [pinout.md](../docs/pinout.md) yet. Not seen: the line that
carries the read command to the flash, which is active only for the first few clocks.

On this computer the bootloader's USB device is bound to WCH's driver, not to WinUSB, so the
flasher could not open it. The two commands that bring the analyser back were sent through
WCH's installed driver library instead. After the restart FNIRSI's firmware came up on a
USB 2 link.

## Sources

- ST's user manual UM2407, revision 6, "STM32H7 Nucleo-144 boards (MB1364)": the connector pin
  numbers, the 3.3 V level, JP5 and the pins the board uses itself.
- The pin table of the STM32 Arduino core for this board (`variant_NUCLEO_H723ZG`), as a second
  source for which microcontroller pin is at which connector position. The two agree.
- [hardware.md](../docs/hardware.md) for P1, P5 and the boards; [README.md](README.md) for the
  inputs' ratings (-40 V to +40 V) and the existing bench.
