// The waveform (docs/development/ui.md): a time scale whose divisions run through every row as
// grid lines, and under it the blocks of blocks.ts. There is no label column: each trace carries
// a tag, every signal has its high and low lines, and a decoder's channels form a group with what
// it read inside. The canvas draws at once from the data it has, mapped to the current view, and
// asks the engine for the new range in the background, so panning never waits on it.
import type { KeyboardEvent, PointerEvent } from 'react';
import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react';
import { CommandError, type Output } from '@logica/api';
import { Button } from '@logica/ui';
import { bridge, client } from '../bridge.ts';
import { at, count as countText, hz, tick, tickStep, time } from '../format.ts';
import { inspect, measuredStretch, run, setMeasuring, useEventCount, useStore, type CaptureInfo, type ViewState } from '../store.ts';
import { analogNeeds, waveformNeeds } from '../relevance.ts';
import { ANALOG_MAX, ANALOG_MIN, analogHeight, analogHeightForKey, blocksHeight, fitChannel, layoutBlocks, SIZES, type Block, type Line } from '../blocks.ts';
import { joinRun, runs } from '../lanes.ts';
import { formatValue, tickCount, valueLines, valueRange, valueTicks, valueTickStep, valueY } from '../analogplot.ts';
import { Minimap } from './Minimap.tsx';
import { moved, type Place } from '../markermove.ts';
import { clampRange, pan, readRange, sampleToX, stretchToX, wheelAction, xToSample, zoomAt, type Range } from '../viewmath.ts';
import { newest, type Newest } from '../newest.ts';
import { place, SNAP_EDGES, snapTo, type Fetched, type Snap } from '../measuretool.ts';
import { withoutMod } from '../commands.ts';

type Wave = Output<'waveform.get'>;
type Values = Output<'analog.values'>;

/** The height of the time scale. */
const SCALE = 30;
/** How far a trace's high and low lines are from the top and bottom of its row. */
const TOP = 10;
const BOTTOM = 8;
/** Frames that mark a point in the protocol rather than carry data: drawn as outlines. */
const CONTROL = new Set(['start', 'repeated-start', 'stop', 'ack', 'nack', 'break', 'reset', 'presence']);

interface Palette {
  bg0: string;
  bg1: string;
  line: string;
  lineStrong: string;
  outline: string;
  text: string;
  text2: string;
  text3: string;
  accent: string;
  accentText: string;
  accentSoft: string;
  warn: string;
  bad: string;
  agent: string;
  ch: string[];
  ui: string;
  mono: string;
}

/** Reads the token colours; again after the theme changes. */
function palette(): Palette {
  const s = getComputedStyle(document.documentElement);
  const v = (n: string) => s.getPropertyValue(n).trim();
  return {
    bg0: v('--bg-0'),
    bg1: v('--bg-1'),
    line: v('--line'),
    lineStrong: v('--line-strong'),
    outline: v('--outline'),
    text: v('--text'),
    text2: v('--text-2'),
    text3: v('--text-3'),
    accent: v('--accent'),
    accentText: v('--accent-text'),
    accentSoft: v('--accent-soft'),
    warn: v('--warn'),
    bad: v('--bad'),
    agent: v('--agent'),
    ch: [0, 1, 2, 3, 4, 5, 6, 7].map((i) => v(`--ch-${i}`)),
    ui: v('--font-ui'),
    mono: v('--font-mono'),
  };
}

/** The longest start of `text` that fits `room` pixels, with "…" when cut; "" when nothing fits. */
function fit(g: CanvasRenderingContext2D, text: string, room: number): string {
  if (g.measureText(text).width <= room) return text;
  let lo = 0;
  let hi = text.length;
  while (lo < hi) {
    const mid = Math.ceil((lo + hi) / 2);
    if (g.measureText(`${text.slice(0, mid)}…`).width <= room) lo = mid;
    else hi = mid - 1;
  }
  return lo === 0 ? '' : `${text.slice(0, lo)}…`;
}

/** A block's or line's colour for a style: the capture's own, or the palette's. */
const cssColour = (l: { colourIndex: number; colour?: string | null }): string => (l.colour && !l.colour.startsWith('--') ? l.colour : `var(--ch-${l.colourIndex})`);

/** Sizes a canvas for the screen's pixel density and returns its context, scaled to CSS pixels. */
function prepare(c: HTMLCanvasElement, width: number, height: number): CanvasRenderingContext2D | null {
  const dpr = window.devicePixelRatio || 1;
  if (c.width !== Math.round(width * dpr) || c.height !== Math.round(height * dpr)) {
    c.width = Math.round(width * dpr);
    c.height = Math.round(height * dpr);
  }
  const g = c.getContext('2d');
  g?.setTransform(dpr, 0, 0, dpr, 0, 0);
  return g;
}

/** A small flag on the time scale: the trigger, a cursor, a marker. Returns its width. */
function flag(g: CanvasRenderingContext2D, x: number, text: string, fill: string, ink: string, k: Palette): number {
  const w = Math.max(16, g.measureText(text).width + 8);
  g.fillStyle = fill;
  g.beginPath();
  g.roundRect(Math.round(x - 8), SCALE - 16, w, 15, [3, 3, 3, 0]);
  g.fill();
  g.fillStyle = ink;
  g.font = `600 10px ${k.ui}`;
  g.fillText(text, Math.round(x - 8) + (w - g.measureText(text).width) / 2, SCALE - 8);
  return w;
}

/** `newest` for as long as the component is there: asks for the newest thing, one read at a time. */
function useNewest<T>(read: (t: T, superseded: () => boolean) => Promise<void>): (t: T) => void {
  const fn = useRef(read);
  fn.current = read;
  const reader = useRef<Newest<T> | null>(null);
  useEffect(() => {
    const n = newest<T>((t, superseded) => fn.current(t, superseded));
    reader.current = n;
    return () => {
      n.stop();
      reader.current = null;
    };
  }, []);
  return useCallback((t: T) => reader.current?.ask(t), []);
}

