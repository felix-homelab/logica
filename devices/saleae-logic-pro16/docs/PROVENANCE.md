# Provenance: Saleae Logic Pro 16 investigation

Clean-room rule: [docs/development/clean-room.md](../../../docs/development/clean-room.md)
(facts only). The driver crate here only identifies the device and refuses capture; this note
covers the facts in [PROTOCOL.md](PROTOCOL.md), [hardware.md](hardware.md), the protocol crate and
the fixture, so that a reviewer can see what they rest on.

## Sources used

- **Our own USB descriptor reads**, 2026-12-05, macOS 26.2 arm64, of the connected device: the
  standard GET_DESCRIPTOR requests for the device, the active configuration and the strings, made
  with libusb 1.0. The bytes are in
  [../fixtures/descriptors-2026-12-05.txt](../fixtures/descriptors-2026-12-05.txt).
- **Our own observation of the vendor app's USB calls**, 2026-12-05, Logic 2.4.50 (macOS arm64),
  on a licence the owner has. Method: a copy of the app was re-signed ad hoc with the app's own
  entitlements plus the one that lets `DYLD_INSERT_LIBRARIES` through; a small library was then
  inserted that interposed `IOCreatePlugInInterfaceForService` and the IOKit
  `IOConnect*` entry points and logged the arguments the app itself passed to them:
  which service it opened, which interface it asked for, each pipe's direction, endpoint number,
  type and packet size, the direction and length of every bulk transfer, and the contents of
  the small (command) transfers; the large stream reads were not dumped. To find
  those entry points, the app's native library was inspected for its linked frameworks and its
  imported symbol names only (`otool -L`, `nm -u`); no code was read, and nothing was
  decompiled or disassembled. The same technique (a user-mode hook on the app's own USB library
  calls) is what the FNIRSI DLA driver's note records with Frida.
- **Our own differential trace**, 2026-12-05: the same hook, with captures started from the app's
  toolbar at 250 MS/s, 6.25 MS/s, 125 MS/s and 6.25 MS/s again in one session; the digital rate
  was changed in the app's Device Settings panel, and the app's own log recorded the rate it
  applied each time. The comparison of the 45-, 33- and 18-byte configuration writes in
  [PROTOCOL.md](PROTOCOL.md) comes from that trace. It was the only intentional change between
  the captures.
- **Our own replay tool**, 2026-12-05: a small libusb program sent the captured handshake
  writes and the 410 captured bitstream chunks to a freshly power-cycled device. The device's
  answers matched the captured ones byte for byte and every chunk was ACKed. The chunks are our
  capture of the app's USB traffic; they stay outside the repository and are not redistributed.
- **The host loader study**, from 2026-12-05, on the owner's instruction: the installed
  Logic 2's native library was searched for its embedded FPGA images, and the Lattice .bit headers
  and the Logic Pro 16 image were located by their content (`Logic_Pro16_Top_ADS528x_lse_impl1.ncd`,
  part LFE5UM-25F-8CSFBGA285). The image itself and its header are facts recorded in
  [PROTOCOL.md](PROTOCOL.md); the vendor image is not committed. Studying the loader further is
  allowed by the owner; no vendor source is read.

- **Frida on the renderer process**, 2026-12-05, from the same owner authorisation: the graph
  server library was instrumented at runtime (module lookup, a hook on `memcpy`, a memory-access
  monitor on the embedded image pages) to see how the loader reads and copies the bitstream. No
  code was decompiled for this; the addresses and instruction sequences were read from the
  library's own text for the functions the trace pointed at.

- **A search of the installed Logic 2's files**, 2026-12-05: we looked for the captured
  bitstream's wire bytes, their unchained form (the word chain that decodes the configuration
  writes) and their base64 form in the app's resources; none matched, so the app builds the wire
  bytes from a stored image at runtime. No vendor source or code was read; this was a byte search
  of the installed files only.

