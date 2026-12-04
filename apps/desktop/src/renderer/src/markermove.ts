// Where a marker lands when its flag is dragged along the time scale (docs/development/ui.md).
// In samples, free of the DOM, so it is tested in plain Node.
import type { Range } from './viewmath.ts';

export interface Place {
  at: number;
  /** The end of a marker over a stretch; null for one at a single place. */
  end: number | null;
}

/**
 * A marker dragged by `dx` pixels in a view `width` pixels wide. A stretch keeps its length; the
 * marker stays inside the capture's `count` samples.
 */
export function moved(m: Place, dx: number, view: Range, width: number, count: number): Place {
  if (width <= 0 || count <= 0) return m;
  const length = m.end === null ? 0 : m.end - m.at;
  const last = Math.max(0, (m.end === null ? count - 1 : count) - length);
  const at = Math.max(0, Math.min(last, Math.round(m.at + (dx / width) * (view.to - view.from))));
  return { at, end: m.end === null ? null : at + length };
}
