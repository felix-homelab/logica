# ADR 0011: The USB transport uses nusb

Status: accepted

## Context

ADR 0003 left the real USB library to a feasibility spike (S3,
`devices/fnirsi-dla/docs/usb-spike.md`). The DLA-32 Plus is the first device, and S3
now has hardware evidence on macOS arm64: nusb 0.2.9 enumerates the analyser, opens it,
sets configuration 1 when it enumerates unconfigured, claims interface 0, and moves bulk
data and control requests. The alternatives were:

- **rusb / libusb 1.0**: mature and used by sigrok, but a C library to build or bundle on
  macOS, with the LGPL-2.1 runtime notice, for an app that otherwise has no non-permissive
  runtime dependency.
- **Platform FFI**: no dependency, but we would own IOKit, WinUSB and usbfs glue, hotplug
  and transfer lifecycles on every OS.

The driver crate must build on macOS, Linux and Windows and pass CI without hardware. The
project prefers permissive dependencies (ADR 0009), and the engine is Rust.

## Decision

Use **nusb 0.2** (MIT, pure Rust, no C library) behind the `Transport` trait of `logica-device`; the
transport is `logica_device::usb`. A machine
with the device proves the real transport with the `dla_check` example of `logica-fnirsi-dla`; CI
uses the replay transport.

The transport owns the S3 findings:

- the device enumerates unconfigured, so `SET_CONFIGURATION(1)` precedes claiming interface 0;
- each endpoint's transfers complete in submission order; across endpoints `reap` returns
  whichever finishes first, so a command written while reads wait for a trigger still completes;
- the DLA's 512-byte MCU reply is read with a max-packet-sized (1024-byte) buffer on macOS;
  a 512-byte read fails on nusb's macOS backend;
- the Windows transport needs the device bound to WinUSB (Zadig or Device Manager); the vendor
  WCH driver is not usable through nusb, and the transport says so when it finds it;
- nusb has no device-level control transfers on Windows, so control transfers go through the
  claimed interface on every platform;
- every bulk read is a whole number of max packets (nusb refuses others);
- a `reap` that times out returns nothing and leaves the transfer pending, and `cancel_all`
  waits for the cancelled transfers so none is mistaken for a later one.

`rusb`/libusb remains the documented fallback if nusb fails on a platform. On Windows 11 with
WinUSB, nusb sustained 250 MB/s of Stream with sixteen 1 MiB reads queued (2026-12-03), above the
200 MB/s target.

## Consequences

- No libusb to ship, no LGPL runtime notice, and no C toolchain requirement for the
  transport.
- `reap` polls the oldest pending endpoint; with sixteen reads queued that keeps up with the
  device, so no thread or event loop is needed yet.
- The replay transport implements the same trait; compact transcripts in
  `devices/fnirsi-dla/fixtures/` are the CI evidence.
- macOS (spike S3) and Windows 11 (the driver, 2026-12-03) are exercised on hardware. Linux stays
  untested until the transport, driver and packaging have been run there, and is described as
  such.
- The S3 evidence and the captured frames are in
  `devices/fnirsi-dla/docs/usb-spike.md` and `PROTOCOL.md`.
