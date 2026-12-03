# Provenance: FNIRSI DLA-32 Plus driver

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

## Sources not used

- No source file of libsigrok, sigrok decoders, PulseView or DSView.
- No code from whatshu's DLA-16 contribution or the TechBirdCompany overlay.
- No decompiled or disassembled vendor software. The vendor manual bundled with the
  Windows app was found to be an encrypted container and was not read or used.
- The Windows VM capture was attempted; USBPcap could not load and the vendor app failed to
  connect there. The CH375 app-level trace from that attempt was observed but it does not
  contain the wire framing; it is recorded only in [usb-spike.md](usb-spike.md). No vendor
  code or kernel driver was studied.

## Clean-room attestation

The owner has stated that they have not read the libsigrok DLA driver, whatshu's DLA-16
code, the TechBird overlay or decompiled vendor software. The AI agent has not opened any
of those either; it read the written description and the PR prose only, and the commits
and patches linked from the discussion were deliberately not fetched.

## Unverified

The protocol note's [Unknown list](PROTOCOL.md#unknown) is the complete list. Nothing in this
driver may pretend those items are known.

## Written with AI assistance

Written with AI assistance (DeepSeek Harness) on 2026-12-02, with and for review by the
owner, and revised with AI assistance (Claude) on 2026-12-03 after the hardware measurements.
Neither agent opened the forbidden sources listed above.

## After the move (December 2026)

The driver was carried into this repository unchanged in what it does: the wire frames and MCU
packets became the crate `../protocol`, the rest the crate `../driver`. No new source was used for
that. The sources above are the host driver's and stay limited to them; the wider rule for
firmware and gateware ([clean-room rule](../../../docs/development/clean-room.md#firmware-and-gateware))
does not apply to this driver.
