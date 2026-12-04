// The sizes of the panels a person can drag (pure, tested): the side panel and the inspector by
// their width, the decoded data by its height. A size stays within what the panel needs to be
// usable and what leaves the waveform room, whatever was stored or dragged.

export type Panel = 'side' | 'inspector' | 'bottom';

export interface Limits {
  min: number;
  max: number;
  /** The size it starts with, and goes back to on a double click. */
  initial: number;
  /** At most this share of the room (the window's width, or the capture view's height). */
  share: number;
}

export const LIMITS: Record<Panel, Limits> = {
  side: { min: 260, max: 560, initial: 320, share: 0.45 },
  inspector: { min: 260, max: 560, initial: 300, share: 0.45 },
  bottom: { min: 120, max: 720, initial: 240, share: 0.7 },
};

export type Sizes = Record<Panel, number>;

export const INITIAL: Sizes = { side: LIMITS.side.initial, inspector: LIMITS.inspector.initial, bottom: LIMITS.bottom.initial };

/** The largest a panel may be in `room` pixels: never below its smallest. */
export function mostFor(panel: Panel, room: number): number {
  const l = LIMITS[panel];
  return Math.max(l.min, Math.min(l.max, Math.floor(room * l.share)));
}

/** A size brought within the panel's limits for `room` pixels; a size that is no number becomes the initial one. */
export function fit(panel: Panel, size: number, room: number): number {
  const l = LIMITS[panel];
  if (!Number.isFinite(size)) return Math.min(l.initial, mostFor(panel, room));
  return Math.round(Math.max(l.min, Math.min(mostFor(panel, room), size)));
}

/** Sizes as stored (any JSON), with what is missing or wrong replaced by the initial sizes. */
export function restore(stored: string | null): Sizes {
  let raw: unknown = null;
  try {
    raw = stored ? JSON.parse(stored) : null;
  } catch {
    raw = null;
  }
  const o = (raw && typeof raw === 'object' ? raw : {}) as Record<string, unknown>;
  const out = { ...INITIAL };
  for (const panel of Object.keys(INITIAL) as Panel[]) {
    const v = o[panel];
    if (typeof v === 'number' && Number.isFinite(v)) out[panel] = Math.round(Math.max(LIMITS[panel].min, Math.min(LIMITS[panel].max, v)));
  }
  return out;
}

/** How far one press of an arrow key moves an edge, and with Shift. */
export const STEP = 16;
export const BIG_STEP = 64;

/**
 * The size after a key on a panel's edge: the arrows move it (`grow` is the arrow that makes this
 * panel larger), Home and End go to the smallest and largest, Enter to the initial size. Null for
 * any other key.
 */
export function sizeForKey(panel: Panel, size: number, room: number, key: string, shift: boolean, grow: string, shrink: string): number | null {
  const by = shift ? BIG_STEP : STEP;
  if (key === grow) return fit(panel, size + by, room);
  if (key === shrink) return fit(panel, size - by, room);
  if (key === 'Home') return LIMITS[panel].min;
  if (key === 'End') return mostFor(panel, room);
  if (key === 'Enter') return fit(panel, LIMITS[panel].initial, room);
  return null;
}
