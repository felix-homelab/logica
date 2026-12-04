// Looking for protocols (docs/development/ui.md): on every channel or on chosen ones, in the
// whole capture or a stretch of it. What was found stays in the store for the Protocols panel,
// with its evidence; "Find protocols" also adds a decoder for each find that has none.
import type { Output } from '@logica/api';
import { fresh } from '../detections.ts';
import { notify, run, setFound, type CaptureInfo } from '../store.ts';

export type Analysis = Output<'analysis.detect'>;
export type Found = Analysis['buses'][number]['chosen'][number];

/** Where to look: the channels (null for all) and the samples (null for the whole capture). */
export interface Scope {
  channels: number[] | null;
  range: [number, number] | null;
}

export const EVERYWHERE: Scope = { channels: null, range: null };

/** Adds the decoder a find describes: its protocol on its channels with its settings. */
export const addFound = (capture: string, d: Found) => run('decoder.add', { capture, protocol: d.protocolId, roles: d.roles, settings: d.settings });

/**
 * Looks for protocols in `scope`; with `add`, every best find without a decoder gets one.
 * Resolves with how many decoders were added.
 */
export async function lookFor(capture: CaptureInfo, scope: Scope, add: boolean): Promise<number> {
  const analysis = await run('analysis.detect', {
    capture: capture.id,
    ...(scope.channels ? { channels: scope.channels } : {}),
    ...(scope.range ? { from: scope.range[0], to: scope.range[1] } : {}),
  });
  if (!analysis) return 0;
  setFound({ capture: capture.id, ...scope, analysis });
  if (!add) return 0;
  const news = fresh(analysis.buses, capture.decoders);
  if (!news.length) {
    const rejected = analysis.buses.flatMap((b) => b.rejections);
    notify(
      'neutral',
      capture.decoders.length && analysis.buses.some((b) => b.chosen.length)
        ? 'Nothing new: every protocol found in these signals already has a decoder.'
        : `No protocol was recognised in these signals${rejected.length ? `: ${rejected[0]!.because}` : '.'}`,
    );
    return 0;
  }
  let added = 0;
  for (const d of news) if (await addFound(capture.id, d)) added++;
  return added;
}
