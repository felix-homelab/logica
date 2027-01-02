# Logica's firmware and FPGA design against FNIRSI's, on the DLA-32 Plus

For a person who wants to know what each does on the same analyser. **FNIRSI's** below means its
firmware 1.1 and FPGA design, driven by Logica. **Ours** means Logica's own DLA firmware 0.1.0, the
MCU firmware and the FPGA design, [released on 2026-12-31](https://github.com/felix-homelab/logica/releases/tag/dla-firmware-v0.1.0)
([the page for owners](../../../docs/user/dla-firmware.md)).

Measured on one DLA-32 Plus with each kind of firmware on it in turn, with short wires. Read the
figures with these limits:

- **Side by side,** with the same signals, both ran on the evening of 2026-12-27 and in the plug-ins of
  2026-12-29. Ours was then an **older image** that also called itself 0.1.0.
- **The released 0.1.0** was tested alone on 2026-12-30 and 31, with a program and signals of its own.
  Each section says which image a figure of ours is from.

## In short

- **Loss is a draw.** Neither side lost anything in the runs below, at any width.
- **The threshold is about even.** Both can be chosen, FNIRSI's from -5 to +5 V and ours from -5.1 to
  +5.1 V, and both met the levels that were tried ([Threshold](#threshold)).
- **FNIRSI's is ahead** with Buffer mode, USB 2 and PWM outputs that can be changed during a capture, and
  when plugging in: no input was stuck with it. With ours a wire above about 2 V during the start can leave
  its input stuck HIGH ([below](#inputs-that-stay-high-after-plugging-in); #449).
- **Ours is ahead** in three things: a dropped sample is reported, the trigger's edge lies on the
  same sample every time, and stopping and the end of a capture are quicker.

## What was compared

| | FNIRSI's | Ours, older image of 2026-12-27 | Ours, released 0.1.0 |
|---|---|---|---|
| MCU firmware, version | 1.1 | 0.1.0 | 0.1.0 |
| MCU firmware, CRC-32 | `8fdce033` | `5ef420b6` | `4fd0ac6c` |
| FPGA design, CRC-32 | `628c4e07` | `4e2f4f03` | `c3d1d354` |
| Logica, commit | `d619046` | `d619046` | installed through Logica 0.4.0 |

Among other things, the released firmware restarts the FPGA once after plugging in, which the older image did not,
and the released design says which model it is for.

- Computer: Apple M5, macOS 27.4.
- FNIRSI's CRC-32 values are those of the image files that were installed.
- The older image of ours ran the streams with the design loaded over USB, not from the flash. Its trigger at
  1 GS/s and its 240 s run were on the installed package. The released 0.1.0 ran installed.
- Signals, from the [logic analyser test board](../../../bench/weact-h743/README.md), the same
  for both: SPI at 10 MHz, and a busy bus of pseudo-random levels that changes 8 or 24 million
  times a second.
- How a loss or a wrong sample was looked for: about 50 spots of each capture were compared with
  the known signal, and the edges counted; a loss shows as a place in the signal that has moved or
  as edges that are missing. At 32 channels with 24 million steps a second a single wrong edge can
  go unseen.

## Loss with real signals

30 s each, at the highest rate of the width. Ours is the older image.

| Signal | 2 ch, 1 GS/s | 4 ch, 500 MS/s | 8 ch, 250 MS/s | 16 ch, 125 MS/s | 32 ch, 50 MS/s |
|---|---|---|---|---|---|
| SPI at 10 MHz: FNIRSI's / ours | none / none | none / none | none / none | none / none | none / none |
| Busy, 8 million steps a second | none / none | none / none | none / none | none / none | none / none |
| Busy, 24 million steps a second | none / none | none / none | none / none | none / none | none / none |

"None" means no wrong edge, no moved place and no edge count off in what was looked at; ours also
reported no drop. 1 and 3 channels, a quiet bus and lower rates were not run.

**The released 0.1.0,** 2026-12-30, 24 million steps a second: 8 s at each of the five rates above, and 3 s
at ten lower ones with 2 to 32 channels (some with slower signals). No drop, and no wrong edge on the inputs
that were compared, 31 at 32 channels. One input of the test analyser was recorded but not judged, because it
is slow at times.

## A busy computer, and longer runs

8 channels at 250 MS/s, the busy bus at 8 million steps a second. Ours is the older image.

| | FNIRSI's | Ours |
|---|---|---|
| 90 s beside ten programs that keep a core busy each | Nothing lost | Nothing lost |
| 240 s, the signal's place checked every second | No jump (largest 0.08 steps; a lost USB packet would be 16) | No jump (largest 0.06 steps) |
| The long run | 13 minutes, nothing lost. 39 spots were flagged as moved, which was put down to a fault in the judging; the 240 s run was made for that | Meant to be 15 minutes; Logica ended it after 851 s because the computer's disk was nearly full. Nothing lost until then |

## Ours alone: 12 hours

The released 0.1.0 ran for 12 hours without a break, 2026-12-30 19:23 to 2026-12-31 07:25: no fault found
and no drop reported.

| Part | Length |
|---|---|
| 32 channels, 50 MS/s | 4.5 h |
| 8 channels, 250 MS/s | 2 h |
| 16 channels, 125 MS/s | 1 h |
| 4 channels, 500 MS/s | 45 min |
| 2 channels, 1 GS/s | 45 min |
| 363 captures with random settings | 3 h |

One input was recorded but not judged (above), so in the part with 2 channels one input was judged.
FNIRSI's firmware had no such run, so this is not a comparison.

## Whether loss is reported

| FNIRSI's | Ours |
|---|---|
| No. The stream carries no counter, so a gap cannot be found; each stream capture says so in its notes | Yes. Dropped samples are counted and shown in the capture as a gap, with place and length |

No run here had a loss, so neither side's behaviour at a loss was exercised.

## Trigger

One level with one condition, on the busy bus. Where the edge lies in the streamed capture, on
2026-12-27, ours with the older image:

| | FNIRSI's | Ours |
|---|---|---|
| 8 channels, two runs of 10 | Samples 2 to 8 in 18 of 20; in 2 the trigger's edge was not at the start | Sample 32 in 10 of 10 (one run) |
| 1 channel at 1 GS/s | Samples 5 to 31 in 10 of 10 | Sample 32 in 10 of 10 |
| 2 channels at 1 GS/s | Samples 1 to 13 in 9 of 10; in 1 the trigger's edge was not at the start | Sample 32 in 10 of 10 |
| Where Logica marks the trigger | Sample 0, so the mark is up to 31 samples from the edge | Sample 32, on the edge |

Ours is exact because it keeps 32 samples from before the trigger.

**The released 0.1.0,** 2026-12-30, with real signals:

- 168 of 168 captures at 1 GS/s with 1 and 2 channels had the trigger at sample 32: edges, levels and changes.
  20 more waited without a signal and took the single edge that came, and 20 with the trigger on an input that is
  not captured had the right data.
- 39 of 39 were right with 4 to 32 channels at up to 500 MS/s, and 72 of 72 at 1, 2 and 5 MS/s.
- 2 to 16 levels in turn started at the last one, 24 of 24.
- On a busy signal an earlier match can lie in the 32 samples before the trigger (seen in 8 captures).

Sequences of several levels, counts, AND of several inputs and other signals were not compared with
FNIRSI's.

## Threshold

A known level on one input (IN23). Both take a threshold in volts from Logica, FNIRSI's from -5 to +5 V and
ours from -5.1 to +5.1 V.

| Setting | FNIRSI's switched at (2026-12-27) |
|---|---|
| None chosen | 1604 to 1615 mV |
| 0.8 V | 788 to 799 mV |
| 1.2 V | 1207 to 1218 mV |
| 1.65 V | 1661 to 1672 mV |
| 2.0 V | 2012 to 2023 mV |
| 2.5 V | 2510 to 2521 mV |

| Level on the wire | Ours, released 0.1.0, changed over at a threshold (2026-12-30) |
|---|---|
| 0.8 V | 4 mV above the level |
| 1.5 V | 7 mV above |
| 2.2 V | 9 mV above |
| 2.9 V | at the level |

- **With none chosen** ours is 1.6 V, with Logica 0.3.1 and later.
- **The two were measured in different ways,** so a difference of some millivolts between the tables says nothing.
  The test board knows its level to about 7.5 mV.
- **Negative voltages, and those above 2.5 V with FNIRSI's or 3.1 V with ours, were not measured.**
- **Close to the signal's levels** ours showed extra short pulses with many inputs switching at once: with a
  3.3 V signal at 0.5, 2.5 and 2.9 V, but not at 0.9 to 2.0 V. No edge was missing. FNIRSI's was not
  tried for this.
- On a DLA-16 Plus the threshold of ours can be chosen with Logica 0.5.0 or later, measured only
  from 0.99 to 2.01 V; with 0.4.0 it stays at about 0.9 V.

## Stop, start and the end of a capture

Stop and start again, 10 times, on 2026-12-27. Ours is the older image; these times were not measured with the
released 0.1.0.

| | FNIRSI's | Ours |
|---|---|---|
| Stop | 0.50 to 0.53 s | 0.01 to 0.04 s |
| Start to the first data | 0.02 to 0.03 s | 0.05 to 0.06 s |
| A capture right after a stop | Right, 10 of 10 | Right, 10 of 10 |
| A capture of a set length ends after the signal's length by | 1.2 s | 0.2 to 0.3 s |

The half second with FNIRSI's firmware is Logica's own wait: with that firmware it waits for the
analyser to be quiet for 500 ms. It is not shown to be a limit of the firmware.

## Data on the cable

With the busy bus at 8 million steps a second, ours (the older image) sent 11.8 MB/s with 2 channels, 18.6 with 4,
32.2 with 8, 48.5 with 16 and 42.5 with 32 (measured without the engine). It packs the stream, so
the figure follows the signal. FNIRSI's was not measured; it sends every sample as it is.

## Inputs that stay HIGH after plugging in

The analyser is unplugged and plugged in, and then the signal is read. "Silent" is an input that
does not follow it. Rates are changes of the bus a second.

**FNIRSI's 1.1,** 2026-12-29: no silent input in 8 of 8 plug-ins. In 6 the wires were let go while plugging in,
and the first signal ran at 8 million (2), 20 million (2) or 100 thousand, or at 20 million after a HIGH that was
driven once the analyser was up. In 2 the wires were held LOW. In the 4 plug-ins where it was checked, no input was
held while at rest.

**With a wire driven HIGH while plugging in, FNIRSI's was not tried.** The nearest to it: with the wires let go,
IN2 and IN6 read HIGH at rest, because the test board pulls them up (IN2 to about 2.6 to 2.8 V). Neither was held in the 3
of those plug-ins where it was checked.

**Ours, released 0.1.0,** 2026-12-30: no silent input in 10 of 10 plug-ins, 6 with the signal
running, 2 with the wires at 0 V and 2 with them let go. The firmware restarts the FPGA once after
plugging in, which frees inputs whose wires are open or LOW.

**Still open with ours (#449): a wire above about 2 V during the start can leave its input stuck HIGH.** Measured
on 2026-12-30 with a trial build that has the same restart and the same design, one input at a level while plugging
in:

| Level on the wire | Input afterwards |
|---|---|
| 0 V | free, 2 of 2 |
| 1.2 V | free, 3 of 3 |
| 2.5 V | stuck, 1 of 1 |

IN2, on its pull-up, was stuck in those plug-ins too. The remedy is to plug in again with that wire off or at 0 V.

**The FPGA design after 0.1.1 lets such inputs go itself** ([how, and what was
measured](../../../gateware/fast/README.md#inputs-held-high)). It has not been through a plug-in yet, so this
comparison does not count it.

**Ours before the restart** (the older image, 2026-12-29, the wires and way of plugging in as with FNIRSI's, one
plug-in each) had 25 silent inputs with open wires and 32 with the wires LOW when a 20 million signal followed. None
was silent when the first signal ran at 10 thousand or 1 million, after a driven HIGH, or with the signal running
throughout.

## What only one of them has

Only FNIRSI's:

- Buffer mode: capture into the analyser's own memory, then download. With it, 32 channels at up
  to 250 MS/s, 16 at 500 MS/s and 8 at 1 GS/s, and a chosen trigger position.
- Capture on USB 2.
- A change of the PWM outputs reaches a running capture; ours takes it between captures only, and Logica
  refuses one asked for during a capture.
- FNIRSI's own software, and its updater.
- It is what the analyser comes with: nothing to install, no case to open.

On the DLA-16 Plus FNIRSI's own firmware is the delivered one. Our release holds a package for it,
which has not run on that model. A trial build ran on one DLA-16 Plus, tested by its owner
([what that showed](../../../docs/user/dla-firmware.md#on-a-dla-16-plus)).

Only ours:

- Dropped samples are counted and shown.
- The stream is packed, so a quiet or slow signal is less data on the cable.
- Source code under Apache-2.0.

## What was not compared

- The PWM outputs, side by side: FNIRSI's stayed off in these runs. Ours, released 0.1.0, were tested alone on
  2026-12-31 ([what ran](../../../firmware/application/README.md#the-pwm-outputs-on-a-device-2026-12-31)).
- Buffer mode, which ours does not have.
- Cold starts, beyond the plug-ins above.
- A wire driven HIGH while plugging in, with FNIRSI's; extra pulses at a threshold close to the signal's levels, with
  FNIRSI's.
- Long runs of FNIRSI's beyond those above, and either after the computer slept.
- The DLA-16 Plus, USB 2, Windows and Linux.

## Earlier figures for FNIRSI's, not from these runs

Measured with FNIRSI's firmware on 2026-12-06, with other signals and an older driver
([PROTOCOL.md](PROTOCOL.md#stream-measured)):

- Streams were continuous up to 250 MB/s. Faster settings (32 channels at 100 MS/s, 16 at
  200 MS/s) delivered about 265 MB/s with gaps the data did not show.
- One discontinuity in about 900 streams at 32 channels and 50 MS/s; 120 repeats showed none.
