// A virtual analog channel in the inspector (docs/development/ui.md): values read out of digital
// signals (a PWM level, an ADC's codes on a bus, parallel pins) or computed from other such
// channels. One form adds a channel or changes one: where the values come from, the source's
// settings, what the values stand for, and how the row is named and drawn. It is sent as a whole,
// so each add and each change is one command that can be undone.
import { useEffect, useState } from 'react';
import { Button, Icon, Select, TextField } from '@logica/ui';
import { client, bridge } from '../bridge.ts';
import { count, int } from '../format.ts';
import { formatValue } from '../analogplot.ts';
import { inspect, notify, run, type CaptureInfo } from '../store.ts';
import { addInputs, blank, formOf, NUMBER, OPS, problems, updateInput, withPreset, type Form, type Settings, type Source } from '../analogform.ts';
import { SettingField } from './SettingField.tsx';

type AnalogInfo = CaptureInfo['analog'][number];

/** "None" or "not chosen" in a list; ids and channel numbers never look like this. */
const NONE = '~';

/** The sources of virtual analog channels, read once. */
let known: Promise<Source[]> | null = null;
function useSources(): Source[] {
  const [sources, setSources] = useState<Source[]>([]);
  useEffect(() => {
    let alive = true;
    known ??= client.run('analog.sources', {}).then((s) => s.sources);
    known.then((s) => alive && setSources(s)).catch(() => (known = null));
    return () => {
      alive = false;
    };
  }, []);
  return sources;
}

/** "0 V to 3.3 V", or what is missing. */
export function analogRange(a: AnalogInfo): string {
  if (a.min === null || a.min === undefined || a.max === null || a.max === undefined) return 'no values';
  const unit = a.config.unit ?? '';
  return a.min === a.max ? formatValue(a.min, unit, a.step) : `${formatValue(a.min, unit, a.step)} to ${formatValue(a.max, unit, a.step)}`;
}

/** Writes every virtual analog channel's values to a CSV file the person chooses. */
export async function exportAnalog(capture: CaptureInfo): Promise<void> {
  const base = capture.title.replace(/\.[^.]+$/, '');
  const path = await bridge().chooseSave(`${base} analog.csv`, 'csv');
  if (!path) return;
  const r = await run('analog.export', { capture: capture.id, path });
  if (r) notify('ok', `Wrote ${int(r.rows)} rows to ${r.path}.`);
}

function Head({ id, children }: { id: string; children: string }) {
  return (
    <div className="form__head">
      <h3 id={id}>{children}</h3>
    </div>
  );
}

