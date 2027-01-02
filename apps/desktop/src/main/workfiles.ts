// The engine's folder of working captures (docs/architecture.md, "Quitting").
import { readdirSync, rmSync } from 'node:fs';
import { join } from 'node:path';

const SEGMENT = /^(c\d+\.lacap)\.\d+$/;

/**
 * Removes what ring captures of earlier runs left in `dir`: their segments, `c1.lacap.1` and on,
 * and the file they belong to. Only such a family: a `c1.lacap` alone stays, and so does every
 * other name. Call it only as the one app that uses the folder, before its engine starts.
 * Returns the names removed.
 */
export function clearRingLeftovers(dir: string): string[] {
  let names: string[];
  try {
    names = readdirSync(dir);
  } catch {
    return [];
  }
  const bases = new Set(names.flatMap((n) => SEGMENT.exec(n)?.[1] ?? []));
  const leftovers = names.filter((n) => bases.has(n) || SEGMENT.test(n));
  for (const n of leftovers) {
    try {
      rmSync(join(dir, n), { force: true });
    } catch {
      // still held, or not ours to remove: the next start tries again
    }
  }
  return leftovers;
}
