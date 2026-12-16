# hear: frames from the MCU

A design for the FPGA of the FNIRSI DLA-16/32 Plus that receives frames from the MCU over the
HSPI link and sends each one back on the next credit. It is the first half of taking settings
from the MCU (start and stop, the rate, the threshold): a receiver for the MCU's frames, checked
from both ends. It is for the bench: built and loaded over USB without a flash write, it
replaces nothing.

| File | What it is |
| --- | --- |
| `rtl/hspi_receiver.v` | Receives one frame of the MCU's block: header, payload, CRC-32 checked |
| `rtl/hear_top.v` | The design: the receiver, the send design's sender, the echo between them |
| `sim/hear_tb.v` | A model of the MCU's block in both directions; checks every frame back |
| `sim/check.sh` | Runs it in Icarus Verilog |
| `constraints/hear.fdc` | The stream design's pins and clocks |
| `build.tcl` | Builds it with Pango Design Suite |

## What it does

The MCU's block sends as [hspi-research.md](../../firmware/application/docs/hspi-research.md)
describes: it raises its request, waits for our ready, and then puts out the header, the payload
and the CRC on the 32 data lines, one word in each period of its 120 MHz clock while its valid is
high, changing them where the clock falls. The receiver takes them where the clock rises, so it
runs on the MCU's clock and nothing crosses between clocks. It raises ready only while its own
sender is idle (the data lines are shared), and the sender starts only while the MCU is not
asking. It keeps up to 511 payload words in a block RAM (the firmware sends at most 256).

On the next credit the design sends the payload back. The 26 free bits of the frame back say
what it saw:

| Bits | |
| --- | --- |
| 25 | the CRC was right |
| 24:21 | the number in the MCU's header |
| 20:12 | the payload words |
| 11:0 | the low 12 of the MCU's free bits |

A credit while no frame waits is kept until one has come. The light is blue while it is
loaded, green for a moment after a frame went back and red for a moment after a CRC was wrong.
The PWM outputs are held low.

## Checking it

`sim/check.sh` runs the testbench. Its model of the block sends frames of 1 to 15 words and of
255 and 256, some with valid dropping for two periods in the middle and one with a wrong CRC. It also sends a
frame while the frame back is going out, and gives a credit while a frame is still coming in.
It checks each frame back: its length, the four fields, every word and its CRC. Each of twelve
copies with one thing wrong fails the check: words taken while valid is low, the CRC not
checked or checked over the CRC word, ready while the sender is busy, the header taken as
payload, the length one off, the sender starting while the MCU asks or in the clock a frame
ends, a frame sent back twice, the words sent back from the wrong place, only 15 words kept, the
length field too narrow.

Built with Pango Design Suite 2024.2-SP2 it takes 422 flip-flops, 575 LUTs and one block RAM,
with 1.8 ns of slack on the MCU's clock (image SHA-256 `e2de8ccb…c8fb`, 2026-12-15).

On the bench, with our firmware that can send to the FPGA (`0xDC` with 7 to 9):

    dla_fw load gateware/hear/build/generate_bitstream/hear_top.bin
    dla_fw hspi echo 1000

## On a device (2026-12-16)

Loaded into the maintainer's DLA-32 Plus with `dla_fw load`, without a flash write, running our
firmware 0.2.0 with the send commands (19,960 bytes, CRC-32 `0x2aa20b32`):

- `hspi echo 20`, `hspi echo 1000` and `hspi echo 5000`: 6,020 frames went to the FPGA and came
  back, about 150,000 words, every word right; the FPGA found every CRC and number right.
  Frames of 15 to 256 words were among them.
- `hspi send` of 1, 14 and 256 words: the block said each was sent after 0.2, 0.3 and 2.4 µs.
- A run of `hspi echo` straight after another fails at its first frame with the block's
  number error (status `0x04`): `hspi echo` switches the block off and on, which puts the MCU's
  receive number back to 0, while the design counts on. Loading the design again before each
  run is the way round, as for the stream design's relay; the capture designs will start
  their count again when the MCU tells them to start.

`hspi echo` sends frames of random words with the firmware, mostly of 1 to 14 words and every
eighth of 15 to 256, each followed by one credit, and checks the frame back's words and fields.
`hspi send` with another design loaded (stream, which takes no frame) shows what the firmware
does when a frame does not go: after 10 ms it switches the block off and on again. On the
device that happened for frames of 4 and 256 words, and `hspi blocks 20` then read the
stream design's blocks right, as it does without the failed send.
