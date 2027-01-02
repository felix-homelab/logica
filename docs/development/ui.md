# The window

> **Status: being rebuilt.** The mockups of the main screens are approved as the starting point
> (ADR 0013), and the renderer is rebuilt on them step by step. [Built so far](#built-so-far)
> says what the window can do today and what is still missing from the first window.

The interface is a desktop application window (Electron and React, ADR 0002), not a web page. It
reaches the engine only through the command API ([architecture](../architecture.md)); every
command exists for agents and the command line too (ADR 0001).

## Decided

- **Direction: calm instrument.** Dark first, with a light theme of equal standing. A neutral
  surface, one accent colour, and colour reserved for channels and decoded data: the waveform is
  the picture, the chrome steps back. Dense but quiet, like a current code editor.
- **Foundation (ADR 0013).** Headless, accessible primitives (React Aria Components) for menus,
  dialogs, popovers, tabs and tooltips; our own design tokens (CSS custom properties) and CSS on
  top; Zustand for the window's state, split by feature. No ready-made visual theme.
- **Tokens.** `packages/ui/src/tokens.css` holds both themes: four surface greys, one teal
  accent, violet for everything an agent did, eight channel colours, the type scale, spacing and
  radius. A test checks their contrast.
- **Logo.** A signal trace that falls, runs low and carries one pulse, so it draws an L
  (`assets/logo/`).
- **Mockups.** `design/mockups/` shows the main screens in both themes. They are approved as the
  starting point; the window is expected to move on from them as it is built.
- **Layout: the waveform takes the window.** A top bar holds the open captures as tabs, a narrow
  rail at the right edge opens one panel at a time, right next to it, and a narrow
  strip at the left edge is its counterpart, so the capture sits in a frame and a signal that
  runs out of view ends at a line of the window; a status line is at the bottom. The rail has the window's
  panels at the top (the analyser, the activity) and under them, while a capture is in front,
  that capture's panels (channels, markers, search, measurements). Those are the inspector,
  which is in the same place next to the rail: a button and the panel it opens are never on
  opposite sides of the window, and opening one panel closes the other. The toolbar above the
  waveform keeps what acts on the view: zoom, "Decoders" and "Measure a stretch". Panels are
  closed until they are needed; the decoded table under the waveform is one line until opened.
- **Signal rows.** There is no label column. Each trace carries a tag with the channel's number
  and its name or role. Every channel is a block of its own with a gap around it; the channels a
  decoder reads form one group with the decoder's name on top and what it read in a band under
  the channel the data is on. A decoder that reads another decoder (SPI flash on SPI) is in that
  decoder's group, named in its title ("SPI + SPI flash"), with its own band. Every signal has dotted lines for high and low, named 1 and 0 at
  the right (an analog row has them at round values), so a flat trace still shows its level. A
  time scale above the rows has a label at every division, and the divisions run through all
  rows as grid lines. Channels grow to fill the room, between 50 and 84 pixels; with more
  channels the rows scroll and the scale stays. The trigger, cursors and markers have their
  flags on the time scale. `blocks.ts` computes the rows and is tested on its own.
- **Colours a capture brings.** A file may give its channels colours of any lightness. The colour
  is used for the trace, a swatch in the tag and the group's edge; names are always in the text
  colour, so they read in both themes.
- **Icons.** Our own small set of line icons in `packages/ui` (20 by 20, drawn in the text
  colour), so the window needs no icon package.
- **Dependencies of the window.** `react-aria-components` for the accessible primitives
  (ADR 0013), and `zustand` for the window's state, because it lets code outside React (engine
  events, the menu) read and change the state without a provider.
- **Packages.** `apps/desktop` (Electron main, preload, engine host, renderer entry),
  `packages/ui` (tokens and components), `packages/api` (TypeScript types and client generated
  from the command API contract, never written by hand).
- **Scope the design covers from the start**, so nothing is bolted on later:
  1. what the first window did: waveform with level of detail, cursors, selection and markers;
     decoders grouped with their channels, frames and data as text under them; virtual analog
     channels as rows with a value axis; the decoded table; measurements; search; analysis with
     evidence; the activity feed with undo; live capture; the command palette; settings;
  2. a **device panel for the DLA**: rate, depth, threshold, a trigger builder, the PWM outputs,
     device state and firmware information, saved capture presets;
  3. a **workspace**: several captures as tabs, dockable and resizable panels, saved layouts, a
     start screen with recent files and devices, session restore;
  4. **deeper analysis views**: measurements with statistics, timing between cursors and markers,
     protocol-specific tables, exports, comparing two captures.
