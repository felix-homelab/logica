# Saleae Logic Pro 16: protocol facts

Every fact below names its source. "Observed" means our own measurement on the connected device
and on the vendor app on 2026-12-05; the method and the allowed sources are in
[PROVENANCE.md](PROVENANCE.md). Nothing here is inferred into a byte: where the wire format is not
known, it says so.

## USB identity

From our own descriptor probe ([../fixtures/descriptors-2026-12-05.txt](../fixtures/descriptors-2026-12-05.txt)):

| Field | Value |
|---|---|
| idVendor / idProduct | `0x21a9` / `0x1006` |
| bcdUSB | `0x0300` (USB 3.0) |
| bcdDevice | `0x0000` |
| Link speed | SuperSpeed, 5 Gb/s |
| iManufacturer / iProduct | "Saleae" / "Logic Pro" |
| iSerialNumber | "SERNUM" (as enumerated; the vendor app calls the model "Logic Pro 16") |
| bMaxPacketSize0 | 9, the USB 3 exponent for 512 bytes |
| Configurations / interfaces | one / one, vendor specific (class `0xff`, alternate 0) |

The three bulk endpoints, from the configuration descriptor:

| Address | Direction | wMaxPacketSize | USB 3 bMaxBurst | Per service interval |
|---|---|---|---|---|
| `0x01` | OUT | 1024 | 0 | 1 KiB |
| `0x81` | IN | 1024 | 0 | 1 KiB |
| `0x82` | IN | 1024 | 15 | 16 KiB |

There is no isochronous or interrupt endpoint and no alternate setting.

## How the vendor app drives it

Observed with our own IOKit interposition on Logic 2.4.50 (macOS 26, arm64); it logged only the
arguments the app passed to IOKit. The app uses the IOUSBHost user clients: an
`IOUSBHostDevice` client for the device and descriptors, and an
`IOUSBHostInterface` client for pipe I/O. Its own pipe-properties calls give the pipe
numbers: pipe 1 is `0x01`, pipe 2 is `0x81`, pipe 3 is `0x82`.

On connecting the app, in order:

1. It opens the device and the interface, reads the descriptors and the pipe properties.
2. It uploads an FPGA bitstream to the device. The app's own log says
   "Bitstream download took 2.29 seconds, over 410 sections" on every run that reached ready; the
   trace shows the section writes as 1024-byte bulk writes on `0x01`.
3. It reads back a firmware build string ("Logic Pro Firmware Compiled Oct 25 2022 16:42:01"), a
   64-bit device id and a hardware revision ("10.0.0"); the app's own log prints all three.
4. It applies the saved device settings: sample rates (the saved preset is 6.25 MS/s digital and
   1.5625 MS/s analog), a digital threshold ("1.2 Volts") and the enabled channels; the app's log
   prints these as device operations.
5. During a capture, samples arrive on `0x82`; the app submits reads of 212,992 bytes
   (208 KiB) and consumes them as they complete.

The app stores device calibration as JSON under
`~/Library/Application Support/Logic/calibrations/` on macOS, one file per device; that is
user data on the machine and is not part of this repository.

## The command channel, as far as it is known

Transactions on `0x01` (writes) and `0x81` (reads) were observed with lengths
from 1 to 1024 bytes. The recurring shape is:

- one or more short writes, then a one-byte write of `0x00`, then a one-byte read (a
  status byte);
- some reads have the same length as the write just sent; the 1024-byte writes seen in the
  connect sequence carry the bitstream sections (the app reports 410 of them).

A 128-byte write from the connect sequence was captured whole. Read as little-endian 32-bit
words (our own traffic; no vendor payload is in it):

`
+0    a0 8c b7 e6   3870788768    +0x40  14 3c 8d 6a   1787640852
+4    74 00 00 00          116    +0x44  01 00 00 00            1
+8    06 00 00 00            6    +0x48  3a 00 00 00           58
+12   00 00 00 00            0    +0x4c  01 00 00 00            1
+16   02 00 00 00            2    +0x50  8b 3c 8d 6a   1787640971
+20   01 00 00 00            1    +0x54  01 00 00 00            1
+24   08 bd 22 4e   1310899464    +0x58  a3 3c 8d 6a   1787640995
+28   df 61 06 00       418271    +0x5c  01 00 00 00            1
+32   13 92 06 00       430611    +0x60  0b 00 00 00           11
+36   00 00 00 00            0    +0x64  00 00 00 00            0
+40   00 00 00 00            0    +0x68  b8 d2 82 68   1753404088
+44   00 00 00 00            0    +0x6c  01 00 00 00            1
+48   00 00 00 00            0    +0x70  e0 95 9e ea   3936261600
+52   00 00 00 00            0    +0x74  74 00 00 00          116
+56   00 00 00 00            0    +0x78..0x7f            0
+60   00 00 00 00            0
`

The four-byte first word differed in every session; here the next word is 116, where an 8-byte
write from another session had 124. The small integers and the counters recur. Its 128-byte
response is high-entropy.

Two things in that record can be read:

- **The 64-bit word at offset 24 is the host's wall-clock time in microseconds since the Unix
  epoch.** `08 bd 22 4e df 61 06 00` is 1,796,461,576,764,680 us, which is 2026-12-05
  09:06:16 UTC, the second the trace was taken. The record therefore carries host time; the later
  pairs of a 32-bit word and `01 00 00 00` are consistent with timestamped events but are
  not identified.
- **A 32-bit word at the end of the six- and eight-byte writes of the connect phase is constant
  within one session and differs between them**: 124, 116, 118, 120 and 116 in five sessions. The
  same word appears at offsets 4 and 108 of this 128-byte record. Whether it is a timeout, a
  handle or a session id is not known.

The record is not a capture configuration: it appears in the connect phase and carries host time
and counters. If the sample rate and channel settings are sent at all, it is in the
capture-start writes below; those were not read either.

