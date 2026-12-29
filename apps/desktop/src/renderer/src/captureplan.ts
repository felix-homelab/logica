// Planning a capture from one or several devices at once (the analyser panel, docs/development/ui.md): the
// rates the devices share, each device's settings and what they come to, and what is wrong with
// them. The checks say what the engine's own check (Capabilities::check in crates/core/src/device.rs)
// would, so problems show while choosing, not after pressing start. No imports: the unit tests load
// this file in plain Node.

/**
 * The capture a new one takes the place of, under the setting "A new capture replaces the one in
 * front": the capture in front, when it came from an analyser, is finished and was never saved to
 * a file. Work the person chose to keep (a saved capture, an opened file) is never closed for
 * them, and neither is a capture that is still running.
 */
export function captureToReplace(
  mode: 'tab' | 'replace',
  front: { id: string; source: { kind: string }; path?: string | null; state: string } | undefined,
): string | null {
  if (mode !== 'replace' || !front) return null;
  if (front.source.kind !== 'device' || front.path || front.state === 'capturing') return null;
  return front.id;
}

export type Mode = 'buffer' | 'stream';

/** What a device offers (the engine's `Capabilities`). */
export interface Caps {
  channels: number[];
  channelNames: string[];
  ratesHz: number[];
  limits: { maxChannels: number; maxRateHz: number; modes?: ('buffer' | 'stream')[]; maxSamples?: number | null }[];
  maxSamples?: number | null;
  modes: Mode[];
  threshold?: [number, number, number] | null;
  /** Hardware trigger levels; 0 or absent when the device has no trigger. */
  triggerLevels?: number;
}

/** A hardware trigger: levels in order and, for Buffer, where it sits in the capture. */
export interface TriggerChoice {
  levels: TriggerLevel[];
  /** Percent of the length before the trigger; the device default (1 %) when absent. */
  positionPercent?: number;
}

/** The threshold the DLA's driver takes when none is chosen; no other device has one yet. */
export const DEFAULT_THRESHOLD_VOLTS = 1.6;

/** What the person chose for one device. */
export interface Choice {
  channels: number[];
  rateHz: number;
  mode: Mode;
  thresholdVolts: number | null;
  /** The trigger, or null to start at once. */
  trigger: TriggerChoice | null;
  title: string;
}

/** The kinds of edge a trigger can wait for. */
export type TriggerKind = 'low' | 'high' | 'rising' | 'falling' | 'change';

/** One condition of a trigger level. */
export interface TriggerCondition {
  channel: number;
  kind: TriggerKind;
}

/** One level: conditions that must all hold, how often, and whether it keeps triggering. */
export interface TriggerLevel {
  conditions: TriggerCondition[];
  count: number;
  continuous: boolean;
}

/** How long every device captures. */
export interface Length {
  untilStopped: boolean;
  seconds: number;
}

/** How many times a trigger step can be asked to happen before the next one: the count is one byte. */
export const TRIGGER_COUNT_MAX = 255;

/**
 * How long a device's own count has to be, at the rate asked for, before the window stops saying
 * that it ends "until I stop it": past a day the person stops it first.
 */
export const UNTIL_STOPPED_SECONDS = 86_400;

/**
 * The most samples per channel the engine's capture store holds (2^53, one fewer here so that it is
 * a safe integer). "Until I stop it" asks for this where the device sets no limit, so that nothing
 * but the person ends it (a day at 100 MS/s would be a limit nobody chose).
 */
export const MOST_SAMPLES = Number.MAX_SAFE_INTEGER;

const sameRate = (a: number, b: number) => Math.abs(a - b) <= Math.max(a, b) * 1e-9;

/**
 * The slowest rate the window offers, in samples per second. Slower captures are possible in the
 * engine (and through the command line and agents), but the window leaves them out: at low rates
 * a capture of any length is a thin line of samples, and a Stream is best kept at rates where the
 * link and the analyser's own counting are tested.
 */
export const MIN_OFFERED_RATE_HZ = 50e6;

