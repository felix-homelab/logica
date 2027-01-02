// The window's view of the engine session (docs/architecture.md: shared session). The session is
// read again on the events that change it (relevance.ts), so what agents do appears here live;
// nothing is mirrored by hand. The store also follows the engine process (restarts, failures),
// shows what long commands are doing, keeps each capture's view in step with the engine, and
// holds which panels are open.
import { useEffect, useRef, useState } from 'react';
import { create } from 'zustand';
import { CommandError, type CommandName, type Input, type Output } from '@logica/api';
import type { Target } from './firmwareoffer.ts';
import { useShown } from './asking.ts';
import { newest } from './newest.ts';
import { bridge, client, type EngineState, type McpStatus, type Settings, type FirmwareNews } from './bridge.ts';
import { captureFailure, captureLimit, sessionLiveNeeds, sessionNeeds, type EngineEvent } from './relevance.ts';
import { adoptEngineView, centreOn, type Range } from './viewmath.ts';
import { restore, type Panel, type Sizes } from './panelsize.ts';
import { offeredCaps } from './captureplan.ts';

export type Session = Output<'session.get'>;
export type CaptureInfo = Session['captures'][number];
export type HistoryItem = Session['recent'][number];

export interface ViewState extends Range {
  cursorA: number | null;
  cursorB: number | null;
  selection: [number, number] | null;
}

export interface Notice {
  id: number;
  tone: 'bad' | 'agent' | 'neutral' | 'ok';
  text: string;
}

/** Files that were open when the engine stopped, to open again. */
export interface Lost {
  files: { path: string; title: string }[];
  /** Captures with no file, or with changes since: their work is gone. */
  unsaved: string[];
}

/** The panels the rail opens, one at a time. */
export type SidePanel = 'device' | 'activity';

/** What the inspector shows, next to the rail. */
export type Inspected =
  | { kind: 'decoder'; id: string }
  | { kind: 'add-decoder' }
  | { kind: 'protocols' }
  | { kind: 'channel'; index: number }
  | { kind: 'channels' }
  | { kind: 'marker'; id: string }
  | { kind: 'markers' }
  | { kind: 'analog'; id: string }
  | { kind: 'add-analog' }
  | { kind: 'search' }
  | { kind: 'measure' };

interface State {
  session: Session | null;
  /** The engine could not be reached. */
  failure: string | null;
  engine: EngineState;
  lost: Lost | null;
  settings: Settings | null;
  mcp: McpStatus;
  awake: boolean;
  startedByAgent: boolean;
  notices: Notice[];
  /** What long commands are doing right now ("Opening mystery_D.demo…"), oldest first. */
  busy: string[];
  /** Each capture's view as the window shows it. */
  views: Record<string, ViewState>;
  side: SidePanel | null;
  /** The decoded table under the waveform is open (closed, it is one line). */
  bottomOpen: boolean;
  /** The sizes the person dragged the panels to. */
  sizes: Sizes;
  /** What the last look for protocols found, where, and in which capture. */
  found: { capture: string; channels: number[] | null; range: [number, number] | null; analysis: Output<'analysis.detect'> } | null;
  /** What is selected in which capture; the inspector shows it. */
  inspected: { capture: string; what: Inspected } | null;
  /** The Start screen is in front, with the open captures still in their tabs. */
  home: boolean;
  /** The analyser whose firmware update dialog is open (FirmwareUpdate.tsx), as it was when opened. */
  firmware: Target | null;
  /** The dialog was opened by "Download…": it starts with the download. */
  fetchFirmware: boolean;
  /** What main knows of new DLA firmware on GitHub (src/main/updatecheck.ts). */
  releases: FirmwareNews | null;
  /** The firmware version whose offer the person dismissed (firmwareoffer.ts). */
  dismissed: string | null;
  /** The Logica version whose notice the person dismissed. */
  dismissedLogica: string | null;
  /** The capture whose waveform has the measuring tool on (measuretool.ts). */
  measuring: string | null;
  /** The digital channel the tool last measured a stretch on, for the Measurements panel. */
  measured: { capture: string; channel: number } | null;
}

/** Where the panel sizes are kept between runs. */
const SIZES_KEY = 'logica.sizes';
/** Where the dismissed firmware version is kept between runs. */
const DISMISSED_KEY = 'logica.firmwareDismissed';
const DISMISSED_LOGICA_KEY = 'logica.versionDismissed';

function readStored(key: string): string | null {
  try {
    return window.localStorage.getItem(key);
  } catch {
    return null;
  }
}

