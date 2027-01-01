# Facts for the HSPI link between the FPGA and the CH569

**A research note, not a design.** It was written before either end of the link existed. Since
then a design of ours sends frames ([gateware/send](../gateware/send/README.md)) and the
firmware receives them on a DLA-32 Plus; what that showed is in section 9 and carries the mark
**[M]**. Everything else was untried that day; the link has since run at 60 and 120 MHz
(section 9 and `gateware/stream/README.md`, "The link at 120 MHz", 2026-12-18).

Written on 2026-12-15 by an AI agent (Claude) as a research task at the maintainer's request. No
vendor binary was opened and nothing was disassembled. This is a facts document, not a design: it
says what must happen on the wires for the CH569's HSPI block to accept a frame, what firmware
must set up to receive and to send, where each fact comes from and how sure it is.

## How to read the marks

Every statement carries one of these marks.

| Mark | Meaning |
|---|---|
| **[D]** | Documented by WCH for the CH569: the datasheet `CH569DS1`, English edition V1.2, chapter 10 (HSPI) and the chapters on pins, clocks, interrupts and GPIO. |
| **[E-bsp]** | Seen in example code: `hydrausb3/wch-ch56x-bsp` (Apache-2.0), `drv/CH56x_hspi.c`, `drv/CH56x_hspi.h`, `drv/CH56xSFR.h`. |
| **[E-lib]** | Seen in example code: `hydrausb3/wch-ch56x-lib` (Apache-2.0), `src/wch-ch56x-lib/hspi/` and `hspi_scheduled/`. |
| **[E-fw]** | Seen in example code: `hydrausb3/hydrausb3_fw` (Apache-2.0), the example `HydraUSB3_DualBoard_HSPI` (two CH569 boards, one sends, one receives). |
| **[E-mit]** | Seen in example code: the local clone of `megabyte1024/fnirsi-dla-firmware` (MIT), which runs on the DLA-16 Plus. It is the only source with an FPGA on the other end of the link. |
| **[O]** | Our own repository: a measurement or a fact the maintainer wrote down. |
| **[M]** | Measured on a DLA-32 Plus with our own firmware and our own FPGA design on 2026-12-15 (section 9). |
| **[I]** | Inference of this document. Not stated by any source. |

**The most important findings first.**

- **The block is documented.** Unlike the USB 3 block, HSPI has a full chapter in the datasheet:
  signals, packet format, handshake, register map **[D]**. What the datasheet does not give is
  any timing number (no setup or hold time, no highest clock frequency for the receive clock) and
  no detail of the CRC beyond its polynomial.
- **The board wires the FPGA to exactly the pins the HSPI block uses.** All 8 control lines and
  all 32 data lines of the measured table in `pinout.md` are the datasheet's pins, bit for bit
  (section 1.3). There is no mismatch.
- **A frame is: one 32-bit header word, the payload, one CRC word**, clocked one word per clock
  edge while "valid" is high, between a request/ready handshake (sections 2 and 3) **[D]**. The
  receiver takes the end of the request line as the end of the frame.
- **The CRC in 32-bit mode is the common CRC-32** (polynomial `0x04C11DB7` **[D]**; processed
  low bit first, start value all ones, result inverted **[E-mit]**) over header and payload.
- **The receiver compares a 4-bit sequence number in the header with its own.** A frame with the
  wrong number or a wrong CRC is flagged and, in acknowledge mode, not acknowledged **[D]**.
