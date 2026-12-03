# USB feasibility spike: FNIRSI DLA-32 Plus on macOS

> A record of the first feasibility work (called spike S3 at the time), kept for its evidence.
> File and crate names in it are those of the first code base: `mcu.rs` and `wire.rs` are now in
> `../protocol/src/`, the driver in `../driver/src/`, the captured frames in `../fixtures/`. The
> current facts are in [PROTOCOL.md](PROTOCOL.md).

Date: 2026-12-02. Host: macOS 27.3, arm64. Device: DLA-32 Plus, `1a86:5537`, USB 3
SuperSpeed. Toolchain: Rust 1.100.0, nusb 0.2.9 (pure Rust, IOKit backend). The native
DLA-Logic 1.0.1 app was used only as a source of observable USB traffic; its code was not
read.

Status: the spike's transport, framing, CRC and identification results hold. Its driver-level
conclusions were drawn from all-zero data and several are wrong; see the corrections below.

## Corrections (2026-12-03, Windows 11, PWM0-3 wired to IN0-3)

Measured with a real signal on every input; the facts are in [PROTOCOL.md](PROTOCOL.md).

- Setup byte 9 is a sample-rate index, not the channel count; the Hz field is ignored. The
  driver's captures ran at the rate of their channel count's index.
- The data is groups of eight samples with one byte per channel slot, not one 32-bit word per
  sample with CH0 on bit 0; the 32-channel byte count matched by coincidence.
- The Buffer "stall at the end" was the last read not being a whole number of packets, and the
  later "early stops" were the trailing ~4 MiB filler of the previous capture and the device's
  quiet time after it. Buffers of any size up to the full 2^32-bit memory complete.
- A Stream has no 1 s minimum; the failed short streams came from the same read sizes.
- The PWM bodies are the other way round: parameters switch on, the channel byte alone off.
  PWM1-PWM3 are `0x11`-`0x13` and work.
- The trigger pattern runs from channel 31 to 0, and the trigger only waits when setup bytes
  16-17 (the trigger position) are not zero; "arms and waits" happened because the captured
  position was copied in while the condition sat on channel 30.
- The threshold range is -5 V to +5 V.

The sections below are the spike's record as written on 2026-12-02.

## Transport

- `nusb::list_devices()` finds the DLA; `open()` succeeds; `claim_interface(0)` succeeds
  after `SET_CONFIGURATION(1)`.
- The device enumerates **unconfigured**; the interface is not visible until
  `set_configuration(1)`. This must be part of the transport.
- Configuration 1 has one vendor-specific interface and 14 bulk endpoints in 7 IN/OUT pairs
  (0x81/0x01 through 0x87/0x07), max packet 1024 on USB 3, 512 on USB 2.
- The link stays SuperSpeed across open, configure and claim. A flaky cable caused a USB 3
  to USB 2 re-enumeration; with a different cable the device returned to USB 3. This is a
  cable/link observation, not a driver bug.
- Idle IN transfers time out; stalled endpoints return `Stall`; the transport reports both
  correctly.

## Wire framing and CRC (verified)

The native macOS app uses libusb. Frida user-mode hooks on `libusb_bulk_transfer` produced
the real wire frames (our own observation; no vendor code was read or decompiled). The
framing is:

```
8 zero preamble bytes (not covered by the CRC)
0a                      start marker
cmd id                  1 byte
size                    u16 little endian, includes the two size bytes
body                    size - 2 bytes
0b                      end marker (not covered by the CRC)
crc                     u32 little endian
```

The CRC is **reflected CRC-32, polynomial 0x04C11DB7 (0xEDB88320), init 0x50000000, final
XOR 0xFFFFFFFF**, computed over the bytes from `0a` through the last body byte. It was
verified against three captured frames and against the written `0x11` example in the PR,
whose CRC is exactly `0x972d1be0`. The written table's "7 padding bytes" and the earlier
"CRC unknown" conclusion are superseded by this capture.

## Captured frames

Recorded in `../fixtures/wire-frames-2026-12-02.jsonl`:

- `0x11` setup: 28-byte body `000000010080f0fa0208fa0001e093110a00000000d6117e03000000`,
  CRC `688ad255`.
- `0x12` channels: 37-byte body `00ff...`, CRC `0808c95b`.
- `0x12` starts the stream; `0x15`: empty body, CRC `e6fc24d7`, and stops it.
- `0x87` MCU query: a separate 512-byte app-level packet `0a 87 00 00` plus zeros,
  written to endpoint `0x02` before the FPGA frames. The app logs MCU level 1, version 11,
  deviceVersion 1, FPGA version 100.

