// What the decoders read, under the waveform: one line while closed, a table of frames when open.
// A row's time brings that frame into view.
import { useEffect, useState } from 'react';
import { CommandError, type Output } from '@logica/api';
import { Button, Icon } from '@logica/ui';
import { bridge, client } from '../bridge.ts';
import { int, tick, time } from '../format.ts';
import { jumpTo, setBottomOpen, useEventCount, useStore, type CaptureInfo } from '../store.ts';
import { tableNeeds } from '../relevance.ts';
import { Splitter, useSize } from '../Splitter.tsx';

type Frames = Output<'decoder.frames'>;
/** How many frames the table reads at once. */
const LIMIT = 500;

export function Decoded({ capture }: { capture: CaptureInfo }) {
  const open = useStore((s) => s.bottomOpen);
  const height = useSize('bottom');
  const [chosen, setChosen] = useState<string | null>(null);
  const decoder = capture.decoders.find((d) => d.id === chosen) ?? capture.decoders[0];
  const changes = useEventCount((e) => tableNeeds(e, capture.id, decoder?.id ?? null), 250);
  const [data, setData] = useState<Frames | null>(null);
  const [failed, setFailed] = useState<string | null>(null);

  useEffect(() => {
    if (!open || !decoder) {
      setData(null);
      return;
    }
    let stale = false;
    client
      .run('decoder.frames', { capture: capture.id, decoder: decoder.id, limit: LIMIT })
      .then((f) => {
        if (stale) return;
        setData(f);
        setFailed(null);
      })
      .catch((e: unknown) => {
        if (stale) return;
        const message = e instanceof CommandError ? e.message : String(e);
        setFailed(message);
        bridge().log('warn', `decoder.frames failed: ${message}`);
      });
    return () => {
      stale = true;
    };
  }, [open, capture.id, decoder?.id, decoder?.frames, changes]);

  const summary = capture.decoders.length
    ? capture.decoders.map((d) => `${d.config.name} ${int(d.frames)} frames`).join(' · ')
    : 'No decoders yet. "Find protocols" looks for UART, I²C, SPI and more in the signals.';
  const rate = capture.sampleRateHz;

  return (
    <section className="decoded" data-open={open || undefined} aria-label="Decoded data" style={open ? { height } : undefined}>
      {open && <Splitter panel="bottom" edge="top" />}
      <div className="decoded__head">
        <b>Decoded</b>
        {open && capture.decoders.length > 1 ? (
          <div className="decoded__tabs" role="tablist" aria-label="Decoder">
            {capture.decoders.map((d) => (
              <button key={d.id} role="tab" aria-selected={d.id === decoder?.id} className="decoded__tab" onClick={() => setChosen(d.id)}>
                {d.config.name}
              </button>
            ))}
          </div>
        ) : (
          <span className="decoded__summary">{open && decoder ? `${decoder.config.name} · ${int(decoder.frames)} frames` : summary}</span>
        )}
        <span className="grow" />
        {capture.decoders.length > 0 && (
          <Button size="sm" variant="quiet" icon={open ? 'chevronDown' : 'chevronUp'} onPress={() => setBottomOpen(!open)}>
            {open ? 'Close' : 'Show the table'}
          </Button>
        )}
      </div>
      {open && decoder && (
        <div className="decoded__body">
          {failed ? (
            <p className="decoded__note" role="alert">
              The frames could not be read: {failed}
            </p>
          ) : !data ? (
            <p className="decoded__note">Reading the frames…</p>
          ) : data.frames.length === 0 ? (
            <p className="decoded__note">This decoder found no frames. Its channels or settings may not fit the signals.</p>
          ) : (
            <table className="table">
              <thead>
                <tr>
                  <th scope="col">Time</th>
                  <th scope="col">Length</th>
                  <th scope="col">Kind</th>
                  <th scope="col">Value</th>
                  <th scope="col">What it means</th>
                </tr>
              </thead>
              <tbody>
                {data.frames.map((f, i) => (
                  <tr key={`${f.start}:${f.lane}:${i}`} data-problem={f.problems.length ? true : undefined}>
                    <td>
                      <button className="table__link" onClick={() => jumpTo(capture, f.start, f.end)}>
                        {tick(f.start / rate, 1 / rate)}
                      </button>
                    </td>
                    <td className="num">{time((f.end - f.start) / rate)}</td>
                    <td>{f.kind}</td>
                    <td className="mono">{f.label}</td>
                    <td>
                      {f.problems.length > 0 && (
                        <span className="table__problem">
                          <Icon name="warn" size={13} /> {f.problems.map((p) => p.message).join(' ')}{' '}
                        </span>
                      )}
                      {f.detail}
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          )}
          {data && data.total > data.frames.length && (
            <p className="decoded__note">
              The first {int(data.frames.length)} of {int(data.total)} frames are listed.
            </p>
          )}
        </div>
      )}
    </section>
  );
}