- **The acknowledge is optional** (a bit in the receiver's configuration) and is a one-word frame
  of its own in the other direction, without header or CRC, whose low byte is `0xF0`
  **[D]**, **[E-mit]**.

## 1. The signals and their pins

### 1.1 The eight control lines

The block has a transmit group and a receive group of four lines each. The transmit group of one
end is wired to the receive group of the other, and both ends have both groups, so each end can
send; the 32 data lines are shared, so only one end sends at a time (half duplex) **[D]**.

| Signal | CH569 pin | Direction at the MCU | Wired to (other end) | Meaning | Mark |
|---|---|---|---|---|---|
| `HTCLK` | PA11 | out | its `HRCLK` | Clock of what the MCU sends. Runs at the system clock frequency, whenever the block is enabled | [D] |
| `HTREQ` | PA9 | out | its `HRACT` | The MCU asks to send, high = active | [D] |
| `HTRDY` | PA23 | in | its `HTACK` | The other end says it is ready to receive, high = ready | [D] |
| `HTVLD` | PA21 | out | its `HRVLD` | The data lines hold a word of the MCU's frame in this clock period, high = valid | [D] |
| `HRCLK` | PA19 | in | its `HTCLK` | Clock with which the MCU samples what it receives | [D] |
| `HRACT` | PA18 | in | its `HTREQ` | The other end asks to send | [D] |
| `HTACK` | PA10 | out | its `HTRDY` | The MCU says it is ready to receive | [D] |
| `HRVLD` | PA6 | in | its `HTVLD` | The data lines hold a word of the other end's frame | [D] |

The names are the datasheet's. `HTACK` is, despite the "T", a line of the receive group, and
despite the "ACK" it is the ready line, not the acknowledge. The header of the support package
has the same pins under short names (`bHSPITCK` PA11, `bHSPITRQ` PA9, `bHSPITRY` PA23, `bHSPITV`
PA21, `bHSPIRCK` PA19, `bHSPIRAT` PA18, `bHSPITAK` PA10, `bHSPIRV` PA6) **[E-bsp]**.

Other uses of the same pins that can get in the way **[D]**:

- PA10 and PA11 are also the clock and data of the 2-wire debug interface (`TCK`, `TIO`). With
  `DEBUG_EN` set in the chip's configuration word they are the debug port.
- PA9 is also `TMR0` and the write strobe of the 8-bit bus; PA6 also a UART pin and a bus line.
  None of these is on unless firmware enables it.

### 1.2 The data lines

| Line | Pin | Line | Pin | Line | Pin | Line | Pin |
|---|---|---|---|---|---|---|---|
| `HD0` | PA5 | `HD8` | PB20 | `HD16` | PB0 | `HD24` | PA16 |
| `HD1` | PA4 | `HD9` | PB19 | `HD17` | PB1 | `HD25` | PB7 |
| `HD2` | PA22 | `HD10` | PB18 | `HD18` | PB2 | `HD26` | PB8 |
| `HD3` | PA3 | `HD11` | PB17 | `HD19` | PA20 | `HD27` | PB9 |
| `HD4` | PA2 | `HD12` | PA17 | `HD20` | PB3 | `HD28` | PB10 |
| `HD5` | PA1 | `HD13` | PB16 | `HD21` | PB4 | `HD29` | PB11 |
| `HD6` | PA0 | `HD14` | PB15 | `HD22` | PB5 | `HD30` | PB12 |
| `HD7` | PB21 | `HD15` | PB14 | `HD23` | PB6 | `HD31` | PB13 |

From the datasheet's pin list and pin drawing **[D]**; the support package's header has the same
32 assignments **[E-bsp]**. The text extracted from the PDF garbles the rows for PA0 and PA1 in
the pin list; the pin drawing and the header agree on `HD6` = PA0 and `HD5` = PA1.

- **PB15 (`HD14`) is also the external reset input `RST#`**, when `RESET_EN` is set in the
  configuration word **[D]**. With it set, a low on data line 14 would reset the MCU. What the
  configuration word of a DLA holds is an open point of `bootloader-research.md` **[O]**; on the
  measured DLA-32 Plus PB15 was pulled high and low as a data line without a reset being
  reported **[O]**.
- Several data pins are also EMMC, Ethernet or 8-bit bus pins. When two functions of a pin are
  enabled, the one listed first in the pin table wins; for PA0, for example, EMMC goes before
  HSPI **[D]**. Nothing on this board uses those blocks **[I]**.

### 1.3 Compared with the board's wiring

Against "The MCU's pins (measured on a DLA-32 Plus)" in
[pinout.md](../devices/fnirsi-dla/docs/pinout.md) **[O]**:

| Signal of the open project | FPGA | MCU (measured) | HSPI name of that pin | Fits |
|---|---|---|---|---|
| `hspi_clk_in` | D13 | PA11 | `HTCLK` | yes: the MCU's send clock goes to the FPGA |
| `hspi_request_in` | D15 | PA9 | `HTREQ` | yes |
| `hspi_valid_in` | G11 | PA21 | `HTVLD` | yes |
| `hspi_ready_in` | C6 | PA10 | `HTACK` | yes: "the MCU is ready to receive" |
| `hspi_clk_out` | E7 | PA19 | `HRCLK` | yes: the FPGA's send clock goes to the MCU |
| `hspi_request_out` | B10 | PA18 | `HRACT` | yes |
| `hspi_valid_out` | A10 | PA6 | `HRVLD` | yes |
| `hspi_ready_out` | E8 | PA23 | `HTRDY` | yes: "the FPGA is ready to receive" |
| `hspi_data[0]` … `hspi_data[31]` | as in `pinout.md` | as in `pinout.md` | `HD0` … `HD31` | yes, all 32: `hspi_data[n]` is on the pin of `HDn` |
| `mcu_credit_in` | D6 | PB23 | none | PB23 has no second function; it is a plain port pin |

**No mismatch.** Each of the 40 HSPI lines reaches the FPGA from the pin the block uses for it,
and data bit n of the open project is the block's `HDn`, so a 32-bit word on the bus has the same
bit order at both ends.

**PB22**, which reached no FPGA pin in the measurement **[O]**, is pin 45 of the package and has
no second function at all in the datasheet: its only entry is "general purpose bidirectional
digital I/O pin" **[D]**. The same holds for PB23 and PB24. So PB22 is not a line of the HSPI
block, and the block does not need it. The open project uses it as a "pause" line to its FPGA
design on the DLA-16 Plus **[E-mit]**; where it goes on the DLA-32 Plus stays unknown.

### 1.4 How the pins must be set up

The block does not take the pins over by itself in the examples; firmware sets the port registers
first **[E-bsp]**, **[E-mit]**. The datasheet's table for it **[D]**:

| Lines | Port setting |
|---|---|
| `HTCLK`, `HTREQ`, `HTVLD`, `HTACK` | push-pull output |
| `HTRDY`, `HRCLK`, `HRACT`, `HRVLD` | input, pull-down recommended (floating allowed) |
| `HD0` … `HD31` | floating input |

- The examples set PA9, PA10, PA11 and PA21 as outputs and give the clock pin PA11 the 16 mA
  drive strength **[E-bsp]**, **[E-mit]**. Our firmware already drives these four and pulls PA6,
  PA18, PA19 and PA23 down **[O]** (`src/ch569.rs`).
- The data pins stay inputs in the port registers; the block drives them only while it sends
  ("takes over the control right" of the data lines when it raises `HTVLD`) **[D]**.
- The support package waits 1 µs between setting the pins and configuring the block and calls
  this mandatory "to avoid potential CRC error" **[E-bsp]**.

## 2. The frame on the wire

### 2.1 The parts of a frame

A frame ("data packet") is, in this order **[D]**:

1. a header of 4 bytes,
2. the payload, 1 to 4,096 bytes,
3. the CRC: 2 bytes (CRC16) in the 8-bit and 16-bit modes, 4 bytes (CRC32) in the 32-bit mode.

In the 32-bit mode that is one header word, up to 1,024 payload words and one CRC word, each word
one clock period on `HD31`…`HD0`: at most 1,026 words. The low part goes first ("the low 8/16/32
bits are transferred first") **[D]**, which in the 32-bit mode means: the first four payload bytes
are one bus word with byte 0 on `HD7`…`HD0` **[E-mit]** (the open firmware reads a received word
as a little-endian `u32` and it is the word the FPGA put on the bus).

The transmitting CH569 builds header and CRC itself; firmware supplies only the payload, the
user field and the sequence number **[D]**. An FPGA that sends has to build both.

### 2.2 The header word

| Bits | Name | Meaning | Mark |
|---|---|---|---|
| 31:30 | `TLL2B` | "TX length low 2 bits": how much of the last bus word is payload when the length is not a multiple of the bus width. Made by the sender's hardware | [D] |
| 29:26 | `TSQN` | Sequence number of this frame, 0 to 15 | [D] |
| 25:0 | `USDF` | User-defined field, 26 bits, free for the application (a command, an address, a time stamp) | [D] |

The datasheet's drawing has `TLL2B` at the high end and `USDF` at the low end **[D]**; the open
project's FPGA builds the word exactly so, `{2'b00, sequence, 26 user bits}`, and it is accepted
on the DLA-16 Plus **[E-mit]**.

- **`TSQN`.** The receiver compares it with its own counter (`RB_HSPI_RX_NUM`). After a frame
  that was received well, the receiver's counter goes up by one; the sender's
  (`RB_HSPI_TX_NUM`) goes up after a frame was sent successfully **[D]**. Both wrap from 15 to 0
  **[I]** (4 bits). An FPGA that sends must therefore count its good frames modulo 16 and start
  where the MCU's receive counter stands; firmware can set that counter **[D]**.
- **`USDF`.** On reception the 26 bits are stored in `R32_HSPI_UDF0` when the receive sequence
  number is even and in `R32_HSPI_UDF1` when it is odd; for sending the same two registers are
  used by the parity of the send sequence number **[D]**. Uses seen: the library sends the
  payload's length in the low 13 bits and a 13-bit value above it **[E-lib]**; the open project
  uses bit 0 as "this is a register read" from the MCU, and bits 25 and 24 as "overflow" and
  "memory check failed" marks from the FPGA **[E-mit]**.
- **`TLL2B`.** The exact coding is not given. The open project's FPGA always sends `00` with
  payloads of whole 32-bit words, and the MCU accepts the frames **[E-mit]**. See section 5.5
  for what the length register then reads, which is not what one would expect.

### 2.3 The CRC

- It covers header and payload **[D]**.
- 32-bit mode: CRC32 with the polynomial `0x04C11DB7` (x³² + x²⁶ + x²³ + x²² + x¹⁶ + x¹² + x¹¹ +
  x¹⁰ + x⁸ + x⁷ + x⁵ + x⁴ + x² + x + 1). 8-bit and 16-bit modes: CRC16 with the polynomial
  `0x8005` (x¹⁶ + x¹⁵ + x² + 1) **[D]**.
- The datasheet gives **no** start value, no bit order and no final inversion. The open project's
  FPGA computes, and checks, the following, against the CH569's hardware in both directions
  **[E-mit]**:
  - start value `0xFFFFFFFF`;
  - each bus word is taken in whole, low bit first: the register is XORed with the 32-bit word
    and then shifted right 32 times, XORing `0xEDB88320` (the polynomial with its bits reversed)
    whenever the bit shifted out is 1;
  - the header word first, then every payload word in order;
  - the word sent as CRC is the inverted register.

  That is the common CRC-32 of Ethernet and zlib, computed over the frame's bytes with the low
  byte of each word first **[I]**. Since the FPGA's check of the MCU's frames uses the same
  computation and passes, the CH569 makes it the same way when it sends **[E-mit]**.
- The CRC16 details (start value, bit order) are not in any source read; they matter only for
  the narrower modes.

### 2.4 Sizes and alignment

- Payload 1 to 4,096 bytes per frame **[D]**. A frame without payload is not provided for: the
  length register holds length − 1 **[D]**.
- The receive buffer must take 4,096 bytes unless the application knows its frames are shorter;
  nothing in the block limits a received frame to a configured length as far as the sources show
  (section 5.5).
- DMA addresses have their low 4 bits fixed at 0: buffers are aligned to 16 bytes **[D]**.
- The open project keeps 16 spare bytes behind the last receive buffer ("receive trailer")
  **[E-mit]**. Why is not written there. A likely reason: the DMA writes RAMX in units of 128
  bits, so the last unit of a frame may be written whole, CRC word included **[I]**. Until this
  is measured, keep at least 16 bytes behind every receive buffer free.
- The header is not written into the receive buffer: the first payload word lies at the start of
  the buffer **[E-mit]** (the open firmware reads a one-word reply from offset 0).

## 3. The handshake

### 3.1 One frame

Named from the sender's side; the receiver sees the same lines under its `HR…` names **[D]**:

1. The sender raises `HTREQ` (the receiver's `HRACT`).
2. The receiver, if it can take a frame, raises `HTACK` (the sender's `HTRDY`). If it cannot, it
   leaves it low and the sender waits.
3. The sender sees `HTRDY` high and prepares. A sending CH569 needs at least 10 clock periods
   here to fill its FIFO from RAM, more if the bus is busy.
4. The sender raises `HTVLD` (the receiver's `HRVLD`), drives the data lines, and puts out
   header, payload and CRC, one word per clock period.
5. **`HTVLD` may drop in the middle of a frame.** A sending CH569 lowers it whenever its FIFO runs
   empty; the data lines are then not valid; it raises it again when it has data. A receiver
   must count only the periods in which valid is high.
6. After the last word the sender lowers `HTVLD` and `HTREQ`.
7. The receiver takes `HRACT` going low as the end of the frame. It then checks CRC and sequence
   number, records the length and the user field, and sets its "received" flag.

What the receiving CH569 does while `HRVLD` is high: it samples the data lines on the chosen edge
of `HRCLK` into its FIFO, and DMA moves them to the receive buffer **[D]**.

There is no way for the receiver to slow a frame down once it has said ready: no line for it
exists. If the FIFO overflows, the flag `RB_HSPI_IF_FIFO_OV` is set **[D]**.

What the open project's FPGA does as sender, as an example that works with the MCU as receiver
**[E-mit]**:

- raises request; waits until it sees ready (through one register stage);
- waits 7 more clock periods; then raises valid and drives the header;
- sends all words back to back with valid high throughout (it never pauses);
- puts the CRC word out for one period like any other word, then lowers valid, and one period
  after that lowers request and stops driving the bus;
- waits until ready is low again before anything else.

And as receiver of the MCU's frames: it raises ready one period after it sees request, counts
words only while valid is high, lowers ready when request has gone low, and then checks the CRC
**[E-mit]**.

Nothing says how short the gap between request falling and the next request may be, nor whether
the 7 periods are needed (the acknowledge word of section 3.2 is sent without them).

### 3.2 The acknowledge

Enabled at the receiver with `RB_HSPI_HW_ACK` in `R8_HSPI_CFG`; it is **on after reset** (the
register's reset value is `0x82`) **[D]**.

- When the receiver has a whole frame, the CRC is right and the sequence number matches, its
  hardware sends "a special response byte (`0xF0`)". Otherwise it sends nothing, and the sender
  runs into a timeout **[D]**.
- On the wire the acknowledge is a transfer in the other direction with the same handshake: the
  receiver of the frame raises its request, the sender of the frame answers ready, and one word
  goes over with valid high. The datasheet's timing drawing shows it so **[D]**; the open
  project's FPGA does exactly that: request, wait for ready, one period of valid with
  `0x000000F0` on the bus, release; and it accepts as the MCU's acknowledge a transfer of exactly
  one word whose low 8 bits are `0xF0` **[E-mit]**. So the acknowledge has **no header and no
  CRC**.
- When it is sent: with `RB_HSPI_ACK_TX_MOD` = 0, as soon as all data is written to RAM; with 1,
  a delay after `HRVLD` went low, of 2, 4, 6 or 8 system clock periods by `RB_HSPI_ACK_CNT_SEL`
  **[D]**.
- A sending CH569 in this mode advances its sequence number and its buffer toggle only when the
  acknowledge came; without the mode, when the frame is out **[D]**.
- How long a sending CH569 waits for the acknowledge is not stated. The open project's FPGA gives
  the MCU `0xFFFFF` clock periods (8.7 ms at 120 MHz) and then stops the stream as failed
  **[E-mit]**.
- The mode is a choice. HydraUSB3's code switches it off ("used in burst mode, not in normal
  mode") and sends frames of 512 and 4,096 bytes without acknowledge **[E-bsp]**, **[E-fw]**;
  the open project has it on in both directions **[E-mit]**. Without it an FPGA sender needs no
  receive path for the acknowledge, but learns of a bad frame only through the firmware.

### 3.3 When a frame is bad

The receiving CH569 still sets "received" (`RB_HSPI_IF_R_DONE`); `R8_HSPI_RTX_STATUS` then has
`RB_HSPI_CRC_ERR` or `RB_HSPI_NUM_MIS` set **[D]**. The receive sequence number does not go up
and the buffer toggle does not flip, since both do so only after a good frame **[D]**; no
acknowledge is sent. Whether the bad frame's data was written to the buffer is not stated; assume
it was **[I]**. For a frame with an unexpected number it was, and the toggle did flip **[M]**
(section 9). What the examples do next: put the buffer addresses back and report
**[E-fw]**, **[E-lib]**; the open firmware also sets the sequence number back to 0 on some paths
**[E-mit]**. The sender has to be brought back in step by the application: the block has no
means to tell it which number is expected.

### 3.4 Both ends want to send

A request is honoured by whichever end sees the other's request line first. If both raise their
request at the same time, the end configured as "upper" (`RB_HSPI_MODE` = 1) sends first **[D]**.
"Upper" and "lower" mean only this priority; both ends can send and receive, and the procedures
are the same **[D]**. HydraUSB3's code calls upper "host" and lower "device" **[E-bsp]**.

The open project makes the MCU the upper end. Its FPGA gives way: while it waits for ready after
its own request, it withdraws the request as soon as it sees the MCU's request, receives the
MCU's frame, and asks again later **[E-mit]**. Its MCU, before sending, waits until `HRACT` and
`HRVLD` (PA18, PA6) have read low twice, 1 µs apart, and after 20 tries sends anyway
**[E-mit]**. What a lower end must do in a collision is not described more closely than this.
Our sender does the same (`gateware/send/rtl/hspi_sender.v`, its `yield`): in the capture
designs, a request of ours that sees the MCU's request before ready takes itself back and
the frame is owed again. Checked in simulation against a model of the upper end, 12 times in
the very period; on a device the two have not yet been made to meet.

### 3.5 Burst mode

A feature of a sending CH569 only: with `RB_HSPI_BURST_EN` set and a count in
`RB_HSPI_BURST_LEN`, one software trigger sends up to 256 frames one after the other, each with
the full handshake of section 3.1; with acknowledge on, each waits for its acknowledge **[D]**.
The datasheet requires the acknowledge mode for burst mode **[D]**. It changes nothing on the
wire per frame, so an FPGA sender has no "burst mode": it simply sends frames back to back.
For MCU-to-FPGA register writes, single frames are enough **[I]**.

### 3.6 The block gives no flow control between frames

The receiving CH569 says ready from its hardware; it does not wait for firmware to have dealt
with the frame before **[I]**, from two remarks: the library adds a delay after each sent frame
because "the other side could still be in an interrupt and miss this transmission", and says the
ready line could have been used to prevent that **[E-lib]**; the two-board example warns that
frames sent faster than the receiver's handler takes them give errors **[E-fw]**. With the two
buffers alternating (section 5.4) a second frame is safe, a third overwrites the first unless
firmware has moved the address in time.

The open project therefore adds its own flow control beside the block: the MCU toggles PB23 once
for every block the FPGA may send ("credit"), and raises PB22 to pause **[E-mit]**. Our board has
PB23 at the FPGA's pin D6; PB22 reaches no FPGA pin on the DLA-32 Plus **[O]**.

## 4. Clocking

- **Each direction has its own clock, driven by the sender**: the MCU drives `HTCLK`, the other
  end drives the MCU's `HRCLK` **[D]**.
- **`HTCLK` is the system clock**, same frequency, and is put out whenever `RB_HSPI_ENABLE` is
  set, not only during a frame **[D]**. At the 120 MHz our firmware runs at **[O]** that is
  120 MHz, 8.33 ns.
- **Speed**: "up to 3.8 Gbps" **[D]**, which is 32 bits × 120 MHz: one word per clock period.
  There is **no double-edge (DDR) option**: the two clock bits of `R8_HSPI_AUX` only choose
  which single edge is used **[D]**.
- **Edges** **[D]**:
  - `RB_HSPI_TCK_MOD`: 0 = the MCU changes its outputs on the rising edge of `HTCLK`, 1 = on the
    falling edge. Reset value 0.
  - `RB_HSPI_RCK_MOD`: 0 = the MCU samples on the rising edge of `HRCLK`, 1 = on the falling
    edge. Reset value 0.
  - All examples set `TCK_MOD` = 1 and leave `RCK_MOD` = 0 **[E-bsp]**, **[E-lib]**,
    **[E-mit]**: data changes on the falling edge and is sampled on the rising edge, half a
    period later. HydraUSB3 does so between two CH569; the open project between CH569 and FPGA.
- **Setup and hold times, the highest `HRCLK` frequency, and whether `HRCLK` must run
  continuously: not in the datasheet.** Its electrical chapter has no HSPI timing at all, only
  general pin data: input capacitance 1.5 to 3.5 pF, drive 8 or 16 mA, input thresholds 0.8 V
  and 2.0 V at 3.3 V **[D]**.
- **Width**: `RB_HSPI_MSK_SIZE` in `R8_HSPI_CFG`: `00` = 8 bits (`HD7`…`HD0`), `01` = 16 bits,
  `1x` = 32 bits **[D]**. Reset value is 8 bits (`0x82`) **[D]**.
- **What the open project's FPGA does** **[E-mit]**: its whole link logic is clocked by the
  MCU's `HTCLK` (its pin D13, constrained to 8.333 ns), so there is one clock domain and no
  crossing between the two directions. It samples the MCU's lines on the rising edge (the MCU
  changes them on the falling edge). For the other direction it sends the same clock back to
  `HRCLK` through an output double-data-rate register fed with the constants 0 and 1, and changes
  its outputs on the rising edge of its internal clock. If that register puts out 0 in the high
  phase, `HRCLK` is the inverted clock and the MCU samples in the middle of each word **[I]**;
  which phase Pango's primitive gives is to be checked in its documentation. Outputs are set to
  8 mA and fast slew. The constraint file marks the clock input as not on a dedicated clock
  route; `pinout.md` notes that D13 has no clock use **[O]**.
- Because `HTCLK` stops when the block is disabled, an FPGA design clocked from it stands still
  then. The open firmware disables the block when it switches the FPGA's supply off and enables
  it 5 ms after switching it on **[E-mit]**.
- An FPGA may instead send with a clock of its own (the datasheet's connection drawing has each
  end's `HTCLK` going to the other's `HRCLK`, with no relation between the two required)
  **[I]**. No source read does this with a CH569, so the highest frequency that works is not
  known.
- Others report that a 120 MHz HSPI design in an FPGA is not trivial to get through timing: a
  Gowin example first reached only 101 MHz and was unstable even at 80 MHz until its clocking
  was redone (section 7).

## 5. The register map

Base address `0x40006000` **[D]**; the block's range is `0x40006000`–`0x400063FF` **[E-bsp]**.
Names and offsets are the datasheet's, and the header of the support package and the open
project's register list agree with all of them **[E-bsp]**, **[E-mit]**.

| Address | Name | Width | Reset | What it is |
|---|---|---|---|---|
| `0x40006000` | `R8_HSPI_CFG` | 8 | `0x82` | Configuration, section 5.1 |
| `0x40006001` | `R8_HSPI_CTRL` | 8 | `0x18` | Control, section 5.2 |
| `0x40006002` | `R8_HSPI_INT_EN` | 8 | `0x00` | Interrupt enables, section 5.3 |
| `0x40006003` | `R8_HSPI_AUX` | 8 | `0x00` | Clock edges and acknowledge timing, section 5.1 |
| `0x40006004` | `R32_HSPI_TX_ADDR0` | 32 | 0 | Send buffer 0, section 5.4 |
| `0x40006008` | `R32_HSPI_TX_ADDR1` | 32 | 0 | Send buffer 1 |
| `0x4000600C` | `R32_HSPI_RX_ADDR0` | 32 | 0 | Receive buffer 0 |
| `0x40006010` | `R32_HSPI_RX_ADDR1` | 32 | 0 | Receive buffer 1 |
| `0x40006014` | `R16_HSPI_DMA_LEN0` | 16 | 0 | Length to send from buffer 0, minus 1, section 5.5 |
| `0x40006016` | `R16_HSPI_RX_LEN0` | 16 | 0 | Length received into buffer 0, section 5.5 |
| `0x40006018` | `R16_HSPI_DMA_LEN1` | 16 | 0 | Length to send from buffer 1, minus 1 |
| `0x4000601A` | `R16_HSPI_RX_LEN1` | 16 | 0 | Length received into buffer 1 |
| `0x4000601C` | `R16_HSPI_BURST_CFG` | 16 | 0 | Burst mode: bit 0 `RB_HSPI_BURST_EN`, bits 15:8 `RB_HSPI_BURST_LEN` |
| `0x4000601E` | `R8_HSPI_BURST_CNT` | 8 | 0 | Frames sent well in the running burst, read only |
| `0x40006020` | `R32_HSPI_UDF0` | 32 | 0 | User field for even sequence numbers, bits 25:0 |
| `0x40006024` | `R32_HSPI_UDF1` | 32 | 0 | User field for odd sequence numbers, bits 25:0 |
| `0x40006028` | `R8_HSPI_INT_FLAG` | 8 | 0 | Flags, section 5.3 |
| `0x40006029` | `R8_HSPI_RTX_STATUS` | 8 | 0 | Result of the last frame, section 5.3 |
| `0x4000602A` | `R8_HSPI_TX_SC` | 8 | 0 | Send sequence number and buffer toggle, section 5.6 |
| `0x4000602B` | `R8_HSPI_RX_SC` | 8 | 0 | Receive sequence number and buffer toggle, section 5.6 |

The reset values of the first four are from the datasheet's table, whose columns the PDF text
shifts against each other; `0x82` and `0x18` fit the bit tables (acknowledge and dual DMA on;
both resets asserted) **[D]**. The header also names the 32-bit views `R32_HSPI_CR`
(`0x40006000`) and `R32_HSPI_STATUS` (`0x40006028`) **[E-bsp]**.

The block's clock can be switched off: `RB_SLP_CLK_HSPI`, bit 3 of `R8_SLP_CLK_OFF1`
(`0x4000100D`, safe access), 1 = off, reset value 0 = on **[D]**. Our firmware never writes that
register **[O]**. The block draws about 7 mA at 120 MHz **[D]**.

### 5.1 `R8_HSPI_CFG` and `R8_HSPI_AUX`

`R8_HSPI_CFG` (`0x40006000`) **[D]**:

| Bit | Name | Meaning |
|---|---|---|
| 7 | `RB_HSPI_HW_ACK` | 1 = hardware acknowledge mode (section 3.2). Reset 1 |
| 6 | `RB_HSPI_RX_TOG_EN` | 1 = receive into buffer 0 and buffer 1 in turn; 0 = always buffer 0 |
| 5 | `RB_HSPI_TX_TOG_EN` | 1 = send from buffer 0 and buffer 1 in turn; 0 = always buffer 0 |
| 4 | reserved | |
| 3:2 | `RB_HSPI_MSK_SIZE` | Width: `00` 8 bits, `01` 16 bits, `1x` 32 bits. The header's constants: `0x00`, `0x04`, `0x08` **[E-bsp]** |
| 1 | `RB_HSPI_DUDMA` | "Internal dual DMA mode": doubles the block's DMA bandwidth. Reset 1. The header calls it `RB_HSPI_DUALDMA` **[E-bsp]** |
| 0 | `RB_HSPI_MODE` | 1 = upper end (priority), 0 = lower end |

`R8_HSPI_AUX` (`0x40006003`):

| Bit | Name | Meaning | Mark |
|---|---|---|---|
| 5 | `RB_HSPI_REQ_FT` | "Enable fast DMA request". **Not in the datasheet**, which calls bits 7:5 reserved. Every example sets it | [E-bsp], [E-lib], [E-mit] |
| 4:3 | `RB_HSPI_ACK_CNT_SEL` | Delay of the acknowledge in delayed mode: `00` 2, `01` 4, `10` 6, `11` 8 system clock periods | [D] |
| 2 | `RB_HSPI_ACK_TX_MOD` | 1 = acknowledge a delay after `HRVLD` went low; 0 = as soon as the data is in RAM | [D] |
| 1 | `RB_HSPI_RCK_MOD` | 1 = sample received data on the falling edge of `HRCLK`; 0 = rising | [D] |
| 0 | `RB_HSPI_TCK_MOD` | 1 = change sent data on the falling edge of `HTCLK`; 0 = rising | [D] |

Values the examples end up with: HydraUSB3, sender: `CFG` = upper, 32 bits, send toggle, dual
DMA, no acknowledge (`0x2B`); receiver: lower, 32 bits, receive toggle, dual DMA, no acknowledge
(`0x4A`); `AUX` = `0x21` on both **[E-bsp]**. The open project: `CFG` = upper, 32 bits, both
toggles, acknowledge, dual DMA kept from reset (`0xEB`); `AUX` = `0x25` (fast request, delayed
acknowledge with the shortest delay, send on the falling edge) **[E-mit]**.

### 5.2 `R8_HSPI_CTRL` (`0x40006001`)

| Bit | Name | Meaning |
|---|---|---|
| 4 | `RB_HSPI_TRX_RST` | 1 = the send and receive logic is held in reset. Reset 1 |
| 3 | `RB_HSPI_ALL_CLR` | 1 = FIFO and interrupt flags are held cleared. Reset 1 |
| 2 | `RB_HSPI_SW_ACT` | Firmware writes 1 to send one frame (or start a burst); hardware clears it |
| 1 | `RB_HSPI_DMA_EN` | 1 = DMA on |
| 0 | `RB_HSPI_ENABLE` | 1 = block on; also switches the `HTCLK` output on |

All **[D]**. Bits 4, 3 and 0 do not change the configuration registers **[D]**.

### 5.3 Flags, enables and status

`R8_HSPI_INT_EN` (`0x40006002`) and `R8_HSPI_INT_FLAG` (`0x40006028`) share bit positions; a flag
is cleared by writing 1 to it **[D]**:

| Bit | Enable | Flag | Meaning |
|---|---|---|---|
| 3 | `RB_HSPI_IE_B_DONE` | `RB_HSPI_IF_B_DONE` | A burst has ended (all frames sent, or it stopped waiting for an acknowledge) |
| 2 | `RB_HSPI_IE_FIFO_OV` | `RB_HSPI_IF_FIFO_OV` | The send or receive FIFO overflowed |
| 1 | `RB_HSPI_IE_R_DONE` | `RB_HSPI_IF_R_DONE` | A frame was received. The status register says whether it was good |
| 0 | `RB_HSPI_IE_T_DONE` | `RB_HSPI_IF_T_DONE` | A frame was sent (`HTREQ` has gone low). In acknowledge mode "read the status register to determine whether the transmission was successful" |

**The flags are set also when their enable bits are clear** (a note under the flag table)
**[D]**. So the block can be polled.

`R8_HSPI_RTX_STATUS` (`0x40006029`), read only **[D]**:

| Bit | Name | Meaning |
|---|---|---|
| 2 | `RB_HSPI_NUM_MIS` | The received sequence number did not match |
| 1 | `RB_HSPI_CRC_ERR` | The received CRC was wrong |
| 0 | reserved | The header has, commented out, `RB_HSPI_TX_OK`: "data transmit OK (received ack)" **[E-bsp]**. Whether the bit exists is open; without it, the status register has nothing that tells a sender its acknowledge came |

The interrupt: **number 28**, vector offset `0x70` **[D]**, **[E-bsp]**; enabled in the
interrupt controller with bit 28 of `IENR0` (`0xE000E100`) **[E-mit]**, **[E-bsp]**.

### 5.4 The buffers

- **DMA reaches RAMX only**, from `0x20020000` **[D]** (said in the HSPI chapter and in the memory
  chapter; `bootloader-research.md` has it too **[O]**). RAMX is 32, 64 or 96 KiB **[D]**; our
  board runs with 64 KiB **[O]**, shared with the USB buffers.
- The address registers hold bits 16:0, the low 4 bits fixed at 0 **[D]**: an offset of up to
  128 KiB in steps of 16 bytes. The examples write the full address (`0x2002xxxx`) **[E-bsp]**,
  **[E-mit]**.
- **Two buffers per direction.** With the toggle enable of a direction set, the block switches to
  the other address and length register after every frame that went well; `RB_HSPI_RX_TOG` and
  `RB_HSPI_TX_TOG` say which pair is in use **[D]**. Firmware can so work on one buffer while
  the block fills the other.
- **The hardware does not advance the addresses.** The examples move them: the two-board example
  adds to an address register after each frame to fill 32 KiB in steps **[E-fw]**; the open
  firmware, after each block, writes the register of the buffer just filled with the place for
  the block after next **[E-mit]**.
- For a sending CH569 the datasheet says when the registers may change: not between the request
  and the start of the data, freely from the start of the data to the end of the frame **[D]**.
  For the receiving side nothing is said.

### 5.5 The length registers

- `R16_HSPI_DMA_LEN0/1`, bits 11:0: the number of bytes to send minus 1 (0 = 1 byte, `0xFFF` =
  4,096) **[D]**.
- `R16_HSPI_RX_LEN0/1`, bits 11:0. **The sources disagree on what it is.**
  - The datasheet's register table: read/write, "configure DMA reception length; 0 means 4096
    bytes". Its procedure text: after reception "the valid length of the data packet is obtained
    through `HSPI_RX_LEN0`" **[D]**.
  - The header: read only, "receive length" **[E-bsp]**. The support package nevertheless writes
    0 to it at start with the remark "0 means max size 4096 bytes" **[E-bsp]**, and the library
    writes the expected length **[E-lib]**.
  - The open firmware never writes it and reads it after a frame as the received length
    **[E-mit]**.
- **It may not read the plain byte count.** The open firmware accepts the FPGA's reply to a
  register read, which is a header, **one** 32-bit payload word and the CRC, only if
  `R16_HSPI_RX_LEN0` reads **5** **[E-mit]**. Four would be the payload. Why it is 5 (one more
  than the payload; a count that includes something else; an effect of the `TLL2B` value `00`
  the FPGA sends) is not explained anywhere. `mcu-firmware.md` calls that reply "5 bytes, a
  32-bit word plus a status byte" **[O]**; on the wire there is no status byte, only the three
  words **[E-mit]**.
- For full blocks of 4,096 bytes the open firmware reads the register but does not test it
  **[E-mit]**. HydraUSB3's examples do not use it at all: the library carries the length in the
  user field instead **[E-lib]**, which says something about how far its author trusted it
  **[I]**.

A receiver that must know the length should, until this is measured, get it from the user field
or from the payload itself, as both working designs do **[I]**.

### 5.6 The sequence registers

`R8_HSPI_TX_SC` (`0x4000602A`) and `R8_HSPI_RX_SC` (`0x4000602B`) **[D]**:

| Bits | Name | Meaning |
|---|---|---|
| 4 | `RB_HSPI_TX_TOG` / `RB_HSPI_RX_TOG` | Which buffer pair is next: 0 = address 0 and length 0, 1 = address 1 and length 1. Flipped by hardware after a good frame when the toggle enable is set. **Writing 1 flips it, writing 0 does nothing** |
| 3:0 | `RB_HSPI_TX_NUM` / `RB_HSPI_RX_NUM` | The sequence number: sent as `TSQN`, or compared with the received `TSQN`. Goes up by one after a good frame. Firmware can write it |

To bring a direction back to "number 0, buffer 0" the examples write the toggle bit alone if it
reads 1, and then write 0 to the register **[E-lib]**, **[E-mit]**.

## 6. What firmware does

Roles first: one end is "upper" (the datasheet's word; "host" in HydraUSB3's code), the other
"lower" ("device"). The role only decides who wins when both ask at once (section 3.4). On the
DLA the open project makes the MCU the upper end **[E-mit]**; nothing forces that choice
**[I]**.

### 6.1 Start

From the datasheet's procedure **[D]**, with the order the examples use **[E-bsp]**,
**[E-mit]**:

1. Set the pins (section 1.4). The support package then waits 1 µs.
2. `R8_HSPI_CFG`: role, width, acknowledge mode, buffer toggles; leave or set dual DMA.
3. `R8_HSPI_AUX`: the edges, the acknowledge timing; the examples also set bit 5.
4. `R8_HSPI_CTRL`: clear `RB_HSPI_ALL_CLR` and `RB_HSPI_TRX_RST`.
5. Buffer addresses, send lengths, user fields; `R16_HSPI_BURST_CFG` = 0.
6. Sequence registers to 0 (section 5.6).
7. `R8_HSPI_CTRL`: set `RB_HSPI_ENABLE` and `RB_HSPI_DMA_EN`. `HTCLK` starts here.
8. Optionally `R8_HSPI_INT_EN`, and the interrupt in the controller. Clear the flags by writing
   `0x0F` to `R8_HSPI_INT_FLAG`.

The datasheet enables the block last, after the interrupt enables; the open firmware enables
interrupts after the block **[E-mit]**. Neither order is called required.

On this board the FPGA's supply is switched by the MCU (PB24) and the FPGA takes its link clock
from `HTCLK` in the open design, so the block is enabled after the supply is up and disabled
before it goes down **[E-mit]**.

### 6.2 Receiving

Receiving needs no trigger: once the block is enabled it answers a request with ready and takes
the frame **[D]**.

- **Arm**: write `R32_HSPI_RX_ADDR0` (and `…ADDR1` with the toggle on) with buffers in RAMX,
  16-byte aligned, 4,096 bytes each plus the spare 16 (section 2.4). Set `RB_HSPI_RX_NUM` to the
  number the sender starts with.
- **A frame arrived**: `RB_HSPI_IF_R_DONE` is set in `R8_HSPI_INT_FLAG` (polled or by
  interrupt 28).
  1. Read `R8_HSPI_RTX_STATUS`: `RB_HSPI_CRC_ERR` and `RB_HSPI_NUM_MIS` must both be 0.
  2. Which buffer: the one `RB_HSPI_RX_TOG` pointed at **before** this frame; after a good frame
     the bit has already flipped **[D]**. The examples either keep their own count
     **[E-lib]**, **[E-mit]** or read the bit and take the other buffer **[E-lib]**
     (`hspi_scheduled`).
  3. The user field: `R32_HSPI_UDF0` if the frame's sequence number was even, `R32_HSPI_UDF1` if
     odd **[D]**.
  4. The length: `R16_HSPI_RX_LEN0` or `…LEN1`, with the doubt of section 5.5.
  5. Write 1 to `RB_HSPI_IF_R_DONE`. (The open firmware reads status and sequence number first
     and clears the flag before reading the lengths **[E-mit]**; no source says the order
     matters.)
- **Re-arm**: with the toggle on, the other buffer is already armed. Write a new address into
  the register of the buffer just used before the frame after next arrives **[E-mit]**. Without
  the toggle, move or reuse `R32_HSPI_RX_ADDR0` before the next frame.
- **After a bad frame**: the number and the toggle have not moved (section 3.3). Put the
  addresses back; bring the sender in step, or set `RB_HSPI_RX_NUM` to what the sender will send
  next.
- `RB_HSPI_IF_FIFO_OV`: clear it and treat the frame as lost **[E-fw]**, **[E-mit]**.

### 6.3 Sending

1. Put the payload in RAMX, 16-byte aligned.
2. `R32_HSPI_TX_ADDR0` = its address; `R16_HSPI_DMA_LEN0` = length − 1. With the send toggle on,
   the pair in use is the one `RB_HSPI_TX_TOG` names; the open firmware writes both pairs alike
   so that it need not care **[E-mit]**.
3. The user field into `R32_HSPI_UDF0` or `…UDF1` by the parity of `RB_HSPI_TX_NUM`; the open
   firmware writes both **[E-mit]**. Note that the same two registers receive the user fields of
   incoming frames, so they must be written before every send **[I]**.
4. Write 1 to `RB_HSPI_IF_T_DONE` to clear it (the support package writes `0x0F` and so clears
   all four flags, a received-frame flag included **[E-bsp]**).
5. Set `RB_HSPI_SW_ACT` in `R8_HSPI_CTRL`. The hardware does the handshake, header and CRC.
6. Wait for `RB_HSPI_IF_T_DONE`, polled or by interrupt; clear it. The open firmware gives up
   after 1,000 polls 10 µs apart **[E-mit]**; the support package waits without limit
   **[E-bsp]**.
7. In acknowledge mode: whether the acknowledge came shows in `RB_HSPI_TX_NUM` having gone up
   (it does so only then **[D]**); a status bit for it is not documented (section 5.3). The open
   firmware does not check; its FPGA's reply to a read is its proof **[E-mit]**.

What the open project sends this way **[E-mit]**: a register write is a frame with user field
bit 0 = 0 and one payload word `(register << 16) | value`; a register read has user field bit 0
= 1 and the payload `register << 16`, and the FPGA answers, after its acknowledge, with a frame
of its own whose one payload word holds the value in its low 16 bits. This is that project's
protocol, not the block's.

### 6.4 Interrupt or polling

- Interrupt number 28, offset `0x70` in a vectored table **[D]**. The open firmware's vector
  table has its HSPI handler there **[E-mit]**.
- **Polling works**: the flags are set whatever `R8_HSPI_INT_EN` holds **[D]**, and both the
  support package (send) and the open firmware (send, and the reply to a read) poll
  `R8_HSPI_INT_FLAG` **[E-bsp]**, **[E-mit]**.
- For a stream, the limit of polling is section 3.6: with two buffers, firmware must have
  re-armed the first before the third frame arrives. At 120 MHz a frame of 4,096 bytes lasts
  about 8.6 µs **[I]** (1,026 words), so without a flow control of our own beside the block a
  polled receiver cannot keep up; with one (credits), the FPGA sends only what firmware has made
  room for.

## 7. Pitfalls people report

- **The receiver's hardware says ready whether or not firmware has taken the last frame**
  (section 3.6): frames sent too fast are lost or overwritten **[E-lib]**, **[E-fw]**. The
  library works around it with a fixed delay after every frame and calls that a hope, not a
  cure **[E-lib]**.
- **Pin set-up before the block, with a short wait**, or CRC errors may follow **[E-bsp]**.
- **Debug output slows the receiver enough to cause errors** in the two-board example
  **[E-fw]**.
- **`R16_HSPI_RX_LEN` is treated differently by every source** (section 5.5).
- **Bit 5 of `R8_HSPI_AUX` is undocumented** but set by all working code (section 5.1).
- **The acknowledge mode is on after reset.** A receiver that leaves `R8_HSPI_CFG` bit 7 alone
  will try to send `0xF0` after every good frame and wants the other end to answer its request
  **[D]**; an FPGA that does not handle that leaves the MCU's request pending **[I]**.
- **The names "host" and "device" mislead**: in the support package they select the role bit and
  which interrupt and toggle are enabled, and its comments tie "host" to sending; the block
  itself lets both ends do both **[D]**, **[E-bsp]**.
- **Timing closure at 120 MHz in the FPGA.** In a public issue on a Gowin board's CH569 example,
  a user reports the design reaching 101 MHz against a 120 MHz constraint and still failing at
  80 MHz depending on how the FPGA was loaded; the vendor replaced the example. The same thread
  states that the vendor's example covers only FPGA-to-CH569, and that the other direction has
  to be written "following the HSPI communication specification" (sipeed/TangMega-60K-example
  #2). That example runs the link 16 bits wide and reports about 200 MB/s to the computer
  (sipeed/TangMega-138K-example #10).
- **Other FPGA ends exist but were not read**: an Amaranth implementation with sender and
  receiver (amaranth-farm/ch569-hspi-fpga, BSD-3-Clause, 32 bits wide by a user's report in
  hansfbaier/ch569-usb3-board #1), and a logic analyser project named there. See "Sources
  deliberately not opened".
- **On this board**: PB15 is both `HD14` and the reset input, depending on the configuration
  word; PA10 and PA11 are both HSPI lines and the debug port (section 1.1, 1.2) **[D]**. PB22,
  the open project's pause line, reaches no FPGA pin on the DLA-32 Plus **[O]**, so a flow
  control of ours has only PB23 beside the block's own lines.
- No issue or pull request about HSPI was found in `wch-ch56x-bsp`, `wch-ch56x-lib` or
  `openwch/ch569`; the only reports are the code comments above.

## 8. What could not be established

To be measured on hardware, or decided by trying. Since this list was written, section 9
answers 3, 4 and 5, and parts of 2, 6, 10 and 13, for the one case that was run.

1. **Setup and hold times** of `HD` and `HRVLD` against `HRCLK`, and of the MCU's outputs
   against `HTCLK`. Not in the datasheet. Until measured: change data on the edge the receiver
   does not sample on, as every working design does.
2. **The highest `HRCLK` frequency**, whether `HRCLK` may have any phase and frequency relative
   to the system clock, and whether it must run before, between and after frames (for example to
   move the last words out of the FIFO). The open project's clock runs all the time.
3. **What `R16_HSPI_RX_LEN0/1` reads** for frames of known length (why 5 for one word), whether
   writing it does anything, and so the coding of **`TLL2B`**: what a CH569 puts there for
   lengths of 4n, 4n+1, 4n+2, 4n+3 bytes, and what it expects.
4. **How far the DMA writes past the payload** (the CRC word, a whole 128-bit unit), and whether
   anything is written for a frame that fails its check.
5. **The CRC's start value, bit order and inversion from a second source.** They rest on the
   open project's FPGA alone; the datasheet gives the polynomial only. A wrong guess shows at
   once as `RB_HSPI_CRC_ERR`. For CRC16 nothing is known beyond the polynomial.
6. **Delays the receiving CH569 needs**: between ready and the first valid word (the open FPGA
   waits 7 periods before a frame, none before an acknowledge), between two frames, between a
   frame's end and the next request.
7. **When the receiving CH569 refuses ready**: only while it sends, or also while a flag is
   pending or DMA is off. And whether it drops ready by itself at the end of a frame, and when.
8. **The acknowledge in detail**: the sender's timeout, what `RB_HSPI_IF_T_DONE` and the status
   register show when no acknowledge came, whether status bit 0 is a "sent well" bit, whether
   the acknowledge word's upper 24 bits matter, whether the MCU's acknowledge is sent with
   `HTVLD` high for exactly one period.
9. **A collision seen from the lower end**: what exactly the CH569 as upper end does when the
   other end's request is already high, and what it needs the other end to do.
10. **What bit 5 of `R8_HSPI_AUX` and `RB_HSPI_DUDMA` change** in practice, and whether 120 MHz
    reception of back-to-back 4,096-byte frames works without them.
11. **`RB_HSPI_BURST_LEN`**: 8 bits for "up to 256" frames; whether 0 means 256.
12. **Whether a received user field can be lost** when firmware writes `UDF0`/`UDF1` for a send
    at the same moment, the registers being shared.
13. **Whether the block switches the pins itself** when enabled, or needs the port direction
    bits as the examples set them; and the state of the MCU's four outputs while the block is
    disabled (the open firmware turns them into inputs when the FPGA has no supply).
14. **The phase of the clock the open design sends back** on `HRCLK` (what Pango's output
    register does with the constants 0 and 1), which is the one proven phase for this board.
15. **The configuration word of a factory DLA** (`RESET_EN` for PB15, `DEBUG_EN` for PA10 and
    PA11), already open in `bootloader-research.md`.
16. **The DLA-16 Plus**: the pin comparison rests on the measurement of one DLA-32 Plus and, for
    the DLA-16 Plus, on the open project's working design; nobody here measured a DLA-16 Plus.
17. **How FNIRSI's own design uses the link** (width, acknowledge, frame size): not looked at,
    and not needed for a design of our own on both ends.
18. **The 8-bit and 16-bit modes** beyond what the datasheet says: not needed here.

## 9. What the device showed

One DLA-32 Plus, 2026-12-15, our firmware's bench command (`0xDC`) and our send design: the
FPGA as the lower end sending, the CH569 as the upper end receiving and never sending; 32
bits; `CFG` `0x0B` or `0x4B` (no acknowledge mode, dual DMA, without and with the receive
toggle), `AUX` `0x21`; a link clock of 25 MHz made in the FPGA from its own 50 MHz oscillator,
running all the time, and later of 60 MHz made from `HTCLK`; data changing where that clock
falls. About 26,000 frames of 4,096
bytes and 3,000 of 1,024 bytes, none flagged. All of it **[M]**; the runs are in
[application/README.md](application/README.md#the-link-to-the-fpga-2026-12-15).

- **The frame of section 2 is right**: header, payload, CRC word, with `TLL2B` 0 for payloads
  of 1,024 and 4,096 bytes.
- **The CRC of section 2.3 is right** (question 5): reflected, start value all ones, inverted,
  over the header and the payload, sent as one word. The block accepts it; this is the second
  source that was missing.
- **A clock of the sender's own is enough** (question 2, in part): 25 MHz, with no relation to
  the MCU's clock. A clock that stops was not tried.
- **`HTCLK` runs at 120.0 MHz while the block is on and stops while it is off**, measured on
  the FPGA's pin D13 against its 50 MHz oscillator.
- **60 MHz works** (question 2, in part): the sender clocked by `HTCLK` and making `HRCLK` at
  half its rate, the words changing where `HRCLK` falls. Frames of 4,096 bytes back to back
  every 17.4 µs, **236 MB/s**; about 24,000 frames without a flag, after one frame flagged for
  its CRC in the very first run, which did not come back. 120 MHz, with `HRCLK` sent back
  through an output register as the open project does, was not tried that day; it ran on 2026-12-18
  (`gateware/stream/README.md`, "The link at 120 MHz").
- **Moving the buffer addresses while frames come works** (section 5.4): with the toggle on,
  the firmware writes the register of the buffer just filled with the place of the frame
  after next, while the block fills the other one, and gives the credit for that frame only
  then. About 935,000 frames of 1,024 bytes went into a ring of 48 places in RAMX this way
  and on to USB 3, every one where it should be. The block's receive number counted them
  without a miss.
- **Seven periods between the ready and the header are enough** (question 6, in part); fewer
  were not tried. Between frames the send design drops its request with valid, waits for the
  ready to fall and asks again: a frame of 1,024 words every 1,041 periods, so about eight
  periods for all of that.
- **The block receives back to back by itself**: after one frame the next is taken with no
  register written in between, with the toggle (into the other buffer) and without (into
  buffer 0 again, over the frame before, **without an overflow flag**). 4,096 bytes every
  41.6 µs is 98 MB/s. That is at 25 MHz with bit 5 of `AUX` and `RB_HSPI_DUDMA` set; what the
  two bits change is still open (question 10).
- **`R16_HSPI_RX_LEN0/1` reads the payload's bytes plus one, in 12 bits** (question 3): 1,025
  for 1,024 bytes, 1 for 4,096. It fits the 5 the open firmware expects for 4 bytes. The
  coding of `TLL2B` for lengths that are not whole words is still open.
- **Behind the payload the DMA writes the CRC word and twelve bytes of zero** (question 4):
  one more unit of 16 bytes. A buffer for 4,096 bytes of payload must be 4,112 bytes long.
  What is written for a frame with a wrong CRC was not seen.
- **The address registers read back bits 16 to 0**: `0x20028000` reads `0x00008000`.
- **The user fields follow the frame's number, not the buffer**: a frame received with an
  even number has its 26 bits in `UDF0`, one with an odd number in `UDF1`, also when the
  toggle and the number are out of step.
- **A frame with an unexpected number is stored all the same.** The block flags it (status
  bit 2), writes it into the buffer and, with the toggle on, flips the buffer; the number
  does not move. So the datasheet's "only after a good frame" (section 3.3) holds for the
  number and not for the toggle in this case. The block then flags every later frame until
  firmware writes the number the sender is at; writing the number with bit 4 clear leaves
  the toggle as it is, as section 5.6 says.
- **With the block enabled, it drives the ready** on `HTACK` (PA10) for each request; the
  pins were set up as section 1.4 says, so question 13 is open for pins that are not.
- **At rest the receive number and the buffer fit** (2026-12-31, a DLA-32 Plus): `RX_SC` read `0x11`
  after one good frame and `0x02` after two.
- **While a frame comes in, the buffer bit moves before the number** (the same analyser, a look once a
  millisecond in captures of 8 s). Looks that met a value in which the two did not fit: 11 of 8,005 at 32
  channels and 10 MS/s, 47 of 8,005 at 20 MS/s, 2,149 of 8,417 at 50 MS/s, 78 of 8,005 with 8 channels at
  250 MS/s, 137 of 8,005 with 4 at 500 MS/s and 77 of 8,008 with 2 at 1 GS/s. In the first such value of
  each run the buffer had moved first. How much earlier was not measured. Firmware must not
  take one read of the register, or two in a row, for a fault.
- **The status of a frame with a wrong number is still there after the flags were cleared** (`0x04`).
- **The block can report a bad frame when none is lost**: 17 reports, overflows among them if there were
  any, while the outputs were changed 10,015 times beside a stream, and every block of those streams
  arrived. Why was not measured. The receive number tells: it moves on when the frame that was due comes.
- **Polling works but can miss a flag**: firmware that reads the flag in a loop saw a frame
  11 µs after its credit and 42 µs for 4,096 bytes at 25 MHz, and with frames 11 µs apart it
  missed about one flag in 255; with frames of 1,024 bytes at 60 MHz, about three.
- **Sending works as section 6.3 says** (2026-12-16, our firmware and our hear design, which
  sends each frame back): 6,000 frames of 1 to 256 words went and came back with every word
  right, the FPGA finding every CRC and number right. The send sequence register goes up by
  one per frame. From the send bit to `RB_HSPI_IF_T_DONE` took 0.2 µs for one word, 0.3 µs
  for 14 and 2.4 µs for 256 (1,024 bytes, about 430 MB/s), the clock being the MCU's
  120 MHz.
- **A frame the FPGA does not take is not given up by the block**: with a design that never
  raises ready, no flag came within 10 ms and the send sequence register stayed. Switching
  the block off and on again (section 6.1's steps) brings it back: it then received the
  stream design's blocks as before.

## Provenance

All sources were opened on 2026-12-15. Nothing was copied, translated or ported: signal, register
and bit names, addresses, pin numbers, constants the hardware demands and the order of steps were
taken as facts and written in our own words. Nothing was built, run or tried on a device.

### Sources opened

| Source | Licence | What was taken |
|---|---|---|
| Our repository: `firmware/usb3-research.md` (as the model for this note), `firmware/bootloader-research.md` (the RAMX line, the configuration word), `firmware/application/src/ch569.rs` and `src/lines.rs` (the pin constants), `firmware/application/README.md` (the lines paragraph), `docs/development/clean-room.md`, `devices/fnirsi-dla/docs/pinout.md`, `fpga-design.md` and `mcu-firmware.md` (the HSPI lines) | Apache-2.0, ours | The measured wiring between MCU and FPGA, that PB22 reaches no FPGA pin, what the firmware already sets on the pins, the board's RAMX size and system clock, what was already written about the open project's link |
| WCH, CH569/CH565 datasheet `CH569DS1.PDF`, **English, V1.2** (the vendor site lists it as version 1.2, uploaded 2022-08-06, 1.44 MB), fetched from the vendor's English site: found through the site's own search interface (`www.wch-ic.com/api/official/website/common/search`, search word `CH569DS1`), downloaded as `www.wch-ic.com/download/file?id=328`; text extracted locally with `pdftotext` | Vendor datasheet, no licence; read for facts | Chapter 10 whole (signals, connection, packet format, CRC polynomials, the transfer procedure, acknowledge, dual buffers, priority, burst mode, all registers and bits, the note that flags are set without enables); the pin list and pin drawing of chapter 1; the HSPI clock sentence and clock gate; the interrupt table; the GPIO set-up table; RAMX and the DMA rule; `RESET_EN` and `DEBUG_EN`; the electrical chapter (that it has no HSPI timing) |
| `megabyte1024/fnirsi-dla-firmware`, local clone at commit `bfe8fa8553c42938687348d12c0cbfdafc973452` (2026-12-06): `fpga/rtl/hspi_link.v`; the parts of `fpga/rtl/dla16_top.v` that connect it (ports, the clock sent back, the bus driver, the credit line); `fpga/constraints/dla16.fdc` (the HSPI lines only); `fpga/README.md` (first lines); `mcu/src/fpga_link.c`, `data_link.c`, `ch569_regs.h`, `interrupts.c`, `vectors.S`; constants of `data_path.h`; single lines of `data_path.c`, `fpga_link.h`, `app.c` found by search | MIT (`LICENSE`, SPDX headers) | The only FPGA end read: the handshake as an FPGA performs it, the header layout as sent, the CRC computation, the one-word acknowledge, giving way to the MCU, the clock arrangement; and the MCU end against it: configuration values, the sequence reset, the expected length 5, the 16 spare bytes, the credit and pause lines, polling limits |
| `hydrausb3/wch-ch56x-bsp`, commit `8ac96dfeb1dca2775045f42f58f5e1805466fc58` (2024-03-04): `drv/CH56x_hspi.c`, `drv/CH56x_hspi.h`, the HSPI parts of `drv/CH56xSFR.h` (found by search for "hspi") | Apache-2.0 (SPDX headers; copyright WCH and the HydraUSB3 author) | Register and bit names and addresses as a second source, the pin names, bit 5 of the auxiliary register, the commented-out status bit, the start sequence, the 1 µs wait, the role names, polling of the sent flag |
| `hydrausb3/wch-ch56x-lib`, commit `3b056b5246eba7e6a20af828d0284a59e3799883` (2025-02-24): `src/wch-ch56x-lib/hspi/hspi.c` and `hspi.h`; comments and register lines of `hspi_scheduled/hspi_scheduled.c` (by search); `tests/test_firmware_hspi/User/main.c` (the lines that mention HSPI, by search) | Apache-2.0 (licence text in the file headers; copyright WCH, the HydraUSB3 author, Quarkslab) | The length carried in the user field, the handling of a bad frame, the sequence reset, the remark on frames sent too fast and the delay against it |
| `hydrausb3/hydrausb3_fw`, commit `88879fa5ff84627e43722ddcd73f83cf00c3581d` (2023-04-25): `LICENSE` (first lines), `HydraUSB3_DualBoard_HSPI/README.md`, and of `HydraUSB3_DualBoard_HSPI/User/Main.c` the constants and the lines with registers and comments (by search). Not named in the task; same project and licence as the two above | Apache-2.0 (`LICENSE`, SPDX header) | That two CH569 exchange 32-bit frames of 512 bytes at 120 MHz without acknowledge, how addresses are moved by firmware, the error handling, the remark on speed |
| `ch32-rs/ch32-data`, commit `26fca366e6c42c136539f2312f2489b99758a351` (2026-12-14): the file list (searched for "hspi" and "ch56") and the top of `data/chips/CH569.yaml` | MIT or Apache-2.0 | **Nothing on HSPI**: no register description, and the chip file has no peripherals. Only that finding |
| GitHub issue texts (through the public API, without an account): `sipeed/TangMega-60K-example` #2, `sipeed/TangMega-138K-example` #10, `hansfbaier/ch569-usb3-board` #1, `amaranth-farm/ch569-hspi-fpga` #1, `hansfbaier/ch569-usb3-hspi-bridge` #1; issue searches for "hspi" in `hydrausb3/wch-ch56x-bsp`, `wch-ch56x-lib`, `hydrausb3_fw` and `openwch/ch569` (no HSPI problem reports found) | Discussion text | The timing-closure report, that the vendor's FPGA example covers one direction, its speed and width, which other FPGA implementations exist |
| `amaranth-farm/ch569-hspi-fpga`: the README and the licence field only | BSD-3-Clause (as GitHub reports) | That it provides a sender and a receiver in Amaranth. No code read |
| Web searches (two), without any personal or project name | — | Pointers to the sources above |

### Sources deliberately not opened

| Source | Why |
|---|---|
| The code of `openwch/ch569` (WCH's EVT examples, among them HSPI examples and, by a search result's summary, Verilog files for an FPGA end) | No licence; not read, as before. Not even the file list was fetched this time |
| WCH's binary libraries | Vendor binaries |
| `ch32-rs/ch32-rs`, its SVD files and the `ch56x` crate generated from them | No licence in the repository. Not read, licence |
| The code of `amaranth-farm/ch569-hspi-fpga` (BSD-3-Clause) and of the Sipeed example `usb3_ch569_hspi_fpga` (repository Apache-2.0) | Not on the list of sources for this task. Both are FPGA ends for the same block under licences that reading for facts would not break; they are the obvious second source for the CRC and the timing (points 1, 5 and 6 above) if the maintainer allows them |
| The logic analyser project named in `hansfbaier/ch569-usb3-board` #1 (on GitLab), and `hansfbaier/ch569-usb3-hspi-bridge` | Licence not checked, not on the list. Not opened |
| A third party's research page on a CH569 USB bridge, found by search | Not opened; only the search engine's summary line was seen, which named WCH's unlicensed example files |
| libsigrok, sigrok, PulseView, DSView and any driver for this analyser in them | GPL; forbidden by the project's rule |
| FNIRSI's firmware, DLA_Logic, and any dump or disassembly | Vendor software; an assistant does not study it. Only what the maintainer wrote down in the repository was used |
| Everything in the local workspace outside `fnirsi-dla-firmware` | Off limits by the task |
| The Chinese V1.0 datasheet on the distributor's mirror that `usb3-research.md` records | Tried first; the recorded address answered "404 Not Found". Not needed once the English V1.2 was fetched. The two editions were not compared |
