# The Nucleo on the bench

**Planned. Nothing here is wired or measured yet. The first program is written but has never
been built or run.**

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
| the unlabelled pin | CN8 | 6 | PC10 | to the analyser; **connect it only in step 2 below** |

Put a 100 ohm resistor in each of the four signal wires. It does not disturb the signals and it
limits the current if a pin is not what we think.

The unlabelled pin is **presumed** to be TDI, the data input, because the other three JTAG
signals are labelled beside it. That is a guess, so the port is brought up in steps:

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
supply, which has to be measured before a level is trusted.

## Loading a design over JTAG

A design loaded over JTAG lives in the FPGA only until the analyser is switched off. The flash
keeps its known good image, so off and on brings the analyser back. That is what makes it the
safe way to try a design of ours. What has to be found out first:

- **How the design is sent.** Either Pango Design Suite can write the loading steps into a file
  that a program of ours plays, or the steps are taken from Pango's configuration guide
  (UG020005). The suite can convert a bitstream into an SVF file, the usual form of such a
  file (the maintainer's report, 2026-12-10); a player for it is not written.
- **Whether the FPGA is powered.** The MCU switches the FPGA's supply and reset
  ([mcu-firmware.md](../docs/mcu-firmware.md)). Whether it is on while the analyser waits in
  our bootloader is not known.
- **Which firmware runs beside it.** FNIRSI's firmware would talk to our design as if it were
  FNIRSI's. That is harmless for a first design that only blinks the LED or reports pins;
  anything that talks to the MCU needs our own firmware.
- **How long a load takes.** An image is about 750 KiB.

Pango Design Suite will not use the Nucleo as its cable; the suite's own load button and signal
viewer need Pango's cable. An image that is to stay is written to the flash over USB by our
bootloader.

JTAG is the way until our own MCU firmware exists. After that the firmware is to load an image
it receives over USB, with the case closed
([firmware/README.md](../../../firmware/README.md#what-will-be-asked-of-it)).

## What the Nucleo cannot do

- Pull the analyser's USB plug, for a hot-unplug test.
- Give an exact voltage or frequency: its supply and its clock are ordinary ones and are not
  calibrated.

## The program

[`nucleo/dla_bench`](nucleo/dla_bench/dla_bench.ino) is a sketch for the STM32 Arduino core
(board "Nucleo-144", part "Nucleo H723ZG"). **It has not been built or run**: there was no
build tool where it was written. It takes one command per line on the ST-LINK's serial port at
115200 baud and answers one line, `OK ...` or `ERR ...`, like the Arduino sketch
([README.md](README.md#the-sketch)).

| Command | What it does |
|---|---|
| `PING`, `ID` | says it is there |
| `JTAG ID` | step 1: reads the FPGA's ID and says whether it is the PGL22G's |
| `JTAG TDI` | step 2: proves the data input, and drives that wire from then on |
| `JTAG IRLEN` | measures how long the FPGA's instruction register is; refuses before `JTAG TDI` has passed |
| `JTAG SAMPLE` | step 3: the state of every FPGA pin, as 494 characters `0` or `1` |
| `JTAG FIND <n>` | step 3: toggles INn twelve times and names the cells that follow it |
| `JTAG RESET`, `JTAG OFF` | resets the port; lets go of its pins |
| `OUT <hex>` | which inputs the Nucleo drives, bit n for INn; all others are left alone |
| `SET <n> <0 or 1>`, `SETM <hex>`, `ALL0` | levels on the driven inputs |
| `STATUS`, `STOP` | what is driven; let go of everything |

How it keeps to the rules above:

- **After a reset it drives nothing.** Every pin towards the analyser is an input until a
  command asks. `OUT` names the driven inputs one by one, so IN0 to IN3 and IN16 stay free for
  their other source: `OUT fffefff0` drives all inputs except those five.
- **It has no command that sends a JTAG instruction of the host's choosing.** `JTAG ID` and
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
FNIRSI's design uses as outputs. This script has run against Pango's file; the commands that
feed it have not run.

Not in it yet: loading a design, measuring the PWM outputs, the console, the analogue level,
and the patterns and protocols of the Arduino sketch.

It keeps off the pins the Nucleo uses itself: the LEDs (PB0, PE1, PB14), the button (PC13), the
serial port to the computer (PD8, PD9), USB (PA9 to PA12) and Ethernet (PA1, PA2, PA7, PB13,
PC1, PC4, PC5, PG11, PG13).

## Sources

- ST's user manual UM2407, revision 6, "STM32H7 Nucleo-144 boards (MB1364)": the connector pin
  numbers, the 3.3 V level, JP5 and the pins the board uses itself.
- The pin table of the STM32 Arduino core for this board (`variant_NUCLEO_H723ZG`), as a second
  source for which microcontroller pin is at which connector position. The two agree.
- [hardware.md](../docs/hardware.md) for P1, P5 and the boards; [README.md](README.md) for the
  inputs' ratings (-40 V to +40 V) and the existing bench.
