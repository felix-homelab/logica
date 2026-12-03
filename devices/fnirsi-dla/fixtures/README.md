# USB transcripts: FNIRSI DLA

Our own USB captures of the DLA-32 Plus, used by the replay transport in tests.

Policy (decided 2026-12-02):

- Commit **compact** transcripts: identification, command/response sequences and small data
  slices. They are facts, not vendor code.
- Keep full captures (hundreds of MB, especially stream) local, in `local/` here, which is
  git-ignored. A record transport that writes transcripts for replay is intended but not
  written.
- Never commit vendor binaries, installers, decompiled output or vendor application files.
- Each committed transcript says where it came from (vendor application or our driver), the
  date, the device firmware if known, and the scenario.

## 2026-12-02

- `wire-frames-2026-12-02.jsonl`: our own Frida user-mode trace of the native
  DLA-Logic 1.0.1 (macOS arm64) libusb writes. It holds the three FPGA wire frames seen
  during a Run/Stop capture (`0x11`, `0x12`, `0x15`), the `0x87` MCU packet prefix, and a
  verification row for the written PR example. The full raw libusb trace stays local; this
  is the compact transcript. The framing and CRC are recorded in
  [`../docs/PROTOCOL.md`](../docs/PROTOCOL.md).
