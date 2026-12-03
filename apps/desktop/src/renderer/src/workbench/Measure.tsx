// Measurements (docs/development/ui.md): one channel over the selection, or over what is in view
// when nothing is selected. The engine measures; this follows the range as the person moves it.
import { useEffect, useState } from 'react';
import type { Output } from '@logica/api';
import { Select } from '@logica/ui';
import { hz, int, time } from '../format.ts';
import { client } from '../bridge.ts';
import { useEventCount, type CaptureInfo, type ViewState } from '../store.ts';
import { waveformNeeds } from '../relevance.ts';

type Stats = Output<'measure.stats'>;

const percent = (x: number): string => `${(x * 100).toFixed(x > 0.1 && x < 0.9 ? 1 : 2)} %`;

export function Measure({ capture, view }: { capture: CaptureInfo; view: ViewState }) {
  const [channel, setChannel] = useState<number | null>(capture.channels[0]?.index ?? null);
  const [stats, setStats] = useState<Stats | null>(null);
  const [failed, setFailed] = useState<string | null>(null);
  const changes = useEventCount((e) => waveformNeeds(e, capture.id));
  const selected = view.selection !== null;
  const from = Math.round(view.selection ? view.selection[0] : view.from);
  const to = Math.round(view.selection ? view.selection[1] : view.to);
  useEffect(() => {
    if (channel === null || to <= from) return;
    let stale = false;
    // the range moves with every frame of a pan: measure once it rests
    const t = window.setTimeout(() => {
      client
        .run('measure.stats', { capture: capture.id, channel, from, to })
        .then((s) => {
          if (stale) return;
          setStats(s);
          setFailed(null);
        })
        .catch((e: unknown) => !stale && setFailed(e instanceof Error ? e.message : String(e)));
    }, 150);
    return () => {
      stale = true;
      window.clearTimeout(t);
    };
  }, [capture.id, channel, from, to, changes]);

  const rate = capture.sampleRateHz;
  const fact = (name: string, value: string | null) =>
    value === null ? null : (
      <>
        <dt>{name}</dt>
        <dd>{value}</dd>
      </>
    );
  const s = stats && stats.channel === channel ? stats : null;
  return (
    <>
      <section className="form">
        <Select
          label="Channel"
          value={channel}
          options={capture.channels.map((c) => ({ value: c.index, label: c.name && c.name !== `CH${c.index}` ? `CH${c.index} ${c.name}` : `CH${c.index}` }))}
          onChange={setChannel}
        />
        <p className="note">
          {selected ? 'Over the selection' : 'Over what is in view'}: {time(from / rate)} to {time(to / rate)}.{' '}
          {selected ? 'Escape in the waveform clears the selection.' : 'Shift and drag in the waveform selects a stretch to measure only that.'}
        </p>
      </section>
      {failed && (
        <p className="note bad panel__empty" role="alert">
          This could not be measured: {failed}
        </p>
      )}
      {s && !failed && (
        <section className="form" aria-live="polite">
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
        </section>
      )}
    </>
  );
}
