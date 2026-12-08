// The window's commands in one place (pure, tested): what each is called, its keys, and whether
// it needs a capture. The key handler, the command palette and the keyboard map all read this
// list, so a key shown is a key that works (docs/development/ui.md: command palette first).

export interface Key {
  /** `KeyboardEvent.key`, in lower case. */
  key: string;
  /** Whether Shift must be held; 'any' where the layout decides (a "+" is Shift and "=" on many). */
  shift?: boolean | 'any';
  /** Without Ctrl or Cmd (F1). */
  plain?: boolean;
}

export interface Command {
  id: string;
  title: string;
  /** What it does, where the title alone does not say. */
  hint?: string;
  group: 'File' | 'Edit' | 'View' | 'Capture' | 'Help';
  /** The first is the one shown. */
  keys?: Key[];
  /** Works on the capture in front. */
  needsCapture?: boolean;
  /** Other words people search for. */
  keywords?: string[];
}

export const COMMANDS: Command[] = [
  { id: 'palette', title: 'Search commands', group: 'Help', keys: [{ key: 'k' }] },
  { id: 'file.open', title: 'Open a file', group: 'File', keys: [{ key: 'o' }], keywords: ['load', 'import'] },
  { id: 'capture.live', title: 'Capture from a device', hint: 'Opens the analyser panel', group: 'File', keys: [{ key: 'r' }], keywords: ['record', 'live', 'start'] },
  { id: 'file.save', title: 'Save', group: 'File', keys: [{ key: 's' }], needsCapture: true },
  { id: 'file.saveAs', title: 'Save as', group: 'File', keys: [{ key: 's', shift: true }], needsCapture: true },
  { id: 'capture.close', title: 'Close tab', group: 'File', keys: [{ key: 'w' }], needsCapture: true },
  { id: 'settings', title: 'Settings', group: 'File', keys: [{ key: ',', shift: 'any' }], keywords: ['preferences', 'theme'] },
  { id: 'history.undo', title: 'Undo', group: 'Edit', keys: [{ key: 'z' }] },
  { id: 'history.redo', title: 'Redo', group: 'Edit', keys: [{ key: 'y' }, { key: 'z', shift: true }] },
  { id: 'view.device', title: 'Show or hide the analyser panel', group: 'View', keys: [{ key: 'd' }], keywords: ['device'] },
  { id: 'view.activity', title: 'Show or hide the activity panel', group: 'View', keys: [{ key: 'b' }], keywords: ['history', 'agents'] },
  { id: 'view.bottom', title: 'Show or hide the decoded data', group: 'View', keys: [{ key: 'j' }], keywords: ['table', 'frames'] },
  { id: 'zoom.in', title: 'Zoom in', group: 'View', keys: [{ key: '=', shift: 'any' }, { key: '+', shift: 'any' }], needsCapture: true },
  { id: 'zoom.out', title: 'Zoom out', group: 'View', keys: [{ key: '-', shift: 'any' }], needsCapture: true },
  { id: 'zoom.all', title: 'Show the whole capture', group: 'View', keys: [{ key: '0', shift: 'any' }], needsCapture: true, keywords: ['fit'] },
  { id: 'view.search', title: 'Search the capture', hint: 'Decoded content, edges, pulses', group: 'Capture', keys: [{ key: 'f' }], needsCapture: true, keywords: ['find'] },
  { id: 'view.measure', title: 'Measurements', hint: 'Frequency, duty cycle, edges of a channel', group: 'Capture', keys: [{ key: 'm' }], needsCapture: true },
  { id: 'measure.tool', title: 'Measure a stretch', hint: 'Two clicks in the waveform, each snapping to the edges of the channel under the pointer', group: 'Capture', keys: [{ key: 'm', shift: true }], needsCapture: true, keywords: ['cursor', 'time', 'between', 'snap', 'width'] },
  { id: 'protocols.find', title: 'Find protocols', hint: 'Looks at every channel and lists what it found, for you to add', group: 'Capture', needsCapture: true, keywords: ['detect', 'auto'] },
  { id: 'view.protocols', title: 'Decoders', hint: 'The decoders, and finding protocols on all or on chosen channels', group: 'Capture', needsCapture: true, keywords: ['detect', 'identify', 'bus'] },
  { id: 'decoder.add', title: 'Add a decoder', group: 'Capture', needsCapture: true, keywords: ['protocol'] },
  { id: 'view.channels', title: 'Channels', hint: 'Names, colours, hidden channels, virtual analog channels', group: 'Capture', needsCapture: true },
  { id: 'analog.add', title: 'Add a virtual analog channel', group: 'Capture', needsCapture: true, keywords: ['adc', 'pwm'] },
  { id: 'view.markers', title: 'Markers', group: 'Capture', needsCapture: true },
  { id: 'marker.add', title: 'Add a marker', hint: 'Over the selection, at cursor A, or in the middle of the view', group: 'Capture', needsCapture: true },
  { id: 'agents.pause', title: 'Stop or continue agent actions', hint: 'Their capture and output commands', group: 'Help', keywords: ['mcp'] },
  { id: 'help.keys', title: 'Keyboard shortcuts', group: 'Help', keys: [{ key: 'f1', plain: true }], keywords: ['keys', 'help'] },
];

