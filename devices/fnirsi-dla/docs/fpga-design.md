# FNIRSI DLA-16/32 Plus: the FPGA, as far as it can be known

The analyser's FPGA holds the sampling, the capture buffer, the trigger and the outputs. This note
says what is known about it and, importantly, **how** each thing is known, because the FPGA cannot be
read the way the MCU application can.

## Why the bitstream cannot be reversed

The vendor FPGA image is a **Pango Logos bitstream** (`PGL22G`, package `MBG324`). A bitstream is the
configured state of the fabric, not a design: there is no public tool that turns a Pango bitstream back
into RTL, and doing so would not be a clean-room fact anyway. So, unlike the MCU application (which was
disassembled — see [mcu-firmware.md](mcu-firmware.md)), the FPGA design is **not** recovered from the
vendor image. What is known comes from three places, kept apart below:

- **Container (vendor image):** the bitstream's own framing, read at the file level
  ([FIRMWARE.md](FIRMWARE.md)).
- **Black-box (vendor behaviour):** what the vendor FPGA does as seen over USB and on the bench
  ([PROTOCOL.md](PROTOCOL.md)), and the register writes the MCU application makes to it (disassembly).
- **Open project (source):** the MIT [fnirsi-dla-firmware](https://github.com/megabyte1024/fnirsi-dla-firmware)
  project's own Verilog for the same board, read on 2026-12-07 at the maintainer's request. This is an
  **independent design**, not FNIRSI's — a map of what the board can do and how such a design is built,
  not a description of the vendor's FPGA. Every open-project fact below is marked as such.

## The bitstream container (vendor image)

From [FIRMWARE.md](FIRMWARE.md): the FPGA image follows Pango's general format (UG020005) — 100 `FF`
words, `000000AA`, `08100020` (8-bit configuration bus), the sync word `01332D94`, then Type-1 packets;
the device-ID packet carries `00303899` (shared by PGL22G / PGL22GS). The 16- and 32-channel images
share their first `0x1f759` bytes and then differ (different channel count and pinout). The vendor image
has **no** trailing text marker; the open project's build appends `megabyte DLA16 FPGA design <id>` after
its bitstream so install tools can tell the two apart — so the absence of that marker identifies a vendor
image.

## The part and the board (cross-confirmed)

The open project builds for `set_arch -family Logos -device PGL22G -speedgrade -6 -package MBG324`
(`fpga/build.py`), which confirms and sharpens [hardware.md](hardware.md): **Pango PGL22G, speed grade
-6, MBG324**. Its constraints and clock module give the board's clocking:

- A **50 MHz** oscillator on FPGA pin **B15** (LVCMOS33) — the board's X1 (open project
  `constraints/dla16.fdc`). From it a PLL makes 200 MHz, a 100 MHz reference, 500 MHz I/O clocks and a
  125 MHz word clock (`clock_200m.v`, `fast_inputs.v`).
- The **HSPI** link to the MCU runs at **120 MHz** (8.333 ns clock) — consistent with the CH569's
  120 MHz core ([mcu-firmware.md](mcu-firmware.md)).

These are open-project facts about the board; the vendor FPGA runs on the same board, so they describe
the hardware, not necessarily the vendor design's internal clocking.

## The JTAG port (Pango's description of the part)

Pango Design Suite 2022.2-SP3 comes with a boundary-scan description (BSDL) of the PGL22G in the
MBG324 package, `PGL22G_MBG324.bsm`, version 1.00 of 2017-07-31. The maintainer copied it to the
local workspace on 2026-12-10. It is Pango's file and is not in this repository; these are the
facts from it that our bench program uses. The file calls itself preliminary and "not verified
on silicon", so each fact is to be confirmed on the analyser.

