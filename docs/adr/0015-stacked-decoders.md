# ADR 0015: Stacked decoders read the decoder below, not the wires

Status: accepted (December 2026)

## Context
Some protocols are spoken inside another one: the commands of an SPI NOR flash inside SPI
frames, the memory addresses of a 24xx EEPROM inside I2C transactions, Modbus RTU inside UART
bytes. A person who has an SPI decoder that reads well wants to know what the bytes mean, with
the same decoder still in front of them.

The serial ADC (ADR 0010) already reads SPI and I2C packets, by running the bus decoder a second
time inside itself. That fits a source of values, which has channels and bus settings of its own.
For decoders it would mean two sets of SPI settings that can disagree, and the bus decoded twice.

## Decision
- **A stacked decoder is a decoder whose input is another decoder of the capture.** Its
  configuration names that decoder (`input`) and has no roles. It reads the frames and packets
  that decoder holds; it never sees edges.
- **It is a protocol like any other** (`crates/protocols`): it is in the protocol list with its
  settings and knowledge texts, and says which protocols it can sit on (`stacksOn`). Its code is a
  layer that is handed one complete packet of the decoder below at a time, with that packet's
  frames. What it emits for a packet depends only on that packet and what it remembers of earlier
  ones, so the batching and snapshot rules of streaming decoders hold for the stack.
- **It follows the decoder below.** A change of that decoder's roles or settings decodes the
  stacked one again, as part of the same command and its undo. While a capture runs, it is fed
  what the decoder below has decoded since the last poll. On open, a saved stack is restored from
  the bottom up.
- **The decoder below cannot be removed from under it.** `decoder.remove` refuses and says which
  decoder to remove first. What a stacked decoder reads cannot be changed afterwards; it is
  removed and added on the other decoder.
- **Its frames keep the channel of what they explain** (a flash command under MOSI, the data read
  under MISO), so it is drawn with the decoder it reads.
- A stacked decoder that no longer fits after a change below (an SPI decoder set to 16-bit words
  under a flash decoder) stays, empty, with a note that says why.

Options considered: decoding the bus again inside the layer, as the serial ADC does (no link
between decoders to keep, but two sets of bus settings and twice the work); a "flash mode" inside
the SPI decoder (no new concept, but every layer would grow its bus decoder, and custom or future
buses could not be built on); removing the stack together with the decoder below it (one click
less, but an undo history entry would have to restore several decoders).

## Consequences
- `DecoderConfig` and `decoder.add` gain `input`; `protocol.list` gains `stacksOn`. Both are
  additions to the command API.
- The engine keeps an order among a capture's decoders (a decoder after the one it reads) for
  live capture and for restoring a saved capture.
- A stacked decoder can sit on another stacked decoder; no built-in one does yet.
- The serial ADC keeps its own bus decoder for now. It can become a layer later without a change
  to saved captures.
- A stacked protocol can say whether what a decoder decoded reads as it, with the reason and
  the settings it read off the data (`Protocol::recognise`). `decoder.stacks` asks every stacked
  protocol that fits a decoder, and `decoder.add` returns the ones that were found. It is a
  suggestion: the person or agent adds the decoder. `analysis.detect` looks at channels and does
  not decode, so it does not name stacked protocols.