The same action does not give the same bytes on another session: the first five-byte write after
the interface opens was, in four separate launches, `b6 34 c1 d1 a6`,
`56 48 f1 4a de`, `a5 07 dc 53 89` and `37 9d 35 95 15`; the values the app was
applying at the time (the digital rate 6,250,000, the analog rate 1,562,500, the channel count)
do not appear anywhere in the dumped writes. Whatever the encoding is, it is not a plain record,
and no allowed source describes it.

## The configuration writes are word-chained, and their fields can be read

Earlier the 45-, 33- and 18-byte configuration writes looked like random bytes that changed on
every message. That was the chaining, not a cipher.

Each message begins with a random 4-byte word and continues with 4-byte words, each byte of a
word being the plaintext byte XORed with the byte at the same position in the previous word.
Undoing that on the 33-byte write gives a plaintext that is **identical in two different app
sessions for the same settings**, except for the first byte and the first word:

| digital / analog | plaintext words after the first |
|---|---|
| 6.25 MS/s / 1.5625 MS/s | `80 88 0c 09`  `00 0e 00 0e`  `00 0c 23 1c`  `00 01 30 17`  `00 11 10 01`  `06 14 02 1f`  `07 1d 02 06`  `41` |
| 125 MS/s / 6.25 MS/s | `88 88 0c 09`  `00 0e 00 0e`  `00 0c 0b 1c`  `00 01 08 17`  `00 11 02 01`  `06 14 08 1f`  `07 1d 0a 06`  `09` |
| 250 MS/s / 12.5 MS/s | `a0 88 0c 09`  `00 0e 00 0e`  `00 0c 07 1c`  `00 01 04 17`  `00 11 01 01`  `06 14 0b 1f`  `07 1d 0a 06`  `05` |
| 6.25 MS/s / 1.5625 MS/s, D0 only | `80 88 0f 09`  `00 0e 01 0e`  `00 0c 01 1c`  `00 01 04 17`  `00 11 04 01`  `00 14 01 1f`  `01 1d 01 06`  `81` |

The fields that change with the rate (the byte at the third position of words 3 to 7 and the last
byte) are the same in both sessions. The first byte (`80`, `88` or `a0`) also appeared as
`88` for 6.25 MS/s in one session, so it is a flag or a random byte, not a rate field. The
`00 0e 00 0e` word and the `88 0c 09` part of the first word are the same for every rate.

The 18-byte write also decodes to a mostly constant plaintext, `XX 88 09 07 02 12 0d 0b 10 16 05 1e 09 19`,
with the first byte varying (`81`, `a9`, `a1`, `89` in the captured messages). It is a companion
command whose content does not depend on the sample rate.

The 45-byte write does **not** decode this way: its first plaintext words are constant, but the
rest changes even when the settings are the same. It may carry per-message random data or use
another scheme; it is not read yet.

The handshake writes and the two-byte start command also differ in every app launch:
`64 c6 8b de ce` and `96 cb` in the one-channel trace against `75 f7 fb 48 a2` and `57 f5`
earlier. The app works with the values it generates, and a byte-for-byte replay of a captured
session also works, so the device does not require a fresh challenge.

So the configuration channel is not keyed with a secret: the first word of each message is a
seed, sent in the clear, and a driver can build these writes once the command framing and the
rest of the bring-up are understood. That is not capture support yet: the connect handshake,
the bitstream upload and the stream format are separate, and the FPGA bitstream is Saleae's.

## The session can be replayed

On 2026-12-05, after a power cycle (the device had just enumerated as the Cypress bootloader and
the app had loaded it), our own libusb tool replayed the app's connect conversation and the
device's answers were **byte for byte the same** as the app's session:

| our write | device's answer |
|---|---|
| 5 bytes [[BT]]75 f7 fb 48 a2[[BT]], 3 bytes [[BT]]86 cd 28[[BT]] | [[BT]]60[[BT]] (1 byte) |
| 2 bytes [[BT]]c5 6f[[BT]] | the same 128-byte record the app received |
| 8 bytes [[BT]]42 fe 3c fe 45 f9 07 7f[[BT]] | the same 8 bytes |
| 8 bytes [[BT]]45 91 11 94 62 96 24 15[[BT]] | the same 6 bytes |
| 2 bytes [[BT]]95 67[[BT]] | [[BT]]15[[BT]] (1 byte) |

The tool then replayed all 410 bitstream chunks (1024 bytes each, a one-byte ACK after each) and
the app's startup with the app's own timings: gaps of about 5 ms between chunks, 0.1 to 1 ms
between the small writes, 23.8 s in all, with no error. The 5-byte write is therefore not a
challenge that binds the session to the app: the same bytes give the same answers, and the
bitstream upload is a plain sequence of chunks with a one-byte ACK.

**Reading the stream.** Reading `0x82` only returns data when the read is queued before the
last start write. With that order the device returned one 212,992-byte buffer; in the replay's
buffer every 4-byte word was `00 00 82 02` (53,248 times, and the only byte values were 0x00,
0x82 and 0x02). That is the idle pattern the device sends when the acquisition is not running, or
a quiet input; which one is not established.

**The app's stream read.** The tap also shows how the vendor app reads the stream: one
`IOConnectCallAsyncMethod` with selector 6 on pipe 3, seven scalars
`[3, 0, 1000, 1000, <buffer>, 212992, 0]`, i.e. a 212,992-byte asynchronous read with a 1000 ms
timeout, and the next one issued about 34 ms later from a buffer 0x38000 further on. That is why
the read has to be pending: the app keeps one outstanding all the time.

**The app's own capture.** With the same device and no signal connected, the vendor app's capture
runs (Live, 37.4 MB of buffer after a few seconds) and shows D0 and D1 low and A0 and A1 at 0 V.
So the device streams to the app and the inputs are quiet in that run.

