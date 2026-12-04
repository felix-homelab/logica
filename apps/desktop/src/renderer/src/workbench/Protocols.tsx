// Protocols and decoders in the inspector (docs/development/ui.md): the decoders the capture
// has, and looking for protocols on every channel or on chosen ones. A find says how sure it is
// and which channel has which role, with the reasons a click away; it becomes a decoder only when
// the person adds it. The candidates that lost and the protocols ruled out are there to compare.
import { useEffect, useState } from 'react';
import { Button, Chip, Choice, Icon, IconButton, Switch } from '@logica/ui';
import { channelList, decoderFor, fresh, headline, percent, rolesText, sureness } from '../detections.ts';
import { int, time } from '../format.ts';
import { inspect, run, useStore, type CaptureInfo, type ViewState } from '../store.ts';
import { addFound, lookFor, type Found } from './detect.ts';
import { useProtocols, type Protocols as Known } from './useProtocols.ts';

const nameOf = (known: Known, id: string): string => known.find((p) => p.id === id)?.name ?? id;

function Find({ capture, known, found, best }: { capture: CaptureInfo; known: Known; found: Found; best: boolean }) {
  const protocol = known.find((p) => p.id === found.protocolId);
  const decoder = decoderFor(capture.decoders, found);
  const settings = Object.entries(found.settings).map(([key, value]) => `${protocol?.settings.find((s) => s.key === key)?.label ?? key}: ${String(value)}`);
  const why = Object.entries(found.notes)
    .filter(([key]) => !key.startsWith('role:'))
    .map(([key, n]) => `${protocol?.settings.find((s) => s.key === key)?.label ?? key}: ${n?.reason ?? ''}`);
  const name = protocol?.name ?? found.protocolId;
  return (
    <li className="find" data-best={best || undefined}>
      <div className="find__head">
        <b>{name}</b>
        <span className="find__sure">
          {sureness(found.confidence)} · {percent(found.confidence)}
        </span>
      </div>
      <p className="find__wires">{rolesText(found.roles, protocol?.roles)}</p>
      {settings.length > 0 && <p className="note">{settings.join(' · ')}</p>}
      {found.warnings.length > 0 && (
        <ul className="find__evidence">
          {found.warnings.map((w) => (
            <li key={w} data-against>
              <b>Note:</b> {w}
            </li>
          ))}
        </ul>
      )}
      {(found.evidence.length > 0 || why.length > 0) && (
        <details className="find__more">
          <summary>Why</summary>
          <ul className="find__evidence" aria-label={`Why ${name}`}>
            {found.evidence.map((e, i) => (
              <li key={i} data-against={!e.supports || undefined}>
                <b>{e.supports ? 'For' : 'Against'}:</b> {e.text}
              </li>
            ))}
            {why.map((w) => (
              <li key={w}>{w}</li>
            ))}
          </ul>
        </details>
      )}
      {decoder ? (
        <Button size="sm" variant="quiet" onPress={() => inspect({ kind: 'decoder', id: decoder.id })}>
          Decoded already: open {decoder.config.name}
        </Button>
      ) : (
        <Button size="sm" variant={best ? 'primary' : 'default'} icon="plus" onPress={() => void addFound(capture.id, found)}>
          Add {name} on {channelList(found.channels)}
        </Button>
      )}
    </li>
  );
}

