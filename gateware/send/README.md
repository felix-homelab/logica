# Send: a design that sends frames to the MCU over the link

**Built and loaded over USB on one DLA-32 Plus (2026-12-15). A build with a link clock of
20 Hz was read off the MCU's pins there: 43 frames, each with its header, payload and CRC as
intended. The MCU's HSPI block receives its frames at 25 MHz, one at a time and back to
back, with every word right
([the firmware's results](../../firmware/application/README.md#the-link-to-the-fpga-2026-12-15)).
Nothing here is for installing.**

A design for the FPGA of the FNIRSI DLA-16/32 Plus, and the first of ours that uses the link
to the MCU as the MCU's HSPI block wants it
([firmware/hspi-research.md](../../firmware/hspi-research.md)). It is the FPGA's half of the
first step of the capture path: frames with known contents, for the firmware's receiver to
be written and checked against.

## What it sends

One frame for every change of the MCU's credit line (`from_mcu[4]`, FPGA pin D6, MCU pin
PB23). The level of that line when the design starts is not a credit. Up to 255 credits are
remembered while a frame is going out.

A frame, one word of 32 bits in each period of the link's clock:

| Word | What it holds |
|---|---|
| header | bits 31 and 30: 0. Bits 29 to 26: the frame's number, counting from 0 and wrapping at 16. Bits 25 to 0: the frame's count since the design was loaded |
| 256 payload words | word i of frame n is `{n, i}`, 16 bits each |
| CRC | CRC-32 over the header and the payload |

The CRC is the one the research document describes from the open project's design:
polynomial `0x04C11DB7` bit-reversed, started at all ones, each word taken lowest bit first,
inverted at the end. **It has no second source and has not met the MCU's block.** The two top
bits of the header are 0 because their meaning is not known for certain.

How a frame goes, on the four lines the FPGA sends and the MCU's ready:

1. The FPGA raises the request (`to_mcu[1]`, B10, the MCU's `HRACT`).
2. The MCU raises its ready (`from_mcu[3]`, C6, the MCU's `HTACK`).
3. Seven periods later the FPGA raises valid (`to_mcu[2]`, A10, `HRVLD`) and puts out the
   header, then a word in every period.
4. After the CRC it takes valid back and lets go of the data lines, and a period later the
   request. The next frame waits until the MCU's ready is low again.

The link's clock (`to_mcu[0]`, E7, the MCU's `HRCLK`) is made here and always runs: 25 MHz,
half the board's oscillator. The lines change where it falls and the MCU takes them where it
rises, 20 ns later. That is a fifth of the 120 MHz the MCU sends at; a clock of the sender's
own is what the block's datasheet draws, and no source we read does it with this MCU, so
this is one of the things the design is there to find out. The FPGA's ready for frames from
the MCU (`to_mcu[3]`, E8) stays low: it takes none. The MCU's acknowledge has to be off.

The light blinks blue, about 0.7 s on and 0.7 s off, and is green for about 0.3 s after a
frame. The four PWM outputs are held low, which is off.

## On a device

Loaded with `dla_fw load` into a DLA-32 Plus running our firmware, which cannot receive:
its HSPI block is off and the pins are plain port pins. So the handshake was stepped through
by hand with `dla_fw line` and `dla_fw ports`:

- The link's clock is there: PA19 read high in some readings and low in others.
- Before a credit the request (PA18) and valid (PA6) are low.
- PB23 changed: the request goes high and stays high while the MCU's ready (PA10) is low.
- PA10 set high: the request is low again at the next reading, so a frame went out and ended.
- A second change of PB23 with PA10 low raises the request again; PA10 high ends it again.

What that shows: the design runs, the credit line, the request and the ready are the pins
the pinout says, and the sender's sequence gets through. It does not show any word of a
frame: the frame lasts 10 µs and port readings come a few thousand times a second.

For the words, a second build was loaded with the link's clock at 20 Hz and frames of four
payload words (`HALF` 1,250,000 and `WORDS` 4 in `send_top`'s parameters; not committed).
`dla_fw sent` gives a credit and the ready by hand, reads the MCU's pins about 6,500 times a
second while the frame goes out, takes the data lines' levels wherever the clock rose with
valid high, and checks the frame on the computer
([`sent.rs`](../../devices/fnirsi-dla/driver/src/sent.rs)):

```text
Frame 12: 3c00000f 000f0000 000f0001 000f0002 000f0003 c5c48de7
Frame 13: 00000010 00100000 00100001 00100002 00100003 2c2e791a
```

43 frames in three runs, every one right: the two top bits 0, the number counting and
wrapping from 15 to 0, the count, the four words, and the CRC as the computer works it out
from the words before it. That shows what the simulator could not: **the FPGA drives all
32 data lines, each reaches the MCU pin the pinout gives for it** (the CRCs have every line
high and low), valid and the request frame the words as intended, and the design counts
right on the device. It is the same logic as the 25 MHz build with a longer divider; what
25 MHz does to the edges on these lines it does not show.

The light was not looked at. After each session the flash's design was loaded again
(`dla_fw supply reload`).

## Files

| File | What it is |
|---|---|
| [`rtl/hspi_sender.v`](rtl/hspi_sender.v) | the sender: handshake, header, CRC, the link's clock |
| [`rtl/send_top.v`](rtl/send_top.v) | the design: credits, the frames' contents, the light |
| [`constraints/send.fdc`](constraints/send.fdc) | the pins and the clock |
| [`sim/send_tb.v`](sim/send_tb.v) | the check in a simulator, with a model of the receiving end |
| [`build.tcl`](build.tcl) | the build with Pango Design Suite |
| [`PROVENANCE.md`](PROVENANCE.md) | what was looked at to write this |

## Checking it in a simulator

With Icarus Verilog, from the repository's root:

```text
iverilog -g2005 -o send_tb.vvp gateware/send/sim/send_tb.v gateware/send/rtl/send_top.v gateware/send/rtl/hspi_sender.v
vvp send_tb.vvp
```

The testbench is the receiving end as the research document describes it: it answers the
request with its ready after a while, takes a word at every rising edge while valid is high,
and checks each frame: the number, the count, every payload word, and the CRC, which it works
out byte by byte in its own way. It also checks the wire: seven periods before the first
word, no gap in valid, the request a period longer than valid, nothing changing at the edge
the MCU takes it on, the data lines let go outside a frame. It asks for frames one at a
time, three at once and with the ready held back, and checks that no frame comes that was
not asked for.

It passes (2026-12-15, Icarus Verilog 12.0): 24 frames. It fails as it should for 19 copies
with one thing wrong each, among them: the CRC not inverted, started at 0, with another
polynomial, or without the header; fewer periods after the ready; lines changing where the
clock rises; a number that does not count; a word too few; data lines never let go; the
request falling with valid; the level at the start taken for a credit; credits not counted.

The model is made from the same document as the design. It checks that the design does what
we read, not that we read it right.

## Building it

With Pango Design Suite's shell, from the repository's root:

```text
mkdir gateware/send/build
pds_shell -file gateware/send/build.tcl -work_dir gateware/send/build
```

Built on 2026-12-15 on the maintainer's build server (Pango Design Suite 2024.2-SP2):
194 registers, 380 LUTs, no block RAM; 12.4 ns to spare of the 20 ns period.
`send_top.bin` is 763,724 bytes, SHA-256
`df456c7b8a6e34ae0544a2f3c1609b2805238a95ae2bb8d610e7d2aaa444842e`. The slow build that was
read off the pins has SHA-256
`36c5a33d5810fa21f701f48b8d29f21cc58e0b33b02a62af442fd5e12b127fbb`.

The 32 data lines and the four lines to the MCU are driven at 4 mA with the slow slew, which
is enough for 25 MHz. The paths from the registers to the pins are not constrained: every
line has 20 ns either side of the edge, and the suite is not asked to keep them alike.

The sender also takes `HALF = 0`, a word in every clock of `clk`, for the stream designs' link
at 120 MHz; the clock to the MCU is then sent back by the design that has the sender
([gateware/stream](../stream/README.md), "The link at 120 MHz"). This design keeps its 25 MHz.

## Not done

- **A frame the block should refuse.** The design sends only good frames, so what the MCU's
  block does with a wrong CRC has not been seen.
- **Starting the numbers anew** in this design. The frame number starts at 0 when the design
  is loaded and never again; a block that is switched on a second time expects 0 and flags
  every frame. The sender can set it to 0 (`zero`) and give way to the MCU (`yield`), which
  the capture designs use at a start from the MCU ([gateware/stream](../stream/README.md));
  this design ties both off.
- Faster than 25 MHz. The link carries 120 MHz in the open project's design, clocked from
  the MCU's clock; this design does not use that clock.
- Frames from the MCU, and the acknowledge.
