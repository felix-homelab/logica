// What the search form asks the engine (pure, tested): a time as a person writes it, and the
// query a filled-in form stands for, or why it cannot be searched yet.
import type { Input } from '@logica/api';

export type Query = Input<'search.run'>['query'];

const UNITS: Record<string, number> = { s: 1, ms: 1e-3, us: 1e-6, µs: 1e-6, μs: 1e-6, ns: 1e-9 };

/**
 * "80 ns", "1.5ms", "2 µs" or "0.25 s" in seconds. Null for an empty field; a message when it
 * cannot be read. A unit is asked for: a bare "5" could be anything from nanoseconds to seconds.
 */
export function parseDuration(text: string): number | null | { problem: string } {
  const t = text.trim().toLowerCase().replace(',', '.');
  if (!t) return null;
  const m = /^(\d+(?:\.\d+)?|\.\d+)\s*([a-zµμ]*)$/.exec(t);
  if (!m) return { problem: `"${text.trim()}" is not a time. Write a number and a unit, such as 80 ns or 1.5 ms.` };
  const unit = UNITS[m[2]!];
  if (unit === undefined) {
    return { problem: m[2] ? `"${m[2]}" is not a unit of time. Use s, ms, µs (or us) or ns.` : `"${text.trim()}" has no unit. Add s, ms, µs (or us) or ns.` };
  }
  return Number(m[1]) * unit;
}

export interface SearchForm {
  kind: 'decoded' | 'edge' | 'pulse';
  /** For decoded content. */
  decoder: string | null;
  text: string;
  problemsOnly: boolean;
  /** For edges and pulses. */
  channel: number | null;
  direction: 'rising' | 'falling' | 'any';
  level: 'high' | 'low';
  /** Times as written, such as "80 ns"; empty for no limit. */
  longer: string;
  shorter: string;
}

/** The query for a form, or what is missing or wrong in it. */
export function buildQuery(f: SearchForm): { query: Query } | { problem: string } {
  if (f.kind === 'decoded') {
    if (!f.decoder) return { problem: 'There is no decoder to search in. Add one, or search for edges or pulses.' };
    const text = f.text.trim();
    return { query: { decoded: { decoder: f.decoder, hasProblem: f.problemsOnly, ...(text ? { text } : {}) } } };
  }
  if (f.channel === null) return { problem: 'Choose the channel to search.' };
  if (f.kind === 'edge') return { query: { edge: { channel: f.channel, direction: f.direction } } };
  const longer = parseDuration(f.longer);
  if (longer !== null && typeof longer === 'object') return longer;
  const shorter = parseDuration(f.shorter);
  if (shorter !== null && typeof shorter === 'object') return shorter;
  if (longer !== null && shorter !== null && longer >= shorter) {
    return { problem: 'No pulse is both longer than the first time and shorter than the second: the first must be the smaller one.' };
  }
  return {
    query: { pulse: { channel: f.channel, level: f.level, ...(longer !== null ? { longerThan: longer } : {}), ...(shorter !== null ? { shorterThan: shorter } : {}) } },
  };
}

/** The hit to go to from `current` in a list of `count`, wrapping at the ends. */
export function stepHit(current: number, by: 1 | -1, count: number): number {
  return count === 0 ? 0 : (current + by + count) % count;
}
