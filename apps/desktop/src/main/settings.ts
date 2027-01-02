// The app's settings (docs/development/ui.md: the settings): a JSON file in the data folder, read once and
// written on every change. Unknown or broken values fall back to the defaults.
import { existsSync, mkdirSync, readdirSync, readFileSync, rmSync, statSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';

export interface Settings {
  theme: 'system' | 'light' | 'dark';
  /** Serve MCP for agents (docs/user/mcp.md). */
  mcp: boolean;
  /** Show the minimap, the whole capture in a strip above the waveform. */
  minimap: boolean;
  /**
   * What a capture started in the window does with the capture in front: `tab` leaves it and
   * opens a new tab, `replace` closes it when it came from an analyser and was never saved.
   */
  newCapture: 'tab' | 'replace';
  /** Hide explanations of detections and problems. */
  expert: boolean;
  /** The engine's chunk cache, in MB (docs/architecture.md). Takes effect at the next start. */
  memoryMb: number;
  /** Check GitHub Releases for new versions of Logica (Windows and Linux) and of the DLA's firmware. */
  updates: boolean;
  /** Recently opened files, newest first. */
  recent: string[];
}

export const DEFAULTS: Settings = { theme: 'system', mcp: true, minimap: true, newCapture: 'tab', expert: false, memoryMb: 512, updates: true, recent: [] };

const MAX_RECENT = 10;

export function load(path: string): Settings {
  try {
    const raw = JSON.parse(readFileSync(path, 'utf8')) as Partial<Settings>;
    return sanitize({ ...DEFAULTS, ...raw });
  } catch {
    return { ...DEFAULTS };
  }
}

export function sanitize(s: Settings): Settings {
  return {
    theme: ['system', 'light', 'dark'].includes(s.theme) ? s.theme : DEFAULTS.theme,
    mcp: typeof s.mcp === 'boolean' ? s.mcp : DEFAULTS.mcp,
    minimap: typeof s.minimap === 'boolean' ? s.minimap : DEFAULTS.minimap,
    newCapture: s.newCapture === 'replace' ? 'replace' : DEFAULTS.newCapture,
    expert: typeof s.expert === 'boolean' ? s.expert : DEFAULTS.expert,
    memoryMb: Number.isFinite(s.memoryMb) ? Math.min(65536, Math.max(64, Math.round(s.memoryMb))) : DEFAULTS.memoryMb,
    updates: typeof s.updates === 'boolean' ? s.updates : DEFAULTS.updates,
    recent: Array.isArray(s.recent) ? s.recent.filter((r) => typeof r === 'string').slice(0, MAX_RECENT) : [],
  };
}

export function save(path: string, s: Settings): void {
  mkdirSync(dirname(path), { recursive: true });
  writeFileSync(path, JSON.stringify(s, null, 2));
}

/** The recent list with `file` first. */
export function withRecent(s: Settings, file: string): Settings {
  return { ...s, recent: [file, ...s.recent.filter((r) => r !== file)].slice(0, MAX_RECENT) };
}

/** The note the engine leaves beside a capture it kept, until the app has listed it under Recent. */
const UNLISTED = '.unlisted';

/** The captures in `dir` that are kept and not listed yet, oldest first. */
export function unlistedKept(dir: string): string[] {
  let names: string[];
  try {
    names = readdirSync(dir);
  } catch {
    return [];
  }
  return names
    .filter((n) => n.endsWith(UNLISTED))
    .map((n) => join(dir, n.slice(0, -UNLISTED.length)))
    .filter((f) => existsSync(f))
    .sort((a, b) => statSync(a).mtimeMs - statSync(b).mtimeMs);
}

export function markListed(files: string[]): void {
  for (const f of files) rmSync(f + UNLISTED, { force: true });
}

/** Capture files among command-line arguments (file associations, `logica open`). */
export function filesIn(argv: string[]): string[] {
  return argv.filter((a) => /\.(lacap|demo|sr|vcd)$/i.test(a) && !a.startsWith('-'));
}