/**
 * The rates the window offers for a device: those from 50 MS/s up. A device that offers nothing
 * that fast keeps all its rates, so that it can still capture.
 */
export function offeredRates(ratesHz: number[]): number[] {
  const fast = ratesHz.filter((r) => r >= MIN_OFFERED_RATE_HZ * (1 - 1e-9));
  return fast.length > 0 ? fast : ratesHz;
}

/** What a device offers, with the rates cut to those the window offers. */
export function offeredCaps<T extends { ratesHz: number[] }>(c: T): T {
  const ratesHz = offeredRates(c.ratesHz);
  return ratesHz.length === c.ratesHz.length ? c : { ...c, ratesHz };
}

/**
 * A remembered choice with a rate the device no longer offers (the window once offered slower
 * ones) moved to the lowest rate it offers now; any other choice is returned as it is.
 */
export function withOfferedRate(choice: Choice, c: Caps): Choice {
  if (c.ratesHz.some((r) => sameRate(r, choice.rateHz)) || c.ratesHz.length === 0) return choice;
  return { ...choice, rateHz: Math.min(...c.ratesHz) };
}

/** The rates every device offers, ascending; empty when they share none. */
export function commonRates(all: Caps[]): number[] {
  if (all.length === 0) return [];
  const [first, ...rest] = all;
  return [...(first?.ratesHz ?? [])].filter((r) => rest.every((c) => c.ratesHz.some((x) => sameRate(x, r)))).sort((a, b) => a - b);
}

/** "CH0 TX" when the device names the channel, else "CH0". */
export function channelLabel(c: Caps, ch: number): string {
  const name = c.channelNames[c.channels.indexOf(ch)];
  return name && name !== `CH${ch}` ? `CH${ch} ${name}` : `CH${ch}`;
}

/** The limit that applies with `n` channels enabled in `mode`: the first one that covers them. */
function limitFor(c: Caps, n: number, mode: 'buffer' | 'stream') {
  return c.limits.find((l) => n <= l.maxChannels && (!l.modes?.length || l.modes.includes(mode)));
}

/** The fastest rate the device allows with `n` channels enabled. */
function maxRate(c: Caps, n: number, mode: 'buffer' | 'stream'): number {
  return limitFor(c, n, mode)?.maxRateHz ?? Infinity;
}

/**
 * The most channels the device allows at `rateHz` in `mode`: all of them when it limits no rate
 * in that mode, 0 when no number of channels reaches the rate.
 */
export function mostChannels(c: Caps, rateHz: number, mode: 'buffer' | 'stream'): number {
  const limits = c.limits.filter((l) => !l.modes?.length || l.modes.includes(mode));
  if (limits.length === 0) return c.channels.length;
  return Math.max(0, ...limits.filter((l) => l.maxRateHz >= rateHz).map((l) => Math.min(l.maxChannels, c.channels.length)));
}

/** What a rate in the list says when it is too fast for `n` enabled channels; null when it is not. */
export function rateNote(c: Caps, n: number, rateHz: number, mode: 'buffer' | 'stream'): string | null {
  if (rateHz <= maxRate(c, n, mode)) return null;
  const most = mostChannels(c, rateHz, mode);
  return most === 0 ? 'not in this mode' : `max ${most} channel${most === 1 ? '' : 's'}`;
}

/**
 * The most samples per channel one capture can have with `n` channels enabled in `mode`, and
 * whether the channels decide it (a memory they share); null when the device sets no limit.
 */
export function mostSamples(c: Caps, n: number, mode: 'buffer' | 'stream'): { samples: number; byChannels: boolean } | null {
  const shared = limitFor(c, Math.max(1, n), mode)?.maxSamples ?? null;
  if (shared !== null && (c.maxSamples == null || shared <= c.maxSamples)) return { samples: shared, byChannels: true };
  return c.maxSamples != null ? { samples: c.maxSamples, byChannels: false } : null;
}

