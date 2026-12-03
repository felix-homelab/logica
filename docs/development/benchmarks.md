# Benchmarks

Measured numbers, newest first. All of them were measured in the first code base (`logica-rust`,
November 2026), before the restructuring; the engine code is the same, but **nothing here has been
measured again in this repository yet**. The budgets ([ui.md](ui.md#performance-budgets)) are
checked on a reference machine before a release; numbers from other machines are indications only.

## USB: the DLA-32 Plus (December 2026)

Measured on Windows 11 with WinUSB and nusb, sixteen 1 MiB reads queued
([protocol facts](../../devices/fnirsi-dla/docs/PROTOCOL.md)): Stream sustained at 250 MB/s; a
Buffer download runs at about 180 MB/s.

## The first window (November 2026)

The window budgets, measured in the first window's app by its Playwright performance test through
the same MessagePort path the window uses, and the packaged app's cold start by its smoke test.
That window is not in this repository; the numbers are the mark the redesigned one has to meet.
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


