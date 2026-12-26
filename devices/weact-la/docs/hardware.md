# Hardware

Each fact says how sure it is: **documented** (a source in [PROVENANCE.md](PROVENANCE.md)),
**observed** (read from a connected device), **inferred** (a conclusion, with its reason) or
**unknown**.

| | Fact | How sure |
|---|---|---|
| Chip | WCH CH32H417, a dual-core RISC-V microcontroller with USB 3.0. No FPGA and no sample memory are named | documented |
| Channels | 16, D0 to D15. The maker's software offers 2, 4, 8 or 16; on the wire there are only 8 or 16 | documented |
| Buffer | 256 KiB in the device: 0.66 ms at 16 channels and 200 MS/s. There is no capture into device memory | documented |
| Trigger | none in the device | documented |
| Threshold | stated as 0.6 to 1.5 V, for signal levels set between 1.0 and 3.3 V ([PROTOCOL.md](PROTOCOL.md#threshold)) | documented |
| Outputs | none in the logic analyser application (the board's other applications do drive terminals) | documented |
| Analog inputs | the protocol has commands for models that have them; the V2's terminals are D0 to D15 and ground | documented; that the V2 has none is inferred |
| Input limit | the channel pins are the chip's VIO18 pins: at most VIO18 + 0.3 V, so 3.6 V with a 3.3 V supply. The datasheet marks none of the 16 as tolerating 5 V | documented for the chip; whether the board has a buffer in front is unknown |
| Applications | three, chosen with the button: analyser, USB-serial with CMSIS-DAP, and one of the owner's. Only the first is an analyser | documented |
| Button and light | the button can end a capture; the light's brightness can be set | documented |

**Do not connect 5 V signals** until someone has looked at the board and found a buffer that
allows it.

## On USB

Observed on 2026-12-25 on macOS with standard requests only; no vendor command was sent.

- `1a86:5537`, `bcdUSB` 3.00, `bcdDevice` 0.02, class/subclass/protocol `ff/80/55`, manufacturer
  `WeAct Studio`, product `Logic Analyzer V2`, and a serial number (not recorded here). It ran at
  5 Gbit/s.
- One configuration of 96 bytes, bus powered, 800 mA. macOS leaves the device unconfigured, as it
  does the DLA.
- One interface, number 0, class `ff/ff/ff`, no alternate setting, six bulk endpoints (`0x81` and
  `0x01`, `0x82` and `0x02`, `0x83` and `0x03`), each 1024 bytes with `bMaxBurst` 15.
- The BOS has a USB 2.0 extension and a SuperSpeed capability, and no Microsoft OS 2.0
  descriptor.
- For Windows, firmware 0.2 carries Microsoft OS 1.0 compatible descriptors (WCID) and binds
  WinUSB by itself; version 0.1 has none and needs Zadig. Where Windows has bound the CH375
  driver, the device is uninstalled with its driver software and plugged in again (documented:
  the maker's `Firmware/README.md`, read on 2026-12-25; not tried).

The same vendor ID and product ID are WCH's, and the FNIRSI DLA uses them too. The two devices
have nothing else in common, so a program has to tell them apart by the manufacturer and product
names.

The other applications of the board report other IDs (documented): `1a86:5540` for USB-serial,
`1a86:fe17` for the bootloader.