**A real capture without the app.** Starting the capture in the vendor app and killing it with
`SIGKILL` (so it cannot stop the device) leaves the device streaming; a direct `0x82` read then
returns a real 212,992-byte buffer instead of the idle pattern. The buffer is 52 blocks of 4096
bytes and has a 26-byte periodicity of about 0.26 to 0.31. In the idle buffer every block starts
with eight zero bytes; in the signal buffer some blocks start with `ff ff ff ff 00 00 00 00`, so the
4096-byte blocks are USB transport framing, not a protocol header.

**The stream carries the signal.** With the FNIRSI DLA-32 Plus PWM0 (1 kHz, 50 %) wired to D0 and
its channel-and-parameters frame sent — the channel byte alone switches the output off — the same
capture has **160 distinct byte values**; with the output off it has **18**. At 10 kHz the buffer
has 174. The block headers and the 26-byte periodicity stay the same, so the signal is inside
those blocks and the stream is signal-dependent. The encoding of the samples in the blocks is not
decoded yet; the next step is to compare the 1 kHz and 10 kHz buffers' records against the known
waveforms.

**The digital-only stream.** With only D0 enabled in the app's saved preset the 212,992-byte buffer
is the clean form: bit-packed samples, eight per byte, most significant bit first, 1 = high. A
1 kHz / 50 % signal on D0 gives runs of `0xff` and `0x00` about 1,562 bytes long and rising edges 3,123 to
3,131 bytes apart, which at eight samples per byte is **24.99 MS/s**. The same signal with the app's
digital setting at 250 MS/s instead of 6.25 MS/s gave the same run lengths (the same 24.99 MS/s), so
the stream rate did not follow those two settings; whether the app applied the 250 MS/s setting is
not verified. The transition bytes fix the bit order: `0xe0` is three high samples then five low.

**Two digital channels.** With D0 and D1 enabled the same capture changes shape: the buffer has a
4-byte period (26,353 runs of four bytes), every bit position is high half the time, and each of
the four byte lanes shows runs of about 390 bytes. The app's display in that run showed only D0
and the 2 kHz signal on D1 was not confirmed, so the two-channel layout is an observation, not a
fact yet.

**The FPGA and its bitstream.** The bitstream images are embedded in the installed application's
native library (`Contents/Resources/macos-arm64/libgraph_server_shared.dylib`) as Lattice .bit
files: a text header, then the data. The Logic Pro 16's header names
`Logic_Pro16_Top_ADS528x_lse_impl1.ncd`, the part `LFE5UM-25F-8CSFBGA285` (an ECP5), 4,476,704
configuration bits and bitstream CRC 0x36E3; the file offset is 47,282,117 and the image region is
358,142 bytes. The Logic 8 and Logic Pro images are next to it with the same header shape.

The library embeds **14 images**: Logic 8, Logic Pro and Logic Pro 16 designs for ECP5 parts
LFE5UM-25F-8, LFE5UM5G-45F-8, LFE5U-45F-6/7, LFE5U-12F-7, LFE5UM-25F-7, LFE5U-25F-8 and
LFE5U-25F-7. Each header carries the design name, the part, the bit count and a bitstream CRC
(for the Pro 16 images: 0x36E3, 0x74EF, 0x13F5, 0x663B, 0x82CB, 0xE2C7). The application selects
one from the part the device reports.

The 410 wire chunks are **not** that image under the transforms tried: the raw image, its
bit-reversed bytes, byte swaps, an XOR with 0xff and the word chain that decodes the configuration
writes all failed to match. More importantly, **the chunks differ from one app launch to the
next**: the first chunk began `5e 2e f1 54` in one session and `99 f8 49 74` in another for the same
device and image. The wire is therefore keyed or obfuscated per session (7.996 bits per byte
against 7.663 for the image data), not a fixed transform of the embedded image. The FPGA header
says `Security: Off`, so the bitstream itself is not FPGA-encrypted; the transform belongs to the host
and transport. The FX3 firmware image has no AES, ChaCha or other standard cipher constants, so a custom scheme
is likely. The host library does contain an ARMv8 AES-GCM module (a banner at file offset
15,047,200 and no AES S-box, which fits the hardware AES instructions), but it sits next to an
embedded RocksDB with encrypted filesystem support, so it is at least as likely to be the
database's cipher as the device's. The transport transform is not decoded; the owner has allowed
a study of the host loader and the firmware for it (2026-12-05).

**The loader, traced.** With Frida attached to the renderer process (the process that loads
`libgraph_server_shared.dylib`), the memory monitor caught the loader reading the image and a
`memcpy` hook showed how it moves it: the image data is copied in **1020-byte pieces** (source offsets
0x2EB89E1 + n × 0x3FC for the LFE5U-45F-7 image) into working buffers, and the upload then writes
1024-byte chunks, so each chunk is one piece plus 4 bytes that are not yet explained. Two byte-wise
obfuscation loops sit at library offsets 0x118B95C (encode: a chain of XORs, subtractions and
additions with the constants 0x54, 0x9b, 0x2b, 0x35, 0x5a, 0x38, 0x45 and 0x50, carrying the
previous original byte) and 0x118B9BC (the inverse). Applying them to the pieces with their fixed
initial state does **not** reproduce the wire chunks, so either another transform sits between the
copy and the write, or the state they start from is session-derived. The write path was traced next: the 1024-byte chunks are written from a **separate buffer** (a
pool of pages, for example 0x77a22d6000), not from the buffer the image piece was copied into,
and the transport function at library offset 0x1186760 copies that buffer just before the
`IOConnectCallScalarMethod` write. So a transform sits between the 1020-byte plaintext piece and
that write buffer, and its output is what we captured as the wire chunks. The memory monitor is
one-shot per page; re-arming it caught the fill: the wire buffer is written by the encoder at
library offset 0x118BA18 (called from 0x11866D0, which the command framing function at 0x24F0C0
calls). That function copies the input, applies the byte transform above (the scalar loop at
0x118BBD0 and a table-based fast path that loads a 128-byte table from 0x16DA000), and sets the
**first output byte from a carried state** (`and 0xd7; orr 8` and an XOR with the previous state). Its
state is not the fixed one we assumed: applying the transform to the traced input offset
(image + 0x3FA) with 0x54/0x9b does not reproduce the wire, so the state bytes it starts from are
the remaining unknown, most likely derived from the session.





