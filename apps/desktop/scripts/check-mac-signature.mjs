// Fails when the packaged macOS app has no valid signature over the whole bundle: macOS then says
// that a downloaded Logica is damaged (issue 434). Checks the app folder and the app inside the
// disk image, which is what people get. Run it after npm run package, before the smoke test.
// Paths of .app folders or .dmg files can be given instead of what is in dist/.
import { spawnSync } from 'node:child_process';
import { existsSync, mkdtempSync, readdirSync, rmdirSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

function run(command, args) {
  const { status, stdout, stderr, error } = spawnSync(command, args, { encoding: 'utf8' });
  if (error) throw error;
  return { ok: status === 0, text: `${stdout}${stderr}`.trim() };
}

/** Whether the signature of the app at `path` is valid; says why not. */
function signed(path, label = path) {
  const { ok, text } = run('codesign', ['--verify', '--deep', '--strict', '--verbose=2', path]);
  console[ok ? 'log' : 'error'](`${ok ? 'Signed whole' : 'NOT validly signed'}: ${label}\n${text}`);
  return ok;
}

/** The same for the app inside a disk image, mounted read-only for the check. */
function signedInside(dmg) {
  const at = mkdtempSync(join(tmpdir(), 'logica-dmg-'));
  const mounted = run('hdiutil', ['attach', '-readonly', '-nobrowse', '-noautoopen', '-mountpoint', at, dmg]);
  if (!mounted.ok) {
    rmdirSync(at);
    console.error(`Cannot open ${dmg}: ${mounted.text}`);
    return false;
  }
  try {
    return signed(join(at, 'Logica.app'), `Logica.app in ${dmg}`);
  } finally {
    // Spotlight can hold a fresh volume for a moment
    if (!run('hdiutil', ['detach', at]).ok) run('hdiutil', ['detach', '-force', at]);
    rmdirSync(at);
  }
}

function packaged() {
  const dist = join(dirname(fileURLToPath(import.meta.url)), '..', 'dist');
  const names = existsSync(dist) ? readdirSync(dist) : [];
  const apps = names.map((n) => join(dist, n, 'Logica.app')).filter((p) => existsSync(p));
  const images = names.filter((n) => n.endsWith('.dmg')).map((n) => join(dist, n));
  if (apps.length === 0 || images.length === 0) {
    console.error(`No packaged app and disk image in ${dist}; run npm run package first.`);
    process.exit(1);
  }
  return [...apps, ...images];
}

if (process.platform !== 'darwin') {
  console.error('This check needs codesign, which only macOS has.');
  process.exit(1);
}
const given = process.argv.slice(2);
const results = (given.length > 0 ? given : packaged()).map((p) => (p.endsWith('.dmg') ? signedInside(p) : signed(p)));
process.exit(results.every(Boolean) ? 0 : 1);