export const useStore = create<State>(() => ({
  session: null,
  failure: null,
  engine: { state: 'starting' },
  lost: null,
  settings: null,
  mcp: { port: null, error: null },
  awake: false,
  startedByAgent: false,
  notices: [],
  busy: [],
  views: {},
  side: null,
  bottomOpen: false,
  sizes: restore(readStored(SIZES_KEY)),
  inspected: null,
  found: null,
  home: false,
  firmware: null,
  fetchFirmware: false,
  releases: null,
  dismissed: readStored(DISMISSED_KEY),
  dismissedLogica: readStored(DISMISSED_LOGICA_KEY),
  measuring: null,
  measured: null,
}));

const set = useStore.setState;
const get = useStore.getState;

/** The capture in front, if any. */
export function useActive(): CaptureInfo | undefined {
  return useStore((s) => (s.home ? undefined : (s.session?.captures.find((c) => c.id === s.session?.active) ?? s.session?.captures[0])));
}

// ---- notices ----

let noticeId = 1;

export function notify(tone: Notice['tone'], text: string): void {
  const id = noticeId++;
  set((s) => ({ notices: [...s.notices.slice(-3), { id, tone, text }] }));
  // something that went wrong stays until it is dismissed: it may come after a long wait, when
  // nobody is looking (a large file that could not be opened)
  if (tone !== 'bad') window.setTimeout(() => dismiss(id), 5000);
}

export function dismiss(id: number): void {
  set((s) => ({ notices: s.notices.filter((n) => n.id !== id) }));
}

export const dismissLost = (): void => set({ lost: null });
/** Brings the Start screen to the front; a tab brings its capture back. */
export const showHome = (): void => set({ home: true });
// One panel at a time next to the rail: a panel of the window (analyser, activity) and the
// inspector of the capture in front share that place, so opening one closes the other.
export const toggleSide = (panel: SidePanel): void => set((s) => (s.side === panel ? { side: null } : { side: panel, inspected: null }));
export const openSide = (panel: SidePanel): void => set({ side: panel, inspected: null });
export const setBottomOpen = (bottomOpen: boolean): void => set({ bottomOpen });

/** Sets a panel's size and remembers it for the next run. */
export function setSize(panel: Panel, size: number): void {
  if (get().sizes[panel] === size) return;
  const sizes = { ...get().sizes, [panel]: size };
  set({ sizes });
  try {
    window.localStorage.setItem(SIZES_KEY, JSON.stringify(sizes));
  } catch {
    // a full or closed store only means the size is not remembered
  }
}

/** Keeps what a look for protocols found, for the Protocols panel. */
export const setFound = (found: State['found']): void => set({ found });

/** Selects something of the capture in front for the inspector; null closes it. */
export function inspect(what: Inspected | null): void {
  const s = get().session;
  const capture = s?.active ?? s?.captures[0]?.id;
  set(what && capture ? { inspected: { capture, what }, side: null } : { inspected: null });
}

/** Switches the measuring tool on for the capture in front, or off. */
export function setMeasuring(on: boolean): void {
  const s = get().session;
  const capture = get().home ? undefined : (s?.active ?? s?.captures[0]?.id);
  set({ measuring: on && capture ? capture : null });
}

/** Switches the measuring tool on, or off when it is on for the capture in front. */
export function toggleMeasuring(): void {
  const s = get().session;
  setMeasuring(get().measuring === null || get().measuring !== (s?.active ?? s?.captures[0]?.id));
}

/**
 * The tool placed both ends of a stretch: it goes off, and the Measurements panel opens on the
 * channel it was placed on (the one it shows already, when that was no digital channel).
 */
export function measuredStretch(capture: string, channel: number | null): void {
  set((s) => ({ measuring: null, measured: channel === null ? s.measured : { capture, channel }, inspected: { capture, what: { kind: 'measure' } }, side: null }));
}

// ---- commands ----

/** Long commands and what the status bar says while they run. */
function busyLabel(command: string, input: unknown): string | null {
  const i = (input ?? {}) as { path?: string };
  switch (command) {
    case 'file.open':
      return `Opening ${String(i.path ?? '').split(/[\\/]/).pop()}… A large file takes a while.`;
    case 'file.save':
      return 'Saving…';
    case 'capture.start':
      return 'Capturing…';
    case 'analysis.detect':
      return 'Looking at the signals…';
    case 'decoder.add':
    case 'decoder.update':
      return 'Decoding…';
    case 'search.run':
      return 'Searching…';
    case 'analog.add':
    case 'analog.update':
      return 'Computing values…';
    case 'analog.export':
      return 'Exporting…';
    default:
      return null;
  }
}

const messageOf = (e: unknown): string => (e instanceof CommandError ? e.message : String(e));

