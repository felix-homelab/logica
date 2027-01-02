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
the finished capture gives. `capture` with `stop` ends it early; what arrived is kept. The same holds
when the analyser is unplugged: the capture ends and says so. Plug it in again to go on with a new one.

If data was lost, or if the device cannot tell whether any was (a DLA stream carries no counter),
the capture says so in its notes, and every summary repeats it.

### The computer stays awake

While a capture runs or waits for its trigger, Logica keeps the computer from going to sleep by
itself, and says "Keeping the computer awake" at the bottom of the window. The screen may turn
off. Once no capture is under way, the computer sleeps as you have set it up.

It does so on battery too: stop a capture that waits for its trigger if you do not need it any
more. It does not stop a sleep that you ask for: closing a laptop's lid, choosing Sleep or
shutting down ends what Logica can take in. On Linux it needs a desktop that takes such a request.
The engine without a window (`logica mcp --headless`) does not keep the computer awake.

### If samples are lost

At high rates the computer has to take in up to 250 MB every second. When it cannot, the device's memory fills
up and samples are lost; Logica says so and marks where.

- Close programs that use the processor a lot, and leave some room on the disk.
- Use fewer channels, or a lower sample rate.
- On Linux a very busy computer loses samples sooner than on macOS and Windows, where Logica's receiving
  goes before other programs.
- If captures lose samples that Logica 0.2 took in without a loss, start Logica with the environment variable
  `LOGICA_INTAKE` set to `poll`. It then receives the old way. A long request, such as adding a decoder,
  can cost samples that way. This setting is there for one release only, so please report what you saw.

## Keep only the newest part

A Stream capture "until I stop it" can run for days when it keeps only its newest part: switch on
"Keep only the newest part" and say how many seconds. Older samples are dropped while it runs.
Times still count from the capture's start.

The oldest samples are cut off wherever the traffic is, which can be in the middle of a packet, so
the first bytes after the cut can be misread. "Start at whole packets" (off at first) avoids that:
each decoder starts at its first whole packet after the cut. It can be switched before the capture,
or afterwards above the decoders, and undone.

- The samples before a decoder's start are kept. They are shown dimmed and can still be measured
  and searched; "Cut" on the time scale marks where the kept part begins.
- The decoder's view says where it starts and why. If no packet begins in the first tenth of what
  is kept (a line without pauses), it starts at a whole byte and says that this is not certain. If
  not even that is found, it starts at the cut.
- Add the decoders before or while capturing: only one that followed the capture knows where
  packets begin. One added later starts at the cut and says so, unless one with the same protocol
  and channels was there.
- The packet the cut falls into is lost: its beginning was already overwritten.

| Protocol | Where it starts |
| --- | --- |
| UART, DMX512 | the first byte after a pause; without a pause, a whole byte |
| SPI | the chip select, or the clock after a pause; without either, a whole word |
| I²C, CAN | the start of a transfer or message |
| SWD | a line reset, or a request with the right parity |
| JTAG | the first reset of the port; without one, the cut |
| I²S, PWM | the first whole word or cycle |
| NEC infrared, DHT, 1-Wire, WS2812 | the start of a message |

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

You can change an output while a capture runs. With Logica's own firmware that takes 0.1.1 or later.
With 0.1.0 Logica refuses the change, also a switching off, and does not make it later: stop
the capture, or set the output again once it has ended. If the analyser does not confirm a change,
Logica switches every output off and says so.

With Logica's own firmware the analyser switches its outputs off by itself when nothing reaches
it for a few seconds, as while the computer sleeps. With DLA firmware 0.1.0 that is about 4 seconds
while idle and about 7 seconds during a capture (measured on a DLA-32 Plus); 0.1.1 and later
switch them off after 5 seconds also during a capture. Logica then shows them as off
and says so; it does not switch them on again, you do.

## Sharing a device with an agent

Whoever uses a device first holds it; anyone else gets a clear "in use by …" message. The person
can always take a device over from an agent.

## Saving

A capture is saved as `.lacap`, with its decoders, markers and notes
([file formats](../formats/README.md)). Saving waits for a running capture to end.
