# The logic analyser test board

**The program runs on the board, and its patterns on all 32 outputs have been checked with a DLA-32 Plus
([what has been run](#what-has-been-run)).** The other wires below (PWM, JTAG, the level, the console) are
planned from the maker's schematic and not tried, and no pin has been measured with an instrument.

A WeAct Studio MiniSTM32H743VIT6 ("STM32H7xx Core Board", chip STM32H743VI) that gives any logic
analyser something known to look at. It takes the place of the [NUCLEO-H723ZG](../../devices/fnirsi-dla/bench/nucleo.md)
(maintainer's decision, 2026-12-25). Everything has its own pins, so all of it can stay wired at once:

| What | Pins | For |
|---|---|---|
| 32 signal outputs, IN0 to IN31 | 32 | patterns and levels for 8, 16 or 32 channels |
| 4 PWM inputs | 4 | measuring an analyser's own outputs back |
| JTAG | 4 | an analyser's FPGA |
| An analogue level, 0.2 to 3.1 V | 1 | thresholds |
| A serial console | 2 | an analyser's log |
| The board's 0.96 inch display | 5 | what the board is doing |

It is not under `devices/`, because it belongs to no single analyser. Each analyser's own bench
steps stay with that analyser and point here for the wiring.

Marks used below: **documented** (a source in [the list](#sources)), **assumed** (a conclusion, not
checked on a board). What was seen on the board says so.

## Rules before connecting anything

1. **Ground first**, with both boards unpowered, and **at least four ground wires for 32 lines**: P2 pins
   43, 44 and 15 and P1 pin 1, spread along the analyser's port ([why](#four-grounds-and-soft-edges)). **P1
   pin 1 is beside a 5 V pin and P2 pin 15 beside `V+`**: count twice before those two go in.
2. **Signals and ground only, never a supply pin.** Cover the 5 V pins, **P1 pin 2 and P2 pin 42**,
   with tape or an empty jumper housing: a signal wire one pin off must not touch them. The board
   takes its power from its own USB cable.
3. **One driver per line.** Where a line has two possible sources, plug in one. Send `HELD` before
   `OUT`: it finds lines that something else drives.
4. **Never more than 3.3 V, never below 0 V, on any pin of this board.** Nothing here gives more
   than 3.3 V either.
5. **Leave the camera connector and the card socket empty.** Their pins carry signals here. A
   display may be fitted or not.
6. **Drive an analyser only while it has power.** Send `STOP` before its cable is pulled: a signal
   into an unpowered chip feeds it through its input pins.
7. **One analyser at a time** is the simple way. Two may listen to the same outputs with all grounds
   joined, but then the stricter limits hold for both, and an analyser's own outputs and the
   analogue level must not reach a line the other one is on.

## Finding the pins

Two double rows of 22 pins, P1 and P2. **The names are printed on the back** without the "P": `D0`
is PD0. Seen from the back with the USB socket at the bottom, P1 is on the left and P2 on the right;
in both, odd numbers are in the left column and pin 1 is at the top (documented: schematic V1.2,
photo of the back).

Every wire to the DLA-32 Plus as a drawing, with the inputs grouped as on the analyser, one connector
for every four channels. The board's USB socket is at the bottom in both:

- [wiring-back.svg](wiring-back.svg): the **back**, the side with the printed names. Wire from this one.
- [wiring-front.svg](wiring-front.svg): the **front**, the side with the display and the buttons. Left
  and right are swapped, and no names are printed there.

[draw.py](draw.py) makes both from the tables below; run it again after changing a table.

## The 32 outputs

| Channel | Chip pin | Header, pin | Printed | On the board it also goes to |
|---|---|---|---|---|
| 0 | PD0 | P1 19 | `D0` |  |
| 1 | PD1 | P1 18 | `D1` |  |
| 2 | PD2 | P1 17 | `D2` | 47 kOhm to 3.3 V on the board (card socket) |
| 3 | PD3 | P1 16 | `D3` | camera connector |
| 4 | PD4 | P1 15 | `D4` | **the card socket's switch**: [check it first](#before-the-first-wire) |
| 5 | PD5 | P1 14 | `D5` |  |
| 6 | PD6 | P1 13 | `D6` | selects the SPI flash chip |
| 7 | PD7 | P1 12 | `D7` | SPI flash chip |
| 8 | PD8 | P1 40 | `D8` |  |
| 9 | PD9 | P1 39 | `D9` |  |
| 10 | PD10 | P1 38 | `D10` |  |
| 11 | PD11 | P1 37 | `D11` | QSPI flash chip |
| 12 | PD12 | P1 36 | `D12` | QSPI flash chip |
| 13 | PD13 | P1 35 | `D13` | QSPI flash chip |
| 14 | PD14 | P1 34 | `D14` |  |
| 15 | PD15 | P1 33 | `D15` |  |
| 16 | PE0 | P1 4 | `E0` | camera connector. **Beside the 5 V pin**; or the analogue level |
| 17 | PE1 | P1 3 | `E1` | camera connector |
| 18 | PE2 | P2 3 | `E2` | QSPI flash chip |
| 19 | PE3 | P2 4 | `E3` | the blue light E3: it shows this output |
| 20 | PE4 | P2 5 | `E4` | camera connector |
| 21 | PE5 | P2 6 | `E5` | camera connector |
| 22 | PE6 | P2 7 | `E6` | camera connector |
| 23 | PE7 | P2 30 | `E7` |  |
| 24 | PE8 | P2 31 | `E8` | or the analogue level |
| 25 | PE9 | P2 32 | `E9` |  |
| 26 | PB10 | P2 39 | `B10` | the ROM loader may drive it |
| 27 | PB11 | P2 40 | `B11` | close to the 5 V pin |
| 28 | PB12 | P1 44 | `B12` |  |
| 29 | PB13 | P1 43 | `B13` |  |
| 30 | PB14 | P1 42 | `B14` | the ROM loader may drive it |
| 31 | PB15 | P1 41 | `B15` |  |

**Three ports, and why.** Outputs on one port (the letter in the chip's pin name) change in one write,
at the same instant. The display hangs on PE10 to PE14, so port E cannot carry a second whole
group of 16, and no other port has 16 pins free. So:

| Group | Port | Channels |
|---|---|---|
| 1 | D, whole | IN0 to IN15: everything an 8 or 16 channel analyser needs |
| 2 | E, bits 0 to 9 | IN16 to IN25 |
| 3 | B, bits 10 to 15 | IN26 to IN31 |

**Skew that remains.** Within a group, only the difference between output stages and wires, a few
nanoseconds (assumed). Between groups, the time the DMA takes from one port to the next: tens of
nanoseconds (assumed; the Nucleo's was never measured either). The checker's summary gives each
port's offset. With a DLA-32 Plus on 2026-12-25 port D was 3 ns before the common place, E 1 ns and B 5 ns
behind it, so the ports are about 8 ns apart (through the analyser, not with an instrument). Since 2026-12-26
ports D and E have a DMA each and switch closer together; that has not been measured with an analyser yet.
Use wires of equal length.

No resistors in the 32 wires: the outputs' own setting makes the edges soft enough.

### Four grounds and soft edges

**32 lines need both: at least four ground wires, and the softest edges** (`EDGES 0`, as after a reset).
With one ground wire and the sharpest edges, which is what the core sets, every wire was right and nothing was
missing, but the analyser saw short pulses that nobody sent. Steps read wrong, `busy` at 100,000 steps a
second for 5 s, 2026-12-25:

| Ground wires | Lines | `EDGES 3` | `2` | `1` | `0` |
|---|---|---|---|---|---|
| 1 | IN0 to IN31 | 4,250 | 4,258 | 4,139 | 1,630 |
| 1 | IN16 to IN31 | 3,501 | | | 1,527 |
| 1 | IN0 to IN15 | 1,213 | | | 464 |
| 1 | IN24 to IN31 | 1,473 | | | 486 |
| 1 | every fourth | | | | 62 |
| 1 | IN0 to IN7 | | | | 1 |
| 1 | IN28 to IN31 | 0 | | | |
| **4** | IN0 to IN31 | 32 | | | **0** |

With one ground the higher channels were hit more. The likely cause is the current of many lines that switch
at once, all going back through one wire, which lifts the board's ground for a moment. **That, and what the
grounds and the edges each contribute, is inferred from these runs, not measured with an instrument.** Where
on the analyser's port the four grounds went was not recorded.

## Before the first wire

With nothing but the USB cable connected and the program on the board, send `HELD`. The maintainer's board
answers `low 00080000 high 00000004` (2026-12-25), which is what the schematic lets expect:

- **low, IN19**: the light's transistor;
- **high, IN2**: 47 kOhm on the card socket against the chip's own 40 kOhm;
- **IN4 low would mean a problem.** On the maintainer's board it is not held.
  PD4 goes to the card socket's switch through the solder bridge SB2.
  Whether SB2 is closed on another board, and whether the switch is closed with no card in it, is not
  documented. If both are, PD4 is tied to ground, and driving it high is a short beyond the pin's
  20 mA. `OUT` therefore refuses IN4 while its pin reads low. Then open SB2 with a soldering iron (it
  is beside the card socket, marked) or do without IN4.

### Are the wires in?

`WIRES` says it without the analyser's help, once all is connected and the analyser has power. It pulls each
line low, lets it go and times how long it stays low: the DLA-32 Plus pulls its inputs up a little. Then it
drives each line alone and looks whether another one follows.

```text
OK WIRES connected fff7ffbb open 00000000 unsure 00080044 held 00000000 short 00000000
```

- **connected**: rose within 100 us. Measured on 2026-12-26 with all 32 wired: 23 to 31 us.
- **open**: still low after 500 us. Five pins without a wire needed over 1,000 us.
- **unsure**: in between, and always IN2, IN6 and IN19, which parts on the board pull up or down.
- **held**: driven by something else, as `HELD` finds it. `WIRES` does not drive such a line.
- **short**: the lines that follow each other.

`WIRES TIMES` gives the time of each line in microseconds, `>` for over 1,000. For any analyser but the DLA-32
Plus nothing is called open, only unsure, because the inputs of the others were not measured. **It cannot see
two wires that are swapped**; a capture of `busy` or `rare` does. It drives each line for well under a
millisecond, high at 3.3 V too, so it wants `STOP` first and the limits of `OUT` hold for it. Not tried: a wire pulled out
on purpose, a short, an analyser without power.

The two flash chips on the board share pins with the outputs. Neither can take a command without its
clock, and the program holds both clocks low (PB3, P1 11; PB2, P2 29: leave them open).

## The other pins

| What | Chip pin | Header, pin | Printed | To |
|---|---|---|---|---|
| PWM input 0 | PC6 | P1 32 | `C6` | the analyser's P0 |
| PWM input 1 | PC7 | P1 31 | `C7` | P1 |
| PWM input 2 | PB7 | P1 7 | `B7` | P2 |
| PWM input 3 | PA15 | P1 23 | `A15` | P3 |
| JTAG TCK, out | PC0 | P2 11 | `C0` | TCK |
| JTAG TDO, in | PC1 | P2 12 | `C1` | TDO |
| JTAG TMS, out | PC4 | P2 25 | `C4` | TMS |
| JTAG TDI, out | PC5 | P2 26 | `C5` | TDI |
| Analogue level | PA5 | P2 22 | `A5` | in place of the channels it feeds |
| Console, in | PA1 | P2 18 | `A1` | the analyser's TX |
| Console, out | PA0 | P2 17 | `A0` | leave open until it is known what a byte does there |

- **The PWM inputs only listen**, so their wires can stay in while P0 to P3 also feed inputs. Each
  sits on a timer of its own (TIM8, TIM3, TIM4, TIM2) that measures period and high time without the
  processor.
- **JTAG** keeps to port C, which the outputs do not use. 100 ohm in each wire is a precaution.
- **The analogue level** with `DAC` is a share of the board's supply, taken for 3.3 V. On the maintainer's board that
  supply is 3.364 V, so `DAC` gives 1.9 % too much. `LEVEL` [measures and corrects](#a-level-in-volts).

## Pin budget

The headers carry 76 signal pins (PA13 and PA14 are on the debug header).

| | Pins |
|---|---|
| Outputs 32, PWM 4, JTAG 4, analogue 1, console 2 | 43 |
| Display: PE10 to PE14 | 5 |
| USB: PA11, PA12 | 2 |
| Button K1: PC13 | 1 |
| Held quiet for the flash chips: PB2, PB3, PB6 | 3 |
| **Free** | **22** |

Free without a catch: PA3, PA4, PA7, PA8, PA10, PB0, PB1, PB5 and PE15. With one: PB8 and PB9 have
4.7 kOhm to 3.3 V, PC2 and PC3 may carry only 1 mA, PB4 is the SPI flash's output, PC8 to PC12 are the
card's, and the loader may drive PA2, PA6 and PA9.

**What clashes:** one thing only, the display and a second whole port. Nothing had to be left out.
The camera, the card and the two flash chips cannot be used beside the outputs.

## For the FNIRSI DLA-32 Plus

| From | To | Wires |
|---|---|---|
| P2 pins 43, 44 and 15, P1 pin 1 (`GND`) | ground pins of the input connector, spread along it | 4 |
| IN0 to IN31 (table above) | IN0 to IN31 | 32 |
| PWM inputs 0 to 3 | P0 to P3 | 4 |
| JTAG | P1 of the analyser: `TCK`, `TDO`, `TMS`, and the unlabelled pin for TDI | 4 |
| Console, in | `TX` of P5 | 1 |

- **The analyser's port**, with its numbers above the pins, reads from left to right P3 to P0, 31 to 28,
  27 to 24 and so on to 3 to 0 (documented: FNIRSI's manual V1.2, page 05). It has two rows of pins, and
  the manual does not say what each row carries. Find the ground pins with a meter, everything
  unplugged, and put no signal on them.
- **All 32 inputs: 36 wires**, 32 signals and four grounds. One ground was enough for four lines and not for
  eight or more ([what was seen](#four-grounds-and-soft-edges)).
- **The threshold calibration: 6 wires**: ground, P2 22 to a breadboard row, that row to IN16 and to
  IN24, P1 3 to IN17 and P2 3 to IN18. The outputs of IN16 and IN24 (P1 4 and P2 31) stay
  unplugged. The steps are in [threshold.md](../../devices/fnirsi-dla/bench/threshold.md).
- **IN0 to IN3 have two possible sources**: this board, or the analyser's own P0 to P3. One of them.
- The analyser's inputs are rated -40 to +40 V. **This board's pins are not:** pull its wire before a
  battery cell or a 5 V board goes on the same line.
- Before P1 and P5 are wired, measure each of their pins against ground with the analyser running, as
  the [Nucleo's page](../../devices/fnirsi-dla/bench/nucleo.md#rules-before-connecting-anything) says.

## For the WeAct Studio Logic Analyzer V2

16 channels, wired directly, one port, **17 wires**:

| Analyser | Board | Analyser | Board |
|---|---|---|---|
| ground | P2 43 (`GND`) | | |
| D0 (CH0) | P1 19 (`D0`) | D8 (CH8) | P1 40 (`D8`) |
| D1 | P1 18 (`D1`) | D9 | P1 39 (`D9`) |
| D2 | P1 17 (`D2`) | D10 | P1 38 (`D10`) |
| D3 | P1 16 (`D3`) | D11 | P1 37 (`D11`) |
| D4 | P1 15 (`D4`) | D12 | P1 36 (`D12`) |
| D5 | P1 14 (`D5`) | D13 | P1 35 (`D13`) |
| D6 | P1 13 (`D6`) | D14 | P1 34 (`D14`) |
| D7 | P1 12 (`D7`) | D15 | P1 33 (`D15`) |

The names printed on the two boards are the same, `D0` to `D0`. For 8 channels, the left half: 9 wires.
**One ground is the least.** On the DLA-32 Plus 16 lines over one ground gave wrong pulses even with soft
edges ([what was seen](#four-grounds-and-soft-edges)), so use as many of this analyser's ground terminals as
it has, from P2 44, P2 15 and P1 1. Not tried with this analyser.

**What it can take.** Its pins are not known to stand more than 3.3 V, and perhaps not even that at
every setting:

- The chip's limit is **its input supply plus 0.3 V** (documented). The maker's "input level" of 1.0
  to 3.3 V is probably that supply (assumed: the threshold follows it, and the maker's other app names
  a DAC for the same range). After power-on it is documented as standing at the 2.3 V entry.
- So **set the input level to 3.3 V before any output is switched on**, and never apply more than the
  level that is set.
- Its other app, USB serial and CMSIS-DAP, **drives some of the terminals**. Send `STOP` before the
  button on the analyser is held to change apps, and check that it runs as an analyser before `OUT`.

Send `ANALYSER WEACT` first: `OUT` then refuses channels it does not have, the level goes to D0 and D8,
and the display shows the limit.

| To see | Send | What is right |
|---|---|---|
| The channel order | `OUT ffff`, `PAT rare 100000 1` | after one second at random, every 5 s one pulse of 40 us on each channel in turn, CH0 first. A swap shows as pulses out of turn |
| Lost samples | `PAT busy 100000 1` | every channel's level at every step follows from the start value, so a gap shows as the pattern going on elsewhere. The analyser's stream has no counter, so this is the only way to see one |
| The rate | `PAT busy 100000 1` | edges 10 us apart or a multiple |
| The threshold of a setting | `STOP`, `DAC <mV> 101` | below |

`dla_accept` captures through the DLA's driver only. Its checker does not depend on the analyser, so
it can be used once this analyser has a driver (#324).

**The threshold per input level** (documented range 0.6 to 1.5 V), 4 wires:

1. `STOP`. Pull the wires at P1 19 and P1 40 and bring P2 22 (`A5`) to D0 and D8 instead, through one
   1 kOhm resistor. The other wires can stay: nothing drives them.
2. Set the analyser's input level, from 3.3 V down to 1.0 V.
3. Send `DAC <mV> 101` from 300 mV upwards in steps of 50 mV until both channels read high, then down
   until they read low; again in steps of 10 mV around that place. **Never above the input level that
   is set:** at 1.0 V stop at 1000.
4. Measure the level with a meter at D0 when it flips, both ways. The difference is hysteresis.
5. `DAC OFF` before the wires go back.

## What the pins do during reset and flashing

| State | The outputs | Other pins |
|---|---|---|
| Reset, power-up, before a command | inputs, driving nothing | the same. IN19 is held low by the light, IN2 and IN6 are held high by resistors of 47 and 100 kOhm; the display's light is off |
| The program running | nothing is driven until `OUT` or the button | the flash chips' clocks low, the display's pins in use |
| **The chip's own loader** (flashing) | inputs, except **IN26 and IN30 (PB10, PB14)**: serial outputs of the loader, which it may drive high (documented) | also PA2, PA6, PA9, PC11, PE13, of which only PE13 is used: the display's |
| `STOP` | inputs again | JTAG, the analogue level let go |

IN26 and IN30 meet only an analyser's inputs, so that does no harm. The PWM, JTAG, console and
analogue pins were chosen among those the loader never drives.

## Putting a program on the board

The board has no ST-LINK. It is loaded over its own USB socket by the loader that is built into the
chip (DFU, documented), with two free tools: `arduino-cli` with the "STM32 MCU based boards" core, and
`dfu-util`. Used on 2026-12-25 with core 3.1.0 and dfu-util 0.11 on macOS.

1. **Build**, from the top of the repository:

   ```sh
   arduino-cli compile --warnings all --build-path /tmp/weact_h743 \
     -b "STMicroelectronics:stm32:GenH7:pnum=WeActMiniH743VITX,usb=CDCgen,xusb=FS,xserial=generic,upload_method=dfuMethod" \
     bench/weact-h743/weact_h743
   ```

2. **Start the loader.** Send `BOOTLOADER` to the program that is on the board: the loader appears at
   once, no button needed. **The first time**, or when the board does not answer: hold **B0**, press and
   release **NR**, let go of B0 after half a second. The buttons are on the front beside the display.
   `dfu-util -l` then lists "Internal Flash".
3. **Load** the program, then start it:

   ```sh
   dfu-util -d 0483:df11 -a 0 -s 0x08000000 -D /tmp/weact_h743/weact_h743.ino.bin
   dfu-util -d 0483:df11 -a 0 -s 0x08000000:leave
   ```

   The program starts without the USB cable being pulled. If it does not, pull the cable and plug it in
   again: some versions of the loader lock the chip's supply settings until power goes (documented).

The serial port is then the board's own USB, `/dev/cu.usbmodem...` on macOS. The baud rate does not
matter. The port goes away while the board resets, so the terminal has to be opened again.

**A program that hangs comes back in the loader by itself.** The chip's watchdog resets it after 16 s
(nominal), and [`loader.h`](weact_h743/loader.h) takes that reset as a wish for the loader. The buttons
are still needed for a program that hangs before the watchdog is started, and for one without
`loader.h`.

The Arduino IDE can build the same (Generic STM32H7 Series, part number "WeAct MiniSTM32H743VITX", USB
support "CDC (generic 'Serial' supersede U(S)ART)"), but its upload calls ST's STM32CubeProgrammer, which
has to be installed. That way was not tried.

## The program

[`weact_h743`](weact_h743/weact_h743.ino), one command per line, one line back, `OK ...` or `ERR ...`.

| Command | What it does |
|---|---|
| `PING`, `ID` | says it is there |
| `ANALYSER <name> [8, 16 or 32]` | which analyser is wired: `DLA32` (as after a reset), `DLA16`, `WEACT`, `OTHER`. Lets go of all outputs and the level; `OUT` then refuses channels it does not have. Without a name it says which one is set |
| `HELD` | lines that something else holds low or high. Drives nothing |
| `WIRES`, `WIRES TIMES` | which lines end at the analyser, and shorts: [above](#are-the-wires-in) |
| `OUT <hex>` | which channels the board drives, bit n for INn; the others are let go |
| `SET <n> <0 or 1>`, `SETM <hex>`, `ALL0` | steady levels on driven channels |
| `PAT <kind> <steps/s> <start value>`, `PAT STOP`, `PAT STATUS` | a pattern on the driven channels; the kinds are in [acceptance.md](../../devices/fnirsi-dla/bench/acceptance.md#the-signals). `loop` goes [up to 30,000,000 steps a second](#how-fast-the-pattern-runs) |
| `PLAY LOAD <steps>`, `PLAY <steps/s> [LOOP]`, `PLAY STOP`, `PLAY STATUS` | any signal, worked out by the computer: [below](#playing-a-signal) |
| `EDGES [0 to 3]` | how sharp the outputs switch: the chip's four speeds, 0 the softest and as after a reset. Without a number it says which one is set. Leave it at 0 ([why](#four-grounds-and-soft-edges)), but for [very fast signals](#very-fast-signals) |
| `DAC <mV> [<hex>]`, `DAC OFF` | the analogue level, 200 to 3,100 mV. The mask names the channels it is wired to, IN16 and IN24 for `DLA32` and IN0 and IN8 for the others; the board does not drive those meanwhile |
| `PLAY TIMED LOAD <steps>`, `PLAY TIMED [LOOP]` | the same with a length for each step: [below](#steps-of-any-length) |
| `PULSE <period> <high> [<high>] [ONCE]`, `PULSE STOP`, `PULSE STATUS` | pulses in steps of 4.17 ns on IN21, IN22, IN30 and IN31: [below](#very-fast-signals) |
| `FAST LOAD <steps>`, `FAST <steps/s> [COUNT]`, `FAST STOP`, `FAST STATUS` | eight outputs at 2 to 133 million steps a second: [below](#very-fast-signals) |
| `LEVEL <mV> [IN23]`, `LEVEL`, `LEVEL OFF` | the same level, measured and corrected; with `IN23` on that input's own wire: [below](#a-level-in-volts) |
| `JTAG ...` | ID, wiring test, pins, state and loading a design, as [with the Nucleo](../../devices/fnirsi-dla/bench/nucleo.md#the-program). The four lines are let go by `JTAG OFF` and after a minute without a JTAG command |
| `PWM` | frequency and duty on the four PWM inputs, or no signal and its level |
| `DISP ON`, `OFF`, `INVERT`, `TURN` | the display: on after a reset; colours the other way and the other way up, for other panels |
| `DISP VERDICT <PASSED or FAILED> [<note>]`, `DISP VERDICT OFF` | how the computer's last check ended, in place of `Idle`, with a note of up to 11 characters such as the time. It stays until the next one or a reset |
| `VERSION` | the program's length and CRC-32, the same as of its file `weact_h743.ino.bin`. The same source gives the same file, in whatever folder it is built (tried once) |
| `DISP ROW <0 to 79>` | one row of the picture, four hexadecimal digits a dot: what was sent, not what the glass shows |
| `STATUS`, `STOP` | what is driven; let go of everything |
| `BOOTLOADER` | lets go of everything and restarts into the chip's loader, for [a new program](#putting-a-program-on-the-board) |

Not in it yet: the console.

**The button K1** goes through `busy`, `slow`, `burst` and `rare` at 100,000 steps a second with start
value 1, then lets go of all outputs. It drives the channels `OUT` named. If none was named it takes
all the analyser has, except where the level is, and only after the check of `HELD`: with a line held
by something else it drives nothing and the display says so. A line that changes at that moment can
slip through the check, so pull the analyser's own outputs off IN0 to IN3 first.

**The PWM inputs** measure from about 1 Hz to 20 MHz: period and high time in the timers, and above
500 kHz the edges counted for up to 20 ms. The duty gets coarse at the top, as a count is 4.2 ns (8 %
at 20 MHz). Measured against the board's ordinary crystal, so not a frequency reference.

### The display

0.96 inch, 160 by 80 dots, controller ST7735S, on the board's own connector (PE10 to PE14, SPI4). From
top to bottom:

| Part | Shows |
|---|---|
| Bar | the analyser that is set and its channels. While a pattern runs, the analogue level or `JTAG` takes the place of the channels if it is in use |
| Large | the pattern's rate in S/s, kS/s or MS/s, with its name and a small wave that moves (it is not the pattern itself). `Levels` or `Idle` without one (`Passed` or `Failed` after `DISP VERDICT`), with the analogue level and JTAG beside it. Red with a count when a refill came late; `A line is in use` when the button refused |
| Blocks | one for each channel, lit when the board drives it, with a colour for each connector of four as in the [drawings](#finding-the-pins) |
| Bottom | P0 to P3: the frequency with the duty as a bar, or `low` or `high` without a signal |

For the WeAct analyser the bar is amber and the bottom says `Never above 3.3 V` and `Set its input level to
3.3 V` in place of the PWM inputs; `OTHER` has a warning there too. The DLA's view has none: that this
board's own pins take 3.3 V at most is in the [rules](#rules-before-connecting-anything) and the drawings.

**It cannot stall a pattern.** The edges come from TIM1 and the DMA alone. The display has no interrupt
and no DMA. A picture is drawn in memory about 30 times a second, and each turn of the main loop sends at
most 48 changed dots of it, about 0.1 ms; the interrupt that computes the next steps goes before that at
any moment. What is left is a few nanoseconds (assumed) when the display's command line and a pattern
write port E at once. `DISP OFF` ends even that: use it for the acceptance run, or compare the checker's
port offsets with it on and off.

Two things learnt from looking at it. Grey shades at the edges of letters look like spots on a display this
small, so the letters use full dots only. And the program cannot see a dot that went wrong on its way, so the
display's whole memory is cleared at the start and one row is sent again with each picture; bright white dots
were seen before this, and which of the changes removed them is not known.

**Without a display everything is the same**: the port makes its own clock and nothing waits for an
answer. The program cannot tell whether one is fitted.

The driver and the letters are ours, the driver from the controller's datasheet. [make_font.py](make_font.py)
holds the letters dot by dot and writes `font.h`; run it in this folder after changing one. The SPI port is run
by the `SPI` library that is part of the Arduino core (GPL-2.0 or LGPL-2.1, not copied here), so that no more
unproven register code is added. That library refuses a port without a data-in pin and then waits forever at
the first byte, which hung the first version on the board; so PE13 is named as that pin and taken back as the
display's command line.

### Checking a program

After a change, and after loading one:

- `python3 bench/weact-h743/check_board.py /dev/cu.usbmodem...` sends every command but `BOOTLOADER` and the JTAG ones
  that drive a line, and compares the answers: refusals, all pattern kinds, `loop`, `PLAY` and `PLAY TIMED` up to 30,000,000 steps a
  second. It drives the outputs. About 40 s.
- [`check_plain.cpp`](check_plain.cpp) tests the plain C++ on the computer; its first lines say how.

### What has been run

On the maintainer's board on 2026-12-25. First with nothing wired:

- **Loading:** the flash read back identical, and the program started without the cable being pulled.
- **`BOOTLOADER`:** the loader appeared at once, and a new program was loaded that way. A build made to
  freeze 4 s after its start came back in the loader by itself about 21 s after its start.
- **Commands:** `PING`, `ID`, `STATUS`, `HELD`, `ANALYSER`, `OUT`, `SETM`, `ALL0` and `PWM` (no
  signal) gave the right answers. So did the refusals: a rate of 1,000,000, `DAC 5000`, an input the
  analyser does not have, `DISP ROW 80`, an unknown command.
- **Patterns:** all of `busy`, `slow`, `burst` and `rare` at 100,000 steps a second, and `busy` at 500,000
  for 45 s with the display on and 277 commands in between: no late refill.
- **Display:** seen by a person: colours, position and orientation are right with the default settings. The
  picture read back with `DISP ROW` was right too.

The commands and patterns ran before the last changes to the letters and to how the display is cleared and
refreshed; the program with those changes was loaded, read back identical and looked at.

Then with one ground and IN0 to IN3 wired to the DLA-32 Plus and the display on: six acceptance runs of 8 to
15 s with `busy`, `slow` and `burst`, up to 500,000 steps a second. All passed, with no step wrong and every
edge at most 35 ns from its place ([the runs](../../devices/fnirsi-dla/bench/acceptance.md#what-has-been-run)).

Then with all 32 outputs wired. Over one ground the runs with eight or more lines failed; **with four grounds
and `EDGES 0` all passed with no step wrong**: `busy` up to 500,000 steps a second, `burst`, and `rare` with
the analyser's trigger, for 5 to 12 s each and with every edge at most 45 ns from its place
([the runs](../../devices/fnirsi-dla/bench/acceptance.md#what-has-been-run)).

Then `loop`, with the same wiring, at up to 30,000,000 steps a second for about 3 s each
([the runs](../../devices/fnirsi-dla/bench/acceptance.md#dense-signals)).

On 2026-12-26, by the board alone: `check_board.py` with 880 right answers, `WIRES` with all 32 lines wired, and the
counts of missed steps [below](#how-fast-the-pattern-runs).

**Not run:** a long run (hours) on an analyser, `one<n>` with four grounds, the levels and edges on the pins
with an instrument, the voltage of the analogue level, the PWM inputs with a signal, JTAG, and the button.

**Open:** once, about 20 s after a start, the USB serial port went away for a moment while the program
kept running (its uptime and state were kept). It was not seen again in the later runs. The cause is not
known.

### How fast the pattern runs

**500,000 steps a second at most, exactly, and 30,000,000 for `loop`.** The chip runs from a 25 MHz crystal: 25 MHz / 5 x 96 is
480 MHz for the processor, half of that for the bus, and the pattern's timer TIM1 counts at 240 MHz
(from the core's clock setup for this board). One step is a whole number of those counts:

- a rate is exact when it divides 240,000,000, for example 100,000 (2,400 counts), 240,000 (1,000) and
  500,000 (480). Others are rounded to the nearest count, at most 0.1 % off, and the reply says the
  rate it became;
- below 3,663 steps a second the counter is divided first, which can add an error of up to 0.003 %; whole thousands
  such as 1,000 stay exact;
- "exactly" is measured in the board's own crystal, which is an ordinary one. The checker follows it.

The edges come from the timer and the DMA, so no work of the processor can move one. The processor
only computes the steps that follow, 512 at a time: at 500,000 a second it has 960 cycles for each and
needs perhaps 100 to 300 (an estimate, not measured). `PAT STATUS` counts the times it came late,
which must stay 0, and did for 45 s at this rate. The timer could go faster; the limit is the checker's,
whose 500 ns tolerance is a quarter of a step at this rate.

**`loop` needs no processor**: the DMA sends the same 1,024 steps again and again, only to the ports with a
driven channel. Its rate must divide 240,000,000. A request that comes while the DMA is still busy with the
one before is lost, and that port stays a step behind. So the timer TIM5 counts the steps due, and `PAT STATUS`
compares each port's place with it; the display shows the most missed in red. While the pattern runs, one or
two missed steps can hide in the time a step is on its way; after `PAT STOP` the count is exact. It is known
only within 1,024 steps, so where very many are missed it is too low.

**Why 30,000,000 is the limit.** Single steps come up to 13 ns late at every rate (seen at 1 GS/s on three
channels, 2026-12-25): about 1 % of the edges by more than 5 ns at 24 and 30 million, 8 to 9 % at 40 million. At 30
million the shortest pulse is still 23 ns of the 33. At 40 million some are 1 to 4 ns, and the checker found wrong
steps although `PAT STATUS` counted none.

**No step is missed up to there, on all 32 channels too** (2026-12-26, by the board's own count): none of
1,800,125,453 in a minute at 30 million, and none in 24 more starts at 24 and 30 million. Before that day port B
(IN26 to IN31) stayed one step behind in every run on 32 channels at those rates, contrary to what stood here. The
likely cause, from trials with other settings: all three streams read four steps ahead at a time and ran empty at
the same step, so the last one was too late for the next. Now each reads one step at a time, and ports E and B are on
the second DMA.

### Playing a signal

`PLAY LOAD` takes the levels of the driven channels step by step, 32 bits a step with bit n for channel n, and
`PLAY` sends them once, or again and again with `LOOP`. The program `dla_play` uses it to send UART, SPI, CAN
and others over the wires ([the runs](../../devices/fnirsi-dla/bench/acceptance.md#decoders-over-the-wires)).

- **Upload:** after `PLAY LOAD <steps>` the board answers `OK PLAY READY 4096`. Then come blocks of that many
  bytes, the last one shorter, each word with its low byte first and each block followed by its CRC-32; the
  board answers each with `OK BLOCK <steps so far>`. A damaged block, 3 s of silence and too many steps are
  refused with the reason, and nothing is loaded then.
- **Length:** a multiple of 4, at most 65,468 steps with channels of one port driven, 32,704 with two ports
  and 21,780 with three. A `PAT` uses the same memory, so load again after one.
- **Levels:** the first step is on the outputs from the upload on, and 100 ms before it goes on. After the last
  step its levels stay; `PLAY STOP` sets all low.
- **Rates** are those of `PAT loop`, and `PLAY STATUS` tells of missed steps in the same way. It says `done`
  when the signal was sent once, and the count is exact then.

The steps are in the chip's SRAM1 and SRAM2, beside the DMA. From the larger AXI SRAM the DMA missed 3 to 131
steps of a signal at 20 to 30 million a second. From the new place none was missed at 24 and 30 million, with
the longest signal on 16, 26 and 32 channels, once and in a loop (2026-12-26).

### Steps of any length

`PLAY TIMED` sends steps that each have a length of their own, from 83 ns to 69.9 ms in ticks of 4.17 ns. So a UART
takes one step for each change instead of one for each step of a fixed rate, two buses that share no clock fit into
one signal, and one bit can be shorter than the others.

```text
PLAY TIMED LOAD 3000     then the blocks, as for PLAY LOAD
OK PLAY TIMED LOAD 3000 steps in 3000 parts, 1250 us on 0000ffff
PLAY TIMED LOOP
OK PLAY TIMED 3000 parts, 1250 us on 0000ffff, again and again
```

- **A step is 8 bytes**, the low byte of each word first: 32 bits with the levels as for `PLAY LOAD`, then 32 bits with
  the length. The length is the low 24 bits, 20 to 16,777,215 ticks of 1/240 µs. **The upper 8 bits must be 0**;
  they are kept for what a step may need later.
- **Wrong signals on purpose need nothing more from the board:** a flipped bit, a missing stop bit or a pulse of 100 ns
  is a step like any other. The computer works out the signal with the fault in it.
- **Length of a signal:** at most 43,626 parts with channels of one port driven, 26,150 with two ports and 18,660 with
  three, and at least 16. A step is one part for each 65,536 ticks (273 µs) begun, so a pause of 10 ms takes 37.
- `PLAY STOP` and `PLAY STATUS` are the same, and the status adds how many lengths came too late. It counts parts.
  `PLAY` and `PLAY TIMED` use the same memory: the last upload counts.

The timer takes each length from its own waiting register, and the DMA fills that a whole step before. The steps
themselves come up to 13 ns late as in every pattern; the delays do not add up. 20 ticks is the limit because in
trials with three ports all lengths were right at 20 and some wrong at 16.

**What was measured** (2026-12-26): the board read its own pins every 33 ns while it sent. On each of the three ports,
with all 32 channels driven, every step had the right levels and its right length to one or two readings: 3,000 steps
of 20 ticks, 1,500 mixed ones up to 1,111 ticks, 20 long ones up to 0.55 ms, and about 100 rounds of a loop. The
longest signals of 20 ticks ran in a loop for 20 s without a late step or length. The analyser has not seen them yet.

### Very fast signals

The DMA ends at 30 million steps a second. Two other parts of the chip go further on some of the wires as they are.
Both drive only inputs that `OUT` named, both end with `STOP` and with every command that sends something else, and
**the board's display goes on working**.

**`PULSE` lets two timers make pulses.** Lengths are in ticks of 1/240 µs (4.17 ns).

```text
OUT 00600000
EDGES 2
PULSE 2400 1             one tick high every 10 µs
PULSE 2400 100 103       IN22 rises 3 ticks before IN21, and both fall together
PULSE 65536 5 ONCE       a single pulse
```

- The first length is for IN21 and IN30, the second for IN22 and IN31. Without a second both are the same.
  IN21 and IN22 share a timer, IN30 and IN31 the other; between the two pairs the offset is not defined.
- The high part is the end of each period, 2 to 65,536 ticks long (273 µs). Short low pulses are a long high part.

**`FAST` lets the display controller send a signal on IN3, 6, 10, 20, 21, 22, 26 and 27**, again and again.

```text
OUT 0c700448
EDGES 2
FAST 125000000 COUNT     a count: IN3 is bit 0, IN27 is bit 7
FAST LOAD 4092           then the blocks, 32 bits a step with bit n for INn, as for PLAY LOAD
FAST 133333333
```

- **64 to 4,092 steps**, a multiple of 4. Behind each round all eight are low for 3 steps, and after 2,044 rounds for 3
  rounds. The controller cannot do without these pauses.
- **The rate** is the nearest the clock can do, within 1 %, and the answer names it: 2,000,000 to 133,333,333. 125, 100
  and 50 million are exact. The board checks the clock before it lets the signal out.
- `FAST STATUS` checks the clock again and says how often data came too late.

**Such signals need sharper edges.** At `EDGES 0` short levels get lost at the pin, so the board refuses these:

| `EDGES` | shortest level of `PULSE` | highest rate of `FAST` |
| --- | --- | --- |
| 0 | 5 ticks, 21 ns | 40,000,000 |
| 1 | 3 ticks, 12.5 ns | 100,000,000 |
| 2 and 3 | 1 tick, 4.17 ns | 133,333,333 |

Sharp edges on many lines disturb the others ([why](#four-grounds-and-soft-edges)): name only the inputs needed in
`OUT`, and set `EDGES 0` again afterwards.

**What the board measured by itself** (2026-12-26). It read its own pins several 100,000 times, spread over all places of
the repeated signal:

- `PULSE`: every length from 1 tick on was right to 0.05 ticks at `EDGES 2` and `3`, and so were offsets of 1 and 3 ticks.
  At `EDGES 0` and `1` some lengths near the limit were one tick off. `ONCE` gave one pulse.
- `FAST`: 4,092 random steps came out right on all eight pins at every rate of the table that was tried, up to
  133,333,333. In one of two runs at the top rate the readings left 3 of the 32,736 levels undecided. Above the
  limits levels were lost: 5 to 9 % of the steps at `EDGES 0` and 60 million. Nothing came too late in 60 s.

**Open, as it takes the analyser:** what arrives behind the wires, how far the eight outputs are apart, and whether
other inputs see something.

### A level in volts

`LEVEL 1500` puts 1,500 mV on PA5, 200 to 3,100 mV as with `DAC`. **`LEVEL 1500 IN23` puts it on IN23 with all wires
as they are**: one of the chip's amplifiers has its output on that pin, PE7. PA5 is then let go.

```text
OK LEVEL 1500 asked, 1499 measured, supply 3364, on 00800000 by its own wire
```

- **How it measures:** first the board's supply, against the reference voltage inside the chip, whose reading ST
  wrote into each chip. Then the level with the chip's ADC, and it corrects until the two agree within 1 mV or four
  times. On IN23 the ADC sees what goes into the amplifier, not the pin; the amplifier's own error is at most
  2.5 mV (documented). The pin's own input must read high or low to match.
- **How right it is:** within 5 mV of what was asked at 200, 700, 1,500, 2,400 and 3,100 mV on both ways, **by the
  chip's own measurement** (2026-12-26). Compare three of them with a meter once; that has not been done.
- `LEVEL` alone measures again, also after a `DAC`. `LEVEL` and `DAC` end each other, and `STOP` and `DAC OFF` end both.
  `OUT` refuses an input the level is on, and the other way round.
- When the measured level is more than 20 mV off, or IN23 is held by something, the answer is `ERR` and it is off.
- **The amplifier is weak**, 0.5 mA and made for up to 50 pF (documented): for a level that stands still, not for
  edges. Whether it is quiet with the wire on it takes an analyser or an oscilloscope to see.

For the [threshold](../../devices/fnirsi-dla/bench/threshold.md) it saves pulling wires as long as one input is
enough: `dla_fw usb3 threshold <file> 23=<volts>`. The difference between the FPGA's banks still needs PA5 on IN16
and IN24.

## What it cannot do that the Nucleo could

- **No drag and drop and no debugger**: a program is loaded with `dfu-util`. A separate ST-LINK on the
  four-pin debug header would give both back.
- **The serial port comes from the program itself.** If the program hangs, the port does too; NR
  brings it back, and without it the board is in the loader after about 16 s.
- **IN4 depends on SB2** (above).
- It is a little slower, 480 MHz against 550; the patterns do not need the difference.

In return an 8 or 16 channel analyser gets all its edges from one write, and the 32 channels take
three ports instead of four.

## Sources

Looked at on 2026-12-25.

| Source | Used for |
|---|---|
| WeAct Studio, [MiniSTM32H7xx](https://github.com/WeActStudio/MiniSTM32H7xx) at `bac8d71`: `README.md`, `Hardware/README.md`, the schematic V1.2 of 2023-07-18, the board drawing and two photos | headers, what each pin also goes to, buttons, the loader, the supply |
| `Datasheet/ST7735S_V1.5` in the same repository | the display |
| ST, STM32H743 datasheet DS12110 revision 11 | pin functions and limits, the reference voltage, the amplifier |
| ST, reference manual RM0433 revision 9 | timers, DMA, the display controller, and where the amplifier is connected (table 245) |
| ST, AN2606 revision 71, "STM32H74xxx/75xxx devices" | the pins the built-in loader uses |
| [Arduino core for STM32](https://github.com/stm32duino/Arduino_Core_STM32) 3.1.0 (BSD-3-Clause, Apache-2.0 for ST's headers): `boards.txt`, `platform.txt`, this board's variant | board names, clocks; its pin comments agree with the schematic |
| WeAct Studio, [LogicAnalyzerV2](https://github.com/WeActStudio/WeActStudio.LogicAnalyzerV2) at `36a5053`: `README.md`, `Doc/usage.md`; issue #324 | the analyser's terminals and limits |
| FNIRSI, DLA-32 Plus [manual V1.2](https://www.fnirsi.com.cn/uploads/file1/20260801/8b81a2843d4acfbf252eb971519e60f01785579063046.pdf), page 05 | the order of the channels on its port |

The board maker's repository is GPL-3.0. Only the documents named here were opened, for facts; its
example code (`SDK/`, `Soft/`) was not.