/** Runs a command; shows the engine's message when it fails and returns undefined then. */
export async function run<C extends CommandName>(command: C, input: Input<C>): Promise<Output<C> | undefined> {
  const label = busyLabel(command, input);
  if (label) set((s) => ({ busy: [...s.busy, label] }));
  try {
    return await client.run(command, input);
  } catch (e) {
    notify('bad', messageOf(e));
    if (!(e instanceof CommandError)) bridge().log('error', `${command} failed: ${messageOf(e)}`);
    return undefined;
  } finally {
    if (label) {
      set((s) => {
        const i = s.busy.indexOf(label);
        return i < 0 ? {} : { busy: [...s.busy.slice(0, i), ...s.busy.slice(i + 1)] };
      });
    }
  }
}

// ---- the session ----

/** The session with each device's rates cut to the ones the window offers (captureplan.ts). */
function withWindowRates(session: Session): Session {
  return { ...session, devices: session.devices.map((d) => ({ ...d, capabilities: offeredCaps(d.capabilities) })) };
}

// reads can overlap and their answers arrive in any order: only the newest asked for counts
let asked = 0;
let applied = 0;
let first = true;

export function refresh(): void {
  const n = ++asked;
  client
    .run('session.get', {})
    .then((answer) => {
      if (n < applied) return;
      const session = withWindowRates(answer);
      applied = n;
      set((s) => ({ session, failure: null, views: adoptViews(s.views, session) }));
      if (first) {
        first = false;
        bridge().ready(Date.now() - bridge().launchedAt());
      }
    })
    .catch((e: unknown) => {
      set({ failure: messageOf(e) });
      bridge().log('warn', `session.get failed: ${messageOf(e)}`);
      if (first) bridge().failed(messageOf(e));
    });
}

/** At most one read per `ms`: several events in a row cause one. */
function throttled(ms: number): () => void {
  let pending: number | null = null;
  return () => {
    if (pending !== null) return;
    pending = window.setTimeout(() => {
      pending = null;
      refresh();
    }, ms);
  };
}
const refreshSoon = throttled(30);
// a live capture's progress: at most four reads a second
const refreshLive = throttled(250);

// ---- views ----

const key = (v: ViewState): string => JSON.stringify([v.from, v.to, v.cursorA, v.cursorB, v.selection]);
const fromEngine = (c: CaptureInfo): ViewState => ({
  from: c.view.from,
  to: c.view.to,
  cursorA: c.view.cursorA ?? null,
  cursorB: c.view.cursorB ?? null,
  selection: c.view.selection ?? null,
});

/** The engine's view of each capture as last seen, to tell a change by someone else. */
const seen: Record<string, string> = {};
/** The newest change of each capture's view still on its way to the engine. */
const sending: Record<string, number> = {};
const timers: Record<string, number> = {};

/** Adopts the engine's view when someone else (an agent) changed it; keeps the window's otherwise. */
function adoptViews(old: Record<string, ViewState>, session: Session): Record<string, ViewState> {
  const next: Record<string, ViewState> = {};
  for (const c of session.captures) {
    const engine = fromEngine(c);
    const mine = old[c.id];
    // the person steers a live view (it follows the newest data); the engine's grows behind it
    if (mine && c.state === 'capturing') {
      next[c.id] = mine;
      continue;
    }
    const adopt = adoptEngineView({ mine: mine ? key(mine) : null, engine: key(engine), seen: seen[c.id] ?? null, sending: (sending[c.id] ?? 0) > 0 });
    next[c.id] = adopt || !mine ? engine : mine;
    seen[c.id] = key(engine);
  }
  return next;
}

/** Shows a view at once and tells the engine shortly after (agents see the person's view). */
export function setView(capture: string, v: ViewState): void {
  set((s) => ({ views: { ...s.views, [capture]: v } }));
  // the newest change counts: an earlier one finishing does not end the wait for it
  const generation = Date.now() + Math.random();
  sending[capture] = generation;
  window.clearTimeout(timers[capture]);
  timers[capture] = window.setTimeout(() => {
    void client
      .run('view.set', {
        capture,
        from: v.from,
        to: v.to,
        ...(v.cursorA === null && v.cursorB === null ? { clearCursors: true } : {}),
        ...(v.cursorA !== null ? { cursorA: v.cursorA } : {}),
        ...(v.cursorB !== null ? { cursorB: v.cursorB } : {}),
        ...(v.selection ? { selection: v.selection } : { clearSelection: true }),
      })
      .then(() => {
        // the engine has it now; only a later change by someone else replaces it
        seen[capture] = key(v);
      })
      .catch(() => {})
      .finally(() => {
        if (sending[capture] === generation) sending[capture] = 0;
      });
  }, 200);
}

