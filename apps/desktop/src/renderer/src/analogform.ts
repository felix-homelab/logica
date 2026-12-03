// The form for a virtual analog channel (pure, tested): what it holds, what keeps it from being
// sent, and the commands it stands for. Numbers are kept as typed, so a half-typed "-" or "0."
// stays in its field.
import type { Input, Output } from '@logica/api';

export type Source = Output<'analog.sources'>['sources'][number];
export type Preset = Source['presets'][number];
export type AnalogConfig = Output<'analog.add'>['analog']['config'];
export type Scaling = Input<'analog.add'>['scaling'];
export type Expr = NonNullable<Input<'analog.add'>['expression']>;
export type Settings = Record<string, string | number | boolean>;
export type Op = 'add' | 'sub' | 'mul' | 'div' | 'min' | 'max';

export const OPS: { value: Op; label: string }[] = [
  { value: 'add', label: '+ (plus)' },
  { value: 'sub', label: '− (minus)' },
  { value: 'mul', label: '× (times)' },
  { value: 'div', label: '÷ (divided by)' },
  { value: 'min', label: 'the smaller of' },
  { value: 'max', label: 'the larger of' },
];

/** "A number" in a math channel's choice of A or B. */
export const NUMBER = '#';

export interface Form {
  source: string;
  roles: Record<string, number | null>;
  settings: Settings;
  kind: 'range' | 'linear';
  low: string;
  high: string;
  gain: string;
  offset: string;
  name: string;
  unit: string;
  style: 'step' | 'line';
  height: string;
  /** The chip chosen from the source's presets, and for several inputs 'all' or one's index. */
  preset: string;
  input: string;
  /** A decoder of the capture to read from instead of its own channels ('' for none). */
  decoder: string;
  /** Math channels: A, the operation and B, each a channel id or NUMBER for the number beside it. */
  mathA: string;
  numA: string;
  op: Op;
  mathB: string;
  numB: string;
  /** A formula the builder cannot show (written by an agent): kept as it is. */
  expression: Expr | null;
}

export const blank: Form = {
  source: '',
  roles: {},
  settings: {},
  kind: 'range',
  low: '0',
  high: '3.3',
  gain: '1',
  offset: '0',
  name: '',
  unit: '',
  style: 'step',
  height: '160',
  preset: '',
  input: 'all',
  decoder: '',
  mathA: '',
  numA: '1',
  op: 'sub',
  mathB: '',
  numB: '1',
  expression: null,
};

type Binary = Pick<Form, 'mathA' | 'numA' | 'op' | 'mathB' | 'numB'>;

/** A math formula as "A op B" for the builder, or null when it is anything else. */
export function asBinary(e: Expr | null | undefined): Binary | null {
  if (!e) return null;
  const [op, parts] = Object.entries(e)[0] ?? [];
  if (!OPS.some((o) => o.value === op) || !Array.isArray(parts) || parts.length !== 2) return null;
  const side = (x: unknown): [string, string] | null => {
    const v = (x ?? {}) as { channel?: unknown; constant?: unknown };
    if (typeof v.channel === 'string') return [v.channel, '1'];
    if (typeof v.constant === 'number') return [NUMBER, String(v.constant)];
    return null;
  };
  const a = side(parts[0]);
  const b = side(parts[1]);
  return a && b ? { mathA: a[0], numA: a[1], op: op as Op, mathB: b[0], numB: b[1] } : null;
}

/** The builder's "A op B" as a formula; null while a side is not chosen or its number not filled in. */
export function binary(f: Binary): Expr | null {
  const side = (ch: string, num: string): Expr | null => {
    if (ch === NUMBER) return num.trim() !== '' && Number.isFinite(Number(num)) ? ({ constant: Number(num) } as Expr) : null;
    return ch ? ({ channel: ch } as Expr) : null;
  };
  const a = side(f.mathA, f.numA);
  const b = side(f.mathB, f.numB);
  // two numbers are not a channel's values
  if (!a || !b || (f.mathA === NUMBER && f.mathB === NUMBER)) return null;
  return { [f.op]: [a, b] } as Expr;
}

