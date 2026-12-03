# Mockups of the new window

Static pictures of the "calm instrument" design for approval, before any renderer code is
written (`docs/development/ui.md`, ADR 0013). They are HTML and CSS drawn by a script, not
application code; nothing here is shipped.

| Page | What it shows |
|---|---|
| `1-workbench.html` | The default view: the waveform takes the window. There is no label column: each trace carries a small coloured tag and has dotted lines for high and low; channels are separate blocks, a decoder's channels form a group with its decoded data inside, and a time scale with grid lines runs through all rows. The bottom panel is closed to one line |
| `2-workbench-panels.html` | The same with the inspector and the decoded table opened |
| `3-device-panel.html` | The device panel for the DLA-32 Plus: mode, rate, duration, threshold, channels, the trigger steps and position, the outputs as one line until set up |
| `4-start.html` | The start screen: capture, open, try without hardware, recent captures, analysers, connecting an agent |
| `5-analysis.html` | Measurements with statistics and timing between markers, and the I²C transaction table with the reason for a marked row under it |
| `6-activity.html` | The activity feed with undo and "Stop agent actions" |
| `logos.html` | The logo of `assets/logo/` at icon sizes and on a light surface |

Panels are closed until they are needed: the rail on the left opens the device panel, search,
measurements and activity, and selecting something shows its details next to it. The first round
showed everything at once and the second hid too much behind a floating card; the signal rows
were then chosen from three variants (tags on the traces, with a clear time scale), and got
level lines, taller channels and decoder groups after that. The pictures are approved as the
starting point; the window itself (`apps/desktop`) is now where the design moves on.

Open a page in a browser; add `?theme=light` for the light theme. `render.ps1` writes PNGs of
every page in both themes to `shots/` with headless Chrome (Windows).

`mock.css` starts with the design tokens for both themes; the approved ones live in
`packages/ui/src/tokens.css`, and the two are kept the same.

The values on screen are invented for the picture. The device panel only shows settings the
driver has today (buffer and stream, the fixed rate list, a threshold in 0.01 V steps, trigger
steps with a position, four PWM outputs).
