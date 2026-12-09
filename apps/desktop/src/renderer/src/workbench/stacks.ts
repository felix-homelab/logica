// Decoders on decoders (ADR 0015, docs/development/ui.md): which stacked protocols can read each
// decoder of a capture, and whether its data reads as them. The engine answers that
// (`decoder.stacks`); it is asked again when what a decoder decoded has changed. A stacked decoder
// is added from the decoder it reads, never by this file on its own.
import { useEffect, useState } from 'react';
import { client } from '../bridge.ts';
import { inspect, run, type CaptureInfo } from '../store.ts';

import { stacksKey, type StackOption } from '../stackoptions.ts';

export { suggested, type StackOption } from '../stackoptions.ts';

/** How long a decode has to stay as it is before the engine is asked: a running capture changes it all the time. */
const SETTLE_MS = 300;

/** The stacked protocols that can read each decoder of the capture, by the decoder's id. */
export function useStacks(capture: CaptureInfo): Record<string, StackOption[]> {
  const [known, setKnown] = useState<Record<string, { key: string; stacks: StackOption[] }>>({});
  const keys = capture.decoders.map((d) => stacksKey(d, capture.decoders));
  const all = keys.join('\n');
  useEffect(() => {
    let alive = true;
    const stale = capture.decoders.filter((d, i) => known[d.id]?.key !== keys[i]);
    if (!stale.length) return;
    const timer = setTimeout(() => {
      void Promise.all(
        stale.map(async (d) => {
          const key = stacksKey(d, capture.decoders);
          try {
            return [d.id, { key, stacks: (await client.run('decoder.stacks', { capture: capture.id, decoder: d.id })).stacks }] as const;
          } catch {
            // the decoder went while the question was on its way: it has no options
            return [d.id, { key, stacks: [] }] as const;
          }
        }),
      ).then((answers) => alive && setKnown((old) => ({ ...old, ...Object.fromEntries(answers) })));
    }, SETTLE_MS);
    return () => {
      alive = false;
      clearTimeout(timer);
    };
    // `all` stands for the decoders: it changes exactly when an answer is out of date
  }, [capture.id, all]);
  return Object.fromEntries(capture.decoders.map((d) => [d.id, known[d.id]?.stacks ?? []]));
}

/** Adds the stacked decoder an option describes on the decoder it was found in, and opens it. */
export async function addStack(capture: string, decoder: string, o: StackOption): Promise<void> {
  const r = await run('decoder.add', { capture, protocol: o.protocol, input: decoder, settings: o.settings });
  if (r) inspect({ kind: 'decoder', id: r.decoder.id });
}