/** A length as the mode takes it: only a Stream runs until it is stopped. */
export function lengthFor(mode: 'buffer' | 'stream', length: Length): Length {
  return mode === 'stream' || !length.untilStopped ? length : { ...length, untilStopped: false };
}

/**
 * A first choice for a device: every channel, and for a streaming device its lowest rate that the
 * connection keeps up with for those channels (live data has to keep up); a buffering device its
 * fastest rate for those channels.
 */
export function defaultChoice(c: Caps, model: string): Choice {
  const stream = c.modes.includes('stream');
  const channels = [...c.channels];
  const mode = stream ? 'stream' : (c.modes[0] ?? 'buffer');
  const allowed = c.ratesHz.filter((r) => r <= maxRate(c, channels.length, mode));
  const rateHz = (stream ? (allowed[0] ?? c.ratesHz[0]) : (allowed.at(-1) ?? c.ratesHz[0])) ?? 1e6;
  return { channels, rateHz, mode, thresholdVolts: null, trigger: null, title: titleFor(model) };
}

/** "Live: Bench" for "Virtual analyser: Bench"; other devices by their model. */
export function titleFor(model: string): string {
  return `Live: ${model.replace(/^Virtual analyser: /, '')}`;
}

/**
 * How long a capture "until I stop it" can run at most, in seconds, when the device's sample
 * count ends it before a day is over; null when it does not (the person stops it first, or the
 * device sets no count: Logica's own capture design has none, the engine's store holds 2^53).
 */
export function untilStoppedLimit(c: Caps, rateHz: number): number | null {
  if (c.maxSamples == null || !(rateHz > 0)) return null;
  const most = c.maxSamples / rateHz;
  return most < UNTIL_STOPPED_SECONDS ? most : null;
}

/** What the dialog says of a capture that runs until it is stopped, with the device's count if that ends it first. */
export function untilStoppedText(c: Caps, rateHz: number): string {
  const limit = untilStoppedLimit(c, rateHz);
  return limit === null
    ? 'The capture runs until you stop it.'
    : `The capture runs until you stop it, for ${longTime(limit)} at most: that is as far as this device counts at this rate.`;
}

/** "3 h 3 min", "45 min", "90 s": a long time as people say it. */
export function longTime(s: number): string {
  if (s < 120) return `${Math.round(s)} s`;
  const minutes = Math.floor(s / 60);
  if (minutes < 120) return `${minutes} min`;
  const rest = minutes % 60;
  return rest ? `${Math.floor(minutes / 60)} h ${rest} min` : `${Math.floor(minutes / 60)} h`;
}

/** Samples per channel the choice comes to. */
export function samplesFor(c: Caps, rateHz: number, length: Length): number {
  if (length.untilStopped) return c.maxSamples ?? MOST_SAMPLES;
  return Math.max(1, Math.round(length.seconds * rateHz));
}

