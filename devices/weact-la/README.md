# WeAct Studio Logic Analyzer V2

A driver for the WeAct Studio Logic Analyzer V2 is being written (#324). **The app does not offer
this analyser yet**: nothing here has been checked against a device.

The analyser is a USB 3.0 board with a WCH CH32H417 and no FPGA or sample memory: it samples 8 or
16 channels and streams them to the computer, at up to 200 MS/s on USB 3. The V1 is a different
device (an FX2) and is not covered.

**Do not connect 5 V signals** to its inputs ([docs/hardware.md](docs/hardware.md)).

## In this folder

| Path | What |
|---|---|
| `protocol/` | the wire format (`logica-weact-la-protocol`): commands, replies, rates, samples; no I/O |
| `driver/` | the driver (`logica-weact-la`): identification, capabilities, stream capture; tested against made-up traffic only, not registered |
| [docs/PROTOCOL.md](docs/PROTOCOL.md) | the USB protocol, and what is still open |
| [docs/hardware.md](docs/hardware.md) | the board, its limits and what it reports on USB |
| [docs/PROVENANCE.md](docs/PROVENANCE.md) | where each fact comes from |
