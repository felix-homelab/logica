// What main and the window both need of the DLA firmware releases; no Node here.
const VERSION = /^(0|[1-9]\d{0,5})\.(0|[1-9]\d{0,5})\.(0|[1-9]\d{0,5})$/;

export const isVersion = (v: unknown): v is string => typeof v === 'string' && VERSION.test(v);

/** Below zero when `a` is the lower version. A suffix such as `-rc.1` is not looked at. */
export function compare(a: string, b: string): number {
  const [x, y] = [a, b].map((v) => v.split('-')[0]!.split('.').map(Number)) as [number[], number[]];
  return x[0]! - y[0]! || x[1]! - y[1]! || x[2]! - y[2]!;
}

/** What the window is told. Nothing in it says where a file is. */
export interface FirmwareNews {
  firmware: {
    version: string;
    /** The release's page on GitHub. */
    page: string;
    /** Its changelog section, shown as text. */
    news: string;
    /** `tooOld`: this Logica cannot read the package; `needsLogica` or later can. */
    models: { model: string; needsLogica: string; tooOld: boolean }[];
  } | null;
  /** This Logica's version. */
  logica: string;
  /** A newer Logica that does not install itself here (macOS, Linux without an AppImage), or null. */
  newer: { version: string; page: string } | null;
  /** Why the last check the person asked for, or the last release found, could not be used. */
  problem: string | null;
  /** When GitHub was last asked, in milliseconds since 1970; null when never or switched off. */
  checkedAt: number | null;
}

/** What the window writes as the path of a `firmware.*` command, with the file's name, to mean a downloaded package. */
export const DOWNLOADED = 'logica:downloaded-firmware/';

/** A download for the window: what to give the dialog, or the sentence that says why there is none. */
export type Download = { path: string; version: string } | { problem: string };