/** What stands in the way of capturing with this choice, one sentence each; empty when nothing does. */
export function problems(c: Caps, choice: Choice, length: Length, rate: (sps: number) => string): string[] {
  const out: string[] = [];
  const n = choice.channels.length;
  if (n === 0) out.push('Choose at least one channel.');
  if (choice.title.trim() === '') out.push('Give the capture a name.');
  if (!length.untilStopped && !(length.seconds > 0)) out.push('Choose a length above zero seconds.');
  if (!c.ratesHz.some((r) => sameRate(r, choice.rateHz))) {
    out.push(`${rate(choice.rateHz)} is not a rate this device offers; it offers ${c.ratesHz.map(rate).join(', ')}.`);
  } else if (n > 0 && choice.rateHz > maxRate(c, n, choice.mode)) {
    const most = mostChannels(c, choice.rateHz, choice.mode);
    const advice = most === 0 ? 'Choose a lower rate.' : `Choose at most ${most} channel${most === 1 ? '' : 's'} or a lower rate.`;
    out.push(`${rate(choice.rateHz)} is not available with ${n} channel${n === 1 ? '' : 's'}; the most is ${rate(maxRate(c, n, choice.mode))}. ${advice}`);
  }
  if (!c.modes.includes(choice.mode)) out.push('This device cannot capture in that mode.');
  const most = mostSamples(c, n, choice.mode);
  if (most && !length.untilStopped && length.seconds > 0 && samplesFor(c, choice.rateHz, length) > most.samples) {
    const longest = seconds(most.samples / choice.rateHz);
    out.push(
      most.byChannels
        ? `With ${n} channel${n === 1 ? '' : 's'} this device holds at most ${most.samples.toLocaleString('en-US')} samples per channel, ${longest} at this rate. Choose a shorter length, a lower rate or fewer channels${c.modes.includes('stream') && choice.mode === 'buffer' ? ', or Stream' : ''}.`
        : `This device holds at most ${most.samples.toLocaleString('en-US')} samples per channel, ${longest} at this rate. Choose a shorter length or a lower rate.`,
    );
  }
  if (choice.thresholdVolts !== null) {
    const t = c.threshold;
    if (!t) out.push('This device has no adjustable threshold.');
    else if (!(choice.thresholdVolts >= t[0] && choice.thresholdVolts <= t[1])) out.push(`The threshold must be between ${t[0]} V and ${t[1]} V.`);
  }
  if (choice.trigger) {
    const most = c.triggerLevels ?? 0;
    const t = choice.trigger;
    if (most === 0) out.push('This device has no hardware trigger; capture without one and search the capture instead.');
    else if (t.levels.length > most) out.push(`This device's trigger has at most ${most} level${most === 1 ? '' : 's'}; this one has ${t.levels.length}.`);
    if (t.levels.length === 0) out.push('Add at least one trigger level.');
    if (t.levels.some((l) => l.conditions.length === 0)) out.push('Each trigger level needs at least one condition.');
    if (t.levels.some((l) => !(Number.isInteger(l.count) && l.count >= 1 && l.count <= TRIGGER_COUNT_MAX))) {
      out.push(`A trigger step happens a whole number of times, from 1 to ${TRIGGER_COUNT_MAX}.`);
    }
    if (t.positionPercent !== undefined && !(t.positionPercent > 0 && t.positionPercent < 100)) {
      out.push('The trigger position must be above 0 % and below 100 %.');
    }
  }
  return out;
}

function seconds(s: number): string {
  // the same four significant digits as format.time(), which shows this duration elsewhere
  if (s >= 1) return `${Number(s.toPrecision(4))} s`;
  if (s >= 1e-3) return `${Number((s * 1e3).toPrecision(4))} ms`;
  return `${Number((s * 1e6).toPrecision(4))} µs`;
}

/** The `device.configure` input for a choice. */
export function configFor(c: Caps, choice: Choice, length: Length) {
  return {
    channels: [...choice.channels].sort((a, b) => a - b),
    sampleRateHz: choice.rateHz,
    samples: samplesFor(c, choice.rateHz, length),
    mode: choice.mode,
    ...(choice.thresholdVolts !== null ? { thresholdVolts: choice.thresholdVolts } : {}),
    ...(choice.trigger
      ? {
          trigger: {
            levels: choice.trigger.levels,
            // a Stream starts at its trigger, so only a Buffer carries a position
            ...(choice.mode === 'buffer' && choice.trigger.positionPercent !== undefined
              ? { positionPercent: choice.trigger.positionPercent }
              : {}),
          },
        }
      : {}),
  };
}

/**
 * For devices captured into one capture: the channel on each that most likely carries a signal
 * they share, by a name every one of them gives a channel (a clock or sync line first), or null
 * when they name none alike.
 */
export function guessShared(all: Caps[]): number[] | null {
  if (all.length < 2) return null;
  const named = (c: Caps) => c.channels.map((ch, i) => ({ ch, name: (c.channelNames[i] ?? '').trim() })).filter((x) => x.name && x.name !== `CH${x.ch}`);
  const first = named(all[0]!);
  const common = first.filter((x) => all.every((c) => named(c).some((y) => y.name === x.name)));
  const pick = common.find((x) => /sync|ref/i.test(x.name)) ?? common.find((x) => /clk|clock/i.test(x.name)) ?? common[0];
  if (!pick) return null;
  return all.map((c) => named(c).find((y) => y.name === pick.name)!.ch);
}

