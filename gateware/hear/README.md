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
asking. It keeps up to 15 payload words.

On the next credit the design sends the payload back. The 26 free bits of the frame back say
what it saw:

| Bits | |
| --- | --- |
| 25 | the CRC was right |
| 24:21 | the number in the MCU's header |
| 20:16 | the payload words (at most 15) |
| 15:0 | the low 16 of the MCU's free bits |

A credit while no frame waits is kept until one has come. The light is blue while it is
loaded, green for a moment after a frame went back and red for a moment after a CRC was wrong.
The PWM outputs are held low.

## Checking it

`sim/check.sh` runs the testbench. Its model of the block sends frames of 1 to 15 words, some
with valid dropping for two periods in the middle and one with a wrong CRC. It also sends a
frame while the frame back is going out, and gives a credit while a frame is still coming in.
It checks each frame back: its length, the four fields, every word and its CRC. Each of ten
copies with one thing wrong fails the check: words taken while valid is low, the CRC not
checked or checked over the CRC word, ready while the sender is busy, the header taken as
payload, the length one off, the sender starting while the MCU asks or in the clock a frame
ends, a frame sent back twice, the words sent back from the wrong place.

Built with Pango Design Suite 2024.2-SP2 it takes 445 flip-flops and 592 LUTs, with 1.8 ns of
slack on the MCU's clock (image SHA-256 `b3f8c2ee…2cb2`, 2026-12-15).

On the bench, with our firmware with the send command (`0xDC` with 7):

    dla_fw load gateware/hear/build/generate_bitstream/hear_top.bin
    dla_fw hspi echo 1000

`hspi echo` sends frames of 1 to 14 random words with the firmware, each followed by one credit,
and checks the frame back's words and fields.