**The transform, read from the pairs.** Hooking the encoder at 0x118BA18 and dumping its input and
output for three chunks gives the transform directly: the input is the command frame
`7f fc 03 <id> <flag>` followed by the 1018-byte image piece (the first chunk's payload starts with
the Lattice header text), and the output is a 1024-byte chunk whose **first byte is a header** and
whose remaining 1023 bytes are the input XORed with a **four-byte repeating key**:
`out[1+i] = in[i] XOR key[i mod 4]`. The three keys of one launch were `3e 6c 83 de`,
`25 79 e5 4d` and `23 14 e9 4e`, so the key changes per chunk; it is not the fixed byte-chain in
the scalar loop, which must serve another command. The key is the **first word of the encoder's session object** (passed in x3), **rotated left by one
byte** (state[1..4] + state[0]); the object's first word is replaced for every chunk. Twelve
consecutive states from one launch were 4b9654f, 52a2b567, 34d05cbf, e68e9f1c, bbd38527, 0df3f106,
954be665, a14981fe, 09664ee0, 7a3a488f, ab819557 and 63425a70. They match no standard LCG,
xorshift32 or splitmix32, so the state is a session PRNG or key schedule seeded from the
handshake. The object is an **`OsxUsbDevice`** (resolved from the vtable at 0x34C4FA8 and its typeinfo
0x34C5028): the function at 0x118666C is a virtual method of that class, it receives the object in
x0 and calls the encoder with `x3 = object + 0x5c`. So the word is the USB transport object's field, not
a session key from the handshake. Another method of the same class, at 0x11862D0, sets it: it takes
a four-byte value (from the vector built just before), passes it and the field at object+0x58 to
0x118C51C, and stores the result's first word. The encoder reads it at 0x118BCD0 for the chunk's
first byte. The transport method at 0x11868B4 is the real per-command sender: it calls 0x118C294 with the
buffer, its length, and `object + 0x5c`. That function has two modes: with its first argument at most
1 it applies the byte-chain transform (the same constants 0x54/0x9b/0x5a/0x35/0x2b), and with a
larger argument it **XORs the buffer with the state** using a vectorised table — this is the wire
transform we derived from the input/output pairs, confirmed in code. The setter at 0x11862D0
generates the state: it allocates four bytes and loops up to six times calling 0xe7ed20 (a random
source) until it returns 1, then derives a five-byte value with 0x118C51C (using the field at
`object + 0x58`) and stores the raw four bytes. So the state is a **per-command random token**; how the
device learns it (which header carries it) is the remaining transport question, and the five-byte
session layer outside the encoder's frame. Once it is known the upload can be produced from the
image alone.

**The command key and its schedule.** The state at `OsxUsbDevice + 0x5c` is a 32-bit key. Every
command payload is XORed with it from byte 0 (its little-endian bytes repeating), and after the
command the key is replaced. The replacement is fully known and implemented in the protocol crate
(`key_step` and `key_update`): the step is

`low = s; mixed = (s ^ (s >> 1)) ^ (low >> 21); top = (low & 0x80000000) ^ ((mixed & 1) << 31);
step = top | (low >> 1)`

and one command runs `(s & 0x1f) + 0x23` steps. It was established by calling the transform at
0x118C294 directly with known states and by hooking it in the live app: all thirteen measured
transitions match, and the 1-byte commands and the 1024-byte chunks use the same schedule. The
initial key comes from the setter at 0x11862D0: it generates four random bytes, derives a five-byte
value with 0x118C51C and sends that to the device, then stores the four bytes as the first key. The device therefore learns the initial key from the five-byte command.
The first byte b0 is the payload's first byte XORed with a checksum of the session field at
`object + 0x58`. The library's constructor at 0x118D728 hardcodes that field (and initially the
state) as the 32-bit value **0x354B248E** (`mov w8, #0x248e; movk w8, #0x354b, lsl #16` stored twice at +0x58),
while at runtime the field reads **0x354B0C8E** (the low half differs by 0x2800), so something after
connect updates the low half — a model or version mask. The token command's base is exactly the
constructor constant rotated right by one byte: rotr8(0x354B248E) = 0x8E354B24, and C = byte 0 XOR
byte 1 of the runtime field (0x8E XOR 0x0C = 0x82), which matches the forced-token runs with this
unit: a run with T = 0x11223344 and (object + 0x58) = 0x354B0C8E sent `e2 60 78 17 9f`.

So for this app version and this unit the whole five-byte command is
`[payload[0] XOR 0x82][0x8E354B24 XOR T]`. Both constants come from the app (one literal, one
updated field); deriving the runtime field generically is the remaining question, and the
128-byte handshake response does not contain it verbatim.

**The whole command stream decrypts.** Applying the key schedule to a captured session in the order the
transfers happen decrypts it end to end. The first write of a launch is the five-byte token command
(it is not keyed); its payload gives T (bytes 1-4 XOR 0x8E354B24). From then on **every transfer,
write or read**, is keyed with the current key and the key advances one `key_update` step after it;
sleeps do not count. On the captured 250 MS/s session this decrypts all 410 chunks to
`[one byte][7f fc 03 ...]` with the Lattice header text in the first chunk, and the small commands to
their plaintext headers (`80 80`, `81 81`, `a0 80`, `a9 81`, and an 834-byte command whose plaintext is
`57 7f 3e 03 ...`). The byte before the `7f fc 03` frame varies per chunk (0x57, 0x7f, 0x5f, 0x77 in the
samples) and is part of the per-command framing: it is the frame's first byte 0x7f masked with
0xd7 and then bit 5 and bit 3 set or cleared, exactly the encoder's first-byte code at 0x118BCA8.
The round trip is exact: decrypting and re-encrypting every one of the 488 writes of the captured
session with this model reproduces the captured bytes, so the model is validated byte for byte.

