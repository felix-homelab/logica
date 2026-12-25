# The analyser's USB protocol

Everything here is **documented** and nothing is **measured**: it comes from the maker's
description of the protocol ([PROVENANCE.md](PROVENANCE.md)), put into our own words. No command
has been sent to a device. The description is of firmware with software version 2; where
version 1 differs, it says so.

## Endpoints

One interface (number 0) with bulk endpoints. A packet is 512 bytes on USB 2 and 1024 on USB 3.
The device runs at those two speeds only.

| Endpoints | Use |
|---|---|
| `0x01` out, `0x81` in | commands and replies |
| `0x82` in | logic samples |
| `0x83` in | analog samples, on models that have analog inputs (not used by Logica) |

The link's speed follows from `bcdUSB` in the device descriptor: `0x0300` for USB 3, `0x0200`
for USB 2. The rate table depends on it. The descriptor is readable about 50 ms after power-up.

## Commands and replies

A command is always written as **64 bytes**: the code, the number of data bytes (0 to 62), the
data, then zeros.

A reply is **32 bytes** on the wire: the code plus `0x10`, a length (one for the status byte plus
the payload), a status (0 is success; any other value is to be treated as a failure), then the
payload. An unknown command is answered with code `0xFA`, length 1, status 0 and no payload.

A reply of an earlier session can still wait on `0x81`, so it is emptied before the first
command.

| Code | Command | Data | Reply payload |
|---|---|---|---|
| `0xA0` | set up a capture | width (8 or 16), rate index, 1 if the button may end the capture | none |
| `0xA1` | set the threshold | 16 bits, high byte first | none |
| `0xA2` | start | none | **no reply** |
| `0xA3` | stop | none | **no reply** |
| `0xA4` | read the setup | none | width, rate index, button counter (version 1: the first two) |
| `0xA5` | read the threshold | none | the 16 bits last written, high byte first |
| `0xAC` | read the version | none | software version, bootloader version (0: not started by a bootloader) |
| `0xAF` | brightness of the light | percent, 0 to 100 (version 2) | none |
| `0xAE` | **restart into the bootloader** | none | **no reply** |

`0xA6` to `0xAB` set up and run analog captures; Logica does not use them.

**Logica never sends `0xAE`.** The analyser would be gone until someone brings it back, and its
firmware is out of scope. Its code exists in this document only: no program of ours has an
encoder for it.

The version 1 firmware also ignores the button byte of `0xA0`, and has no button counter and no
`0xAF`.

## Rates

The second byte of `0xA0` is an index into a table in the device, not a rate. **A wrong index is
not refused**: the device samples at 4 MS/s and says nothing, so the host checks the index before
sending it.

On USB 3 the index is the same for 8 and 16 channels:

| Index | MS/s | Index | MS/s | Index | MS/s |
|---|---|---|---|---|---|
| 0 | 200 | 9 | 100 | 18 | 30 |
| 1 | 187.5 | 10 | 93.75 | 19 | 20 |
| 2 | 175 | 11 | 87.5 | 20 | 16 |
| 3 | 162.5 | 12 | 81.25 | 21 | 12 |
| 4 | 156.25 | 13 | 78.125 | 22 | 8 |
| 5 | 150 | 14 | 75 | 23 | 6 |
| 6 | 137.5 | 15 | 68.75 | 24 | 4 |
| 7 | 125 | 16 | 50 | | |
| 8 | 112.5 | 17 | 40 | | |

On USB 2 the host counts from the start of a shorter table of its own, which depends on the
width:

| Width | Index 0 upwards, MS/s |
|---|---|
| 8 channels | 40, 30, 20, 16, 12, 8, 6, 4 |
| 16 channels | 20, 16, 12, 8, 6, 4 |

An index meant for USB 3 and sent over USB 2 gives a wrong rate without an error.

## Samples

Samples arrive on `0x82` as they are taken: no header, counter, length, checksum or end mark, and
where one transfer ends means nothing.

| Width | Bytes per sample | Bits |
|---|---|---|
| 8 | 1 | bit n is CHn, n from 0 to 7 |
| 16 | 2, little-endian | bit n is CHn, n from 0 to 15 |

A sample cut in two by the end of a transfer goes on in the next one; a part left over at the
end of a capture is dropped.

## Overflow and lost samples

The device buffers 256 KiB. When the computer does not read fast enough they fill, in about
0.66 ms at 400 MB/s, and **the device stops the capture without a word**. The only sign is that
data stops coming; the maker recommends 500 ms without data as the test.

With no counter in the stream, **a stretch lost in the middle of a stream that goes on cannot be
seen** in the data. The description names no case in which that happens.

## One capture

1. Empty `0x81`.
2. `0xAC`.
3. Optionally `0xA1`.
4. `0xA3` once, so that the device is idle.
5. `0xA0`, and read its reply.
6. `0xA2`, then read `0x82`.
7. `0xA3` once, and empty `0x81`.

No other command is sent during a capture. Stop is sent once for a capture: the description warns
that repeating it on an idle device "leads to abnormal behaviour".

## What Logica's driver does

The driver (`../driver/`) is not registered in the app yet and has run only against traffic made
up from this document.

- **Which device.** It asks for the device descriptor and the names with standard requests and
  sends nothing else unless the product is `Logic Analyzer V2` and the manufacturer, where
  known, is `WeAct Studio`. Then `0xAC` must be answered.
- **Width.** 8 channels when every enabled channel is below D8, else 16. On USB 2 that limits a
  capture with any of D8 to D15 to 20 MS/s.
- **Reading.** 32 reads of about 20 ms of data each (4 to 256 KiB), queued before `0xA2`, on a
  thread that does nothing else. Up to 256 of them wait for the engine (64 MiB); beyond that the
  reading waits and the device stops.
- **500 ms without data** ends the capture with what arrived, marked as stopped and not as
  complete, with a warning that gives the reason. The data of a read that was not filled when
  the device stopped is lost: the end is cut, at most 20 ms or 256 KiB of it.
- **Fewer samples than the time allows** are warned about: more missing than the device's
  buffer, one read, 50 ms and 1 % of the expected count. This is the driver's own check, not
  the maker's.

**What can go unnoticed:** a lost stretch smaller than that allowance in a stream that goes on.
A capture without a warning is one where nothing was seen to be lost, not one that was checked.
The button cannot end a capture (the driver sends 0), and no threshold is set.

## Threshold

The threshold is set by a converter in the chip. Bit 15 of the 16 bits of `0xA1` chooses one of
two encodings, and only one of them is used in a configuration:

- **Bit 15 set ("direct").** The low byte is the signal's level in tenths of a volt, 10 to 33
  (1.0 to 3.3 V), for boards with a buffer in front. The V2's stated levels are exactly that
  range, so it probably uses this encoding (inferred).
- **Bit 15 clear.** A table parameter, described as 0 to 1024 in the low byte, which does not fit
  a byte. Logica does not use it.

After power-up the converter is at the 2.3 V entry of the second encoding, which is outside the
V2's stated range, and `0xA5` then returns 0, which is not a voltage.

**Which threshold a setting gives is unknown.** Logica offers no voltage until one has been
measured on a device; captures use whatever the device holds.

## Open, to be answered with a device

1. The threshold: the encoding the V2 uses and the voltage each setting gives.
2. Whether a capture that never sets the threshold reads real high levels as low.
3. Whether step 4 of a capture (a stop sent to an idle device) is the "repeated stop" that the
   warning means. The description gives both the step and the warning.
4. Whether the samples before a silent stop are all complete and unbroken.
5. Whether `bcdDevice` follows the firmware version, and whether serial numbers are unique.
