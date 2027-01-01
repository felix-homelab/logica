# FNIRSI DLA-16/32 Plus

Logica's support for the FNIRSI DLA-16 Plus and DLA-32 Plus logic analysers: 16 or 32 channels,
up to 1 GS/s, USB 3.

| Part | What |
|---|---|
| [`protocol/`](protocol/) | `logica-fnirsi-dla-protocol`: the wire frames, their CRC and the MCU packets. Kept apart from the driver so that firmware can share it |
| [`driver/`](driver/) | `logica-fnirsi-dla`: the host driver |
| [`docs/PROTOCOL.md`](docs/PROTOCOL.md) | The protocol facts, each with its source, and the list of what is unknown |
| [`docs/PROVENANCE.md`](docs/PROVENANCE.md) | Where the facts came from, and what was not used |
| [`docs/hardware.md`](docs/hardware.md) | What is known about the hardware |
| [`docs/pinout.md`](docs/pinout.md) | The FPGA's pins on both models: the DLA-16 Plus from megabyte1024's open project, the DLA-32 Plus's inputs measured |
| [`docs/FIRMWARE.md`](docs/FIRMWARE.md) | The official update package: what it contains, how the two models differ, and when Logica writes it to an analyser |
| [`docs/DUMPING.md`](docs/DUMPING.md) | What can and cannot be read out of the device, and how to dump the SPI flash and (where possible) the MCU |
| [`docs/packed-stream.md`](docs/packed-stream.md) | The sample stream our own gateware sends: compressed, in counted and checked blocks |
| [`docs/package.md`](docs/package.md) | The file that holds our own MCU firmware and FPGA design for an update, and how the driver updates from it. Each DLA firmware release holds one for each model; no release of Logica carries one |
| [`docs/PERFORMANCE.md`](docs/PERFORMANCE.md) | Logica's firmware and FPGA design against FNIRSI's on a DLA-32 Plus: what was measured and what was not |
| [`docs/usb-spike.md`](docs/usb-spike.md) | The record of the first feasibility work (December 2026), kept for its evidence |
| [`fixtures/`](fixtures/README.md) | USB transcripts for the tests |

The driver is written from facts only: a written protocol description, our own USB captures, our
own measurements and the facts recorded from the official firmware package
([clean-room rule](../../docs/development/clean-room.md), [FIRMWARE.md](docs/FIRMWARE.md)).
Logica is not affiliated with FNIRSI.

## Current state (2026-12-06)

- A **DLA-32 Plus** on macOS reports model `FNIRSI DLA-32 Plus`, 32 channels,
  USB 3 at 5 Gbit/s and the shared serial `0123456789`; `dla_probe` gives it the id `usb/2`.
  Captures run: the bench suite in [bench/](bench/) passes 88 of 88 checks (2026-12-06).
