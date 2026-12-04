// Search (docs/development/ui.md): decoded content, edges, pulses or the values of a virtual
// analog channel in the capture in front. The
// engine searches; the hits are a list that leads to each place, and Previous and Next walk it.
import { useState } from 'react';
import type { Output } from '@logica/api';
import { Button, IconButton, Select, Switch, TextField } from '@logica/ui';
import { int, tick, time } from '../format.ts';
import { jumpTo, run, type CaptureInfo } from '../store.ts';
import { buildQuery, stepHit, type SearchForm } from '../searchquery.ts';

/** The most hits asked for: a list longer than this is not read, it is narrowed down. */
const LIMIT = 500;

const KINDS: { value: SearchForm['kind']; label: string }[] = [
  { value: 'decoded', label: 'Decoded content' },
  { value: 'edge', label: 'Edges' },
  { value: 'pulse', label: 'Pulses' },
  { value: 'analog', label: 'Virtual analog values' },
];
const FINDS: { value: SearchForm['find']; label: string }[] = [
  { value: 'crosses', label: 'It crosses a level' },
  { value: 'above', label: 'It stays above' },
  { value: 'below', label: 'It stays below' },
  { value: 'between', label: 'It stays between' },
];
const DIRECTIONS: { value: SearchForm['direction']; label: string }[] = [
  { value: 'rising', label: 'Rising' },
  { value: 'falling', label: 'Falling' },
  { value: 'any', label: 'Either' },
];
const LEVELS: { value: SearchForm['level']; label: string }[] = [
  { value: 'high', label: 'High' },
  { value: 'low', label: 'Low' },
];

