# Decisions

Architecture decision records: what was decided, why, and what follows from it. All of them are in
force, except those marked as proposed. A decision is changed by amending its record or by a new record that replaces it, in the
same pull request as the change it allows.

| # | Decision |
|---|---|
| [0001](0001-engine-and-command-api.md) | One engine with a typed command API; the window and MCP are clients |
| [0002](0002-electron-window-rust-engine.md) | Electron window with React; engine in Rust; no browser version |
| [0003](0003-transport-abstraction.md) | Drivers are written against a Transport interface |
| [0004](0004-chunked-transition-storage.md) | Chunked transition storage with per-chunk level of detail |
| [0005](0005-single-file-capture-container.md) | `.lacap` is a single-file container, not a ZIP |
| [0006](0006-mcp-is-the-only-external-protocol.md) | MCP over HTTP is the only external protocol; MCP tools are curated |
| [0007](0007-one-engine-per-desktop.md) | One engine per desktop; `logica mcp` launches the app |
| [0008](0008-undo-history-and-device-lease.md) | Engine-wide undo history and a device lease |
| [0009](0009-permissive-licence-clean-room.md) | Apache-2.0 licence; drivers and importers written clean-room; firmware is our own code |
| [0010](0010-virtual-analog-channels.md) | Virtual analog channels from digital data |
| [0011](0011-usb-transport-nusb.md) | The USB transport uses nusb |
| [0012](0012-one-repository-one-crate-per-device.md) | One repository for host software, firmware and gateware; one crate per device |
| [0013](0013-ui-headless-primitives-own-tokens.md) | The UI is built on headless primitives with our own design tokens |
| 0014 | Withdrawn and removed: it was about a device whose driver is no longer in the repository |
| [0015](0015-stacked-decoders.md) | Stacked decoders read the decoder below, not the wires |
| [0016](0016-firmware-update-in-the-app.md) | Logica updates the firmware of an analyser that waits in our bootloader; only the person, in the app |
| [0017](0017-bootloader-has-its-own-version.md) | The DLA's bootloader has a version and a release of its own |
| [0018](0018-bounded-live-capture.md) | A live capture is ended, with its data kept, before memory or disk run out |
| [0019](0019-standalone-start-and-updates.md) | Our DLA firmware and FPGA design are installed as one package that comes with the app |
| [0020](0020-one-capture-design-settings-and-report.md) | The DLA has one capture design, and its report is the source of what is offered; settings are confirmed before a capture |
| [0021](0021-blocks-of-changes.md) | The DLA's packed stream has blocks of changes, sent while the link to the computer falls behind |
| [0022](0022-firmware-has-its-own-version.md) | The DLA's firmware package has a version of its own |
| [0023](0023-usb-names-of-our-own.md) | The DLA's firmware has USB names of its own, and later an ID |
| [0024](0024-the-intake-owns-a-running-captures-store.md) | The intake owns a running capture's store |
| [0025](0025-dla-firmware-has-releases-of-its-own.md) | The DLA's firmware has releases of its own, and Logica says when there is a newer one |
| [0028](0028-samples-held-before-the-analysers-trigger.md) | The analyser's memory holds the newest blocks until the trigger |

Records 0001 to 0011 were written in the first code base and keep their numbers, because code
comments cite them; their references were brought up to date for this repository's layout. Other
decisions of that time that still hold:

- Installers are not code-signed; Windows and macOS warn once. Auto-update works on Windows and
  Linux only.
- One maintainer: the merge gate is a pull request with green CI, without an approval
  ([CONTRIBUTING.md](../../CONTRIBUTING.md#reviews)).
- One version for everything, written in the files ([RELEASING.md](../../RELEASING.md#versioning));
  the DLA's bootloader (ADR 0017) and its firmware package (ADR 0022)
  are the exceptions.
- Signal Detective, an earlier tool by the same author, is the behavioural reference for detection
  and decoding; its sample captures and answer keys are acceptance tests.
- Performance budgets are checked on a reference machine; CI only catches large regressions.

New in December 2026: the DLA is the main goal and FX2 analysers stay planned as the second
device.