/** The form for a channel that exists. */
export function formOf(c: AnalogConfig): Form {
  const s = c.scaling;
  const shown = asBinary(c.expression);
  return {
    source: c.source,
    roles: { ...c.roles },
    settings: { ...(c.settings ?? {}) } as Settings,
    kind: s.kind,
    low: s.kind === 'range' ? String(s.low) : '0',
    high: s.kind === 'range' ? String(s.high) : '1',
    gain: s.kind === 'linear' ? String(s.gain) : '1',
    offset: String(s.offset ?? 0),
    name: c.name,
    unit: c.unit ?? '',
    style: c.style ?? 'step',
    height: String(c.height ?? 160),
    preset: '',
    input: 'all',
    decoder: c.decoder ?? '',
    ...(shown ?? { mathA: '', numA: '1', op: 'sub' as Op, mathB: '', numB: '1' }),
    expression: c.expression && !shown ? c.expression : null,
  };
}

const num = (t: string): number => (t.trim() === '' ? NaN : Number(t.trim().replace(',', '.')));

/** The scaling the form describes; null while a number is missing or not one. */
export function scalingOf(f: Form): Scaling | null {
  const offset = num(f.offset);
  if (f.kind === 'range') {
    const low = num(f.low);
    const high = num(f.high);
    return [low, high, offset].every(Number.isFinite) ? { kind: 'range', low, high, offset } : null;
  }
  const gain = num(f.gain);
  return [gain, offset].every(Number.isFinite) ? { kind: 'linear', gain, offset } : null;
}

/** A chip's settings, scaling and unit put into the form; its name stays a suggestion. */
export function withPreset(f: Form, preset: Preset | undefined): Form {
  if (!preset) return { ...f, preset: '', input: 'all' };
  const first = (preset.inputs ?? [])[0];
  return {
    ...f,
    preset: preset.id,
    input: 'all',
    settings: { ...(preset.settings as Settings), ...((first?.settings ?? {}) as Settings) },
    kind: 'range',
    low: String(preset.low),
    high: String(preset.high),
    unit: preset.unit,
  };
}

/** What keeps the form from being sent, in words; empty when it can be. */
export function problems(f: Form, source: Source | undefined): string[] {
  const out: string[] = [];
  if (!source) return ['Choose where the values come from.'];
  if (!f.decoder) {
    const missing = source.roles.filter((r) => !r.optional && (f.roles[r.key] ?? null) === null);
    if (missing.length) out.push(`Choose a channel for ${missing.map((r) => r.noun || r.label).join(' and ')}.`);
  }
  if (f.source === 'math' && !f.expression && !binary(f)) out.push('Choose A and B: each a channel or a number, and at least one of them a channel.');
  if (!scalingOf(f)) out.push('Fill in every number of the scaling.');
  else if (f.kind === 'range' && num(f.low) === num(f.high)) out.push('The lowest and the highest value are the same, so every value would be that one.');
  const height = num(f.height);
  if (!Number.isInteger(height) || height < 40 || height > 800) out.push('The row height is a whole number from 40 to 800.');
  return out;
}

const presetName = (p: Preset): string => p.name.split(' (')[0]!;

/** What every command for this form carries. */
function common(f: Form, preset: Preset | undefined) {
  const name = f.name.trim() || (preset ? presetName(preset) : '');
  return {
    ...(f.source === 'math' ? { expression: (f.expression ?? binary(f))! } : {}),
    scaling: scalingOf(f)!,
    style: f.style,
    height: num(f.height),
    ...(name ? { name } : {}),
    ...(f.unit.trim() ? { unit: f.unit.trim() } : {}),
  };
}

/**
 * The commands that add what the form describes: one channel, or one per input of a chip with
 * several when all were asked for (each can be undone on its own). The form must have no problems.
 */
export function addInputs(capture: string, f: Form, source: Source): Input<'analog.add'>[] {
  const preset = source.presets.find((p) => p.id === f.preset);
  const base = { capture, source: source.id, roles: f.roles, ...(f.decoder ? { decoder: f.decoder } : {}), ...common(f, preset) };
  const inputs = preset?.inputs ?? [];
  if (preset && inputs.length > 0 && f.input === 'all') {
    const name = f.name.trim() || presetName(preset);
    return inputs.map((input) => ({ ...base, settings: { ...f.settings, ...(input.settings as Settings) }, name: `${name} ${input.name}` }));
  }
  return [{ ...base, settings: f.settings }];
}

/** The command that changes a channel to what the form describes. The form must have no problems. */
export function updateInput(capture: string, analog: string, f: Form, source: Source): Input<'analog.update'> {
  return { capture, analog, source: source.id, roles: f.roles, settings: f.settings, replaceSettings: true, ...common(f, undefined) };
}
