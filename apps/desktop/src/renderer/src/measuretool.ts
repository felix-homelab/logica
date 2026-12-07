// The measuring tool's arithmetic (docs/development/ui.md: "Measure a stretch"), free of the DOM
// so it is tested in plain Node. While the tool is on, the pointer reaches for the nearest edge
// of the channel it is over; two clicks place cursor A and B and select the stretch between them.
import { snap, type Range } from './viewmath.ts';

/** How far the measuring pointer reaches for an edge, in pixels to either side. */
export const SNAP_PX = 12;
/**
 * Most edges read from the engine around the pointer. Where more than these lie within reach,
 * no single edge can be pointed at, and the pointer stays where it is.
 */
export const SNAP_EDGES = 2000;
/** The engine is asked for the edges this many times further than the reach, so a small move needs no new read. */
export const SNAP_AHEAD = 4;

/** The samples within `px` pixels of `sample`, inside the capture; `to` is exclusive. */
export function reach(sample: number, view: Range, width: number, count: number, px = SNAP_PX): Range {
  const d = (px / Math.max(1, width)) * (view.to - view.from);
  const from = Math.max(0, Math.floor(sample - d));
  return { from, to: Math.max(from, Math.min(count, Math.ceil(sample + d) + 1)) };
}

/**
 * How many edges the level-of-detail buckets hold in `[from, to)`: the sum over every bucket
 * that overlaps it, so never fewer than there are. `counts[i]` covers `bucket` samples from
 * `dataFrom + i × bucket`.
 */
export function edgesWithin(counts: readonly number[], dataFrom: number, bucket: number, from: number, to: number): number {
  if (!(bucket > 0) || to <= from) return 0;
  const first = Math.max(0, Math.floor((from - dataFrom) / bucket));
  const last = Math.min(counts.length - 1, Math.floor((to - 1 - dataFrom) / bucket));
  let n = 0;
  for (let i = first; i <= last; i++) n += counts[i] ?? 0;
  return n;
}

/** What is known of a channel's edges: those drawn one by one, or the buckets' counts. */
export interface Drawn {
  from: number;
  to: number;
  bucket: number;
  edges?: readonly number[] | null;
  counts?: readonly number[] | null;
}

/** Edges read from the engine for one channel, complete in `[from, to)`. */
export interface Fetched extends Range {
  channel: number;
  edges: readonly number[];
}

export type Snap =
  /** Where the pointer is taken to be: on an edge (`snapped`), or where it is. */
  | { sample: number; snapped: boolean }
  /** The edges in `[from, to)` have to be read from the engine first. */
  | { needs: Range };

/**
 * Where a pointer at `raw` on `channel` snaps to. With the edges drawn one by one it is answered
 * from them; with buckets, from the edges read from the engine before (`fetched`), or it says
 * which to read. It never asks for a stretch with more than SNAP_EDGES edges.
 */
export function snapTo(raw: number, channel: number, drawn: Drawn | null, fetched: Fetched | null, view: Range, width: number, count: number): Snap {
  const here = { sample: Math.min(count, Math.max(0, Math.round(raw))), snapped: false };
  const on = (edges: readonly number[]): Snap => {
    const s = snap(raw, edges, view, width, SNAP_PX);
    // `snap` gives the pointer's own sample when nothing is near: an edge exactly there counts as one
    return s === here.sample && !edges.includes(s) ? here : { sample: s, snapped: true };
  };
  if (!drawn) return here;
  if (drawn.edges && raw >= drawn.from && raw <= drawn.to) return on(drawn.edges);
  const near = reach(raw, view, width, count);
  if (fetched && fetched.channel === channel && fetched.from <= near.from && fetched.to >= near.to) return on(fetched.edges);
  if (!drawn.counts) return here;
  const inside = edgesWithin(drawn.counts, drawn.from, drawn.bucket, near.from, near.to);
  if (inside === 0 || inside > SNAP_EDGES) return here;
  const ahead = reach(raw, view, width, count, SNAP_PX * SNAP_AHEAD);
  return { needs: edgesWithin(drawn.counts, drawn.from, drawn.bucket, ahead.from, ahead.to) <= SNAP_EDGES ? ahead : near };
}

export interface Placed {
  cursorA: number;
  cursorB: number | null;
  selection: [number, number] | null;
}

/**
 * What a click of the tool sets. The first places cursor A and takes away an older B and
 * selection; the second places B and selects the stretch between them, earlier end first
 * (nothing is selected when both are on one sample).
 */
export function place(start: number | null, sample: number): Placed {
  if (start === null) return { cursorA: sample, cursorB: null, selection: null };
  return { cursorA: start, cursorB: sample, selection: start === sample ? null : [Math.min(start, sample), Math.max(start, sample)] };
}