- **Order of building:** the first point (parity), then the device panel, the workspace, the
  analysis views.
- **Carried over from the first window:** its tested pure logic (view arithmetic, lanes, the
  capture plan, waveform drawing). Components and styling are new.

## Principles that stay

- **Native where it matters.** Native open and save dialogs, file associations for `.lacap`,
  `.demo`, `.sr` and `.vcd`, drag a file onto the window to open it.
- **Command palette first.** Every command is searchable; everything has a keyboard shortcut,
  shown next to it.
- **Explain by default.** Every detection and problem has a "why".
- **The person always sees what agents do, and can stop them.** Agent actions are marked as
  such, listed with undo, and "Stop agent actions" pauses their capture and output commands.
- **Outputs are confirmed in the app.** Switching on a hardware output asks the person in the
  window, never through the agent's client.
- **Colour is never the only signal.** Problems also have shapes and text; trace labels name
  channels; a state is a word, not only a colour.
- **Units.** Sample rates are written in samples per second (S/s, kS/s, MS/s, GS/s), never in Hz,
  which is kept for frequencies.
- **Calm motion.** Short transitions for panels and popovers only; nothing animates on the
  waveform except live capture. The reduced-motion setting is respected.
- Keyboard-operable everything, visible focus, sentence-case plain copy.

## Built so far

- The status line at the bottom says "Keeping the computer awake" while a capture runs or waits
  for its trigger, which is when main holds the blocker (docs/architecture.md, "Staying awake").
- The start screen: open a file (dialog, drop, recent files), the analysers the engine found, and
  how an agent connects.
- The firmware update dialog (ADR 0016), for an analyser that waits in Logica's bootloader: the
  start screen and the device panel show why it cannot capture and offer "Update firmware…". The
  dialog asks for the firmware file, shows what it holds and which images will be written, then
  a progress bar with what is being done (it cannot be closed while firmware is written), then
  what was done or why it stopped, with "Try again". A working analyser offers the same dialog
  under "About this analyser"; it is restarted into its bootloader when the update starts. The
  file may also be a firmware package of Logica's (`.fw`) or a bootloader image of Logica's, which
  replaces the bootloader. For a file the person chose it says that nothing shows who made it.
- New DLA firmware on GitHub (ADR 0025; `updatecheck.ts`, `releases.ts` in main,
  `firmwareoffer.ts`, `FirmwareNotice.tsx` in the window). Main asks for the list of releases at
  start when the last time is a day old, then daily, and on **Check now** in the settings; the
  switch "Check for updates" turns all three off. It takes only a published `dla-firmware-vX.Y.Z`
  release whose description is signed with the maintainer's key and fits it. A line over the window
  says when a DLA-32 Plus or DLA-16 Plus with Logica's firmware has an older version, or cannot
  capture without firmware: "Firmware 0.2.0 is available for this DLA-32 Plus. It has 0.1.0.", with
  **What is new** (the changelog section with its headings, lists, bold and code, `releasenotes.ts`; anything else as written, never as HTML) and **Not this version** (not offered for an
  analyser that cannot capture without firmware). The same version or a newer one gets no line, and
  an analyser with FNIRSI's firmware never does; its panel only says that Logica's firmware can
  replace FNIRSI's. An automatic check that fails writes a log line; **Check now** says why.
  **Download…** on the line, or **Download firmware X.Y.Z** in the firmware dialog (there for every
  model with a package this Logica reads), fetches the package, keeps it only with the signed size
  and SHA-256, and shows its plan. Nothing is fetched without that press, and nothing is written
  without **Update the firmware**. The window names the file by a fixed word; the engine process
  hashes it again and puts the path in (`src/main/downloaded.ts`). A package that needs a newer
  Logica is not downloaded, and the line says to update Logica first.
