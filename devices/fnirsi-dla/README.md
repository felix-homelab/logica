# FNIRSI DLA-32 Plus

Logica's support for the FNIRSI DLA-32 Plus logic analyser: 32 channels, up to 1 GS/s, USB 3.

| Part | What |
|---|---|
| [`protocol/`](protocol/) | `logica-fnirsi-dla-protocol`: the wire frames, their CRC and the MCU packets. Kept apart from the driver so that the planned firmware can share it |
| [`driver/`](driver/) | `logica-fnirsi-dla`: the host driver |
| [`docs/PROTOCOL.md`](docs/PROTOCOL.md) | The protocol facts, each with its source, and the list of what is unknown |
| [`docs/PROVENANCE.md`](docs/PROVENANCE.md) | Where the facts came from, and what was not used |
| [`docs/hardware.md`](docs/hardware.md) | What is known about the hardware |
| [`docs/usb-spike.md`](docs/usb-spike.md) | The record of the first feasibility work (December 2026), kept for its evidence |
| [`fixtures/`](fixtures/README.md) | USB transcripts for the tests |

The driver is written from facts only: a written protocol description, our own USB captures and
our own measurements ([clean-room rule](../../docs/development/clean-room.md)). Logica is not
affiliated with FNIRSI.

## What works

- **Identification**: the analyser is recognised by its `DL32` reply and the USB serial; other
  devices sharing its USB ID (`1a86:5537`) are rejected. Opening the device stops any capture a
  previous program left running, discards waiting data and switches the four outputs off.
- **Rates**: 1, 2, 4, 5, 10, 20, 25, 40, 50, 100, 125, 200, 250 and 500 MS/s, and 1 GS/s.
  - Buffer: 8 channels up to 1 GS/s, 16 up to 500 MS/s, 32 up to 250 MS/s (the device silently
    caps faster settings to these, so Logica does not offer them).
  - Stream: up to 250 MB/s of data, so 1 GS/s with 1 or 2 channels, 500 MS/s with 4, 250 MS/s
    with 8, 125 MS/s with 16 and 50 MS/s with 32. Faster streams lost data in our measurement
    without any sign on the wire, so they are not offered.
- **Buffer**: 2^32 bits of memory; a capture holds 2^32 / slots samples, where the slots are 1 for
  one channel and 8, 16 or 32 otherwise (134,217,728 samples with 32 channels). The download runs
  at about 180 MB/s.
- **Stream**: read to the requested length, then stopped. The stream carries no counter, so a gap
  could not be detected; each stream capture says so in its notes.
- **Threshold**: one shared level, -5 V to +5 V in 0.01 V steps; 1.6 V when none is chosen.
- **Trigger**: up to 16 levels in order, each an AND of conditions (low, high, rising, falling,
  any edge) on any of the 32 channels, captured or not. A Buffer places the trigger at a chosen
  position (0.1 to 99.9 %, 1 % by default; measured within about 20 samples); a Stream starts at
  it. The trigger sample becomes time 0 of the capture.
- **Outputs**: PWM0 to PWM3, 1 Hz to 20 MHz, duty 0 to 100 % (0 holds low, 100 high), 3.3 V. Off
  by default, off again when Logica connects or disconnects, switched on only by the person in
  the app after a confirmation; agents are refused. A change reaches a running capture.

## What does not, or is not known

- **DLA-16 Plus**: should work with the same protocol, but is untested and not recognised: its
  identification reply is unknown (the driver accepts `DL32` only), and nobody on the project has
  the device.
- Trigger counts and the continuous flag are sent as the written description lays them out but
  are not measured.
- Stream over USB 2 is not measured; the device enumerates at USB 3.
- The Loop and Roll capture methods of the vendor app are not supported.
- The full list is in [PROTOCOL.md](docs/PROTOCOL.md#unknown).

## Set up

Only one program can use the analyser at a time. The vendor app (DLA_Logic) claims it
exclusively: while it is open, Logica lists no analyser. Quit it before capturing with Logica.
Logica also holds the device exclusively while connected.

**Windows.** Logica reaches the analyser through WinUSB. DLA_Logic's installer binds WCH's own
driver (`CH375_A64`, shown as "USB CH372/CH375") in its place; Logica then cannot open the device
and says so. Switch the device to WinUSB:

- with [Zadig](https://zadig.akeo.ie): Options → List All Devices, choose "USB CH372/CH375" or
  "WCH USB3.0 DEVICE", choose WinUSB, Replace Driver; or
- in Device Manager: Update driver → Browse → Let me pick → "WinUSB Device".

Switching back for DLA_Logic is the same with its driver. Both programs cannot use the device
with the same driver.

**Linux.** Logica needs permission on the device. One udev rule covers it:

```
# /etc/udev/rules.d/70-logica-fnirsi.rules
SUBSYSTEM=="usb", ATTR{idVendor}=="1a86", ATTR{idProduct}=="5537", TAG+="uaccess"
```

Reload with `sudo udevadm control --reload-rules && sudo udevadm trigger`, then replug the
analyser. Linux has not been run on hardware with this driver.

**macOS.** Nothing to install. The first version of the driver ran on macOS (arm64) during the
feasibility work; the current driver has not been run there.

**WSL.** Use the Windows build. Otherwise USB devices reach the Linux side only through
[usbipd-win](https://github.com/dorssel/usbipd-win) (`usbipd list`, `usbipd bind --busid <id>`
once, `usbipd attach --wsl --busid <id>` after every replug); the udev rule above still applies.

Set `LOGICA_USB=0` to stop Logica from looking for USB analysers.

## What has been verified

| Item | Basis |
|---|---|
| Frame, CRC, setup, channel, trigger and output bytes; data unpacking; the read, stop and filler sequence | replay tests in `cargo test` |
| Rates, data layout, Buffer capacity, Stream ceiling, threshold, trigger codes, order, sequence and position, PWM bodies and range | hardware measurements ([PROTOCOL.md](docs/PROTOCOL.md)) |
| The driver end to end: Buffer and Stream at 1 MS/s to 1 GS/s with 1 to 32 channels and sparse sets, the whole memory, triggers in both modes, outputs off reading low | `cargo run --release -p logica-fnirsi-dla --example dla_check` on hardware (PWM0-3 wired to IN0-3), Windows 11 |
| Identification, firmware 1.3.32 and the USB port | hardware |
| The first window with the device: listing, Buffer, Stream, triggers, outputs | end-to-end tests of the first window on hardware; that window is not in this repository |
| Stream over USB 2 | not run |
| Trigger counts and the continuous flag | not measured |
| DLA-16 Plus | not run: no device |
| Linux and macOS with this driver | not run on hardware |
| Other firmware versions than 1.3.32 | not run |

None of the hardware checks has been repeated since the code moved into this repository.

## Examples

- `dla_check` runs the essential checks through the driver on a real device with PWM0 to PWM3
  wired to IN0 to IN3.
- `dla_lab` is the measurement tool the protocol facts were established with: it sends a setting
  and shows what the captured data did.

## Open firmware

An own bootloader, MCU firmware and FPGA design for this analyser are planned, in
[`firmware/`](../../firmware/README.md) and [`gateware/`](../../gateware/README.md). Nothing of
it exists yet, and Logica does not change what is on your device.
