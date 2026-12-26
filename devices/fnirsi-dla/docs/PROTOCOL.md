# FNIRSI DLA-16/32 Plus protocol facts

Status: **transport, framing, identification, setup, data format, trigger, threshold and PWM
established (2026-12-03); the DLA-16 Plus shares them, with its own channel count and trigger
limit (2026-12-06).** This note records only facts, with the source beside each one. Anything not
established is in "Unknown" at the end; nothing here is guessed into a byte.

Clean-room rule: [docs/development/clean-room.md](../../../docs/development/clean-room.md). Sources are listed in
[PROVENANCE.md](PROVENANCE.md). Four kinds of source are used, and each fact names its kind:

- **written**: the description in libsigrok PR #311 and its discussion (text, not code);
- **captured**: our Frida user-mode trace of the vendor app's libusb writes on macOS
  (2026-12-02/03; `../fixtures/`);
- **measured**: our own black-box measurements on Windows 11 (2026-12-03) and on macOS
  (2026-12-06 and 2026-12-12), with the DLA's four PWM outputs wired to inputs 0-3: our program
  sending a setting and the captured data showing its effect. The measurement tool is
  `../driver/examples/dla_lab.rs`; the driver checks are `dla_check.rs` and, for the Buffer
  filler, `dla_stale.rs`.
- **firmware**: the official DLA-16/32 Plus update package the maintainer provided, studied
  locally on 2026-12-06 ([FIRMWARE.md](FIRMWARE.md)).

The first driver (2026-12-02) only ever saw all-zero data, so several of its conclusions were
wrong; the corrections are marked **(corrected)**.

## USB identity and transport

- USB vendor/product `1a86:5537`, shared with other WCH devices, so the device is identified by a
  request, not by the ID alone (written). Because that request is a write, a device whose USB names
  are another maker's, for example "WeAct Studio", is left out before it is opened; the names a DLA
  has with each firmware are in `driver/src/find.rs`.
- Enumerates as `WCH USB3.0 DEVICE`, USB 3 SuperSpeed, serial `0123456789` (a placeholder, not
  unique) (captured).
- On macOS the device enumerates **unconfigured**; the host sends `SET_CONFIGURATION(1)` (captured).
  On Windows the bound driver configures it (measured).
- Configuration 1 has one vendor interface with 14 bulk endpoints, IN `0x81`-`0x87` and OUT
  `0x01`-`0x07`; max packet 1024 on USB 3, 512 on USB 2 (captured).
- Commands go to `0x02`; sample data arrives on `0x81`; MCU replies on `0x82` (captured).
- Every bulk read must be a whole number of max packets, or nusb refuses it (`InvalidArgument`).
  The first driver's last read of `remaining * 4` bytes broke this, which is why its Buffer
  downloads "stalled at the end" **(corrected)**. 1 MiB reads work; WinUSB refused 4 MiB reads
  (measured).
- Windows: the device needs WinUSB for nusb. The vendor installer binds WCH's `CH375_A64` driver
  ("USB CH372/CH375") instead, and nusb then reports "incompatible driver" (measured). nusb has no
  device-level control transfers on Windows, so the transport issues them through the claimed
  interface.

## Command packet framing (captured, verified)

| Offset | Field |
|---|---|
| 0x00-0x07 | 8 zero preamble bytes, not covered by the CRC |
| 0x08 | start marker `0x0a` |
| 0x09 | command id |
| 0x0a-0x0b | size, u16 LE, includes the two size bytes |
| 0x0c-... | body, `size - 2` bytes |
| after the body | end marker `0x0b`, not covered by the CRC |
| next 4 bytes | CRC, LE |

CRC: reflected CRC-32, polynomial `0x04C11DB7`, init `0x50000000`, final XOR `0xFFFFFFFF`, over
the start marker through the last body byte. Verified against the captured frames and the written
example (`0x972d1be0`). The app sends each FPGA command in a zero-padded 2048-byte write.