Commands go to bulk endpoint `0x02`; data comes back on `0x81`. The app writes the FPGA
frames inside 2048-byte zero-padded buffers.

### Replay through our own driver

The three captured frames were replayed through our own nusb stack on the Mac:

- `0x11` and `0x12` were accepted (2048-byte writes completed).
- Data flowed on `0x81` after `0x12` (8192 bytes of zeros with no signal attached).
- A following `0x15` stopped it: the next read timed out, and a second `0x15` did not
  restart it.

This confirms the wire framing, the CRC and the start/stop commands end to end without the
vendor app.

## MCU identification (captured 2026-12-02)

The startup trace also shows the model check. It uses 512-byte **MCU application packets**
on endpoint `0x02`, with replies read on `0x82` (not the FPGA `0x81`):

- `0a 0b 00 00`: reply 512 bytes, all `0xff`.
- `0a 81 00 00`: reply `0a 81 01 61 01 01 01 00 01 00 ...`.
- `0a 10 00 00`: reply `0a 02 0d 00 ff 00 01 03 20 01 00 01 00 44 4c 33 32 00 0b ...`,
  containing ASCII `DL32`. The app logs that it detected a DL32 and set 32 channels.

The app also sends a 2048-byte FPGA frame `0x17` (body `14`) and a 512-byte MCU packet
`0x87` (size 1) during startup; their purposes are unknown. `mcu.rs` builds the three
identification requests and checks the `DL32` reply.

Our own nusb stack reproduces this on a clean device: the three writes and 1024-byte reads
on `0x82` returned the replies above, and the `0x10` reply contains `DL32`. A 512-byte
read on `0x82` failed on nusb's macOS backend; read at least the endpoint max packet
(1024). The device must be clean (a replug after the app is killed mid-startup) or its
endpoints stall.

## Buffer and Instant setup (captured 2026-12-02)

The Device Config panel exposes Buffer/Stream, Stop Now/Upload, Method
Normal/Loop/Instant/Roll, Threshold, Trigger Position, a 32-channel selector and PWM0-3.

- **Buffer, 10 s, Normal:** 50 MHz, 8 channels, 2.5 V. The `0x11` body is
  `000100010080f0fa0208fa000110270c0a0000000065cd1d00000000` (CRC `cd72e109`); the
  `0x12` body is `00ff...`. The capture waited for a trigger at the 1 % position.
- **Buffer, 1 s, Instant:** the `0x11` body is
  `000102010080f0fa0208fa0001e803090a00000080f0fa0200000000` (CRC `e5701a47`); the
  `0x12` body starts `01ff` (byte 0 = instant). The capture completed and the app read
  endpoint `0x81` in 16 KiB requests, many of them timing out.
- **Manual stop:** the MCU packet `0a 87 00 00` (512 bytes, size 0) then the FPGA `0x15`
  stop.

The fields are decoded in `PROTOCOL.md`: mode at body 1, method at 2, rate at 5, channel
count at 9, threshold at 10, preset at 12, and a five-byte sample count at 20. `setup.rs`
builds the three captured setups and both channel masks, with the exact bytes as tests. The
four bytes at offset 13 change between runs and are not understood. The All-channel button
did not change the frames in this sweep, so the 32-channel and rate/threshold sweeps are
next.

## Advanced trigger and PWM (captured 2026-12-02)

The Trigger icon opens the advanced parallel panel: an Advanced toggle, Parallel/Serial, a
Total Trigger Level, a 32-channel grid with the 4-bit codes X/Ignore, 0/Low, 1/High,
R/Rising, F/Falling, C/Any Edge, a Count and Continuous.

- With Advanced on, Total Trigger Level 1, Count 1 and Continuous off, the app sent a
  `0x13` frame with a 303-byte size and a 301-byte body: a 29-byte header (the total level
  is 1 at byte 6), sixteen `0x01` count bytes, then 256 pattern bytes of sixteen levels by
  sixteen bytes. The pattern was all `0x22` (disabled) even though the UI showed channel 0
  as `1`; the app may need a separate apply action, or the grid click did not reach its
  model. `trigger.rs` reproduces the default frame (CRC `41e071cf`) and can set a channel
  code from the written mapping.
- Enabling Advanced switched the capture to Buffer Normal; the run sent the Buffer Normal
  `0x11` (1 s, 50 M samples) and `0x12` frames, then `0x13`, and the app waited for the
  trigger. The standard trigger position remains separate from this advanced frame.
