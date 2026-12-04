// Looking for protocols (docs/development/ui.md): on every channel or on chosen ones, in the
// whole capture or a stretch of it. What was found stays in the store for the Protocols panel,
// with its evidence. Looking adds no decoder: the person adds the finds they agree with.
import type { Output } from '@logica/api';
import { run, setFound, type CaptureInfo } from '../store.ts';

export type Analysis = Output<'analysis.detect'>;
export type Found = Analysis['buses'][number]['chosen'][number];

/** Where to look: the channels (null for all) and the samples (null for the whole capture). */
export interface Scope {
  channels: number[] | null;
  range: [number, number] | null;
}

/** What the window says while a look runs; also how a running look is recognised. */
export const LOOKING = 'Looking at the signals…';

export const EVERYWHERE: Scope = { channels: null, range: null };

/** Adds the decoder a find describes: its protocol on its channels with its settings. */
export const addFound = (capture: string, d: Found) => run('decoder.add', { capture, protocol: d.protocolId, roles: d.roles, settings: d.settings });

/**
 * Looks for protocols in `scope` and keeps what was found for the Protocols panel. Nothing is
 * decoded by this: a find becomes a decoder when the person adds it.
 */
export async function lookFor(capture: CaptureInfo, scope: Scope): Promise<void> {
  const analysis = await run('analysis.detect', {
    capture: capture.id,
    ...(scope.channels ? { channels: scope.channels } : {}),
    ...(scope.range ? { from: scope.range[0], to: scope.range[1] } : {}),
  });
  if (analysis) setFound({ capture: capture.id, ...scope, analysis });
}
