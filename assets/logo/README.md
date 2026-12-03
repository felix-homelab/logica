# Logo

One signal trace that falls, runs low and carries one pulse; the fall and the low level draw the
letter L. Chosen by the maintainer from three drafts on 3 December 2026.

| File | What it is |
|---|---|
| `logica-icon.svg` | The app icon, for 48 pixels and larger |
| `logica-icon-small.svg` | The app icon for 16 to 32 pixels: a heavier line and wider gaps, so the pulse stays open |
| `logica-mark.svg` | The mark alone in one colour (`currentColor`), for use inside the window and in documents |
| `logica-wordmark.svg` | Mark and name side by side |

The trace is the accent colour of the window, `#4cc2a8`, on the panel surface `#15181d`
(`packages/ui/src/tokens.css`). The wordmark uses a system font for now; before the first release
its letters are converted to outlines so it looks the same everywhere.

The app's icon files, `apps/desktop/build/icon.png` and `icon.ico`, are made from the two icons
with `npm run icon -w apps/desktop` and committed; run it again after changing a logo file. The
`.ico` uses the small drawing at 16 to 32 pixels. macOS gets its `.icns` from the PNG when the
installer is built.