- The PWM0/PWM1 switches were on by default (1 kHz, 50 %). AppKit and accessibility clicks
  produced no write and no UI change, so the PWM command was not captured; the startup and
  stop MCU `0x87` packets (size 1 and 0) are candidates. The vendor default is outputs on;
  our driver must leave every output off by default and require the person-enabled safety
  path.

## Windows VM attempt

A Windows 11 VM was prepared with DLA-Logic 1.0.4 and its WCH driver. USBPcap could not be
loaded: Windows Code Integrity blocked the driver (error 1275) even with the vulnerable
driver blocklist off, Secure Boot off, test signing on and a re-signed test driver. A
user-mode Frida trace of the vendor app captured its CH375 app-level exchange
(`0x0b`, `0x81`, `0x10`), but the CH375 DLL hands a 512-byte packet to the WCH kernel
driver, which adds the preamble and CRC, so the wire bytes are not visible at that layer.
The vendor app also failed to connect through the VM's USB passthrough ("connection
failed"). The native macOS app connects and was the effective capture path.

## Driver (2026-12-02)

`FnirsiDla` implements `UsbDriver`/`Device` over any `Transport`; `ReplayTransport` scripts
the tests. The driver probes via the MCU DL32 reply and the USB serial, exposes 32 channels
at 1/50/100 MS/s, Buffer and Stream, the 4 Gbit buffer and a 0-5 V threshold, writes the
captured `0x11`/`0x12` frames, reads `0x81` in 8 KiB chunks and stops with `0x15`.

- **Hardware stream:** the driver streamed 2048 samples with the captured 15 G setup, and the app captured 32 channels at 1 MS/s for 60 s (60 M samples) and at 50 MS/s for 1 s (50 M samples). A 50 ms capture at 50 MS/s did not start, so the Stream minimum is about 1 s; the offset-13 value is not the sole gate.
- The 50 k and 2.5 M sample-count setups did not stream; the captured 15 G Stream and 50 M
  Buffer Instant are the only known-good pairs, and setup offset 13 likely belongs with the
  sample count. A time sweep is the next capture.
- **Buffer:** the app captured 32 channels at 50 MS/s for 1 s and displayed the data, and the
  headless engine captured the same shape over MCP (`capture.start`, 49,999,872 samples in one
  run, but a repeat run of the 50 M shape stopped at 1,048,576 samples while 2,097,152
  completed, so the Buffer download is not reliably complete even through the engine). The
  driver now returns "The DLA stopped sending after N of M samples; the capture is incomplete."
  when a run ends short instead of reporting success; a following 50 M run completed at
  49,999,872. A threshold-adjustable Buffer run (4 channels, 2,097,152 samples, 2.5 V) was
  accepted, but the engine recorded "failed after 1,572,864 samples: The USB transfer did
  not finish within 2000 ms"; so the Buffer download still stalls at the end of the data even
  at a small size, independent of the threshold. Sending the stop frame before the final
  chunk made it worse (1,572,864 of 2,097,152), so the stop belongs after the last read;
  that change was reverted. Stopping after the last full chunk also gave 1,572,864 and was
  reverted too. The 2,097,152 run only completed with the stop after the loop as originally
  written, so the short-tail completion is still unexplained. A bounded retry of a stalled
  read was added; three 50 M runs then gave 49,999,872, 1,048,576 (a clean early stop, not a
  stall) and one more completion, so the retry helps a stalled read but not the early stop.
  A attempted re-download and a read resubmit both fail: the resubmitted transfer returns
  IOKit's "invalid or unsupported argument". On this host a 2,097,152-sample Buffer is
  reliable while the 50 M shape is not; a caller that needs certainty should stay at the
  smaller size until the device's end-of-download behaviour is understood. Sending the
  captured all-disabled `0x13` advanced-trigger frame also made a 2,097,152-sample run fail
  at 1,572,864, so the driver keeps the trigger frame out of the default run until a real
  trigger is configured. The configure API now accepts an optional single-level `trigger`
  (channel plus low/high/rising/falling/change) and the driver sends the `0x13` frame only
  when it is set, in the protocol's order (setup, trigger, channels). A configured
  rising-edge trigger still stalled a 2,097,152-sample Buffer at 1,572,864 even after that
  reorder, so the device's trigger path needs its own hardware work before it is offered.
  The setup's method matters: with the instant method a configured trigger was ignored and the
  Buffer downloaded; with the normal method the device waits (0 samples, as an armed trigger
  should) but the capture still has to complete on a real edge, which is the next hardware check.
  The PWM outputs are modelled: the DLA reports four, the core `Output` carries
  enabled/frequency/duty, and the driver writes the captured PWM0 on and off bodies. The `0x87`
  stop packet is the capture stop, not an output command. Off by default, never over MCP;
  PWM1–PWM3 refuse until their bodies are captured.
  The standalone driver's 32-channel and 8-channel 50 M Buffer reads both time out, with the
  print sink, the engine-shaped bounded-channel relay sink and the app's empty threshold.
  The engine path is what works; the difference is its device hold/stop handling, not the
  channel count, sink or threshold. A Buffer-only example run fails the same way, so the
  Stream-first sequence is not the cause either. A temporary transport trace shows the
  standalone driver reading 6,103 full 8 KiB chunks and then timing out on the final short
  read: the buffer data does flow, and the failure is the last chunk, which the engine path
  completes. The trigger/stop conditions and the download start still need pinning.
