# ADR 0003: Drivers are written against a Transport interface

Status: accepted

## Context
Drivers run in the engine, both in the app and in the headless CLI. They must also run in CI
without hardware, and a Windows-only way of talking to the DLA (through WCH's driver library)
was a possibility when this was decided.

## Decision
Define a `Transport` trait for USB: control transfers, and bulk in and out with several outstanding
requests. The trait is in `logica-device` (`crates/device`). Implementations: the real USB
library (nusb, ADR 0011; `logica_device::usb`) and a **replay** transport for tests
(`logica_device::usb::replay`). A **record** transport that wraps a real one and writes a
transcript is intended but not written. Drivers never use a
USB library directly.

## Consequences
- One driver per device, testable without hardware through the replay transport ([testing](../development/testing.md#replay-testing-for-drivers)).
- A Windows-only FFI transport could be added without touching drivers. It is not planned: it
  could only call a library the vendor software installed, which Logica does not redistribute.
- Serial devices would need a second transport kind; none is planned.