- A newer Logica where the app does not update itself (macOS, Linux without an AppImage;
  `LogicaNotice.tsx`): from the same request, "Logica 0.5.0 is available. This is 0.4.0.", with
  **Open the download page** and **Not this version**. Windows and the AppImage keep their
  automatic update and get no second notice.
- Captures as tabs, with the Start tab always there to return to the start screen; save, save as
  (a title that was the file's name takes the new file's name) and close (also with the middle
  mouse button on the tab), with a question before unsaved work is lost. A tab's tooltip is the
  file's path. With many captures open the tabs get narrower, down to the start of the name and
  the close button.
- The waveform as described above: level-of-detail drawing, zoom and pan by Ctrl and the wheel,
  drag and keys,
  cursors A and B with the time between them, a selection, markers and the
  trigger, virtual analog channels as rows.
- "Measure a stretch" (Ctrl+Shift+M, a toggle in the toolbar and in the Measurements panel)
  is how cursors are placed with the pointer; a click without it places nothing, so panning
  never moves a cursor. While it is on, a guide follows the pointer with the time there and
  reaches 12 pixels to either side for the nearest edge of the channel it is over: a solid
  line and a dot on the edge when it snapped, a dashed line where it did not. The first click
  places cursor A, the guide then shows the length of the stretch and what it is as a
  frequency, and the second click places cursor B, selects the stretch, switches the tool off
  and opens Measurements on that channel. Escape stops the tool and keeps what was placed.
  Zoomed out, where the waveform is drawn from buckets, the edges near the pointer are read
  from the engine (`measure.edges`); where more than 2,000 lie within reach no single edge can
  be pointed at, and the pointer stays where it is. Decoded data and virtual analog rows have
  no edges to snap to. The `[` and `]` keys place the cursors in the middle of the view
  without a pointer, also where they are typed with AltGr (which arrives as Ctrl and Alt
  together). `measuretool.ts` holds the arithmetic and is tested on its own.
- "Decoders" in the toolbar is the one way to decoders: detection lists every protocol it finds
  with its channels and how sure it is, and says why when it finds none. A find becomes a
  decoder when the person adds it.
- Decoded data in the waveform: a line under the channel the data is on, each frame a rounded
  chip in the channel's colour, filled and outlined, with its value; control frames (start, stop, acknowledge) are
  outlines, a problem is red with an outline and a "!". Data too narrow to label reads as one
  string per packet in one chip. A decoder's "Show a packet line" adds a second line under
  its data: each whole packet (a UART line, an I²C transaction) as one outlined chip with its
  data as text, in the decoder's data format.
- The decoded table of a decoder, where a row's time brings its frame into view. It reads 200
  frames at a time and the next ones as its end is scrolled to (or with "Show more"), and is
  narrowed to frames containing a text or to those with a problem. A page is added only where the
  list ends, and a list read again because its decoder decoded again stays as long as it was, up
  to 1,000 frames (the most one read gives).
