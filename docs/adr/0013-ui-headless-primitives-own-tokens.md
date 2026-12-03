# ADR 0013: The UI is built on headless primitives with our own design tokens

Status: accepted (December 2026); the design itself is pending

## Context
The first window grew feature by feature: about 9,700 lines in the app with hand-written CSS, a
small component package and a single store for all state. Its code and its look are being redone
(the engine and the command API are not affected, ADR 0001). The new window must be clean,
user-friendly and rich in features: it is designed from the start for a device panel for the DLA,
a workspace with tabs and dockable panels, and deeper analysis views, and built first to do what
the old window did.

A logic analyser's window is mostly one custom canvas and dense, specialised panels. Ready-made
component libraries give the least where this window needs the most, and decide the look.
Writing menus, dialogs, popovers and focus handling ourselves means redoing hard accessibility
work.

## Decision
- **Headless, accessible primitives: React Aria Components** (chosen by the maintainer on
  3 December 2026 over Radix UI) for menus, dialogs, popovers, tabs and tooltips: behaviour and accessibility from the library,
  no styling.
- **Our own design tokens and CSS** on top: colour, spacing, radius, type scale and motion are
  defined once in `packages/ui` as CSS custom properties; components use tokens only.
- **A small state library (Zustand)** in place of the single store, with state split by feature.
  Session state stays in the engine; the window holds only view state and what it is drawing.
- **The look is "calm instrument":** dark first with an equal light theme, a neutral surface, one
  accent colour, and colour reserved for channels and decoded data, so the waveform is the picture
  and the chrome steps back.
- **Design before code:** the main screens are drawn as mockups and approved before the renderer
  is rebuilt. Tested pure logic of the old window (view arithmetic, lanes, the capture plan,
  waveform drawing) is carried over; components and styling are new.

Options considered: own components only, as before (no outside churn, but menus and focus are
ours to get right); Tailwind with shadcn/ui (fast to a polished look that resembles many other
tools); a full component library such as Mantine or MUI (most ready-made parts, least control,
heaviest dependency).

## Consequences
- New npm dependencies (the primitives, Zustand), each added with its reason when the window is
  carried over.
- The requirements that do not depend on the look stay as they are: the performance budgets,
  accessibility and the Electron security baseline ([development/ui.md](../development/ui.md)).
- Until the mockups are approved and the renderer rebuilt, the repository has no window; Logica
  is used through the command line and MCP.