Commands: `0x11` setup, `0x13` advanced trigger, `0x12` channels (the last one starts the
capture), `0x15` stop, `0x17` PWM (captured, measured).

## Identification (captured, measured, firmware)

512-byte MCU packets `0a <cmd> 00 00` on `0x02`, replies on `0x82` (read 1024 bytes; a 512-byte
read failed on macOS): `0x0b` (reply all `0xff`), `0x81` (reply `0a 81 01 61 01 01 01 00 01`),
`0x10` (reply `0a 02 0d 00 ff 00 01 03 20 01 00 01 00 44 4c 33 32 00 0b ...`, ASCII `DL32`). The
model name is the model check. The application also carries `DL16` (firmware), and the driver
accepts either; a DLA-16 Plus is expected to answer `DL16`, but that has not been measured. The
two models share the MCU application (firmware); only the FPGA image differs.

**The firmware version is bytes 4 and 5 of the `0x81` reply**: `01 01` is version 1.1. Measured
on 2026-12-09 on one DLA-32 Plus over both links:

| Link | `0x81` reply | `0x10` reply, bytes 6 to 8 |
|---|---|---|
| USB 3, 5 Gbit/s | `0a 81 01 61 01 01 01 00 01` | `01 03 20` |
| USB 2, 480 Mbit/s | `0a 81 01 61 01 01 01 00 01` | `01 02 20` |