- The activity panel: who did what, undo and redo, and "Stop agent actions".
- The analyser panel: the device and its state, mode, sample rate, duration (or until stopped,
  for a Stream), threshold and channels; a hardware trigger as steps of conditions, each with how
  often it must happen and whether it keeps triggering, and its position in a Buffer capture; the
  PWM outputs, each switched on only after a confirmation. Where the channels share the device's
  memory, it shows the longest capture for the channels chosen. A stream that runs until it is
  stopped says for how long only where the device counts the samples and the count ends it
  within a day (the stock DLA protocol at 25 MS/s and up); where the device sets no count it asks
  for the capture store's ceiling (2^53 samples), not for a day. An input the analyser holds HIGH
  (#449) has a corner mark on its channel's button, whose name and tooltip say "held HIGH", with a section that says why and offers to reload the
  FPGA: it asks first (wires off or LOW, outputs switch off), looks again and says what is free. A
  capture whose steady HIGH is such an input has a warning note that says so.
  The window offers no sample rate below 50 MS/s (`MIN_OFFERED_RATE_HZ` in `captureplan.ts`); the
  engine, the command API, MCP and the command line keep every rate. The store cuts each device's
  rates when it reads the session, so the start screen, the panel, "About this analyser" and
  capturing several analysers together all see the same list. A device with nothing at 50 MS/s or
  faster (the synthetic device, a virtual analyser set up with slow rates) keeps its rates, so it
  can still capture. A rate remembered from an earlier session that is no longer offered becomes
  the lowest one offered. A Stream starts at the lowest offered rate the connection keeps up with
  for the channels.
  It shows only what the device has, says what stands in the way before the start, remembers
  the settings per kind of device, and offers to take over a device an agent holds.
- The inspector, next to the rail, for what is selected. A decoder (its group's name
  opens it): name, how its data is written, which channel carries which signal, the protocol's
  settings, its notes and problem counts, and removing it; after decoding again it says how the
  problem counts changed. "By hand" in the Decoders panel sets one up by hand: protocol, channels, a name. Its
  protocol list is found by typing (a part of the name, its group, or a name it is also known
  by) and has only protocols that read channels. A stacked decoder (ADR 0015) is added from the
  decoder it reads: that decoder's inspector has "Decoders on this one" with the stacked
  protocols that fit it, the one its data reads as chosen already, and the reason it was found
  or not (`decoder.stacks`, asked one at a time, and every 5 s at most while a capture runs or
  is still being decoded);
  the Decoders panel lists the found ones under "Found in what is
  decoded". Nothing is added until the person presses Add. A stacked decoder's inspector has
  "Reads" with a link to that decoder where the channels are; a decoder that is read names its
  readers and cannot be removed before them. A
  channel (its tag opens it): name, colour (one of eight, or any other from a colour picker or written as hex) and whether it is shown; "Channels" lists them all,
  hidden ones too. "Markers" lists the markers and sets one over the selection, at cursor A or
  in the middle of the view; a marker (its flag on the time scale opens it, and dragging the flag moves it) has a label and a
  note, can be moved to cursor A or stretched over the selection, and can be removed. Every change is a command with an entry in the activity panel.
- Search (Ctrl+F), in the inspector: decoded content of a decoder (text, only frames with a
  problem), edges of a channel, pulses of a level longer or shorter than a time written with
  its unit ("80 ns"), or where a virtual analog channel crosses a level or stays above, below
  or between values. The hits are a list that leads to each place, each with the time since the hit before (the
  spacing of single edges is read off it), with Previous and Next; at
  most 500 are listed, and it says when there are more.
- Measurements (Ctrl+M), in the inspector: a channel's frequency, period, duty cycle, edges,
  narrowest pulse and glitches over the selection, or over the view when nothing is selected,
  following both as they move, and on the channel a stretch was placed on with "Measure a
  stretch"; for a virtual analog channel its mean, RMS, extremes and peak
  to peak, and every such channel's value at the cursors with the difference between them.
- Virtual analog channels, in the inspector: "Channels" lists them with their range, adds one
  and exports the values as CSV; a row's tag opens its channel. One form adds or changes a
  channel: the source and its channels (or a decoder to read from), the source's settings with
  the ADC chips it knows, a formula of two operands for a math channel, the scaling, and the
  name, drawing style and row height. It says what is still missing and is sent as a whole, so
  each add and each change is one entry in the history.
- The command palette (Ctrl+K, or "Search commands" in the top bar): every command of the window
  with its key, the open captures, and the decoders, channels, virtual analog channels and
  markers of the capture in front. A command that needs a capture is listed without one, with
  the reason it cannot run. The keyboard map (F1) lists the keys, in columns, so all of it is
  read without scrolling. Both, and the key handler,
  read one list of commands (`commands.ts`), so a key that is shown is a key that works. While
  a dialog is open the window's keys do nothing to what is behind it.
- The minimap above the waveform (a setting, on at first): the whole capture in one strip, how busy it is where, the
  trigger and the markers, and the view as a window in it. The window is dragged, a click
  elsewhere centres the view there, a double click shows everything, and with the focus the
  arrow keys, Page Up and Down, Home and End move the view. While a capture runs it is drawn
  again twice a second. The engine's buckets can be longer than a column of it; a
  bucket's transitions are then shared out over the columns it covers.
- A virtual analog channel's row is made taller or shorter at its lower edge, by dragging it
  or with the arrow keys when it has the focus (40 to 800 pixels); the change is one command.
- Groups made by hand: a channel's Group field in the inspector puts it under that name with the
  other channels of the group, where the first of them is. A channel a decoder reads stays in
  the decoder's group.
- Several analysers into one capture: with more than one analyser found, the analyser panel has
  "Other analysers". Each one switched on captures along with the channels and threshold it
  was last set up with, at this capture's rate and without a trigger of its own; "Line up by a
  shared signal" asks for that signal's channel on every analyser. What stands in the way (a
  rate the other does not offer, a shared signal on a channel that is not captured, a capture
  too short to be lined up) is said before the start.