/** "Live: Bench + Second" for one capture from several devices. */
export function togetherTitle(models: string[]): string {
  return `Live: ${models.map((m) => m.replace(/^Virtual analyser: /, '')).join(' + ')}`;
}

/**
 * What stands in the way of capturing several devices into one capture, beyond each device's own
 * problems: they need a rate in common, and when lined up by a shared signal, each captures the
 * channel it is on.
 */
/** A problem with capturing several devices as one, and the device it is about (index), if one. */
export interface TogetherIssue {
  text: string;
  /** The rate the devices share, or the signal that lines them up. */
  topic: 'rate' | 'signal';
  device: number | null;
}

export function togetherIssues(
  devices: { model: string; caps: Caps; choice: Choice }[],
  align: number[] | null,
  label: (c: Caps, ch: number) => string,
): TogetherIssue[] {
  const out: TogetherIssue[] = [];
  if (commonRates(devices.map((d) => d.caps)).length === 0) {
    out.push({ text: 'These devices share no sample rate, so they cannot be one capture; capture them each into a tab instead.', topic: 'rate', device: null });
  }
  if (align) {
    devices.forEach((d, k) => {
      const ch = align[k];
      if (ch === undefined || !d.caps.channels.includes(ch)) out.push({ text: `Choose the channel of ${d.model} that sees the shared signal.`, topic: 'signal', device: null });
      else if (!d.choice.channels.includes(ch)) out.push({ text: `${d.model}: capture ${label(d.caps, ch)} too; the capture is lined up by it.`, topic: 'signal', device: k });
    });
  }
  return out;
}

export function togetherProblems(
  devices: { model: string; caps: Caps; choice: Choice }[],
  align: number[] | null,
  label: (c: Caps, ch: number) => string,
): string[] {
  return togetherIssues(devices, align, label).map((i) => i.text);
}

// The dialog's steps. They follow what is chosen: the devices first, then how and how long to
// capture, how to line the devices up when they go into one capture, then one step per chosen
// device (its channels, rate, mode), then a check of everything with the start. Without a device
// chosen there is only the first step.

export type StepId = 'devices' | 'capture' | 'lineup' | 'review' | `device:${string}`;

export interface Step {
  id: StepId;
  /** Short, for the step bar and the "Next" button. */
  label: string;
}

/** A device's name without what every virtual analyser's name starts with. */
export function shortModel(model: string): string {
  return model.replace(/^Virtual analyser: /, '');
}

export function captureSteps(devices: { id: string; model: string }[], options: { lineUp?: boolean } = {}): Step[] {
  if (devices.length === 0) return [{ id: 'devices', label: 'Devices' }];
  // two devices of the same model are told apart by their place in the list
  const seen = new Map<string, number>();
  for (const d of devices) seen.set(d.model, (seen.get(d.model) ?? 0) + 1);
  const nth = new Map<string, number>();
  const perDevice: Step[] = devices.map((d) => {
    const n = (nth.get(d.model) ?? 0) + 1;
    nth.set(d.model, n);
    const name = shortModel(d.model);
    return { id: `device:${d.id}`, label: (seen.get(d.model) ?? 0) > 1 ? `${name} ${n}` : name };
  });
  const lineUp: Step[] = options.lineUp && devices.length > 1 ? [{ id: 'lineup', label: 'Line up' }] : [];
  return [{ id: 'devices', label: 'Devices' }, { id: 'capture', label: 'Capture' }, ...lineUp, ...perDevice, { id: 'review', label: 'Check and start' }];
}

/** The step to show: the one asked for while it exists, else the first (a device was unpicked). */
export function currentStep(steps: Step[], wanted: StepId): number {
  const i = steps.findIndex((s) => s.id === wanted);
  return i < 0 ? 0 : i;
}