export function Search({ capture }: { capture: CaptureInfo }) {
  const [form, setForm] = useState<SearchForm>(() => ({
    kind: capture.decoders.length ? 'decoded' : 'edge',
    decoder: capture.decoders[0]?.id ?? null,
    text: '',
    problemsOnly: false,
    channel: capture.channels[0]?.index ?? null,
    direction: 'rising',
    level: 'high',
    longer: '',
    shorter: '',
    analog: capture.analog[0]?.id ?? null,
    find: 'crosses',
    value: '',
    value2: '',
  }));
  const [problem, setProblem] = useState<string | null>(null);
  const [found, setFound] = useState<Output<'search.run'> | null>(null);
  const [current, setCurrent] = useState(0);
  const change = (part: Partial<SearchForm>) => setForm((f) => ({ ...f, ...part }));
  // a decoder that was removed since is not searched
  const decoder = capture.decoders.some((d) => d.id === form.decoder) ? form.decoder : (capture.decoders[0]?.id ?? null);
  const analog = capture.analog.some((a) => a.id === form.analog) ? form.analog : (capture.analog[0]?.id ?? null);
  const unit = capture.analog.find((a) => a.id === analog)?.config.unit ?? '';
  const inUnit = (label: string) => (unit ? `${label} (${unit})` : label);

  const go = (i: number, hits = found?.hits ?? []) => {
    const h = hits[i];
    if (!h) return;
    setCurrent(i);
    jumpTo(capture, h.start, h.end);
  };
  const search = async (f: SearchForm = form) => {
    const q = buildQuery({ ...f, decoder, analog });
    if ('problem' in q) {
      setProblem(q.problem);
      setFound(null);
      return;
    }
    setProblem(null);
    const r = await run('search.run', { capture: capture.id, query: q.query, limit: LIMIT });
    if (!r) return;
    setFound(r);
    go(0, r.hits);
  };
  const hits = found?.hits ?? [];
  // times in the list tell neighbouring hits apart: a thousandth of the capture is fine enough
  const step = capture.sampleCount / capture.sampleRateHz / 100_000;
  return (
    <>
      <section className="form">
        <Select
          label="Find"
          value={form.kind}
          options={KINDS.map((k) => ((k.value === 'decoded' && !capture.decoders.length) || (k.value === 'analog' && !capture.analog.length) ? { ...k, isDisabled: true } : k))}
          onChange={(kind) => change({ kind })}
        />
        {form.kind === 'decoded' ? (
          <>
            <Select label="In" value={decoder} options={capture.decoders.map((d) => ({ value: d.id, label: d.config.name }))} onChange={(d) => change({ decoder: d })} />
            <TextField
              label="Containing"
              placeholder="such as NACK or 4F"
              note="In a frame's label or its explanation, in any case. Empty finds every frame."
              value={form.text}
              onChange={(text) => change({ text })}
              onSubmit={(text) => void search({ ...form, text })}
            />
            <Switch label="Only frames with a problem" value={form.problemsOnly} onChange={(problemsOnly) => change({ problemsOnly })} />
          </>
        ) : form.kind === 'analog' ? (
          <>
            <Select label="In" value={analog} options={capture.analog.map((a) => ({ value: a.id, label: a.config.name }))} onChange={(a) => change({ analog: a })} />
            <Select label="Where" value={form.find} options={FINDS} onChange={(find) => change({ find })} />
            <TextField
              label={inUnit(form.find === 'between' ? 'From' : form.find === 'crosses' ? 'Level' : 'Value')}
              value={form.value}
              onChange={(value) => change({ value })}
              onSubmit={(value) => void search({ ...form, value })}
            />
            {form.find === 'between' && (
              <TextField label={inUnit('To')} value={form.value2} onChange={(value2) => change({ value2 })} onSubmit={(value2) => void search({ ...form, value2 })} />
            )}
            {form.find === 'crosses' ? (
              <Select label="Direction" value={form.direction} options={DIRECTIONS} onChange={(direction) => change({ direction })} />
            ) : (
              <TextField
                label="For longer than"
                placeholder="such as 1.5 ms"
                note="Leave it empty for any length. Units: s, ms, µs (or us), ns."
                value={form.longer}
                onChange={(longer) => change({ longer })}
                onSubmit={(longer) => void search({ ...form, longer })}
              />
            )}
          </>
        ) : (
          <>
            <Select
              label="Channel"
              value={form.channel}
              options={capture.channels.map((c) => ({ value: c.index, label: c.name && c.name !== `CH${c.index}` ? `CH${c.index} ${c.name}` : `CH${c.index}` }))}
              onChange={(channel) => change({ channel })}
            />
            {form.kind === 'edge' ? (
              <Select label="Direction" value={form.direction} options={DIRECTIONS} onChange={(direction) => change({ direction })} />
            ) : (
              <>
                <Select label="Level" value={form.level} options={LEVELS} onChange={(level) => change({ level })} />
                <TextField
                  label="Longer than"
                  placeholder="such as 1.5 ms"
                  value={form.longer}
                  onChange={(longer) => change({ longer })}
                  onSubmit={(longer) => void search({ ...form, longer })}
                />
                <TextField
                  label="Shorter than"
                  placeholder="such as 80 ns"
                  note="Leave a limit empty for none. Units: s, ms, µs (or us), ns."
                  value={form.shorter}
                  onChange={(shorter) => change({ shorter })}
                  onSubmit={(shorter) => void search({ ...form, shorter })}
                />
              </>
            )}
          </>
        )}
        <Button variant="primary" icon="search" onPress={() => void search()}>
          Search
        </Button>
        {problem && (
          <p className="note bad" role="alert">
            {problem}
          </p>
        )}
      </section>
      {found && (
        <>
          <div className="hits__head">
            <span role="status">
              {hits.length === 0
                ? 'Nothing found.'
                : found.truncated
                  ? `The first ${int(hits.length)} of more; narrow the search to see the rest.`
                  : `${int(hits.length)} found.`}
            </span>
            <span className="grow" />
            {hits.length > 1 && (
              <>
                <IconButton label="Previous hit" icon="chevronUp" onPress={() => go(stepHit(current, -1, hits.length))} />
                <IconButton label="Next hit" icon="chevronDown" onPress={() => go(stepHit(current, 1, hits.length))} />
              </>
            )}
          </div>
          <ol className="rows hits">
            {hits.map((h, i) => (
              <li key={`${h.start}:${i}`} className="rows__item">
                <button className="rows__main" aria-current={i === current ? 'true' : undefined} onClick={() => go(i)}>
                  <span className="hits__what">{h.what}</span>
                  {/* how long after the hit before: the spacing of edges or frames is read off the list */}
                  {i > 0 && (
                    <span className="hits__gap" title="Time since the hit before">
                      +{time(h.seconds - hits[i - 1]!.seconds)}
                    </span>
                  )}
                  <span className="rows__time">{tick(h.seconds, step)}</span>
                </button>
              </li>
            ))}
          </ol>
        </>
      )}
    </>
  );
}