The plaintext session itself is now readable: five small handshake commands (`55 7d 55`, `8b 8b`,
two eight-byte commands, `76 7e`), the 410 frames, and after the bitstream a configuration and bring-up
sequence of 73 commands with command headers `80 80`, `81 81`, `88 80`, `a0 80`, `a1 81`, `a8 8c`, `a9 81` and
`8c 8c` (many of them `a0 80 03 03 RR 04 VV 05 WW` register/value triples), an 834-byte command
`57 7f 3e 03 ...`, and a 45-, 33- and 18-byte command near the end. What each of those does is the next
layer; the bytes are all here. So the upload, the configuration and
the bring-up sequence are all recoverable from our own captures; what remains is what the plaintext
bring-up commands mean and how the frame's first byte is chosen.

**What the engine transport needs for this device.** Two integration facts, found on hardware:
a bulk IN transfer with a buffer smaller than the endpoint's max packet (1024) fails on macOS, so
replies are read with 1024-byte buffers and the returned data is the reply; and the reply read is
queued **before** the command is written — the device answers a read that is already waiting, while a
read submitted after the write can time out. Both hold for the 3/2/8/8/2 handshake commands and the
frame acknowledgements.

**The capture keeps running with periodic commands.** A replayed session that stops at the start streams
the idle pattern, and the tap shows why: during a live capture the application keeps exchanging small
commands around the stream reads — a 6-byte status command, a 36-byte reply, a 13-byte configuration
command (the same `84 8c / 8c 8c` sequences), a 1-byte acknowledgement, repeating. Decrypting a
full tap log with the key schedule gives those commands' plaintexts (they match the captured
configuration commands), and the decryption stays correct until the first stream read, then diverges:
**the 212,992-byte stream reads advance the key too**. So the capture loop is recoverable, and a replay
has to send it (with the key advancing on every write and read, stream reads included) rather than
stop at the start.
**A session with our own token.** A tap capture of the application forced to use T = 0x11223344 gave the
whole session's plaintext with the flags that session used (the configuration commands start 2f, not
0f). Replaying that template with our tool and the same token completed **all 927 transfers with zero
errors** — so a generated token can be used for a full session once the command flags come from a
session with that token. The device's replies are token-dependent: the first reply was 0x56 in that
session against 0x60 with the application's own token, and the 128-byte response differed too. The
start command's exact form is still open (our 0x14 0x3c start was not acknowledged in that session),
and with it the capture loop and the stream.

**Cold start and a full session with our own tools.** On a device booted by **our firmware loader** (no
vendor application), the application's token with C = 0x82 ran the entire 974-transfer session through
our replay tool: the 0x60 handshake byte and the 128-byte identification came back, the upload and
configuration completed with zero errors, the start was accepted (ack d1 c3), and the stream read
timed out with no data. That validates the loader, the session construction, the checksum choice on a
loader-booted device (C = 0x82 — the field is the updated 0x354B0C8E at boot, not the constructor
value) and the key schedule end to end. The application retries the five-byte token command when the
session does not start (a wedged device showed five token writes in a row), which is also how a
driver should treat a token that is not acknowledged by the first command.

**Hardware validation of the key schedule.** Our own re-encryption of the captured session, built only
from the decrypted plaintext and the key schedule, ran end to end on the device: with the
application's own token (75 f7 fb 48 a2, T = 0x2c7db0d3) all 974 transfers, the start command and
the queued stream read succeeded and the device streamed 212,992 bytes. The stream was the idle
pattern (00 00 82 02 repeating), so the acquisition itself is not started by the replayed session
yet — that is a capture-configuration layer on top, not an encryption problem. A session with our
own token (T = 0x11223344, b0 = payload[0] XOR 0x82) breaks after the first two handshake commands
and then times out; whether the device validates more of the token or requires its previous session
to be reset first is not yet isolated (the clean test needs a firmware-reloaded device).

**A real capture.** Replaying the session template up to the start with our token (T = 0x11223344,
C = 0x82) and then sending the real two-byte start gave: the token accepted, the 0x56 handshake reply,
the 128-byte response, 972 transfers with zero errors, the start **acknowledged** (b7 21) and the
stream read returning **212,992 bytes of changing data** — not the idle pattern. That is the first
capture produced entirely by our own session construction. The bytes are the mixed stream for the
preset's enabled channels (analog included), so the digital-only packing measured earlier does not
apply to this buffer; decoding it per channel set is the next layer.

**The configuration mapping, what is known.** The 33-byte configuration write carries the rate in six
bytes (positions 14, 18, 22, 26, 30, 32 after undoing the word chain); captures at 6.25, 125 and
250 MS/s pin the triples shown in the protocol crate's tests. The channel set is encoded in the
surrounding register writes (the `a0 80 03 03 RR 04 VV 05 WW` triples and the 834-byte table), and the
D0-only and four-channel sessions differ there: their configuration sequences share the first 27
writes and then diverge in the channel-specific register sequences (77 writes for D0-only against
72 for four channels), with the start value differing too (`09 1b` against `66 a2`). A third capture (D0+D1 at
6.25 MS/s) has 82 configuration writes and start `9d 96`. Comparing the three templates shows the
**834-byte table and the register sequences are identical across the configurations** — only the
polling count (timing) and the **two-byte start** differ (`09 1b`, `9d 96`, `66 a2`). So the channel
set and rate are carried by the start command alone in these captures, which narrows the mapping to
the meaning of those two bytes. The start command is configuration
dependent as well (`09 1b` for D0-only, `66 a2` for the four-channel preset).

**A wedged unit does not answer EP0 either.** With the command channel stuck, vendor control requests to
the running firmware (0xA0 with wValue 0 or 0x00F0, no data) time out, so no host-side request jumps the
unit back to the bootloader. Only a physical replug (or the rare reset that lands in the bootloader)
recovers it; this is why every capture attempt must start from a cold boot.