- nusb: 8 KiB reads on `0x81` work; 16 and 64 KiB returned an IOKit argument error here.
- The driver is not yet enumerated by the engine; its tests are replay-based (30 in the
  crate). The app's only stream setup is 15 G samples (5 minutes at 50 MS/s), which is 60 GB
  of four-byte samples; the time/sample-count field and mode-aware limits are the next
  driver work.

### Engine adapter (2026-12-02)

`FnirsiDlaEngineDriver` implements `VirtualDriver` by probing the USB device and opening
`FnirsiDla`; the engine's catalogue and commands work unchanged. On the real device, MCP
`list_devices` returned `usb/0123456789` (32 channels, 1/50/100 MS/s, Buffer+Stream),
`device.connect` took the lease, and `capture.start` created a running capture `c1` with
the 15 G stream setup. The desktop app then listed the DLA in its Capture live wizard and
captured **32 channels at 1 MS/s for 60 s (60 M samples per channel)** in the window. The
session exports `ELECTRON_RUN_AS_NODE=1`, which made Electron run as Node; with
`env -u ELECTRON_RUN_AS_NODE` the app starts normally. The buffer/trigger/PWM controls and
the time/sample-count field remain.

## What was not measured

- Sustained bulk-in rate and end-to-end ingest on this Mac.
- The end marker or length of a Buffer download.
- The standard trigger condition/position and how the app applies the advanced-trigger grid
  (the captured pattern was all disabled).
- The PWM1–PWM3 control bodies (PWM0's were captured on 2026-12-03).
- The 32-channel setup, the 100 MHz and 1 MHz rates, and the Loop/Roll methods.
- The four setup bytes at offset 13, and the `0x87` packets' purpose.

## Go/no-go

- **Transport: go.** nusb works, the endpoint layout and the unconfigured-device step are
  understood.
- **Wire framing/CRC: go.** The format and CRC are verified against the written example and
  replayed through our own nusb driver: the device accepts the frames and streams.
- **Identification: go.** The `0x10` request and `DL32` reply are captured, encoded in
  `mcu.rs`, and reproduced with our own nusb stack on a clean device.
- **Setup and channels: go.** Three setup bodies (Stream, Buffer, Instant) and both channel
  masks are captured and encoded in `setup.rs`; the field layout is known apart from offset
  13.
- **Advanced trigger: partial.** The `0x13` frame, its default pattern and the field
  layout are captured and encoded; the app's pattern application and the header/count
  fields still need work.
- **PWM: PWM0 go.** The `0x17` on and off bodies are captured (2026-12-03) and byte-exact
  tests cover them; PWM1–PWM3 write nothing in this build, so their bodies are open. The vendor
  app's outputs are on by default, so the driver defaults them off and uses the person-enabled
  safety path. The electrical result is not measured (no oscilloscope).
- **Driver: stream go.** The core driver streams and stops on the real device; the buffer
  upload, engine listing, trigger, threshold and PWM controls remain.
- **Feature coverage: partial.** The start/stop, buffer arm, setup, channel and advanced
  trigger frames are captured; the buffer-download end, PWM, 32 channels, the other rates and
  the time/sample-count relation still need work.

## Next

1. Sweep the app's Stream/Buffer times (1/5 min; 50 ms to 10 s), decode the setup
   offset-13/sample-count relation and the standalone Buffer read difference (the app
   path works).
2. Add the engine's USB enumeration and device listing, then the threshold/trigger/PWM
   controls and the mode-aware limits. The transport, identification, setup, channel,
   advanced trigger and stream path are already proven.