/** Brings a capture to the front. */
export function activate(capture: string): void {
  set({ home: false });
  void client.run('view.set', { capture, activate: true }).catch(() => {});
}

// ---- files ----

// a file being opened is not opened again by a second click or drop
const opening = new Set<string>();

export async function openFiles(files: string[]): Promise<void> {
  for (const path of files) {
    if (opening.has(path)) continue;
    opening.add(path);
    const r = await run('file.open', { path }).finally(() => opening.delete(path));
    if (r) {
      bridge().opened(path);
      activate(r.capture.id);
    }
  }
}

export const openDialog = async (): Promise<void> => openFiles(await bridge().chooseFiles());

// ---- engine events ----

const listeners = new Set<(e: EngineEvent) => void>();

/** A number that grows with each event `match` accepts, a little delayed so bursts count once. */
export function useEventCount(match: (e: EngineEvent) => boolean, delayMs = 60): number {
  const [count, setCount] = useState(0);
  const matchRef = useRef(match);
  matchRef.current = match;
  useEffect(() => {
    let timer: number | null = null;
    const listener = (e: EngineEvent) => {
      if (!matchRef.current(e) || timer !== null) return;
      timer = window.setTimeout(() => {
        timer = null;
        setCount((n) => n + 1);
      }, delayMs);
    };
    listeners.add(listener);
    return () => {
      listeners.delete(listener);
      if (timer !== null) window.clearTimeout(timer);
    };
  }, [delayMs]);
  return count;
}

/** The theme on screen: the person's choice, or the system's when they left it to that. */
function applyTheme(theme: Settings['theme']): void {
  const dark = theme === 'system' ? window.matchMedia('(prefers-color-scheme: dark)').matches : theme === 'dark';
  document.documentElement.dataset.theme = dark ? 'dark' : 'light';
}

/** Connects the store to the engine and the main process; returns how to disconnect. */
export function connect(): () => void {
  // nothing that goes wrong in the window is silent
  const onError = (e: ErrorEvent) => bridge().log('error', `${e.message} (${e.filename}:${e.lineno})`);
  const onRejection = (e: PromiseRejectionEvent) =>
    bridge().log('error', `Unhandled: ${e.reason instanceof Error ? (e.reason.stack ?? e.reason.message) : String(e.reason)}`);
  window.addEventListener('error', onError);
  window.addEventListener('unhandledrejection', onRejection);
  // main asks before closing which captures would lose work
  bridge().provideUnsaved(() => {
    const unsaved = (get().session?.captures ?? []).filter((c) => c.unsaved);
    return {
      titles: unsaved.map((c) => (c.state === 'capturing' ? `${c.title} (capturing: it is stopped and kept)` : c.title)),
      // what is said to be kept here is kept, also if it ends before the answer
      capturing: unsaved.filter((c) => c.state === 'capturing').map((c) => c.id),
    };
  });

  refresh();
  const system = window.matchMedia('(prefers-color-scheme: dark)');
  const onSystem = () => applyTheme(get().settings?.theme ?? 'system');
  system.addEventListener('change', onSystem);
  onSystem();

  const offs = [
    bridge().onEvent((raw) => {
      const e = raw as EngineEvent;
      listeners.forEach((l) => l(e));
      if (sessionNeeds(e)) refreshSoon();
      else if (sessionLiveNeeds(e)) refreshLive();
      if (e.event === 'view.changed' && e.actor?.startsWith('agent:')) notify('agent', `${e.actor.slice(6)} moved your view.`);
      // a capture that ends before its first data has no tab to say so in
      const failure = captureFailure(e);
      if (failure) notify('bad', failure);
      // the engine warns before memory or disk run out, and ends the capture there
      const limit = captureLimit(e);
      if (limit) notify('bad', limit);
    }),
    bridge().onEngine((s) => {
      const before = get().engine;
      if (s.state === 'restarting' || s.state === 'failed') {
        // remember what was open, to offer it again once the engine is back
        const caps = get().session?.captures ?? [];
        if (caps.length && before.state === 'running') {
          set({
            lost: {
              files: caps.filter((c) => c.path).map((c) => ({ path: c.path!, title: c.title })),
              unsaved: caps.filter((c) => c.unsaved || !c.path).map((c) => c.title),
            },
          });
        }
        bridge().log('error', `Engine: ${s.reason ?? s.state}`);
      }
      set({ engine: s });
      if (s.state === 'running' && before.state !== 'running' && before.state !== 'starting') refresh();
    }),
    bridge().onSettings((settings) => {
      set({ settings });
      applyTheme(settings.theme);
    }),
    bridge().onMcp((mcp) => set({ mcp })),
    bridge().onAwake((awake) => set({ awake })),
    bridge().onReleases((releases) => set({ releases })),
    bridge().onStartedByAgent(() => set({ startedByAgent: true })),
    bridge().onUpdate((u) => notify('ok', `Logica ${u.version} is ready; it is installed when you quit.`)),
    bridge().onOpenFiles((files) => void openFiles(files)),
  ];
  return () => {
    window.removeEventListener('error', onError);
    window.removeEventListener('unhandledrejection', onRejection);
    system.removeEventListener('change', onSystem);
    offs.forEach((off) => off());
  };
}