**A live capture reads its data asynchronously.** During a capture the application issues
`IOConnectCallAsyncMethod` with selector 6 and a seven-element scalar array: pipe 3, two timeout-like
values (`1000`), a shared buffer address, and a length of 212,992 — one stream read per call. The
buffer the device fills is not the raw stream: its first bytes are pointer-like fields
(`7e 46 ba 76 …`, `6f ba 76 …`) followed by data and app text, so the sample region sits behind a
descriptor that still needs decoding. The synchronous `0x82` bulk reads seen in the keyed replay are
the other stream access path.

**The configuration does not depend on the preset.** A tapped session with the four-channel mixed
preset (A0, D0, A1, D1 at 6.25 MS/s) carries exactly the same 46 configuration commands and reply
lengths as the digital-only session; the preset's channels and rates are not encoded in the
configuration sequence. A driver therefore needs one configuration sequence for both streams and
only the stream decoder differs.

**The mixed digital+analog stream has a 32-byte block: 12 digital, 12 analog, 8 zero.** A
four-channel capture (A0, D0, A1, D1 at 6.25/1.5625 MS/s) begins with eight zero bytes, then repeats
a 32-byte block whose positions are fixed by their statistics: bytes 0–11 vary only among the digital
transition values (`fd`, `df`, `fc`, `cf`, `ff`) across thousands of blocks — the digital channels'
bit-packed samples; bytes 12–23 form four three-byte groups, each packing **two 12-bit samples** (24 bits): the
low 12 bits and the high 12 bits. Decoding a capture gives alternating values — one channel varies
slowly (`0xe11`–`0xe22`) while the other sits near full scale (`0xffe`, an unconnected input) — so the
groups interleave the two analog channels, four samples each per block. With the block rate of ~65
per millisecond this fixes the analog rate at 6.25 MS/s ÷ 12 (≈520.8 kS/s per channel), matching the
preset's declared 1.5625 MS/s as three such channels. Bytes 24–31 are always zero.

**Replies travel on a pipeline of reads.** The device answers the **oldest read pending** when it
processes a command that has a reply; the trace shows the first reply arriving on a read submitted
before the token and the second on a read submitted after the first command. The application keeps
reads in flight, so a configuration with two writes and one read (the captured `W 5, W 3, R 1`
groups) shifts which command a later read belongs to, while the **number** of replies and reads stays
the same. A driver therefore tracks the reply count, not a rigid command-reply pairing: one read
collected per reply-producing command keeps the key schedule aligned even when the pairing shifts.

**Every read is submitted with a one-byte request write.** The tap shows the application writing a
single `00` on the response pipe before each reply is read (`XFER-OUT pipe=2 len=1 head=00` then
`XFER-IN pipe=2`). The read-request write is not part of the key schedule's wire traffic (only the
write and the reply advance it) but it does tell the device that a reply buffer is coming.

**The token is drawn from the application's random source.** The startup code calls the random
source six times into a four-byte buffer (retrying on failure), then mixes the value through the
session-checksum function (whose constant is the `0x354B...` field), and stores it for the token and
the first key. Forcing that random call is what let every captured session use a known token.

**Application instrumentation notes.** The application's USB writes travel through
`IOConnectCallScalarMethod` with the payload address and length in the scalar argument array
(`in[4]`, `in[5]`), which is why struct-level hooks never see the data. In the current build
(2.4.50) the I/O runs in the renderer helper; its frame writes' backtraces land in
`libgraph_server_shared.dylib` at file offsets `0x1186748`, `0x24f0c0`, `0x22f81c`, `0x21ad38`
and `0x21cd8c` (the sender and its callers). The sender's direct callees `0x1184a4c`,
`0x118d6f4`, `0x118d704` and `0x11ed28c` are container/formatting helpers; `0x118c51c` is the
session-checksum mixer (called with the checksum field `0x354B0C8E`). The command transform appears
to be inlined into the sender, so the plaintext must be observed mid-function rather than at a
separate encoder entry.

**The live pair's reply depends on the token.** With the session token the pair's second write stalls;
with other tokens both writes are accepted and the reply is absent — once (token 0x11223344, sequential
reads) the device answered. The read model (single standing read, sequential, or a read-ahead pool
collected oldest-first or completion-first), the values (captured or fresh), the token, the reply
read's length and the write timing were all varied; none made the pair reliable. The pair's value is
not a function of the preceding replies that the captures expose (no copy, byte reverse, XOR or sum
matches), so the acceptance turns on device-internal state a boot does not reproduce.

**The live pair's reply is the last unverified step.** A sequential driver session (one transfer at a
time) reaches and completes the pair's two writes with the captured values; the device answers the
configuration's commands and the pair's first write reliably, but the pair's reply is intermittent —
sometimes arriving, sometimes not, and under one token the pair's second write itself stalls. The
driver's transfer count matches the captured session's (token 1 + handshake 10 + frames 820 +
configuration 91 = 922 before the pair), and the pair's value is not a direct encoding of the key at
that point (no match against the key or its next 200 states). The pair's acceptance evidently depends
on device-internal session state that the captured traffic does not expose.

**The live pair's first byte is not prefix-encoded.** Unlike ordinary commands (whose first byte
carries the masked prefix encoding), the live pair's first write is XORed with the key byte like every
other byte of the buffer. A keyed replay of a captured application session with this correction runs
all 927 transfers with **zero** errors and the device accepts the start command (verified on
hardware); encoding the pair's first byte with the command rule stalls the session at that write.

**The one-byte `00` before each read is not wire traffic.** Sending a `00` byte on the command
endpoint before a read makes the device treat it as a command: the session answers the token and the
first command, then stops at the second (verified on hardware). The `00` entries in the tap are the
application's read-request bookkeeping on its I/O library, not USB transfers the driver may copy.