The `0x81` reply is the same on both, it agrees with the vendor package on the analyser (named
`V1.1`, [FIRMWARE.md](FIRMWARE.md)), and the vendor app logs "version 11" at start-up. The three
bytes of the `0x10` reply are **not** a version: the middle one is the USB generation of the
link. Until 2026-12-09 the driver showed them as "firmware 1.3.32"; it now shows 1.1. Byte 3 of
the `0x81` reply is `0x61` while the application runs; what the other bytes mean is not measured
(the firmware study's reading is in [mcu-firmware.md](mcu-firmware.md#the-settings-block-vendor-disassembly)).

## Setup body (`0x11`, 28 bytes)

| Offset | Bytes | Meaning | Source |
|---|---|---|---|
| 0 | 1 | 0 | captured |
| 1 | 1 | mode: 0 Stream, 1 Buffer | captured |
| 2 | 1 | method: 0 Normal (wait for the trigger), 2 Instant | captured |
| 3 | 1 | 1 | captured |
| 4 | 1 | 0 | captured |
| 5 | 4 | sample rate in Hz, LE; **ignored by the device** (corrected) | measured |
| 9 | 1 | **sample-rate index** (corrected: not the channel count) | measured |
| 10 | 2 | threshold, signed hundredths of a volt, LE | written, measured |
| 12 | 1 | threshold preset code; the device follows the hundredths (0 = custom) | written, measured |
| 13 | 3 | the app's capture time in ms (low 16 bits) and a list index; no effect seen | captured, measured |
| 16 | 2 | **trigger position** in tenths of a percent, LE; 0 = do not wait for the trigger | measured |
| 18 | 2 | 0 | captured |
| 20 | 5 | sample count, LE | captured, measured |
| 25 | 3 | 0 | captured |

Rate index (measured against the 1 kHz PWM and, for Stream, the arriving byte rate):

| Index | 0 | 1 | 2 | 3 | 4 | 5 | 6 | 7 | 8 | 9 | 10 | 11 | 12 | 13 | 14 |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| MS/s | 1 | 2 | 4 | 5 | 10 | 20 | 25 | 40 | 50 | 100 | 125 | 200 | 250 | 500 | 1000 |

Index 15 and above fall back to 40 MS/s. The application's own table lists these same fifteen
pairs (firmware). The captured app frames have 8 at byte 9 (50 MS/s),
which the first driver took for "8 channels". It sent the channel count there, so its captures ran
at the rate of that index whatever rate was asked for: 32 channels at 40 MS/s (the fallback), 8 at
50 MS/s, 4 at 10 MS/s.

The previously "unknown" bytes 13-16 of the captured frames are `e0 93 11 0a` (Stream, 5 min:
300000 ms truncated to `0x93e0`), `10 27 0c 0a` (10 s), `e8 03 09 0a` (1 s): the time in ms, a
list index, and a trigger position of `0x000a` = 1 % (the app's default).

## Channel body (`0x12`, 37 bytes, captured)

Byte 0 is the instant flag (1 with the Instant method), bytes 1-4 the channel mask LE (bit n =
channel n), the rest zero.

## Data format on `0x81` (measured; corrected)

The data is groups of eight samples. A group has one byte per channel slot; bit i of a slot's
byte is sample i of the group (the earliest sample in the least significant bit). The enabled
channels take the first slots in ascending channel order; the group is padded with the lowest
disabled channels in ascending order. Slots per group:

| Enabled channels | 1 | 2 | 3-4 | 5-8 | 9-16 | 17-32 |
|---|---|---|---|---|---|---|
| Stream | 1 | 2 | 4 | 8 | 16 | 32 |
| Buffer | 1 | 8 | 8 | 8 | 16 | 32 |

So a capture is `ceil(samples / 8) * slots` bytes. Mask `0x9` (channels 0 and 3) in Buffer gives
the slots CH0, CH3, CH1, CH2, CH4 ... CH7; in Stream CH0, CH3. There is no header, length, counter
or end marker.

## When a setup takes effect (measured 2026-12-06)

A setup (0x11) sent immediately after the frames that open the device (a 0x15 stop and the four
PWM-off frames) is ignored: the following capture runs with the settings that were active before,
which looks like valid data. The same happens after an output frame. Waiting 0.3-0.5 s before the
setup makes it take: that is what the driver does after opening, after every stop and after an
output change. This was found with a threshold sweep after a restart, where the first capture used
the previous threshold.

## Buffer (measured)

- Memory: 2^32 bits of groups. 32 channels x 2^27 samples filled it exactly at 250 MS/s; one more
  group wrapped and corrupted the data. Capacity = 2^32 / slots samples.
- Rate caps: with 9-16 channels the device captures at most 500 MS/s, with 17-32 at most 250 MS/s,
  whatever index is sent (written limits, confirmed).
- The device sends the capture, rounded up to whole 1024-byte packets, as soon as it is complete;
  the download runs at about 180 MB/s with 1 MiB reads.
- It sends roughly 3 to 4 MiB more (a repeated stretch of memory), also after a `0x15` stop.
  When it comes depends on the capture's length. After a 1 s capture of 4 channels (macOS,
  2026-12-06) it followed the capture data within about 4 ms, and the whole 3 MiB arrived at
  once. After a 100 ms capture of 32 channels (macOS, 2026-12-12) it came about 0.6-1 s later,
  long after a process that read the capture had stopped reading: the next process to open the
  analyser then read that filler as the first samples of its capture (one capture in about 40;
  the first samples were the previous capture's loopback code, the rest the filler's repeated
  memory). After the filler the device ignores a new setup for a while: the next capture got no
  data 20 and 60 ms later, and started 150 ms later. The driver reads the filler before the next
  capture (up to 2.5 s after the stop) and again when it closes the device, so a one-shot process
  does not leave it for the next open.
- A very short capture (100 samples) arrives only with that filler, about 1 s later.

## Stream (measured)

- No minimum length **(corrected)**: 100- and 1000-sample streams run. The first driver's
  "streams under 1 s do not start" came from its wrong read sizes.
- The device sends the requested bytes rounded up to 16 MiB, then stops; the host reads what it
  needs and sends `0x15`.
- Throughput: continuous up to 250 MB/s (16 channels at 125 MS/s, 2 channels at 1 GS/s; 32
  channels at 50 MS/s = 200 MB/s). Faster settings (32 x 100 MS/s, 16 x 200 MS/s) delivered about
  265 MB/s with gaps that the data does not reveal. USB 2 not measured.
- One discontinuity was seen in about 900 streams at 32 channels and 50 MS/s (2026-12-06): two
  periods of a 3 kHz channel were off by more than 335 samples. 120 repeats (60 idle, 60 with the
  host under CPU and disk load) showed none, and the stream has no counter, so the driver cannot
  detect one.
- With a trigger the stream starts at the trigger; the position is not used. Measured (2026-12-06),
  the start is not exact: the first sample is 11 samples before the rising edge at 1 MS/s and
  18-23 before it at 10 MS/s.
- After a stop the device keeps sending for a while. A capture started right after a 32-channel
  50 MS/s stream read the old stream's tail as its own data. Draining until the device had been
  quiet for 500 ms fixed it (measured 2026-12-06).

## Trigger (`0x13`, 301-byte body)

Layout (written, captured): body 6 = number of levels; body 13-28 continuous flag per level;
body 29-44 count per level; body 45-300 sixteen levels of sixteen bytes, two 4-bit codes per byte.
Codes (written, measured): low 0, high 1, disabled 2, rising 3, falling 4, any edge 5.

Measured:

- A level's sixteen bytes run from channel 31 down to channel 0: the **last** byte holds channel 1
  (high nibble) and channel 0 (low nibble) **(corrected)**. The first driver put channel 0 in the
  first byte, which is channel 30.
- The trigger waits only when the setup's trigger position (bytes 16-17) is not zero; with zero
  every condition, even an impossible one, completes at once **(corrected)**.
- The position is in tenths of a percent of the sample count: 10 = 1 % put a rising edge at
  sample 10,003 of 1,000,000, 778 at 778,002, 999 at 998,996. The edge lands 2-20 samples after
  the computed index.
- Rising, falling, low and any edge fire as named; high fires at once on a high input. Levels fire
  in order: level 0 = CH1 rising then level 1 = CH0 falling put CH0's fall at the position.
- A three-level chain (CH0 rising, then CH1 rising, then CH2 falling) fired; the CH2 falling edge
  was 8 samples before the reported trigger sample (2026-12-06).
- The triggered edge lands a few to a few dozen samples after the reported trigger sample: at
  1 MS/s with a 1 Hz source, positions of 1 %, 50 % and 99 % put the edge at +51, +43 and +3
  samples (2026-12-06).
- Conditions on channels that are not captured work (CH3 rising with only CH0 and CH1 captured).
- The trigger works in Stream too.
- A `0x15` stop ends a waiting trigger; the next capture runs normally.
- The per-level count works (measured 2026-12-06): at 100 Hz, counts of 50, 100 and 200
  delayed the trigger by 0.5, 1.0 and 2.0 s, one source period per count; the first match after
  a setup adds about one period.
- The continuous flag, as the driver sends it (body byte 13 + level = 1), did **not** keep the
  trigger on level 0 (measured 2026-12-06): with level 0 = CH0 rising marked continuous and
  level 1 = CH1 rising, the trigger fired at CH1's rising edge in three runs out of three, as
  without the flag. Whether the byte or its meaning is wrong is unknown.

## Threshold (written, measured)

One shared level, signed hundredths of a volt in setup bytes 10-11. Measured with the 3.3 V PWM:
3.00 V reads the signal cleanly, 3.40 V only its overshoot, 4.00 V nothing but spikes, -1.00 V all
high; preset 1 with 4.00 V behaves like preset 0, so the hundredths decide. The written presets
(1-7 = 5v0 ... 1v2) are command codes. Range -5.00 to +5.00 V.

Measured with the Arduino's DAC on IN16 (2026-12-06): the 0.01 V step is real, not the manual's
0.1 V. A 1.435 V input flips between 1.43 V and 1.44 V; a 2.395 V input between 2.39 V and
2.40 V. The absolute error is within the DAC's own reference error (about 4 %, the 5 V rail).

A threshold change takes effect 1024 samples into the capture (measured 2026-12-06): the first
1024 samples still use the previous threshold. At 1 MS/s that is 1.024 ms, so a threshold sweep
needs captures much longer than that; with shorter ones it reads the setting before it.

## PWM outputs (`0x17`) (captured, measured; corrected)

- Body `<channel> <frequency Hz, u32 LE> <duty %> 00 00 00` **switches the output on** with that
  frequency and duty. The channel byte alone **switches it off** (the output reads low). The first
  driver had these the other way round.
- Channel bytes: PWM0 `0x10`, PWM1 `0x11`, PWM2 `0x12`, PWM3 `0x13`.
- The vendor app's PWM0 frames (captured) match: `10 e8 03 00 00 32 00 00 00` (1 kHz, 50 %) and
  `10`.
- Range 1 Hz to 20 MHz, 3.3 V (written). Measured from 5 Hz to 20 MHz (20 MHz exactly, 3.333333
  MHz as a 300 ns period); duty 0 holds low, 100 high; the four outputs run phase-aligned.
- A capture setup restarts the outputs' phase (measured 2026-12-06): an instant 2.5 s capture of
  a 1 Hz output shows the first high phase 2.9 ms short and every later period exact, and the
  same phase in every capture. A trigger on such an output therefore waits one full period.
- `0x17` with body `14` at the vendor app's start-up is not a PWM command; its purpose is unknown.

## Unknown

1. The trigger's continuous flag: sent at body 13 + level, but it has no visible effect (above).
2. The start-up `0x17 14` frame. (The `0x87` MCU packet is now explained: it is a status-light /
   "ready" command with a one-byte argument, from the firmware study in
   [FIRMWARE.md](FIRMWARE.md) / [mcu-firmware.md](mcu-firmware.md). The driver does not send it.)
3. Setup bytes 0, 3 and 4 (constant in every capture).
4. The Loop and Roll methods (byte 2 values other than 0 and 2).
5. Stream over USB 2 and its rates.
6. The DLA-16 Plus identification reply (expected `DL16`, not measured).
7. Why the Buffer filler exists. Its timing by capture length is measured (above); the exact
   quiet time the device needs after it is not.

## Sources

- [FNIRSI DLA-32 Plus written description](https://raw.githubusercontent.com/sigrokproject/libsigrok/915aacd4ebcf921a4a9d113c2a31310f074a0b57/contrib/fnirsi-dla32.md), libsigrok PR #311.
- [libsigrok PR #311 discussion](https://github.com/sigrokproject/libsigrok/pull/311), the packet-framing and advanced-trigger comment (issuecomment-6406387974) and the threshold mapping (issuecomment-6391905845).
- Our Frida trace of the macOS DLA-Logic 1.0.1 app's libusb writes (2026-12-02/03), in
  `../fixtures/` and [usb-spike.md](usb-spike.md). No vendor software was decompiled,
  disassembled or read.
- Our measurements on Windows 11 (2026-12-03) with the driver's examples `dla_lab` and
  `dla_check`, PWM0-3 wired to IN0-3.
- The official DLA-16/32 (Plus) update package V1.0.2, provided by the maintainer on 2026-12-06
  and studied locally; the facts are in [FIRMWARE.md](FIRMWARE.md). The binary stayed outside the
  repository.
- The [EEVblog thread](https://www.eevblog.com/forum/testgear/fnirsi-dla-16-plus-dla-32-plus-logic-analyzer/)
  for the public reports of the FPGA and flash parts and the DLA-16 capabilities. Prose only; no
  code or third-party firmware source was opened.
- [Pango Logos Family FPGAs Configuration, UG020005 V2.3](http://www.pangomicro.com/en/uploads/87196503_1711095867.pdf),
  for the bitstream format, the `AA` configuration bus-width marker and the device ID table.
