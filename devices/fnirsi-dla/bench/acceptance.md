# Acceptance run

The test Z1 of issue #241: the [logic analyser test board](../../../bench/weact-h743/README.md) drives
known signals on the inputs for hours, and [`dla_accept`](../driver/examples/dla_accept/main.rs)
captures them through Logica's driver and checks every wired input. **Short runs with
all 32 inputs passed on 2026-12-25 ([below](#what-has-been-run)); the long run is still to do.** The checker
itself is tested on made-up captures.

## The signals

Time on the board is a *step*. The level of each input at step `k` follows from the start value
alone, so the computer works out the same levels
([`pattern.rs`](../driver/examples/dla_accept/pattern.rs),
[`pattern.h`](../../../bench/weact-h743/weact_h743/pattern.h); a test compiles the second and compares the
two). Step 0 raises every driven input, after 100 ms of all low. The first second is busy on every
input whatever the kind: that is where the checker learns how fast the two clocks run against each
other.

| Kind | After the first second |
|---|---|
| `busy` | every input at random, anew at each step |
| `slow` | the same, a new value every 64 steps |
| `burst` | 1,024 busy steps, then held until step 65,536 comes round |
| `one<n>` | only INn at random, the others low (`one0` with one wire) |
| `rare` | all low, but every 5 s each input pulses for 4 steps, IN0 first: the events for a trigger |
| `loop` | `busy`'s first 1,024 steps again and again, step 0 with them: for dense signals at high rates |

The inputs lie on three ports (D: IN0-15; E: IN16-25; B: IN26-31). The inputs of one port switch
together, the ports one after the other, about 8 ns from the first to the last
([why](../../../bench/weact-h743/README.md#the-32-outputs)). The checker allows 500 ns
(`--tolerance-ns`), but less for `loop`, and its summary says where each port's edges really were. Which rates are exact is
[on the board's page](../../../bench/weact-h743/README.md#how-fast-the-pattern-runs).

`loop` runs at 10,000 to 30,000,000 steps a second, a divisor of 240,000,000; the other kinds end at
500,000. Its steps are short, so an edge may be one sample and 14 ns from its place (the board sends single
steps up to 13 ns late), and never half a step: from there on it would be the next step's. The checker
refuses what it could not judge fairly: fewer than 4 samples a step, or half a sample and 14 ns reaching half
a step. So 24 million a second is the most for 16 channels at 125 MS/s, 12 million for 32 at 50 MS/s, and
8 channels or fewer in the faster modes take all 30 million.

## Wiring

Unpowered, by the [rules](../../../bench/weact-h743/README.md#rules-before-connecting-anything).
**Ground first.** Nothing of the analyser's PWM outputs goes to an input the board drives.

- **One wire:** P1 pin 19 (`D0`) to IN0, and ground: 2 wires.
- **Four wires:** `D0` to `D3` (P1 pins 19 to 16) to IN0 to IN3, and ground: 5 wires, `OUT 0000000f`,
  `--wired f`.
- **All 32:** the board's [table](../../../bench/weact-h743/README.md#the-32-outputs) and **at least four grounds**, 36 wires.
  With one ground the check fails on short wrong pulses
  ([what was seen](../../../bench/weact-h743/README.md#four-grounds-and-soft-edges)). Leave `EDGES` at 0.

## The commands, in order

1. Put the program on the board
   ([how](../../../bench/weact-h743/README.md#putting-a-program-on-the-board)).
2. Start the analyser with Logica's firmware and the capture design, on USB 3
   ([gateware/fast](../../../gateware/fast/README.md)). **The design must be `fast release`, not
   `fast release pattern`**: the second makes its own pattern and ignores the inputs.
   `cargo run --release -p logica-fnirsi-dla --example dla_fw -- design` prints the name.
3. Open the board's serial port, for example `screen /dev/cu.usbmodem<number>`. What is typed is not
   shown; the reply is.
4. In it: `PING`, then `HELD` (before anything is driven; compare it with
   [what the bare board shows](../../../bench/weact-h743/README.md#before-the-first-wire)), then
   `OUT 00000001` for one wire or `OUT ffffffff` for all, and `DISP OFF`.
5. On the computer, in a second terminal, the checker with the same kind, rate and start value
   as the pattern will have:

   ```text
   cargo run --release -p logica-fnirsi-dla --example dla_accept -- busy 100000 1 --wired 1 --seconds 300 | tee accept.log
   ```

   Without `--wired`, every captured channel is checked. `--channels` (32) and `--rate`
   (50,000,000) choose the mode, for example `--channels 8 --rate 250000000`.
   At its end it also prints a line a stage of the driver's intake. When samples were dropped and the
   feeding stage was working all the time with full queues before it, this check was too slow for the
   signal, not the driver: `dla_flow` captures the same without a check.
6. When it says `Capturing`, in the serial terminal: `PAT busy 100000 1`.
7. When it has ended: `PAT STOP`, `STOP`.

**First the short run**, five minutes each of `busy`, `slow`, `burst`, `one0` and `rare`, first
with one wire, then with all 32. Each must end in `PASSED`. **Then the long one**: the same
command with `--seconds 43200` (12 h).

For a trigger: `PAT rare 100000 1` first, then the checker with `rare 100000 1 --trigger`. It
waits for a rising edge on the first wired input and checks from there.

## Reading the result

A line a minute of signal says the steps judged, how far the clocks are apart and the counts so
far; faults are listed as they are found (the first 40). At the end each wired input has a line,
then the held, missing and doubled stretches, then the verdict.

| It says | It means |
|---|---|
| steps *wrong* | the level at the middle of a step was not the pattern's, or an edge too many |
| steps *wrong* on many inputs, nothing held or missing | short pulses on the wires, not the analyser's fault: too few ground wires, or `EDGES` above 0 |
| edges *out of place* | the right edge, further than the tolerance from where that input's rising or falling edges are (they differ by up to 17 ns). A line of its own says by how much on average, from when to when and what share of the edges: nearly all of one input's by the same amount is a shift, about 1 % is steps the board sent late |
| *not connected* | not one edge on that input |
| *carries the signal of INj* | two wires are swapped |
| *held* | no edge where some were due: what a drop looks like. An error unless the analyser reports at least as many places and samples. The step a drop begins or ends in is judged too: only what held levels explain is forgiven |
| *short drops* | errors that levels held for a few samples explain, with too few edges missing to be sure. They count as errors unless the analyser reports that many drops more than were held |
| *missing*, *doubled* | the pattern goes on elsewhere: samples left out of the capture, or sent twice, with about how many. In `loop` at 75 MS/s and less one sample is enough, faster a stretch longer than 8 ns, by the mean of all edges, once the clocks' rate is known (0.2 s into the signal). A stretch within the tolerance is not named before that: from 0.1 s it shows as edges out of place, earlier it may pass, and so may one in the last tenth of a second of the run, which has no window after it. A stretch hardly longer than the 8 ns may show as edges out of place only |
| *the pattern was found at step ...*, again and again, then `FAILED` | the analyser runs the design `fast release pattern`, which ignores the inputs: load `fast release` |
| *not found* | the next edges are nowhere within 65,536 steps: check kind, rate and start value |

`PASSED`, exit code 0: nothing wrong and nothing dropped. `FAILED`, 1. Exit code 2: the only
fault is a drop the analyser reported.

What it cannot see: the analyser says how much it dropped but not where, so held stretches are
matched to its report by their number and length; a missing or doubled stretch shorter than the
tolerance passes for jitter; `loop` is the same every 1,024 steps, so a slip of exactly that many or a
multiple is invisible in it, and any other is told only within that; `rare` repeats every 5 s, so a stretch of exactly that length is
invisible in it (and `slow` and `burst` hold still for long). A capture that a firmware's relay
ends early is `FAILED` with the count of samples it reached.

## What has been run

On 2026-12-25, a DLA-32 Plus with Logica's firmware 0.1.0 and the design `fast release` 0.9.0 on USB 3,
IN0 to IN3 and ground wired, the board's display on, the driver of `main` at `181fb3c` with #338. **All six
passed**: no step wrong, nothing held, missing or doubled, and the analyser reported nothing dropped.

| Pattern | Steps/s | Mode | Seconds | Steps judged | Edges at most from their place |
|---|---|---|---|---|---|
| `busy` | 100,000 | 50 MS/s, 32 channels | 15 | 1,459,090 | 35 ns |
| `busy` | 500,000 | 50 MS/s, 32 channels | 8 | 3,796,395 | 20 ns |
| `slow` | 100,000 | 50 MS/s, 32 channels | 8 | 759,049 | 26 ns |
| `burst` | 100,000 | 50 MS/s, 32 channels | 8 | 759,082 | 33 ns |
| `busy` | 500,000 | 250 MS/s, 8 channels | 8 | 3,796,629 | 13 ns |
| `busy` | 500,000 | 100 MS/s, 16 channels | 8 | 3,795,544 | 20 ns |

That is about 26.1 million edges. The two clocks are 9.9 to 10.0 ppm apart.

### All 32 inputs

The same evening, with the same firmware and design and **four ground wires** (P2 43, P2 44, P2 15 and P1 1 on
the board, spread along the analyser's port) and `EDGES 0`. **All passed**: no step wrong, nothing held,
missing or doubled, nothing reported dropped.

| Pattern | Steps/s | Inputs | Mode | Seconds | Steps judged | Edges at most from their place |
|---|---|---|---|---|---|---|
| `busy` | 100,000 | 32 | 50 MS/s, 32 channels | 8 | 751,917 | 42 ns |
| `busy` | 100,000 | IN24 to IN31 | 50 MS/s, 32 channels | 5 | 451,784 | 45 ns |
| `busy` | 500,000 | 32 | 50 MS/s, 32 channels | 8 | 3,758,130 | 28 ns |
| `burst` | 100,000 | 32 | 50 MS/s, 32 channels | 6 | 552,036 | 30 ns |
| `busy` | 500,000 | IN0 to IN15 | 100 MS/s, 16 channels | 6 | 2,758,492 | 19 ns |
| `busy` | 500,000 | IN0 to IN7 | 250 MS/s, 8 channels | 6 | 2,753,897 | 16 ns |
| `rare`, with the trigger | 100,000 | 32 | 50 MS/s, 32 channels | 12 | 1,200,011 | 39 ns |

With all 32 inputs busy the ports are at D -3 ns, E +1 ns and B +5 ns from their place.

**Two settings failed**, and both are needed. One ground wire: 1,630 steps wrong in 5 s with `EDGES 0` and
4,250 with `EDGES 3`. Four grounds with `EDGES 3`: 32 steps wrong on 8 inputs. Nothing was held or missing in
any of them, so the analyser lost nothing. That the pulses come from the shared ground is inferred from these
runs, not measured with an instrument.

### Dense signals

`loop` on the same wiring and day, with the same firmware and design, about 3 s a run (32 inputs at 2 and
6 million: 2 s). `PAT STATUS` said that no step was missed.

| Steps/s | Inputs | Mode | Steps judged | Edges at most from their place | |
|---|---|---|---|---|---|
| 2,000,000 | 32 | 50 MS/s, 32 channels | 3,672,069 | 29 ns | passed |
| 6,000,000 | 32 | 50 MS/s, 32 channels | 11,026,344 | 30 ns | passed |
| 12,000,000 | 32 | 50 MS/s, 32 channels | 34,105,395 | 30 ns | passed, with `EDGES 3` too |
| 24,000,000 | 16 | 125 MS/s, 16 channels | 68,050,768 | over 16 ns | no step wrong, 898 edges out of place |
| 30,000,000 | 8 | 250 MS/s, 8 channels | 85,128,538 | 11 ns | passed |
| 30,000,000 | 4 | 500 MS/s, 4 channels | 85,291,797 | 9 ns | passed |
| 30,000,000 | 2 | 1 GS/s, 2 channels | 85,058,864 | 8 ns | passed |
| 30,000,000 | 1 | 1 GS/s, 1 channel | 85,202,610 | 8 ns | passed |

These ran with a tolerance of at most three eighths of a step. The 898 edges are the board's 13 ns and the 8 ns
of a sample, which the tolerance above now allows for; that has not been run again. At 30 million, 16 channels
gave 2,000 wrong steps, all on IN11, and 3,788 edges out of place: the checker now refuses that combination.

### Decoders over the wires

`dla_play` has the board play generated signals, captures them, and compares what Logica detects and decodes
with the generated original: every frame's text and problems, its place, and the packets. A place may be off by
half a step and 35 ns at each of two edges, and by the clocks; so may a duration that a frame's text names.

```
cargo run --release -p logica-fnirsi-dla --example dla_play -- /dev/cu.usbmodem1101
```

The port is the board's; names behind it play only those signals, and `dla_play list` shows them. IN0 to IN3
must be wired. It works on macOS and Linux.

On 2026-12-25 with a DLA-32 Plus on Logica's firmware 0.1.0, **12 of 16 came back right**: UART at 115,200 baud,
SPI at 1 MHz, I2C at 100 and 400 kHz, CAN, SWD, JTAG, servo PWM, NEC, DHT22, 1-Wire and DMX512. The other four
need 20 million steps a second or more (UART at 3 Mbaud, SPI at 5 MHz, I2S, WS2812), and the board itself missed
steps, so they say nothing about the analyser. The board's program was changed for that and has
not been run again.

The generated signals are kinder than real ones: SPI has long pauses, because with short ones it is not
detected ([#349](https://github.com/felix-homelab/logica/issues/349)), and I2S has a clock of 3 MHz instead of
3.072, which the board's steps cannot make evenly.

**Not run yet:** the five minutes of each kind, `one<n>` with four grounds, and the long run.
