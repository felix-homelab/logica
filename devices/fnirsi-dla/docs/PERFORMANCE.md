# Logica's firmware and FPGA design against FNIRSI's, on the DLA-32 Plus

For a person who wants to know what each does on the same analyser. **FNIRSI's** below means the
firmware and FPGA design the analyser came with, driven by Logica. **Ours** means Logica's own,
which is experimental, is in no release and has run on one analyser only
([the page for owners](../../../docs/user/dla-firmware.md)).

**The comparison is not complete.** Every cell that says `TO MEASURE` waits for its figures. The
cells on how something is built say what the code and the design do, not what was measured.

## What was compared

| | FNIRSI's | Ours |
|---|---|---|
| MCU firmware, version | TO MEASURE | TO MEASURE |
| MCU firmware image, CRC-32 | TO MEASURE | TO MEASURE |
| FPGA design, build | TO MEASURE | TO MEASURE |
| FPGA image, CRC-32 | TO MEASURE | TO MEASURE |
| Logica, commit of the host driver | TO MEASURE | TO MEASURE |
| Date | TO MEASURE | TO MEASURE |

- Analyser: one DLA-32 Plus, the maintainer's.
- Computer and system: TO MEASURE.
- USB port, cable and speed: TO MEASURE.
- Signals: from the [logic analyser test board](../../../bench/weact-h743/README.md). Wiring,
  patterns and their rates: TO MEASURE.
- Method: TO MEASURE (length of each run, number of runs, how a wrong or missing sample is
  found). Both sides are to get the same signals on the same wires.

## Live stream rates

The highest rate Logica offers for each number of channels is the same for both. FNIRSI's figures
are the limits the driver holds for it, ours are what the release build of the design reports.

| Channels | 1 or 2 | 3 or 4 | 5 to 8 | 9 to 16 | 17 to 32 |
|---|---|---|---|---|---|
| Offered, both | 1 GS/s | 500 MS/s | 250 MS/s | 125 MS/s | 50 MS/s |
| FNIRSI's, arrived whole with real signals | TO MEASURE | TO MEASURE | TO MEASURE | TO MEASURE | TO MEASURE |
| Ours, arrived whole with real signals | TO MEASURE | TO MEASURE | TO MEASURE | TO MEASURE | TO MEASURE |

The two work differently. FNIRSI's sends every sample as it is, so the data to carry depends on
the rate and the number of channels, not on the signal. Ours packs what it sends, so it depends on
the signal too: a quiet bus is little data, and a signal that changes often enough to fill the
analyser's memory makes it drop blocks.

## Loss by signal

Each cell: what was lost at the highest rate of that width.

FNIRSI's:

| Signal | 1 or 2 | 3 or 4 | 5 to 8 | 9 to 16 | 17 to 32 |
|---|---|---|---|---|---|
| Quiet bus | TO MEASURE | TO MEASURE | TO MEASURE | TO MEASURE | TO MEASURE |
| SPI at 10 MHz | TO MEASURE | TO MEASURE | TO MEASURE | TO MEASURE | TO MEASURE |
| Busy bus, 8 million steps a second | TO MEASURE | TO MEASURE | TO MEASURE | TO MEASURE | TO MEASURE |
| Busy bus, 24 million steps a second | TO MEASURE | TO MEASURE | TO MEASURE | TO MEASURE | TO MEASURE |
| Random data | TO MEASURE | TO MEASURE | TO MEASURE | TO MEASURE | TO MEASURE |

Ours:

| Signal | 1 or 2 | 3 or 4 | 5 to 8 | 9 to 16 | 17 to 32 |
|---|---|---|---|---|---|
| Quiet bus | TO MEASURE | TO MEASURE | TO MEASURE | TO MEASURE | TO MEASURE |
| SPI at 10 MHz | TO MEASURE | TO MEASURE | TO MEASURE | TO MEASURE | TO MEASURE |
| Busy bus, 8 million steps a second | TO MEASURE | TO MEASURE | TO MEASURE | TO MEASURE | TO MEASURE |
| Busy bus, 24 million steps a second | TO MEASURE | TO MEASURE | TO MEASURE | TO MEASURE | TO MEASURE |
| Random data | TO MEASURE | TO MEASURE | TO MEASURE | TO MEASURE | TO MEASURE |

