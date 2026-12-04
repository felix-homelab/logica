// What detection found, as the window words it (docs/development/ui.md): which finds already
// have a decoder, how sure a find is, which channel has which role, and the one line that sums a
// look up. No window code here, so it is tested on its own.

export interface Detection {
  protocolId: string;
  roles: Record<string, number | null | undefined>;
  settings: Record<string, string | number | boolean>;
  /** 0 to 1. */
  confidence: number;
  channels: number[];
}

export interface Bus<D extends Detection = Detection> {
  bus: { channels: number[]; reason: string };
  chosen: D[];
  alternatives: D[];
  rejections: { protocolId: string; because: string }[];
  unexplained: number[];
}

export interface DecoderLike {
  id: string;
  config: { protocol: string; roles: Record<string, number | null | undefined> };
}

/** A role's channels as one string: roles without a channel do not tell two decoders apart. */
const wiring = (roles: Record<string, number | null | undefined>): string =>
  JSON.stringify(
    Object.entries(roles)
      .filter((e): e is [string, number] => typeof e[1] === 'number')
      .sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0)),
  );

/** The decoder that already reads what a detection found: the same protocol on the same channels. */
export function decoderFor<T extends DecoderLike>(decoders: readonly T[], d: Detection): T | undefined {
  return decoders.find((x) => x.config.protocol === d.protocolId && wiring(x.config.roles) === wiring(d.roles));
}

/** The best finds that have no decoder yet, in the order detection gave them. */
export function fresh<D extends Detection>(buses: readonly Bus<D>[], decoders: readonly DecoderLike[]): D[] {
  return buses.flatMap((b) => b.chosen).filter((d) => !decoderFor(decoders, d));
}

/** "92 %". */
export const percent = (confidence: number): string => `${Math.round(Math.max(0, Math.min(1, confidence)) * 100)} %`;

/** How sure a find is, as a word: a number alone says little. */
export function sureness(confidence: number): 'Very likely' | 'Likely' | 'Possible' | 'Unlikely' {
  if (confidence >= 0.85) return 'Very likely';
  if (confidence >= 0.6) return 'Likely';
  if (confidence >= 0.35) return 'Possible';
  return 'Unlikely';
}

/** "SCL on CH1, SDA on CH2", in the protocol's role order when it is known, else by channel. */
export function rolesText(roles: Record<string, number | null | undefined>, specs?: readonly { key: string; label: string }[]): string {
  const wired = Object.entries(roles).filter((e): e is [string, number] => typeof e[1] === 'number');
  const rank = (key: string) => {
    const i = specs?.findIndex((s) => s.key === key) ?? -1;
    return i < 0 ? Infinity : i;
  };
  return wired
    .sort((a, b) => rank(a[0]) - rank(b[0]) || a[1] - b[1])
    .map(([key, ch]) => `${specs?.find((s) => s.key === key)?.label ?? key.toUpperCase()} on CH${ch}`)
    .join(', ');
}

/** "CH1", "CH1 and CH2", "CH1, CH2 and CH5". */
export function channelList(channels: readonly number[]): string {
  const names = [...channels].sort((a, b) => a - b).map((c) => `CH${c}`);
  return names.length <= 1 ? (names[0] ?? '') : `${names.slice(0, -1).join(', ')} and ${names.at(-1)}`;
}

/**
 * One line for what a look found: how many protocols on how many of the channels looked at, or
 * why none. `looked` is how many channels the look covered.
 */
export function headline(buses: readonly Bus[], looked: number): string {
  const chosen = buses.flatMap((b) => b.chosen);
  const on = `${looked} channel${looked === 1 ? '' : 's'}`;
  if (!chosen.length) {
    const why = buses.flatMap((b) => b.rejections)[0]?.because;
    const quiet = buses.length > 0 && buses.every((b) => b.unexplained.length === b.bus.channels.length && !b.rejections.length && !b.alternatives.length);
    return `No protocol was recognised on ${on}${quiet ? ': nothing changes on them' : why ? `: ${why}` : '.'}${quiet ? '.' : ''}`;
  }
  const explained = new Set(chosen.flatMap((d) => d.channels)).size;
  return `${chosen.length} protocol${chosen.length === 1 ? '' : 's'} found, on ${explained} of ${on}.`;
}
