# Acceptance run

The test Z1 of issue #241: the [logic analyser test board](../../../bench/weact-h743/README.md) drives
known signals on the inputs for hours, and [`dla_accept`](../driver/examples/dla_accept/main.rs)
captures them through Logica's driver and checks every wired input. **Nothing of it has run on
hardware:** the checker is tested on made-up captures, and the board's program has not been built for
the board.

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

The inputs lie on three ports (D: IN0-15; E: IN16-25; B: IN26-31). The inputs of one port switch
together, the ports one after the other, tens of nanoseconds apart as far as is known
([why](../../../bench/weact-h743/README.md#the-32-outputs)). The checker allows 500 ns
(`--tolerance-ns`) and its summary says where each port's edges really were. Which rates are exact is
[on the board's page](../../../bench/weact-h743/README.md#how-fast-the-pattern-runs).

## Wiring

Unpowered, by the [rules](../../../bench/weact-h743/README.md#rules-before-connecting-anything).
**Ground first.** Nothing of the analyser's PWM outputs goes to an input the board drives.

- **One wire:** P1 pin 19 (`D0`) to IN0, and ground: 2 wires.
- **All 32:** the board's [table](../../../bench/weact-h743/README.md#the-32-outputs), 33 wires.

## The commands, in order

1. Put the program on the board
   ([how](../../../bench/weact-h743/README.md#putting-a-program-on-the-board)).
2. Start the analyser with Logica's firmware and the capture design, on USB 3
   ([gateware/fast](../../../gateware/fast/README.md)).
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
| edges *out of place* | the right edge, further from its step than the tolerance |
| *not connected* | not one edge on that input |
| *carries the signal of INj* | two wires are swapped |
| *held* | no edge where some were due: what a drop looks like. An error unless the analyser reports at least as many places and samples |
| *missing*, *doubled* | the pattern goes on elsewhere: samples left out of the capture, or sent twice, with about how many |
| *not found* | the next edges are nowhere within 65,536 steps: check kind, rate and start value |

`PASSED`, exit code 0: nothing wrong and nothing dropped. `FAILED`, 1. Exit code 2: the only
fault is a drop the analyser reported.

What it cannot see: the analyser says how much it dropped but not where, so held stretches are
matched to its report by their number and length; a missing or doubled stretch shorter than the
tolerance passes for jitter; `rare` repeats every 5 s, so a stretch of exactly that length is
invisible in it (and `slow` and `burst` hold still for long). A capture that a firmware's relay
ends early is `FAILED` with the count of samples it reached.
