# Benchmarks

Measured numbers, newest first. The first section was measured in this repository; the ones from
November 2026 were measured in the first code base (`logica-rust`), before the restructuring, and
**the window's numbers have not been measured again here yet**. The budgets
([ui.md](ui.md#performance-budgets)) are checked on a reference machine before a release; numbers
from other machines are indications only.

## Looking for a trigger in the stream (January 2027, issue #508)

The trigger that Logica looks for itself: `cargo bench -p logica-fnirsi-dla --bench intake_cpu` with
`LOGICA_BENCH_STAGES=trigger` stores each delivery of the driver (up to 256 KiB of the packed stream) and
looks through it, in the processor time of one thread. The figures are **times as fast as the samples
come**. Conditions: an edge or a level of one channel; an edge with levels, levels, or a change on all
channels; each as 16 steps of 255 matches, and a rule that completes starts again.

MacBook with an M5, 2027-01-02. **The Mac was busy**: a one-minute load of 7 to 24 with simulations and
builds of others, never idle. Three rounds of 5 runs on 1 s of signal, and for `dense` and `random` on 1
to 8 channels three more of 9 runs on 0.3 s. The median of the rounds' medians (least to most of them):

| Mode, signal | One edge | The slowest condition | Storing and looking for it |
|---|---|---|---|
| 1 ch, 1 GS/s, quiet | 8,523 (5,296 to 8,856) | 8,487 (5,296 to 8,798), changes | 5,381 (3,019 to 5,561) |
| 1 ch, 1 GS/s, moderate | 6.2 (5.3 to 7.7) | 6.2 (5.3 to 7.7), edge | 4.3 (3.5 to 5.3) |
| 1 ch, 1 GS/s, dense | 3.7 (2.8 to 4.4) | 3.7 (2.8 to 4.4), edge | 1.9 (1.5 to 2.2) |
| 1 ch, 1 GS/s, steps | 17 (15 to 19) | 17 (14 to 19), edge | 14 (12 to 15) |
| 1 ch, 1 GS/s, random | 5.1 (3.5 to 7.1) | 4.4 (3.1 to 5.9), changes | 2.7 (2.1 to 3.5) |
| 2 ch, 1 GS/s, quiet | 14,502 (14,405 to 15,524) | 7,282 (7,055 to 7,306), levels | 3,890 (3,380 to 3,916) |
| 2 ch, 1 GS/s, moderate | 18 (13 to 20) | 8.6 (6.9 to 9.3), levels | 6.9 (5.6 to 7.4) |
| 2 ch, 1 GS/s, dense | 3.7 (2.9 to 4.2) | 1.9 (1.4 to 2.4), levels | 1.1 (0.9 to 1.3) |
| 2 ch, 1 GS/s, steps | 17 (14 to 19) | 10 (8.5 to 11), levels | 7.9 (6.6 to 8.6) |
| 2 ch, 1 GS/s, random | 5.2 (4.0 to 5.9) | 3.2 (2.6 to 3.9), levels | 1.7 (1.5 to 2.0) |
| 4 ch, 500 MS/s, quiet | 24,540 (14,519 to 25,052) | 7,864 (5,791 to 8,400), levels | 3,894 (2,685 to 4,132) |
| 4 ch, 500 MS/s, moderate | 34 (26 to 35) | 10 (8.4 to 10), levels | 7.8 (6.4 to 8.0) |
| 4 ch, 500 MS/s, dense | 8.9 (7.6 to 11) | 2.1 (1.9 to 2.3), levels | 1.6 (1.4 to 1.8) |
| 4 ch, 500 MS/s, steps | 20 (16 to 20) | 11 (9.2 to 11), levels | 7.5 (6.2 to 7.6) |
| 4 ch, 500 MS/s, random | 9.4 (7.7 to 11) | 3.8 (3.2 to 4.5), edge, levels | 1.9 (1.7 to 2.2) |
| 8 ch, 250 MS/s, quiet | 41,380 (39,410 to 44,362) | 12,618 (10,139 to 13,793), levels | 4,915 (4,456 to 5,356) |
| 8 ch, 250 MS/s, moderate | 48 (43 to 52) | 13 (12 to 14), levels | 8.9 (8.3 to 9.4) |
| 8 ch, 250 MS/s, dense | 12 (11 to 16) | 2.7 (2.4 to 3.1), levels | 1.2 (1.1 to 1.4) |
| 8 ch, 250 MS/s, steps | 31 (29 to 32) | 11 (11 to 12), levels | 5.4 (5.3 to 5.5) |
| 8 ch, 250 MS/s, random | 18 (15 to 21) | 4.0 (3.4 to 4.5), levels | 1.9 (1.7 to 2.2) |
| 16 ch, 125 MS/s, quiet | 51,062 (43,167 to 53,453) | 12,416 (10,738 to 13,544), levels | 4,400 (4,030 to 4,527) |
| 16 ch, 125 MS/s, moderate | 72 (71 to 76) | 18 (18 to 19), levels | 9.5 (9.4 to 10) |
| 16 ch, 125 MS/s, dense | 39 (36 to 42) | 8.3 (7.9 to 8.7), levels | 4.4 (4.2 to 4.6) |
| 16 ch, 125 MS/s, steps | 35 (35 to 35) | 11 (10 to 11), edge, levels | 2.7 (2.6 to 2.8) |
| 16 ch, 125 MS/s, random | 35 (34 to 40) | 6.8 (6.6 to 7.4), levels | 2.5 (2.4 to 2.7) |
| 32 ch, 50 MS/s, quiet | 55,045 (45,370 to 77,178) | 22,577 (21,053 to 28,103), levels | 5,130 (4,876 to 7,315) |
| 32 ch, 50 MS/s, moderate | 91 (88 to 108) | 22 (22 to 25), levels | 9.5 (9.0 to 11) |
| 32 ch, 50 MS/s, dense | 90 (88 to 100) | 21 (21 to 23), levels | 8.9 (8.8 to 9.4) |
| 32 ch, 50 MS/s, steps | 73 (73 to 86) | 22 (22 to 25), levels | 4.3 (4.2 to 4.9) |
| 32 ch, 50 MS/s, random | 86 (78 to 102) | 18 (16 to 21), levels | 4.0 (3.7 to 4.5) |

**This is below what the design of #508 says.** Its throwaway program, on the same kind of Mac at a load
of 2 to 5.6, gave at least 7 for looking alone and at least 1.5 with storing. Here it is:

- looking alone: below 7 for `dense` and `random` on 1 to 8 channels, and just below for `moderate` on 1
  channel and `random` on 16. The slowest is 2 channels, `dense`: 1.9, and 2.4 in its best round;
- storing and looking: below 1.5 for `dense` on 2 channels (1.1) and on 8 (1.2). On 2 channels it was 1.2
  to 1.3 at a load of 7 to 8, 1.0 at 10 to 19, and **0.9 in one round at 17: slower than the samples
  come**. Every other mode and signal kept up in every round.

What is known of the reason:

- **The busy Mac is a part of it.** The driver's stages alone took 1.3 to 2 times the December figures
  for `dense` ([below](#the-processor-time-of-the-intake-december-2026)) on 1 to 16 channels right after
  the first three rounds. That does not explain all of it.
- **Lists of changes are the slow case.** The store keeps a chunk as a list up to one change in 32
  samples, and `dense` on 2 and 4 channels stays just below that. Each 64 samples then hold a few
  changes, a number the processor cannot guess, on every channel of the condition.
- The design's program is not in the repository, so the two cannot be run side by side.

Tried and not taken: turning such a list into bits 4,096 samples at a time. In turn with this version, it
made the slowest condition on 4 channels, `dense`, 35 to 55 % faster, but `random` 15 to 25 % slower.

## The doubled rates (January 2027, issue #250)

4 channels at 1 GS/s, 8 at 500 MS/s, 16 at 250 and 32 at 125 are 500 MB/s of plain samples on a
link that carries about 300, so a busy signal comes as blocks of changes. `crates/engine`'s
`intake` bench has each mode with a quiet, ordinary (SPI at 10 MHz), busy (a 50 MHz bus) and
worst-case signal (noise held for as long as keeps it near 300 MB/s), as multiples of the mode's
rate: 1.00 is just in time. Apple M5 (4 fast cores and 6 others), no analyser.

```
LOGICA_BENCH_BLOCKS=changes LOGICA_BENCH_PIECE=4096 LOGICA_BENCH_STAGES=parts,engine \
  LOGICA_BENCH_SIGNALS='4ch1000*,8ch500*,16ch250*,32ch125*' \
  cargo bench -p logica-engine --bench intake
```

The whole path (the driver's stages, the engine's intake and the store with its working file) for
4 s, then the same as a ring capture of 256 MB (`LOGICA_BENCH_KEEP_MB=256`), before and after
this change, the two in turn three times: lowest / median. Other builds ran beside it, with a
one-minute load of 4.4 to 10 (median 6.6), so an idle computer does better.

| Mode, signal | Before | After | Ring before | Ring after |
|---|---|---|---|---|
| 4 ch 1 GS/s, busy | 0.76 / 0.88 | 1.17 / 1.39 | 0.73 / 0.97 | 1.16 / 1.26 |
| 4 ch 1 GS/s, worst | 0.73 / 0.74 | 1.11 / 1.39 | 0.72 / 0.92 | 1.06 / 1.11 |
| 8 ch 500 MS/s, busy | 0.88 / 0.93 | 1.05 / 1.26 | 0.92 / 1.17 | 1.30 / 1.34 |
| 8 ch 500 MS/s, worst | 1.02 / 1.12 | 1.11 / 1.31 | 1.01 / 1.33 | 1.40 / 1.51 |
| 16 ch 250 MS/s, busy | 1.27 / 1.30 | 1.61 / 1.84 | 1.13 / 1.56 | 1.63 / 1.66 |
| 16 ch 250 MS/s, worst | 1.25 / 1.27 | 1.45 / 1.48 | 1.19 / 1.52 | 1.31 / 1.50 |
| 32 ch 125 MS/s, busy | 1.68 / 2.37 | 1.88 / 2.39 | 1.45 / 2.05 | 1.84 / 2.19 |
| 32 ch 125 MS/s, worst | 1.42 / 1.43 | 1.34 / 1.39 | 1.83 / 1.83 | 1.78 / 1.79 |
| 4 ch 500 MS/s, busy | 1.57 / 1.78 | 2.08 / 2.25 | 1.22 / 1.74 | 2.14 / 2.19 |
| 4 ch 500 MS/s, worst | 3.15 / 3.21 | 3.12 / 3.21 | 4.29 / 4.32 | 3.85 / 4.37 |
| 8 ch 250 MS/s, busy | 1.85 / 2.18 | 2.39 / 2.76 | 1.57 / 2.00 | 2.67 / 2.80 |
| 8 ch 250 MS/s, worst | 3.19 / 3.29 | 3.02 / 3.20 | 3.49 / 4.21 | 4.02 / 4.29 |
| 16 ch 125 MS/s, busy | 2.36 / 2.40 | 2.65 / 3.32 | 1.72 / 2.24 | 3.17 / 3.25 |
| 16 ch 125 MS/s, worst | 3.31 / 3.35 | 3.13 / 3.31 | 3.04 / 4.20 | 3.15 / 3.53 |
| 32 ch 50 MS/s, busy | 6.8 / 8.1 | 7.0 / 7.3 | 7.8 / 9.0 | 7.5 / 8.6 |
| 32 ch 50 MS/s, worst | 3.80 / 3.91 | 3.68 / 3.79 | 5.14 / 5.25 | 5.25 / 5.25 |

Quiet and ordinary signals take the path at 5 times real time or more (one run each).

4 and 8 channels again with less beside them (load 2.8 to 3.9), 3 s, three times in turn, median:

| Mode, signal | Driver's stages, before > after | Whole path, before > after |
|---|---|---|
| 4 ch 1 GS/s, busy | 1.01 > 1.68 | 0.86 > 1.35 |
| 4 ch 1 GS/s, worst | 0.98 > 1.65 | 0.84 > 1.29 |
| 8 ch 500 MS/s, busy | 1.22 > 1.90 | 1.08 > 1.53 |
| 8 ch 500 MS/s, worst | 1.47 > 2.07 | 1.18 > 1.29 |

Each stage alone on one thread (`parts`, medians, doubled rates, busy and worst-case signals;
`before > after`). Framing is above 70 times real time everywhere.

| Mode, signal | Decoding | Feeding | Store (disk) |
|---|---|---|---|
| 4 ch 1 GS/s, busy | 0.98 > 1.28 | 2.56 > 3.83 | 1.28 > 1.88 |
| 4 ch 1 GS/s, worst | 0.97 > 1.29 | 2.28 > 3.89 | 1.84 > 1.91 |
| 8 ch 500 MS/s, busy | 1.21 > 1.44 | 3.49 > 7.32 | 2.57 > 2.46 |
| 8 ch 500 MS/s, worst | 1.52 > 1.58 | 3.26 > 4.44 | 1.81 > 1.95 |
| 16 ch 250 MS/s, busy | 1.66 > 1.93 | 1.94 > 3.20 | 3.34 > 3.51 |
| 16 ch 250 MS/s, worst | 1.92 > 2.21 | 2.04 > 3.22 | 2.23 > 2.29 |
| 32 ch 125 MS/s, busy | 1.97 > 2.39 | 2.60 > 6.60 | 4.03 > 4.25 |
| 32 ch 125 MS/s, worst | 4.12 > 4.61 | 3.98 > 6.73 | 1.84 > 2.19 |

**Which thread does what.** The device thread reads the link; `dla-framing` checks checksums;
`dla-decoding` reads the blocks in order; `dla-feeding` makes each channel's edges or bits; the
capture's intake thread applies them to the store, a channel after the other. Before, the decoder
made a run of every change of a busy signal, which the feeder then turned back into bits, and was
the limit; the store's thread was next.

**What changed.**

- A block of changes in which a quarter of the words or more change goes on as words of samples,
  as a plain block does, so no run is made of it.
- The decoding stage reads the blocks of changes of a busy batch on two threads: reading one needs
  nothing of the blocks before it. They are then taken in order.
- The store works out the level at each summary bucket's start from whether the buckets before it
  hold an odd number of edges, and sums the coarse summary from the fine one.

**What is left.** On this loaded computer 4 channels at 1 GS/s and 8 at 500 MS/s are at 1.1 to 1.4
times real time for a busy signal or noise. The decoding thread and the store's thread are still
the two long ones; the store could take its channels beside each other. Not measured: the reads of
the link themselves, and a run of this change against the analyser. The first device run of these
rates (2027-01-02, without this change) found the same limit: at 4 channels with 133 M changes/s
(275 MB/s) the decoding took one core fully, whole at a load of 3 and with losses after 8 s at 6.

## The live intake of the packed stream (December 2026)

`LOGICA_BENCH_PIECE` sets the bytes of the pieces the intake is fed (default 358,400). On macOS
the relay is read 4,096 bytes at a time, so the default does not show what that costs. Rough
figures for `pattern16` on the MacBook, other builds running beside it (2026-12-23, one run each):

| Piece | Stages on threads | Whole engine, 5 s |
|---|---|---|
| 4,096 | 333 MS/s (500 MB/s) | 240 MS/s (364 MB/s) |
| 358,400 | 391 MS/s (587 MB/s) | 338 MS/s (512 MB/s) |

### Blocks of changes (2026-12-24, issue #250)

`LOGICA_BENCH_BLOCKS=changes` packs the same signals into blocks of changes (ADR 0021), which no
released design sends yet. The bus signals are models of dense traffic at the stock analyser's top rates.
MS/s, the best of 3 runs on the MacBook below, other light work beside it; "one thread" is the
reader with the checksum and the decoder, "stages" the whole intake on its threads into a counting
sink, "size" the bytes of changes against those of today's blocks for the same samples.

| Signal | Stock's top rate | One thread, today / changes | Stages, today / changes | Size |
|---|---|---|---|---|
| `spi4`: SPI at 25 MHz, 4 channels | 500 | 1,635 / 1,074 | 2,403 / 1,262 | 38 % |
| `qspi8`: QSPI at 50 MHz, both edges, 8 channels | 250 | 641 / 422 | 1,037 / 599 | 83 % |
| `sdio8`: SDIO at 50 MHz, 8 channels | 250 | 857 / 473 | 1,202 / 625 | 68 % |
| `emmc16`: eMMC at 50 MHz, 16 channels | 125 | 473 / 249 | 184 / 185 | 80 % |
| `mix16`: SDIO, SPI, a UART and a clock, 16 channels | 125 | 498 / 235 | 157 / 157 | 92 % |
| `bus32`: SPI twice, JTAG and slow lines, 32 channels | 50 | 281 / 176 | 175 / 175 | 56 % |
| `pattern4` / `pattern8` | 500 / 250 | 1,513 / 1,081; 1,021 / 737 | 1,449 / 1,444; 1,138 / 1,100 | 14 %; 34 % |
| `pattern16` / `pattern32` | 125 / 50 | 739 / 516; 478 / 370 | 396 / 401; 387 / 402 | 36 %; 28 % |
| `sparse` | 250 | 3,772 / 4,692 | 4,235 / 5,680 | 19 % |
| `worst` (all plain) | 50 | 293 / 294 | 55 / 55 | 100 % |

So a dense bus decodes at 0.5 to 0.7 times the speed of today's blocks. In one thread that is 1.7
to 3.5 times the rate it is sampled at; the gate of #250 (slice B6) for a design at twice the stock's
rates is 2, which `qspi8` (1.7), `sdio8` and `mix16` (1.9) miss. On the driver's threads the 16 and
32 channel signals are as fast as today, because there the edges are the limit; `qspi8` and
`sdio8` have 2.4 and 2.5 times their rate. In one thread on `qspi8` the checksum is 22 % of the time,
reading the changes 39 % and making runs of them 37 %.

Machine: an Apple M5 MacBook (10 cores, 16 GB, macOS), Rust 1.100.0, `cargo bench -p
logica-engine --bench intake` (release, at most 4 build jobs). No hardware: the packed test
pattern is generated with the stream's own encoder (`devices/fnirsi-dla/protocol`) and fed
through the driver's `Intake` as fast as it is taken. Signals: `pattern32`, `pattern16`,
`pattern8` (the stream design's test pattern on 32, 16 and 8 channels), `sparse` (a bus-like
signal: a few lines that change now and then) and `worst` (every line random at every sample:
16 edges a sample). Pieces are 350 KiB, what one read of the relay gives at 100 MS/s. What the
USB reads themselves cost is not measured (needs the analyser).

The whole engine: a device thread feeds a real `capture.start` capture with a working file on
disk, and the host polls every 2 ms, as the MCP pump does. The "after" column is the same run
with the queue of #203 holding bytes. The pump rows are the same bench with `LOGICA_BENCH_PUMP_MS`
(a polling thread whose sleeps run long, as on a busy machine); 20 ms reproduces the soak's
17.6 MS/s at 32 channels and about 50 at 8.

| Whole engine, 6 s | Before | After |
|---|---|---|
| `pattern32`, pump 2 ms | 105 MS/s (264 MB/s) | 125 MS/s (313 MB/s) |
| `pattern8`, pump 2 ms | 161 MS/s | 167 MS/s |
| `pattern32`, pump 20 ms | 20.3 MS/s (51 MB/s) | 112 MS/s (281 MB/s) |
| `pattern8`, pump 20 ms | 53.3 MS/s | 117 MS/s |

Each stage alone, on 64 MiB of packed stream (best of 3; MS/s and MB/s of the packed bytes).
"Reader" is `packed::Reader` and the decoder; "feeder" adds the driver's conversion of runs to
each channel's edges; "relay" adds the owned copies into the engine's queue; "store" adds the
store's append on the calling thread (the working file on disk costs the same as memory: the
store writes in the background). The decoder's runs were calls through a pointer before the
second change; the "before" is the first column.

| Signal | Reader before / after | + feeder before / after | + relay | + store | Edges into the store |
|---|---|---|---|---|---|
| `pattern32` | 217 / 248 MS/s | 132 / 139 MS/s | 133 MS/s | 87 MS/s | 234 M/s |
| `pattern16` | 322 / 388 MS/s | 160 / 173 MS/s | 164 MS/s | 100 MS/s | 233 M/s |
| `pattern8` | 430 / 569 MS/s | 150 / 200 MS/s | 188 MS/s | 108 MS/s | 235 M/s |
| `sparse` | 1,806 / 1,958 MS/s | 1,303 / 1,334 MS/s | 1,288 MS/s | 993 MS/s | 167 M/s |
| `worst` | 123 / 147 MS/s | 35 / 36 MS/s | 28 MS/s | 7 MS/s | 140 M/s |

Where the time goes (a sample of the profile of the reader, decoder and feeder on `pattern32`,
one thread): the feeder's per-edge work 31 %, the decoder's `take` 27 %, the reader's block
check (mark, CRC, copy) 24 %, the run hand-offs between them 14 %, the rest 4 %. Nothing is
per sample that could be per run: a busy stream is a run for every sample, and an edge for
nearly every sample. The store takes 234 M edges/s and the device thread's reading and
feeding about 130 MS/s, so on this pattern the device's thread is the limit, then the store;
the 2 ms polling, the events (one a poll) and the working file are not.

Sustained, whole engine, `pattern32`, 60 s: 133 MS/s, 333 MB/s, steady from the first second
(polls 7 ms apart at most, longest 26 ms: the poll's 25 ms budget). That is 3.3 times what a
100 MS/s capture on 32 channels needs, and 1.3 times the 250 MB/s the link carries (after the
fixes below: 315 MS/s, 789 MB/s over 60 s on `pattern32`, and 431 MS/s, 442 MB/s on `plain8`,
steady from the first second, polls at most 37 ms long). A signal that is all edges (`worst`,
16 per sample) is the store's limit, 140 M edges/s then and 252 after, and no mode of the
analyser makes that.

### Every width, packed and plain, against the rates of #208 (December 2026)

The benchmark also takes `pattern4` (the test pattern on 4 channels) and `plain4`, `plain8`,
`plain16`, `plain32`: a busy bus whose value changes at every third sample, too often for the
runs to fit, so every block is a plain one (the stream a design sends when the signal is busy
at that width). It is 0.5 to 1 edge a sample, which is what a bus does; `worst` stays the
all-edges extreme. The rates the analyser is planned to reach (#208), and what the stock
firmware does (250 MB/s of raw blocks: 8 channels at 250 MS/s, 4 at 500, 2 at 1 GS/s, 16 at
125), are in MB/s of the stream: 512 MB/s is 1 GS/s on 4, 500 MS/s on 8, 250 on 16, 125 on 32.

Whole engine, 5 s, pump 2 ms, before the stages of #203 were split (main at #216):

| Width | Packed pattern | Plain, busy bus | Needed for 512 MB/s |
|---|---|---|---|
| W4 | 230 MS/s (117 MB/s) | 259 MS/s (133 MB/s) | 1,000 MS/s |
| W8 | 190 MS/s (190 MB/s) | 236 MS/s (242 MB/s) | 500 MS/s (250 for the first target) |
| W16 | 166 MS/s (249 MB/s) | 218 MS/s (298 MB/s) | 250 MS/s |
| W32 | 135 MS/s (338 MB/s) | 152 MS/s (415 MB/s) | 125 MS/s |

The first target, plain 8 channels at 250 MS/s, is missed by 6 %, with no headroom; 512 MB/s is
missed on every width (80 % of it at best, plain 32). Each stage alone, plain busy bus: reader
and decoder 930 / 526 / 446 / 239 MS/s on 4 / 8 / 16 / 32, adding the feeder 329 / 266 / 221 /
153 MS/s, adding the store 162 / 135 / 123 / 99 MS/s on the calling thread. The store takes 183
to 190 M edges/s on this signal.

Fix 1 (#203): a block's checksum was computed twice, by the reader to tell a block from bytes
that look like one and by the decoder. The decoder's `take_checked` skips the second. Stages
alone (reader and decoder / adding the feeder), before then after, MS/s:

| Signal | Reader and decoder | Adding the feeder | Whole engine |
|---|---|---|---|
| `pattern32` | 249 then 459 | 137 then 184 | 135 then 178 |
| `pattern8` | 569 then 1,008 | 173 then 210 | 190 then 201 |
| `plain8` | 526 then 872 | 266 then 301 | 236 then 232 |
| `plain32` | 239 then 458 | 153 then 227 | 152 then 204 |

`plain8` as a whole is not moved: its edges (0.7 a sample, 170 M edges/s at 250 MS/s) are
close to what the store takes on the engine's thread (183 M edges/s), so the rest of the way
is not in the reader.

Fix 2 (#203): the intake's stages on threads of their own (framing, decoding, feeding; the
device thread only reads the link), with queues bounded in bytes. The benchmark's engine stage
now also plays the stream from a template of blocks renumbered and re-checksummed by three
threads, because the encoder that made it was itself the ceiling at about 200 MS/s (`generator
alone`). The stages alone, into a counting sink, 256 MiB of stream, best of 3, MS/s (MB/s of the
stream): the host's intake without the store.

| Width | Packed pattern | Plain, busy bus | Whole engine, packed / plain |
|---|---|---|---|
| W4 | 431 (221) | 644 (329) | 218 / 246 |
| W8 | 389 (389) | 585 (599) | 187 / 223 |
| W16 | 389 (583) | 575 (786) | 186 / 223 |
| W32 | 396 (989) | 484 (1,321) | 188 / 227 |

So the host's intake takes 389 to 644 MS/s on every width (up to 1.3 GB/s of stream; 2.3 to 5
times the plain 8-channel 250 MS/s) and is no longer the limit. The whole engine does 186 to
246 MS/s because the store's append on the engine's thread is: 150 to 190 M edges/s on these
signals, which is what each of these rows needs (about one edge a sample, 0.7 on `plain8`).

Fix 3 (#203): the store's append of edges. It spent 4 to 7 ns on an edge (finding the chunk,
filling to the edge, the bookkeeping, again for every edge). `push_edge_run` takes the edges of
a list that fall in the open chunk together, as offsets or as raw bits, with the same state as
one at a time. The store stage alone, M edges/s inside the append, before then after:
`pattern32` 225 then 401, `pattern8` 212 then 403, `sparse` 166 then 351, `plain8` 182 then 359,
`plain32` 189 then 362, `worst` (every line at every sample) 135 then 252, so its whole stage
goes from 6.9 to 11.2 MS/s. What limited the 7 MS/s of `worst` is this append: 16 edges a
sample at about 7 ns each, once the chunk is raw bits (every chunk with more than 2^19 edges is,
and a dense line is), and the bits are written with a fill of the stretch before each edge and
a write of the edge's bit. A word at a time (the edges of one 64-sample word are one mask, a
prefix xor gives its levels) would be the next step and is not done: the append of 16 edges a
sample is 250 M edges/s at best, 16 MS/s of 32 channels, and no mode of the analyser sends that.

Whole engine, 5 s, pump 2 ms, after the three fixes, MS/s (MB/s of stream) against the targets
(first: plain 8 channels at 250 MS/s; second: 512 MB/s, which is 1,000 MS/s on 4, 500 on 8, 250
on 16, 125 on 32 channels):

| Width | Packed pattern | Plain, busy bus | Needed for 512 MB/s |
|---|---|---|---|
| W4 | 398 (208) | 522 (272) | 1,000 |
| W8 | 359 (363) | 448 (465) | 500 |
| W16 | 339 (514) | 423 (584) | 250 |
| W32 | 328 (827) | 393 (1,083) | 125 |

The first target is met with 1.8 times headroom. 512 MB/s is met on 16 and 32 channels,
packed and plain; on 8 channels plain is at 93 % and packed at 72 % of it, and on 4 channels
the rates (1 GS/s) are not reached: 4 and 8 channels are limited by the cost of a sample, not of a
byte (the host's intake alone does 585 MS/s on plain 8 and 644 on plain 4, the store's append
takes an edge in about 2.8 ns, and these signals have 0.7 to 1 edge a sample). Not tried: a store append a word at a time
(above). Plain blocks no longer become runs since: "The processor time of the intake".

Fix 3 (#203): busy blocks as bits, not edges. After the store took edges faster (#220) the
whole engine did 399 / 503 MS/s (packed pattern / plain busy bus) on 4 channels and 340 / 424 on
8, a sample costing 1.7 to 2.4 ns end to end. A profile of the whole engine on `plain4` (a
sample of every thread, 4 s) put the time in two places: the feeding thread, in the feeder's
per-edge work (`Feeder::place`, about 63 % of the thread's time, 0.63 edges a sample), and the
engine's thread, in the store's raw-bits append of an edge (`bits::fill` and `push_edge_run`,
about 75 % of that thread: once a chunk holds more than 2^19 edges, every edge fills the stretch
before it). Neither is per byte; both are per edge, and a busy narrow signal is an edge for
every other sample. `plain8` showed the same.

What changed: the feeder takes a block's runs together (`Feeder::block`). When a block's runs
average fewer than 32 samples, it writes the samples into a byte buffer (a store of eight bytes
a run), and every 16,384 samples hands the engine the bits of each channel that changes in
them, 64 samples to a word (`Block::Bits`, which the store already took, through
`push_bits`: a popcount for the edges of a word, a copy for raw bits). A channel that stands
still costs nothing; every channel is told the end with one `Advance`. Blocks of longer runs
(a quiet signal) stay edges, as did any capture with an input above the eighth (16 and 32
channels), whose samples do not fit a byte, until December 27 (below). The captured data is the same sample for sample:
the tests compare it with the edge path for every set of lines, runs of every length, lost and
damaged blocks, lengths that end inside a run and the buffer, and through the capture store
across its chunk boundary.

Whole engine, 5 s, pump 2 ms, one run each, MS/s (MB/s of the stream) before then after; W16
and W32 take the same path as before (the before is the benchmark of #220, the after is this
change's run: the differences there are the machine's noise, a relay test ran beside it):

| Width | Packed pattern | Plain, busy bus | Needed for 512 MB/s |
|---|---|---|---|
| W4 | 399 then 1,311 (209 then 676) | 503 then 1,502 (262 then 772) | 1,000 |
| W8 | 340 then 817 (345 then 829) | 424 then 920 (441 then 956) | 500 |
| W16 | 339 then 318 | 423 then 395 | 250 |
| W32 | 328 then 314 | 393 then 362 | 125 |

The stages alone, into a counting sink (the intake without the store): W4 1,416 packed and 1,962
plain, W8 1,069 and 1,304 MS/s. The decoder stage is no longer behind the feeding stage, so the
limits now are the feeding thread (the run expansion, then the bits' transposition, about 60 and
20 % of it on `plain4`) and the engine's thread (the store's `push_bits`, about a quarter busy).
The first target of #208 (4 channels at 1 GS/s, 500 MS/s on 8) is met on the host's side with
a margin of 1.5 and 1.8 on busy signals, 1.3 and 1.6 on the packed pattern; the USB reads are
still not in these numbers.

### Busy blocks of 16 and 32 channels as bits (December 2026)

Since 2026-12-27 (#396) busy blocks of 16 and 32 channels go to the engine as bits too, gathered as words of 32
lines. The reason is the store: a second of 32 channels at 50 MS/s with 24 million random steps (384
million edges) took it 1.02 s as edges and 0.15 s as bits, and the driver 0.36 and 0.05 s before that (the
store alone in memory, generated data). It could not keep up with edges, so the analyser's memory filled and samples
were dropped. The file is the same size either way, as the store chooses for each chunk how to keep it.

A block goes as bits from an edge in fewer than 32 levels on, as with 8 channels. Once samples are
gathered, 16 times fewer edges are enough: `pattern32` sits at the limit, and changing over from block to
block cost it a third of its rate.

Whole engine, 2 s, three rounds before and after in turn, median (least to most) in MS/s, other
builds running beside it (load 8 to 14). `worst` is a new random value at every sample:

| Signal | Before | After |
|---|---|---|
| `worst`, 32 channels | 10 (5 to 11) | 142 (109 to 190) |
| `pattern32` | 269 (222 to 270) | 364 (316 to 521) |
| `plain32` | 336 (256 to 398) | 342 (183 to 372) |
| `pattern16` | 280 (171 to 305) | 381 (366 to 534) |
| `plain16` | 337 (145 to 399) | 291 (200 to 458) |

On a DLA-32 Plus (2026-12-27) 32 channels at 50 MS/s passed `dla_accept` with `loop` at 12 million steps a
second, over 647 turns between plain blocks and blocks of changes. In a ring capture of 32 busy channels
1,701,135 edges at 47 places were compared, none wrong, and the kept part began on a whole chunk. The rates in
the table were not measured there.

### Folded 1 and 2 channels at 1 GS/s (December 2026)

The fast design's folded blocks (4 lanes, each sample 2 or 4 sample times of 2 or 1 channels,
#208) are unfolded by the feeder onto the channels (`Feeder::folded`). The benchmark takes
`fold2` and `fold1` (a busy signal: the 4-lane value changes every third sample, every block
plain) and `foldrun2` and `foldrun1` (the test pattern, blocks with runs). MS/s are of sample
times, the capture's, which is what 1 GS/s needs; MB/s are of the stream, which is a quarter or
an eighth of that. Same machine, one run each, while another agent was building on it (load
about 7), so a row may be off by a third; `plain4` was measured in the same run.

| Signal | Stages alone, counting sink | Whole engine, 5 s, pump 2 ms | Needed |
|---|---|---|---|
| `plain4` (4 channels, not folded) | 1,610 MS/s (824 MB/s) | 1,222 MS/s (630 MB/s) | 1,000 |
| `fold2`, busy, 2 channels | 2,791 MS/s (715 MB/s) | 2,405 MS/s (620 MB/s) | 1,000 |
| `fold1`, busy, 1 channel | 4,960 MS/s (635 MB/s) | 4,072 MS/s (526 MB/s) | 1,000 |
| `foldrun2`, pattern, 2 channels | 2,045 MS/s (523 MB/s) | 1,355 MS/s (351 MB/s) | 1,000 |
| `foldrun1`, pattern, 1 channel | 3,272 MS/s (419 MB/s) | 2,698 MS/s (350 MB/s) | 1,000 |

The first version unfolded every block into runs of sample times and went on as an unfolded
block does: a busy block then made two or four runs of one sample time for each folded sample, and
the engine took 525 to 690 MS/s (`fold2` 525, `fold1` 605, `foldrun2` 693), under what 1 GS/s
needs. Now a busy block goes into the byte buffer straight from a table of the 16 values of a
folded sample (its sample times as bytes, eight at a store as before), without making runs; only
blocks of long runs are unfolded into runs, which are one run for a value whose times are equal
and one for each time otherwise. The host side is no limit for 1 GS/s on 1 or 2 channels (1.4
to 4 times what it needs); the link's 128 and 256 MB/s are. The USB reads are not in these
numbers, and no device was used.

### The processor time of the intake (December 2026)

What the rate tables above do not say: how much of the computer a capture takes at the analyser's
own pace. `cargo bench -p logica-fnirsi-dla --bench intake_cpu` gives the driver's stages a
generated stream in reads of 4,096 bytes, as macOS does, and measures the processor time of all threads.
Same machine, no analyser. **What the table includes:** the driver's three stages, from the bytes of a
read to the edges and bits they hand on, into a sink that only counts. **What it leaves out:** the
USB reads, the capture store and the rest of the engine, so a whole capture gains less:

| What is counted | Less processor time on busy signals, plain blocks and runs |
|---|---|
| The driver's stages alone (the table below) | 61 to 87 % |
| The stages and a capture store in memory | 40 to 73 % |
| The whole of `dla_flow` on a DLA-32 Plus: the USB reads and the stages, no store | 34 to 47 % |

In the table below: processor seconds for a second of signal, median (least to most) of three rounds of two runs, before and after in turn, one-minute
load 2.0 to 4.7. `moderate` is 8 million changes a second of one line, `dense` 9 to 70
million, `steps` all lines at a new level 8 million times a second. A quiet signal takes 0.003 or
less either way.

| Mode, signal | MB/s | Before | After | MB/s with changes | Before | After |
|---|---|---|---|---|---|---|
| 1 ch, 1 GS/s, moderate | 126 | 0.49 (0.48 to 0.50) | 0.13 (0.13 to 0.14) | 11 | 0.23 (0.23 to 0.44) | 0.17 (0.17 to 0.18) |
| 1 ch, 1 GS/s, dense | 128 | 0.96 (0.95 to 1.21) | 0.14 (0.13 to 0.14) | 55 | 0.79 (0.78 to 0.97) | 0.52 (0.52 to 0.53) |
| 1 ch, 1 GS/s, steps | 29 | 0.11 (0.11 to 0.12) | 0.04 (0.04 to 0.05) | 6 | 0.10 (0.10 to 0.10) | 0.07 (0.07 to 0.08) |
| 2 ch, 1 GS/s, moderate | 154 | 0.51 (0.51 to 0.51) | 0.14 (0.14 to 0.14) | 13 | 0.22 (0.22 to 0.24) | 0.16 (0.16 to 0.17) |
| 2 ch, 1 GS/s, dense | 256 | 1.54 (1.53 to 1.59) | 0.21 (0.20 to 0.21) | 59 | 1.12 (1.08 to 1.14) | 0.67 (0.66 to 0.68) |
| 2 ch, 1 GS/s, steps | 256 | 0.80 (0.77 to 0.81) | 0.21 (0.20 to 0.22) | 13 | 0.16 (0.16 to 0.17) | 0.13 (0.13 to 0.14) |
| 4 ch, 500 MS/s, moderate | 35 | 0.13 (0.13 to 0.14) | 0.04 (0.03 to 0.07) | 13 | 0.14 (0.13 to 0.16) | 0.10 (0.10 to 0.10) |
| 4 ch, 500 MS/s, dense | 232 | 0.94 (0.92 to 1.08) | 0.19 (0.18 to 0.19) | 61 | 0.70 (0.67 to 0.75) | 0.43 (0.41 to 0.44) |
| 4 ch, 500 MS/s, steps | 256 | 0.81 (0.78 to 0.82) | 0.17 (0.16 to 0.18) | 21 | 0.18 (0.17 to 0.18) | 0.12 (0.12 to 0.12) |
| 8 ch, 250 MS/s, moderate | 33 | 0.23 (0.23 to 0.24) | 0.05 (0.05 to 0.08) | 14 | 0.23 (0.22 to 0.26) | 0.10 (0.10 to 0.10) |
| 8 ch, 250 MS/s, dense | 256 | 1.07 (1.06 to 1.22) | 0.15 (0.15 to 0.17) | 115 | 0.81 (0.81 to 1.01) | 0.64 (0.62 to 0.71) |
| 8 ch, 250 MS/s, steps | 256 | 0.75 (0.73 to 0.77) | 0.15 (0.15 to 0.15) | 33 | 0.27 (0.27 to 0.28) | 0.15 (0.14 to 0.15) |
| 16 ch, 125 MS/s, moderate | 33 | 0.13 (0.13 to 0.14) | 0.05 (0.04 to 0.07) | 15 | 0.14 (0.13 to 0.14) | 0.10 (0.10 to 0.10) |
| 16 ch, 125 MS/s, dense | 74 | 0.30 (0.29 to 0.33) | 0.10 (0.10 to 0.10) | 33 | 0.28 (0.28 to 0.32) | 0.20 (0.19 to 0.22) |
| 16 ch, 125 MS/s, steps | 66 | 0.28 (0.27 to 0.29) | 0.09 (0.09 to 0.10) | 45 | 0.26 (0.26 to 0.28) | 0.15 (0.15 to 0.15) |
| 32 ch, 50 MS/s, moderate | 66 | 0.20 (0.20 to 0.20) | 0.06 (0.06 to 0.10) | 17 | 0.13 (0.13 to 0.14) | 0.09 (0.08 to 0.09) |
| 32 ch, 50 MS/s, dense | 74 | 0.23 (0.22 to 0.24) | 0.07 (0.06 to 0.07) | 19 | 0.15 (0.14 to 0.17) | 0.10 (0.10 to 0.10) |
| 32 ch, 50 MS/s, steps | 82 | 0.34 (0.33 to 0.34) | 0.12 (0.12 to 0.13) | 56 | 0.30 (0.29 to 0.30) | 0.16 (0.15 to 0.17) |

The columns with changes are blocks of changes (ADR 0021) with plain blocks where they are smaller, read with the
draft reader of #250 merged on the measuring machine; `main` has no reader for them yet.

With a capture store in memory behind the stages (one round of two runs), today's blocks take 40 to
73 % less and blocks of changes 19 to 47 % less. Five of the rows with changes (moderate on 1, 2 and 4 channels,
steps on 16 and 32) are from five rounds more, 18 to 28 % less: in the first round they had
come out between equal and half slower. Such rows, at about twice the time and steady within a process,
come up before and after alike on this machine, so compare only runs taken in turn.

**On the analyser** (DLA-32 Plus, `dla_flow`, captures of 4 s, a busy signal from the test board,
2026-12-26, median of five; before the real-time scheduling below was added), processor seconds of the
process:

| Mode | MB/s | Before | After | Less |
|---|---|---|---|---|
| 1 ch, 1 GS/s | 28 | 0.92 | 0.55 | 40 % |
| 2 ch, 1 GS/s | 218 | 3.70 | 2.02 | 45 % |
| 4 ch, 500 MS/s | 163 | 2.82 | 1.52 | 46 % |
| 8 ch, 250 MS/s | 252 | 4.23 | 2.24 | 47 % |
| 16 ch, 125 MS/s | 73 | 2.16 | 1.43 | 34 % |
| 32 ch, 50 MS/s | 120 | 2.72 | 1.63 | 40 % |

A quiet signal takes 0.05 to 0.13 s of the 4 s either way.

#### On a busy computer

Ten busy loops on the ten cores, 8 channels at 250 MS/s, a busy signal (252 MB/s), 60 captures of
8 s for each row, the rows in random order within each of 60 rounds (2026-12-26, one MacBook with an M5):

| Version | Captures with a drop | Slower than the signal | Processor seconds, median |
|---|---|---|---|
| `main` before this change | 10 of 60 | 10 | 8.9 |
| The cheaper stages alone | 20 of 60 | 1 | 4.5 |
| The same, reads of 64 KiB with 16 waiting | 0 of 60 | 38 | 3.7 |
| The cheaper stages, the link read in real time | 0 of 60 | 0 | 4.7 |

(Slower: no drop, but at 249.3 MB/s or less, 1 % behind the signal.) So **the cheaper stages alone dropped more
often than `main`**, and the change is only in with the real-time scheduling. What held the stream
back was asking for the next read: about 40 us in the kernel instead of 3 when every core has other work.
Larger reads ask less often but are slower. How fast a stream that had waited in the analyser is taken in,
by the size of a read:

| A read | MB/s |
|---|---|
| 4 KiB (one burst) | 308 |
| 8, 16 or 64 KiB | 262 |

With 64 KiB the stream came at 249 MB/s under load, just behind the signal, so a longer capture would drop.
macOS takes at most 1,024 waiting reads on an endpoint. The policy is
`THREAD_TIME_CONSTRAINT_POLICY`, for the thread that reads and `nusb`'s event thread, only while the
stream is read (`crates/device/src/realtime.rs`). Not measured: Windows, Linux and other Macs.

All of this is `dla_flow`: the driver without the engine and the window. In the app, a window that follows the
capture costs samples at this rate with and without this change (#396).

#### Where it went

Before (8 channels, dense, 256 MB/s): the wakes of the threads for every read of 4 KiB
about a third; the checksum, the runs of plain blocks and the feeder about a sixth each. The
unpacking alone (framer and decoder) was a fifth. What changed:

- the framing stage takes 256 KiB at once, or what came in 4 ms;
- a plain block's samples go into the feeder's buffer as they are, not as runs;
- the checksum uses the processor's instructions for it (`crc32fast`, in the driver only);
- a block goes to the engine as bits when it has an edge in fewer than 32 levels (samples times
  lines). It was 32 samples a run, which took a moderate signal on 8 channels as bits although
  edges cost about half there.

Blocks of changes alone make `steps` cheap, because almost nothing goes out plain then, but not
`dense`, where a change is a run of its own. What is left with them is the feeder's work for each
run, then the reader's for each change. Handing blocks with a change in 16 words or fewer on as
words instead of runs was tried on an earlier state of this change (two runs each): on the dense
signal a half less on 1 channel, 40 % on 2, 10 % on 4 and 20 % on 8, but 40 to 70 % more on the
moderate signal on 2 to 8. Only blocks with many more changes should go that way; it belongs to #250.

### Readers beside a capture (December 2026)

`cargo bench -p logica-mcp --bench readers`: whether the intake keeps up while the window reads a running
capture (#396). No device: a driver brings a busy signal on 8 channels at 250 MS/s (256 MB/s) as an analyser with 512 MB
of its own memory does over a link of 308 MB/s, and drops what does not fit. Beside it run the live view's
reads, one after the other, and the minimap's twice a second: of one client, or of 36 at once, as many as
the window had under way before it waited for its answers. 20 s, 1,500 columns, on a
MacBook with an M5, 2026-12-27:

| | Alone or beside six busy loops, 4 runs | Beside a program that reads and decodes a 5 GB file, 3 runs | Minimap, median of a read (beside the program) |
|---|---|---|---|
| Before | nothing dropped, up to 0.8 s behind | 18, 24 and 29 % dropped | 1.1 to 1.4 s |
| Buckets in line with the levels of detail, and time for the intake (what is in) | nothing dropped, up to 0.04 s behind | nothing dropped, up to 0.25 s behind | 5 to 8 ms |
| Only the buckets in line | nothing dropped, up to 0.01 s behind | nothing dropped, up to 1.4 s behind | 5 to 7 ms |
| Only the time for the intake | nothing dropped, up to 1.0 s behind | 28, 36 and 37 % dropped | 1.5 s |
| Before, with a queue of 512 MiB instead of 64 | nothing dropped, up to 0.03 s behind | 0, 0.6 and 2.1 % dropped | 1.3 to 2.2 s |

And with 36 minimaps at once, nothing else running:

| | Dropped | Behind at most | Minimap, median of a read in the second half |
|---|---|---|---|
| Before, 2 runs | 21 and 29 % | 2.6 s | 5.4 and 5.6 s |
| Only the time for the intake, 2 runs | nothing | 0.00 s | 4.6 and 4.7 s |
| Only the buckets in line, 1 run | nothing | 0.00 s | 7 ms |
| Both (what is in), 1 run | nothing | 0.00 s | 7 ms |

The minimap's read was the cause: it read the capture's samples back from the disk, more the longer it
was, and the window asked again before it had its answer. The two parts protect from different things: buckets in line
keep a read short, and the time for the intake keeps many reads in a row from adding up. It does not help against a
single read longer than the 0.27 s that the queue holds. In the app, on a DLA-32 Plus with the same
mode, 14 of 14 captures of 20 s dropped 19 to 38 % before, and none with the minimap switched off.

## The engine and the MCP tools, before and after a round of speed-ups (December 2026)

Machine: a development laptop (Intel Core i7-1370P, Windows 11, Rust 1.100.0), not the reference
machine. "Before" is `main` at v0.1.0, "after" is the same code with the changes below, measured
one after the other. Runs on this laptop differ by up to about 1.5×, so a row is a change only
where it moves by more than that; the rows whose code did not change are there to show the noise.

### The MCP tools

`cargo bench -p logica-mcp` (the `tools` benchmark): every tool is called through a real MCP
client in the same process, so a number is what an agent waits for: the command, its text, and
the protocol's JSON both ways. Best of 5 for tools that only read, one run for those that change
the session. "Fixture" is `mystery_D.demo` (50 M samples, 6 channels); "large" is the synthetic
`mix-dense` program (5e9 samples, 8 channels, 23.7 M transitions, of which 22.5 M are a 25 MHz
stretch on channel 7).

| Tool call | Before | After |
|---|---|---|
| Fixture: `open_file` | 55 ms | 46 ms |
| Fixture: `session` | 0.44 ms | 0.40 ms |
| Fixture: `summarize` | 5.1 ms | 2.4 ms |
| Fixture: `measure` stats, one channel | 0.31 ms | 0.34 ms |
| Fixture: `decoder` add, PWM (999 frames) | 4.1 ms | 1.4 ms |
| Fixture: `get_decoded`, first page | 1.1 ms | 0.79 ms |
| Fixture: `render`, whole capture | 5.2 ms | 3.7 ms |
| Large: `capture` 5e9 samples | 714 ms | 724 ms |
| Large: `summarize` | 54 ms | 23 ms |
| Large: `summarize` a range in the dense stretch | 84 ms | 51 ms |
| Large: `measure` stats, the dense channel | 39 ms | 37 ms |
| Large: `measure` edges, 8 channels, first page | 4.0 ms | 3.5 ms |
| Large: `measure` edges, a page of 10,000 near the end | 45 ms | 46 ms |
| Large: `decoder` add, UART (60,000 frames) | 73 ms | 77 ms |
| Large: `decoder` add, I2C (50,000 frames) | 45 ms | 47 ms |
| Large: `decoder` add, PWM (159,999 frames) | 579 ms | 278 ms |
| Large: `decoder` add, PWM (44,998 frames) | 189 ms | 73 ms |
| Large: `get_decoded`, first page of 159,999 frames | 4.6 ms | 3.3 ms |
| Large: `get_decoded`, last page of 1,000 frames | 13.5 ms | 10.4 ms |
| Large: `get_decoded`, frames with a text that never occurs | 35 ms | 25 ms |
| Large: `search`, first 100 rising edges on the dense channel | 0.88 ms | 0.71 ms |
| Large: `search`, 1,000 PWM edges in the last second | 5.0 ms | 4.5 ms |
| Large: `search`, a pulse width that never occurs on the PWM (100 k edges) | 13.9 ms | 1.1 ms |
| Large: `search`, a pulse width that never occurs on the dense channel (22.5 M edges) | 2,870 ms | 103 ms |
| Large: `search`, PWM edges while another channel is low (rejects all) | 31 ms | 18 ms |
| Large: `search`, decoded frames by a text that never occurs | 35 ms | 29 ms |
| Large: `render`, whole capture / 4,000 pixels wide | 15 ms / 32 ms | 17 ms / 36 ms |
| Large: `show_user`, a marker | 0.53 ms | 1.0 ms |
| Large: `save_capture` to a new file | 46 ms | 48 ms |

What a call costs beyond its command: about 0.3 ms for the protocol on a small answer. A large
answer is mostly its JSON: the page of 10,000 edges takes the engine 6.5 ms including its text,
and the rest of the 46 ms is 700 KB of structured content written, sent and read again by the
benchmark's client.

### The engine

`cargo bench -p logica-synthetic` (the `baseline` benchmark, best of 5; the large capture one run).

| What | Before | After |
|---|---|---|
| Import `mystery_D.demo` (50 M samples, 6 channels) into the store | 46 ms | 33 ms |
| Detection on `mystery_D` (all protocols, 6 channels) | 4.7 ms | 2.4 ms |
| Streaming SPI decode of `mystery_D` | 0.039 ms | 0.048 ms |
| `.lacap` save / open of `mystery_D` (in memory, 18.7 KB) | 0.18 ms / 0.019 ms | 0.20 ms / 0.023 ms |
| Packed-sample ingest, 8 channels, 1 byte per sample (256 MB, a counter stepping every 16 samples) | 84 MB/s | 325 MB/s |
| 5e9 samples × 8 channels, synthetic `mix-dense`: create into a working `.lacap` on disk | 588 ms | 729 ms |
| … save in place / reopen / a set of queries | 78 ms / 26 ms / 0.83 ms | 60 ms / 23 ms / 0.36 ms |
| … file size, chunk cache high-water mark | 14.5 MB, 12.5 MB | the same |

These numbers are slower than the November ones below (WSL2 on the same laptop) for the rows that
write files or allocate much; Windows' file system and allocator account for that, not the code.

### What changed

- **Search for edges and pulses** looked up the level in the store for every edge it passed (a
  lock and a cache lookup each time). It now looks once and flips the level at every edge.
- **The edge iterator** on raw-bit chunks finds all transitions of 64 samples in one step instead
  of starting over for each edge: 22.5 M edges are read in about 100 ms instead of 190 ms.
- **Number formatting** (`format::sig`, `format::fixed`, and with them `time`, `hz` and `pct`)
  produced a 30-digit exact decimal expansion for every number, 1 to 2 µs each; PWM frames carry
  four of them. A correctly rounded expansion with eight guard digits decides the rounding in all
  cases but an exact 5 followed by zeros, and only those take the exact way. The result is the
  same text, about 0.2 µs per number.
- **Packed-sample ingest** went sample by sample and changed one level at a time. It now works a
  block of 4096 samples at a time and gathers the bits of the channels that change in it
  (`docs/architecture.md`, "Capturing"). It is above the 200 MB/s the DLA's stream mode needs.
- **Detection**: a preset (DMX512) ran its base protocol's detector a second time; each
  detector's result is now kept per bus. UART trial decodes copied all of a channel's edges for
  each of up to 14 trials, and now start with the first 64,000. The detection window is read from
  the store once, not twice; the median of periods is selected, not sorted for; equal pulse
  widths are counted in runs; edges of two channels are matched in one pass.
- **Text filters** on decoded frames compared in place instead of making a lower-case copy of
  every label and detail.

Not changed, and where the time goes now: adding a decoder costs 1.2 to 1.7 µs per frame, mostly
the ten or so small allocations for a frame's label and detail (Windows' allocator takes about
60 ns each). `render` is mostly PNG compression. Measuring a channel with a million edges in the
window takes about 25 ms in several passes over temporary lists.

## Resident memory of a long live capture (December 2026)

`crates/core/tests/resident.rs` with `LOGICA_RESIDENT_SECONDS=600`, release build, this Mac: 32
channels at 100 MS/s with an edge on every channel in every chunk (the regime of the cases (a)
and (b) of #186), 589 s of data into a working file on disk, cache budget 8 MB. The heap is
counted by an allocator; the cache's own bytes are taken off.

| | Heap beyond the cache | Per hour | Counted by the store (`resident_bytes`) |
|---|---|---|---|
| Coarse LODs resident (before) | 150.5 KB/s | 0.54 GB | 121.3 KB/s |
| Coarse LODs through the cache (ADR 0018) | 38.0 KB/s | 0.14 GB | 22.8 KB/s |

The issue measured 126 to 157 KB/s for the same regime. What is left is one summary per channel
and chunk with an edge; a ring capture (`keep`) holds steady.

## USB: the DLA-32 Plus (December 2026)

How Logica's own firmware and FPGA design compare with FNIRSI's on the analyser is in
[PERFORMANCE.md](../../devices/fnirsi-dla/docs/PERFORMANCE.md); last measured on 2026-12-31.

Measured on Windows 11 with WinUSB and nusb, sixteen 1 MiB reads queued
([protocol facts](../../devices/fnirsi-dla/docs/PROTOCOL.md)): Stream sustained at 250 MB/s; a
Buffer download runs at about 180 MB/s.

## The first window (November 2026)

The window budgets, measured in the first window's app by its Playwright performance test through
the same MessagePort path the window uses, and the packaged app's cold start by its smoke test.
That window is not in this repository, and neither is its test; the numbers are the mark the
redesigned one has to meet.
Machine: a development laptop (Intel Core i7-1370P, WSL2 with WSLg), not the reference machine, so
these are indications.

| Budget | Measured | Budget |
|---|---|---|
| App start to start screen, packaged, warm (median of 3, from starting the executable) | 215 ms | 1.5 s |
| Import and index `mystery_D.demo` (50 M samples, 6 channels), first view | 50 ms (open 48 ms) | 2 s |
| Open a 1e9-sample, 16-channel `.lacap` (13 M edges, 120 MB; `make_capture` example), first view | 237 ms (open 1 ms) | 2 s |
| Pan and zoom, 16 channels of that capture, 4 s of scripted wheel input | 60 fps, p95 16.8 ms, no frame over 33 ms | 60 fps, none over 33 ms |
| Change a decoder setting until the visible window can be redrawn (I2C, median of 5) | 6 ms (max 8 ms) | 100 ms |
| Renderer main-thread tasks over 50 ms during the above | none | none |

The large capture was made by the `make_capture` example (1e9 samples; square waves of a
different period per channel and a dense burst).

## The Rust engine (November 2026)

`cargo bench` (the `baseline` benchmark, release build, best of 5; the large capture one
run). Same machine as the baseline: Intel Core i7-1370P laptop, WSL2, Rust 1.100.0. Single-threaded
(`core` has no threads of its own). Numbers vary by up to about 3× between runs on this laptop
(an earlier run while four other builds were running gave 6.2 ms for detection), so compare the
order of magnitude, not the last digit.

| What | Rust | TypeScript baseline | Budget or target |
|---|---|---|---|
| Import `mystery_D.demo` (50 M samples, 6 channels) into the store | 17 ms | 75 ms | under 2 s |
| Detection on `mystery_D` (all protocols, 6 channels) | 1.8 ms | 12 ms | — |
| Streaming SPI decode of `mystery_D` | 0.017 ms | 0.2 ms | — |
| `.lacap` save / open of `mystery_D` (in memory, 18.7 KB) | 0.021 ms / 0.009 ms | 0.3 ms / 0.1 ms | — |
| 5e9 samples × 8 channels, synthetic `mix-dense` (23.7 M transitions): create into a working `.lacap` on disk | 0.23 s | 1.1 s | — |
| … save in place / reopen / a set of queries (level at a sample, edges in a window, LOD lookup) | 7.7 ms / 0.53 ms / 0.08 ms | 0.11 s / 0.01 s / 0.12 s | — |
| … file size | 14.5 MB | 58 MB | — |
| … peak resident memory of the whole test process (scale test, cache budget 8 MB) | 21 MB | 318 MB | under 1 GB |
| … chunk cache high-water mark (budget 64 MB; the whole capture's chunks are 12.5 MB) | 12.5 MB | 64 MB | the budget |
| Packed-sample ingest, 8 channels, 1 byte per sample (256 MB, a counter stepping every 16 samples) | 168 MB/s | not measured | 200 MB/s for DLA stream mode |

Packed ingest is below the DLA stream-mode rate. It is scalar and single-threaded (one level
change at a time). The DLA driver does not deliver packed samples in that shape (its data is
eight-sample groups with one byte per channel), so this row does not say how fast a DLA stream is
taken in; that has not been measured end to end. SIMD comparison of sample words and ingest
threads are the remedies if it proves too slow.

## Baseline to beat: the TypeScript prototype (November 2026)

The same storage and decoding design, implemented in TypeScript on Node 24. Machine: Intel Core
i7-1370P laptop, WSL2. Best of 5 runs, except the large capture (one run). The Rust engine must be
at least this fast on comparable hardware.

| What | Result | Budget or target |
|---|---|---|
| Import `mystery_D.demo` (50 M samples, 6 channels) into the store | 75 ms | under 2 s |
| Detection on `mystery_D` (all protocols, 6 channels) | 12 ms | — |
| Streaming SPI decode of `mystery_D` | 0.2 ms | — |
| `.lacap` save / open of `mystery_D` (in memory, 18.7 KB) | 0.3 ms / 0.1 ms | — |
| 5e9 samples × 8 channels, synthetic `mix` with a dense stretch (about 24 M transitions): create into a working `.lacap` on disk | 1.1 s | — |
| … save in place / reopen / a set of queries (level at a sample, edges in a window, LOD lookup) | 0.11 s / 0.01 s / 0.12 s | — |
| … file size | 58 MB | — |
| … peak resident memory of the whole test process | 318 MB | under 1 GB |
| … chunk cache high-water mark (budget 64 MB) | 64 MB | the budget |