export function Protocols({ capture, view }: { capture: CaptureInfo; view: ViewState }) {
  const known = useProtocols();
  const found = useStore((s) => (s.found?.capture === capture.id ? s.found : null));
  const looking = useStore((s) => s.busy.includes('Looking at the signals…'));
  const [where, setWhere] = useState<'all' | 'chosen'>(found?.channels ? 'chosen' : 'all');
  const [chosen, setChosen] = useState<number[]>(found?.channels ?? []);
  const [inSelection, setInSelection] = useState(false);
  // a look started elsewhere (a channel's "Look for a protocol") shows here with its channels
  const lookedAt = found?.channels?.join(',');
  useEffect(() => {
    if (lookedAt === undefined) return;
    setWhere('chosen');
    setChosen(lookedAt.split(',').filter(Boolean).map(Number));
  }, [lookedAt]);

  const selection = view.selection && view.selection[1] > view.selection[0] ? view.selection : null;
  const rate = capture.sampleRateHz;
  const channels = where === 'chosen' ? chosen : null;
  const missing = where === 'chosen' && chosen.length === 0;
  const look = () => void lookFor(capture, { channels, range: inSelection && selection ? selection : null });

  const buses = found?.analysis.buses ?? [];
  const news = found ? fresh(buses, capture.decoders) : [];
  const looked = found ? (found.channels?.length ?? capture.channels.length) : 0;
  const others = buses.flatMap((b) => b.alternatives);
  // a protocol is ruled out per group of channels detection put together: say on which
  const ruledOut = buses.flatMap((b) => b.rejections.map((r) => ({ ...r, on: channelList(b.bus.channels) })));
  const unexplained = buses.flatMap((b) => b.unexplained);

  return (
    <>
      <section className="form" aria-labelledby="pro-decoders">
        <div className="form__head">
          <h3 id="pro-decoders">Decoders</h3>
          <Button size="sm" variant="quiet" icon="plus" onPress={() => inspect({ kind: 'add-decoder' })}>
            Add by hand
          </Button>
        </div>
        {capture.decoders.length === 0 && <p className="note">None yet. Look for protocols below, or add a decoder by hand when you know what is on the wires.</p>}
      </section>
      {capture.decoders.length > 0 && (
        <ul className="rows" aria-labelledby="pro-decoders">
          {capture.decoders.map((d) => {
            const problems = Object.values(d.problemCounts).reduce<number>((n, c) => n + (c ?? 0), 0);
            return (
              <li key={d.id} className="rows__item">
                <button className="rows__main" onClick={() => inspect({ kind: 'decoder', id: d.id })}>
                  <span className="hits__what">{d.config.name}</span>
                  <span className="rows__time">
                    {rolesText(d.config.roles, known.find((p) => p.id === d.config.protocol)?.roles)} · {int(d.frames)} frames
                    {problems ? ` · ${int(problems)} with a problem` : ''}
                  </span>
                </button>
                <IconButton label={`Remove ${d.config.name}`} icon="x" onPress={() => void run('decoder.remove', { capture: capture.id, decoder: d.id })} />
              </li>
            );
          })}
        </ul>
      )}

      <section className="form" aria-labelledby="pro-look">
        <div className="form__head">
          <h3 id="pro-look">Look for protocols</h3>
        </div>
        <Choice
          label="On"
          value={where}
          options={[
            { value: 'all', label: 'All channels' },
            { value: 'chosen', label: 'Chosen channels' },
          ]}
          onChange={setWhere}
        />
        {where === 'chosen' && (
          <>
            <div className="chips" role="group" aria-label="Channels to look at">
              {capture.channels.map((c) => (
                <Chip
                  key={c.index}
                  label={c.name && c.name !== `CH${c.index}` ? `CH${c.index} ${c.name}` : `CH${c.index}`}
                  isSelected={chosen.includes(c.index)}
                  onChange={(on) => setChosen((old) => (on ? [...old, c.index].sort((a, b) => a - b) : old.filter((x) => x !== c.index)))}
                >
                  {c.index}
                </Chip>
              ))}
            </div>
            <p className="note">
              {missing
                ? 'Choose the channels that belong to one bus. They are looked at as if the capture had no others.'
                : `${channelList(chosen)} ${chosen.length === 1 ? 'is' : 'are'} looked at as if the capture had no other channels: what fits exactly these signals.`}
            </p>
          </>
        )}
        {selection && (
          <Switch
            label="Only in the selection"
            note={`${time(selection[0] / rate)} to ${time(selection[1] / rate)}. Useful when a line carries different things at different times.`}
            value={inSelection}
            onChange={setInSelection}
          />
        )}
        <Button variant="primary" icon="search" isDisabled={missing || looking} onPress={look}>
          {where === 'chosen' && !missing ? `Look at ${channelList(chosen)}` : 'Look for protocols'}
        </Button>
      </section>

      {found && (
        <section className="form" aria-labelledby="pro-found">
          <div className="form__head">
            <h3 id="pro-found">Found</h3>
            {news.length > 1 && (
              <Button
                size="sm"
                variant="quiet"
                icon="plus"
                onPress={() =>
                  void (async () => {
                    for (const d of news) await addFound(capture.id, d);
                  })()
                }
              >
                Add all {news.length}
              </Button>
            )}
          </div>
          <p className="note" role="status">
            {headline(buses, looked)}
            {found.range ? ` Looked at ${time(found.range[0] / rate)} to ${time(found.range[1] / rate)}.` : ''}
          </p>
          {news.length > 0 && <p className="note">Nothing is decoded yet. Add the finds you agree with.</p>}
          {found.analysis.notes.map((n) => (
            <p key={n} className="note">
              {n}
            </p>
          ))}
          <ul className="finds" aria-label="Protocols found">
            {buses.flatMap((b) => b.chosen).map((d, i) => (
              <Find key={`${d.protocolId}:${d.channels.join(',')}:${i}`} capture={capture} known={known} found={d} best />
            ))}
          </ul>
          {unexplained.length > 0 && buses.some((b) => b.chosen.length) && (
            <p className="note">
              <Icon name="warn" size={13} /> Nothing explains {channelList(unexplained)}.
            </p>
          )}
          {others.length > 0 && (
            <details className="find__more">
              <summary>
                {others.length} other candidate{others.length === 1 ? '' : 's'}
              </summary>
              <p className="note">These fit less well, or share channels with a better find. Add one when you know better than the detection.</p>
              <ul className="finds" aria-label="Other candidates">
                {others.map((d, i) => (
                  <Find key={`${d.protocolId}:${d.channels.join(',')}:${i}`} capture={capture} known={known} found={d} best={false} />
                ))}
              </ul>
            </details>
          )}
          {ruledOut.length > 0 && (
            <details className="find__more">
              <summary>
                {ruledOut.length} protocol{ruledOut.length === 1 ? '' : 's'} ruled out
              </summary>
              <ul className="todo">
                {ruledOut.map((r, i) => (
                  <li key={`${r.protocolId}:${i}`}>
                    <b>
                      {nameOf(known, r.protocolId)} on {r.on}:
                    </b>{' '}
                    {r.because}
                  </li>
                ))}
              </ul>
            </details>
          )}
        </section>
      )}
    </>
  );
}