/** Keys of the waveform when it has the focus, and the pointer; listed in the keyboard map. */
export const WAVEFORM_KEYS: [string, string][] = [
  ['Pan', '← →'],
  ['Pan half a view', 'Shift ← →'],
  ['Zoom in, zoom out', '+ −, or Ctrl and the wheel'],
  ['Start, end of the capture', 'Home, End'],
  ['Cursor A, cursor B', 'Measure a stretch, then a click each'],
  ['Cursor A, cursor B in the middle of the view', '[ ]'],
  ['Select a stretch', 'Shift and drag'],
  ['Stop measuring, then clear cursors and selection', 'Esc'],
];

export interface Pressed {
  key: string;
  ctrlKey: boolean;
  metaKey: boolean;
  altKey: boolean;
  shiftKey: boolean;
}

/** The command a key press means, if any. */
export function commandForKey(e: Pressed, commands: Command[] = COMMANDS): string | null {
  if (e.altKey) return null;
  const withMod = e.ctrlKey || e.metaKey;
  const key = e.key.toLowerCase();
  for (const c of commands) {
    for (const k of c.keys ?? []) {
      if (k.key !== key || !!k.plain === withMod) continue;
      if (k.shift === 'any' || !!k.shift === e.shiftKey) return c.id;
    }
  }
  return null;
}

/**
 * Whether a key was pressed without Ctrl or Cmd, as the waveform's own keys are. AltGr counts
 * as neither: Windows reports it as Ctrl and Alt together, and it is how "[" and "]" are typed
 * on German, French and many other keyboards.
 */
export function withoutMod(e: Pressed): boolean {
  if (e.ctrlKey && e.altKey && !e.metaKey) return true;
  return !e.ctrlKey && !e.metaKey;
}

/** Whether a key press happened in a dialog: the window's shortcuts stay out of what is behind it. */
export function inDialog(target: unknown): boolean {
  const el = target as { closest?: (selector: string) => unknown } | null;
  return typeof el?.closest === 'function' && el.closest('[role="dialog"], [role="alertdialog"]') !== null;
}

const NAMES: Record<string, string> = { '=': '+', '-': '−', f1: 'F1' };

/** A command's first key as it is shown: ["Ctrl", "Shift", "S"]. */
export function keysOf(c: Command, mod: string): string[] | undefined {
  const k = c.keys?.[0];
  if (!k) return undefined;
  return [...(k.plain ? [] : [mod]), ...(k.shift === true ? ['Shift'] : []), NAMES[k.key] ?? k.key.toUpperCase()];
}

export interface Entry {
  title: string;
  hint?: string;
  group: string;
  keywords?: string[];
}

/**
 * The entries a query finds, best first: every word of the query must be in the title, the hint,
 * the group or a keyword. A title that starts with the query comes before one with a word that
 * does, and that before a match anywhere else; otherwise the order stays.
 */
export function filterEntries<T extends Entry>(items: T[], query: string): T[] {
  const words = query.toLowerCase().split(/\s+/).filter(Boolean);
  if (!words.length) return items;
  const q = words.join(' ');
  const scored: { item: T; score: number; at: number }[] = [];
  items.forEach((item, at) => {
    const title = item.title.toLowerCase();
    const all = `${title} ${(item.hint ?? '').toLowerCase()} ${item.group.toLowerCase()} ${(item.keywords ?? []).join(' ').toLowerCase()}`;
    if (!words.every((w) => all.includes(w))) return;
    const inTitle = words.every((w) => title.includes(w));
    const score = title.startsWith(q) ? 0 : inTitle && words.every((w) => title.split(/[^a-z0-9]+/).some((t) => t.startsWith(w))) ? 1 : inTitle ? 2 : 3;
    scored.push({ item, score, at });
  });
  return scored.sort((a, b) => a.score - b.score || a.at - b.at).map((s) => s.item);
}
