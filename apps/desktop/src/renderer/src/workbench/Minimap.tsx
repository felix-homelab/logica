// The minimap above the waveform (docs/development/ui.md): the whole capture in one strip, how
// busy it is where, and the view as a window in it that is dragged, clicked or moved with keys.
import type { KeyboardEvent, PointerEvent } from 'react';
import { useEffect, useMemo, useRef, useState } from 'react';
import { CommandError } from '@logica/api';
import { bridge, client } from '../bridge.ts';
import { time } from '../format.ts';
import { activity, dragTo, grab, rangeForKey, windowAt } from '../minimap.ts';
import type { CaptureInfo, ViewState } from '../store.ts';

// The strip is always there, also before a live capture has its first data: its width is
// measured once, when it appears.
const HEIGHT = 28;
/** How often a running capture's overview is asked for again, in milliseconds. */
const LIVE_MS = 500;

export function Minimap({
  capture,
  view,
  onView,
  changes,
  theme,
}: {
  capture: CaptureInfo;
  view: ViewState;
  onView: (v: ViewState) => void;
  /** Counts what changes the traces (the waveform watches the same). */
  changes: number;
  /** Counts theme changes: the canvas takes its colours from the tokens. */
  theme: number;
}) {
  const box = useRef<HTMLDivElement>(null);
  const canvas = useRef<HTMLCanvasElement>(null);
  const [width, setWidth] = useState(0);
  const [busy, setBusy] = useState<number[]>([]);
  const [tick, setTick] = useState(0);
  const drag = useRef<{ held: number; span: number } | null>(null);
  const count = capture.sampleCount;
  const rate = capture.sampleRateHz;
  const capturing = capture.state === 'capturing';

  useEffect(() => {
    const el = box.current;
    if (!el) return;
    const ro = new ResizeObserver(() => setWidth(Math.floor(el.clientWidth)));
    ro.observe(el);
    return () => ro.disconnect();
  }, []);

  // a running capture grows all the time: its overview is asked for at a steady pace instead
  useEffect(() => {
    if (!capturing) return;
    const t = window.setInterval(() => setTick((n) => n + 1), LIVE_MS);
    return () => window.clearInterval(t);
  }, [capturing]);

  const countRef = useRef(count);
  countRef.current = count;
  const when = capturing ? `live:${tick}` : `${count}:${changes}`;
  useEffect(() => {
    const to = countRef.current;
    if (to <= 0 || width <= 0) {
      setBusy([]);
      return;
    }
    let stale = false;
    client
      .run('waveform.get', { capture: capture.id, from: 0, to, buckets: Math.min(8192, width), decoders: false })
      .then((w) => {
        if (!stale) setBusy(activity(w.traces, w.from, w.to, w.bucket, width));
      })
      .catch((e: unknown) => bridge().log('warn', `the minimap's waveform.get failed: ${e instanceof CommandError ? e.message : String(e)}`));
    return () => {
      stale = true;
    };
  }, [capture.id, width, when]);

  const win = useMemo(() => windowAt(view, count, width), [view, count, width]);

  useEffect(() => {
    const c = canvas.current;
    if (!c || width <= 0) return;
    const dpr = window.devicePixelRatio || 1;
    if (c.width !== Math.round(width * dpr) || c.height !== Math.round(HEIGHT * dpr)) {
      c.width = Math.round(width * dpr);
      c.height = Math.round(HEIGHT * dpr);
    }
    const g = c.getContext('2d');
    if (!g) return;
    g.setTransform(dpr, 0, 0, dpr, 0, 0);
    const s = getComputedStyle(document.documentElement);
    const v = (n: string) => s.getPropertyValue(n).trim();
    // the strip is part of the time scale above the rows: the same surface, a hairline under it
    g.fillStyle = v('--bg-1');
    g.fillRect(0, 0, width, HEIGHT);
    g.fillStyle = v('--line');
    g.fillRect(0, HEIGHT - 1, width, 1);
    if (count <= 0) return;
    // the view: a soft rounded window, like a selection in the waveform
    const top = 4;
    const tall = HEIGHT - 1 - 2 * top;
    g.fillStyle = v('--accent-soft');
    g.beginPath();
    g.roundRect(Math.round(win.x), top, Math.max(2, Math.round(win.w)), tall, 4);
    g.fill();
    // how busy: a bar per column from the middle, in the accent where it is in view
    const mid = top + tall / 2;
    const quiet = v('--text-3');
    const seen = v('--accent');
    busy.forEach((b, i) => {
      if (b <= 0) return;
      const h = Math.max(1, b * (tall - 4));
      g.fillStyle = i >= win.x && i < win.x + win.w ? seen : quiet;
      g.fillRect(i, mid - h / 2, 1, h);
    });
    const x = (sample: number) => Math.min(width - 1, Math.round((sample / count) * width));
    // the trigger and the markers, in the colours they have in the waveform
    if (capture.trigger !== null && capture.trigger !== undefined) {
      g.fillStyle = v('--warn');
      g.fillRect(x(capture.trigger), 1, 1, HEIGHT - 3);
    }
    g.fillStyle = v('--text-2');
    for (const m of capture.markers) g.fillRect(x(m.at), 1, 2, 4);
    g.strokeStyle = seen;
    g.lineWidth = 1;
    g.beginPath();
    g.roundRect(Math.round(win.x) + 0.5, top + 0.5, Math.max(2, Math.round(win.w)) - 1, tall - 1, 4);
    g.stroke();
  }, [busy, win, width, count, capture.trigger, capture.markers, theme]);

  const at = (e: { clientX: number; currentTarget: HTMLElement }) => e.clientX - e.currentTarget.getBoundingClientRect().left;
  const onPointerDown = (e: PointerEvent<HTMLDivElement>) => {
    if (e.button !== 0 || count <= 0) return;
    e.currentTarget.setPointerCapture(e.pointerId);
    const span = view.to - view.from;
    const held = grab(at(e), view, count, width);
    drag.current = { held, span };
    onView({ ...view, ...dragTo(at(e), held, span, count, width) });
  };
  const onPointerMove = (e: PointerEvent<HTMLDivElement>) => {
    const d = drag.current;
    if (d) onView({ ...view, ...dragTo(at(e), d.held, d.span, count, width) });
  };
  const onKeyDown = (e: KeyboardEvent<HTMLDivElement>) => {
    if (e.ctrlKey || e.metaKey || e.altKey || count <= 0) return;
    const next = rangeForKey(e.key, e.shiftKey, view, count);
    if (!next) return;
    e.preventDefault();
    onView({ ...view, ...next });
  };
  const seconds = (sample: number) => (rate > 0 ? time(sample / rate) : `sample ${sample.toLocaleString('en-US')}`);
  return (
    <div
      ref={box}
      className="minimap"
      role="slider"
      tabIndex={0}
      aria-label="Position in the capture"
      aria-orientation="horizontal"
      aria-valuemin={0}
      aria-valuemax={100}
      aria-valuenow={count > 0 ? Math.round(((view.from + view.to) / 2 / count) * 100) : 0}
      aria-valuetext={count > 0 ? `${seconds(view.from)} to ${seconds(view.to)} of ${seconds(count)}` : 'Nothing recorded yet'}
      title="The whole capture. Drag the window or click to move the view; double click to show everything."
      onPointerDown={onPointerDown}
      onPointerMove={onPointerMove}
      onPointerUp={() => (drag.current = null)}
      onPointerCancel={() => (drag.current = null)}
      onDoubleClick={() => count > 0 && onView({ ...view, from: 0, to: count })}
      onKeyDown={onKeyDown}
    >
      <canvas ref={canvas} style={{ width, height: HEIGHT }} aria-hidden="true" />
    </div>
  );
}