- A capture that fails before its first data (it has no tab to say so in) is said in a notice,
  with the engine's reason. One that fails after data arrived is said the same way, with the
  reason (`capture.done` with `failure`) and that what arrived is kept; a stop by the person is not
  a failure and says nothing.
- The capture guard's warning before memory or disk run out, and its end of a capture, are said
  in a notice with the engine's sentence (`capture.limit`, ADR 0018).
- A Stream capture "until I stop it" can "keep only the newest part": the seconds to keep go to
  `capture.start` as `keep`, and a note says that older samples are dropped while it runs.
- Under it, "Start at whole packets" (off at first, #378): each decoder begins at its first whole
  packet after the cut instead of in the middle of one. The Decoders panel of such a capture has
  the same switch, so it can be changed afterwards. While it is on, the time scale has a "Cut"
  flag where the kept part begins, and each channel is dimmed up to where the first decoder that
  reads it starts (without a decoder up to the cut). The decoder's view says why it starts there; a start that is not
  certain is marked in the list too. The waveform's description says both to a screen reader.
- Work that takes time (opening a file, saving, decoding, searching) is said in a card at the
  top of the window once it runs longer than 0.4 s, with the time it has run from 3 s on; a
  waveform says "Reading the waveform…" until its first data is drawn. A notice that
  something went wrong stays until it is dismissed.
- Decoders, in the inspector (the toolbar's one "Decoders" button): the decoders the capture
  has, each opened or removed from the list, and adding one, by finding protocols or by hand.
  Opened for the first time in a capture, the panel looks at every channel at once. A look is on
  all channels or on chosen ones (looked at as if the capture had no others), in the whole
  capture or only in the selection. A find is a row: the protocol, which channel has which
  role, how sure it is in a word and a number, and "Add"; its settings and what speaks for and
  against it open below it. Looking never decodes: a find becomes a decoder only when added,
  one by one or all at once. The candidates that lost and the protocols ruled out, with the
  reason, can be opened to compare. A channel's settings have "Look for a protocol on this
  channel".
- "About this analyser" at the end of the analyser panel: model, firmware, serial number (a
  placeholder serial is said to be one; a real one is shown here and left out of the copied
  text, because it identifies one piece of hardware), connection speed, USB port, driver and id, and under
  "What it can do" the channels, rates, modes, memory, threshold, trigger and outputs, all as
  the driver reported them. What a device does not report reads "Not reported". "Copy" puts
  it on the clipboard as text for a report. A DLA that runs Logica's own firmware carries the
  badge "Logica 0.1.0" (`FirmwareBadge.tsx`: text with a tooltip that says what it means, so not
  colour alone; hidden text "Firmware:" tells a screen reader whose version it is) on the start screen's list and the panel's header, and its name in the
  panel's list of analysers says so; the firmware row of "About this analyser" says whose
  firmware it is. The window tells the two apart by the `firmware` the driver reports: "Logica
  x.y.z" for ours (`adapter.rs`), the vendor's own number for the stock firmware, which gets no
  badge. No contract change: the field was already there. The e2e test uses a pretend DLA
  (`LOGICA_TEST_DLA`). An analyser on Logica's firmware that cannot capture reads "Needs a firmware
  update" only when its driver says that firmware helps (`needsFirmware`: its FPGA design is missing
  or does not fit), else "Cannot capture yet", as on USB 2, with the reason below it.
- Resizable panels: the side panel, the inspector (each with its own remembered width, in
  the same place) and the decoded data each have an edge to
  drag, or to move with the arrow keys when it has the focus (Home and End for the limits,
  Enter or a double click for the usual size). A panel keeps a smallest size and leaves the
  waveform room in a small window; the sizes are remembered.
- Live capture: the capture appears as a tab at once and the view follows the newest data until
  the person looks back; "Follow", "Stay here" and "Stop capture". When it ends, a view that
  was still following ends on its last sample (a short capture is shown whole), and one the
  person moved stays; a capture nobody set a view of, such as one the window never saw running,
  shows all it kept. Undoing a view set while capturing does not bring back that
  empty opening view: it shows all that is kept, and a capture still running then ends showing all
  of it. The setting "A new capture"
  says what a capture started in the window does with the one in front: it opens a new tab (the
  usual), or it replaces the capture in front, closing it without a question once the new one
  has started. Only a finished capture from an analyser that was never saved to a file is
  replaced; a saved capture, an opened file and a capture still running stay
  (`captureToReplace`). A capture an agent starts always gets its own tab.
- The settings, a dialog in the window (Ctrl+, or the rail): the theme, the minimap, what a new
  capture does with the one in front, whether
  agents may connect, the memory for capture data, updates with **Check now**. Every change is saved at once. Both
  themes; the engine's supervision (restart, lost files offered again).

Everything the first window had is rebuilt.

## Pending

- Saved capture presets in the analyser panel.
- The analysis views in detail; how panels dock, the minimum window size and what happens
  below it.
- How components are documented and checked by eye.

## Performance budgets

| Interaction | Budget |
|---|---|
| App start to start screen (warm) | under 1.5 s |
| Pan and zoom, 16 channels, any capture size once indexed | 60 fps; no frame over 33 ms |
| Open a 1e9-sample, 16-channel `.lacap` (already indexed) | first view under 2 s |
| Import and index a 50 M-sample, 6-channel `.demo` | under 2 s on a laptop |
| Change a decoder setting, visible window updated | under 100 ms |
| Renderer main-thread task during capture or import | none over 50 ms |

The first window met all of them with Canvas 2D ([benchmarks.md](benchmarks.md)); the new one is to be
measured the same way, in the real app through the path the window uses. That test is not written
yet; only the packaged app's cold start is measured (`npm run smoke -w apps/desktop`). If Canvas 2D cannot meet
the pan and zoom budget at 32 channels, the trace layer moves to WebGL2, recorded as an ADR then.

How the window gets its data within these budgets: the engine answers `waveform.get` with edges
when zoomed in and level-of-detail buckets when zoomed out, so the window never holds capture
data, only what it draws. While the view moves, one read is always under way and the next is
for where the view is by then (`newest.ts`), so the picture follows a wheel or a drag instead of
waiting for it to rest; each read covers the view and as much again to either side
(`readRange`), so what comes into view while panning or zooming out is drawn before its own
answer arrives. The minimap and the look for devices keep to one read at a time too, and a window that cannot be
seen (minimised, hidden or covered) asks for none of these (`asking.ts`): every read takes the engine's time
from a running capture (#396). What was read but lies outside the view is not drawn, and a stretch that reaches
out of the view (the selection, a marker's stretch) is cut off just outside it (`stretchToX`): a
canvas computes with too little precision for an end billions of pixels away. A live view that
follows the newest data reads only itself. The person's own panning is sent to the engine throttled and not
recorded in the history; the window adopts the engine's view only when someone else changed it.

## Accessibility

- The waveform is a canvas; everything on it is also available as text: measurements, the decoded
  table, search hits, markers. The canvas has a live text description of the visible range.
- The keyboard map is documented in the app.
- Contrast meets WCAG AA in both themes, checked on the token set in a test; axe checks run in the
  end-to-end tests, in both themes.

## Security

The Electron baseline is in [architecture](../architecture.md#electron-security-baseline): a
sandboxed renderer with context isolation and no Node, one typed bridge from the preload, a strict
Content Security Policy, no remote content, no navigation.

## Reliability requirements

Learned with the first window and kept:

- The engine process is supervised: it says when it is ready or why it cannot start; a crash
  restarts it (with a growing delay, a few times at most), calls waiting on it are answered with
  the reason, and the window offers to open the files again.
- Unsaved work is protected: the engine knows which captures have unsaved changes; closing such a
  capture or quitting asks first. A capture that is still running when the app quits is stopped,
  kept and listed under Recent ([architecture.md](../architecture.md#quitting)), and the question
  says so.
- Each part of the window reads again only on the events that concern it.
- Error boundaries per region, and a log file in the data folder for the main process, the engine
  process and the window.