| Fact | Value |
|---|---|
| Instruction register | 10 bits |
| `IDCODE` | `1010000011`; the ID register reads `0000 0000001100000011 100010011001`, that is `0x00303899`, the ID in the vendor bitstream ([FIRMWARE.md](FIRMWARE.md)) |
| `SAMPLE` (also `PRELOAD`) | `1010000000`: reads every pin, drives nothing |
| `EXTEST` | `1010000001`: drives the pins from outside. One bit away from `SAMPLE`; never to be used on the analyser |
| `BYPASS` | `1111111111` |
| Boundary register | 494 cells; cell 0 is next to TDO. Each of the 240 user pins has a cell for its level and one for its output switch, where 1 means "output off" |
| The JTAG pins of the package | TCK H11, TMS G9, TDO G8, TDI H10; no reset pin |
| Highest clock | 25 MHz |
| Other instructions | `USERCODE`, `HIGHZ`, `INTEST`, a group for configuring the part (`ISC_ENABLE`, `ISC_PROGRAM`, `ISC_READ`, `ISC_DISABLE`, `CFGI`, `JDRP`) and thirty private ones |

Confirmed on a DLA-32 Plus on 2026-12-11, with the bench program over P1
([bench/nucleo.md](../bench/nucleo.md#what-has-been-measured)):

- The ID register reads `0x20303899`: the part and maker bits of the file, with a revision of
  2 in the top four bits where the file has 0.
- The instruction register is 10 bits long (measured by shifting through it).
- `SAMPLE` returns 494 bits that make sense with the file's layout: the cell of `CFG_DONE`
  reads 1, and FNIRSI's design drives 46 of the 240 user pins and leaves 194 as inputs.

**The DLA-32 Plus very likely has the DLA-16 Plus's pins for everything but the inputs.** The
open project's constraints file gives a pin to 133 signals of the DLA-16 Plus; it does not say
how they were found. Compared with one `SAMPLE` readout of FNIRSI's design on the DLA-32 Plus
(2026-12-11): all 43 pins that are outputs there (the memory's address and control lines, the
outputs towards the MCU, the light, the four PWM outputs, the two threshold pins) are driven
on the DLA-32 Plus, none of its input or two-way pins was driven at that moment, and only
three more pins are driven: A7, P8 and U4, whose use is not known. The inputs differ: the
pairs are partly the same pins, but on other channels (U17 and U18 are input 3 there and IN9
here; the full lists are in [pinout.md](pinout.md)), and the open design gives both pins of a pair the plain 3.3 V input standard and
samples the first. That is one readout compared with a list, not a test of each pin.

### The inputs of the DLA-32 Plus

All pins of both models, with the open project's list of the DLA-16 Plus, are in
[pinout.md](pinout.md).

Found on one DLA-32 Plus on 2026-12-11 with FNIRSI's design running: the bench's Nucleo drove
one input at a time between 0 V and 3.3 V, and `SAMPLE` showed which boundary cells followed
it in twelve rounds out of twelve ([bench/nucleo.md](../bench/nucleo.md#what-has-been-measured)).
Each input reaches two neighbouring pads, and both follow it the same way round. The pins are
named through Pango's description of the part. Which input is which is taken from the wiring
to the input connector, and was checked against captures through our driver: with the Nucleo
holding one input high, one input low, or a pattern that gives every channel its own code,
272 captures read either exactly that pattern (198) or the pattern of the capture before (74,
a fault of its own, [bench/nucleo.md](../bench/nucleo.md#what-has-been-measured)), and never
another channel. So input n of the table is channel n in the software.

| Input | Pins | Pads |
|---|---|---|
| IN0 | F17, F18 | `R1_PAD3`, `R1_PAD2` |
| IN1 | H13, H14 | `R1_PAD9`, `R1_PAD8` |
| IN2 | H17, H18 | `R1_PAD19`, `R1_PAD18` |
| IN3 | K15, K14 | `R1_PAD17`, `R1_PAD16` |
| IN4 | K17, K18 | `R1_PAD23`, `R1_PAD22` |
| IN5 | M17, M18 | `R1_PAD33`, `R1_PAD32` |
| IN6 | L14, L15 | `R1_PAD39`, `R1_PAD38` |
| IN7 | P18, P17 | `R2_PAD23`, `R2_PAD22` |
| IN8 | M14, M13 | `R1_PAD31`, `R1_PAD30` |
| IN9 | U17, U18 | `R2_PAD17`, `R2_PAD16` |
| IN10 | V17, V18 | `R2_PAD15`, `R2_PAD14` |
| IN11 | V15, U15 | `R2_PAD29`, `R2_PAD28` |
| IN12 | V14, U14 | `R2_PAD27`, `R2_PAD26` |
| IN13 | V12, U12 | `R2_PAD7`, `R2_PAD6` |
| IN14 | T11, R11 | `R2_PAD11`, `R2_PAD10` |
| IN15 | V10, U10 | `R2_PAD3`, `R2_PAD2` |
| IN16 | G16, F16 | `R1_PAD7`, `R1_PAD6` |
| IN17 | G17, G18 | `R1_PAD11`, `R1_PAD10` |
| IN18 | J16, H16 | `R1_PAD15`, `R1_PAD14` |
| IN19 | J17, J18 | `R1_PAD21`, `R1_PAD20` |
| IN20 | L17, L18 | `R1_PAD25`, `R1_PAD24` |
| IN21 | M16, L16 | `R1_PAD29`, `R1_PAD28` |
| IN22 | N17, N18 | `R1_PAD35`, `R1_PAD34` |
| IN23 | N16, N15 | `R1_PAD37`, `R1_PAD36` |
| IN24 | R18, R17 | `R2_PAD21`, `R2_PAD20` |
| IN25 | T17, T18 | `R2_PAD19`, `R2_PAD18` |
| IN26 | T16, R16 | `R2_PAD25`, `R2_PAD24` |
| IN27 | U16, V16 | `R2_PAD31`, `R2_PAD30` |
| IN28 | T13, R13 | `R2_PAD35`, `R2_PAD34` |
| IN29 | V13, U13 | `R2_PAD5`, `R2_PAD4` |
| IN30 | V11, U11 | `R2_PAD9`, `R2_PAD8` |
| IN31 | T10, R10 | `R2_PAD1`, `R2_PAD0` |

Inputs 0 to 6, 8 and 16 to 23 are in bank R1, the others in bank R2. All sixteen input pairs
of the DLA-16 Plus are input pairs here too, in the same order: IN6 to IN13 are its inputs 0
to 7, and IN22 to IN29 its inputs 8 to 15.

Two things in it matter for the pin search ([bench/nucleo.md](../bench/nucleo.md)):

- The file names each pin by its pad (`R0_PAD16`) and maps the pad to the package pin (`B15`).
  B15 is the pin the open project gives for the 50 MHz oscillator, so the two namings meet.
- Its own note says that it describes every pin as a plain two-way pin, and that a design using
  differential pairs or reference voltages needs a description of its own. So the levels read
  on the analyser's inputs, which probably are such pairs
  ([hardware.md](hardware.md#the-dla-32-plus-board)), may not be meaningful.

The maintainer reports (2026-12-10) that the suite offers this part for a new project; our
first design builds with it ([gateware/blink](../../../gateware/blink/README.md)). Its
conversion of a bitstream into an SVF file, the usual form of a JTAG loading sequence, refuses
this part (2026-12-11): it is for Pango's CPLDs.

### Loading over JTAG (Pango's guides)

Pango publishes the steps for its Compact CPLDs (UG030004, table 8-6). Its guide for this
family (UG020005) has no JTAG steps; the guide for the Logos2 family (UG040005) lists the same
instruction codes. The steps below are Pango's for the CPLDs; they hold for the PGL22G too: our first
load followed them and worked (2026-12-11, [bench/nucleo.md](../bench/nucleo.md#what-has-been-measured)).

| Instruction | Code | What it does |
|---|---|---|
| `IDCODE` | `1010000011` | selects the ID register; what a reset selects |
| `JRST` | `1010001010` | resets everything but the JTAG port, in Run-Test/Idle |
| `CFGI` | `1010001011` | configuration data goes in through the data register |
| `CFGO` | `1010001100` | configuration data comes out (not used by us) |
| `JWAKEUP` | `1010001101` | starts the loaded design, in Run-Test/Idle |

1. Load `JRST`, then at least one clock in Run-Test/Idle.
2. Load `CFGI` again and again until the state bits say `INIT_FLAG_N` is high.
3. Shift the whole bitstream through the data register, the high bit of each byte first.
4. Go to Test-Logic-Reset.
5. Load `JWAKEUP`, then at least 30 clocks in Run-Test/Idle.

**The state bits.** Whenever an instruction is loaded, the ten bits that come out are, for the
CPLDs, from the first: `0`, busy, wake-down over, wake-up over, `INIT_FLAG_N`, initialised,
two bits of the CPLDs' own programming mode, `0`, `1`. The DLA-32 Plus with FNIRSI's design
running reads `0001110001` ([bench/nucleo.md](../bench/nucleo.md#what-has-been-measured)),
which fits.

**The files.** The suite's `.sbit` file is a header and then the configuration data; its
`.bin` file is that data alone (compared on our own blink design: the header was 1636 bytes
and ended with the data's length). The data starts with padding of `FF` bytes and the
synchronisation word `01332D94`, which UG020005 names. For the PGL22G it was 763,724 bytes.

**The pins while and after loading.** Until a design is awake, every pin is high-impedance.
After that the pins a design does not use are what the bitstream setting "Unused IO Status"
says (UG020005, table 3-1; in the suite under Project Setting, Generate Bitstream, General).
The suite offers `UNUSED`, `PULLUP`, `PULLDOWN` and `KEEPER` there (the maintainer's report).

## The input path (open project)

How the open design reaches 1 GS/s on 16 channels (`fast_inputs.v`):

- Each of the 16 inputs goes through a Pango `GTP_ISERDES` in **IDES8** mode — an 8-to-1 deserialiser.
  At a 500 MHz I/O clock sampling both edges, that is **1 GS/s per channel**, delivered as a 125 MHz
  stream of 8-bit-per-channel words (16 channels → a 128-bit sample bus).
- The inputs are split across **two clock banks** (`BANK_R1_CHANNELS = 0x0305`, i.e. channels 0, 2, 8, 9
  on bank R1, the rest on R2), each with its own `bank_pll`, to meet I/O timing — a board-layout fact.
- Each input reaches the FPGA as a pair of pads, `input_p` and `input_n`. Neither board has
  comparator parts ([hardware.md](hardware.md#the-board), photos), so the comparing with the
  threshold most likely happens in the FPGA's own differential inputs. That is an inference from
  the photos and the pad names; an earlier version of this note said the comparators sit before
  the FPGA, which the photos do not support.

The DLA hardware captures all 16 (or 32) lanes; the open project is 16-channel only, and streaming only
— its own limit, not the board's ([FIRMWARE.md](FIRMWARE.md)).

## Sample-rate division and capture (open project)

`capture_core.v` turns the 1 GS/s stream into the selected rate by keeping one sample every *spacing*
steps, where `rate_code` (0–14) selects the spacing: 0→1, 1→2, 2→4, 3→5, 4→8, 5→10, and so on. This is
the FPGA counterpart of the fifteen-rate table the driver and the MCU image already use (1 MS/s … 1 GS/s,
[PROTOCOL.md](PROTOCOL.md), [FIRMWARE.md](FIRMWARE.md)); the open design's default `rate_code` is 14
(the top rate). Channels are packed into lanes (`lanes_log2`, default 4 = 16 channels) with a
configurable slot order (default identity `0xFEDC…3210`).

## Streaming, packing and the buffer (open project)

- **Packing** (`stream_packer.v`): a delta / run-length mode that sends only bytes that changed since the
  previous sample, with a "quiet run" counter for unchanged stretches — the "packed" capture the driver
  knows from the start frame ([PROTOCOL.md](PROTOCOL.md)). Blocks are 1024 32-bit words
  (1023 of data when framed).
- **The buffer** (`ddr3_memory.v`): a DDR3 controller **written from scratch, with no Pango memory IP** —
  a `×16` DDR3 interface (`dq[15:0]`, two `dqs`, `ba[2:0]`, `addr[15:0]`). This is the board's 512 MB
  DDR3 at 100 MHz ([hardware.md](hardware.md)); the open controller buffers capture lines when the host
  is not reading, and flags a memory error on a read-back mismatch.
- **Flow control with the MCU:** the FPGA raises request / data-valid lines and the MCU grants "credits"
  (blocks in flight), over the HSPI side-band pins the MCU drives (`PB22/23/24`, `PA18/PA6` —
  [mcu-firmware.md](mcu-firmware.md)).

## The HSPI register link (open project, partly cross-confirmed)

`hspi_link.v` is the FPGA end of the MCU link. It is a state machine over the 32-bit HSPI bus that:

- decodes **register writes** (`access_register[15:0]`, `write_value[15:0]`, `write_strobe`) and answers
  **register reads** with a `read_value`;
- sends capture blocks with a **CRC-32** (seed `0xFFFF_FFFF`) and frames marked `0x5AC0` (normal) or
  `0x5AC1` (short form), acknowledged with the code `0xF0`.

The MCU side matches this: the open MCU writes a 32-bit word `(reg << 16) | value` and reads back a
5-byte reply with a status/CRC check ([mcu-firmware.md](mcu-firmware.md)).

**Register map — vendor writes, cross-checked.** The vendor MCU application does not write FPGA registers
one at a time: it pushes `(register, value)` steps into a 2048-entry ring buffer (at RAM `0x20002118`;
push `0x64a4`, pop `0x64e6`) that a runner drains over HSPI — the same queue-and-runner shape the open
project uses (`fpga_steps.c`, 512 steps). Reading those pushes out of the disassembly gives the register
numbers the vendor's capture, PWM and threshold handlers actually write:

`0x0B, 0x20, 0x21, 0x30, 0x31, 0x34, 0x35, 0x36–0x3D, 0x41, 0x42, 0x5B, 0x5E, 0x60, 0x63, 0x64, 0x96,
0x99`.

Much of this **matches the open project's own map**, which means the open numbering is a good guide, not
just a parallel invention:

| Register | Open-project name | Agreement |
|---|---|---|
| `0x0B` | `REG_CONTROL` | same |
| `0x20`, `0x21` | `REG_CHANNEL_ORDER` (…`0x21` last) | same range |
| `0x30`–`0x3D`, `0x5E`, `0x60`, `0x63`, `0x64` | PWM-config words (`pwm_word_index`) | same ranges |
| `0x42` | `REG_LIGHT` | same |
| `0x96` | `REG_ARM = 0x97` | adjacent, not identical |
| `0x5B` | — (toggled `0`/`1` as a latch/commit strobe) | vendor-specific |
| `0x99` | — (takes `16`, `500`, `1000`: a count or divider) | vendor-specific |
| `0x41` | — (near `REG_LIGHT`) | vendor-specific |

So the vendor register map is now **partly established from the vendor binary**, and it lines up with the
open project's in the control, channel-order, light and PWM/threshold blocks. The exact per-register
*values* and the meaning of `0x5B`, `0x96`, `0x99` and `0x41` are only partly traced; the diagnostic and
DDR-debug registers (`0xE0–0xFF`, `0xD0–0xDC`) are the open project's own and were not seen written by the
vendor start path.

## Outputs: PWM, threshold and the light (open project)

- **Six PWM generators** (`PWM_COUNT = 6`, `pwm_output.v` is a plain down-counter with `period` and
  `high_ticks`). Four drive the external signal-generator pins `pwm_out[3:0]` (28-bit, the four outputs
  the driver and manual describe). 
- **The input threshold is itself a PWM** (11-bit) filtered to a DC level on the `threshold_level` /
  `threshold_sign` pins — the comparator reference is set by a PWM-driven DAC, not a dedicated DAC chip.
  This is why the threshold float constants in the MCU image ([mcu-firmware.md](mcu-firmware.md)) convert
  a voltage into a PWM duty.
- **An RGB LED** (`led_light.v`, active-low, default red) — the status light the `0x87` command drives
  ([mcu-firmware.md](mcu-firmware.md)).
- **An ADC monitor** (`adc_monitor.v`) reads an on-board ADC for temperature (an over-temperature flag),
  so the board has a housekeeping ADC beside the capture path.

## What this means for Logica's gateware

- The board can do more than the open 16-channel streaming design shows; the vendor FPGA also does the
  Buffer (DDR3-backed) mode and 32 channels. Our own gateware, when it comes, is written new
  (`gateware/README.md`); these are facts about the target, not code to copy.
- The open project proves a **vendor-IP-free** path on this part (its own DDR3 controller, Pango GTP
  primitives for the fast inputs, PLL-only clocking), which matters for the "no un-redistributable IP"
  rule in the gateware note.
- The register map must be established against the **vendor** FPGA (black-box writes + reads), not taken
  from the open project; only the PWM/threshold block is cross-confirmed so far.

## Still open (FPGA)

1. The vendor FPGA's **capture-control register map** — the register numbers the start/PWM/threshold
   handlers write are now read from the disassembly (above), but the exact value and meaning of several
   (`0x5B`, `0x96`, `0x99`, `0x41`) are not yet pinned down. See the open questions in
   [mcu-firmware.md](mcu-firmware.md).
2. On the board: which supply voltage the memory gets (1.35 V or 1.5 V), what the driven pins P8
   and U4 are for, and what levels the FPGA's mode pins have. Where the mode and configuration
   pins are is known since 2026-12-15 ([pinout.md](pinout.md#what-pangos-suite-calls-the-pins)).
   The FPGA loads itself
   from the flash U38 once the MCU switches its supply on (measured 2026-12-13,
   [pinout.md](pinout.md#the-pins-the-fpga-loads-itself-through-dla-32-plus)); how an image is
   loaded without the flash and without the JTAG header is open. The memory's part number, the pinout
   and the DLA-32 Plus's 32 inputs are known since 2026-12-11 ([hardware.md](hardware.md),
   [pinout.md](pinout.md)); the DLA-32 Plus's other pins are taken to be the DLA-16 Plus's and have
   not been tested one by one.
3. Everything inside the vendor bitstream: it cannot be turned back into a design.

## Sources

- The open firmware project's full Verilog (`fpga/rtl/*.v`, `fpga/constraints/dla16.fdc`,
  `fpga/build.py`), MIT, read on 2026-12-07 at the maintainer's request as a source of facts, not copied.
  See [PROVENANCE.md](PROVENANCE.md).
- The vendor MCU application's FPGA register writes, from the local disassembly
  ([mcu-firmware.md](mcu-firmware.md)); no vendor binary is committed.
- [FIRMWARE.md](FIRMWARE.md) and [hardware.md](hardware.md) for the bitstream container and the board
  parts; [PROTOCOL.md](PROTOCOL.md) for the black-box behaviour.
- [Pango Logos Family FPGAs Configuration, UG020005 V2.3](http://www.pangomicro.com/en/uploads/87196503_1711095867.pdf)
  for the bitstream format and device IDs.
- [Pango Logos2 Family FPGA Configuration, UG040005 V1.3](https://www.pangomicro.com/en/uploads/69345021_1729131793.pdf)
  and [Pango Compact Family CPLD Configuration, UG030004 V1.7](https://www.pangomicro.com/en/uploads/10985763_1711095246.pdf)
  for the JTAG instructions, the loading steps and the state bits.
- Pango's boundary-scan description `PGL22G_MBG324.bsm` from Pango Design Suite 2022.2-SP3, read
  locally on 2026-12-10 for the facts in the JTAG section; the file is not committed.