- **The vendor app's own log file and saved settings** (`graphio.log`,
  `config.json` and `window-state.json` under its application-support folder): read as
  behaviour only, for timings ("Bitstream download took 2.29 seconds, over 410 sections"), names
  ("Logic Pro 16", "Logic Pro Firmware Compiled Oct 25 2022 16:42:01", "Hardware revision:
  10.0.0", "Device ID: 0x53408f65309bf8dc") and the saved preset (6.25 MS/s digital, 1.5625 MS/s
  analog, 1.2 V threshold). This is observation of the software running, not its source.
- **The app's calibration file** under `calibrations/`: opened only far enough to see that it
  is JSON with voltage ranges and ADC gain/offset registers and that its name carries the device
  id. It is user data on the machine, it is not committed, and no protocol fact was taken from it.
- **Saleae, Logic Pro 16 Technical Data Sheet**, DOC_620-00013 V20260521: the published channels,
  rates, analog range, ADC bits, thresholds, bandwidths and trigger kinds, as used in
  `../protocol/` and [PROTOCOL.md](PROTOCOL.md).
- **sigrok wiki, "Saleae Logic Pro 16"** (documentation page, not source): the USB interface chip
  and the fact that the vendor software carries the firmware and FPGA bitstreams the device needs.
- **sigrok wiki, "Saleae Logic16"** (documentation page, not source): read for the general design
  of Saleae's configuration channel on an older device. It does not describe the Logic Pro 16 and
  no byte from it is used.

## Sources not used

- No source file of libsigrok, the sigrok decoders, PulseView or DSView. No vendor source file.
  No decompiled or disassembled vendor software. No firmware, bitstream or flash dump.
- The vendor app's web bundle (`app.asar`) and native library were not read as source. Only
  the linking and import metadata named above was inspected.
- **A web search surfaced a snippet quoting libsigrok's `saleae-logic-pro16/protocol.c`** (a few
  command constants). The page was not opened and nothing from it is used; this note records the
  contact so a reviewer can judge it. The facts in this folder come from our own captures, the
  data sheet and the wiki prose only.

## Firmware study

On 2026-12-05 the owner explicitly allowed a study of the Saleae firmware. Under the firmware
rule the following was done, locally, and nothing from it is committed:

- The Logic Pro 16's FX3 firmware image was found embedded in the app's own
  [[BT]]libgraph_server_shared.dylib[[BT]], copied to a temporary file and examined with [[BT]]strings[[BT]] and
  disassembly. It is 119,824 bytes: a 12-byte header, ARM code linked at 0x40000000, the Cypress
  FX3 SDK and ThreadX. Its strings name [[BT]]CommandProcessing.c[[BT]], [[BT]]LogicProThread_Entry[[BT]],
  [[BT]]CyFxBulkSrcSinkApplnStart[[BT]], the USB descriptors and the DMA channel setup.
- No vendor source was read. No firmware dump, disassembly or vendor binary is committed, pasted
  into an issue or pull request, or redistributed; the image stays outside the repository.
- No protocol fact in [PROTOCOL.md](PROTOCOL.md) is taken from the firmware yet. The
  word-chained configuration finding comes from our own USB captures, decoded with a small
  script; the firmware study so far confirmed the architecture (FX3, USB endpoints, DMA channels,
  a command-processing thread) and where the next facts have to be read. The owner's decision of
  2026-12-05 that a driver may read the bitstream and firmware from the installed Logic 2 is
  recorded in ADR 0014; the images are still not committed.

## Clean-room attestation

The agent that did this work (DeepSeek Harness, 2026-12-05) has not opened the forbidden sources
listed above. On 2026-12-05 the owner explicitly allowed it to study the Saleae firmware; the
study is described above, and no dump, disassembly or vendor binary was committed. The agent did
not start that study before the permission. The owner has not been asked whether they have read
the libsigrok Saleae drivers; if they have, that must be recorded here and they should not review
a future driver for this device.

## Written with AI assistance

Written by the agent on 2026-12-05, from the sources above, for review by the owner.

## Unverified

The [Unknown list](PROTOCOL.md#unknown) is the complete list of protocol facts. In addition: only
one device was observed; its serial reads "SERNUM", which may not be what a retail unit reports;
USB 2.0 operation was not observed; the bitstream and firmware versions named are the ones this
unit reported.