## Whether loss is reported

| | FNIRSI's | Ours |
|---|---|---|
| By design | No: the stream carries no counter, so the driver cannot find a gap, and each stream capture says so in its notes | Yes: dropped samples are counted and shown in the capture as a gap |
| In this run, losses found by checking the signal | TO MEASURE | TO MEASURE |
| In this run, losses the analyser reported | None possible | TO MEASURE |

## USB load

Data on the cable while streaming, in MB/s.

| Signal and width | FNIRSI's | Ours |
|---|---|---|
| Quiet bus | TO MEASURE | TO MEASURE |
| SPI at 10 MHz | TO MEASURE | TO MEASURE |
| Busy bus | TO MEASURE | TO MEASURE |
| Random data | TO MEASURE | TO MEASURE |

## A busy computer

| | FNIRSI's | Ours |
|---|---|---|
| Load applied | TO MEASURE | TO MEASURE |
| Result | TO MEASURE | TO MEASURE |

A loss on FNIRSI's is only seen where the signal gives it away.

## Fifteen minutes

| | FNIRSI's | Ours |
|---|---|---|
| Width, rate and signal | TO MEASURE | TO MEASURE |
| Samples received | TO MEASURE | TO MEASURE |
| Losses found, losses reported | TO MEASURE | TO MEASURE |

## Trigger position

Where the trigger's edge lies in a streamed capture.

| | FNIRSI's | Ours |
|---|---|---|
| By design | The stream starts at the trigger; a chosen position works only in Buffer mode | Logica keeps 32 samples from before the trigger's sample |
| Levels | Up to 16 | Up to 16, also with 1 or 2 channels at 1 GS/s |
| At 1 GS/s with 1 channel | See below | Edge at sample 32 in 10 of 10 captures |
| At 1 GS/s with 2 channels | See below | Edge at sample 32 in 10 of 10 captures |
| At other rates | TO MEASURE | TO MEASURE |

Measured on 2026-12-27 with a random signal that changes in steps of 10 us. Ours was the design
`4e2f4f03`, started from the flash, with Logica at commit `d619046`; sample 32 is where Logica
marks the trigger. With FNIRSI's 1.1 at 1 GS/s, in 19 of 20 captures the edge lay at sample 1 to
31, and one capture did not have it at the start. Ours is not released: a fault after plugging in
(inputs that stay silent) is open and may change the build.

## Threshold

| | FNIRSI's | Ours |
|---|---|---|
| By design | -5 to +5 V in steps of 0.01 V, one level for all inputs; 1.6 V when none is chosen | Cannot be chosen. Fixed at a setting for 3.3 V logic, whose voltage was never measured |
| Measured in this run | TO MEASURE | TO MEASURE |

FNIRSI's is better here, clearly: with ours, signals of other levels may be read wrong.

## Stop and start

| | FNIRSI's | Ours |
|---|---|---|
| Stop to idle | TO MEASURE | TO MEASURE |
| Start to first sample | TO MEASURE | TO MEASURE |
| A capture right after a stop | TO MEASURE | TO MEASURE |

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

- The PWM outputs of the DLA.
- Cold starts, and the analyser after the computer slept.
- Long runs of FNIRSI's: nothing longer than the 15 minutes above.
- Buffer mode, which ours does not have.
- The DLA-16 Plus, USB 2, Windows and Linux (unless the computer above says otherwise).

## Earlier figures for FNIRSI's, not from this run

Measured with FNIRSI's firmware on 2026-12-06, with other signals and an older driver
([PROTOCOL.md](PROTOCOL.md#stream-measured)). Do not set them beside the cells above as if they
were from the same run.

- Streams were continuous up to 250 MB/s. Faster settings (32 channels at 100 MS/s, 16 at
  200 MS/s) delivered about 265 MB/s with gaps the data did not show.
- One discontinuity in about 900 streams at 32 channels and 50 MS/s; 120 repeats showed none.
- A triggered stream began 11 samples before the rising edge at 1 MS/s and 18 to 23 before it at
  10 MS/s.
- A capture started right after a 32-channel 50 MS/s stream read the old stream's tail; the driver
  has since waited for the analyser to be quiet for 500 ms.
