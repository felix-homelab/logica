// Measurements (docs/development/ui.md): one channel, digital or virtual analog, over the
// selection, or over what is in view when nothing is selected, and every virtual analog
// channel's value at the cursors. The engine measures; this follows the range and the cursors
// as the person moves them.
import { useEffect, useState } from 'react';
import type { Output } from '@logica/api';
import { Button, Select } from '@logica/ui';
import { hz, int, rangeTimes, time } from '../format.ts';
import { client } from '../bridge.ts';
import { toggleMeasuring, useEventCount, useStore, type CaptureInfo, type ViewState } from '../store.ts';
import { analogNeeds, waveformNeeds } from '../relevance.ts';
import { difference, formatValue, readout } from '../analogplot.ts';

type Stats = Output<'measure.stats'>;
type AnalogStats = Output<'analog.stats'>;
type AtCursors = Output<'analog.at'>;

const percent = (x: number): string => `${(x * 100).toFixed(x > 0.1 && x < 0.9 ? 1 : 2)} %`;
const message = (e: unknown): string => (e instanceof Error ? e.message : String(e));

/** What is measured: a digital channel ("d3") or a virtual analog one ("a" and its id). */
type Target = `d${number}` | `a${string}`;

function fact(name: string, value: string | null) {
  return value === null ? null : (
    <>
      <dt>{name}</dt>
      <dd>{value}</dd>
    </>
  );
}

function Digital({ s }: { s: Stats }) {
  return (
    <>
      <dl className="facts">
        {fact('Length', `${time(s.seconds)} (${int(s.to - s.from)} samples)`)}
        {fact('Edges', int(s.edges))}
        {fact('Frequency', s.frequencyHz != null ? hz(s.frequencyHz) : s.edges < 2 ? 'No repeating signal here' : null)}
        {fact('Period', s.periodSeconds != null ? time(s.periodSeconds) : null)}
        {fact('Duty cycle', s.dutyCycle != null ? `${percent(s.dutyCycle)} high` : null)}
        {fact('Time high', s.highSeconds != null ? time(s.highSeconds) : null)}
        {fact('Narrowest pulse', s.narrowestPulseSeconds != null ? time(s.narrowestPulseSeconds) : null)}
        {fact('Glitches', s.glitches > 0 ? `${int(s.glitches)}: pulses far shorter than the narrowest repeated one` : 'None')}
        {fact('Rests', s.restLevel === 'high' ? 'High' : 'Low')}
      </dl>
      {s.note && <p className="note">{s.note}</p>}
    </>
  );
}

function Analog({ s, rate }: { s: AnalogStats; rate: number }) {
  const v = (x: number | null | undefined) => (x === null || x === undefined ? null : formatValue(x, s.unit, s.step));
  const none = s.mean === null || s.mean === undefined;
  return (
    <>
      <dl className="facts">
        {fact('Length', `${time((s.to - s.from) / rate)} (${int(s.to - s.from)} samples)`)}
        {fact('Values', int(s.count))}
        {none ? (
          fact('Mean', 'No value in this stretch')
        ) : (
          <>
            {fact('Mean', v(s.mean))}
            {fact('RMS', v(s.rms))}
            {fact('Lowest', v(s.min))}
            {fact('Highest', v(s.max))}
            {fact('Peak to peak', v(s.peakToPeak))}
          </>
        )}
        {fact('One step', s.step ? formatValue(s.step, s.unit, s.step / 10) : null)}
      </dl>
      <p className="note">
        Mean and RMS weigh each value by how long it holds.
        {!none && s.covered < 0.995 ? ` There are values for ${Math.round(s.covered * 100)} % of the stretch; the gaps do not count.` : ''}
      </p>
    </>
  );
}

/** Every virtual analog channel's value at cursor A and B. */
function AtCursorsView({ capture, view }: { capture: CaptureInfo; view: ViewState }) {
  const changes = useEventCount((e) => analogNeeds(e, capture.id));
  const [values, setValues] = useState<AtCursors | null>(null);
  const { cursorA: a, cursorB: b } = view;
  const count = capture.analog.length;
  useEffect(() => {
    const at = [a, b].filter((s): s is number => s !== null);
    if (!count || !at.length) {
      setValues(null);
      return;
    }
    let stale = false;
    client
      .run('analog.at', { capture: capture.id, at })
      .then((v) => !stale && setValues(v))
      .catch(() => !stale && setValues(null));
    return () => {
      stale = true;
    };
  }, [capture.id, a, b, count, changes]);
  if (!count) return null;
  // the values come back in the order asked: A first when it is set
  const atA = a !== null ? 0 : -1;
  const atB = b !== null ? (a !== null ? 1 : 0) : -1;
  return (
    <section className="form" aria-labelledby="measure-cursors">
      <div className="form__head">
        <h3 id="measure-cursors">At the cursors</h3>
      </div>
      {a === null && b === null ? (
        <p className="note">Place cursor A and B with "Measure a stretch": each virtual analog channel's value there is shown here.</p>
      ) : (
        <dl className="facts" aria-live="polite">
          {(values?.channels ?? []).map((ch) => {
            const va = atA >= 0 ? ch.values[atA] : undefined;
            const vb = atB >= 0 ? ch.values[atB] : undefined;
            const d = atA >= 0 && atB >= 0 ? difference(va, vb, ch.unit, ch.step) : null;
            return (
              <div key={ch.analog} className="facts__group">
                <dt>{ch.name}</dt>
                <dd>
                  {atA >= 0 && <span>A {readout(va, ch.unit, ch.step)}</span>}
                  {atB >= 0 && <span>B {readout(vb, ch.unit, ch.step)}</span>}
                  {d !== null && <span>B − A {d}</span>}
                </dd>
              </div>
            );
          })}
        </dl>
      )}
    </section>
  );
}

