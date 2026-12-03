// Makes the app's icon files from the logo (assets/logo): build/icon.png for the installers
// and the window, and build/icon.ico for Windows, with the heavier small drawing at 16 to 32
// pixels. Run it with Electron after the logo changes and commit the result:
//
//   npm run icon -w apps/desktop
//
// Electron draws the SVGs itself, so no drawing tool has to be installed.
import { readFileSync, writeFileSync, mkdirSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { app, BrowserWindow } from 'electron';

const here = dirname(fileURLToPath(import.meta.url));
const logo = join(here, '..', '..', '..', 'assets', 'logo');
const out = join(here, '..', 'build');

// one picture pixel per screen pixel, whatever this machine's scaling
app.commandLine.appendSwitch('force-device-scale-factor', '1');
app.disableHardwareAcceleration();
// each picture has its own window; the script ends the app itself when all are drawn
app.on('window-all-closed', () => {});

/** Draws an SVG file at `size` pixels on a transparent ground. */
async function draw(file, size) {
  const svg = readFileSync(join(logo, file), 'utf8');
  const win = new BrowserWindow({ width: size, height: size, show: false, frame: false, transparent: true, useContentSize: true, webPreferences: { offscreen: true } });
  const page = `<html><body style="margin:0;background:transparent;overflow:hidden"><div style="width:${size}px;height:${size}px">${svg.replace('<svg ', '<svg width="100%" height="100%" ')}</div></body></html>`;
  await win.loadURL(`data:text/html;charset=utf-8,${encodeURIComponent(page)}`);
  await new Promise((r) => setTimeout(r, 200));
  const image = await win.webContents.capturePage({ x: 0, y: 0, width: size, height: size });
  win.destroy();
  const got = image.getSize();
  if (got.width !== size || got.height !== size) throw new Error(`${file}: drew ${got.width}×${got.height}, wanted ${size}`);
  return image;
}

/** An .ico file holding the given PNGs (each at most 256 pixels). */
function ico(pictures) {
  const header = Buffer.alloc(6 + 16 * pictures.length);
  header.writeUInt16LE(1, 2);
  header.writeUInt16LE(pictures.length, 4);
  let offset = header.length;
  pictures.forEach(({ size, png }, i) => {
    const at = 6 + 16 * i;
    header.writeUInt8(size === 256 ? 0 : size, at);
    header.writeUInt8(size === 256 ? 0 : size, at + 1);
    header.writeUInt16LE(1, at + 4);
    header.writeUInt16LE(32, at + 6);
    header.writeUInt32LE(png.length, at + 8);
    header.writeUInt32LE(offset, at + 12);
    offset += png.length;
  });
  return Buffer.concat([header, ...pictures.map((p) => p.png)]);
}

app.whenReady().then(async () => {
  mkdirSync(out, { recursive: true });
  const large = await draw('logica-icon.svg', 1024);
  const small = await draw('logica-icon-small.svg', 256);
  writeFileSync(join(out, 'icon.png'), large.toPNG());
  const at = (image, size) => ({ size, png: image.resize({ width: size, height: size, quality: 'best' }).toPNG() });
  writeFileSync(join(out, 'icon.ico'), ico([...[16, 24, 32].map((s) => at(small, s)), ...[48, 64, 128, 256].map((s) => at(large, s))]));
  console.log(`Wrote icon.png and icon.ico to ${out}`);
  app.quit();
}).catch((e) => {
  console.error(e);
  app.exit(1);
});
