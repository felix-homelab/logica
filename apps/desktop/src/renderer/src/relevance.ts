// Which engine events each part of the window needs (docs/architecture.md events). Reading again only on these
// keeps the window calm: the person's own panning sends view.set many times a second, and must not
// reset the decoded table or reload the activity feed.

export interface EngineEvent {
  event: string;
  capture?: string;
  decoder?: string;
  /** analog.updated: the virtual analog channel. */
  analog?: string;
  actor?: string;
  /** capture.progress and capture.done: samples per channel so far. */
  samples?: number;
  /** firmware.progress: the device, what is being done, and the bytes written of all it writes. */
  device?: string;
  step?: string;
  done?: number;
  total?: number;
}

/** The session summary: anything recorded, captures, leases; views only from others. */
export const sessionNeeds = (e: EngineEvent): boolean =>
  ['state.changed', 'capture.done', 'capture.limit', 'lease.changed', 'device.disconnected'].includes(e.event) ||
  (e.event === 'view.changed' && e.actor !== 'user');

/**
 * The session summary again, but not at once: a live capture reports progress and decodes about 20
 * times a second, and the summary (length, problem counts) needs a few updates a second. Changes a
 * person or agent makes also send state.changed, so nothing waits on this.
 */
export const sessionLiveNeeds = (e: EngineEvent): boolean =>
  e.event === 'capture.progress' || e.event === 'decoder.updated' || e.event === 'analog.updated';

/** A capture's waveform data: its decoders and the end of its recording. */
export const waveformNeeds = (e: EngineEvent, capture: string): boolean =>
  (e.event === 'decoder.updated' || e.event === 'capture.done') && e.capture === capture;

/** A capture's virtual analog values: any of its channels, and the end of its recording. */
export const analogNeeds = (e: EngineEvent, capture: string): boolean =>
  (e.event === 'analog.updated' || e.event === 'capture.done') && e.capture === capture;

/** A decoder's table: that decoder, or any decoder of the capture when none is chosen. */
export const tableNeeds = (e: EngineEvent, capture: string, decoder: string | null): boolean =>
  e.event === 'decoder.updated' && e.capture === capture && (!decoder || e.decoder === decoder);

/** The activity feed: every recorded command, undo and redo. */
export const activityNeeds = (e: EngineEvent): boolean => e.event === 'command.executed';

/**
 * What the window says when the engine warns that a running capture nears the end of memory or
 * disk, or ends it there (ADR 0018); the engine's sentence says what, how much is left and what to
 * do. Null for every other event.
 */
export function captureLimit(e: { event: string; stage?: string; message?: string }): string | null {
  if (e.event !== 'capture.limit' || !e.message) return null;
  return e.message.trim();
}

/**
 * Why a capture failed, when that is what the event says, as a sentence for the person; null
 * otherwise. A capture started without waiting has no command left to fail when its device
 * gives up before the first data: the engine says so in the activity, with no history entry.
 * One that failed after data arrived ends with `capture.done` and its `failure`; the data is
 * kept, and the sentence says so. (`capture.done` with no samples is the first case again.)
 */
export function captureFailure(e: {
  event: string;
  command?: string;
  entry?: unknown;
  summary?: string;
  samples?: number;
  failure?: string;
}): string | null {
  const sentence = (why: string) => `${why.trim()}${/[.!?]$/.test(why.trim()) ? '' : '.'}`;
  if (e.event === 'capture.done' && e.failure && (e.samples ?? 0) > 0) {
    return `The capture failed: ${sentence(e.failure)} What arrived until then is kept.`;
  }
  if (e.event !== 'command.executed' || e.command !== 'capture.start' || (e.entry !== null && e.entry !== undefined)) return null;
  const m = /^the capture \S+ failed: (.+)$/s.exec(e.summary ?? '');
  if (!m) return null;
  return `The capture failed: ${sentence(m[1]!)}`;
}
