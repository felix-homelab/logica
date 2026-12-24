// The firmware package that comes with the app (ADR 0019). Main finds it and tells the window only
// its model and version. The window asks for it by BUNDLED, and the engine process puts the path
// in its place, so the window never learns where it is.
import { readdirSync } from 'node:fs';
import { join } from 'node:path';

/** What the window writes as the path of a `firmware.*` command to mean the app's own package. */
export const BUNDLED = 'logica:bundled-firmware';

export interface BundledFirmware {
  /** The model it is for, as the drivers name it. */
  model: string;
  version: string;
}

/** The package in `dir`, or why there is none. Its name says what it is; the driver reads and checks it. */
export function findBundled(dir: string): { path: string; firmware: BundledFirmware } | { none: string } {
  let names: string[];
  try {
    names = readdirSync(dir).filter((n) => n.endsWith('.fw'));
  } catch {
    names = [];
  }
  const [name] = names;
  if (name === undefined) return { none: 'this build carries no firmware package' };
  if (names.length > 1) return { none: `there is more than one firmware package (${names.sort().join(', ')}), and none is guessed` };
  const version = /^logica-dla32-(\d+\.\d+\.\d+)\.fw$/.exec(name)?.[1];
  if (!version) return { none: `${name} is not named like a firmware package (logica-dla32-X.Y.Z.fw)` };
  return { path: join(dir, name), firmware: { model: 'FNIRSI DLA-32 Plus', version } };
}

/** The input of `command` with the app's own package in place of BUNDLED; an error when there is none. */
export function withBundled(command: string, input: unknown, path: string | undefined): unknown {
  if (!command.startsWith('firmware.') || (input as { path?: unknown } | null)?.path !== BUNDLED) return input;
  if (!path) throw new Error('This build of Logica comes without firmware of its own. Choose a firmware file.');
  return { ...(input as object), path };
}
