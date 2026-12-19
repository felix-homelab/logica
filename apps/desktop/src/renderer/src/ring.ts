/**
 * A ring capture (ADR 0018): a Stream capture until stopped that keeps only its newest part, so it
 * can run on without filling memory or disk. The engine drops the oldest samples while it runs.
 */
export interface Keep {
  on: boolean;
  seconds: number;
}

export const DEFAULT_KEEP: Keep = { on: false, seconds: 60 };

/** What `capture.start` gets: `keep` only for a Stream capture until stopped with keeping on. */
export function keepInput(mode: string, untilStopped: boolean, keep: Keep | undefined): { keep?: { seconds: number } } {
  if (mode !== 'stream' || !untilStopped || !keep?.on || !(keep.seconds > 0) || !Number.isFinite(keep.seconds)) return {};
  return { keep: { seconds: keep.seconds } };
}

/** The note under the setting, saying what keeping means. */
export function keepText(seconds: number): string {
  return `Older samples are dropped while it runs, so only the newest ${seconds} s (and up to 0.2 s more) are kept and it can run for days. Times still count from the start.`;
}
