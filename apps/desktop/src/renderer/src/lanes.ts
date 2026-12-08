// Which channels belong together (docs/development/ui.md): a decoder's channels sit side by side
// under its name, and channels no decoder uses come last. blocks.ts turns the groups into the
// waveform's rows. Also how a packet's data frames join into one string. No window code here, so
// it is tested on its own.

export type DataFormat = 'ascii' | 'hex' | 'decimal' | 'binary';

export interface LaneChannel {
  index: number;
  name: string;
  hidden: boolean;
  colour?: string | null;
  /** The group the person put it in ("Address bus"), if any. */
  group?: string | null;
}

export interface LaneDecoder {
  id: string;
  config: {
    name: string;
    roles: Record<string, number | null | undefined>;
    /** The decoder it reads instead of channels (a stacked decoder), by id. */
    input?: string | null | undefined;
    dataFormat?: DataFormat | undefined;
    packetLine?: boolean | undefined;
  };
  /** Channels its data frames are drawn under. */
  lanes: number[];
  /** Its channels in the protocol's role order (SPI: CLK, CS, MOSI, MISO). */
  channels?: number[];
}

export interface Group<C, D> {
  /** The decoder the group is named after. */
  decoder: D;
  /** Its channels in the protocol's role order (hidden ones too). */
  channels: C[];
  /**
   * Decoders on channels of this group only (a second decoder on the same wires) and decoders
   * that read one of the group's decoders (SPI flash on SPI).
   */
  extra: D[];
}

export interface Grouping<C, D> {
  groups: Group<C, D>[];
  /** Channels no decoder uses. */
  other: C[];
  /** Decoders on none of the capture's channels. */
  loose: D[];
}

const used = (d: LaneDecoder): number[] => Object.values(d.config.roles).filter((x): x is number => typeof x === 'number');

/** The role a decoder gives a channel, as written on screen: "SDA", "MOSI". */
export function roleOf(d: LaneDecoder, channel: number): string | null {
  const e = Object.entries(d.config.roles).find(([, ch]) => ch === channel);
  return e ? e[0].toUpperCase() : null;
}

/**
 * Groups channels by the decoders that use them. A channel belongs to the first decoder that uses
 * it. Inside a group the channels follow the protocol's role order (SPI: CLK, CS, MOSI, MISO),
 * whatever wires they were on; the groups follow the capture's channel order. A decoder that
 * reads another decoder is in that decoder's group.
 */
export function groupChannels<C extends LaneChannel, D extends LaneDecoder>(channels: C[], decoders: D[]): Grouping<C, D> {
  const owner = new Map<number, Group<C, D>>();
  const groups: Group<C, D>[] = [];
  const loose: D[] = [];
  const stacked = decoders.filter((d) => typeof d.config.input === 'string');
  for (const d of decoders) {
    if (stacked.includes(d)) continue;
    const wires = new Set(used(d));
    const order = d.channels ?? [];
    const rank = (c: C) => (order.includes(c.index) ? order.indexOf(c.index) : order.length);
    // a stable sort: channels the order does not name keep the capture's order, at the end
    const own = channels.filter((c) => wires.has(c.index) && !owner.has(c.index)).sort((a, b) => rank(a) - rank(b));
    if (own.length) {
      const g: Group<C, D> = { decoder: d, channels: own, extra: [] };
      groups.push(g);
      for (const c of own) owner.set(c.index, g);
      continue;
    }
    const host = [...wires].map((w) => owner.get(w)).find((g) => g !== undefined);
    if (host) host.extra.push(d);
    else loose.push(d);
  }
  // after the decoders on the wires, so that it finds the one it reads whatever the order; a
  // decoder that reads a stacked one waits for it
  let waiting = stacked;
  while (waiting.length) {
    const later: D[] = [];
    for (const d of waiting) {
      const host = groups.find((g) => [g.decoder, ...g.extra].some((x) => x.id === d.config.input));
      if (host) host.extra.push(d);
      else later.push(d);
    }
    if (later.length === waiting.length) break;
    waiting = later;
  }
  // what it reads is on no channel of the capture, or is not there
  if (waiting.length) loose.push(...waiting);
  const position = new Map(channels.map((c, i) => [c.index, i]));
  const first = (g: Group<C, D>) => Math.min(...g.channels.map((c) => position.get(c.index)!));
  groups.sort((a, b) => first(a) - first(b));
  return { groups, other: channels.filter((c) => !owner.has(c.index)), loose };
}

/**
 * What `channel.group` is asked to put channel `index` into the group `name`, or with an empty
 * name out of its group: the group and all its channels afterwards (none removes the group).
 * Null when nothing changes.
 */
export function regroup(channels: readonly LaneChannel[], index: number, name: string): { group: string; channels: number[] } | null {
  const c = channels.find((x) => x.index === index);
  const old = c?.group ?? '';
  const next = name.trim();
  if (!c || old === next) return null;
  const members = (group: string) => channels.filter((x) => x.group === group && x.index !== index).map((x) => x.index);
  return next ? { group: next, channels: [...members(next), index].sort((a, b) => a - b) } : { group: old, channels: members(old) };
}

/** A virtual analog channel, as far as the rows need it (ADR 0010). */
export interface LaneAnalog {
  id: string;
  /** `height`: its row in pixels, when the person set one. */
  config: { name: string; height?: number | undefined };
}

/** Data frames next to each other in one packet on one channel: one string in the text row. */
export function runs<F extends { start: number; end: number; packet: number; lane: number; text?: string | null }>(frames: F[]): F[][] {
  const out: F[][] = [];
  const sorted = frames.filter((f) => f.text !== null && f.text !== undefined).sort((a, b) => a.lane - b.lane || a.start - b.start);
  for (const f of sorted) {
    const last = out.at(-1);
    const prev = last?.at(-1);
    if (last && prev && prev.packet === f.packet && prev.lane === f.lane) last.push(f);
    else out.push([f]);
  }
  return out;
}

/** The values of a run as one string: ASCII runs together, the other formats with spaces. */
export function joinRun(texts: string[], format: DataFormat): string {
  return format === 'ascii' ? texts.join('') : texts.join(' ');
}
