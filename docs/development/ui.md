# The window

> **Status: the design is pending.** The first window is not carried into this repository. A new
> design is being drawn; the renderer is rebuilt on it once the mockups of the main screens are
> approved (ADR 0013). This document holds what is already decided and the requirements that do
> not depend on the look. The sections marked *pending* are filled in with the design.

The interface is a desktop application window (Electron and React, ADR 0002), not a web page. It
reaches the engine only through the command API ([architecture](../architecture.md)); every
command exists for agents and the command line too (ADR 0001).

## Decided

- **Direction: calm instrument.** Dark first, with a light theme of equal standing. A neutral
  surface, one accent colour, and colour reserved for channels and decoded data: the waveform is
  the picture, the chrome steps back. Dense but quiet, like a current code editor.
- **Foundation (ADR 0013).** Headless, accessible primitives (Radix UI or React Aria) for menus,
  dialogs, popovers, tabs and tooltips; our own design tokens (CSS custom properties) and CSS on
  top; Zustand for the window's state, split by feature. No ready-made visual theme.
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

## Pending

- Tokens: the grey scale, the accent, the channel palette, type scale, spacing, radius.
- Layout: where the device panel, channels, waveform, inspector and bottom panels sit, how they
  dock, the minimum window size and what happens below it.
- Each screen and panel in detail, the start screen, the capture flow, the trigger builder.
- Icons and the logo (a waveform that forms an L).
- Which primitive library, and how components are documented and checked by eye.

## Performance budgets

| Interaction | Budget |
|---|---|
| App start to start screen (warm) | under 1.5 s |
| Pan and zoom, 16 channels, any capture size once indexed | 60 fps; no frame over 33 ms |
| Open a 1e9-sample, 16-channel `.lacap` (already indexed) | first view under 2 s |
| Import and index a 50 M-sample, 6-channel `.demo` | under 2 s on a laptop |
| Change a decoder setting, visible window updated | under 100 ms |
| Renderer main-thread task during capture or import | none over 50 ms |

The first window met all of them with Canvas 2D ([benchmarks.md](benchmarks.md)); the new one is
measured the same way, in the real app through the path the window uses. If Canvas 2D cannot meet
the pan and zoom budget at 32 channels, the trace layer moves to WebGL2, recorded as an ADR then.

How the window gets its data within these budgets: the engine answers `waveform.get` with edges
when zoomed in and level-of-detail buckets when zoomed out, so the window never holds capture
data, only what it draws. The person's own panning is sent to the engine throttled and not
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
  capture or quitting asks first.
- Each part of the window reads again only on the events that concern it.
- Error boundaries per region, and a log file in the data folder for the main process, the engine
  process and the window.
