// The edge of a panel that can be dragged (docs/development/ui.md): with the pointer, with the
// arrow keys when it has the focus, and back to its first size with a double click or Enter.
import type { KeyboardEvent, PointerEvent } from 'react';
import { useEffect, useRef, useState } from 'react';
import { setSize, useStore } from './store.ts';
import { fit, LIMITS, mostFor, sizeForKey, type Panel } from './panelsize.ts';

/** Which way a panel grows when its edge is dragged: its edge is on that side of it. */
type Edge = 'right' | 'left' | 'top';

const NAMES: Record<Panel, string> = { side: 'side panel', inspector: 'inspector', bottom: 'decoded data' };

/** The pixels a panel can share: the window's width, or its height for the panel at the bottom. */
function useRoom(panel: Panel): number {
  const read = () => (panel === 'bottom' ? window.innerHeight - 140 : window.innerWidth);
  const [room, setRoom] = useState(read);
  useEffect(() => {
    const on = () => setRoom(read());
    window.addEventListener('resize', on);
    return () => window.removeEventListener('resize', on);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [panel]);
  return room;
}

/** A panel's size as it is shown: what the person chose, within what the window allows now. */
export function useSize(panel: Panel): number {
  const stored = useStore((s) => s.sizes[panel]);
  return fit(panel, stored, useRoom(panel));
}

export function Splitter({ panel, edge, name }: { panel: Panel; edge: Edge; /** What the panel is called, when "side panel" is too vague. */ name?: string }) {
  const room = useRoom(panel);
  const size = useSize(panel);
  const drag = useRef<{ at: number; size: number } | null>(null);
  const vertical = edge !== 'top';
  const grow = edge === 'right' ? 'ArrowRight' : edge === 'left' ? 'ArrowLeft' : 'ArrowUp';
  const shrink = edge === 'right' ? 'ArrowLeft' : edge === 'left' ? 'ArrowRight' : 'ArrowDown';

  const onPointerDown = (e: PointerEvent<HTMLDivElement>) => {
    if (e.button !== 0) return;
    e.preventDefault();
    e.currentTarget.setPointerCapture(e.pointerId);
    drag.current = { at: vertical ? e.clientX : e.clientY, size };
  };
  const onPointerMove = (e: PointerEvent<HTMLDivElement>) => {
    const d = drag.current;
    if (!d) return;
    const moved = (vertical ? e.clientX : e.clientY) - d.at;
    setSize(panel, fit(panel, d.size + (edge === 'right' ? moved : -moved), room));
  };
  const onKeyDown = (e: KeyboardEvent<HTMLDivElement>) => {
    const next = sizeForKey(panel, size, room, e.key, e.shiftKey, grow, shrink);
    if (next === null) return;
    e.preventDefault();
    setSize(panel, next);
  };
  return (
    <div
      className="splitter"
      data-edge={edge}
      role="separator"
      tabIndex={0}
      aria-orientation={vertical ? 'vertical' : 'horizontal'}
      aria-label={`Size of the ${name ?? NAMES[panel]}`}
      aria-valuenow={size}
      aria-valuemin={LIMITS[panel].min}
      aria-valuemax={mostFor(panel, room)}
      aria-valuetext={`${size} pixels`}
      title="Drag to resize; double click for the usual size"
      onPointerDown={onPointerDown}
      onPointerMove={onPointerMove}
      onPointerUp={() => (drag.current = null)}
      onPointerCancel={() => (drag.current = null)}
      onDoubleClick={() => setSize(panel, fit(panel, LIMITS[panel].initial, room))}
      onKeyDown={onKeyDown}
    />
  );
}
