# The Nucleo on the bench

**Planned. Nothing here is wired, programmed or measured yet.**

An ST NUCLEO-H723ZG is the bench's second board, beside the Arduino UNO R4 WiFi of
[README.md](README.md), and the one new bench work is built on. This note says what it is for and
how it is to be wired, so that the wiring is decided once and every later program and test can
rely on it.

## Why this board

- **Its pins work at 3.3 V**, the level of the analyser's JTAG header, serial console and PWM
  outputs. The Arduino's 5 V pins would need level shifters there. The analyser's inputs take
  either (-40 V to +40 V, manual).
- **It has enough pins to drive all 32 inputs at once.** The Arduino drives 18.
- **It is fast enough for short pulses and exact timing**: a 550 MHz microcontroller with timers
  on the pins used below. How short a pulse it really makes on these wires has to be measured.
- **It needs nothing else on the computer's side.** Its built-in ST-LINK gives a serial port over
  USB for the commands and takes a new program by drag and drop.

## What it is for

| Job | Through | Status |
|---|---|---|
| Talk to the FPGA's JTAG port: read its ID, then read the state of every FPGA pin while the vendor design runs, to find which pin each input goes to ([hardware.md](../docs/hardware.md#the-dla-32-plus-board)) | P1 | planned, first |
| Signal generator for all 32 inputs: patterns, protocols, single pulses, as the Arduino sketch does for 18 | U5, the input connector | planned |
| Measure the four PWM outputs against a clock that is not the analyser's own | the PWM outputs | planned |
| Read the MCU's serial console, for the log of our own firmware later | P5 | planned |
| An analogue level for threshold tests | one input | planned |
| Long runs: hours of captures against patterns whose every sample is known, so a gap or a wrong sample shows | all of the above | planned |

| Load a design of ours into the FPGA without writing it to the flash, so that the flash keeps a known good image and switching the analyser off and on brings it back | P1 | planned, open questions below |

Loading a design over JTAG is what the port is made for, and the design is gone at the next
power-up, which is the point. What has to be found out first:

- **How the design is sent.** Either Pango Design Suite writes the steps out as a file a
  program of ours can play (an SVF file is the usual form; whether the suite offers it is not
  checked), or the steps are taken from Pango's configuration guide (UG020005).
- **What the MCU does meanwhile.** It switches the FPGA's supply and its reset
  ([mcu-firmware.md](../docs/mcu-firmware.md)), and it loads the image from the flash at
  power-up. Whether the FPGA is powered while the analyser waits in our bootloader is not
  known, and FNIRSI's firmware would talk to a design of ours as if it were FNIRSI's.
- **How long it takes.** An image is about 750 KiB, 6 million bits.

Pango Design Suite will not use the Nucleo as its cable, so the suite's own loading and signal
viewer need Pango's cable. Images for keeping are written to the flash (U38) over USB by our
bootloader.

