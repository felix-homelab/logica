# Capture

How capturing works in Logica, whichever way you drive it: in the app's analyser panel, or by
asking an agent connected through [MCP](mcp.md). The steps below name the tools an agent uses, so
you can ask for exactly what you want.

## Devices

| Device | What it is |
|---|---|
| FNIRSI DLA-16/32 Plus | 16 or 32 channels, up to 1 GS/s. [What it can do and how to set it up](../../devices/fnirsi-dla/README.md) |
| Virtual analyser | A program that generates UART, I²C, SPI, PWM, ADC readings, clocks and noise, for trying Logica without hardware: `cargo run -p logica-vla` ([its page](../../devices/virtual/analyser/README.md)) |

A DLA that runs Logica's own firmware (not FNIRSI's) carries a badge with that firmware's
version, such as "Logica 0.1.0", on the start screen and in the analyser panel; one on FNIRSI's
firmware has none.
"About this analyser" says whose firmware it is.

`list_devices` shows what Logica found, with each device's state, who is using it, and what it can
do: the rates for each number of channels, the modes, the threshold range, the trigger levels and
the outputs. If a device needs a driver or a permission, the entry says what to do.

Only one program can use an analyser at a time. Quit the vendor's app (DLA_Logic) before capturing
with Logica; while it is open, Logica lists no analyser.

## Choosing what to capture

A capture is set up with:

- **Channels**, and a name for each if you like.
- **Sample rate**, in samples per second. A device samples all its channels at one rate. Rule of
  thumb: at least four times the fastest signal, ten times for comfort. The window offers rates
  from 50 MS/s up; the command line and agents can still ask for slower ones. A device that has
  nothing that fast keeps all its rates. A rate that is too fast for the channels you enabled says
  how many it allows, for example "1 GS/s (max 2 channels)".
- **Length**, in seconds or samples.
- **Mode**, where the device has a choice:
  - **Buffer**: the analyser records into its own memory at full speed, then sends the data. The
    fastest rates, a limited length: the channels share that memory, so fewer channels record
    for longer. The window shows the longest capture for the channels you chose.
  - **Stream**: the data is sent while it is recorded. Any length, but the rate is limited by what
    USB carries.
- **Threshold**: the voltage above which a line counts as high, where the device can set it.
- **Trigger**: a condition the analyser waits for before it records, where the device has one.

If something cannot be done, Logica says why and what would work ("250 MS/s is the maximum with 17
or more channels"), before it touches the hardware.

## While it runs

The capture is there from its first data: it can be looked at, measured and decoded while it
grows. A decoder added during a capture follows the data and ends up with exactly what a decode of
the finished capture gives. `capture` with `stop` ends it early; what arrived is kept.

If data was lost, or if the device cannot tell whether any was (a DLA stream carries no counter),
the capture says so in its notes, and every summary repeats it.

## Several devices at once

Several devices can capture at the same time, each into its own capture or all into one. In one
capture their channels follow each other, named by device ("Bench: TX", "Second: TX"), all at the
same rate. In the window, set up each analyser once in the analyser panel, then choose one and
switch the others on under "Other analysers".

Devices do not share a clock. Lined up at their starts they are close but not exact, and drift
apart. If one signal is wired to every device (any line will do), Logica lines them up by its
rising edges and follows each clock's drift; the capture's notes say where each device's start
fell and how far its clock ran off. This has been tried with virtual analysers, not yet with two
real ones.

## Outputs

The DLA-32 Plus has four PWM outputs. Driving a pin can damage what it is wired to, so outputs are
off by default, off again whenever Logica connects or disconnects, and switched on only by the
person in the app after a confirmation. An agent cannot switch them on, whatever it is started
with. In the window, open the analyser panel, choose "Set up" under Outputs, set the frequency
and duty and switch the output on; Logica asks once more before it drives the pin.

With Logica's own firmware the analyser switches its outputs off when nothing reaches it for 5
seconds, as while the computer sleeps. Logica then shows them as off and says so; it does not
switch them on again, you do.

## Sharing a device with an agent

Whoever uses a device first holds it; anyone else gets a clear "in use by …" message. The person
can always take a device over from an agent.

## Saving

A capture is saved as `.lacap`, with its decoders, markers and notes
([file formats](../formats/README.md)). Saving waits for a running capture to end.
