# Changelog

What changes for the people who use Logica, its MCP server or its command line. The format
follows [Keep a Changelog 1.1.0](https://keepachangelog.com/en/1.1.0/), and versions follow
[Semantic Versioning](https://semver.org/spec/v2.0.0.html). How entries are written is in
[RELEASING.md](RELEASING.md#changelog).

## [Unreleased]

### Added

- Logica keeps the computer from going to sleep while a capture runs or waits for its trigger, and
  says so at the bottom of the window. The screen may turn off. Closing a laptop's lid still puts it
  to sleep, and the engine without a window does not do this. (#529)
- A FNIRSI DLA with Logica's firmware says which inputs it holds HIGH whatever is on their wires,
  in the device list and over MCP, where before such an input showed a steady HIGH without a word.
  Logica looks when connecting, and after a capture where that could have changed. The new commands
  `device.checkInputs` and `device.reload` (MCP: `device` with `check_inputs` and `reload`) look on
  request and load the FPGA anew, which frees the inputs whose wires are off or LOW and switches
  every output off. FNIRSI's firmware is not affected. (#516)
- The window marks a held input with a sign on its channel, says why, and offers to reload the FPGA, asking first;
  then it says which inputs are free. A capture in which a held input reads HIGH says so in a
  warning. (#517)

### Changed

- The computer takes and stores a busy signal of the DLA's packed stream about 1.5 times as
  fast at 4 channels and 1 GS/s and the other rates where every sample is new: busy blocks are read
  on two threads and go to the capture as samples, and the capture sums up a busy channel with less
  work. (#515)

### Fixed

- Quitting Logica removes the working files of the captures still open, after those to be kept are
  saved, and the next start removes what a crash left. Before, they could take gigabytes until a
  later capture got the same number. A file with a saved capture in it stays, and a new capture no
  longer overwrites it. (#546)
- Saving a capture, or exporting values, onto a file that an open capture still reads its data from
  is refused, with what to do instead. Before, it could destroy that capture: for example when a
  `.lacap` was opened, saved as another file and then saved under its first name again, or was open
  in two tabs. (#540)
- Closing a capture frees the disk space of its working file at once. Before, the file stayed until a
  later start of Logica, which for a long capture could be many gigabytes. A file you saved or
  opened is never removed. (#534)
- Undoing an agent's view change made during a capture shows all of the capture instead of the
  empty view it began with. `view.set` takes `whole` to ask for that view. (#527)
- A capture started by a command, as an agent does, opens showing all of it instead of an empty
  view, and a short capture from the Capture button no longer ends showing only its first part or
  nothing. A view that was moved while capturing stays. (#522)
- Quitting Logica, also by closing its window or shutting the computer down, now stops running
  captures, switches outputs off and closes the analysers before it ends, within a few seconds.
  Before, the analyser went on capturing and the capture was lost; now it is under Recent at the
  next start. Saving a long capture that keeps only its newest part takes a while; Logica waits for
  it, and for a file you are saving, and a window says so. Working files that such captures left
  behind are removed. Closing Logica while firmware is written asks first. `logica mcp --headless`
  ends the same way on Ctrl-C, without keeping captures. (#507)
- A triggered capture of 32 samples or fewer from a DLA with Logica's firmware holds the sample that
  met the condition also when the capture design fires sooner than its usual window of samples
  before the trigger, with the mark on it. The design of the released firmware does not do that, so
  nothing changes with it. (#510)
- A capture that failed says each thing once: why, then that what was captured is kept, only when
  something is, then the technical detail. Before, an unplugged analyser was reported with that
  sentence twice and the detail between them. (#505)

## [0.5.0] - 2027-01-01

### Added

- With Logica's firmware on a DLA-16 Plus the threshold can be chosen from -5.1 V to +5.1 V, and is
  1.6 V when none is chosen. Before, it stayed at about 0.9 V. It rests on a measurement from 0.99 to
  2.01 V on one analyser; other voltages are calculated. (#469)
- **The PWM outputs of a FNIRSI DLA with Logica's firmware can be changed while a capture runs**, as
  with FNIRSI's firmware. This needs a DLA firmware newer than 0.1.0, which is not released yet.
  With 0.1.0 a change during a capture is refused, as before, and the message now says that nothing
  was changed and what to do. If the analyser does not confirm a change, every output is switched
  off and the capture says so. (#474)
- Logica says when GitHub has newer firmware for your DLA-32 Plus or DLA-16 Plus that runs Logica's
  firmware, shows what is new, and on "Download…" fetches it and shows what it would write; nothing
  is written until you confirm. It takes only a release signed with the maintainer's key and sends
  nothing about you or your analyser. The setting "Check for updates" switches it off. (#479, #480, #502)
- On macOS, and on Linux when Logica does not run as an AppImage, Logica says when there is a newer
  version of itself and links to the download page. The setting "Check for updates" switches this off
  too. (#482)

### Changed

- The DLA-16 Plus is supported with Logica's firmware, and the app and the documents no longer call
  the firmware or the bootloader experimental. They still say what installing the bootloader erases
  for good and what was tried on which model. (#475)
- Installing Logica's firmware on a DLA-16 Plus no longer asks for a tick of its own, and the dialog
  no longer calls that model's package more experimental than the DLA-32 Plus's. It says what was
  tried there: a trial build ran on one analyser; a release's own package has not. (#475)
- The firmware dialog names the firmware's version as that of the firmware, for example "Logica's
  firmware 0.1.0" rather than "Logica 0.1.0", which read as the app's. It also says how long writing
  the FPGA image took in a test, instead of that it had never been tried. (#483, #495)

### Fixed

- When a block of samples arrives damaged inside a DLA with firmware newer than 0.1.0 (not released
  yet), the error says so, instead of "the capture design stopped sending". A capture whose USB
  stream fails also keeps the last samples that had already arrived. (#487)

## [0.4.0] - 2026-12-30

### Added

- **Logica says when its firmware on a FNIRSI DLA does not know the analyser's model.** The firmware
  then leaves the FPGA switched off, so the analyser cannot capture. (#455)
- **Logica does not capture with an FPGA design made for the other DLA model** and offers to update
  the firmware. Until now it would have shown the wrong inputs without a word. (#456)
- **App: firmware that is not proven on your analyser's model asks first.** That is any package of
  Logica's firmware for the FNIRSI DLA-16 Plus: it has been tried on only one so far, as a trial build.
  The update dialog says so, and installs it only after you have ticked that you understand. These
  packages need Logica 0.4.0 or later; packages for the DLA-32 Plus install as before. In the API,
  `firmware.inspect` gives this as `confirm` and `firmware.update` takes `confirmed`; agents can use
  neither command. The analyser panel says what installing Logica's bootloader means for either model,
  also when no firmware is offered. (#459, #466)

## [0.3.1] - 2026-12-29

### Fixed

- **A connected FNIRSI DLA is in the device list once.** It was there twice, the second time as one
  that cannot be opened, and while the start screen or the analyser's panel was open everything
  else in Logica waited for up to a second again and again. A second analyser now also appears
  while the first is connected. (#437)
- **App: macOS no longer calls a downloaded Logica damaged.** The app was not signed as a whole; now
  it is, though without an Apple certificate, so macOS still asks once whether you trust it. For
  0.3.0 and earlier, the
  [install guide](https://github.com/felix-homelab/logica/blob/v0.3.1/docs/user/install.md#macos-says-that-logica-is-damaged)
  has a command that opens the app. (#435)
- **MCP: `device.connect` works as soon as an analyser has started.** A program that connected while
  the analyser was still starting kept getting that answer until it called `device.list`. (#446)
- **FNIRSI DLA-32 Plus with Logica's firmware: the threshold is no longer stuck at about 0.9 V.** It is
  now 1.6 V when none is chosen, as with FNIRSI's firmware, and can be chosen from -5.1 V to +5.1 V.
  For 1.8 V logic choose about 0.9 V, for 5 V logic about 2.5 V. From 0.2 V to 3.1 V it is right
  to about 0.05 V on the one analyser that was measured; below and above that it is calculated and not
  yet checked. (#444, #453)

## [0.3.0] - 2026-12-27

### Added

- **A capture until you stop it can keep only its newest part,** so it can run for days without
  filling memory or disk. In the window it is "Keep only the newest part" with the seconds to keep;
  through MCP and the command API it is `keep: { seconds?, megabytes? }` on `capture.start`. The
  oldest samples are dropped while it runs, with what the decoders found in them. Sample numbers
  still count from the start of the capture. Older releases open such a saved file and show the
  dropped part as a flat line. (#198, #199, #204, #207, #373)

- **Such a ring capture can start each decoder at a whole packet** instead of where the oldest
  samples were cut off, which can be in the middle of one. "Start at whole packets" is off by
  default; through MCP it is `wholePackets` in `keep`, and `capture.wholePackets` switches it
  afterwards. The samples before the start stay, shown dimmed, and each decoder says where it
  begins and why. On a line without pauses it begins at a whole byte and says so. (#384, #385,
  #386, #387)

- **Logica warns before memory or disk run out, and ends the capture in time.** It warns once, with
  the time left at the current rate, and then ends the capture while keeping everything that
  arrived, so it can be saved. The capture says which limit it reached. MCP clients get a
  `capture.limit` event. (#196, #199, #207)

- **A capture that ended in failure says why, apart from one you stopped.** The window, the saved
  file, MCP summaries and `logica inspect` carry the reason, and the data that arrived is kept.
  (#170, #207, #309)

- **A capture that ends because it reached its number of samples says so.** (#187)

- **Support for Logica's own firmware for the FNIRSI DLA-32 Plus is in the app, but the firmware
  itself is not released yet.** An analyser on FNIRSI's firmware works as before. An analyser that
  runs a test build of Logica's firmware is listed with a badge and its firmware version and says
  why when it cannot capture; on macOS, Windows and Linux Logica can capture from it, set its
  signal outputs, wait for triggers of several levels and update it. No installer of this release
  carries the firmware or its FPGA design. (#63, #67, #107, #191, #227, #228, #231, #232, #234,
  #236, #249, #252, #269, #271, #284, #286, #287, #289, #293, #295, #298, #312, #315, #316, #342, #393, #394, #399, #401, #408)

### Changed

- **A long live capture needs far less memory.** Quiet stretches cost almost nothing, so memory
  follows how much the lines change rather than how long the capture runs, and busy captures take a
  quarter of what they took. (#168, #201)

- **A capture can run for about 104 days at 1 GS/s instead of 4.9 hours.** (#171)

- **A long, mostly quiet capture is saved as a small file.** Where this saves at least about 1 MB,
  the `.lacap` file is written in format 1.1, which earlier releases cannot open; they say it is
  damaged. All other captures are still written as format 1.0. Files of format 1.0 open as before.
  (#176)

- **Live captures are taken in much faster,** so fewer samples are lost on a fast, busy signal,
  also through the MCP server. (#184, #211, #220)

- **The window offers no sample rate below 50 MS/s.** A rate you had chosen before becomes
  50 MS/s. MCP and the command line still offer every rate, and a device with nothing that fast
  keeps its own rates. (#190)

- **The sample rate list says how many channels a fast rate allows,** and the error for a rate that
  does not fit your channels says how many to use. (#228, #304)

- **A VCD file with a timestamp far beyond the rest opens as a long quiet stretch.** (#177)

- **With Logica's own DLA firmware, a live capture needs less of the computer's processor** (34 to
  47 % less to take in a busy signal, measured on one MacBook), **and on macOS other busy programs
  no longer make it lose samples** as easily. This does not change anything for an analyser on
  FNIRSI's firmware. (#259, #381)

- **With Logica's own DLA firmware, fast and busy signals on 16 and 32 channels take the computer
  much less work,** so that captures of them should no longer fall behind and lose samples. On a DLA-32 Plus,
  captures of 32 busy channels had every edge right that was compared. (#410)

- **The update dialog names the model of an analyser that waits in Logica's bootloader.** An
  analyser whose factory settings name no model gets no firmware, with the reason. (#291)

### Removed

- **The Saleae Logic Pro 16 is no longer listed.** Its driver was never finished and it could not
  capture. (#88)

### Fixed

- **A capture keeps running while decoders, searches or the window are busy.** Logica now takes in
  the analyser's data on its own, beside everything else. Before, drawing the minimap, listing the
  devices or adding a decoder to a fast capture could cost samples; with 8 busy channels at 250 MS/s
  a DLA lost 19 to 38 % of a 20 s capture. A decoder slower than the bus falls behind and catches up
  afterwards; on a capture that keeps only its newest part it stops with a note, and the part kept
  is decoded at the end. When the computer is under heavy load, this receiving keeps its share of
  the processor on macOS and asks for a higher priority on Windows (not tried with an analyser
  there). A very busy computer can still lose samples, on Linux sooner than on macOS and Windows,
  and so can a computer or disk slower than the signal; Logica reports it. If a capture loses
  samples that Logica 0.2 did not, set `LOGICA_INTAKE=poll` to go back to the old way, for this
  release only.
  Columns of the overview, also in `waveform.get`, can begin a little before the range asked for;
  `from` in the answer says where. (#398, #412, #414)

- **Adding a decoder to a running capture no longer freezes the window.** It appears at once,
  catches up by itself and shows how far it is. (#414)

- **Stopping a capture answers at once, also when a decoder is far behind.** The capture can be
  saved, closed or changed right away; its decoders go on and say so until they are done. (#414)

- **A decoder on a fast bus no longer ends the engine and loses the capture.** With SPI at 10 MHz
  on both data lines that happened after some seconds. Everything decoded together now takes at most
  a quarter of the computer's memory and at most 6 GB; a decoder that reaches the limit stops and
  says so, what it decoded stays, and the capture goes on. SPI with a chip select held active no
  longer ends the engine either, and its bytes appear while the capture runs, as do those of a long
  JTAG shift, in parts of 4,096 bits. The title of an I2C transaction names its first 100 transfers.
  Zoomed out, the waveform over millions of decoded bytes is drawn much faster. (#405)

- **The window no longer waits for its own questions about a long decode.** While a capture ran it
  asked again and again whether an SPI or I2C decoder's data is that of a memory chip, and every
  answer read all that was decoded: up to 27 s with SPI at 10 MHz. The answer now comes from the
  first and the newest 2,500 transfers and says so, and a page of the decoded table no longer goes
  through all frames. The window asks one question of a kind at a time, and less often while a
  capture runs. (#421)

- **Samples that a DLA with Logica's firmware dropped at the very end of a capture are reported.** Such a drop gave no warning,
  or was missing from the count. A capture that ends with an error now also says what was dropped before that. (#415)

- **An analyser that was unplugged can capture again once it is plugged in.** Until now every capture
  failed with "device disconnected" until Logica was restarted. A capture that ends this way now says
  plainly that the analyser was unplugged and that what was captured until then is kept. On Windows,
  Logica may not notice in every case and may still need a restart. (#426)

- **A capture that fills the disk ends with its data kept and can be saved.** (#193)

- **A capture that could not start says so,** also with `wait` in `capture.start` and in the MCP
  `capture` tool, which before reported success. A command on a capture that has no data yet says
  that it has started. (#207, #281)

- **A device whose driver stops unexpectedly can be used again without restarting Logica,** and
  what was captured is kept. (#318)

- **Logica no longer takes another maker's analyser for a FNIRSI DLA** when both have the same USB
  ID, for example the WeAct Studio Logic Analyzer V2. The Windows message about another installed
  driver no longer names FNIRSI. (#327, #334)

- **SPI with short or evenly spaced pauses is detected as SPI** instead of JTAG. (#352)

- **Capture settings that name a channel twice are refused** with the channel's name, instead of
  showing no edges on it. (#345)

- **Undo and redo bring back exactly what was,** including the view, removed channels and decoders
  and renamed ones. A device command that fails no longer keeps the device in use. (#142)

- **The decoded table no longer shows frames twice or skips some** while a decoder decodes again.
  (#292)

- **A screen reader now hears how many agent actions the Activity button counts.** (#391)

- **Firmware updates of a DLA with Logica's bootloader are safer.** An update is refused before
  anything is written when bootloader 0.1.0 cannot finish it or the memory with the FPGA design does
  not answer, and a stopped update never leaves new firmware with the old FPGA design. (#251, #308,
  #368)

- **Errors in files, protocols and requests are refused with the reason** instead of crashing,
  stalling or filling the memory: damaged VCD files, timestamps far too large, custom protocols that
  contradict themselves or report a problem twice, decoder roles that do not exist, captures past
  2^53 samples, and bad input from an agent over MCP. `logica convert` no longer leaves a
  half-written file or replaces a good one when it fails, and `logica <command> --help` prints the
  help. (#140, #145, #147, #148, #151, #157, #160, #165)

## [0.2.0] - 2026-12-13

### Added

- **Firmware update for an analyser that waits in Logica's bootloader.** An FNIRSI DLA with
  Logica's experimental bootloader and no firmware is now listed, with the reason it cannot
  capture, and "Update firmware…" writes FNIRSI's firmware file to it: the dialog shows what the
  file holds and what will be written, then a progress bar, then how it ended. Only what the
  analyser does not hold already is written, and every write is checked. Only the person in the
  app can do this; agents are refused (commands `firmware.inspect` and `firmware.update`,
  safety class `firmware`). A working analyser with that bootloader is updated the same way from
  "Update firmware…" in the analyser panel, and the bootloader itself can be replaced by a newer
  one. (#40)

- Window: a decoder that reads another decoder is added from that decoder. Its inspector has
  "Decoders on this one": what its data reads as (an SPI flash, an I²C EEPROM) is chosen already
  and says why it was found, and "Decoders" in the toolbar lists the same finds. Protocol lists
  are found by typing a part of the name, the group or a name the protocol is also known by.
  (#26)
- Stacked decoders are suggested: a decoder says which stacked protocols its data reads as, and
  why (flash commands in SPI transfers; a device answering at 0x50 to 0x57 on I²C, with the
  memory size read off the length of its address). Through MCP the `decoder` tool says it when
  a decoder is added; the command `decoder.stacks` lists every stacked protocol that can read a
  decoder, found or not, with the reason. Nothing is added without being asked. (#25)
- **I²C EEPROM**, a stacked decoder on an I²C decoder: what is written to and read from a
  24-series EEPROM with the memory address of every byte, the address carried over from earlier
  transfers, for chips with one or two address bytes. An EEPROM that does not answer while it
  stores a write is shown as busy, with how long that took; with the page size given, a write
  that wraps at the end of a page is marked. Through MCP and the command API: `decoder.add`
  with `protocol: "i2c-eeprom"` and `input`, the I²C decoder's id. (#20)
- Window: a decoder that reads another decoder (SPI flash, I²C EEPROM) is drawn in the group of
  the decoder it reads ("SPI + SPI flash"), its inspector leads to that decoder, and a decoder
  that is read says by which one and cannot be removed before it. (#22)
- Decoders on decoders: a stacked decoder reads a decoder you already have instead of channels,
  follows it when its settings change and while a capture runs, and is saved with the capture.
  The first one is **SPI flash**, on an SPI decoder: every command of a serial NOR flash by name,
  its address, the data read or programmed with the memory address of each byte, the status
  bits, and the maker and size from the JEDEC ID. A program or erase without write enable, a
  command cut short and data on four lines are marked and say why. Through MCP and the command
  API: `decoder.add` with `protocol: "spi-flash"` and `input`, the SPI decoder's id. (#19)
- Window: a setting, "A new capture", for what a capture you start does with the capture in
  front: it opens in a new tab, as before, or it replaces the one in front. Replacing closes
  only a finished capture from an analyser that was never saved; saved captures and opened
  files stay open. (#15)
- Window: a capture started while the Start screen is in front comes to the front, instead of
  running behind it. (#15)
- Window: the middle mouse button closes a capture's tab, and a tab's tooltip shows the file's
  path. The start screen becomes one column in a narrow window. (#15)

### Changed

- Window: the settings open as a dialog in the window instead of a window of their own. (#15)
- Window: the rail with the panel buttons is at the right edge of the window, and every panel
  opens next to it; a narrow strip frames the capture at the left edge. Channels, Markers, Search and
  Measurements are opened from the rail too, while a capture is in front, and the inspector
  they open in shares its place with the analyser and activity panels: opening one closes the
  other. The toolbar above the waveform keeps zoom, "Decoders"
  and "Measure a stretch". The settings button has a gear as its icon. (#15)
- Searching for pulses or edges on a busy channel is much faster: a search over 22 million
  edges takes a tenth of a second instead of three. Decoding PWM, summarising a capture and
  taking in packed samples (`.sr` files, analysers that send them) are two to four times
  faster. (#17)

### Fixed

- FNIRSI DLA: a Buffer capture no longer begins with the capture before it. The filler the
  analyser sends after a short capture arrives about a second later, after the driver had stopped
  reading, and the next capture read it as its first samples. The driver now reads the filler when
  it lets go of the analyser, and the stop's drain decides whether it is still due. (#44)
- FNIRSI DLA: the firmware version shown is the analyser's own (1.1 for the current vendor
  firmware), read from its version reply. What was shown before, 1.3.32, was not a version: its
  middle number followed the USB link, so the same analyser showed 1.2.32 on a USB 2 cable. (#33)
- Window: the waveform has the width of its place from its first frame. It was drawn 800 pixels
  wide for a moment after a capture opened, and a click in that moment landed on another time
  than the one under the pointer. (#29)
- Window: the keyboard map (F1) shows all its keys at once, in three columns; it had to be
  scrolled, sideways too. A dialog, the command palette and an open list no longer get a
  rectangular focus outline inside their rounded corners. (#15)
- Window: the `[` and `]` keys set the cursors on keyboards where they are typed with AltGr
  (German, French and others); they did nothing there. (#15)
- Window: while a dialog is open (the keyboard map, the question before an output is switched
  on), the window's shortcuts no longer act on what is behind it; Ctrl W closed the capture. (#15)
- Window: zoomed far into a long capture, the selection and a marker's stretch are drawn exactly
  where they end, and decoded data, packets and problems that lie before the view no longer
  leave a mark at its left edge. (#15)
- Window: a drag in the waveform that the system ends (a touch that turns into a scroll) no
  longer leaves the view following the pointer. (#15)
- Window: Measurements goes back to the first channel when the virtual analog channel it
  measured is removed, instead of reporting an error. A text field committed with Enter and then
  left sends its change once. With many captures open, a tab keeps its name and close button. (#15)

## [0.1.0] - 2026-12-07

The first release. This repository continues the first code base (`logica-rust`) in a new
structure, with a fresh history.

### Added

- Devices: the FNIRSI DLA-32 Plus captures in Buffer and Stream from 1 MS/s to 1 GS/s, with a
  -5 V to +5 V threshold, a hardware trigger of up to 16 levels with a chosen position, and four
  PWM outputs that are off by default and that only the person can switch on. On Windows the
  analyser needs the WinUSB driver.
- Devices: the FNIRSI DLA-16 Plus is recognised by its `DL16` reply and captures 16 channels with
  the same rates, Buffer/Stream modes, threshold and four PWM outputs as the DLA-32 Plus; its
  trigger has one level, because advanced triggering is a DLA-32 Plus feature. The driver also
  uses the USB port path as the device id when the analyser reports its shared placeholder serial,
  so two units no longer collide. `dla_check` follows the model: 32 channels and two trigger
  levels on a DLA-32 Plus, 16 and one on a DLA-16 Plus. `dla_probe` reports the connected
  analyser without starting a capture or switching an output on. The device documentation now
  records the FPGA/DDR3 parts, the current DLA-32 status and package comparison, and the ways to
  dump the SPI flash and, where possible, the MCU; dumps stay local. (#5)
- Devices: the Saleae Logic Pro 16 is recognised and listed with its published channels and
  rates, marked "In progress" in the analyser list; its driver loads the bitstream and firmware
  from the installed Logic 2, runs the session and configuration, and has a D0 6.25 MS/s Stream
  path. Other settings are refused with the reason, and the capture start and stream remain
  unverified on hardware (the application's live-pair traffic is the remaining unknown).
- Devices: the virtual analyser `logica-vla`, for live capture without hardware.
- Files: open FNIRSI `.demo`, sigrok `.sr` and VCD files; save `.lacap`, Logica's own
  single-file format, which recovers from an interrupted save.
- Decoders: UART, SPI, I²C, I²S, CAN, JTAG, SWD, PWM, NEC infrared, DHT, WS2812, 1-Wire and
  DMX512, and custom protocols described as JSON, with automatic detection that gives its
  evidence.
- Virtual analog channels from digital data: serial ADCs on SPI and I²C, a parallel bus, a PWM
  level, PDM, and math channels, with measurements, search and CSV export.
- MCP: a server with tools to open, capture, decode, search, measure and render, through
  `logica mcp` or over HTTP on the local machine.
- CLI: `logica inspect`, `logica convert`, `logica open` and `logica mcp`.
- Window: a new design in a dark and a light theme. Captures open in tabs; each trace carries
  its name, shows its high and low level, and the channels of a protocol form a group with the
  decoded data inside. "Decoders" lists the protocols it found, the table below lists the frames, two
  cursors measure time, and the activity panel shows what you and agents did, with undo.
- Window: an analyser panel to capture from a device: mode, sample rate, duration, threshold and
  channels, a trigger built from steps, and the PWM outputs, each switched on only after you
  confirm it. It says what is wrong with the settings before you start, and a running capture
  follows the newest data until you look back.
- Window: an inspector next to the waveform. Add a decoder by hand and change its name,
  channels, settings and how its data is written; rename, colour and hide channels; set, name
  and remove markers. Each change can be undone.
- The app, its windows and its installers carry the Logica icon.
- Window: search (Ctrl+F) for decoded content, edges and pulses, with a list of hits to step
  through, and measurements (Ctrl+M) of a channel over the selection or the view.
- Window: add, change and remove virtual analog channels from the list of channels, and export
  their values as CSV.
- Window: a command palette (Ctrl+K) that finds every command, capture, decoder, channel and
  marker, and a list of the keyboard shortcuts (F1).
- Window: virtual analog channels can be searched (crossings of a level, stretches above, below
  or between values) and measured (mean, RMS, extremes), and their values are shown at the
  cursors.
- Window: a trigger step can be asked to happen several times and to keep triggering, and a
  marker can be moved to cursor A or stretched over the selection.
- Window: the side panel, the inspector and the decoded data can be resized by dragging their
  edge or with the arrow keys, and keep their size.
- Window: a minimap above the waveform shows the whole capture and where the view is in it,
  and moves the view by dragging, a click or the keys. It can be switched off in the settings.
- Window: a channel can have any colour, chosen in a colour picker or written as hex, besides
  the ready-made ones.
- Window: a marker is moved by dragging its flag on the time scale.
- Window: one "Decoders" button opens a panel that lists the decoders, finds protocols on all
  channels or on chosen ones, and adds a decoder by hand. A look only lists what it found,
  each with its channels and how sure it is; a find is decoded when you add it.
- Window: the analyser panel has "About this analyser": firmware, serial number, connection,
  USB port and driver, what the analyser can do, and a button to copy it all for a report.
- Window: decoded data under a signal is drawn as rounded chips, and a decoder can show a
  second line with each whole packet as one text ("Show a packet line" in its settings).
- MCP and command API: `decode` (`decoder.add`, `decoder.update`) takes `packetLine`, and
  `waveform.get` returns the packets for it.
- MCP and command API: `summarize` (`analysis.detect`) takes `channels` to look only at the
  channels named.
- Window: opening a large file and other long work is shown in a card with the time it has
  run, and a message that something failed stays until it is dismissed.
- Window: the decoded table lists every frame, reading on as it is scrolled, and can be
  narrowed to frames containing a text or to those with a problem.
- Window: several analysers capture into one capture from the analyser panel, lined up at
  their starts or by a signal they share.
- Window: a capture that fails before its first data says why in a notice.
- Window: channels can be grouped by hand under a name, from a channel's settings.
- Window: the list of search hits shows the time between one hit and the next.
- Window: a virtual analog channel's row is made taller or shorter by dragging its lower edge.
- Window: in Buffer mode the analyser panel shows the longest capture for the channels chosen,
  because they share the analyser's memory, and says so when a length does not fit.

### Changed

- Window: cursors are placed with "Measure a stretch" (Ctrl+Shift+M, or its button in the
  toolbar) instead of a plain click. While it is on, a guide follows the pointer and snaps to
  the edges of the channel under it, at any zoom; the first click places cursor A, the second
  cursor B, and the stretch between them is selected and measured on that channel. A click
  without it places nothing, and Alt and a click no longer sets cursor B. (#10)
- Docs: the README's analyser flowchart no longer includes the Saleae node, whose parentheses
  broke Mermaid rendering, and the README no longer lists the Saleae Logic Pro 16, whose
  capture is not verified; its driver and documents are unchanged. (#6, #10)
- Devices: the Saleae Logic Pro 16 documentation now says "in progress": the D0 path is written,
  the capture start is unverified, and other settings are refused. (#5)
- The project is restructured: one crate per device under `devices/`, the file importers in
  their own crate, a smaller set of documents, and reserved places for open firmware and FPGA
  code for the DLA.

### Fixed

- Window: the waveform no longer goes blank at its sides while zooming or panning. It was read
  again only once the wheel or the drag rested; now it is read continuously while the view
  moves, with a margin to either side that is drawn at once. (#10)
- Devices: the FNIRSI DLA driver waits after opening, after a stop and after a change of an output
  before it configures a capture; without that wait the analyser ignored the setup, so the first
  capture could run with the previous threshold, rate or channel set. A stopped Stream is drained
  too, so the next capture no longer starts with its tail, and reopening the analyser right after
  closing it retries the interface claim. (#8)

[Unreleased]: https://github.com/felix-homelab/logica/compare/v0.5.0...HEAD
[0.5.0]: https://github.com/felix-homelab/logica/compare/v0.4.0...v0.5.0
[0.4.0]: https://github.com/felix-homelab/logica/compare/v0.3.1...v0.4.0
[0.3.1]: https://github.com/felix-homelab/logica/compare/v0.3.0...v0.3.1
[0.3.0]: https://github.com/felix-homelab/logica/compare/v0.2.0...v0.3.0
[0.2.0]: https://github.com/felix-homelab/logica/compare/v0.1.0...v0.2.0
[0.1.0]: https://github.com/felix-homelab/logica/releases/tag/v0.1.0