export function AnalogEditor({ capture, editing }: { capture: CaptureInfo; editing?: AnalogInfo }) {
  const sources = useSources();
  const [f, setF] = useState<Form>(() => (editing ? formOf(editing.config) : blank));
  const [sending, setSending] = useState(false);
  const set = (patch: Partial<Form>) => setF((old) => ({ ...old, ...patch }));
  // the row's height is also changed in the waveform (its lower edge): the form follows, so that
  // Apply does not put the old height back
  const rowHeight = editing?.config.height;
  useEffect(() => {
    if (rowHeight !== undefined && rowHeight !== null) set({ height: String(rowHeight) });
  }, [rowHeight]);
  const source = sources.find((s) => s.id === f.source);
  // the channels a math channel can read: every other one
  const others = capture.analog.filter((a) => a.id !== editing?.id);
  // decoders of the capture a source can read from, and the one chosen
  const readable = capture.decoders.filter((d) => sources.some((s) => s.decoders.includes(d.config.protocol)));
  const linked = capture.decoders.find((d) => d.id === f.decoder);
  const fromDecoder = (id: string) => {
    const d = capture.decoders.find((x) => x.id === id);
    const s = d && sources.find((x) => x.decoders.includes(d.config.protocol));
    if (!d || !s) return set({ decoder: '' });
    set({ decoder: id, source: s.id, roles: { ...d.config.roles }, settings: {}, preset: '' });
  };
  const preset = source?.presets.find((p) => p.id === f.preset);
  const inputs = preset?.inputs ?? [];
  const wrong = problems(f, source);
  const several = !editing && inputs.length > 0 && f.input === 'all';

  const send = async () => {
    if (!source || wrong.length) return;
    setSending(true);
    try {
      if (editing) {
        await run('analog.update', updateInput(capture.id, editing.id, f, source));
        return;
      }
      let last: string | null = null;
      for (const input of addInputs(capture.id, f, source)) {
        const added = await run('analog.add', input);
        if (!added) return;
        last = added.analog.id;
      }
      if (last) inspect({ kind: 'analog', id: last });
    } finally {
      setSending(false);
    }
  };

  const channels = capture.channels.map((c) => ({ value: String(c.index), label: c.name && c.name !== `CH${c.index}` ? `CH${c.index} ${c.name}` : `CH${c.index}` }));
  const operand = (label: string, key: 'mathA' | 'mathB', numKey: 'numA' | 'numB') => (
    <>
      <Select
        label={label}
        value={f[key] || null}
        placeholder="Choose"
        options={[...others.map((o) => ({ value: o.id, label: o.config.name })), { value: NUMBER, label: 'A number' }]}
        onChange={(v) => set({ [key]: v })}
      />
      {f[key] === NUMBER && <TextField label={`${label} (number)`} value={f[numKey]} onChange={(v) => set({ [numKey]: v })} />}
    </>
  );
  const problemCount = editing ? Object.values(editing.problemCounts).reduce((n, c) => n + (c ?? 0), 0) : 0;

  return (
    <>
      {editing && (
        <section className="form">
          <p className="note">
            {count(editing.points, 'value')} · {analogRange(editing)}
            {problemCount > 0 && (
              <span className="bad">
                {' '}
                · <Icon name="warn" size={13} /> {int(problemCount)} with a problem
              </span>
            )}
          </p>
          {editing.notes.map((n) => (
            <p key={n} className="note">
              {n}
            </p>
          ))}
        </section>
      )}

      <section className="form" aria-labelledby="analog-source">
        <Head id="analog-source">Where the values come from</Head>
        {(readable.length > 0 || linked) && (
          <>
            <Select
              label="Read from"
              value={f.decoder || NONE}
              // a channel stays with what it reads from; to change that, add a new one
              isDisabled={editing !== undefined}
              options={[{ value: NONE, label: 'Its own channels' }, ...readable.map((d) => ({ value: d.id, label: `Decoder ${d.config.name}` }))]}
              onChange={(v) => fromDecoder(v === NONE ? '' : v)}
            />
            <p className="note">
              {linked ? 'Its channels and the bus settings come from the decoder, and follow it when you change it.' : 'A decoder of this capture can be read instead: its channels and settings are used, and followed.'}
            </p>
          </>
        )}
        <Select
          label="Source"
          value={f.source || null}
          placeholder="Choose a source"
          isDisabled={!!linked || sources.length === 0}
          options={sources.map((s) => ({ value: s.id, label: s.name }))}
          // a math result is already in units: scaled with a gain of 1 unless changed
          onChange={(v) => set({ source: v, roles: {}, settings: {}, preset: '', ...(v === 'math' ? { kind: 'linear', gain: '1', offset: '0' } : {}) })}
        />
        {source?.help && <p className="note">{source.help}</p>}
        {!linked &&
          source?.roles.map((r) => (
            <Select
              key={r.key}
              label={r.optional ? `${r.label} (optional)` : r.label}
              value={f.roles[r.key] !== null && f.roles[r.key] !== undefined ? String(f.roles[r.key]) : r.optional ? NONE : null}
              placeholder="Choose a channel"
              options={[...(r.optional ? [{ value: NONE, label: 'None' }] : []), ...channels]}
              onChange={(v) => set({ roles: { ...f.roles, [r.key]: v === NONE ? null : Number(v) } })}
            />
          ))}
      </section>

      {source && (
        <section className="form" aria-labelledby="analog-settings">
          <Head id="analog-settings">{f.source === 'math' ? 'Formula' : 'How it is read'}</Head>
          {f.source === 'math' &&
            (f.expression ? (
              <p className="note">
                Written elsewhere and kept as it is: <code>{JSON.stringify(f.expression)}</code>
              </p>
            ) : (
              <>
                {operand('A', 'mathA', 'numA')}
                <Select label="Operation" value={f.op} options={OPS} onChange={(op) => set({ op })} />
                {operand('B', 'mathB', 'numB')}
              </>
            ))}
          {f.source === 'math' && (
            <p className="note">Values taken at different moments are combined by holding each until its next; there is no value before every channel has one. Agents can write longer formulas.</p>
          )}
          {source.presets.length > 0 && (
            <>
              <Select
                label="ADC chip"
                value={f.preset || NONE}
                options={[{ value: NONE, label: 'Another chip' }, ...source.presets.map((p) => ({ value: p.id, label: p.name }))]}
                onChange={(v) => setF((old) => withPreset(old, source.presets.find((p) => p.id === v)))}
              />
              <p className="note">{preset ? preset.help : 'A chip fills in the settings and the scaling; for another one, set them yourself.'}</p>
            </>
          )}
          {!editing && inputs.length > 0 && (
            <Select
              label="Inputs"
              value={f.input}
              options={[{ value: 'all', label: `All ${inputs.length}, one channel each` }, ...inputs.map((x, k) => ({ value: String(k), label: x.name }))]}
              onChange={(v) => set({ input: v, settings: { ...f.settings, ...((v === 'all' ? inputs[0]!.settings : inputs[Number(v)]!.settings) as Settings) } })}
            />
          )}
          {f.source !== 'math' &&
            source.settings
              .filter((s) => !linked || !source.decoderSettings.includes(s.key))
              .map((s) => <SettingField key={s.key} spec={s} value={f.settings[s.key]} onChange={(v) => set({ settings: { ...f.settings, [s.key]: v } })} />)}
          {f.source !== 'math' && source.settings.length === 0 && source.presets.length === 0 && <p className="note">This source has no settings.</p>}
        </section>
      )}

      {source && (
        <section className="form" aria-labelledby="analog-scaling">
          <Head id="analog-scaling">What the values stand for</Head>
          <Select
            label="Scaling"
            value={f.kind}
            options={[
              { value: 'range' as const, label: 'Lowest and highest value' },
              { value: 'linear' as const, label: 'Gain and offset' },
            ]}
            onChange={(kind) => set({ kind })}
          />
          <p className="note">A fraction of full scale (an ADC code, a duty cycle) spans the lowest to the highest value; a measured frequency or time is multiplied by the gain.</p>
          {f.kind === 'range' ? (
            <>
              <TextField label="Lowest value" note="What the lowest code or 0 % stands for." value={f.low} onChange={(low) => set({ low })} />
              <TextField label="Highest value" note="What full scale or 100 % stands for." value={f.high} onChange={(high) => set({ high })} />
            </>
          ) : (
            <TextField label="Gain" note="Value per Hz or per second measured." value={f.gain} onChange={(gain) => set({ gain })} />
          )}
          <TextField label="Offset" note="Added to every value, to correct a zero error." value={f.offset} onChange={(offset) => set({ offset })} />
          <TextField label="Unit" placeholder="V, %, Hz" value={f.unit} onChange={(unit) => set({ unit })} />
        </section>
      )}

      {source && (
        <section className="form" aria-labelledby="analog-look">
          <Head id="analog-look">Name and look</Head>
          <TextField label="Name" placeholder={preset?.name.split(' (')[0] ?? source.name} value={f.name} onChange={(name) => set({ name })} />
          <Select
            label="Draw as"
            value={f.style}
            options={[
              { value: 'step' as const, label: 'Steps: each value holds until the next' },
              { value: 'line' as const, label: 'A line between the values' },
            ]}
            onChange={(style) => set({ style })}
          />
          <TextField label="Row height" note="In pixels, 40 to 800." value={f.height} onChange={(height) => set({ height })} />
        </section>
      )}

      <section className="form">
        {wrong.length > 0 && source && (
          <ul className="todo" aria-label="Still to do">
            {wrong.map((p) => (
              <li key={p}>{p}</li>
            ))}
          </ul>
        )}
        <Button variant="primary" {...(editing ? {} : { icon: 'plus' as const })} isDisabled={!source || wrong.length > 0 || sending} onPress={() => void send()}>
          {editing ? 'Apply' : several ? `Add ${inputs.length} channels` : 'Add channel'}
        </Button>
        {editing && (
          <>
            <Button
              icon="x"
              onPress={() => {
                void run('analog.remove', { capture: capture.id, analog: editing.id });
                inspect({ kind: 'channels' });
              }}
            >
              Remove this channel
            </Button>
            <p className="note">Its row and its values go; the digital channels stay. Undo brings it back.</p>
          </>
        )}
      </section>
    </>
  );
}
