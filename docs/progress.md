# Where the project stands

A map of the whole project as a tree: what works, what is in progress and what has not been
started. It describes the commit it is in, not a release. A change that moves a line of this
map changes the map in the same pull request.

How to read it:

- `[x]` done: it works, and the line says how that is known.
- `[~]` in progress: part of it works; the lines below it say which part.
- `[ ]` not started.
- "on a device" means one FNIRSI DLA-32 Plus, the maintainer's. What has run on a
  DLA-16 Plus says so: one, tested by its owner with a trial build of our firmware.

Details are in the document each branch names.

```text
Logica
│
├── [x] Releases
│   ├── [x] Logica 0.5.0 (2027-01-01); CHANGELOG.md has each release
│   ├── [x] DLA bootloader 0.1.1 (2026-12-27), one image for both models
│   └── [x] DLA firmware 0.1.0 (2026-12-31, signed tag dla-firmware-v0.1.0): one MCU
│           firmware, and an FPGA design and so a package for each model. DLA firmware 0.1.1
│           (2027-01-01): new MCU firmware, the FPGA designs' sources unchanged
│
├── [x] The application
│   ├── [x] Engine (crates/core, protocols, formats, device, engine)
│   │   ├── [x] Capture store with chunked transitions; time is the sample index
│   │   ├── [x] Sessions, the command API, events
│   │   ├── [x] Undo history: every mutating command has its inverse
│   │   ├── [x] Device leases for hardware commands
│   │   ├── [x] Hardened against bad input: seeded fuzz and soak tests for the importers, the
│   │   │       .lacap reader, the decoders, the undo history and the MCP server (stdio and
│   │   │       HTTP); the store holds at most 2^53 samples (a quiet stretch is one
│   │   │       summary in memory and one record in .lacap 1.1) and the history 10,000
│   │   │       entries
│   │   ├── [x] The contract is defined once; the TypeScript types are generated from it
│   │   ├── [x] Live capture limits: a warning, then an end with the reason, before memory or
│   │   │       disk run out; a full disk loses nothing (ADR 0018); the window says both
│   │   ├── [x] Ring capture: keep the last N seconds or megabytes (engine, MCP and window); each
│   │   │       decoder can start at its first whole packet after the cut
│   │   └── [ ] Resident memory flat however long a capture runs (coarse LODs through the
│   │           cache: a quarter of the growth is left, the summaries)
│   ├── [x] Protocols
│   │   ├── [x] Decoders: UART, SPI, I²C, I²S, CAN, JTAG, SWD, PWM, NEC infrared, DHT,
│   │   │       WS2812, 1-Wire, DMX512
│   │   ├── [x] Protocols of one's own, described as JSON
│   │   ├── [x] Stacked decoders: SPI flash on SPI, I²C EEPROM on I²C, suggested with the reason
│   │   ├── [x] Detection with the evidence in words, bus grouping
│   │   ├── [x] Streaming decode while a capture runs
│   │   └── [x] Generators, for tests and the virtual analyser
│   ├── [x] Analysis
│   │   ├── [x] Frequency, period, duty cycle, pulse widths; a byte analyser
│   │   ├── [x] Search over edges, decoded data and values
│   │   └── [x] Virtual analog channels: ADC over SPI, I²C or a parallel bus, PWM level,
│   │           PDM, math on those; export as CSV
│   ├── [x] Files
│   │   ├── [x] Opens .lacap, FNIRSI .demo, sigrok .sr, VCD
│   │   └── [x] Saves .lacap, one file that survives an interrupted save
│   ├── [x] MCP server: open, capture, decode, search, measure, render, point out;
│   │       every agent action is recorded and can be undone
│   ├── [x] Command line: inspect, convert (whole or not at all), open, mcp (also headless
│   │       over stdio)
│   ├── [~] Desktop window (Electron, React; being rebuilt, docs/development/ui.md)
│   │   ├── [x] Start screen: open a file, the analysers found, how an agent connects
│   │   ├── [x] Captures as tabs; save, save as, close with a question
│   │   ├── [x] Waveform: level-of-detail drawing, zoom and pan, cursors, markers, trigger,
│   │   │       minimap, decoded data in the rows, virtual analog rows
│   │   ├── [x] Measure a stretch, snapping to edges
│   │   ├── [x] Decoders from the toolbar, stacked decoders from the decoder they read
│   │   ├── [x] Analyser panel, live capture, settings dialog, command palette, themes
│   │   ├── [x] Firmware update dialog for an analyser in our bootloader
│   │   ├── [ ] Saved capture presets
│   │   ├── [x] The computer kept awake while a capture runs or waits for its trigger (#518; tried on macOS only)
│   │   ├── [ ] The analysis views in detail; how panels dock; the minimum window size
│   │   └── [ ] How components are documented and checked by eye
│   └── [x] Packaging: installers per system, a smoke test of the packaged app, end-to-end tests
│
├── [~] Devices on their makers' firmware
│   ├── [x] FNIRSI DLA-32 Plus (devices/fnirsi-dla)
│   │   ├── [x] Buffer and Stream capture, 1 MS/s to 1 GS/s
│   │   ├── [x] Trigger with 16 levels and a chosen position; threshold
│   │   ├── [x] The four PWM outputs, switched only by the person
│   │   ├── [x] Tested for capture on Windows and macOS
│   │   └── [ ] Linux: not run with this driver
│   ├── [~] FNIRSI DLA-16 Plus: model check and limits, tested against recorded USB traffic;
│   │       with FNIRSI's firmware never run on hardware
│   ├── [ ] WeAct Studio Logic Analyzer V2 (devices/weact-la): the protocol written down from
│   │       the maker's description, with its wire format in a crate; no driver yet; nothing tried
│   │       on a device (#324)
│   ├── [x] Virtual analyser (logica-vla): live capture without hardware, every system
│   └── [x] Synthetic device, in process, for tests and benchmarks
│
└── [~] The DLA with firmware and gateware of our own
    │   Goal: compression, more stable than the stock device, and better than it
    │   (gateware/README.md). Released as DLA firmware 0.1.0 (2026-12-31): the
    │   analyser starts our design from its flash, and Logica captures from it in
    │   Stream on USB 3 and installs updates.
    │
    ├── [x] Compared with FNIRSI's firmware and design on a device (2026-12-27 and 29 with an
    │       older image of ours, the released 0.1.0 alone on 2026-12-30 and 31;
    │       devices/fnirsi-dla/docs/PERFORMANCE.md): with real signals no loss on either at
    │       the top rates of 2 to 32 channels, the trigger's edge at sample 32 with ours
    │
    ├── [x] Bootloader for the MCU (firmware/bootloader)
    │   ├── [x] Checks the application at every start; flash commands over USB 2;
    │   │       can replace itself; fits the 4 KiB the board leaves
    │   ├── [x] Runs on a device; FNIRSI's firmware was put back through it
    │   ├── [x] The app lists an analyser that waits in it and writes firmware to it
    │   └── [~] Both images in one safe order, the watchdog only for our own firmware:
    │           tested with a stop at every step on the simulated flash. On a device,
    │           with bootloader 0.1.1 (2026-12-26): FNIRSI's image was written
    │           over itself, and the watchdog brought a hung firmware back into
    │           the bootloader; updates whose host died were finished by a
    │           second try. The cable was pulled twice while the FPGA image was
    │           written, and the update then went through (2026-12-30); a power cut
    │           at the other moments has not run (#240,
    │           devices/fnirsi-dla/docs/first-flash-write.md)
    │
    ├── [~] One file with the MCU firmware and the FPGA design, for updates (#240)
    │   ├── [x] Its format, reader, writer and a tool (devices/fnirsi-dla/docs/package.md):
    │   │       tested and fuzzed with made-up images
    │   ├── [~] The driver updates from it, to ours, between ours and back to FNIRSI's: tested
    │   │       with a stop at every step on the simulated flash. On a device one ran,
    │   │       from our firmware with FNIRSI's design to ours (2026-12-26): after
    │   │       unplugging, our design started from the flash and captured right. Back to
    │   │       FNIRSI's pair and to ours again ran with the bench tool (2026-12-26), both
    │   │       captured right; not from the app (devices/fnirsi-dla/docs/first-flash-write.md,
    │   │       section 8)
    │   ├── [~] An analyser with our firmware can be updated from the app, and says when it
    │   │       needs it (#315): tested on the computer; the update ran on a device, also again
    │   │       after the cable was pulled (2026-12-30, twice)
    │   ├── [~] A package for the DLA-16 Plus is installed like the other one, and the
    │   │       dialog says what was tried on that model (#454): tested on the computer; 0.1.0
    │   │       published one, which has not run on a DLA-16 Plus
    │   ├── [x] A page for owners (docs/user/dla-firmware.md): in the repository
    │   ├── [x] Releases of its own (dla-firmware-v*, signed description), for the packages
    │   │       of both models in one (#454): 0.1.0 published from its signed tag on
    │   │       2026-12-31. Files from a trial run of the workflow passed the bench tests
    │   │       and 12 hours on a DLA-32 Plus first (2026-12-30 and 31)
    │   ├── [~] Logica says when GitHub has newer DLA firmware, on both models, after checking
    │   │       the maintainer's signature (ADR 0025, #436): tested against a made-up GitHub
    │   │       and once against the published 0.1.0; in Logica from 0.5.0
    │   ├── [~] Logica downloads that firmware when asked, checks it and offers to install it
    │   │       (#436): tested with a pretend analyser; not run on a device; in Logica from 0.5.0
    │   ├── [ ] The same for a newer bootloader (#439): not built
    │   └── [x] No release of Logica carries it: that part of the release workflow and its
    │           scripts are gone (ADR 0025)
    │
    ├── [~] MCU firmware (firmware/application)
    │   ├── [x] Starts under the bootloader; clock; USB 2; identity; the way back to the
    │   │       bootloader without a flash write; watchdog. Runs on a device; 0.1.0
    │   │       installed on 2026-12-24 (watchdog off), and it answered 15 to 20 s after
    │   │       the restart where the image before took under 5 s: likely a lost
    │   │       answer on USB 2 (#313), fixed in code, not run on a device. The image of
    │   │       2026-12-25 answered after 4.2 s, on USB 3
    │   ├── [x] The host lists an analyser that runs it; on USB 2 it says why it cannot
    │   │       capture
    │   ├── [x] Switches the FPGA's supply; reads its ports; pulls and drives single lines
    │   ├── [~] On a model it does not know it drives nothing, and a design made for the other
    │   │       model it switches off; it says why (#454): tested on the computer, not run on a
    │   │       device; the designs of 0.1.0 say their model
    │   ├── [~] USB 3 by itself from power-on, back to USB 2 when that fails, always with a
    │   │       way to the bootloader, and back to USB 3 after a computer slept (#240): on
    │   │       USB 3 by itself on a device after a restart (2026-12-25, once) and after cold
    │   │       plug-ins (2026-12-29, 14 of 14, a trial image); the way back to USB 2 and
    │   │       sleep tested on the computer only
    │   ├── [~] Restarts the FPGA once after plugging in, so that the inputs see a signal that
    │   │       begins later (#449): on one device with a trial image, no silent input in 14
    │   │       of 14 cold plug-ins; the package of 0.1.0 in 10 of 10 (2026-12-30). A wire above
    │   │       about 2 V while plugging in can still leave its input stuck HIGH (#457); the
    │   │       design that lets such an input go is under FPGA design.
    │   │       Logica names held inputs and reloads the FPGA on request (engine and MCP;
    │   │       tested without a device)
    │   ├── [~] Says what it knows of the FPGA's design (with one reload of a silent one) and why
    │   │       it is on USB 2, and the device list says it in words (#240): on a device
    │   │       (2026-12-25) for a silent design and for "asked"; the other reasons tested on
    │   │       the computer only
    │   ├── [x] A serial number of its own from the chip's ID (#268): on a device
    │   │       (2026-12-24, firmware 0.1.0) there on USB 2 and USB 3, the same. Since then ten
    │   │       decimal digits instead of 16 hex digits (#310): on a device on 2026-12-25
    │   ├── [~] USB names of its own (#326): tested on the computer, not run on a device; an ID
    │   │       of its own waits for pid.codes
    │   ├── [~] Sets the design's light and switches outputs off when the host goes (#241, E1):
    │   │       built and tested on the computer; installed on 2026-12-24, the light seen
    │   │       by no one. With 0.1.0 the outputs went off by themselves on a device about
    │   │       4 s after a frozen or killed program while idle, about 7 s during a capture
    │   │       (2026-12-31, one try each in a capture); longer than the 5 s meant; 5 s from
    │   │       0.1.1 (tried with a trial build of its code)
    │   ├── [x] Loads an FPGA design over USB without writing the flash, by answering the
    │   │       FPGA in the flash's place. Done on a device, with our own designs (again
    │   │       on 2026-12-24 with firmware 0.1.0)
    │   ├── [~] USB 3, written by us in Rust (firmware/usb3-research.md)
    │   │   ├── [x] Link comes up; the computer enumerates it; commands work over it
    │   │   ├── [x] A test stream leaves at 219 to 262 MB/s (the stock device: 250); on
    │   │   │       macOS 296 MiB/s in bursts of four and 311 of five, with reads of one
    │   │   │       burst, 32 of them waiting, and the firmware built for speed; bursts of
    │   │   │       six and more fail there
    │   │   ├── [x] A failed stream does not block the next one
    │   │   ├── [~] Why the stream's rate changes between runs: on macOS it follows the
    │   │   │       size of the host's reads and how many wait; each burst costs 4.4 µs
    │   │   │       beside its packets, so the burst size sets the rate; on Windows not
    │   │   │       measured again
    │   │   ├── [ ] Bursts of more than five packets (on macOS the first arrives, then the
    │   │   │       controller reports a transaction error)
    │   │   ├── [x] The FPGA's blocks instead of a test pattern, passed on as they come:
    │   │   │       25 MS/s of 32 channels arrive whole (the samples still a test pattern
    │   │   │       made in the FPGA)
    │   │   ├── [x] A relay without a count, until the host stops it, past 2^32 packets;
    │   │   │       the host asks for it when the firmware says it can and falls back to
    │   │   │       the counted one. On a device 4.5 billion blocks in 5.1 h at 250 MB/s,
    │   │   │       every one right; a stop ends it within 1 ms
    │   │   └── [x] The relay's short path: the next burst armed as soon as the host has
    │   │           taken one and its frames are there, as the test stream does, with an
    │   │           arming time for a sweep. It gained nothing at first (268 MB/s at most,
    │   │           #208), since the frames that had come were not looked at in time; with
    │   │           that put right the relay passes 302 to 307 MB/s, measured on 2026-12-25
    │   │           with the test pattern (#356)
    │   ├── [~] The link to the FPGA (HSPI)
    │   │   ├── [x] What the MCU's block needs is written down (firmware/hspi-research.md),
    │   │   │       with what the device showed of it
    │   │   ├── [x] Receiving frames from the FPGA: a bench command that switches the block
    │   │   │       on, gives credits and checks the send design's frames. On a device:
    │   │   │       frames of up to 4,096 bytes arrive right, back to back at 236 MB/s
    │   │   ├── [x] Passing what arrives on to USB 3 while the next frame comes in: the
    │   │   │       block writes into a ring that USB 3 sends from, nothing copied
    │   │   ├── [x] Flow control between the two: a credit only for a free place
    │   │   └── [x] Sending to the FPGA: commands that send a frame of up to 256 words,
    │   │           and a reset of the block when one does not go. On a device: 6,000
    │   │           frames echoed right, 2.4 µs for 1,024 bytes; the reset brings it back
    │   └── [~] Capture: Stream, the trigger, the outputs, the threshold, the memory
    │       ├── [x] The driver captures in Stream with the inputs design loaded, on USB 3:
    │       │       rates, 8/16/32 channels, one trigger level; on a device 100 MS/s of
    │       │       32 channels arrive whole, the square waves at their frequencies
    │       ├── [x] Through the engine and MCP for hours: on a device 508 captures in 3 h,
    │       │       every edge right, triggers, save and reopen, undo and redo
    │       │       (docs/development/testing.md, the DLA-32 Plus, 5); since the intake's
    │       │       fixes (#203) the engine takes 100 MS/s of 32, 16 and 8 channels for 60 s
    │       │       on a device with nothing dropped (before: 17.6 MS/s at 32 channels)
    │       ├── [x] The host's side of the stream, measured without USB (docs/development/
    │       │       benchmarks.md): the intake on four threads takes 390 to 640 MS/s at
    │       │       16 and 32 channels and 1,070 to 1,960 at 4 and 8 (busy blocks go as
    │       │       bits, since #410 at 16 and 32 channels too, which ran on the analyser at
    │       │       32), the whole engine 310 to 400 MS/s at 16 and 32 channels
    │       │       and 820 to 1,500 at 8 and 4 (plain 4 channels 1,502 MS/s, 8 channels
    │       │       920; 998 MB/s at 32), where the soak above ran before these fixes;
    │       │       on the analyser 100 MS/s at every width, the most its design sends
    │       ├── [~] The design's own report: the driver asks it when the analyser is opened
    │       │       and offers what it reports, else the fixed capabilities. The firmware's
    │       │       command for it is installed since 2026-12-20; on 2026-12-23 it read build 135's
    │       │       report on a device (fast pattern 0.3.0, every rate, the memory calibrated). The
    │       │       fast design's builds with the modes answer, in simulation (gateware/fast);
    │       │       a width may say it takes its top rate only, and the driver then asks
    │       │       for no other; since its version 0.2.0 every width divides down to
    │       │       1 MS/s and the driver offers those rates; since 0.3.0 the faster rates
    │       │       that pack (tag 8), offered as each width's top with a note when they
    │       │       dropped. A capture on a design that reports 4, 8, 16 and 32
    │       │       lanes is tested against the fake firmware, every sample checked: the rate
    │       │       per channel count, any N inputs by a lane map, a trigger on lanes
    │       │       (offered only where the design reports a window; the fast design
    │       │       reports none), a dropped block as a gap. Captures through the driver on a
    │       │       report ran on a device on 2026-12-23 with the fast release pattern (build 228,
    │       │       firmware of #227, the driver of 16b1c2c changed locally to ask twice; #241);
    │       │       again on 2026-12-24 with firmware 0.1.0, builds 245 and 246 and the driver
    │       │       of main, where the faults of 2026-12-23 were not seen (the stop: not proven
    │       │       gone). The lanes in use and the outputs have not been checked
    │       ├── [ ] The design loaded by the driver (the released firmware starts it from the
    │       │       flash, so no capture needs this)
    │       ├── [~] The outputs from the app: set between captures, confirmed by the design,
    │       │       off after errors and on close. On a DLA-32 Plus with 0.1.0 (2026-12-31,
    │       │       driver of v0.4.0 through a bench tool): 1 Hz to 20 MHz, 0 to 100 %, each
    │       │       alone and all four, also beside captures; on one DLA-16 Plus with a trial
    │       │       build on, off and off after unplugging (2026-12-29). Not run with 0.1.0: from the
    │       │       app's window, a cable pulled with an output on; both tried on 2027-01-01 with a
    │       │       trial build of 0.1.1's code. Not run: a real sleep (#430)
    │       ├── [~] The outputs changed while a capture runs, from firmware 0.1.1 (#470):
    │       │       on one DLA-32 Plus with a trial build through a bench tool (2026-12-31),
    │       │       8,190 changes in captures of 60 s, none lost and no edge wrong, then 157,405 in
    │       │       4 h 22 min; one change from the app's window (2027-01-01). Not run: on a
    │       │       DLA-16 Plus
    │       ├── [~] The threshold in volts from the app, on the DLA-32 Plus from -5.1 V to +5.1 V;
    │       │       0.3 V to 3.0 V right on a device, and 0.8, 1.5, 2.2 and 2.9 V with 0.1.0
    │       │       (2026-12-30); voltages beyond 0.2 to 3.1 V are not checked against a wire.
    │       │       On the DLA-16 Plus it is fixed with Logica 0.4.0; from Logica 0.5.0 it
    │       │       can be chosen there too, not run on that model (#431, #469)
    │       ├── [ ] Capture on USB 2 (#472): released from about 10 MB/s, without waiting for
    │       │       Buffer mode
    │       ├── [ ] A chosen time kept before the trigger, in the analyser's memory (#509) or by
    │       │       Logica (#508), with repeated triggering as an option; the search of Logica's
    │       │       trigger is in `crates/core`, not used yet
    │       ├── [ ] Buffer mode: the analyser's memory (#471), after #509, with packing at the
    │       │       three fastest rates from its first version
    │       └── [ ] Released doubled rates, for both models at once (#513), after the FPGA's
    │               path to the memory is wider
    │
    ├── [~] Gateware for the FPGA (gateware/)
    │   ├── [x] Tools: Pango Design Suite builds our designs on the maintainer's build
    │   │       server; a build repeated gives the same image
    │   ├── [x] Simulation: every design has a check that passes and that fails for
    │   │       copies with one thing wrong
    │   ├── [x] Small designs for the bench, each built and run on a device
    │   │   ├── [x] blink: steps the light; proved the tools, the oscillator and loading
    │   │   ├── [x] listen: drives no line to the MCU; showed that the MCU's pulls move
    │   │   │       the lines
    │   │   └── [x] tell: reports the lines' levels to the MCU; with it every line between
    │   │           the MCU and the FPGA was found over USB
    │   ├── [~] The release design for the DLA-16 Plus (gateware/fast/dla16): its source,
    │   │       its check, and a trial build that captures on a DLA-32 Plus from the bench and
    │   │       ran on one DLA-16 Plus, tested by its owner on 2026-12-29 under another
    │   │       bootloader: 16 inputs, top rates, trigger, ten cold starts. Its build is in
    │   │       the package of 0.1.0. Not run on that model: that package, our bootloader,
    │   │       blocks through the memory (#454)
    │   ├── [~] Inputs held HIGH let go by the design itself (#449): it pulls its input pins LOW
    │   │       once, for 1 us, after it has started. On one DLA-32 Plus (2027-01-02), loaded and not
    │   │       installed, no input held in 240 starts with wires HIGH, let go, open or LOW at
    │   │       three thresholds; without it, in most starts with a wire HIGH. Not run: from the
    │   │       flash, with a real plug-in, on a DLA-16 Plus
    │   ├── [~] The capture path
    │   │   ├── [~] Sampling the inputs
    │   │   │   ├── [x] inputs: the 32 inputs at up to 100 MS/s, one sample in a clock; on a
    │   │   │   │       device the PWM outputs' square waves arrive on inputs 0 to 3
    │   │   │   ├── [x] The threshold: a PWM and a sign that move it; a larger duty lowers it, at
    │   │   │   │       both signs (swept, no voltage measured)
    │   │   │   ├── [x] Rate, threshold, sign, sweep and test outputs from the MCU's start, one
    │   │   │   │       build for all; on a device rates and sweep switched on one load
    │   │   │   ├── [~] The threshold in volts: the tool, the fit and the bench procedure are
    │   │   │   │       ready (bench/threshold.md); both signs measured on one input, 0.2 to 3.1 V;
    │   │   │   │       three voltages on one input of a DLA-16 Plus, from which
    │   │   │   │       the driver offers it there too (#431), not yet run on that model
    │   │   │   ├── [x] A sampling clock of 100 MHz from the FPGA's PLL: 50 MS/s of 32
    │   │   │   │       channels on a device, every sample right or reported dropped
    │   │   │   ├── [x] A sample in every clock: 100 MS/s of 32 channels; on a device the
    │   │   │   │       inputs' square waves arrive whole, 285 million samples in 2.85 s;
    │   │   │   │       lines standing still, 8.6 billion in 86 s with none dropped, also
    │   │   │   │       through the DDR3
    │   │   │   ├── [x] 32, 16 or 8 channels, as the start says: at 8 channels 100 MS/s of a
    │   │   │   │       signal that changes at every sample arrives whole on a device
    │   │   │   └── [x] 1 GS/s and the modes between: several samples in each clock (the
    │   │   │           input deserialisers). With real signals on a device, DLA firmware 0.1.0
    │   │   │           ran every rate of its table without a drop or a wrong edge on the
    │   │   │           inputs compared, and 12 hours in a row (2026-12-30 and 31,
    │   │   │           firmware/application/README.md). How it got there: planned in issue #208, decided by the maintainer
    │   │   │           on 2026-12-19: on 125 MHz logic one word of 32 bits a clock gives 4
    │   │   │           channels at 1 GS/s, 8 at 500 MS/s, 16 at 250 MS/s and 32 at
    │   │   │           125 MS/s (not 200 on 16); 4 channels enter the packed stream as a new
    │   │   │           width code in block version 1; any N of the 32 inputs, not the first
    │   │   │           N; the design reports its rates and widths to the driver. The
    │   │   │           first step is built (gateware/fast, 2026-12-19): the inputs at
    │   │   │           1 GS/s in the I/O, 8 lanes from the lane map at 250 MS/s, a FIFO to
    │   │   │           the core that says every drop, plain blocks; every sample right in
    │   │   │           simulation, timing met (builds 105, 106); the host's start for it
    │   │   │           (dla_fw usb3 fast: threshold and lane map, outputs off) is ready. On a
    │   │   │           device (2026-12-20) the test pattern at 250 MS/s arrives whole for
    │   │   │           15 minutes once running, every drop said, all at the start. With the
    │   │   │           DDR3 in the path (builds 114, 115) and drops of whole blocks only,
    │   │   │           nothing is dropped from the first block: runs of 1 s to 60 minutes,
    │   │   │           900 billion samples; the relay passed 268 MB/s at most then, 4.6 % above
    │   │   │           what the mode needs. The inputs' blocks arrive well formed; no signal
    │   │   │           on the inputs at that step. Every stock stream mode in one build, the mode from
    │   │   │           the start (builds 122 to 127): 16 channels at 125 MS/s, 4 at
    │   │   │           500 MS/s, 2 and 1 at 1 GS/s folded into 4-lane blocks (an addition to
    │   │   │           the start, packed-stream.md), 32 at 62.5 MS/s; every sample right in
    │   │   │           simulation and on a device, nothing dropped in runs of 1 s to 15
    │   │   │           minutes in each mode. 4 channels at 1 GS/s and 32 at 125 MS/s run with
    │   │   │           whole blocks dropped and said: they need the packer. The design's
    │   │   │           report (its modes, the fold) answers a describe frame in simulation,
    │   │   │           read by the driver's reader, and on a device (2026-12-23). The driver asks
    │   │   │           for the folded modes (1 and 2 channels at 1 GS/s, unfolded in time order,
    │   │   │           2.4 and 4.1 GS/s through the host's intake; a trigger when folded needs
    │   │   │           a design that says it can, as the release's does); tested against the
    │   │   │           fake firmware; folded captures ran through the driver on
    │   │   │           a device on 2026-12-23 (build 228, below). Since builds 131,
    │   │   │           132 every width also samples at any rate of 1 GS/s divided by a whole
    │   │   │           number down to 1 MS/s (1-2-5 steps, the powers of two and the stock's
    │   │   │           40 and 4 MS/s offered), in
    │   │   │           plain blocks; on a device top, middle and 1 MS/s of each width for
    │   │   │           1 s and 1 minute, 50 runs, nothing dropped, lost or wrong; the
    │   │   │           inputs build at the same rates, nothing wired. Since builds 135, 136
    │   │   │           every capture is packed at a word a clock, so each width samples at
    │   │   │           twice its plain top (4 at 1 GS/s, 8 at 500 MS/s, 16 at 250, 32 at
    │   │   │           125 and 100), gap-free while the signal packs: on a device about 64
    │   │   │           million changes a second (32 million at 32 channels), the relay's
    │   │   │           limit; a busier signal fills the memory, then drops whole blocks,
    │   │   │           said; no block lost or wrong in any run (15 minutes of every mode;
    │   │   │           19 gap-free minutes of 16 at 250 MS/s); quiet inputs 1 MB/s. The
    │   │   │           report says those rates in a field older hosts skip, and the driver
    │   │   │           offers them with a note when they dropped. With the relay's short path
    │   │   │           (2026-12-23, build 135, nothing wired): 16 runs of 1 minute, none lost or
    │   │   │           wrong, nothing dropped quiet or at the limit; an hour of 16 at 250 MS/s
    │   │   │           at the limit, none lost or wrong, drops said in one minute of 60, under
    │   │   │           a build on the host.
    │   │   │           The first release's build (#241, builds 194, 195) is the packed one
    │   │   │           with a report that offers the stock's stream rates and no more, 32
    │   │   │           channels at 50 MS/s; every top right in simulation. Its pattern build on a device
    │   │   │           (2026-12-23, firmware of #227, nothing wired): build 176 at the stock's tops,
    │   │   │           40 and 4 MS/s, none lost, wrong or dropped; not on the inputs in that run.
    │   │   │           The report's fields for the trigger, threshold, outputs and settings,
    │   │   │           the status words and the settings frames are defined in the protocol
    │   │   │           crate (ADR 0020); the fast design sends the status and confirms
    │   │   │           the start, in simulation, and refuses the other frames until it
    │   │   │           has the parts they set: the release's has the
    │   │   │           trigger, the outputs and the light. A start can name the lanes in
    │   │   │           use, and the others cost nothing (G8, in simulation; builds 240 to
    │   │   │           242); the driver names them to a design that says it takes
    │   │   │           them (D5, against the fake firmware).
    │   │   │           The trigger's rule has its reference and test vectors there, and its
    │   │   │           gateware part fires on the same samples in simulation. The release's
    │   │   │           build has it in: the 250 words before the trigger in the first block,
    │   │   │           its sample first in the second, in every mode, in simulation (builds
    │   │   │           227, 228). On a device (2026-12-23, build 228, the driver of 16b1c2c changed
    │   │   │           locally to ask twice, firmware of #227): the trigger on the right sample in
    │   │   │           every one of about 38,000 pattern captures that ran; not on the inputs in that run.
    │   │   │           With the fixes for the four faults it showed (#274 to #277, #282, #285),
    │   │   │           on 2026-12-24 (firmware 0.1.0, builds 246 and 245, nothing wired):
    │   │   │           47,804 trigger captures right, 77 of 77 half-second captures complete;
    │   │   │           the stop not proven gone. Open from that run: a command during a
    │   │   │           32-channel stream at 20 or 50 MS/s breaks it, and a program frozen
    │   │   │           for 6 s while it waits for a trigger loses the capture (#241). Both
    │   │   │           are changed in the firmware since (#300). With that firmware
    │   │   │           (2026-12-25) a program frozen for 6 s kept its capture (3 of 3), but
    │   │   │           commands beside a stream from 5 MS/s on still break it, and at 10 MS/s
    │   │   │           so does a status request on endpoint 0; with nothing sent, 39 of 39 were
    │   │   │           right. After several such breaks the analyser can hang; a reset over USB
    │   │   │           (`dla_fw recover`) ends that.
    │   │   │           With a signal that hardly packs a few dozen commands break it; none
    │   │   │           of the 21,501 sent while the stream was not asked for broke it. The
    │   │   │           driver keeps to that; taking its reads back for it lost nothing in
    │   │   │           3,322 times on the bench, up to 250 MS/s on 8 channels. Two repairs
    │   │   │           in the firmware were tried and failed. None is planned: no write
    │   │   │           of the firmware's causes it (2026-12-26, firmware/usb3-research.md).
    │   │   │           The firmware keeps a record of such a failure for the host to read.
    │   │   │           The driver sends it the table of up to
    │   │   │           16 levels and keeps 32 samples from before the trigger (#241, D1),
    │   │   │           tested against the fake firmware.
    │   │   │           The driver offers the report's list of rates and no others, tested
    │   │   │           against the fake firmware. With DLA firmware 0.1.0 and real signals
    │   │   │           (2026-12-30): every trigger capture of the runs right, up to 1 GS/s
    │   │   │           and 16 levels in turn; the rest of #429 is open
    │   │   ├── [x] packer: the encoder of the packed stream
    │   │   │   ├── [x] Gives the reference encoder's blocks word for word, in simulation
    │   │   │   ├── [x] A flush: no block waits longer than 1.3 ms when the lines stand still,
    │   │   │   │       taken with a sample, so that none is dropped for it at 100 MS/s
    │   │   │   ├── [x] Placed and routed: under 5 % of the LUTs, two or three block RAMs,
    │   │   │   │       about 160 MHz at most
    │   │   │   ├── [x] Two words in a clock (with the memory), so that a sample in every
    │   │   │   │       clock is kept up with also where every sample differs
    │   │   │   ├── [x] More than one sample in a clock (up to eight, at most two run tokens
    │   │   │   │       a clock; issue #208): word_packer, bit for bit against its reference
    │   │   │   │       in simulation, in the fast design on a device at 1 GS/s
    │   │   │   ├── [x] A block that begins at the trigger's word (#241, G4): in simulation,
    │   │   │   │       also from the fast design's trigger; the reference encoder has the same
    │   │   │   │       cut. On a device in that design
    │   │   │   │       (2026-12-23, build 228, test pattern, every sample compared; #241)
    │   │   │   ├── [~] Blocks of changes, a denser code than runs (#250, ADR 0021):
    │   │   │   │       the reference encoder, the encoder for the FPGA, bit for bit the same
    │   │   │   │       in simulation, and the reader, which takes them from a design whose
    │   │   │   │       report says it sends them. The fast design's build for a release does so
    │   │   │   │       block by block, when the link falls behind; one that always does is the
    │   │   │   │       bench's reference. On a device every sample and edge right at the
    │   │   │   │       release's rates, and the levels are settled (2026-12-27); 12 hours in a row
    │   │   │   │       with DLA firmware 0.1.0 (2026-12-31). Open: the app's window
    │   │   │   ├── [~] 128 bits a clock into the memory, for the doubled rates (#525):
    │   │   │   │       the packer with four slots and its sender as parts, bit for bit against
    │   │   │   │       the reference and without a loss at 512 MB/s, in simulation. Open: the
    │   │   │   │       fast design's use of it, and a device
    │   │   │   └── [x] Run on the FPGA, 32 channels wide, inside stream
    │   │   ├── [~] The link to the MCU (HSPI)
    │   │   │   ├── [x] send: frames with known contents for every credit, on a 25 MHz
    │   │   │   │       clock of its own. Passes its check in simulation; on a device the
    │   │   │   │       MCU's block receives its frames, every word right
    │   │   │   ├── [x] A link clock faster than 25 MHz: 60 MHz from the MCU's clock,
    │   │   │   │       236 MB/s measured (the stock analyser streams about 250 MB/s)
    │   │   │   ├── [x] 120 MHz, the MCU's clock itself, through the I/O's output registers:
    │   │   │   │       on a device 250 MB/s relayed, all of the test pattern at 100 MS/s;
    │   │   │   │       four losses of the USB 3 link within minutes of a cable being connected
    │   │   │   │       not explained; the inputs designs still at 60 MHz
    │   │   │   ├── [x] stream: the packer's blocks as frames, from a test pattern at up to
    │   │   │   │       100 MS/s, the link at 120 MHz; on a device every sample checked by
    │   │   │   │       the host's decoder, drops reported (2026-12-18, gateware/stream)
    │   │   │   ├── [~] Timing of the link constrained and checked in the release builds
    │   │   │   │       (2027-01-01, #489), with assumed figures for the MCU; ran on a DLA-32
    │   │   │   │       Plus. Open: drive and slew chosen with an oscilloscope
    │   │   │   └── [x] Taking settings from the MCU
    │   │   │       ├── [x] hear: receives the MCU's frames, CRC checked, and echoes them;
    │   │   │       │       on a device every frame of 1 to 256 words came back right
    │   │   │       └── [x] Settings in the capture designs: a start (rate, a word for the
    │   │   │               design) begins anew without a fresh load, a stop sends the last
    │   │   │               block; ours gives way to the MCU's frames. On a device: one load,
    │   │   │               relays at 1 kS/s to 25 MS/s and 20 short runs, every sample right
    │   │   ├── [x] The trigger: on a pattern and an edge of any lines, with up to 4,088
    │   │   │       samples kept from before it in a ring before the packer; the block
    │   │   │       with the trigger's sample says so, and it fires only once those
    │   │   │       samples are there. On a device: the window and the trigger's place
    │   │   │       right at 1, 25, 50 and 100 MS/s
    │   │   └── [~] The DDR3 memory as the sample buffer (512 MB): planned in
    │   │           gateware/memory, at 333 to 400 MHz; a FIFO for the link's stalls that
    │   │           blocks pass by while it is empty (Buffer mode is not started). Its controller
    │   │           runs in the simulator against our model of the memory; its PHY is built
    │   │           and meets timing at 400 MHz; on a DLA-32 Plus it calibrates and moves
    │   │           116 GiB in a long test at 400 MHz without a wrong bit, once the memory
    │   │           terminates the writes, and 71 GiB writing and reading at once; again
    │   │           on 2026-12-18, 244 and 149 GiB, the strobes' whole sweep clean. About
    │   │           one load in five started wrong: the PHY's cells were let go while the
    │   │           I/O clock ran, and some started an I/O clock after the others. They are
    │   │           now let go with the clock held at its buffers, and all 255 loads of the
    │   │           long test, 150 of them after three hours of streaming, started the
    │   │           same (gateware/memory, "The cause, and the start
    │   │           with the clock held"); the calibration still tries what it found. How
    │   │           much room the settings have and what heat does is not known. The
    │   │           stream core sends every block through it: on a device the test pattern
    │   │           right at 1 to 100 MS/s with nothing dropped, at 100 MS/s for 4.3 s
    │   │           (the memory lasts about 8 s of it, the link carrying 76 MS/s). The inputs
    │   │           design with it samples on a device, at 100 MS/s for 86 s with none
    │   │           dropped (gateware/inputs, "With the memory"). A block goes past the
    │   │           memory while it is empty, and every block does without it: on a device
    │   │           the test pattern right at 1 to 100 MS/s with none dropped, and with the
    │   │           memory never given the capture still works, dropping at 100 MS/s what
    │   │           the memory saves (gateware/memory, "The way past the memory")
    │   ├── [~] The long acceptance run (#241, Z1): the test board's pattern on the inputs and
    │   │       its checker (bench/acceptance.md): short runs with all 32 inputs wired passed on
    │   │       a device on 2026-12-25, up to 250 MS/s and with the trigger, once the wiring
    │   │       had four grounds and the board soft edges; also dense signals, up to 30 million
    │   │       steps a second on 8 inputs and fewer; the long run with this checker is still
    │   │       to do (the 12 hours of 0.1.0 used a program of their own)
    │   └── [~] The PWM outputs, the threshold and the light under the MCU's control
    │               The release's build has the outputs in and follows the outputs frame
    │               through starts, stops and triggers, in simulation (#241, G6; builds 236,
    │               237); its light shows orange, white, purple, blue and red as they are due
    │               in simulation (G7; builds 238, 239). The build ran on a device on
    │               2026-12-24, its outputs and light not tried then. The outputs of 0.1.0 ran
    │               on a DLA-32 Plus (2026-12-31, above). On one DLA-16 Plus with a trial
    │               build they switched on and off and orange, white and purple were seen
    │               (2026-12-29). The driver sets the outputs between captures (D2,
    │               against the fake firmware), and during one (#470, above)
    │
    ├── [~] What is known about the hardware (devices/fnirsi-dla/docs)
    │   ├── [x] The parts: MCU, FPGA, memory, flash
    │   ├── [x] FPGA pins: the 32 inputs (measured over JTAG)
    │   ├── [x] FPGA pins: all 41 lines to the MCU, with the MCU's pin of each (measured
    │   │       with tell); they are the pins the MCU's HSPI block uses
    │   ├── [x] FPGA pins for loading and the mode pins, by Pango's names
    │   ├── [x] Who loads the FPGA: it reads the flash itself once the MCU gives it supply
    │   ├── [x] The stock device from outside: USB protocol, rates, memory, trigger, its faults
    │   ├── [x] The packed stream of our own: layout, decoder, reference encoder
    │   │       (fuzz-tested through the protocol and the driver; a damaged or cut block is a gap
    │   │       with its reason and reading finds the next block, and a failed capture start
    │   │       switches the link to the design off again)
    │   ├── [~] The pins of the memory, the threshold, the outputs: the DLA-16 Plus's list,
    │   │       which every readout agrees with; not tested one by one
    │   └── [ ] Not known: the memory's supply voltage; what PB22 and the FPGA's pins P8
    │           and U4 are for; the levels of the mode pins; the HSPI block's timing limits
    │
    └── [~] The goal, each part measured on a device (devices/fnirsi-dla/docs/PERFORMANCE.md)
        ├── [~] Compression: a signal that stands still or changes slowly takes less of the
        │       link (measured); as a capture depth in the memory it waits for Buffer mode
        ├── [~] More stable: counted and checked blocks, a dropped sample counted and shown
        │       (on a device with the test pattern; no run with real signals had a loss).
        │       A stream the computer takes too slowly has not been shown to end with a
        │       reason
        └── [~] Better: the stock device's stream rates, none lost on either side; loss is
                reported, the trigger's edge is exact, a stop is quicker. No Buffer mode,
                so not its depth or its Buffer rates; no USB 2
```

## What comes next

Plans, as GitHub milestones, without dates:

- **After DLA firmware 0.1.1:** what of the tests is still open: the threshold (#431), the trigger
  (#429) and the PWM outputs (#430, #470), above all on a DLA-16 Plus.
- **DLA firmware 0.2.0:** a new FPGA design: denser packing (#250), stuck inputs freed while
  it runs (#457, #449), and the timing between the inputs (#372). A capture whose USB connection
  resets ends cleanly (#490); resuming it with a marked gap is examined later.
  In the firmware, done but not run on a device: both that and a capture that nobody reads end on
  the analyser too (#504).
- **DLA firmware 0.3.0:** a chosen time before the trigger, with repeated triggering as an option
  (#508, #509), Buffer mode (#471), a wider path to the memory and with it the doubled stream
  rates (#513), capture on USB 2 (#472), USB IDs of our own (#326), and bootloader updates from
  Logica (#439).
