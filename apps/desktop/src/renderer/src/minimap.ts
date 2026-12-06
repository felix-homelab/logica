// The minimap's arithmetic (docs/development/ui.md): how busy each column of the whole capture
// is, where the view's window sits in it, and where a drag or a key moves the view. In samples,
// free of the DOM, so it is tested in plain Node.
import { clampRange, pan, type Range } from './viewmath.ts';

/** What the engine says about one channel over a range: every edge, or transitions per bucket. */
export interface Trace {
  edges?: number[] | null;
  counts?: number[] | null;
}

/**
 * How busy each of `columns` columns is, 0 to 1, over the samples `from` to `to`: the transitions
 * of all traces, on a logarithmic scale so that a quiet bus next to a fast clock still shows.
 */
export function activity(traces: readonly Trace[], from: number, to: number, bucket: number, columns: number): number[] {
  const n = Math.max(0, Math.floor(columns));
  const out = new Array<number>(n).fill(0);
  const span = to - from;
  if (n === 0 || span <= 0) return out;
  const column = (sample: number) => Math.max(0, Math.min(n - 1, Math.floor(((sample - from) / span) * n)));
  for (const t of traces) {
    if (t.edges) for (const e of t.edges) out[column(e)]! += 1;
    else if (t.counts) t.counts.forEach((c, i) => (out[column(from + i * bucket)]! += c));
  }
  const most = Math.max(...out);
  if (most <= 0) return out;
  const scale = Math.log1p(most);
  return out.map((v) => Math.log1p(v) / scale);
}

/** Narrowest the view's window is drawn, in pixels: it stays easy to see and to take hold of. */
export const LEAST = 8;

/** Where the view's window sits in a minimap `width` pixels wide over `count` samples. */
export function windowAt(view: Range, count: number, width: number): { x: number; w: number } {
  if (count <= 0 || width <= 0) return { x: 0, w: Math.max(0, width) };
  const w = Math.min(width, Math.max(LEAST, ((view.to - view.from) / count) * width));
  const centre = ((view.from + view.to) / 2 / count) * width;
  return { x: Math.max(0, Math.min(width - w, centre - w / 2)), w };
}

/**
 * How far into the view, in samples, the pointer holds it: where it went down inside the window,
 * or the middle when it went down outside (the view then jumps to be centred there).
 */
export function grab(x: number, view: Range, count: number, width: number): number {
  const span = view.to - view.from;
  const win = windowAt(view, count, width);
  return x >= win.x && x <= win.x + win.w ? ((x - win.x) / win.w) * span : span / 2;
}

/** The view of `span` samples with the pointer at `x` holding it `held` samples from its start. */
export function dragTo(x: number, held: number, span: number, count: number, width: number): Range {
  const at = width > 0 ? (x / width) * count : 0;
  return clampRange({ from: at - held, to: at - held + span }, count);
}

/** Where a key moves the view when the minimap has the focus; null for other keys. */
export function rangeForKey(key: string, shift: boolean, view: Range, count: number): Range | null {
  const span = view.to - view.from;
  switch (key) {
    case 'ArrowLeft':
    case 'ArrowUp':
      return pan(view, shift ? -0.5 : -0.1, count);
    case 'ArrowRight':
    case 'ArrowDown':
      return pan(view, shift ? 0.5 : 0.1, count);
    case 'PageUp':
      return pan(view, -1, count);
    case 'PageDown':
      return pan(view, 1, count);
    case 'Home':
      return clampRange({ from: 0, to: span }, count);
    case 'End':
      return clampRange({ from: count - span, to: count }, count);
    default:
      return null;
  }
}
