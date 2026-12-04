// The waveform's rows as blocks (docs/development/ui.md). There is no label column: every channel
// is its own block with a gap around it, and the channels a decoder reads form one group with the
// decoder's name on top and what it read in a band under the channel the data is on. Virtual
// analog channels come last. No window code here, so it is tested on its own.
import { groupChannels, roleOf, type LaneAnalog, type LaneChannel, type LaneDecoder } from './lanes.ts';

/** How many colours the channel palette has (`--ch-0` to `--ch-7`); it repeats after them. */
export const PALETTE = 8;

export interface Sizes {
  /** Space between two blocks, and above the first. */
  gap: number;
  /** A group's header with the decoder's name. */
  header: number;
  /** One digital channel. */
  channel: number;
  /** One line of decoded data. */
  band: number;
  /** A virtual analog channel, unless it has a height of its own. */
  analog: number;
}

export const SIZES: Sizes = { gap: 7, header: 22, channel: 50, band: 28, analog: 96 };
/** A virtual analog channel's row is never shorter or taller than this (the engine's limits). */
export const ANALOG_MIN = 40;
export const ANALOG_MAX = 800;

/** A row height for a virtual analog channel: whole pixels within the limits. */
export const analogHeight = (h: number): number => Math.max(ANALOG_MIN, Math.min(ANALOG_MAX, Math.round(h)));

/**
 * The height a key gives a virtual analog channel's row when its lower edge has the focus: the
 * arrows by 8 pixels (32 with Shift), Home and End the limits; null for other keys.
 */
export function analogHeightForKey(h: number, key: string, shift: boolean): number | null {
  const step = shift ? 32 : 8;
  switch (key) {
    case 'ArrowDown':
      return analogHeight(h + step);
    case 'ArrowUp':
      return analogHeight(h - step);
    case 'Home':
      return ANALOG_MIN;
    case 'End':
      return ANALOG_MAX;
    default:
      return null;
  }
}

/** A channel is never shorter or taller than this; between the two it fills the room there is. */
export const CHANNEL_MIN = 50;
export const CHANNEL_MAX = 84;

export interface Line {
  kind: 'channel' | 'band' | 'analog';
  key: string;
  y: number;
  h: number;
  /** The tag on a channel ("CH1: SDA"), or what a band holds ("TX", "I2C"). */
  label: string;
  /** Which palette colour, and the colour the capture gives the channel, if any. */
  colourIndex: number;
  colour?: string | null;
  channel?: number;
  decoder?: string;
  /** Bands: the channel whose frames it shows; null for all of the decoder's. */
  lane?: number | null;
  /** Bands: the decoder's packet line, whole packets instead of single frames. */
  packets?: boolean;
  analog?: string;
}

export interface Block {
  kind: 'group' | 'solo';
  key: string;
  y: number;
  h: number;
  /** Groups: the colour of the group's edge and header, as for its first channel. */
  colourIndex: number;
  colour?: string | null;
  /** Groups: the decoders' names ("I2C", "SPI + SPI flash"). */
  title?: string;
  /** Groups: which channel has which role ("SCL on 0, SDA on 1"). */
  note?: string;
  decoder?: string;
  lines: Line[];
}

const isDefaultName = (c: LaneChannel) => !c.name || c.name === `CH${c.index}` || c.name === `channel ${c.index}`;

/**
 * The tag on a channel's trace: always the channel as the analyser numbers it ("CH0"), then its
 * name or the role a decoder gives it ("CH0: RESET"), so a name never hides which input it is.
 */
export function tagOf(c: LaneChannel, role: string | null): string {
  const what = isDefaultName(c) ? role : c.name;
  return what ? `CH${c.index}: ${what}` : `CH${c.index}`;
}

/** "SCL on 0, SDA on 1", in the protocol's role order. */
export function rolesNote(d: LaneDecoder): string {
  const order = d.channels ?? [];
  const rank = (ch: number) => (order.includes(ch) ? order.indexOf(ch) : order.length);
  return Object.entries(d.config.roles)
    .filter((e): e is [string, number] => typeof e[1] === 'number')
    .sort((a, b) => rank(a[1]) - rank(b[1]))
    .map(([role, ch]) => `${role.toUpperCase()} on ${ch}`)
    .join(', ');
}

/** The channel height that fills `room` pixels with these blocks, within the limits. */
export function fitChannel<C extends LaneChannel, D extends LaneDecoder>(channels: C[], decoders: D[], analog: LaneAnalog[], room: number): number {
  const at = (h: number) => {
    const blocks = layoutBlocks(channels, decoders, analog, { ...SIZES, channel: h });
    const last = blocks.at(-1);
    return last ? last.y + last.h + SIZES.gap : 0;
  };
  const count = channels.filter((c) => !c.hidden).length;
  if (!count) return CHANNEL_MIN;
  const fixed = at(0);
  return Math.round(Math.min(CHANNEL_MAX, Math.max(CHANNEL_MIN, (room - fixed) / count)));
}

