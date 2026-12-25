# The DLA-32 Plus hardware bench

This is how the analyser is exercised on real hardware: its own four PWM outputs feed inputs 0-3,
and an Arduino UNO R4 WiFi feeds inputs 4-21 with patterns, protocols and a DAC level. The rig
(`../driver/examples/dla_rig.rs`) runs the checks through the real driver; the sketch
(`arduino/dla_signal_gen/`) is the signal generator.

Everything here needs the analyser and the wiring; none of it runs in CI.

A second board is the bench's main tool for new work: the
[logic analyser test board](../../../bench/weact-h743/README.md), a WeAct Studio MiniSTM32H743VIT6. It
drives all 32 inputs, reaches the FPGA's JTAG port and the serial console, and has pins for the four
outputs. It is planned and not wired yet. Until 2026-12-25 that was an ST NUCLEO-H723ZG
([nucleo.md](nucleo.md)), whose program read the FPGA's ID and pins and found the FPGA pins of every
input (2026-12-11); the rig below still uses the Arduino. The long acceptance run with the Nucleo is in
[nucleo.md](nucleo.md#acceptance-run). Which voltage each threshold setting of our own design gives is
measured by the procedure in [threshold.md](threshold.md), not run yet.

## Wiring

The analyser's PWM outputs loop back to its inputs: P0-IN0, P1-IN1, P2-IN2, P3-IN3. The Arduino
adds 18 lines and a ground:

| Arduino | DLA input | Arduino | DLA input |
|---|---|---|---|
| D2 | IN4 | D10 | IN12 |
| D3 | IN5 | D11 | IN13 |
| D4 | IN6 | D12 | IN14 |
| D5 | IN7 | D13 | IN15 |
| D6 | IN8 | A0 | IN16 (DAC only) |
| D7 | IN9 | A1 | IN17 |
| D8 | IN10 | A2 | IN18 |
| D9 | IN11 | A3 | IN19 |
| | | A4 | IN20 |
| | | A5 | IN21 |

Plus Arduino GND to the analyser's ground. IN22-IN31 stay open (noise and crosstalk baseline).

The inputs are rated -40 V to +40 V with 250 kOhm and 15 pF (manual), so the Arduino's 5 V logic
needs no level shifting. A0 is the DAC, not a logic output: the sketch keeps it out of `SET`,
`SETM` and `PWM`. Its reference is the board's 5 V rail (4.8 V measured), so `DAC 1500` outputs
about 1.44 V; the rig's threshold check reports the level it actually sees.

## The sketch

`arduino/dla_signal_gen` takes one command per line on the USB serial port and answers one line
(`OK ...` or `ERR ...`). `PING`, `ID`, `SET <pin> <0|1>`, `SETM <18-bit hex>`, `ALL0`,
`PWM <pin> <hz> <duty*100>`, `PWMOFF <pin>`, `DAC <mV>` (0-5000), `PULSE <pin> <delay_us>
<width_us>`, `BURST <pin> <count> <period_us> <width_us>`, `PAT <id> <hz>` (counter, walking one,
PRBS8, alternating on D2-D9), `SPI <hz> <hex>`, `SPIREP <hz> <hex>` (repeats until `STOP`),
`UARTBIT <pin> <baud> <hex>`, `STATUS`, `STOP`, `RESET`.

Do not call `Serial.flush()` in the sketch: when the host closes the port while a reply is
pending, it blocks forever and the generator has to be reset (observed 2026-12-06).

On macOS, configuring the port with `stty` from another process did not take effect for the
reader; `tcsetattr` on the open descriptor did. The commands were therefore sent over termios
from a short host script; the rig itself never touches the Arduino, and any serial terminal can
send the same commands.

## The rig

```text
cargo run --release -p logica-fnirsi-dla --example dla_rig -- all
cargo run --release -p logica-fnirsi-dla --example dla_rig -- outputs
cargo run --release -p logica-fnirsi-dla --example dla_rig -- soak 240
```

`timing` reruns the three timing checks (set the Arduino to `DAC 2500` first); `probe` prints the
device; `limits` checks the refusals; `outputs` measures the four PWM outputs
against the sampler; `rates` captures the 1 kHz loopback at all fifteen rates with 1, 4, 8, 16 and
32 channels; `masks` checks channel sets and their order; `stream` checks long streams for gaps
through a known clock; `trigger` checks positions, AND conditions, a level chain and an
uncaptured source; `threshold <volts>` sweeps the threshold in 0.01 V steps around the level the
Arduino's DAC drives into IN16 (the operator sets it with `DAC`); `soak <minutes>` repeats five
captures with invariant checks; `usb` opens and closes the device 100 times.

## What has been measured (2026-12-06, DLA-32 Plus firmware 1.1, macOS arm64, USB 3)

- Identification: `usb/2`, `FNIRSI DLA-32 Plus`, 32 channels, 16 trigger levels, 5 Gbit/s.
- `dla_check` passes all 14 checks, including the whole 512 MB buffer at 32 channels and both
  trigger modes; `dla_rig all` passes all 88 checks.
- Outputs: 1 Hz to 20 MHz come out exact (measured against 1 GS/s); duty 1 % to 99 % is exact at
  1 kHz; 3.333333 MHz is a 300 ns period; outputs 0-3 are phase-aligned (0 samples apart).
- Rates: every one of the 15 rates with 1, 4, 8, 16 and 32 channels produced the exact period of
  the 1 kHz loopback, with no irregular edge spacing (39 captures).
- Channel sets: `[0]`, `[3,0]`, `[31,0]`, `[0,31]`, `[0,1,2,3]`, `[4,3,2,1,0]`, `[2,0,1,3]` and
  `[5]` all map their data to the right slots.
- Threshold: the 0.01 V step is real (the manual's 0.1 V step is coarse). With a 1.435 V input
  the flip is between 1.43 V and 1.44 V; with 2.395 V between 2.39 V and 2.40 V (1 M-sample
  captures, so the 1024-sample pipeline does not matter).
- The trigger index matches the requested position (1 %, 50 %, 99 %); the captured edge lands
  3-51 samples after it at 1 MS/s. An AND of two conditions, a three-level chain and a condition
  on an uncaptured channel all fired.
- Pulses: a 24 MHz SPI clock (24 ns high) is captured as 24-25 samples at 1 GS/s, 12-13 at
  500 MS/s, 6 at 250 MS/s and 2-3 at 100 MS/s, so a 2.5 ns pulse is still seen at 100 MS/s at the
  1.65 V threshold. The 2 ns claim needs a faster source than the bench has.
- Crosstalk: none. Eight channels driven by a 100 kHz PRBS and the SPI clock and data at 24 MHz
  left every other input, including the unconnected IN22-IN31, with no edges at 250 MS/s over
  16 ms.
- Trigger counts: at 100 Hz a count of 50, 100 and 200 delayed the trigger by 0.5, 1.0 and 2.0 s
  (one source period per count).
- Crash recovery: killing a 1 GS/s stream with `kill -9` and capturing again works; the next open
  stops the analyser and the 8 channel-set captures pass.
- **One stream discontinuity** in about 900 streams at 32 channels and 50 MS/s
  (2026-12-06): two periods of the 3 kHz channel were off by more than 335 samples. 120 targeted
  repeats, 60 idle and 60 with the host under CPU and disk load, showed none; `dla_rig gap`
  checks CH0's exact 50,000-sample period to find one.

## What this bench cannot verify

- The trigger's continuous flag: the rig's `trigger` command sends it on level 0; the capture
  still fired on level 1, so the flag has no visible effect (2026-12-06).
- The 2 ns minimum pulse width: the fastest source here is the Arduino's 24 MHz SPI, whose high
  phase is about 21 ns; a 2.5 ns pulse was still seen at 100 MS/s, but nothing near 2 ns exists.
- Hot-unplug: the analyser has to be pulled out by hand while a capture runs.
- Stream over USB 2, the DLA-16 Plus, and the Loop and Roll methods.
- Absolute accuracy of the threshold and of the timebase: the Arduino's DAC reference is the
  board's 5 V rail (about 4 % low) and there is no better frequency reference in the bench.

## Device behaviour the driver has to live with

- **A setup sent right after opening or after an output frame is ignored.** The capture then runs
  with the previous session's settings (seen as the old threshold). The driver now waits 500 ms
  after opening, after every stop and after an output change before the next setup; timing is the
  regression check.
- **A stopped Stream keeps sending.** A capture started right after a 32-channel 50 MS/s stream
  read the stream's tail as its own data. The driver now drains a stopped stream until the device
  has been quiet for 500 ms; timing checks that the next capture is clean.
- **A new threshold applies 1024 samples into the capture.** The first 1024 samples use the
  previous threshold, so a threshold sweep needs captures much longer than that (the rig uses
  1 M samples) and any capture's first 1024 samples are the ones to distrust after a change.
  This also looked like a stream fragment at first: a short capture after a threshold change
  showed a block of old-threshold data, and a throwaway capture "fixed" it by starting with the
  same threshold.
- **A capture setup re-phases the PWM outputs.** An instant 2.5 s capture of a 1 Hz output shows
  the first high phase 2.9 ms short and every later period exact, and the same phase on every
  capture: the output is restarted by the setup, so the trigger waits one period plus a few ms.
- **The trigger sample is near the edge, not on it.** A Stream that starts on a rising edge has
  its first sample 11 samples before it at 1 MS/s and 18-23 before it at 10 MS/s; a Buffer's edge
  lands 3-51 samples after the reported trigger index.
- **The filler follows the capture, but not always at once.** About 3 MB more arrive: after a
  1 s capture within a few milliseconds, after a 100 ms capture about a second later. The driver
  reads it before the next capture and when it closes the device, so it is never the start of the
  next capture.
- **A short capture's filler used to become the next capture** (#44). With one process per
  capture (`dla_levels`), about one capture in 40 read the capture before: the first samples
  were its pattern, the rest the filler's repeated memory. The filler of a 100 ms capture arrives
  about a second after it, after the process had stopped reading. The driver now reads it when it
  lets go of the analyser, and the stop's drain decides whether it is still due. `dla_stale`
  repeats the check (outputs mode needs PWM0-3 on IN0-3, threshold mode needs no wiring); the
  section below says what was verified on macOS. The Windows bench has yet to repeat the
  272-capture run.

`dla_filler` (an example of its own) shows when the post-capture filler arrives.

## 2026-12-12: the stale capture (#44), macOS

A DLA-32 Plus on a MacBook Pro (Apple M5), macOS 27.3 arm64, USB 3 at 5 Gbit/s, with PWM0-PWM3
wired to IN0-IN3 (no Nucleo): 32 channels, Buffer, 1 MS/s, 100,000 samples, threshold 1.65 V, and
a different 4-bit code on the four outputs for each capture.

- **The bug:** with one process per capture, as `dla_levels` does, one capture in about 40 read
  the capture before. Capture dumps showed the first 520 samples were the previous code and the
  rest the filler's repeated memory; the driver's timing showed the filler arrive about a second
  after the capture, after the process had stopped reading.
- **The fix:** with the filler read when the device is closed, 153 captures in separate processes
  and 20 with one open were all the code that was driven. Before the fix the same loop failed in
  about one run in 40.
- **Not part of this run:** the Nucleo (JTAG and the 32-input search), `dla_check` and
  `dla_rig all` (those passed on macOS on 2026-12-06, above), Stream over USB 2, the DLA-16 Plus
  and Linux. The Windows bench has not repeated the 272-capture run with the fix.

## Reproducing a failure

Keep the capture that shows it: the rig prints one line per check, and the soak prints the
scenario and the failing invariant. Add the check to `dla_rig` so it is run again.