# FNIRSI DLA-16/32 Plus: the FPGA's pins

Which pin of the FPGA (a Pango PGL22G in the MBG324 package) goes to what, on both models. A
design of our own needs this before anything else ([gateware/README.md](../../../gateware/README.md)).

- **DLA-16 Plus:** from megabyte1024's open firmware project, which has a working design for
  that board. See [Credit](#credit).
- **DLA-32 Plus:** the 32 inputs are our own measurement over the JTAG port, and the 41
  lines between the FPGA and the MCU our own measurement with a design of ours in the FPGA.
  The rest is the DLA-16 Plus's list, which every readout of the DLA-32 Plus agrees with
  but which has not been tested pin by pin there.

How each fact was found is in the section it stands in. Our small designs
([gateware](../../../gateware/README.md)) are built on these tables: the oscillator, the light
and the lines of the MCU link have worked in them on a DLA-32 Plus. The DLA-16 Plus's inputs, link,
memory, outputs and light have worked in our design on one DLA-16 Plus, tested by its owner
([2026-12-29](../../../gateware/fast/README.md#on-a-dla-16-plus-2026-12-29)).

## Credit

The pins of the DLA-16 Plus are the work of **megabyte1024**, the author of the
[open firmware project for the DLA-16 Plus](https://github.com/megabyte1024/fnirsi-dla-firmware).
That project replaced both the MCU firmware and the FPGA design of the analyser with its own,
published them under the MIT licence, and so made the board's wiring known: every pin below
under "DLA-16 Plus" is from its constraints file. Without it we would have had to find 133
signals by probing; with it, the DLA-32 Plus needed only its inputs found and a comparison.
megabyte1024 also told the maintainer that the unlabelled pin of the header P1 is TDI, which
is what let the JTAG work start. Thank you.

The source is `fpga/constraints/dla16.fdc` at commit `bfe8fa8` (2026-12-06), unchanged at
`a955948` (2026-12-09). The signal names are the project's. The pin assignments are taken over
as facts and set in tables of our own; the descriptions are ours. The project's licence notice:

> MIT License
>
> Copyright (c) 2026 megabyte1024
>
> Permission is hereby granted, free of charge, to any person obtaining a copy of this software
> and associated documentation files (the "Software"), to deal in the Software without
> restriction, including without limitation the rights to use, copy, modify, merge, publish,
> distribute, sublicense, and/or sell copies of the Software, and to permit persons to whom the
> Software is furnished to do so, subject to the following conditions:
>
> The above copyright notice and this permission notice shall be included in all copies or
> substantial portions of the Software.
>
> THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, INCLUDING
> BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND
> NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM,
> DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
> OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE.

## DLA-16 Plus

From the open project's constraints file. It does not say how the pins were found. We have no
DLA-16 Plus and have checked none of it on one. "Direction" is seen from the FPGA; "standard"
is the I/O standard the open design sets for the pin.

### Clock, MCU link, light, threshold and outputs

| Signal | Pin | Direction | Standard | What it is |
|---|---|---|---|---|
| `clk_50m_in` | B15 | in | 3.3 V CMOS | the 50 MHz oscillator |
| `hspi_clk_in` | D13 | in | 3.3 V CMOS | HSPI clock from the MCU |
| `hspi_request_in` | D15 | in | 3.3 V CMOS | HSPI request from the MCU |
| `hspi_valid_in` | G11 | in | 3.3 V CMOS | HSPI valid from the MCU |
| `hspi_ready_in` | C6 | in | 3.3 V CMOS | HSPI ready from the MCU |
| `mcu_credit_in` | D6 | in | 3.3 V CMOS | the MCU says it can take more data |
| `hspi_clk_out` | E7 | out | 3.3 V CMOS | HSPI clock to the MCU |
| `hspi_request_out` | B10 | out | 3.3 V CMOS | HSPI request to the MCU |
| `hspi_valid_out` | A10 | out | 3.3 V CMOS | HSPI valid to the MCU |
| `hspi_ready_out` | E8 | out | 3.3 V CMOS | HSPI ready to the MCU |
| `led_red_n` | C2 | out | 3.3 V CMOS | the light, red, on when low |
| `led_green_n` | F4 | out | 3.3 V CMOS | the light, green, on when low |
| `led_blue_n` | G4 | out | 3.3 V CMOS | the light, blue, on when low |
| `threshold_level` | E1 | out | 3.3 V CMOS | the input threshold, as a PWM that is filtered to a level |
| `threshold_sign` | E2 | out | 3.3 V CMOS | the sign of the input threshold |
| `pwm_out[0]` | D1 | out | 3.3 V CMOS | PWM output 0 |
| `pwm_out[1]` | D2 | out | 3.3 V CMOS | PWM output 1 |
| `pwm_out[2]` | B1 | out | 3.3 V CMOS | PWM output 2 |
| `pwm_out[3]` | A1 | out | 3.3 V CMOS | PWM output 3 |

### The data lines to the MCU (HSPI)

`hspi_data[0]` to `hspi_data[31]`, both ways, 3.3 V CMOS.

| Bit | Pin | Bit | Pin | Bit | Pin | Bit | Pin |
|---|---|---|---|---|---|---|---|
| 0 | B11 | 8 | B16 | 16 | B18 | 24 | D11 |
| 1 | A11 | 9 | C10 | 17 | D17 | 25 | C11 |
| 2 | B12 | 10 | E11 | 18 | C18 | 26 | E12 |
| 3 | A12 | 11 | A16 | 19 | E15 | 27 | F12 |
| 4 | B14 | 12 | B17 | 20 | D18 | 28 | D10 |
| 5 | A14 | 13 | A17 | 21 | E17 | 29 | G12 |
| 6 | C15 | 14 | C17 | 22 | E18 | 30 | F11 |
| 7 | A15 | 15 | A18 | 23 | E16 | 31 | C13 |

### The inputs

Each input reaches two pins. The open design gives both the 3.3 V CMOS input standard, samples
the first (`input_p`) and only registers the second (`input_n`).

| Input | `input_p` | `input_n` | Input | `input_p` | `input_n` |
|---|---|---|---|---|---|
| 0 | L15 | L14 | 8 | N18 | N17 |
| 1 | P17 | P18 | 9 | N15 | N16 |
| 2 | M13 | M14 | 10 | R17 | R18 |
| 3 | U18 | U17 | 11 | T18 | T17 |
| 4 | V18 | V17 | 12 | R16 | T16 |
| 5 | U15 | V15 | 13 | V16 | U16 |
| 6 | U14 | V14 | 14 | R13 | T13 |
| 7 | U12 | V12 | 15 | U13 | V13 |

### The memory (DDR3)

All of these have the SSTL 1.5 V standard in the open design, which therefore takes the memory
to run at 1.5 V. Which voltage the board gives it has not been measured by us
([hardware.md](hardware.md#not-yet-known)).

| Signal | Pin | Direction | What it is |
|---|---|---|---|
| `ddr_ck_p` | U3 | out | memory clock |
| `ddr_ck_n` | V3 | out | memory clock, inverted |
| `ddr_cke` | L4 | out | memory clock enable |
| `ddr_reset_n` | M2 | out | memory RESET# |
| `ddr_cs_n` | R1 | out | memory CS# |
| `ddr_ras_n` | R2 | out | memory RAS# |
| `ddr_cas_n` | T1 | out | memory CAS# |
| `ddr_we_n` | V1 | out | memory WE# |
| `ddr_odt` | V2 | out | memory on-die termination |
| `ddr_ba[0]` | U2 | out | bank address 0 |
| `ddr_ba[1]` | U1 | out | bank address 1 |
| `ddr_ba[2]` | T2 | out | bank address 2 |
| `ddr_dm[0]` | R8 | out | data mask, byte 0 |
| `ddr_dm[1]` | U5 | out | data mask, byte 1 |
| `ddr_dqs_p[0]` | N6 | both ways | data strobe, byte 0 |
| `ddr_dqs_p[1]` | U8 | both ways | data strobe, byte 1 |
| `ddr_dqs_n[0]` | N7 | both ways | data strobe inverted, byte 0 |
| `ddr_dqs_n[1]` | V8 | both ways | data strobe inverted, byte 1 |

| Address bit | Pin | Address bit | Pin | Data bit | Pin | Data bit | Pin |
|---|---|---|---|---|---|---|---|
| 0 | M4 | 8 | K4 | 0 | T8 | 8 | T4 |
| 1 | M3 | 9 | M1 | 1 | T6 | 9 | V9 |
| 2 | P2 | 10 | M6 | 2 | R6 | 10 | U9 |
| 3 | P1 | 11 | L1 | 3 | R9 | 11 | V7 |
| 4 | L5 | 12 | K2 | 4 | T9 | 12 | U7 |
| 5 | M5 | 13 | K1 | 5 | N4 | 13 | V6 |
| 6 | N2 | 14 | J2 | 6 | N5 | 14 | U6 |
| 7 | N1 | 15 | J1 | 7 | P6 | 15 | V5 |

The list has sixteen address lines; the memory part uses fifteen (`A[14:0]`,
[hardware.md](hardware.md#not-yet-known)).

## DLA-32 Plus

### The inputs (measured)

Found on one DLA-32 Plus on 2026-12-11 with FNIRSI's design running. The bench's Nucleo drove
one input at a time between 0 V and 3.3 V, and the JTAG instruction `SAMPLE`, which only reads,
showed which boundary cells followed it in twelve rounds out of twelve
([bench/nucleo.md](../bench/nucleo.md#what-has-been-measured)). The pins are named through
Pango's description of the part. Both pins of a pair follow the input the same way round.
That input n here is channel n in the software was checked with 272 captures through our
driver. Which pin of a pair FNIRSI's design samples is not known; the first column is the one
with the lower cell number.

| Input | Pins | Pads | Input | Pins | Pads |
|---|---|---|---|---|---|
| IN0 | F17, F18 | `R1_PAD3`, `R1_PAD2` | IN16 | G16, F16 | `R1_PAD7`, `R1_PAD6` |
| IN1 | H13, H14 | `R1_PAD9`, `R1_PAD8` | IN17 | G17, G18 | `R1_PAD11`, `R1_PAD10` |
| IN2 | H17, H18 | `R1_PAD19`, `R1_PAD18` | IN18 | J16, H16 | `R1_PAD15`, `R1_PAD14` |
| IN3 | K15, K14 | `R1_PAD17`, `R1_PAD16` | IN19 | J17, J18 | `R1_PAD21`, `R1_PAD20` |
| IN4 | K17, K18 | `R1_PAD23`, `R1_PAD22` | IN20 | L17, L18 | `R1_PAD25`, `R1_PAD24` |
| IN5 | M17, M18 | `R1_PAD33`, `R1_PAD32` | IN21 | M16, L16 | `R1_PAD29`, `R1_PAD28` |
| IN6 | L14, L15 | `R1_PAD39`, `R1_PAD38` | IN22 | N17, N18 | `R1_PAD35`, `R1_PAD34` |
| IN7 | P18, P17 | `R2_PAD23`, `R2_PAD22` | IN23 | N16, N15 | `R1_PAD37`, `R1_PAD36` |
| IN8 | M14, M13 | `R1_PAD31`, `R1_PAD30` | IN24 | R18, R17 | `R2_PAD21`, `R2_PAD20` |
| IN9 | U17, U18 | `R2_PAD17`, `R2_PAD16` | IN25 | T17, T18 | `R2_PAD19`, `R2_PAD18` |
| IN10 | V17, V18 | `R2_PAD15`, `R2_PAD14` | IN26 | T16, R16 | `R2_PAD25`, `R2_PAD24` |
| IN11 | V15, U15 | `R2_PAD29`, `R2_PAD28` | IN27 | U16, V16 | `R2_PAD31`, `R2_PAD30` |
| IN12 | V14, U14 | `R2_PAD27`, `R2_PAD26` | IN28 | T13, R13 | `R2_PAD35`, `R2_PAD34` |
| IN13 | V12, U12 | `R2_PAD7`, `R2_PAD6` | IN29 | V13, U13 | `R2_PAD5`, `R2_PAD4` |
| IN14 | T11, R11 | `R2_PAD11`, `R2_PAD10` | IN30 | V11, U11 | `R2_PAD9`, `R2_PAD8` |
| IN15 | V10, U10 | `R2_PAD3`, `R2_PAD2` | IN31 | T10, R10 | `R2_PAD1`, `R2_PAD0` |

Sampled by our own design (gateware/inputs, 2026-12-15), read as 3.3 V CMOS: square waves
from the PWM outputs on IN0 to IN3 arrived on those inputs and no other, and both pins of each
of IN0 to IN3 read the same at every threshold that was tried. The threshold (E1 as an 11-bit
PWM, E2 its sign) moves where the inputs switch: a larger duty lowers it, with either sign. Which
voltage a setting gives is in [bench/threshold.md](../bench/threshold.md)
([gateware/inputs](../../../gateware/inputs/README.md#on-a-device-2026-12-15)).

Inputs 0 to 6, 8 and 16 to 23 are in bank R1, the others in bank R2. All sixteen input pairs
of the DLA-16 Plus are input pairs here too, in the same order: IN6 to IN13 are its inputs 0
to 7, and IN22 to IN29 are its inputs 8 to 15. The other sixteen inputs use pairs the
DLA-16 Plus leaves free.

### Everything else (the DLA-16 Plus's list, compared)

No pin here was tested on its own in these readouts; the lines of the MCU link have been
since ([below](#the-mcus-pins-measured-on-a-dla-32-plus)). What supports taking the DLA-16 Plus's pins for the
DLA-32 Plus: the two boards carry the same parts in the same arrangement
([hardware.md](hardware.md#the-dla-32-plus-board)), and in sixty `SAMPLE` readouts of FNIRSI's
design on a DLA-32 Plus (2026-12-11, the analyser idle after captures, nothing driving the
inputs) every signal of the list behaved as its name says:

| Signals | Pins as on the DLA-16 Plus | Seen on the DLA-32 Plus |
|---|---|---|
| the 50 MHz oscillator | B15 | not driven, changes |
| HSPI clock from the MCU | D13 | not driven, changes |
| HSPI control from the MCU | D15, G11, C6, D6 | 4 not driven, low |
| HSPI clock to the MCU | E7 | driven, changes |
| HSPI control to the MCU | B10, A10, E8 | 3 driven, low |
| HSPI data, 32 lines | as in the tables above | 32 not driven, low |
| light, red | C2 | driven, high |
| light, green | F4 | driven, low |
| light, blue | G4 | driven, high |
| threshold level | E1 | driven, changes |
| threshold sign | E2 | driven, high |
| the four PWM outputs | D1, D2, B1, A1 | 4 driven, low |
| memory clock pair | U3, V3 | 2 driven, changes |
| memory RAS#, CAS#, WE#, CS# | R2, T1, V1, R1 | 4 driven, high |
| memory clock enable and RESET# | L4, M2 | 2 driven, high |
| memory on-die termination | V2 | driven, low |
| memory address and bank, 19 lines | as in the tables above | 19 driven, low |
| memory data, 16 lines | as in the tables above | 16 not driven, high |
| memory data strobes | N6, U8, N7, V8 | 2 not driven, high; 1 not driven, low; 1 not driven, changes |
| memory data masks | R8, U5 | 2 not driven, high |

Read as: the oscillator and the three clocks change, the light's green pin is on and its red and blue pins
are off (the light was green, the maintainer's report), the outputs are off, the memory's control lines rest at "no command" with the
clock running, and the lines that go both ways are not driven while nothing is transferred.
Two notes:

- The memory's data masks were driven in the first readout of the day, before any capture, and
  not driven in these sixty. FNIRSI's design seems to drive them only at times; the open design
  always does.
- **Three pins are driven on the DLA-32 Plus that the DLA-16 Plus's list does not have:** A7
  (always high), and P8 and U4 (always low). P8 and U4 are in the memory's bank. What they are
  for is not known.

What would turn "very likely" into "known" is a design of our own that uses these pins on a
DLA-32 Plus: the light and the oscillator first.

### The MCU's pins (measured on a DLA-32 Plus)

Which pin of the MCU, a CH569, each line of the link reaches. Found on one DLA-32 Plus on
2026-12-15 with our own design [tell](../../../gateware/tell/README.md) loaded in the FPGA
and our firmware in the MCU: the firmware set one line high at a time, all others low, and
the design reported which of its pins went high. Three runs agree line for line; each of the
37 lines the design reads followed exactly one MCU pin, and with every line low it saw every
line low. The signal names are the open project's, as above.

| Signal | FPGA | MCU | Direction | How it was found |
|---|---|---|---|---|
| `hspi_clk_in` | D13 | PA11 | MCU to FPGA | set high by the MCU's driver, seen by the FPGA |
| `hspi_request_in` | D15 | PA9 | MCU to FPGA | set high by the MCU's driver, seen by the FPGA |
| `hspi_valid_in` | G11 | PA21 | MCU to FPGA | set high by the MCU's driver, seen by the FPGA |
| `hspi_ready_in` | C6 | PA10 | MCU to FPGA | set high by the MCU's driver, seen by the FPGA |
| `mcu_credit_in` | D6 | PB23 | MCU to FPGA | set high by the MCU's driver, seen by the FPGA |
| `hspi_clk_out` | E7 | PA19 | FPGA to MCU | driven by the FPGA, read at the MCU |
| `hspi_request_out` | B10 | PA18 | FPGA to MCU | driven by the FPGA, read at the MCU |
| `hspi_valid_out` | A10 | PA6 | FPGA to MCU | driven by the FPGA, read at the MCU |
| `hspi_ready_out` | E8 | PA23 | FPGA to MCU | driven by the FPGA, read at the MCU |

The data lines were set high by the MCU's weak pull, so the FPGA's inputs have no pull of
their own that is stronger ([listen](../../../gateware/listen/README.md)):

| Bit | FPGA | MCU | Bit | FPGA | MCU | Bit | FPGA | MCU | Bit | FPGA | MCU |
|---|---|---|---|---|---|---|---|---|---|---|---|
| 0 | B11 | PA5 | 8 | B16 | PB20 | 16 | B18 | PB0 | 24 | D11 | PA16 |
| 1 | A11 | PA4 | 9 | C10 | PB19 | 17 | D17 | PB1 | 25 | C11 | PB7 |
| 2 | B12 | PA22 | 10 | E11 | PB18 | 18 | C18 | PB2 | 26 | E12 | PB8 |
| 3 | A12 | PA3 | 11 | A16 | PB17 | 19 | E15 | PA20 | 27 | F12 | PB9 |
| 4 | B14 | PA2 | 12 | B17 | PA17 | 20 | D18 | PB3 | 28 | D10 | PB10 |
| 5 | A14 | PA1 | 13 | A17 | PB16 | 21 | E17 | PB4 | 29 | G12 | PB11 |
| 6 | C15 | PA0 | 14 | C17 | PB15 | 22 | E18 | PB5 | 30 | F11 | PB12 |
| 7 | A15 | PB21 | 15 | A18 | PB14 | 23 | E16 | PB6 | 31 | C13 | PB13 |

What this settles and what it does not:

- **The FPGA's pins of the MCU link are the DLA-16 Plus's on the DLA-32 Plus too**, all 41,
  each tested on its own. That part of the table above is no longer taken on trust.
- **PB22 reaches none of these pins.** Our firmware, after the open project, drives it as a
  line to the FPGA. Where it goes on this board is not known. By WCH's data sheet it is a
  plain port pin with no second function.
- **Every line is on the pin the MCU's HSPI block uses for it**, by WCH's data sheet: the
  data line n is the block's `HDn`, and the eight other lines are its clock, request, valid
  and ready of each direction
  ([hspi-research.md](../../../firmware/hspi-research.md#13-compared-with-the-boards-wiring)).
  `mcu_credit_in` on PB23 is no line of the block; the open project uses it for its own
  flow control.
- One analyser was measured. A DLA-16 Plus was not.

### The pins the FPGA loads itself through (DLA-32 Plus)

Measured on 2026-12-13 by reading the pins over JTAG while the FPGA had its supply but no
design yet, 73 readouts in the 1.85 s after FNIRSI's firmware started
([bench/nucleo.md](../bench/nucleo.md)). The FPGA has no supply while our bootloader waits; the
firmware switches it on, and the FPGA then reads its image from the flash U38 by itself, one
data line wide.

| Pin | Seen while it loads | What we take it to be |
|---|---|---|
| C9 | driven by the FPGA, high in about half the readouts | the clock to the flash |
| B8 | driven by the FPGA, low | the flash's chip select |
| A4 | an input, high in 10 of 73 readouts | the data from the flash |
| A7 | driven high, as it is all the time | not known |
| A15 | goes high 0.13 s after the start | not known; data line 7 to the MCU in the list above |

The names in this table are inferences from what the pins did. Pango's own names for the
pins are known since 2026-12-15 and agree with the first two rows
([below](#what-pangos-suite-calls-the-pins)). The FPGA's mode pins, and the data
line from the FPGA to the flash, were not found by watching. The same flash is on the MCU's SPI
pins PA12 to PA14 (the open project), so the two share those wires.

## What Pango's suite calls the pins

With every build, Pango Design Suite writes a list of the part's pins with the name of each
and the second uses it has. This is from the list of our own
[listen](../../../gateware/listen/README.md) build of 2026-12-15 (version 2024.2-SP2, part
PGL22G, package MBG324); the list is the suite's output and is not in this repository. The
names are Pango's. What each name means is read off the name alone, not from a document or
a measurement, unless the last column says so. It is the part's list, so it holds for both models.

### The pins for loading

| Pin | Pango's name | On this board |
|---|---|---|
| C9 | `CFG_CLK` | the clock to the flash, as watched on 2026-12-13 |
| B8 | `FCS_N` | the flash's chip select, as watched |
| A4 | `D1` | the data from the flash, as watched |
| B4 | `D0` | very likely the data to the flash, which watching did not find; not measured |
| A7 | `INIT_FLAG_N` | driven high all the time, in every readout; by its name the FPGA's sign that it is ready to load or that loading failed |
| B9, A9, C4 | `MODE_0`, `MODE_1`, `MODE_2` | the mode pins; their levels on this board have not been read |
| A8 | `CS_N` | chip select of the loading modes in which the FPGA is the slave; not looked at |
| B7 | `RWSEL` | read or write in the parallel slave mode; not looked at |
| D4 | `CSO_DOUT` | data out for a chain of FPGAs; not looked at |
| D9 | `IO_STATUS_C` | not looked at |
| B10 | `FCS2_N` | a second flash's chip select; here `hspi_request_out` to the MCU |
| E8 | `BUSY` | busy in the parallel slave mode; here `hspi_ready_out` to the MCU |

A15, which goes high 0.13 s after the start, has no loading use by this list: its second use
is a clock input of a PLL (`PLL0_CLKIN1`). Why it moves at the start is still not known.

### The data and address lines of the wide loading modes

By these names the part can also be loaded over up to 32 data lines, and can read a
parallel flash with an address. This board loads from a serial flash over one line, so these second uses are
idle here, but they are why the suite calls most pins our designs use "share pins".

| Pango's name | Pins | On this board |
|---|---|---|
| `D0` to `D7` | B4, A4, B3, A3, B2, A2, B1, A1 | `D0`, `D1` as above; B1 and A1 are PWM outputs 2 and 3 |
| `D8` to `D15` | C1, C2, G4, F4, D1, D2, E1, E2 | the light (C2, G4, F4), PWM outputs 0 and 1 (D1, D2), the threshold (E1, E2) |
| `D16` to `D31` | B17, A17, F11, G11, E15, E16, F12, G12, B18, A18, C18, C17, D18, D17, E18, E17 | lines of the MCU link |
| `ADR0` to `ADR14` | A17 to E17, the pins of `D17` to `D31` in the same order | the same lines |
| `ADR16` to `ADR25` | F14, F18, F17, G14, G13, F16, G16, H14, H13, G18 | inputs of the DLA-32 Plus among them (F17, F18, F16, G16, H13, H14, G18) |
| `BFOE_N`, `BADRVO_N`, `BFWE_N`, `BFCE_N` | B11, A11, B12, A10 | lines of the MCU link |
| `VS0`, `VS1` | A13, B13 | not used by any design we know |

The clock pins: the oscillator's pin B15 is `PLL0_CLKIN0`, an input of a PLL and not one of
the pins the suite routes to the clock network by itself, which is what place and route
remarks on in [blink](../../../gateware/blink/README.md). `hspi_clk_in` (D13) has no clock
use at all in this list; its second use is `VAUX0`.