/** The blocks from the top down, with every line's place. */
export function layoutBlocks<C extends LaneChannel, D extends LaneDecoder>(channels: C[], decoders: D[], analog: LaneAnalog[] = [], sizes: Sizes = SIZES): Block[] {
  const { groups, other } = groupChannels(channels, decoders);
  const shown = new Set(channels.filter((c) => !c.hidden).map((c) => c.index));
  // a decoder's bands go under the visible channels its data is on; with none visible, at the end
  // of its group, or of everything
  type G = (typeof groups)[number];
  const under = new Map<number, D[]>();
  const atEnd = new Map<G | null, D[]>();
  const groupOf = (d: D) => groups.find((g) => g.decoder === d || g.extra.includes(d)) ?? null;
  for (const d of decoders) {
    const lanes = d.lanes.filter((l) => shown.has(l));
    if (lanes.length) for (const l of lanes) under.set(l, [...(under.get(l) ?? []), d]);
    else atEnd.set(groupOf(d), [...(atEnd.get(groupOf(d)) ?? []), d]);
  }

  // how many data lines each decoder still gets
  const bandsLeft = new Map<D, number>(decoders.map((d) => [d, Math.max(1, d.lanes.filter((l) => shown.has(l)).length)]));

  const blocks: Block[] = [];
  let y = sizes.gap;
  let lines: Line[] = [];
  const line = (l: Omit<Line, 'y' | 'h'>, h: number) => {
    lines.push({ ...l, y, h });
    y += h;
  };
  // a band has the colour of the channel it sits under
  const band = (d: D, lane: number | null, owner: D | null, colourIndex: number, colour: string | null) => {
    const role = lane === null ? null : roleOf(d, lane);
    // under its own group's channel the role says enough; elsewhere the decoder's name
    const label = d === owner && role ? role : d.config.name;
    line({ kind: 'band', key: `d${d.id}:${lane ?? '*'}`, label, colourIndex, colour, decoder: d.id, lane }, sizes.band);
    // the packet line, when the decoder has one, comes once: under the last of its data lines
    const left = (bandsLeft.get(d) ?? 1) - 1;
    bandsLeft.set(d, left);
    if (d.config.packetLine && left === 0) {
      line({ kind: 'band', key: `p${d.id}`, label: d === owner ? 'Packets' : `${d.config.name} packets`, colourIndex, colour, decoder: d.id, lane: null, packets: true }, sizes.band);
    }
  };
  const channel = (c: C, owner: D | null) => {
    const colourIndex = c.index % PALETTE;
    line({ kind: 'channel', key: `c${c.index}`, label: tagOf(c, owner ? roleOf(owner, c.index) : null), colourIndex, colour: c.colour ?? null, channel: c.index }, sizes.channel);
    for (const d of under.get(c.index) ?? []) band(d, c.index, owner, colourIndex, c.colour ?? null);
  };
  const close = (b: Omit<Block, 'y' | 'h' | 'lines'>, top: number) => {
    if (lines.length || b.kind === 'group') blocks.push({ ...b, y: top, h: y - top, lines });
    lines = [];
    y += sizes.gap;
  };

  for (const g of groups) {
    const visible = g.channels.filter((c) => !c.hidden);
    const ends = atEnd.get(g) ?? [];
    // a group with nothing to show (all its channels hidden, no data elsewhere) takes no room
    if (!visible.length && !ends.length) continue;
    const top = y;
    y += sizes.header;
    const lead = (visible[0] ?? g.channels[0])!;
    const colourIndex = lead.index % PALETTE;
    for (const c of visible) channel(c, g.decoder);
    for (const d of ends) band(d, null, null, colourIndex, lead.colour ?? null);
    const title = [g.decoder, ...g.extra].map((d) => d.config.name).join(' + ');
    close({ kind: 'group', key: `g${g.decoder.id}`, colourIndex, colour: lead.colour ?? null, title, note: rolesNote(g.decoder), decoder: g.decoder.id }, top);
  }
  // channels the person grouped sit together under the group's name, where its first one is;
  // a channel a decoder reads stays with the decoder
  const placed = new Set<number>();
  for (const c of other) {
    if (placed.has(c.index)) continue;
    const mates = c.group ? other.filter((o) => o.group === c.group) : [c];
    for (const m of mates) placed.add(m.index);
    const visible = mates.filter((m) => !m.hidden);
    const lead = visible[0];
    if (!lead) continue;
    const top = y;
    if (!c.group) {
      channel(c, null);
      close({ kind: 'solo', key: `s${c.index}`, colourIndex: c.index % PALETTE }, top);
      continue;
    }
    y += sizes.header;
    for (const m of visible) channel(m, null);
    const hidden = mates.length - visible.length;
    const note = `${mates.length} channel${mates.length === 1 ? '' : 's'}${hidden ? `, ${hidden} hidden` : ''}`;
    close({ kind: 'group', key: `h${c.group}`, colourIndex: lead.index % PALETTE, colour: lead.colour ?? null, title: c.group, note }, top);
  }
  // decoders on no channel of this capture have no channel to sit under
  for (const d of atEnd.get(null) ?? []) {
    const top = y;
    band(d, null, null, 0, null);
    close({ kind: 'solo', key: `l${d.id}`, colourIndex: 0 }, top);
  }
  analog.forEach((a, i) => {
    const top = y;
    line({ kind: 'analog', key: `a${a.id}`, label: a.config.name, colourIndex: (i + 4) % PALETTE, analog: a.id }, a.config.height ?? sizes.analog);
    close({ kind: 'solo', key: `sa${a.id}`, colourIndex: (i + 4) % PALETTE }, top);
  });
  return blocks;
}

/** The height of everything, with the gap under the last block. */
export function blocksHeight(blocks: Block[], sizes: Sizes = SIZES): number {
  const last = blocks.at(-1);
  return last ? last.y + last.h + sizes.gap : 0;
}