export function Measure({ capture, view }: { capture: CaptureInfo; view: ViewState }) {
  const first = capture.channels[0];
  const usual: Target | null = first ? `d${first.index}` : capture.analog[0] ? `a${capture.analog[0].id}` : null;
  const [chosen, setTarget] = useState<Target | null>(usual);
  // a virtual analog channel that was removed since (here, by undo or by an agent) is not measured
  const there = chosen !== null && (chosen[0] === 'd' ? capture.channels.some((c) => `d${c.index}` === chosen) : capture.analog.some((a) => `a${a.id}` === chosen));
  const target = there ? chosen : usual;
  const [stats, setStats] = useState<{ target: Target; digital?: Stats; analog?: AnalogStats } | null>(null);
  const [failed, setFailed] = useState<string | null>(null);
  // a stretch placed with the measuring tool is measured on the channel it was placed on
  const placed = useStore((s) => s.measured);
  useEffect(() => {
    if (placed?.capture === capture.id && capture.channels.some((c) => c.index === placed.channel)) setTarget(`d${placed.channel}`);
    // only a newly placed stretch chooses the channel, not every new list of channels
  }, [placed]);
  const measuring = useStore((s) => s.measuring === capture.id);
  const changes = useEventCount((e) => waveformNeeds(e, capture.id) || analogNeeds(e, capture.id));
  const selected = view.selection !== null;
  const from = Math.round(view.selection ? view.selection[0] : view.from);
  const to = Math.round(view.selection ? view.selection[1] : view.to);
  useEffect(() => {
    if (target === null || to <= from) return;
    let stale = false;
    // the range moves with every frame of a pan: measure once it rests
    const t = window.setTimeout(() => {
      const asked =
        target[0] === 'd'
          ? client.run('measure.stats', { capture: capture.id, channel: Number(target.slice(1)), from, to }).then((digital) => ({ target, digital }))
          : client.run('analog.stats', { capture: capture.id, analog: target.slice(1), from, to }).then((analog) => ({ target, analog }));
      asked
        .then((s) => {
          if (stale) return;
          setStats(s);
          setFailed(null);
        })
        .catch((e: unknown) => !stale && setFailed(message(e)));
    }, 150);
    return () => {
      stale = true;
      window.clearTimeout(t);
    };
  }, [capture.id, target, from, to, changes]);

  const rate = capture.sampleRateHz;
  const s = stats && stats.target === target ? stats : null;
  const [fromText, toText] = rangeTimes(from, to, rate);
  return (
    <>
      <section className="form">
        <Select
          label="Channel"
          value={target}
          options={[
            ...capture.channels.map((c) => ({ value: `d${c.index}` as Target, label: c.name && c.name !== `CH${c.index}` ? `CH${c.index} ${c.name}` : `CH${c.index}` })),
            ...capture.analog.map((a) => ({ value: `a${a.id}` as Target, label: `${a.config.name} (virtual analog)` })),
          ]}
          onChange={setTarget}
        />
        <p className="note">
          {selected ? 'Over the selection' : 'Over what is in view'}: {fromText} to {toText}.{' '}
          {selected ? 'Escape in the waveform clears the selection.' : '"Measure a stretch" places one between two edges, to measure only that.'}
        </p>
        <Button size="sm" icon="measure" isSelected={measuring} onPress={toggleMeasuring}>
          Measure a stretch
        </Button>
      </section>
      {failed && (
        <p className="note bad panel__empty" role="alert">
          This could not be measured: {failed}
        </p>
      )}
      {s && !failed && (
        <section className="form" aria-live="polite">
          {s.digital && <Digital s={s.digital} />}
          {s.analog && <Analog s={s.analog} rate={rate} />}
        </section>
      )}
      <AtCursorsView capture={capture} view={view} />
    </>
  );
}