- The **DLA-16 Plus** path is supported and replay-tested (16 channels, one trigger level, the
  16-channel limits and a full 16-channel Buffer capture), but **none has been run with FNIRSI's
  firmware**. With a trial build of Logica's own firmware one has, tested by its owner on 2026-12-29
  ([gateware/fast](../../gateware/fast/README.md#on-a-dla-16-plus-2026-12-29)).
- The official update package is analysed: the MCU application is identical for 16 and 32
  channels, only the FPGA images differ. The FPGA is a **Pango PGL22G MBG324**, the sample buffer
  **512 MB DDR3 at 100 MHz**, and the FPGA-to-MCU link **HSPI**. The connected DLA-32 Plus
  answers MCU version 1.1, like the package (2026-12-09), but its firmware cannot yet be compared
  byte-for-byte with the package.
- **No device firmware dump has been taken.** The USB interface has no readback; a dump needs the
  U38 SPI flash or the CH569 debug interface. [DUMPING.md](docs/DUMPING.md) has the routes and
  warnings.
- The MIT-licensed [open firmware project](https://github.com/megabyte1024/fnirsi-dla-firmware) is
  documented in [FIRMWARE.md](docs/FIRMWARE.md); Logica drives the vendor firmware and its own, not
  that project.

## What works

- **Identification**: the analyser is recognised by its `DL16` or `DL32` reply and the USB
  descriptors; other devices sharing its USB ID (`1a86:5537`) are rejected. A DLA-16 Plus reports
  16 channels, a DLA-32 Plus 32. The firmware's serial `0123456789` is a placeholder, so the USB
  port path identifies the unit. Opening the device stops any capture a previous program left
  running, discards waiting data and switches the four outputs off.
- **Rates**: 1, 2, 4, 5, 10, 20, 25, 40, 50, 100, 125, 200, 250 and 500 MS/s, and 1 GS/s.
  - Buffer: 8 channels up to 1 GS/s, 16 up to 500 MS/s, 32 up to 250 MS/s (the device silently
    caps faster settings to these, so Logica does not offer them). The DLA-16 Plus has 16
    channels, so its Buffer ends at 16 channels and 500 MS/s.
  - Stream: up to 250 MB/s of data, so 1 GS/s with 1 or 2 channels, 500 MS/s with 4, 250 MS/s
    with 8, 125 MS/s with 16 and 50 MS/s with 32. Faster streams lost data in our measurement
    without any sign on the wire, so they are not offered. The DLA-16 Plus ends at 16 channels
    and 125 MS/s.
- **Buffer**: 2^32 bits of memory; a capture holds 2^32 / slots samples, where the slots are 1 for
  one channel and 8, 16 or 32 otherwise (134,217,728 samples with 32 channels). The download runs
  at about 180 MB/s.
- **Stream**: read to the requested length, then stopped. The stream carries no counter, so a gap
  cannot be detected; each stream capture says so in its notes. One was seen in about 900
  32-channel 50 MS/s streams (2026-12-06); see below.
- **Threshold**: one shared level, -5 V to +5 V in 0.01 V steps; 1.6 V when none is chosen. The
  0.01 V step was measured on 2026-12-06; the manual says 0.1 V.
- **Trigger**: the DLA-32 Plus has up to 16 levels in order, each an AND of conditions (low,
  high, rising, falling, any edge) on any of the 32 channels, captured or not. The DLA-16 Plus
  has one level (its versatile trigger); the conditions are the same kinds, but more than one
  condition in that level has not been measured on a DLA-16. Advanced serial/parallel triggering
  is a DLA-32 Plus feature. A Buffer places the trigger at a chosen position (0.1 to
  99.9 %, 1 % by default; the edge landed 3-51 samples after the index at 1 MS/s on 2026-12-06);
  a Stream starts at it, within 11-23 samples. The trigger sample becomes time 0 of the capture.
- **Outputs**: PWM0 to PWM3, 1 Hz to 20 MHz, duty 0 to 100 % (0 holds low, 100 high), 3.3 V. Off
  by default, off again when Logica connects or disconnects, switched on only by the person in
  the app after a confirmation; agents are refused. A change reaches
  a running capture with FNIRSI's firmware, and with Logica's in versions after 0.1.0; with 0.1.0
  it is refused.

## What does not, or is not known

- **DLA-16 Plus**: the driver accepts `DL16` and reports 16 channels with one trigger level, but
  this has **not been run on hardware** with FNIRSI's firmware: the `DL16` reply
  is expected from the firmware's model table, not measured. If a DLA-16 answers `DL32` because its factory setting is wrong, it is
  treated as a 32-channel device; channels 16-31 and the advanced trigger do not work on it.
- **Firmware updates**: Logica does not use FNIRSI's update protocol and does not install a
  bootloader. An analyser that already has Logica's own bootloader is updated from FNIRSI's
  package or from a package of our own, by the person in the app (ADR 0016, 0019); see
  [the page for owners](../../docs/user/dla-firmware.md). The package, the two images and the risks are
  described in [FIRMWARE.md](docs/FIRMWARE.md).
- The trigger's continuous flag is sent as the written description lays it out, but it had no
  visible effect: setting it on level 0 did not keep the trigger there (2026-12-06). The
  per-level counts are measured (see above).
- Stream over USB 2 is not measured; the device enumerates at USB 3.
- The stream can lose data without a sign: one discontinuity in about 900 streams at 32 channels
  and 50 MS/s (2026-12-06). 120 repeats, idle and under host load, showed none, and the stream has
  no counter, so the driver cannot detect one.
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
  "WCH USB3.0 DEVICE" (an analyser with Logica's firmware: "Logica DLA-32 Plus" or "Logica DLA-16
  Plus"), choose WinUSB,
  Replace Driver; or
- in Device Manager: Update driver → Browse → Let me pick → "WinUSB Device".

Windows may bind WCH's driver again when the analyser first starts with other firmware or in the
bootloader, as it then looks like a new device. Seen with Logica's firmware on a DLA-32 Plus
(2026-12-14) and on a DLA-16 Plus (2026-12-29, where it kept WinUSB after the second installation). The
descriptors that ask for WinUSB do not help there: WCH's driver matches the USB ID, and that goes
first ([#326](https://github.com/felix-homelab/logica/issues/326)).

Switching back for DLA_Logic is the same with its driver. Both programs cannot use the device
with the same driver.

**Linux.** Logica needs permission on the device. One udev rule covers it:

```
# /etc/udev/rules.d/70-logica-fnirsi.rules
SUBSYSTEM=="usb", ATTR{idVendor}=="1a86", ATTR{idProduct}=="5537", TAG+="uaccess"
```

Reload with `sudo udevadm control --reload-rules && sudo udevadm trigger`, then replug the
analyser. Linux has not been run on hardware with this driver.

**macOS.** Nothing to install. The current driver's probe, identification and captures run on
macOS (Apple silicon): the bench suite passed on 2026-12-06, and on 2026-12-12 the stale-capture
fix was verified there with PWM0-3 wired to IN0-3 (#44).

**WSL.** Use the Windows build. Otherwise USB devices reach the Linux side only through
[usbipd-win](https://github.com/dorssel/usbipd-win) (`usbipd list`, `usbipd bind --busid <id>`
once, `usbipd attach --wsl --busid <id>` after every replug); the udev rule above still applies.

Set `LOGICA_USB=0` to stop Logica from looking for USB analysers.

## What has been verified

| Item | Basis |
|---|---|
| Frame, CRC, setup, channel, trigger and output bytes; data unpacking; the read, stop and filler sequence | replay tests in `cargo test` |
| Rates, data layout, Buffer capacity, Stream ceiling, threshold, trigger codes, order, sequence and position, PWM bodies and range | hardware measurements ([PROTOCOL.md](docs/PROTOCOL.md)) |
| The driver end to end: Buffer and Stream at 1 MS/s to 1 GS/s with 1 to 32 channels and sparse sets, the whole memory, triggers in both modes, outputs off reading low | `cargo run --release -p logica-fnirsi-dla --example dla_check` on hardware (PWM0-3 wired to IN0-3), Windows 11 and macOS (2026-12-06, 14 of 14) |
| The bench suite: outputs 1 Hz to 20 MHz, all 15 rates with 1 to 32 channels, channel sets, Streams up to 1 GS/s, trigger positions, AND, a level chain, an uncaptured source and a threshold sweep | `dla_rig all` on a DLA-32 Plus (2026-12-06, 88 of 88; [bench/README.md](bench/README.md)) |
| A Buffer capture never begins with the capture before it (#44) | `dla_stale` on a DLA-32 Plus on macOS (2026-12-12): 153 captures in separate processes and 20 with one open, all the code that was driven; before the fix about one capture in 40 read the one before ([bench/README.md](bench/README.md)). The Windows bench has not repeated the run |
| The first capture after opening uses the new settings | measured on hardware: the device ignores a setup sent right after the frames of opening or of an output change; the driver now waits (2026-12-06) |
| Pulse widths and crosstalk: 24 ns pulses captured at 1 GS/s, 2.5 ns still seen at 100 MS/s; no crosstalk from a 100 kHz PRBS or from 24 MHz SPI | the bench ([bench/README.md](bench/README.md), 2026-12-06) |
| Identification and the USB port | hardware; the probe on 2026-12-06 also verified the id `usb/2` |
| The firmware version (1.1, from the `0x81` reply) | measured on hardware over USB 2 and USB 3 on Windows (2026-12-09); replay tests. What was shown as 1.3.32 before was not a version |
| The first window with the device: listing, Buffer, Stream, triggers, outputs | end-to-end tests of the first window on hardware; that window is not in this repository |
| Stream over USB 2 | not run |
| Trigger counts | measured (2026-12-06): at 100 Hz, counts 50/100/200 delayed the trigger by 0.5/1.0/2.0 s |
| The trigger's continuous flag | measured (2026-12-06): setting it on level 0 did not keep the trigger there |
| DLA-16 Plus with FNIRSI's firmware: identification, 16-channel capture and one-level trigger | not run: no device here; the `DL16` reply is expected, not measured |
| The placeholder serial and the port-based id | hardware on a DLA-32 Plus (2026-12-06: id `usb/2`, serial `0123456789`); replay test for two units |
| The firmware package's layout, model table and FPGA image | local study of the official package ([FIRMWARE.md](docs/FIRMWARE.md)); no device was flashed |
| FPGA PGL22G MBG324, 512 MB DDR3 and HSPI | the open firmware project's documentation and the vendor bitstream's IDCODE; not checked on the board by us |
| A device firmware dump | not taken: no USB readback; no SPI programmer or debug probe attached. See [DUMPING.md](docs/DUMPING.md) |
| macOS with this driver | the probe, identification, captures and the whole bench suite on hardware (2026-12-06), and the stale-capture fix (2026-12-12) |
| Linux with this driver | not run on hardware |
| Other firmware versions than 1.1 | not run |

The hardware checks were repeated on macOS on 2026-12-06 with the bench in [`bench/`](bench/):
`dla_check` passes 14 of 14 and `dla_rig all` 88 of 88. On 2026-12-12, also on macOS and without
the Nucleo, `dla_stale` repeated the stale-capture check through PWM0-3 looped to IN0-3: 153
captures in separate processes and 20 with one open were fresh after the fix (#44), where about
one capture in 40 read the capture before it without it. The Nucleo (JTAG and the 32-input
search), the DLA-16 Plus, Stream over USB 2 and Linux with this driver were not part of the
macOS run.

## Examples

- `dla_probe` prints what the connected analyser reports — model, id, serial, firmware, port,
  link speed and channels — without opening a capture or switching an output on.
- `dla_check` runs the essential checks through the driver on a real device with PWM0 to PWM3
  wired to IN0 to IN3. It adapts to the model: 32 channels and two trigger levels on a DLA-32
  Plus, 16 channels and a single level on a DLA-16 Plus.
- `dla_lab` is the measurement tool the protocol facts were established with: it sends a setting
  and shows what the captured data did.
- `dla_capture` captures through the engine's driver interface from an analyser that runs
  Logica's firmware with the inputs design loaded, on USB 3, and counts each channel's edges.
  `LOGICA_TEST_OUTPUTS=1` switches on the design's square waves on PWM0 to PWM3 (bench only,
  wired to IN0 to IN3).
- `dla_flow` captures what is on the inputs into a sink that only counts, for a number of channels,
  rate and a time, and prints a line a stage of the driver's intake: how full its queue got, and how
  long it waited or was held back (#255). It also says how many reads of the link were finished before
  the driver asked about them, and whether the link kept pace with the signal: the analyser's memory
  hides a link that is too slow, for half a minute and more.
- `dla_aside` sends commands while a capture's samples flow and says what broke first (#300); with
  `quiet` it sends them only while the stream is not asked for, and with `back` it makes the driver
  take its waiting reads back in the middle of a stream.
- `dla_stale` repeats the stale-capture check (#44) with PWM0 to PWM3 wired to IN0 to IN3: each
  capture drives a different 4-bit code and the tool says whether the capture is that code, one
  process per capture or one open for all. `threshold` mode needs no wiring.

## Dumping and open firmware

The SPI flash can be read with a clip; the MCU user code cannot be read through WCHISPTool, and
the FNIRSI bootloader is not readable over USB. [DUMPING.md](docs/DUMPING.md) explains what each
route yields and the risks. Dumps stay local and are never committed.

Logica's own bootloader, MCU firmware and FPGA design for this analyser are in
[`firmware/`](../../firmware/README.md) and [`gateware/`](../../gateware/README.md). They have
releases of their own, and the driver captures with them (`driver/src/capture.rs`). Logica changes
what is on your analyser only when you confirm an update, and only on one that has Logica's
bootloader ([the page for owners](../../docs/user/dla-firmware.md)). The official package and its
update risks are in [FIRMWARE.md](docs/FIRMWARE.md); the MIT-licensed DLA-16 open firmware
project is described there too, but Logica does not drive it.
