// Setting a marker by hand (docs/development/ui.md): where it goes and what it is called until
// the person names it.
import { inspect, run, type CaptureInfo, type ViewState } from '../store.ts';
import { nextMarkerLabel } from '../markerlabel.ts';

/**
 * Sets a marker where the person points: over the selection when there is one, at cursor A
 * otherwise, and in the middle of the view when there is neither.
 */
export async function addMarker(capture: CaptureInfo, view: ViewState): Promise<void> {
  const [from, to] = view.selection ?? [null, null];
  const at = from ?? view.cursorA ?? Math.round((view.from + view.to) / 2);
  const r = await run('marker.add', {
    capture: capture.id,
    at,
    label: nextMarkerLabel(capture.markers.map((m) => m.label)),
    ...(to !== null && to > at ? { end: to } : {}),
  });
  if (r) inspect({ kind: 'marker', id: r.marker.id });
}
