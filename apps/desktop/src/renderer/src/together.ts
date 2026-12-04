// Several analysers into one capture (docs/user/capture.md): what the others capture when they
// come along with the analyser being set up, what stands in the way, and the signal they are
// lined up by. No window code here, so it is tested on its own.
import { lengthFor, problems, type Caps, type Choice, type Length } from './captureplan.ts';

/** Another analyser that captures along. */
export interface Along {
  id: string;
  model: string;
  caps: Caps;
  /** What it was last set up with. */
  plan: Choice;
}

/**
 * What an analyser captures when it comes along: its own channels, mode and threshold, at the
 * rate of the capture (one capture has one rate), and without a trigger of its own, so that all
 * start together.
 */
export function alongPlan(main: Choice, own: Choice): Choice {
  return { ...own, rateHz: main.rateHz, trigger: null, title: main.title };
}

/**
 * The shortest capture that can be lined up by a shared signal, in seconds: the engine collects
 * 0.2 s of the signal on every analyser before it lines them up, and a capture that ends before
 * that has nothing in it.
 */
export const SHARED_MIN_SECONDS = 0.25;

/** The channel a shared signal is most likely on: one named SYNC, else the first one captured. */
export function sharedDefault(caps: Caps, channels: readonly number[]): number | null {
  const sync = channels.find((ch) => /^sync$/i.test(caps.channelNames[caps.channels.indexOf(ch)] ?? ''));
  return sync ?? channels[0] ?? null;
}

/**
 * What stands in the way of capturing `others` along with the main analyser: each one's own
 * problems at the capture's rate and length, named by analyser, and a shared signal on a channel
 * that is not captured. `shared` has the signal's channel per analyser id, or is null when the
 * analysers are lined up at their starts.
 */
export function togetherProblems(
  main: { id: string; plan: Choice },
  others: readonly Along[],
  length: Length,
  shared: Record<string, number | null | undefined> | null,
  rate: (sps: number) => string,
): string[] {
  const out: string[] = [];
  for (const o of others) {
    const plan = alongPlan(main.plan, o.plan);
    for (const p of problems(o.caps, plan, lengthFor(plan.mode, length), rate)) out.push(`${o.model}: ${p}`);
    if (lengthFor(plan.mode, length) !== length) out.push(`${o.model} captures in Buffer mode and cannot run until it is stopped; choose a duration.`);
  }
  if (shared && others.length) {
    if (!length.untilStopped && length.seconds < SHARED_MIN_SECONDS) {
      out.push(`Lining up by a shared signal needs a capture of at least ${SHARED_MIN_SECONDS * 1000} ms: that much of the signal is read before the analysers are lined up. Choose a longer duration.`);
    }
    const check = (id: string, model: string, channels: readonly number[]) => {
      const ch = shared[id];
      if (ch === null || ch === undefined) out.push(`Choose the channel of ${model} the shared signal is on.`);
      else if (!channels.includes(ch)) out.push(`${model} does not capture channel ${ch}, where the shared signal is; switch the channel on or choose another.`);
    };
    check(main.id, 'this analyser', main.plan.channels);
    for (const o of others) check(o.id, o.model, o.plan.channels);
  }
  return out;
}

/** The `align` of capture.start: the shared signal's channel for every analyser, or nothing. */
export function alignInput(ids: readonly string[], shared: Record<string, number | null | undefined> | null): Record<string, number> | undefined {
  if (!shared || ids.length < 2) return undefined;
  const out: Record<string, number> = {};
  for (const id of ids) {
    const ch = shared[id];
    if (ch === null || ch === undefined) return undefined;
    out[id] = ch;
  }
  return out;
}
