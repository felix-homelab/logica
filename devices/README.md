# Devices

One folder per device (ADR 0012). Everything that is specific to a device is here: its wire
protocol, its host driver, what is known about it and where that knowledge came from.

| Folder | Device | Crates |
|---|---|---|
| [`fnirsi-dla/`](fnirsi-dla/README.md) | FNIRSI DLA-16 Plus and DLA-32 Plus | `logica-fnirsi-dla-protocol`, `logica-fnirsi-dla` |
| [`saleae-logic-pro16/`](saleae-logic-pro16/README.md) | Saleae Logic Pro 16: in progress; recognised and listed, the D0 capture path is written and the capture start is unverified | `logica-saleae-logic-pro16-protocol` (the USB facts), `logica-saleae-logic-pro16` (the driver) |
| [`virtual/`](virtual/analyser/README.md) | The virtual analyser, for live capture without hardware | `logica-vla-protocol`, `logica-vla-driver`, `logica-vla` (the program) |
| `synthetic/` | An in-process device that plays generated signals, for tests and benchmarks | `logica-synthetic` |

What every driver builds on (the driver interface, the USB transport and the replay transport for
tests) is in `crates/device`; how a driver works is in
[docs/development/drivers.md](../docs/development/drivers.md).

## The parts of a device folder

```
devices/<device>/
  protocol/     the wire format as a small crate: frames, commands, checksums, constants.
                No dependency on the driver or the engine, so the other end of the wire
                (a test program today, own firmware later) can use the same definition.
  driver/       the host driver crate: identification, capabilities, configuration, capture.
                Depends on logica-device and logica-core, never on the engine.
  docs/         PROTOCOL.md    the facts about the protocol, each with its source
                PROVENANCE.md  which sources were used, which were not, who wrote it
                hardware.md    what is known about the hardware itself
  fixtures/     compact transcripts of real traffic for the replay tests
  README.md     what the device can do with Logica, how to set it up, what has been verified
```

A small device does not need every part: the synthetic device is one crate with its provenance
note.

## Adding a device

1. **Read the rule first.** A driver is written from facts only:
   [clean-room rule](../docs/development/clean-room.md). If you have read GPL driver code or
   decompiled vendor software for this device, you do not write or review its driver.
2. **Write the facts down** in `docs/PROTOCOL.md` before any code, each with its source (a written
   description, your own USB capture, your own measurement), and list what is unknown. Nothing is
   guessed into a byte.
3. **`protocol/`**: encode and decode the frames, with byte-exact tests against captured frames.
4. **`driver/`**: implement the driver interface of `logica-device` against its `Transport`, never
   against a USB library. State the device's capabilities as data (rates per channel count and
   mode, depth, trigger levels, threshold range, outputs), so impossible settings are refused with
   a reason before the hardware is touched. Outputs are safety class `output` and off by default.
5. **Tests without hardware**: drive the driver with the replay transport, and commit compact
   transcripts in `fixtures/`. Keep full captures local.
6. **Register the driver** with the engine, and add the crates to the workspace.
7. **`PROVENANCE.md`** and a **README** that says what was verified and on what basis, and what
   was not ("not run: no device").
8. A sentence in the pull request for every new dependency.

A device's own firmware or FPGA design does not go in its folder but in
[`firmware/`](../firmware/README.md) and [`gateware/`](../gateware/README.md).