/** "agent:claude-code" → "claude-code"; the person → "you". */
export function who(actor: string): string {
  if (actor === 'user') return 'you';
  if (actor === 'cli') return 'the command line';
  return actor.startsWith('agent:') ? actor.slice(6) : actor;
}

export const isAgent = (actor: string | null | undefined): boolean => !!actor && actor.startsWith('agent:');

/**
 * Brings a stretch of the capture into view and selects it: it fills about a fifth of the view
 * when it is out of view or tiny in it, and the view stays as it is otherwise.
 */
export function jumpTo(capture: CaptureInfo, from: number, to: number): void {
  const cur = get().views[capture.id] ?? fromEngine(capture);
  const len = Math.max(1, to - from);
  const desired = Math.max(64, len * 5);
  const span = cur.to - cur.from;
  const inView = from >= cur.from && to <= cur.to;
  const next = span < len || span > desired * 50 ? desired : span;
  const r = inView && next === span ? { from: cur.from, to: cur.to } : centreOn((from + to) / 2, next, capture.sampleCount);
  setView(capture.id, { ...cur, ...r, selection: to > from ? [from, to] : null });
}

/** Opens the firmware update dialog for an analyser. */
export const openFirmware = (info: Target, fetchFirmware = false): void => set({ firmware: info, fetchFirmware });

/** Does not say this Logica version again. */
export function dismissLogica(version: string): void {
  set({ dismissedLogica: version });
  try {
    window.localStorage.setItem(DISMISSED_LOGICA_KEY, version);
  } catch {
    // a full or closed store only means the notice comes back at the next start
  }
}

/** Does not offer this firmware version by itself again. */
export function dismissFirmware(version: string): void {
  set({ dismissed: version });
  try {
    window.localStorage.setItem(DISMISSED_KEY, version);
  } catch {
    // a full or closed store only means the offer comes back at the next start
  }
}

/** Engine events as they arrive, for a part of the window that follows one closely (a live view). */
export function onEngineEvent(listener: (e: EngineEvent) => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

/** How often the window looks for devices while devices are on screen. */
export const DEVICE_WATCH_MS = 2000;

type Listed = { info: { id: string; needsFirmware?: boolean; waiting?: string | null; problem?: string | null; firmware?: string | null }; connected: boolean; capturing: boolean; holder?: string | null; outputs?: { enabled: boolean }[]; heldInputs?: number[] | null };
// an analyser that got its firmware keeps its id: what changes is that it no longer waits
const listed = (devices: Listed[]): string =>
  JSON.stringify(devices.map((d) => [d.info.id, d.connected, d.capturing, d.holder ?? null, d.info.waiting ?? null, d.info.problem ?? null, d.info.firmware ?? null, d.outputs?.map((o) => o.enabled) ?? [], d.heldInputs ?? null]));

/**
 * While `on` and the window can be seen, looks for devices every two seconds (a virtual analyser or a plugged-in device can
 * appear or go at any time; the engine only looks when asked) and reads the session again while
 * what was found differs from what the session on screen shows. Comparing with the screen, not
 * with the last look, means a session read that was lost or overtaken is made good at the next
 * look. Quiet: no busy label, and a failure is left to the next look.
 */
export function useDeviceWatch(on: boolean): void {
  const shown = useShown();
  useEffect(() => {
    if (!on || !shown) return;
    let alive = true;
    // one look at a time, as one can take longer than two seconds
    const looks = newest<null>(() =>
      client
        .run('device.list', {})
        .then((r) => {
          if (alive && listed(r.devices) !== listed(get().session?.devices ?? [])) refresh();
        })
        .catch(() => {}),
    );
    looks.ask(null);
    const t = window.setInterval(() => looks.ask(null), DEVICE_WATCH_MS);
    return () => {
      alive = false;
      looks.stop();
      window.clearInterval(t);
    };
  }, [on, shown]);
}
