// Spike S7's smoke test: starts the packaged app (npm run package:dir first), waits until the
// window has its first answer from the engine, and reports the cold start. Fails when the app
// does not get there, or when the median of three cold starts is over the budget (1.5 s, the roadmap;
// LOGICA_COLD_START_LIMIT_MS overrides it for slow machines).
// It also checks that the packaged app says which firmware package it carries, with a made-up one
// and without one (apps/desktop/firmware/README.md).
// With --dev it starts the built app with the Electron from node_modules instead.
import { spawn } from 'node:child_process';
import { existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const app = join(dirname(fileURLToPath(import.meta.url)), '..');
const dev = process.argv.includes('--dev');
const limit = Number(process.env.LOGICA_COLD_START_LIMIT_MS ?? 1500);

function command() {
  if (dev) {
    const electron = createRequire(import.meta.url)('electron');
    return [electron, [app]];
  }
  const packaged = {
    linux: join(app, 'dist', 'linux-unpacked', 'logica-app'),
    win32: join(app, 'dist', 'win-unpacked', 'Logica.exe'),
    // electron-builder names the folder by target arch on Apple Silicon
    darwin: join(app, 'dist', process.arch === 'arm64' ? 'mac-arm64' : 'mac', 'Logica.app', 'Contents', 'MacOS', 'Logica'),
  }[process.platform];
  if (!packaged || !existsSync(packaged)) {
    console.error(`No packaged app at ${packaged}; run npm run package:dir first (or use --dev).`);
    process.exit(1);
  }
  return [packaged, []];
}

/** What the app's log said about its firmware package at the last start. */
let firmware;

/** The firmware package the packaged app carries is the one it was built with; without one a made-up file is found. */
async function checkFirmware() {
  const packed = join(app, 'firmware');
  const built = existsSync(packed) ? readdirSync(packed).filter((n) => /^logica-dla32-.*\.fw$/.test(n)) : [];
  const expect = (words) => {
    if (!firmware?.includes(words)) throw new Error(`The packaged app should say "${words}" about its firmware package, and says: ${firmware}`);
    console.log(`Firmware package: ${firmware}`);
  };
  if (built.length > 0) {
    expect(`Logica ${/^logica-dla32-(.*)\.fw$/.exec(built[0])[1]} for the FNIRSI DLA-32 Plus`);
    return;
  }
  expect('none, this build carries no firmware package');
  const [exe] = command();
  const dir = join(dirname(exe), ...(process.platform === 'darwin' ? ['..', 'Resources'] : ['resources']), 'firmware');
  try {
    mkdirSync(dir, { recursive: true });
    writeFileSync(join(dir, 'logica-dla32-9.8.7.fw'), 'made up by the smoke test, not firmware');
    await once();
    expect('Logica 9.8.7 for the FNIRSI DLA-32 Plus');
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}

function once() {
  const [exe, args] = command();
  // Chromium's own sandbox needs a set-up helper on Linux that CI runners lack; the window's
  // JavaScript sandbox (sandbox: true) is unaffected
  const extra = process.platform === 'linux' && process.env.LOGICA_SMOKE_NO_SANDBOX === '1' ? ['--no-sandbox'] : [];
  // the packaged app starts without looking for a USB analyser that is plugged into the machine
  const dataDir = mkdtempSync(join(tmpdir(), 'logica-smoke-'));
  const env = { ...process.env, LOGICA_USB: '0', LOGICA_SMOKE: '1', LOGICA_DATA_DIR: dataDir };
  return new Promise((resolve, reject) => {
    const spawned = performance.now();
    const child = spawn(exe, [...args, ...extra], { env, stdio: ['ignore', 'pipe', 'pipe'] });
    let out = '';
    // measured from outside: from starting the executable to the window's first engine answer
    // (the app's own figure starts later, when Node starts inside it)
    let seen;
    child.stdout.on('data', (d) => {
      out += d;
      if (seen === undefined && /logica: cold start/.test(out)) {
        seen = performance.now() - spawned;
      }
    });
    child.stderr.on('data', (d) => (out += d));
    const timer = setTimeout(() => {
      child.kill();
      reject(new Error(`The app did not report a cold start within 30 s:\n${out}`));
    }, 30_000);
    child.on('exit', (code) => {
      clearTimeout(timer);
      if (code !== 0 || seen === undefined) {
        reject(new Error(`The app ended with code ${code} before its window reached the engine:\n${out}`));
      } else {
        firmware = /Firmware package: (.*)/.exec(readFileSync(join(dataDir, 'logs', 'logica.log'), 'utf8'))?.[1];
        resolve(Math.round(seen));
      }
    });
  });
}

try {
  const times = [];
  for (let i = 0; i < 3; i++) {
    times.push(await once());
  }
  const median = [...times].sort((a, b) => a - b)[1];
  console.log(`Cold starts: ${times.join(', ')} ms; median ${median} ms (budget ${limit} ms).`);
  if (median > limit) {
    console.error('The median cold start is over the budget.');
    process.exit(1);
  }
  if (!dev) await checkFirmware();
} catch (e) {
  console.error(e.message);
  process.exit(1);
}