export function Waveform({
  capture,
  view: asked,
  onView,
  follow = false,
}: {
  capture: CaptureInfo;
  view: ViewState;
  onView: (v: ViewState) => void;
  /** A live view following the newest data (Live.tsx). */
  follow?: boolean;
}) {
  const changes = useEventCount((e) => waveformNeeds(e, capture.id));
  // a setting (Settings.tsx); shown until the settings have arrived
  const minimap = useStore((s) => s.settings?.minimap ?? true);
  const analogChanges = useEventCount((e) => analogNeeds(e, capture.id));
  const [values, setValues] = useState<Map<string, Values>>(new Map());
  const [failed, setFailed] = useState<string | null>(null);
  const [retry, setRetry] = useState(0);
  const scroller = useRef<HTMLDivElement>(null);
  const canvas = useRef<HTMLCanvasElement>(null);
  const scale = useRef<HTMLCanvasElement>(null);
  /** Where each marker's flag was last drawn on the scale, to tell which one a click meant. */
  const flags = useRef<{ id: string; from: number; to: number }[]>([]);
  const [size, setSize] = useState({ width: 800, height: 400 });
  const [theme, setTheme] = useState(0);
  const [data, setData] = useState<Wave | null>(null);
  const [description, setDescription] = useState('');
  const drag = useRef<{ x: number; start: ViewState; moved: boolean; select: boolean } | null>(null);
  const colours = useRef<Palette | null>(null);
  /** A marker's flag being dragged: where it was taken and where it is now (null until it moves). */
  const markDrag = useRef<{ id: string; x: number; from: Place; to: Place | null } | null>(null);
  /** The marker shown somewhere else than the session has it: while dragged, and until the change arrives. */
  const [moving, setMoving] = useState<({ id: string } & Place) | null>(null);
  /** A virtual analog row's lower edge being dragged: where it was taken and how tall the row was. */
  const rowDrag = useRef<{ id: string; y: number; from: number } | null>(null);
  /** The row shown taller or shorter than the session has it: while dragged, and until the change arrives. */
  const [resizing, setResizing] = useState<{ id: string; height: number } | null>(null);
  // the measuring tool (measuretool.ts): while it is on, a guide follows the pointer and reaches
  // for the edges of the channel under it, and two clicks place the ends of a stretch
  const measuring = useStore((s) => s.measuring === capture.id);
  const overlay = useRef<HTMLCanvasElement>(null);
  /** Where the pointer is over the rows, in the canvas's pixels; null while it is elsewhere. */
  const pointer = useRef<{ x: number; y: number } | null>(null);
  /** The first end of the stretch being measured, and the channel it was placed on. */
  const [start, setStart] = useState<{ sample: number; channel: number | null } | null>(null);
  /** Edges read from the engine around the pointer, where the waveform is drawn from buckets. */
  const fetched = useRef<Fetched | null>(null);
  /** The read under way, and the last stretch asked for, so one that came back short is not asked again. */
  const reading = useRef(false);
  const askedEdges = useRef<string | null>(null);
  const count = capture.sampleCount;
  const rate = capture.sampleRateHz;
  const width = Math.max(1, size.width);
  // a live view draws the range its data is for: following moves the view on before each answer
  // arrives, and the newest data would otherwise always be just off the edge
  const view = useMemo<ViewState>(() => (follow && data && data.to > data.from ? { ...asked, from: data.from, to: data.to } : asked), [follow, data, asked]);

  // channels are as tall as the room allows, and never too short to read: then the rows scroll
  // a virtual analog row whose lower edge is being dragged has the height it is held at
  const analogRows = useMemo(
    () => (resizing ? capture.analog.map((a) => (a.id === resizing.id ? { ...a, config: { ...a.config, height: resizing.height } } : a)) : capture.analog),
    [capture.analog, resizing],
  );
  const blocks = useMemo<Block[]>(() => {
    const channel = fitChannel(capture.channels, capture.decoders, analogRows, size.height);
    return layoutBlocks(capture.channels, capture.decoders, analogRows, { ...SIZES, channel });
  }, [capture.channels, capture.decoders, analogRows, size.height]);
  const height = Math.max(size.height, blocksHeight(blocks));

  // measured before the first paint: with the guessed size the first frame would be drawn at
  // another width, and a click in it would land on another time than the one under the pointer
  useLayoutEffect(() => {
    const el = scroller.current;
    if (!el) return;
    const measure = () => {
      const next = { width: Math.floor(el.clientWidth), height: Math.floor(el.clientHeight) };
      setSize((old) => (old.width === next.width && old.height === next.height ? old : next));
    };
    measure();
    const ro = new ResizeObserver(measure);
    ro.observe(el);
    return () => ro.disconnect();
  }, []);

  // the canvas takes its colours from the tokens: read them again when the theme changes
  useEffect(() => {
    const mo = new MutationObserver(() => {
      colours.current = null;
      setTheme((n) => n + 1);
    });
    mo.observe(document.documentElement, { attributes: true, attributeFilter: ['data-theme'] });
    return () => mo.disconnect();
  }, []);

  // ask the engine for the visible range; a newer answer replaces an older one, never the reverse
  // While the view moves, one read is always under way and the next is for where the view is by
  // then (newest.ts), so the picture follows a wheel or a drag instead of waiting for it to rest.
  // More than the view is read (readRange), so what comes into view is drawn before its own
  // answer is here.
  const captureId = useRef(capture.id);
  captureId.current = capture.id;
  const empty = count === 0 || asked.to <= asked.from;
  const askWave = useNewest<{ capture: string; from: number; to: number; buckets: number }>((want, superseded) =>
    client
      .run('waveform.get', want)
      .then((w) => {
        if (want.capture !== captureId.current) return;
        setData(w);
        setFailed(null);
      })
      .catch((e: unknown) => {
        if (superseded()) return;
        // say so rather than keep showing data that may be out of date
        const message = e instanceof CommandError ? e.message : String(e);
        setFailed(message);
        bridge().log('warn', `waveform.get failed: ${message}`);
      }),
  );
  useEffect(() => {
    // nothing to draw yet (a live capture waiting for its trigger or first data)
    if (empty) {
      setFailed(null);
      return;
    }
    askWave({ capture: capture.id, ...readRange(asked, width, count, !follow) });
  }, [capture.id, asked.from, asked.to, width, changes, retry, empty, count, follow, askWave]);

  // the values of the virtual analog channels in view, in their units (ADR 0010); a scaling or
  // style change arrives as a new session, so the channel list is part of what is asked for
  const analogKey = capture.analog.map((a) => `${a.id}:${JSON.stringify(a.config)}`).join('|');
  const analogKeyNow = useRef(analogKey);
  analogKeyNow.current = analogKey;
  const askValues = useNewest<{ capture: string; ids: string[]; key: string; from: number; to: number; buckets: number }>(({ capture: id, ids, key, from, to, buckets }) =>
    Promise.all(ids.map((analog) => client.run('analog.values', { capture: id, analog, from, to, buckets }).then((v) => [analog, v] as const)))
      .then((all) => {
        // values of channels as they were defined then are not those of the channels now
        if (id === captureId.current && key === analogKeyNow.current) setValues(new Map(all));
      })
      .catch((e: unknown) => bridge().log('warn', `analog.values failed: ${e instanceof CommandError ? e.message : String(e)}`)),
  );
  useEffect(() => {
    const ids = capture.analog.map((a) => a.id);
    if (!ids.length || empty) {
      setValues(new Map());
      return;
    }
    askValues({ capture: capture.id, ids, key: analogKey, ...readRange(view, width, count, !follow) });
    // analogKey stands for capture.analog
  }, [capture.id, view.from, view.to, width, analogChanges, analogKey, empty, count, follow, askValues]);

  const draw = useCallback(() => {
    const c = canvas.current;
    const sc = scale.current;
    if (!c || !sc) return;
    const g = prepare(c, width, height);
    const s = prepare(sc, width, SCALE);
    if (!g || !s) return;
    const k = (colours.current ??= palette());
    const x = (sample: number) => sampleToX(sample, view, width);
    const colourOf = (l: { colourIndex: number; colour?: string | null }) =>
      l.colour && !l.colour.startsWith('--') ? l.colour : (k.ch[l.colourIndex % k.ch.length] ?? k.text);

    // ---- the time scale: a label at every division, four small ticks between ----
    s.fillStyle = k.bg1;
    s.fillRect(0, 0, width, SCALE);
    s.textBaseline = 'middle';
    const span = (view.to - view.from) / rate;
    const step = tickStep(span, Math.max(2, Math.floor(width / 130)));
    const majors: number[] = [];
    const minors: number[] = [];
    if (!empty) {
      const firstTick = Math.ceil(view.from / rate / (step / 5) - 1e-9);
      for (let i = firstTick; (i * step) / 5 <= view.to / rate; i++) {
        const px = Math.round(x(((i * step) / 5) * rate)) + 0.5;
        if (i % 5 === 0) majors.push(px);
        else minors.push(px);
        s.fillStyle = i % 5 === 0 ? k.outline : k.lineStrong;
        s.fillRect(px, SCALE - (i % 5 === 0 ? 12 : 5), 1, i % 5 === 0 ? 12 : 5);
        if (i % 5 === 0) {
          s.fillStyle = k.text;
          s.font = `500 11px ${k.mono}`;
          s.fillText(tick((i * step) / 5, step), px + 5, 9);
        }
      }
    }
    s.fillStyle = k.lineStrong;
    s.fillRect(0, SCALE - 1, width, 1);

    // ---- the rows ----
    g.fillStyle = k.bg1;
    g.fillRect(0, 0, width, height);
    g.textBaseline = 'middle';
    const traces = new Map((data?.traces ?? []).map((t) => [t.channel, t]));
    const decs = new Map((data?.decoders ?? []).map((d) => [d.id, d]));
    /** A label at the right end of a reference line, on the row's background. */
    const levelLabel = (text: string, y: number) => {
      g.font = `11px ${k.mono}`;
      const w = g.measureText(text).width;
      g.fillStyle = k.bg0;
      g.fillRect(width - w - 12, y - 6, w + 6, 12);
      g.fillStyle = k.text3;
      g.fillText(text, width - w - 9, y + 0.5);
    };
    const dotted = (y: number) => {
      g.strokeStyle = k.outline;
      g.globalAlpha = 0.7;
      g.lineWidth = 1;
      g.setLineDash([1, 5]);
      g.beginPath();
      g.moveTo(0, Math.round(y) + 0.5);
      g.lineTo(width, Math.round(y) + 0.5);
      g.stroke();
      g.setLineDash([]);
      g.globalAlpha = 1;
    };

    const drawChannel = (l: Line) => {
      const hi = l.y + TOP;
      const lo = l.y + l.h - BOTTOM;
      // the levels first, so a flat trace still shows which one it is at
      dotted(hi);
      dotted(lo);
      const t = l.channel === undefined ? undefined : traces.get(l.channel);
      if (t && data) {
        const yl = (high: boolean) => (high ? hi : lo);
        g.strokeStyle = colourOf(l);
        g.fillStyle = colourOf(l);
        g.lineWidth = 1.5;
        if (t.edges) {
          g.beginPath();
          let level = t.startLevel === 'high';
          let px = x(data.from);
          for (const e of t.edges) {
            const ex = x(e);
            g.moveTo(px, yl(level) + 0.5);
            g.lineTo(ex, yl(level) + 0.5);
            level = !level;
            g.moveTo(Math.round(ex) + 0.5, hi);
            g.lineTo(Math.round(ex) + 0.5, lo + 1);
            px = ex;
          }
          g.moveTo(px, yl(level) + 0.5);
          g.lineTo(x(data.to), yl(level) + 0.5);
          g.stroke();
        } else if (t.counts && t.levels) {
          // too many edges to draw one by one: a band where the signal toggles, a line where it rests
          for (let i = 0; i < t.counts.length; i++) {
            const s0 = data.from + i * data.bucket;
            const x0 = x(s0);
            const x1 = Math.max(x0 + 1, x(Math.min(data.to, s0 + data.bucket)));
            if (x1 < 0 || x0 > width) continue;
            if ((t.counts[i] ?? 0) === 0) {
              g.fillRect(x0, yl(t.levels[i] === '1'), x1 - x0, 1.5);
            } else if (x1 - x0 <= 2) {
              g.fillRect(x0, hi, x1 - x0, lo - hi + 1);
            } else {
              g.globalAlpha = 0.45;
              g.fillRect(x0, hi, x1 - x0, lo - hi + 1);
              g.globalAlpha = 1;
              g.fillRect(x0, hi, x1 - x0, 1);
              g.fillRect(x0, lo, x1 - x0, 1);
            }
          }
        }
      }
      levelLabel('1', hi);
      levelLabel('0', lo);
    };

    const drawBand = (l: Line) => {
      const colour = colourOf(l);
      g.globalAlpha = 0.04;
      g.fillStyle = colour;
      g.fillRect(0, l.y, width, l.h);
      g.globalAlpha = 1;
      const d = l.decoder ? decs.get(l.decoder) : undefined;
      if (!d) return;
      const onLane = (lane: number) => l.lane === null || l.lane === undefined || l.lane === lane;
      const y0 = l.y + 4;
      const h = l.h - 8;
      const mid = y0 + h / 2 + 0.5;
      // a chip: a rounded shape a pixel short of its end, so neighbours read as separate
      const chip = (x0: number, x1: number, fill: string | null, alpha: number, stroke: string | null) => {
        const left = Math.round(x0) + 0.5;
        const w = Math.max(1, Math.round(x1 - x0) - 1);
        g.beginPath();
        g.roundRect(left, y0 + 0.5, w, h - 1, Math.min(4, w / 2));
        if (fill) {
          g.globalAlpha = alpha;
          g.fillStyle = fill;
          g.fill();
          g.globalAlpha = 1;
        }
        if (stroke) {
          // a channel's colour as an outline is softened, so the value inside stays the loudest
          g.globalAlpha = stroke === colour ? 0.75 : 1;
          g.strokeStyle = stroke;
          g.lineWidth = 1;
          g.stroke();
          g.globalAlpha = 1;
        }
      };
      // what the line holds, at its right end
      const tag = () => {
        g.font = `600 10px ${k.ui}`;
        const w = g.measureText(l.label).width;
        g.fillStyle = k.bg0;
        g.globalAlpha = 0.9;
        g.beginPath();
        g.roundRect(width - w - 14, y0 + 2, w + 10, h - 4, 3);
        g.fill();
        g.globalAlpha = 1;
        g.fillStyle = k.text2;
        g.fillText(l.label, width - w - 9, mid);
      };
      g.font = `11px ${k.mono}`;

      if (l.packets) {
        // whole packets: an outlined chip as long as the packet, its text from the left and
        // kept in view while the packet is
        for (const p of d.packets ?? []) {
          const x0 = Math.max(-6, x(p.start));
          const x1 = Math.min(width + 6, Math.max(x0 + 2, x(p.end)));
          if (x1 < 0 || x0 > width) continue;
          chip(x0, x1, p.problem ? k.bad : colour, 0.08, p.problem ? k.bad : colour);
          const left = Math.max(4, x0) + 6;
          const shown = fit(g, p.problem ? `! ${p.text}` : p.text, x1 - left - 6);
          if (!shown) continue;
          g.fillStyle = p.problem ? k.bad : k.text;
          g.fillText(shown, left, mid);
        }
        for (const [from, to, problem] of d.packetSpans ?? []) {
          // more is read than is in view: what lies outside is not drawn at the edge
          if (x(to) < 0 || x(from) > width) continue;
          const x0 = Math.max(0, x(from));
          chip(x0, Math.max(x0 + 2, x(to)), problem ? k.bad : colour, problem ? 0.7 : 0.3, null);
        }
        tag();
        return;
      }

      const frames = (d.frames ?? []).filter((f) => onLane(f.lane));
      const format = capture.decoders.find((c) => c.id === l.decoder)?.config.dataFormat ?? 'ascii';
      const fits = (f: (typeof frames)[number]) => g.measureText(f.problem ? `! ${f.label}` : f.label).width + 8 <= x(f.end) - x(f.start);
      // data too narrow to say what each frame is reads as one string per packet, in one chip
      const joined = new Set<(typeof frames)[number]>();
      const all = runs(frames);
      all.forEach((run, i) => {
        if (run.length < 2 || run.some(fits)) return;
        for (const f of run) joined.add(f);
        const x0 = Math.max(-6, x(run[0]!.start));
        const x1 = Math.min(width + 6, Math.max(x0 + 2, x(run.at(-1)!.end)));
        if (x1 < 0 || x0 > width) return;
        const problem = run.some((f) => f.problem);
        chip(x0, x1, problem ? k.bad : colour, 0.2, problem ? k.bad : colour);
        // the string may run on past a short packet, as far as the next one
        const left = Math.max(0, x0) + 5;
        const next = all[i + 1];
        const room = Math.min(width, next && next[0]!.lane === run[0]!.lane ? x(next[0]!.start) : x1 + 200);
        const shown = fit(g, joinRun(run.map((f) => f.text!), format), room - left - 6);
        if (!shown) return;
        g.fillStyle = k.text;
        g.fillText(shown, left, mid);
      });
      for (const f of frames) {
        if (joined.has(f)) continue;
        const x0 = Math.max(-6, x(f.start));
        const x1 = Math.min(width + 6, Math.max(x0 + 1, x(f.end)));
        if (x1 < 0 || x0 > width) continue;
        const control = CONTROL.has(f.kind);
        // a problem is never colour alone: an outline and a mark; control frames (start, stop,
        // acknowledge) are outlines, so the data stands out
        if (f.problem) chip(x0, x1, k.bad, 0.2, k.bad);
        else if (control) chip(x0, x1, null, 0, k.outline);
        else chip(x0, x1, colour, 0.22, colour);
        const label = f.problem ? `! ${f.label}` : f.label;
        const w = g.measureText(label).width;
        if (w + 8 > x1 - x0) continue;
        g.fillStyle = f.problem ? k.bad : control ? k.text2 : k.text;
        g.fillText(label, x0 + (x1 - x0 - w) / 2, mid);
      }
      // closer together than a pixel: where there are frames, and where there are problems
      for (const [from, to, problem, lane] of d.spans ?? []) {
        if (!onLane(lane) || x(to) < 0 || x(from) > width) continue;
        const x0 = Math.max(0, x(from));
        chip(x0, Math.max(x0 + 2, x(to)), problem ? k.bad : colour, problem ? 0.8 : 0.4, null);
      }
      tag();
    };

    const drawAnalog = (l: Line) => {
      const a = capture.analog.find((v) => v.id === l.analog);
      const v = l.analog ? values.get(l.analog) : undefined;
      if (!a) return;
      const [lo, hi] = valueRange(a.min, a.max);
      const top = l.y + TOP + 12;
      const h = l.h - TOP - 12 - BOTTOM;
      const vy = (val: number) => valueY(val, lo, hi, top, h);
      const ticks = valueTicks(lo, hi, tickCount(h));
      for (const t of ticks) dotted(vy(t));
      const colour = colourOf(l);
      g.strokeStyle = colour;
      g.fillStyle = colour;
      g.lineWidth = 1.5;
      if (v?.points) {
        for (const line of valueLines(v.points, v.held, v.from, v.to, a.config.style ?? 'step')) {
          g.beginPath();
          line.forEach(([sample, val], i) => (i ? g.lineTo(x(sample), vy(val)) : g.moveTo(x(sample), vy(val))));
          g.stroke();
        }
        // the points themselves when they are far enough apart to tell
        if (v.points.length && width / v.points.length > 10) {
          for (const p of v.points) if (p.value !== null && p.value !== undefined) g.fillRect(x(p.sample) - 1.5, vy(p.value) - 1.5, 3, 3);
        }
      } else if (v) {
        (v.buckets ?? []).forEach((b, i) => {
          const vals = [b.held, b.min, b.max].filter((n): n is number => n !== null && n !== undefined);
          if (!vals.length) return;
          const s0 = v.from + i * v.bucket;
          const x0 = x(s0);
          const x1 = Math.max(x0 + 1, x(Math.min(v.to, s0 + v.bucket)));
          const y0 = vy(Math.max(...vals));
          g.fillRect(x0, y0, x1 - x0, Math.max(1.5, vy(Math.min(...vals)) - y0));
        });
      }
      // problems: outlined and marked, never by colour alone
      for (const p of v?.problems ?? []) {
        if (x(p.end) < 0 || x(p.start) > width) continue;
        const x0 = Math.max(0, x(p.start));
        const x1 = Math.max(x0 + 3, Math.min(width, x(p.end)));
        g.strokeStyle = k.bad;
        g.lineWidth = 1;
        g.strokeRect(x0 + 0.5, l.y + 2.5, x1 - x0 - 1, l.h - 5);
        g.fillStyle = k.bad;
        g.font = `600 11px ${k.ui}`;
        g.fillText('!', x0 + 4, l.y + 10);
      }
      // the values of the reference lines, in the channel's unit
      const apart = valueTickStep(lo, hi, tickCount(h));
      for (const t of ticks) levelLabel(formatValue(t, a.config.unit ?? '', apart), vy(t));
    };

    for (const b of blocks) {
      g.fillStyle = k.bg0;
      g.fillRect(0, b.y, width, b.h);
      // the divisions of the scale through every block
      g.globalAlpha = 0.5;
      g.fillStyle = k.line;
      for (const px of minors) g.fillRect(px, b.y, 1, b.h);
      g.fillStyle = k.lineStrong;
      for (const px of majors) g.fillRect(px, b.y, 1, b.h);
      g.globalAlpha = 1;
      for (const l of b.lines) {
        if (l.kind === 'channel') drawChannel(l);
        else if (l.kind === 'band') drawBand(l);
        else drawAnalog(l);
        if (l !== b.lines.at(-1)) {
          g.fillStyle = k.lineStrong;
          g.fillRect(0, l.y + l.h - 1, width, 1);
        }
      }
      g.fillStyle = k.lineStrong;
      g.fillRect(0, b.y, width, 1);
      g.fillRect(0, b.y + b.h - 1, width, 1);
      // a group's coloured edge
      if (b.kind === 'group') {
        g.fillStyle = colourOf(b);
        g.fillRect(0, b.y, 4, b.h);
      }
    }

    // ---- what belongs to the whole view: selection, trigger, markers, cursors ----
    const vline = (px: number, colour: string, dash: number[] = []) => {
      g.strokeStyle = colour;
      g.lineWidth = 1;
      g.setLineDash(dash);
      g.beginPath();
      g.moveTo(Math.round(px) + 0.5, 0);
      g.lineTo(Math.round(px) + 0.5, height);
      g.stroke();
      g.setLineDash([]);
    };
    const inView = (px: number) => px >= -1 && px <= width + 1;
    s.font = `600 10px ${k.ui}`;
    if (view.selection) {
      const [a, b] = view.selection;
      g.fillStyle = k.accentSoft;
      const shown = stretchToX(a, b, view, width);
      g.fillRect(shown.x, 0, shown.w, height);
    }
    if (capture.trigger !== null && capture.trigger !== undefined && inView(x(capture.trigger))) {
      vline(x(capture.trigger), k.warn, [2, 3]);
      flag(s, x(capture.trigger), 'T', k.warn, k.bg0, k);
    }
    flags.current = [];
    for (const m of capture.markers) {
      const agent = m.by.startsWith('agent:');
      const colour = agent ? k.agent : k.text2;
      // a marker being dragged is drawn where it is held
      const place: Place = moving?.id === m.id ? moving : { at: m.at, end: m.end ?? null };
      const mx = x(place.at);
      if (place.end !== null) {
        g.globalAlpha = 0.12;
        g.fillStyle = colour;
        const shown = stretchToX(place.at, place.end, view, width);
        g.fillRect(shown.x, 0, shown.w, height);
        g.globalAlpha = 1;
      }
      if (!inView(mx)) continue;
      vline(mx, colour);
      const w = flag(s, mx, fit(s, m.label, 120) || '•', colour, k.bg0, k);
      flags.current.push({ id: m.id, from: Math.round(mx - 8), to: Math.round(mx - 8) + w });
    }
    for (const [sample, name] of [
      [view.cursorA, 'A'],
      [view.cursorB, 'B'],
    ] as const) {
      if (sample === null || !inView(x(sample))) continue;
      vline(x(sample), k.accent);
      flag(s, x(sample), name, k.accent, k.accentText, k);
    }
  }, [width, height, view, blocks, data, capture.markers, capture.analog, capture.decoders, capture.trigger, values, rate, empty, moving]);

  // the session has the virtual analog channels anew (the new height arrived): show those
  useEffect(() => {
    if (!rowDrag.current) setResizing(null);
  }, [capture.analog]);

  // the session has the markers anew (the move arrived, or someone else changed them): show those
  useEffect(() => {
    if (!markDrag.current) setMoving(null);
  }, [capture.markers]);

  useEffect(() => {
    const id = requestAnimationFrame(draw);
    return () => cancelAnimationFrame(id);
  }, [draw, theme]);

  // a text description of what is shown: the canvas is a picture to a screen reader
  useEffect(() => {
    const t = window.setTimeout(() => {
      const names = blocks.flatMap((b) => b.lines.filter((l) => l.kind === 'channel').map((l) => l.label));
      const decoders = capture.decoders.map((d) => `${d.config.name} (${d.frames} frames${d.config.packetLine ? ', with a packet line' : ''})`);
      const marks = capture.markers.filter((m) => m.at >= view.from && m.at < view.to).length;
      const analog = capture.analog.map((a) => {
        const unit = a.config.unit ?? '';
        const range =
          a.min === null || a.min === undefined || a.max === null || a.max === undefined
            ? 'no values'
            : `${formatValue(a.min, unit, a.step)} to ${formatValue(a.max, unit, a.step)}`;
        return `${a.config.name} (${range})`;
      });
      setDescription(
        `${capture.title}: ${time(view.from / rate)} to ${time(view.to / rate)}. Channels ${names.join(', ') || 'none'}. ` +
          `${decoders.length ? `Decoders ${decoders.join(', ')}. ` : ''}` +
          `${analog.length ? `Virtual analog channels ${analog.join(', ')}. ` : ''}${marks} marker${marks === 1 ? '' : 's'} in view.` +
          (view.cursorA !== null ? ` Cursor A at ${at(view.cursorA, rate)}.` : '') +
          (view.cursorB !== null ? ` Cursor B at ${at(view.cursorB, rate)}.` : ''),
      );
    }, 400);
    return () => window.clearTimeout(t);
  }, [view, blocks, capture, rate]);

  const local = (e: { clientX: number }) => e.clientX - canvas.current!.getBoundingClientRect().left;
  const set = (r: Partial<ViewState>) => onView({ ...asked, ...r });

  // the wheel scrolls through the channels like any list; Ctrl (Cmd on macOS) zooms, and a
  // trackpad pinch arrives as Ctrl as well; Shift or a sideways swipe pans in time. React's wheel
  // listener is passive and could not keep Ctrl+wheel from zooming the page, so this is added by hand.
  const wheel = useRef<(e: WheelEvent) => void>(() => {});
  wheel.current = (e) => {
    const action = wheelAction(e);
    if (action === 'scroll') return;
    e.preventDefault();
    if (action === 'zoom') set(zoomAt(asked, Math.exp(e.deltaY * 0.01), Math.min(1, Math.max(0, local(e) / width)), count));
    else set(pan(asked, (e.shiftKey ? e.deltaY : e.deltaX) / width, count));
  };
  useEffect(() => {
    const c = canvas.current;
    if (!c) return;
    const f = (e: WheelEvent) => wheel.current(e);
    c.addEventListener('wheel', f, { passive: false });
    return () => c.removeEventListener('wheel', f);
  }, []);

  // ---- the measuring tool ----

  // the tool went off (Escape, the toolbar, both ends placed): a stretch half placed is forgotten
  useEffect(() => {
    if (!measuring) setStart(null);
  }, [measuring]);
  // the capture's data changed (a live capture grew): edges read before may be incomplete now
  useEffect(() => {
    fetched.current = null;
    askedEdges.current = null;
  }, [capture.id, changes]);
  // Escape ends the tool wherever the focus is (the toolbar button that started it has it)
  useEffect(() => {
    if (!measuring) return;
    const f = (e: globalThis.KeyboardEvent) => {
      if (e.key === 'Escape' && !e.defaultPrevented) setMeasuring(false);
    };
    window.addEventListener('keydown', f);
    return () => window.removeEventListener('keydown', f);
  }, [measuring]);

  /** Where a pointer at these pixels of the rows is taken to be: the row, and the sample it snaps to. */
  const aim = (px: number, py: number): { line: Line | undefined; channel: number | null; raw: number; snap: Snap } => {
    const line = blocks.flatMap((b) => b.lines).find((l) => py >= l.y && py < l.y + l.h);
    const channel = line?.kind === 'channel' && line.channel !== undefined && line.channel !== null ? line.channel : null;
    const raw = xToSample(px, view, width);
    const t = channel === null ? undefined : data?.traces.find((x) => x.channel === channel);
    // a row without edges of its own (decoded data, a virtual analog channel) is pointed at as it is
    const drawn = t && data ? { from: data.from, to: data.to, bucket: data.bucket, edges: t.edges, counts: t.counts } : null;
    return { line, channel, raw, snap: snapTo(raw, channel ?? -1, drawn, fetched.current, view, width, count) };
  };
  /** Reads a channel's edges in a stretch from the engine, to snap to. */
  const readEdges = (channel: number, r: Range): Promise<void> =>
    client
      .run('measure.edges', { capture: capture.id, channels: [channel], from: r.from, to: r.to, limit: SNAP_EDGES })
      .then((o) => {
        // a page that ended early is complete only as far as it came
        fetched.current = { channel, from: r.from, to: o.nextCursor ?? r.to, edges: o.edges.map((e) => e.sample) };
      })
      .catch((e: unknown) => bridge().log('warn', `measure.edges failed: ${e instanceof CommandError ? e.message : String(e)}`));

  const drawOverlay = () => {
    const c = overlay.current;
    if (!c) return;
    const g = prepare(c, width, height);
    if (!g) return;
    g.clearRect(0, 0, width, height);
    const p = pointer.current;
    if (!measuring || empty || !p) return;
    const k = (colours.current ??= palette());
    const a = aim(p.x, p.y);
    let end = Math.min(count, Math.max(0, Math.round(a.raw)));
    let snapped = false;
    if ('needs' in a.snap) {
      // drawn where the pointer is until the edges are here, then drawn again
      const key = `${a.channel}:${a.snap.needs.from}:${a.snap.needs.to}`;
      if (!reading.current && askedEdges.current !== key && a.channel !== null) {
        reading.current = true;
        askedEdges.current = key;
        void readEdges(a.channel, a.snap.needs).finally(() => {
          reading.current = false;
          redrawOverlay();
        });
      }
    } else {
      end = a.snap.sample;
      snapped = a.snap.snapped;
    }
    const ex = Math.round(sampleToX(end, view, width)) + 0.5;
    g.strokeStyle = k.accent;
    g.fillStyle = k.accent;
    g.lineWidth = 1;
    if (start) {
      // the stretch so far, as the selection it becomes
      // the first end may be far out of view by now (the view was zoomed or panned since)
      const sx = Math.max(-1, Math.min(width + 1, Math.round(sampleToX(start.sample, view, width)))) + 0.5;
      g.fillStyle = k.accentSoft;
      g.fillRect(Math.min(sx, ex), 0, Math.abs(ex - sx), height);
      g.fillStyle = k.accent;
      g.beginPath();
      g.moveTo(sx, p.y + 0.5);
      g.lineTo(ex, p.y + 0.5);
      g.stroke();
    }
    // the guide: a solid line on an edge, a dashed one anywhere else, so snapping is not colour alone
    g.setLineDash(snapped ? [] : [4, 3]);
    g.beginPath();
    g.moveTo(ex, 0);
    g.lineTo(ex, height);
    g.stroke();
    g.setLineDash([]);
    if (snapped && a.line) {
      g.beginPath();
      g.arc(ex, a.line.y + a.line.h / 2, 4, 0, Math.PI * 2);
      g.fill();
    }
    // what is read off: the time here, or the length of the stretch so far and what it is as a frequency
    const apart = start ? Math.abs(end - start.sample) / rate : 0;
    const text = start ? `${time(apart)}${apart > 0 ? ` · ${hz(1 / apart)}` : ''}` : `${tick(end / rate, (view.to - view.from) / rate / 1000)}${end === 0 ? ' s' : ''}`;
    g.font = `500 11px ${k.mono}`;
    g.textBaseline = 'middle';
    const w = g.measureText(text).width + 12;
    const bx = ex + 8 + w > width ? ex - 8 - w : ex + 8;
    const by = Math.max(2, Math.min(height - 22, p.y - 26));
    g.fillStyle = k.bg0;
    g.beginPath();
    g.roundRect(Math.round(bx) + 0.5, Math.round(by) + 0.5, w, 20, 3);
    g.fill();
    g.stroke();
    g.fillStyle = k.text;
    g.fillText(text, Math.round(bx) + 6.5, Math.round(by) + 11);
  };
  // the overlay is drawn at most once a frame, always by the newest render's function
  const overlayDraw = useRef(drawOverlay);
  overlayDraw.current = drawOverlay;
  const overlayFrame = useRef(0);
  const redrawOverlay = () => {
    if (overlayFrame.current) return;
    overlayFrame.current = requestAnimationFrame(() => {
      overlayFrame.current = 0;
      overlayDraw.current();
    });
  };
  // whatever changed (the view, the data, the theme, the tool), the guide is drawn for it
  useEffect(() => {
    if (measuring) redrawOverlay();
  });
  useEffect(() => () => cancelAnimationFrame(overlayFrame.current), []);

  /** A click of the tool: the first end of the stretch, then the second, which measures it. */
  const placeEnd = async (px: number, py: number) => {
    let a = aim(px, py);
    if ('needs' in a.snap && a.channel !== null) {
      await readEdges(a.channel, a.snap.needs);
      a = aim(px, py);
    }
    const sample = 'needs' in a.snap ? Math.min(count, Math.max(0, Math.round(a.raw))) : a.snap.sample;
    set(place(start?.sample ?? null, sample));
    if (!start) {
      setStart({ sample, channel: a.channel });
      return;
    }
    setStart(null);
    measuredStretch(capture.id, start.channel ?? a.channel);
  };

  const onPointerDown = (e: PointerEvent<HTMLCanvasElement>) => {
    if (e.button !== 0) return;
    e.currentTarget.setPointerCapture(e.pointerId);
    drag.current = { x: e.clientX, start: asked, moved: false, select: e.shiftKey };
  };
  const onPointerMove = (e: PointerEvent<HTMLCanvasElement>) => {
    if (measuring) {
      pointer.current = { x: local(e), y: e.clientY - canvas.current!.getBoundingClientRect().top };
      redrawOverlay();
    }
    const d = drag.current;
    if (!d) return;
    if (Math.abs(e.clientX - d.x) > 3) d.moved = true;
    if (!d.moved) return;
    if (d.select) {
      const a = xToSample(d.x - canvas.current!.getBoundingClientRect().left, d.start, width);
      const b = xToSample(local(e), d.start, width);
      set({ selection: [Math.max(0, Math.round(Math.min(a, b))), Math.min(count, Math.round(Math.max(a, b)))] });
    } else {
      set(pan(d.start, -(e.clientX - d.x) / width, count));
    }
  };
  const onPointerUp = (e: PointerEvent<HTMLCanvasElement>) => {
    const d = drag.current;
    drag.current = null;
    // a click places something only while the measuring tool is on; without it the pointer pans
    if (!d || d.moved || empty || !measuring) return;
    const raw = xToSample(local(e), view, width);
    if (raw < 0 || raw > count) return;
    void placeEnd(local(e), e.clientY - canvas.current!.getBoundingClientRect().top);
  };
  // a drag the system took away (a touch that became a scroll, the window losing the pointer)
  // ends without a pointer-up: without this the next move of the pointer would go on panning
  const onPointerLost = () => {
    drag.current = null;
  };
  const onPointerLeave = () => {
    pointer.current = null;
    if (measuring) redrawOverlay();
  };

  // moving the view starts from the view asked for; a live view draws a slightly older range
  const onKeyDown = (e: KeyboardEvent<HTMLCanvasElement>) => {
    // Escape first ends the measuring tool; what it placed stays until Escape is pressed again
    if (e.key === 'Escape' && measuring) {
      e.preventDefault();
      setMeasuring(false);
      return;
    }
    const keys: Record<string, () => ViewState> = {
      ArrowLeft: () => ({ ...asked, ...pan(asked, e.shiftKey ? -0.5 : -0.1, count) }),
      ArrowRight: () => ({ ...asked, ...pan(asked, e.shiftKey ? 0.5 : 0.1, count) }),
      '+': () => ({ ...asked, ...zoomAt(asked, 0.5, 0.5, count) }),
      '=': () => ({ ...asked, ...zoomAt(asked, 0.5, 0.5, count) }),
      '-': () => ({ ...asked, ...zoomAt(asked, 2, 0.5, count) }),
      '[': () => ({ ...asked, cursorA: Math.round((asked.from + asked.to) / 2) }),
      ']': () => ({ ...asked, cursorB: Math.round((asked.from + asked.to) / 2) }),
      Home: () => ({ ...asked, ...clampRange({ from: 0, to: asked.to - asked.from }, count) }),
      End: () => ({ ...asked, ...clampRange({ from: count - (asked.to - asked.from), to: count }, count) }),
      Escape: () => ({ ...asked, selection: null, cursorA: null, cursorB: null }),
    };
    const f = keys[e.key];
    if (f && withoutMod(e)) {
      e.preventDefault();
      onView(f());
    }
  };

  // a marker's flag on the scale opens it with a click (the newest drawn is on top) and moves
  // the marker when it is dragged: the marker follows the pointer and is changed once, when it
  // is let go. Without a pointer the Markers list opens it and "To cursor A" moves it.
  const flagAt = (e: { clientX: number; currentTarget: HTMLCanvasElement }) => {
    const px = e.clientX - e.currentTarget.getBoundingClientRect().left;
    return [...flags.current].reverse().find((f) => px >= f.from && px <= f.to);
  };
  const onScaleDown = (e: PointerEvent<HTMLCanvasElement>) => {
    const hit = e.button === 0 ? flagAt(e) : undefined;
    const m = hit && capture.markers.find((x) => x.id === hit.id);
    if (!m) return;
    e.currentTarget.setPointerCapture(e.pointerId);
    markDrag.current = { id: m.id, x: e.clientX, from: { at: m.at, end: m.end ?? null }, to: null };
  };
  const onScaleMove = (e: PointerEvent<HTMLCanvasElement>) => {
    const d = markDrag.current;
    if (!d) {
      e.currentTarget.style.cursor = flagAt(e) ? 'grab' : '';
      return;
    }
    if (!d.to && Math.abs(e.clientX - d.x) <= 3) return;
    d.to = moved(d.from, e.clientX - d.x, view, width, count);
    e.currentTarget.style.cursor = 'grabbing';
    setMoving({ id: d.id, ...d.to });
  };
  const onScaleUp = (e: PointerEvent<HTMLCanvasElement>) => {
    const d = markDrag.current;
    markDrag.current = null;
    e.currentTarget.style.cursor = '';
    if (!d) return;
    if (!d.to) {
      inspect({ kind: 'marker', id: d.id });
      return;
    }
    if (d.to.at === d.from.at) {
      setMoving(null);
      return;
    }
    // the marker stays where it was dropped until the session says so too, or the engine refuses
    const input = { capture: capture.id, marker: d.id, at: d.to.at };
    void run('marker.update', d.to.end === null ? input : { ...input, end: d.to.end }).then((r) => {
      if (!r) setMoving(null);
    });
  };
  const onScaleCancel = () => {
    markDrag.current = null;
    setMoving(null);
  };

  // a virtual analog row is made taller or shorter at its lower edge: the row follows the
  // pointer and is changed once, when it is let go; with the focus the arrow keys do the same
  const setRowHeight = (id: string, height: number, was: number) => {
    if (height === was) {
      setResizing(null);
      return;
    }
    setResizing({ id, height });
    void run('analog.update', { capture: capture.id, analog: id, height }).then((r) => {
      if (!r) setResizing(null);
    });
  };
  const rowEdge = (l: Line) => {
    const id = l.analog!;
    const was = capture.analog.find((a) => a.id === id)?.config.height ?? SIZES.analog;
    return (
      <div
        key={`edge-${l.key}`}
        className="wave__rowedge"
        style={{ top: l.y + l.h - 3 }}
        role="separator"
        tabIndex={0}
        aria-orientation="horizontal"
        aria-label={`Height of ${l.label}`}
        aria-valuenow={l.h}
        aria-valuemin={ANALOG_MIN}
        aria-valuemax={ANALOG_MAX}
        aria-valuetext={`${l.h} pixels`}
        title="Drag to make the row taller or shorter"
        onPointerDown={(e) => {
          if (e.button !== 0) return;
          e.preventDefault();
          e.currentTarget.setPointerCapture(e.pointerId);
          rowDrag.current = { id, y: e.clientY, from: l.h };
        }}
        onPointerMove={(e) => {
          const d = rowDrag.current;
          if (d) setResizing({ id: d.id, height: analogHeight(d.from + e.clientY - d.y) });
        }}
        onPointerUp={(e) => {
          const d = rowDrag.current;
          rowDrag.current = null;
          if (d) setRowHeight(d.id, analogHeight(d.from + e.clientY - d.y), was);
        }}
        onPointerCancel={() => {
          rowDrag.current = null;
          setResizing(null);
        }}
        onKeyDown={(e) => {
          const next = analogHeightForKey(l.h, e.key, e.shiftKey);
          if (next === null || e.ctrlKey || e.metaKey || e.altKey) return;
          e.preventDefault();
          setRowHeight(id, next, was);
        }}
      />
    );
  };

  const decoderOf = (id: string | undefined) => capture.decoders.find((d) => d.id === id);
  return (
    <div className="wave">
      {minimap && <Minimap capture={capture} view={asked} onView={onView} changes={changes} theme={theme} />}
      <canvas ref={scale} className="wave__scale" style={{ width, height: SCALE }} aria-hidden="true" onPointerDown={onScaleDown} onPointerMove={onScaleMove} onPointerUp={onScaleUp} onPointerCancel={onScaleCancel} />
      <div ref={scroller} className="wave__rows">
        <div className="wave__sheet" style={{ height }}>
          <canvas
            ref={canvas}
            className="wave__canvas"
            style={{ width, height }}
            tabIndex={0}
            role="img"
            aria-label={`Waveform of ${capture.title}. Arrow keys pan, plus and minus zoom, Home and End go to the ends. The left bracket key sets cursor A in the middle of the view, the right bracket key cursor B. With "Measure a stretch" on, two clicks place them on the signal's edges.`}
            aria-describedby="wave-description"
            data-measuring={measuring || undefined}
            onPointerDown={onPointerDown}
            onPointerMove={onPointerMove}
            onPointerUp={onPointerUp}
            onPointerCancel={onPointerLost}
            onLostPointerCapture={onPointerLost}
            onPointerLeave={onPointerLeave}
            onKeyDown={onKeyDown}
          />
          {measuring && <canvas ref={overlay} className="wave__overlay" style={{ width, height }} aria-hidden="true" />}
          {blocks.map((b) => {
            if (b.kind !== 'group') return null;
            const d = decoderOf(b.decoder);
            const problems = Object.values(d?.problemCounts ?? {}).reduce((n, c) => n + (c ?? 0), 0);
            return (
              <div key={b.key} className="wave__group" style={{ top: b.y, height: SIZES.header, ['--c' as string]: cssColour(b) }}>
                {d ? (
                  <button className="wave__name" aria-label={`${b.title}: channels and settings`} onClick={() => inspect({ kind: 'decoder', id: d.id })}>
                    {b.title}
                  </button>
                ) : (
                  <b>{b.title}</b>
                )}
                <span>{b.note}</span>
                {d && (
                  <span className="wave__count">
                    {countText(d.frames, 'frame')}
                    {problems ? ` · ${problems.toLocaleString('en-US')} with a problem` : ''}
                  </span>
                )}
              </div>
            );
          })}
          {blocks.flatMap((b) =>
            b.lines
              .filter((l) => l.kind !== 'band')
              .map((l) => {
                const style = { top: l.y + 2, left: b.kind === 'group' ? 12 : 8, ['--c' as string]: cssColour(l) };
                const channel = l.kind === 'channel' ? l.channel : undefined;
                const analog = l.kind === 'analog' ? l.analog : undefined;
                // a tag opens what it names: a channel's name and colour, a virtual analog channel's settings
                if (analog !== undefined) {
                  return (
                    <button key={l.key} className="wave__tag" style={style} aria-label={`${l.label}: settings`} onClick={() => inspect({ kind: 'analog', id: analog })}>
                      {l.label}
                    </button>
                  );
                }
                return channel === undefined || channel === null ? (
                  <span key={l.key} className="wave__tag" style={style}>
                    {l.label}
                  </span>
                ) : (
                  <button key={l.key} className="wave__tag" style={style} aria-label={`${l.label}: name and colour`} onClick={() => inspect({ kind: 'channel', index: channel })}>
                    {l.label}
                  </button>
                );
              }),
          )}
          {blocks.flatMap((b) => b.lines.filter((l) => l.kind === 'analog' && l.analog !== undefined).map(rowEdge))}
          {empty && <p className="wave__empty">Nothing recorded yet.</p>}
          {!empty && !data && !failed && (
            <p className="wave__empty" role="status">
              Reading the waveform…
            </p>
          )}
        </div>
      </div>
      {failed && (
        <div className="wave__failed" role="alert">
          <span>The waveform could not be drawn: {failed}</span>
          <Button size="sm" onPress={() => setRetry((r) => r + 1)}>
            Try again
          </Button>
        </div>
      )}
      <p id="wave-description" className="lg-visually-hidden" aria-live="polite">
        {description}
      </p>
    </div>
  );
}