**The live pair commands are ordinary keyed transfers.** Decrypting a fresh session's `W 5, W 3` pair
with the measured key schedule yields the same repeating-key XOR as every other command (the
5-byte pair shows the key's first byte repeated in the fifth position), so the pairs are normal
keyed commands carrying random values — the device neither checks the values against the previous
session nor rejects fresh ones.

**The start command, found.** Starting a capture through the application's "Capture > Start Capture" menu
with our hooks attached records the missing write: after the configuration and an 18-byte command, the
application sends a **two-byte command** (its plaintext in that session was `66 a2`), reads a two-byte
acknowledgement, and then the periodic loop commands begin. That is the start; our earlier `14 3c` guess
was wrong, which is why the start was never acknowledged. A full session captured this way has 977
transfers, and the key up to the start is computable from them (the stream reads come after it).

**The application's own session with a forced token.** Running the vendor application with its random
source forced to T = 0x11223344 shows that its own upload works with a token we chose: the log reports
"Bitstream download took 2.284268 seconds, over 410 sections", then the channel enable, the digital
threshold and the sample-rate configuration. Our environment did not reach the start from there — the
window did not issue it, the saved settings have `automaticallyStartCaptureMSO = true` but no capture was
started, and the automation server (TCP 10430) is closed. Starting a capture by hand, or with the
automation API enabled, while our hooks record the writes is the remaining way to capture the exact
start command.

**The frames carry the configuration image in 1020-byte pieces.** The image is the .bit file for
"Logic_Pro16_Top_ADS528x_lse_impl1.ncd", part **LFE5U-45F-7CSFBGA285**, bits 8,011,620, bitstream
CRC 0x13F5, date 2026-05-22, **418,198 bytes**, embedded in the library (its text header starts at
offset 48,989,671; a loader can find it by that header rather than by a fixed offset). The frame
layout is: the first frame's payload is image[0..1018]; every later frame is
`[prefix][7f fc 03][image[o..o+2]][image[o+2..o+1020]]` with o advancing by 1020 — the two bytes after
`7f fc 03` are the image's next two bytes, not a separate field. Rebuilding the image from a captured
session this way matches the 418,198-byte image **byte for byte** (`image_pieces` in the protocol crate
implements the split). The prefix is the frame's first byte 0x7f masked with 0xd7 and with bits 5
and 3 set from the encoder's flags. The flags are not a payload checksum: over the 410 frames all
four values occur (0x57 96 times, 0x5f 111, 0x77 90, 0x7f 113) and neither bit tracks the payload's
parity. The plaintext frames are vendor bitstream data and are never
committed; the driver rebuilds them from the image read out of the user's Logic installation
(ADR 0014).

**Recovering a wedged device.** A host-side `libusb_reset_device` recovers the wedged command
channel without a physical replug. After a wedged session the device came back as the FX3
bootloader (same vendor and product ids, but bcdUSB 0200, bcdDevice 0100 and the strings
"Cypress" / "WestBridge"); on a healthy device the same reset comes back in app mode. From the
bootloader the
vendor app then downloads the firmware (it logged 0.015 s and the build date "Logic Pro Firmware
Compiled Oct 25 2022 16:42:01") before the bitstream. That also means a replay tool needs the
**bootloader firmware download** to start a truly fresh session itself: after an app session is
killed, the device is in a live session and a new one fails partway (our keyed replay reached the
third command and then timed out), while a reset lands in the bootloader, which does not speak the
session protocol until the firmware is loaded.

**The bootloader firmware download.** With the device in the FX3 bootloader, the application loads the
firmware with 32 vendor control requests, all bRequest 0xA0 and bmRequestType 0x40: the destination
address is (wIndex << 16) | wValue and the data stage carries the image. The captured sequence was
(0x100, 4096, 0), (0x1100, 4096, 0), (0x2100, 896, 0), then thirteen 4096-byte requests at
0x40003000..0x4000F000, thirteen at 0x40010000..0x4001C000, (0x40030000, 4096), (0x40031000, 3572),
and a final **zero-length** request at 0x4000E020 that starts the image. Capturing the data stage itself (Frida on the scalar method) resolved the layout: the stream is the
firmware image we extracted, from byte 12 (after its 12-byte "CY" header), sent contiguously except
for an 8-byte hole after the first 9,088 bytes, and it stops 28 bytes before the image's end —
119,776 bytes in all. The addresses place the first 9,088 bytes at 0x100 and the remainder at
0x40003000 and upward. So a loader can build the download from the application's own image (ADR
0014), split by `FIRMWARE_REQUESTS`, instead of treating it as an unknown blob.

**Every command's first byte carries the encoder flags.** Comparing a captured session with a forced-token
session shows the same handshake command decrypting with different first bytes: 0f against 2f for the
first configuration command, 07 against 2f for the second, 76 against 7e for the last. The differences
are exactly the 0x20 and 0x08 bits — the same flags the frame prefix carries (0x7f masked with 0xd7).
So the first byte of every command is encoded by the sender's flag logic, and a replay has to
reproduce the flags for the command's kind rather than copy them from another session. That is the
remaining discrepancy in sessions built from a captured template.

**The fresh-boot diagnostic narrowed the first command.** On a cold-booted device, the engine's
transport sent the token (`e2 60 78 17 9f`) and the first handshake command (`11 4e 77`): both
writes completed, and the device **stalled the first command's reply**. The same bytes are what the
application sends for the same token, so the remaining suspects are the key the device derives from
the token on a fresh load (the base and checksum pair) or its state after our own earlier attempts.
The next cold boot should test the standard token first and, if the reply still stalls, the
`0x8E354B0C` base variant — each attempt can wedge the channel, so only one variant per boot.

**C is state-dependent.** The token's checksum byte is the payload's first byte XORed with C, and C
follows the field at `object + 0x58`: the constructor value 0x354B248E gives C = 0x8E XOR 0x24 = 0xAA,
while the updated value 0x354B0C8E gives C = 0x82. The application's token captured on a **freshly
booted** device (the tap's session right after its own firmware download) had C = 0xAA; sessions
captured later had 0x82. Empirically the choice matters: after an application session our replay
with C = 0x82 runs the whole session, while C = 0xAA stops at the second command; on a device booted
by our own loader the reverse was seen (C = 0x82 reached the second command, C = 0xAA stopped at the
first). The field therefore changes during the boot/session sequence in a way we have not pinned
down yet, and it is the current suspect for the token acceptance.

**Loading the firmware ourselves works.** Our own tool sent the 32 captured 0xA0 requests and the
zero-length jump at 0x4000E020, and the device re-enumerated from the bootloader into app mode with
the Saleae / Logic Pro strings, without the vendor application running. That gives the driver a cold
start it controls (ADR 0014: the image comes from the user's Logic installation).

**Session lifetime.** A replay without a power cycle can wedge the command channel: writes time
out, reads return data from the previous session, and the vendor app cannot recover it. Every
session has to start from a freshly power-cycled device. One failed attempt also left the unit off
the USB bus until it was replugged.

The bitstream chunks are Saleae's bitstream, obfuscated as it goes over the wire; they are our
capture of the app's traffic, they are not committed, and a driver may not ship them. A search of
the installed Logic 2 for the wire bytes, their unchained form and their base64 form found none, so
the app transforms a stored image at runtime. [ADR 0014](../../docs/adr/0014-saleae-bitstream-from-installed-logic.md)
decides that a driver may read the image from the installation; where the image is stored and how
it is transformed are host-software facts that are not established here. The replay shows that
driving the device is possible.

## What a start-up and a capture start look like (lengths and order only)

From one working session of the vendor app on 2026-12-05 (the app applied its saved preset and
one capture was started; the sources are at the end of this file). Only the lengths and the order
are recorded here; the bytes are not interpreted, and they differ from session to session.

- **Connect**: a five-byte write, a three-byte write, a one-byte `00`, a one-byte read; then a
  two-byte write, two eight-byte writes, an eight-byte read, an eight-byte write, a six-byte write
  and a six-byte read, a two-byte write, `00` and a one-byte read. That block takes a few
  milliseconds.
- **Then a poll loop** for about 2.5 s: a one-byte `00` write and a one-byte read about every
  5 ms, with larger writes interleaved near the end (six-byte writes, 13-byte writes, and 36-byte
  writes of zeros). This is while the device reports its start-up progress.
- **A capture start**, after a fresh handshake of the same shape: a 16-byte write, `00` and a
  read; five six-byte writes about 7.5 ms apart; a six-byte write, `00` and a read; a 45-byte
  write, `00` and a read; a six-byte write; a five-byte write of zeros whose five-byte reply
  is high-entropy; a six-byte write, `00` and a read; a 13-byte write, `00` and a read;
  five more six-byte polls; then five-, nine-, four- (terminated by a one-byte `a0` write),
  four-, 33-, 18- and 15-byte writes, with `00` and a read after most of them, a 15-byte read,
  and a two-byte write.
- **What does not appear**: the two sample rates in the preset (6,250,000 and 1,562,500) and the
  channel count, in any of the writes we dumped whole. The longer writes are high-entropy, with a
  few repeated byte patterns (see the record above).

The shapes are repeatable; the bytes are not. That is why there is no codec in
`../protocol/` for the command channel: a codec would have to guess an encoding.

### Replay does not work

A five-byte write captured from one session was sent to the device after a USB reset (our own
libusb program). The device accepted that write and then stopped accepting the next one (the
write timed out), while the same shape from the app goes through. That is consistent with a
session-dependent challenge or key in the first exchange, not with a plain command. The device
needed a physical replug after the experiments.

## Unknown

- The connect handshake: what the 5- and 3-byte writes and the 1-, 8- and 6-byte exchanges
  establish. The firmware strings name a command-processing thread, but the handshake's meaning
  is not read.
- The exact meaning of the decoded configuration fields: the bytes that change with the rate are
  known to change with it, but their units and the device's acceptance rules are inferred, not
  named by the protocol.
- The 45-byte configuration write's scheme: it does not decode with the word chain.
- The bitstream upload's framing and how the device acknowledges a section.
- The sample-stream block format on `0x82`: block size, counters, channel layout and
  analog packing.
- Capture start and stop, the trigger (the datasheet says edge and pulse width), and the
  threshold command.
- The rates and channel-count combinations the device accepts (the datasheet gives examples, not
  the full table).
- The firmware download that follows a cold power-up (the app only shows it when the device
  enumerates without its endpoints).
- How a Logica driver may legitimately obtain the bitstream and firmware: decided in
  [ADR 0014](../../docs/adr/0014-saleae-bitstream-from-installed-logic.md); the loader is not written
  yet.

## Sources

- Our own descriptor probe of the connected device, 2026-12-05
  ([../fixtures/descriptors-2026-12-05.txt](../fixtures/descriptors-2026-12-05.txt)).
- Our own IOKit interposition on Logic 2.4.50, 2026-12-05: it logged the arguments the app passed
  to `IOServiceOpen`, `IOConnectCallMethod`, `IOConnectCallScalarMethod`
  and friends. No vendor source or disassembly was used.
- The app's own log file and its saved configuration, read as behaviour (timings, names, the saved
  preset), not as protocol documentation.
- The Logic Pro 16 firmware image, taken from the app's own `libgraph_server_shared.dylib` and
  studied locally on 2026-12-05 with the owner's permission (strings and disassembly only; the
  image is not in the repository; see [PROVENANCE.md](PROVENANCE.md)).
- Saleae, Logic Pro 16 Technical Data Sheet, DOC_620-00013 V20260521: channels, rate lists, analog
  range, ADC bits, thresholds (0.6, 0.9, 1.65 V), bandwidths, edge and pulse-width triggering.
- sigrok wiki, "Saleae Logic Pro 16" (documentation prose only): the USB interface chip is a
  Cypress CYUSB3014 (FX3), and the vendor app carries the firmware and FPGA bitstreams that the
  device needs.
