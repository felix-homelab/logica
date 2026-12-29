# Logica's firmware and FPGA design against FNIRSI's, on the DLA-32 Plus

For a person who wants to know what each does on the same analyser. **FNIRSI's** below means its
firmware 1.1 and FPGA design, driven by Logica. **Ours** means Logica's own firmware 0.1.0 and
design, which are experimental and in no release
([the page for owners](../../../docs/user/dla-firmware.md)).

Measured on one DLA-32 Plus with each kind of firmware on it in turn, with short wires: the
comparison on the evening of 2026-12-27, the plug-ins again on 2026-12-29. Read the figures with
those limits.

## In short

- **Loss is a draw.** Neither side lost anything in the runs below, at any width.
- **FNIRSI's is ahead** with its adjustable threshold, -5 to +5 V, and with Buffer mode.
- **Ours is ahead** in three things: a dropped sample is reported, the trigger's edge lies on the
  same sample every time, and stopping and the end of a capture are quicker.
- **Plugging in is a clear advantage of FNIRSI's.** No input stayed silent with it. With ours,
  most inputs can stay HIGH after plugging in ([below](#inputs-that-stay-high-after-plugging-in));
  the fault is open (#449).
- **The threshold cannot be chosen on ours yet.** It is planned ([Threshold](#threshold)).

## What was compared

| | FNIRSI's | Ours |
|---|---|---|
| MCU firmware, version | 1.1 | 0.1.0 |
| MCU firmware, CRC-32 | `8fdce033` | `5ef420b6` |
| FPGA design, CRC-32 | `628c4e07` | `4e2f4f03` |
| Logica, commit | `d619046` | `d619046` |

- Computer: Apple M5, macOS 27.4.
- FNIRSI's CRC-32 values are those of the image files that were installed.
- Ours ran the streams with the design loaded over USB, not from the flash. The trigger at
  1 GS/s and the 240 s run were on the installed package.
- Signals, from the [logic analyser test board](../../../bench/weact-h743/README.md), the same
  for both: SPI at 10 MHz, and a busy bus of pseudo-random levels that changes 8 or 24 million
  times a second.
- How a loss or a wrong sample was looked for: about 50 spots of each capture were compared with
  the known signal, and the edges counted; a loss shows as a place in the signal that has moved or
  as edges that are missing. At 32 channels with 24 million steps a second a single wrong edge can
  go unseen.

## Loss with real signals

30 s each, at the highest rate of the width.

| Signal | 2 ch, 1 GS/s | 4 ch, 500 MS/s | 8 ch, 250 MS/s | 16 ch, 125 MS/s | 32 ch, 50 MS/s |
|---|---|---|---|---|---|
| SPI at 10 MHz: FNIRSI's / ours | none / none | none / none | none / none | none / none | none / none |
| Busy, 8 million steps a second | none / none | none / none | none / none | none / none | none / none |
| Busy, 24 million steps a second | none / none | none / none | none / none | none / none | none / none |

"None" means no wrong edge, no moved place and no edge count off in what was looked at; ours also
reported no drop. 1 and 3 channels, a quiet bus and lower rates were not run.

## A busy computer, and longer runs

8 channels at 250 MS/s, the busy bus at 8 million steps a second.

| | FNIRSI's | Ours |
|---|---|---|
| 90 s beside ten programs that keep a core busy each | Nothing lost | Nothing lost |
| 240 s, the signal's place checked every second | No jump (largest 0.08 steps; a lost USB packet would be 16) | No jump (largest 0.06 steps) |
| The long run | 13 minutes, nothing lost. 39 spots were flagged as moved, which was put down to a fault in the judging; the 240 s run was made for that | Meant to be 15 minutes; Logica ended it after 851 s because the computer's disk was nearly full. Nothing lost until then |

## Ours alone: 12 hours

Our installed 0.1.0 package ran for 12 hours, 27 to 28 December 2026: 9.63 trillion samples in 8
hours at the top rates, none dropped, then 502 random captures in 4 hours without a fault.
FNIRSI's firmware had no such run, so this is not a comparison.

## Whether loss is reported

| FNIRSI's | Ours |
|---|---|
| No. The stream carries no counter, so a gap cannot be found; each stream capture says so in its notes | Yes. Dropped samples are counted and shown in the capture as a gap, with place and length |

No run here had a loss, so neither side's behaviour at a loss was exercised.

## Trigger

One level with one condition, on the busy bus. Where the edge lies in the streamed capture:

| | FNIRSI's | Ours |
|---|---|---|
| 8 channels, two runs of 10 | Samples 2 to 8 in 18 of 20; in 2 the trigger's edge was not at the start | Sample 32 in 10 of 10 (one run) |
| 1 channel at 1 GS/s | Samples 5 to 31 in 10 of 10 | Sample 32 in 10 of 10 |
| 2 channels at 1 GS/s | Samples 1 to 13 in 9 of 10; in 1 the trigger's edge was not at the start | Sample 32 in 10 of 10 |
| Where Logica marks the trigger | Sample 0, so the mark is up to 31 samples from the edge | Sample 32, on the edge |

Ours is exact because it keeps 32 samples from before the trigger. Sequences of several levels,
counts, AND of several inputs and other signals were not compared.

## Threshold

A known level on one input (IN23), rising and falling.

| Setting | FNIRSI's switched at | Ours |
|---|---|---|
| None chosen | 1604 to 1615 mV | 913 to 925 mV, and it cannot be changed |
| 0.8 V | 788 to 799 mV | Refused: no adjustable threshold |
| 1.2 V | 1207 to 1218 mV | Refused |
| 1.65 V | 1661 to 1672 mV | Refused |
| 2.0 V | 2012 to 2023 mV | Refused |
| 2.5 V | 2510 to 2521 mV | Refused |

FNIRSI's takes -5 to +5 V; negative voltages and those above the settings here were not measured.
**This is where FNIRSI's is clearly better.**

Ours is fixed with Logica 0.3.x. A threshold that can be chosen is planned: 0.35 to 2.58 V (#444,
passed on the analyser) and -5.1 to +5.1 V (#453) are open pull requests, neither merged. Neither
needs new DLA firmware.

## Stop, start and the end of a capture

Stop and start again, 10 times.

| | FNIRSI's | Ours |
|---|---|---|
| Stop | 0.50 to 0.53 s | 0.01 to 0.04 s |
| Start to the first data | 0.02 to 0.03 s | 0.05 to 0.06 s |
| A capture right after a stop | Right, 10 of 10 | Right, 10 of 10 |
| A capture of a set length ends after the signal's length by | 1.2 s | 0.2 to 0.3 s |

The half second with FNIRSI's firmware is Logica's own wait: with that firmware it waits for the
analyser to be quiet for 500 ms. It is not shown to be a limit of the firmware.

## Data on the cable

With the busy bus at 8 million steps a second, ours sent 11.8 MB/s with 2 channels, 18.6 with 4,
32.2 with 8, 48.5 with 16 and 42.5 with 32 (measured without the engine). It packs the stream, so
the figure follows the signal. FNIRSI's was not measured; it sends every sample as it is.

## Inputs that stay HIGH after plugging in

The analyser is unplugged and plugged in, and then the signal is read. "Silent" is an input that
does not follow it. Rates are changes of the bus a second.

FNIRSI's 1.1, 2026-12-29: no silent input in 8 of 8 plug-ins (the first signal at 8 million and at
20 million twice each, at 100 thousand, a driven HIGH before 20 million, and twice with the wires
held LOW). In the 4 of them where it was checked, no input was held while at rest.

Ours, 2026-12-29, the same wires and way of plugging in, one plug-in each:

| At plugging in, then the signal | Silent inputs |
|---|---|
| Wires open, then 20 million | 25 |
| Wires held LOW, then 20 million | 32 |
| First signal at 10 thousand | 0 |
| First signal at 1 million | 0 |
| A driven HIGH, then 20 million | 0 |
| 20 million running throughout | 0 |

On 2026-12-27, in 16 plug-ins with ours, 23 to 25 inputs stayed HIGH in the 12 where the signal
began only after plugging in, and none in the 4 with it already running. The cause is being looked
for (#449).

## What only one of them has

Only FNIRSI's:

- Buffer mode: capture into the analyser's own memory, then download. With it, 32 channels at up
  to 250 MS/s, 16 at 500 MS/s and 8 at 1 GS/s, and a chosen trigger position.
- A threshold that can be set.
- The DLA-16 Plus.
- A change of the PWM outputs reaches a running capture; ours takes it between captures only.
- FNIRSI's own software, and its updater.
- It is what the analyser comes with: nothing to install, no case to open.

Only ours:

- Dropped samples are counted and shown.
- The stream is packed, so a quiet or slow signal is less data on the cable.
- Source code under Apache-2.0.

## What was not compared

- The PWM outputs of the DLA: they stayed off.
- Buffer mode, which ours does not have.
- Cold starts, beyond the plug-ins above.
- Long runs of FNIRSI's beyond those above, and either after the computer slept.
- The DLA-16 Plus, USB 2, Windows and Linux.

## Earlier figures for FNIRSI's, not from these runs

Measured with FNIRSI's firmware on 2026-12-06, with other signals and an older driver
([PROTOCOL.md](PROTOCOL.md#stream-measured)):

- Streams were continuous up to 250 MB/s. Faster settings (32 channels at 100 MS/s, 16 at
  200 MS/s) delivered about 265 MB/s with gaps the data did not show.
- One discontinuity in about 900 streams at 32 channels and 50 MS/s; 120 repeats showed none.
