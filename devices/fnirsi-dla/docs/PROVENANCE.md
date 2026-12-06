# Provenance: FNIRSI DLA-16/32 Plus driver

Clean-room rule: [docs/development/clean-room.md](../../../docs/development/clean-room.md) (facts only).

## Sources used

- The written description
  [`contrib/fnirsi-dla32.md`](https://raw.githubusercontent.com/sigrokproject/libsigrok/915aacd4ebcf921a4a9d113c2a31310f074a0b57/contrib/fnirsi-dla32.md)
  in libsigrok PR #311: transport setup, feature semantics, modes, threshold, triggering,
  PWM and stream limitations.
- The prose of [libsigrok PR #311](https://github.com/sigrokproject/libsigrok/pull/311),
  especially the packet-framing and advanced-trigger comment
  ([issuecomment-6406387974](https://github.com/sigrokproject/libsigrok/pull/311#issuecomment-6406387974))
  and the threshold packet mapping
  ([issuecomment-6391905845](https://github.com/sigrokproject/libsigrok/pull/311#issuecomment-6391905845)).
  Only prose and tables were read; links to commits or patches in those comments were not
  opened.
- Our own runtime observation of the native DLA-Logic 1.0.1 (macOS arm64) app on
  2026-12-02, via Frida user-mode hooks on its own libusb calls. This produced the real
  wire frames and the CRC algorithm recorded in [PROTOCOL.md](PROTOCOL.md) and
  `../fixtures/wire-frames-2026-12-02.jsonl`. The app's console messages
  (MCU/FPGA versions, "DL32", channel count) were also observed as behaviour. No vendor
  source file, binary content or decompiled output was read; the hooks only logged the
  arguments the app itself passed to libusb.
- A second Frida trace on 2026-12-03 captured the Device Config "Waveform Output" command: the
  app writes `0x17` with the PWM0 off body (channel, frequency and duty) and on body (the
  channel byte alone). The settings page was opened through the accessibility tree's button
  boxes; the app's console printed the PWM sync values. The raw trace stayed local; the frames
  are in [PROTOCOL.md](PROTOCOL.md) and byte-exact tests in the driver (`../driver/src/driver.rs`).
- Our own USB observations with nusb (descriptors, unconfigured state,
  `SET_CONFIGURATION(1)`, endpoints, stalls and timeouts), recorded in
  [usb-spike.md](usb-spike.md).
- Our own black-box measurements on Windows 11 on 2026-12-03, with the DLA's PWM0-PWM3 wired to
  inputs 0-3: our program (`../driver/examples/dla_lab.rs`, through WinUSB and nusb) sent settings and the
  captured data showed their effect. They established the rate index, the data layout, the
  Buffer capacity and filler, the Stream ceiling, the trigger order, position and codes, the
  threshold range and the PWM bodies, and corrected the first driver's readings of the captured
  frames. They are recorded in [PROTOCOL.md](PROTOCOL.md); `../driver/examples/dla_check.rs` repeats the
  essential ones through the driver. Only the device's behaviour was observed.
- The feature list in libsigrok PR #311's description and the
  [Core Electronics DLA-32 Plus product page](https://core-electronics.com.au/fnirsi-dla-32-plus-logic-analyser.html)
  (Roll, advanced triggers, four PWM outputs), used only to check that the written protocol
  description covers the same feature set.
- The official DLA-16/32 (Plus) update package V1.0.2, provided by the maintainer on 2026-12-06
  (ZIP SHA-256 `19c71f1f0f78ae066cfe96faf3fc49b68b01ca6d587f9cb3ba5174f1725d06dc`), studied
  locally at the maintainer's request. It yielded the container layout, the shared MCU
  application, the Pango FPGA image and the model table recorded in [FIRMWARE.md](FIRMWARE.md).
  The files stayed in `/tmp/dla_fw`, outside the repository; no dump, disassembly or vendor
  binary is committed.
- The public [EEVblog thread on the DLA-16 Plus / DLA-32 Plus](https://www.eevblog.com/forum/testgear/fnirsi-dla-16-plus-dla-32-plus-logic-analyzer/),
  prose only (the attached photos were not opened), for the reported Pango FPGA and Puya flash
  parts, the serial-console text, the DLA-16 advanced-trigger limitation and the report of a
  failed official update.
- [Pango Logos Family FPGAs Configuration, UG020005 V2.3](http://www.pangomicro.com/en/uploads/87196503_1711095867.pdf),
  for the bitstream format, the `AA` configuration bus-width marker and the device ID table.
- The [FNIRSI DLA-16/32 (Plus) manual V1.2](https://www.fnirsi.com.cn/uploads/file1/20260801/8b81a2843d4acfbf252eb971519e60f01785579063046.pdf),
  for the modes, the published rates and the update steps.
- The [open firmware project for the DLA-16 Plus](https://github.com/megabyte1024/fnirsi-dla-firmware)
  (MIT): only its `README.md` and `fpga/README.md`, read on 2026-12-06 at the maintainer's
  request. They yielded the **Pango PGL22G MBG324**, the **512 MB DDR3 at 100 MHz**, the **HSPI**
  link, the SW4/chip-bootloader route, the no-readback statements and the project's streaming-only
  limit. No C, Verilog or Python source, tool script or generated bitstream was opened.
- [WCH-LinkE user guide](https://www.wch.cn/uploads/file/20240301/1709275859123690.pdf) and the
  [WCH forum on WCHISPTool readback](https://wch.cn/bbs/thread-70584-1.html), for the CH569
  two-wire debug and the fact that the ISP tool cannot read user code; the
  [Puya PY25Q128HA datasheet](https://item.szlcsc.com/6149699.html) for the likely SPI-flash
  package and voltage.
- A probe of the connected DLA-32 Plus on 2026-12-06 with the new `../driver/examples/dla_probe.rs`:
  model DLA-32 Plus, firmware 1.3.32, serial `0123456789`, port `2`, link 5 Gbit/s; the driver
  id was `usb/2`. This verified the placeholder-serial identity rule on hardware. No capture
  was started and no output was switched on.

## Sources not used

- No source file of libsigrok, sigrok decoders, PulseView or DSView.
- No code from whatshu's DLA-16 contribution or the TechBirdCompany overlay.
- No decompiled or disassembled vendor application. The firmware package was studied under the
  wider firmware rule (above); no disassembly or dump is committed. The vendor manual bundled
  with the Windows app was found to be an encrypted container and was not read or used.
- No source file of the open-source DLA-16 firmware/bootloader project or of the DLA-16 sigrok
  driver was opened; only the project's `README.md` and `fpga/README.md` were read, and only the
  EEVblog thread's prose. No third-party driver or firmware source was used.
- The Windows VM capture was attempted; USBPcap could not load and the vendor app failed to
  connect there. The CH375 app-level trace from that attempt was observed but it does not
  contain the wire framing; it is recorded only in [usb-spike.md](usb-spike.md). No vendor
  code or kernel driver was studied.

## Clean-room attestation

The owner has stated that they have not read the libsigrok DLA driver, whatshu's DLA-16
code, the TechBird overlay or decompiled vendor software. The AI agent has not opened any
of those either; for the host driver it read the written description and the PR prose only, and
the commits and patches linked from the discussion were deliberately not fetched. The firmware
study below is separate.

On 2026-12-06 the owner provided the official firmware package and asked for it to be studied.
The AI agent studied it locally under the wider rule for firmware and gateware; this was the
owner's decision, not the agent's own initiative. Later the owner asked for the open firmware
project to be researched; the AI agent read only its `README.md` and `fpga/README.md`, and did
not open the vendor application, libsigrok source, whatshu's code, the TechBird overlay, or any
source file, tool script or bitstream of the open project. The facts the host driver uses were
written down in [FIRMWARE.md](FIRMWARE.md), [hardware.md](hardware.md), [DUMPING.md](DUMPING.md)
and [PROTOCOL.md](PROTOCOL.md) first.

## Unverified

The protocol note's [Unknown list](PROTOCOL.md#unknown) is the complete list. Nothing in this
driver may pretend those items are known.

## Written with AI assistance

Written with AI assistance (DeepSeek Harness) on 2026-12-02, with and for review by the
owner, and revised with AI assistance (Claude) on 2026-12-03 after the hardware measurements.
Neither agent opened the forbidden sources listed above. Revised with AI assistance (DeepSeek
Harness) on 2026-12-06 after the firmware package study, the open project documentation, the
DLA-16 support and the dump research.

## After the move (December 2026)

The driver was carried into this repository unchanged in what it does: the wire frames and MCU
packets became the crate `../protocol`, the rest the crate `../driver`. No new source was used for
that. The sources above are the host driver's. The firmware package and the open project's
documentation were studied under the wider rule for firmware and gateware
([clean-room rule](../../../docs/development/clean-room.md#firmware-and-gateware)); the facts the
driver uses were written down first, which is the route that rule allows. The hardware facts and
the dump routes are in [hardware.md](hardware.md) and [DUMPING.md](DUMPING.md).

On 2026-12-06 the driver gained the DLA-16 Plus model check, its 16-channel and one-trigger-level
limits and the placeholder-serial identity. Those facts come from the firmware package
([FIRMWARE.md](FIRMWARE.md)) and the public product description, and were written down before the
driver used them. The DLA-16 path has not been run on hardware.
