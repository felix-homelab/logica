# Devices and drivers

How a driver is written and where it lives. What each supported device can do is in its own
folder: [FNIRSI DLA-16/32 Plus](../../devices/fnirsi-dla/README.md),
[virtual analyser](../../devices/virtual/analyser/README.md). How to add a device is in
[devices/README.md](../../devices/README.md).

## Driver interface

The interface lives in `crates/device` (`logica-device`), so a driver depends on it and on
`logica-core` alone, never on the engine.

- A **USB driver** has an id (`fnirsi-dla`), a name and USB filters (vendor ID, optional product
  ID). `probe` opens a transport and identifies the device (or says it is not ours); `open`
  returns a device.
- A **virtual driver** has no transport (the virtual analyser, the synthetic device): it
  enumerates its devices and opens them by id. A driver whose devices come and go says so
  (`hotplug`), and `device.list` asks it again each time, but not while a capture runs, which would
  wait for the answer (#396); devices that are open stay listed. A driver never opens such a device
  again for the list, which would be refused after a second, but leaves it out
  (`UsbDevice::is_open_here`), and it opens the others with `open_to_list`, which does not wait for
  one that another program holds (#397). A command that would refuse a device for what its kept
  description says, such as that it is still starting, asks the driver again first (#445).
- A **device** has its info (id, model, serial, firmware, channel count) and **capabilities**
  (rates per channel count and mode, depth, modes, trigger levels, threshold range, outputs,
  channel names). It can be configured (rejected with an explanation when impossible), started
  with a block sink and a stop signal (returning the sample count, whether it was stopped, and
  notes), and closed. A driver that can tell what its device lost also tells the sink each gap when it
  finds it, before the samples behind it (`BlockSink::gap`). A device with outputs takes output
  settings, while a capture runs only if it offers a queue for them. Where it rounds a value or
  switches an output off by itself, it says so (`output_state`), and the engine lists that; an off
  it cannot confirm when it is closed makes `device.disconnect` report an error.
- A driver that **panics** during a capture loses the device's handle. The engine never uses it
  again: the device counts as disconnected, `device.list` says why (`disconnectedWhy`) and, for a
  device with outputs, that they are not known to be off, until it is connected, which opens it
  anew. The capture is a failed one, with its data and the lease kept; in a capture of several
  devices the others are told to stop and stay connected.

Capabilities are data, so a client can show valid choices and reject impossible ones ("250 MS/s is
the maximum with 17 or more channels") before touching hardware. Rate limits can apply to one mode
(the DLA's Buffer and Stream differ), and a device states how many hardware trigger levels it has
(`triggerLevels`, 0 for none): a configuration with a trigger is refused by a device without one
instead of being ignored. A driver also says what its trigger can do besides (`OwnTrigger`: the
highest count, whether it sees inputs that are not captured, the samples a stream keeps before it),
and only what is known. A driver that streams needs nothing for a trigger that Logica looks for
(ADR 0026): it is configured without one, at its longest length, and stopped.

A **Transport** wraps USB: control transfers, and bulk in and out with several outstanding
requests (ADR 0003). The real implementation is `logica_device::usb`, on nusb 0.2 (ADR 0011: MIT,
pure Rust, no C library). The **replay** transport (`logica_device::usb::replay`) implements the
same trait for tests. Drivers never use a USB library directly. All of it runs in the engine; the
window never touches USB.

Every driver is written clean-room ([clean-room.md](clean-room.md)) and has a `PROVENANCE.md`.

## Devices

| Device | Folder | Crates | Notes |
|---|---|---|---|
| FNIRSI DLA-16/32 Plus | `devices/fnirsi-dla/` | `logica-fnirsi-dla-protocol` (the wire frames and MCU packets), `logica-fnirsi-dla` (the driver) | Buffer and Stream at 1 MS/s to 1 GS/s, threshold, trigger and four PWM outputs. The DLA-32 Plus has 32 channels and up to 16 trigger levels; the DLA-16 Plus has 16 channels and one trigger level (advanced triggering is DLA-32 only). The DLA-16 path is supported but **not run on hardware**; its `DL16` reply is expected from the firmware's model table, not measured |
| Virtual analyser | `devices/virtual/` | `logica-vla-protocol`, `logica-vla-driver`, `logica-vla` (the program) | A separate program that streams configurable signals in real time over TCP, in a protocol of Logica's own. The engine connects out to it as a client, so ADR 0006 (ways into the engine) is unaffected. Stream mode only; one capture at a time |
| Synthetic | `devices/synthetic/` | `logica-synthetic` | In-process; plays a program repeated to the requested length: every generated protocol example, or `mix` (UART, I2C, SPI and PWM on 8 channels at 100 MS/s, with an optional dense stretch). Streams one tile at a time, so 5e9 samples run in bounded memory. Registered by the engine only when `EngineConfig::synthetic` is set, which tests, the scale test and the benchmarks do; never offered to people |

Planned as the second real device: FX2 analysers with the fx2lafw firmware (upload the firmware,
wait for re-enumeration, stream bulk data; no hardware trigger). Nothing of it is written.

## The protocol crate of a device

A device's wire format is its own small crate (`devices/<device>/protocol/`), separate from the
driver, for two reasons: the other end can use the very same definition (the `logica-vla` program
does; the DLA's firmware has its own copy of the command bytes, which the driver is tested against), and the bytes can be tested without any device logic
around them. It depends on nothing else in the workspace unless it must.

## Several devices in one capture

`capture.start` with `with` captures several devices at the same time into one capture
(`crates/engine/src/group.rs`). Each device is configured first, all at the same rate (a capture
has one rate). Each runs on its own thread; a merger lines their data up and hands one stream to
the capture, so the store, live decoding and the clients see one device. The capture's channels
are the first device's, then the next one's, numbered on and named by device ("Bench: TX",
"Second: TX"). The capture moves on only as far as every device has delivered, and ends where the
first of them ended; one device stopping or failing stops the others, keeping what all delivered.

Devices do not share a clock. Without help they are lined up at their starts, which is close but
not exact, and they drift apart by their clocks' difference. A device that waits before its first
sample, as the DLA does for a new threshold to settle, says for how long (`starts_after`), and the
others are started that much later. With `align` (the channel on each
device that sees one shared signal) the merger lines them up by that signal's rising edges:

- It waits for 0.2 s of signal on every device, then finds the shift that puts most of a device's
  first rising edges within a twentieth of the usual spacing of the first device's. Between
  equally good shifts, as a steady clock gives one per period, it takes the smallest, so with a
  steady clock the devices must start within half its period of each other.
- While the capture runs, every further rising edge is matched, and each device's samples are
  mapped onto the first device's by a straight line through all matched pairs (offset and drift).
- A note says where each device's sample 0 fell, and at the end how far its clock ran off (ppm).
  If no shift matches within the first second, the device is lined up at its start, with a
  warning.

Tested with scripted devices (a known shift and 300 ppm: every edge of the shared clock within two
samples, the drift found to within 2 ppm) and with two virtual analysers, one 250 ppm off. Not
tried with real hardware; a device that delivers packed or bit blocks is converted to level
changes for the merger, which is not measured at high rates.

## Safety and sharing

- Outputs (PWM, any pin driving) are safety class `output`: off by default, switched on only by
  the person in the app after a confirmation. Agents are refused. Confirmation never goes through
  MCP elicitation, because the agent's client could answer it without a person
  ([MCP](../user/mcp.md#security)).
- Writing a device's firmware is safety class `firmware` (ADR 0016): only the person in the app,
  never an agent. A driver that can update a device that waits for firmware lists it with
  `DeviceInfo::waiting` (a sentence that says why it cannot capture; the window offers the update only to a device
  that waits in its bootloader, not to one that runs our firmware and lacks a capture design) and opens it for the update
  in `VirtualDriver::firmware`; it must identify what it talks to before it writes, write only
  what differs, and check what it wrote. `VirtualDriver::most_firmware_bytes` says how large its
  files can be; the engine reads no larger one.
- Hardware commands need the device lease (ADR 0008). The person can take it from an agent at any
  time.
- Threshold changes are allowed for agents and recorded in the activity history.

## Firmware

A device's own firmware and FPGA design, where Logica provides them, live in `firmware/` and
`gateware/` at the top of the repository, under the rule in
[clean-room.md](clean-room.md#firmware-and-gateware). For the FNIRSI DLA, the driver captures
with ours as well as with FNIRSI's: `adapter.rs` asks which runs, and `capture.rs` is the
device on our firmware and capture design.
