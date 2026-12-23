# Decode and analyse

What Logica can tell you about a capture: what is on the wires, what the data says, and why it
thinks so. In the app this is under "Decoders", "Search" and "Measurements"; an agent connected
through [MCP](mcp.md) does the same, and `logica inspect` gives a first summary on the command line.

## Finding out what is on the wires

Detection measures every channel, groups channels into buses, tries every protocol and picks the
best explanation that does not use a wire twice. For each finding it says **why** ("the shortest
pulse is 8.68 µs, which is 115200 baud; 43 frames, no framing errors"), how confident it is, and
what it ruled out. It can look at the whole capture or at any time range.

On very long captures detection looks at a window from the start (up to about 67 million
samples) and says so.

## Protocols

| Protocol | Notes |
|---|---|
| UART | baud rate, data bits, parity, stop bits, inverted lines |
| SPI | all four modes, with or without chip select, bit order |
| I²C | addresses, read and write, ACK and NACK |
| I²S | |
| CAN | |
| JTAG, SWD | |
| PWM | frequency and duty |
| 1-Wire, DHT sensors, WS2812 LEDs, NEC infrared, DMX512 | built in as data files, in the same format as your own protocols |
| Your own | pulse-code protocols described as JSON; data, not code, so they are safe to share |

A protocol of your own is checked when it is added, and refused with the reason when it
contradicts itself (a bit count of at most fewer than its least, a 0 and a 1 with the same
timing, a checksum that sums itself) or asks for more than a decoder holds (a word or field of
more than 64 bits, more than 64 frame shapes, an id of more than 64 characters). A preset must
set only what its base decoder has, to values it accepts.

A decoder is added with its protocol, the channel for each role (SCL, SDA, …) and its settings,
or straight from a detection. Its data can be shown as ASCII, hex, decimal or binary. Changing a
setting says how the number of problems changed, which is the quickest way to find the right
setting.

## Decoders on decoders

Some protocols are spoken inside another one. A stacked decoder reads a decoder you already have
instead of channels, and says what its bytes mean:

| Decoder | On | Shows |
|---|---|---|
| I²C EEPROM | an I²C decoder | what is written to and read from a 24-series EEPROM (24C02 to 24C512 and larger), with the memory address of every byte, also when the address was set in an earlier transfer |
| SPI flash | an SPI decoder | each command of a serial NOR flash (25-series) by name, its address, the data read or programmed with the memory address of every byte, the status bits, and who made the chip and how large it is |

Add the bus decoder first and check that it reads well. Then open it (its name above its
channels): "Decoders on this one" lists the decoders that can read it. When its data reads as
one of them, that one is chosen already and says why it was found, with the settings it could
read off the data (for an EEPROM the memory size, when a read follows its address); "Decoders"
in the toolbar lists the same finds. Any other can be chosen by typing its name, and says why
it was not found. Nothing is added until you press Add. It
follows the bus decoder: change the SPI mode and the flash commands are decoded again. It is
drawn with the bus decoder, a command under MOSI and the data read under MISO.

What it cannot read it says, with the reason: a program or erase the flash ignores because no
write enable came before, a command cut short, data sent on four lines at once. An EEPROM that
does not answer right after a write is storing it: that is shown as "busy", with how long it
took, and is not a problem. Give the EEPROM decoder the page size from the datasheet and it
marks every write that runs past the end of a page and overwrites the page's start. A bus decoder
that another decoder reads is removed after that one.

## Problems, explained

A decoder reports problems on the frame where they happen: a framing or parity error, a missing
acknowledge, wrong timing, a frame cut off at the end. Each says what is wrong, and asking for an
explanation groups them and names likely causes (wrong baud rate, wrong SPI mode, swapped lines).

## Measurements

For a channel and a range: frequency, period, duty cycle, the shortest and longest pulse, edge
counts; the edges themselves; the time between two edges.

## Search

Search finds edges ("a pulse narrower than 100 ns on CH3"), decoded content ("I²C NACK", "frames
with problems", text in a UART stream) and values of virtual analog channels ("above 2.5 V",
"crosses 1.65 V rising"). Conditions can be combined and limited to a time range.

## The byte analyser

Bytes from a decoder can be examined on their own: as text, as numbers in several formats, with
checks for common encodings.

## Virtual analog channels

Digital data often stands for an analog quantity. A virtual analog channel shows that quantity as
a curve, in volts or your own unit:

| Source | Reads |
|---|---|
| Serial ADC | a bit field of each SPI or I²C transfer; presets for the MCP3201, MCP3208 (8 inputs) and ADS1115 |
| Parallel bus | up to 16 lines, one per bit, latched on a clock or strobe, or once the lines have settled; a preset for the ADC0804 |
| PWM | the duty, frequency, period or pulse width of one line |
| PDM / sigma-delta | a data and a clock line, filtered to values |
| Math | other virtual channels combined: add, subtract, multiply, divide, minimum, maximum |

Each channel has a scaling (the values at zero and full scale, an offset, a unit). The channel can
be measured (minimum, maximum, mean, RMS, peak to peak), read at a time, searched and exported as
CSV. Where a value cannot be made (a short transfer, a NACK, a PWM that stopped), the curve has a
gap and a note that says why; nothing is invented.

## Markers and notes

A marker or a note on a range points at something: yours, or an agent's when it wants to show you
what it found. They are saved with the capture.

## Undo

Everything that changes the analysis (decoders, markers, names, virtual channels) can be undone,
by whoever did it or by you for anything an agent did. Captured data and saved files cannot.