JTAG is the way until our own MCU firmware exists. After that the firmware is to load an image
it receives over USB, without the flash and with the case closed
([firmware/README.md](../../../firmware/README.md#what-will-be-asked-of-it)).

What it cannot do: pull the analyser's USB plug for a hot-unplug test, or give an absolute
voltage or frequency reference better than its own supply and crystal.

## Before connecting anything

- **JP5 on the Nucleo must be on `3V3`.** The board can also run its microcontroller at 1.8 V.
- **Join the grounds first**, and connect signals with both boards unpowered.
- **Never connect a supply pin of one board to the other.** The `3V` pin of P1 stays open.
- **Measure P1 and P5 before wiring them**: with the analyser running, the idle level of each pin
  against ground. They are expected to be 3.3 V signals and that has not been measured.
- **One driver per line.** Two of the lines below have two possible sources; only one of them is
  plugged in at a time.

## Wiring

The connector and pin numbers are those printed on the Nucleo (CN7 to CN10, the ST Zio
connectors); the name in brackets is the microcontroller's pin.

### JTAG, to P1

| Nucleo | | P1 on the analyser |
|---|---|---|
| CN8 pin 2 (PC8) | TCK, out | `TCK` |
| CN8 pin 4 (PC9) | TMS, out | `TMS` |
| CN8 pin 6 (PC10) | TDI, out | the unlabelled pin, **presumed** to be TDI |
| CN8 pin 8 (PC11) | TDO, in | `TDO` |
| CN8 pin 11 or 13 | ground | `GND` |

Put a 100 ohm resistor in series with each of the four signals: it costs nothing at these speeds
and limits the current if a pin turns out to be something else. That the unlabelled pin is TDI is
a guess from the four names beside it; reading the FPGA's ID is the test, because it needs TCK,
TMS and TDO only, and the ID is known (`0x0303899` in its lower 28 bits,
[FIRMWARE.md](../docs/FIRMWARE.md)).

### The 32 inputs, to U5

The bit of the port is the channel number modulo 8, so one write to a port sets eight channels
at the same instant.

| Input | Nucleo | Input | Nucleo |
|---|---|---|---|
| IN0 | CN9 pin 25 (PD0), see below | IN16 | CN9 pin 21 (PF0), see below |
| IN1 | CN9 pin 27 (PD1), see below | IN17 | CN9 pin 19 (PF1) |
| IN2 | CN8 pin 12 (PD2), see below | IN18 | CN9 pin 17 (PF2) |
| IN3 | CN9 pin 10 (PD3), see below | IN19 | CN7 pin 20 (PF3) |
| IN4 | CN9 pin 8 (PD4) | IN20 | CN10 pin 7 (PF4) * |
| IN5 | CN9 pin 6 (PD5) | IN21 | CN10 pin 9 (PF5) * |
| IN6 | CN9 pin 4 (PD6) | IN22 | CN10 pin 11 (PF6) * |
| IN7 | CN9 pin 2 (PD7) | IN23 | CN9 pin 26 (PF7) |
| IN8 | CN10 pin 18 (PE8) | IN24 | CN10 pin 33 (PE0) |
| IN9 | CN10 pin 4 (PE9) * | IN25 | CN9 pin 30 (PG1) |
| IN10 | CN10 pin 24 (PE10) | IN26 | CN10 pin 25 (PE2) * |
| IN11 | CN10 pin 6 (PE11) | IN27 | CN9 pin 22 (PE3) |
| IN12 | CN10 pin 26 (PE12) | IN28 | CN9 pin 16 (PE4) |
| IN13 | CN10 pin 10 (PE13) | IN29 | CN9 pin 18 (PE5) |
| IN14 | CN10 pin 8 (PE14) | IN30 | CN10 pin 28 (PE6) * |
| IN15 | CN10 pin 30 (PE15) | IN31 | CN10 pin 20 (PE7) |

Plus a ground from the Nucleo (CN9 pin 12 or 23, CN10 pin 17, 22 or 27) to the analyser's
ground. No resistors in these lines: they would slow the edges.

- **\*** These six pins reach the connector through a solder bridge on the Nucleo, and each can
  be routed to another place instead (PE2 and PE6 also to CN9 pins 14 and 20, PE9 also to CN9
  pin 15, PF4 to PF6 shared with other pins). Which way a new board is set could not be read
  reliably from the manual: check each with a continuity test before trusting it.
- **IN25 is on port G** because PE1 is the Nucleo's own LED and is not on the connectors.
- **IN0 to IN3 have two sources.** For the checks of [README.md](README.md) they are fed by the
  analyser's own PWM outputs (P0-IN0 to P3-IN3). For the pin search and for patterns on all 32
  channels they are fed by PD0 to PD3. Only one of the two is plugged in.
- **IN16 has two sources** in the same way: PF0, or the analogue level below.

### The PWM outputs

| Analyser | Nucleo | |
|---|---|---|
| P0 | CN10 pin 21 (PD12) | timer 4, channel 1 |
| P1 | CN10 pin 19 (PD13) | timer 4, channel 2 |
| P2 | CN7 pin 16 (PD14) | timer 4, channel 3 |
| P3 | CN7 pin 18 (PD15) | timer 4, channel 4 |

These four are inputs on the Nucleo and only listen, so they can stay connected while P0 to P3
also feed IN0 to IN3.

### The serial console, to P5

| Nucleo | | P5 on the analyser |
|---|---|---|
| CN7 pin 11 (PC7) | serial in (USART6 RX) | `TX` |
| CN7 pin 8 | ground | `GND` |

The analyser's `RX` stays open until something of ours listens on it: what FNIRSI's firmware
does with a byte received there is not known. CN7 pin 1 (PC6, USART6 TX) is kept for it. The
baud rate is not known either.

### The analogue level

CN7 pin 17 (PA4), the first output of the Nucleo's 12-bit converter, goes to IN16 in place of
PF0 for threshold tests. It reaches 0 to about 3.3 V, against the analyser's range of -5 V to
+5 V, and its reference is the Nucleo's own 3.3 V supply, which has to be measured before a
level is trusted.

### Pins left alone

The wiring keeps off the pins the Nucleo uses itself: the three LEDs (PB0, PE1, PB14), the
button (PC13), the serial port to the computer (PD8, PD9), USB (PA9 to PA12) and Ethernet (PA1,
PA2, PA7, PB13, PC1, PC4, PC5, PG11, PG13).

## The program

Not written. It is to take one command per line on the serial port and answer one line, with the
commands of the Arduino sketch (`PING`, `SET`, `SETM`, `PWM`, `PAT` and the rest,
[README.md](README.md#the-sketch)) so that a host script can use either board, and add the JTAG
commands. The first version does one thing: reset the JTAG port and print the FPGA's ID.

## Sources

- ST's user manual UM2407, revision 6, "STM32H7 Nucleo-144 boards (MB1364)", for the connector
  pin numbers, the 3.3 V level of the pins, JP5 and the pins the board uses itself.
- The pin table of the STM32 Arduino core for this board (`variant_NUCLEO_H723ZG`), read as a
  second source for which microcontroller pin is at which connector position; the two agree.
- [hardware.md](../docs/hardware.md) for P1, P5 and the board, and [README.md](README.md) for
  the inputs' ratings and the existing bench.
