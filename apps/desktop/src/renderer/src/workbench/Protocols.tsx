// Decoders in the inspector (docs/development/ui.md): the decoders the capture has, finding
// protocols on every channel or on chosen ones, and adding one by hand. A find is a row with its
// channels and how sure it is, the reasons a click away; it becomes a decoder only when the
// person adds it. The candidates that lost and the protocols ruled out are there to compare.
import { useEffect, useState } from 'react';
import { Button, Chip, Choice, Icon, IconButton, Switch } from '@logica/ui';
import { channelList, decoderFor, fresh, headline, percent, rolesText, sureness } from '../detections.ts';
import { count, int, rangeTimes } from '../format.ts';
import { inspect, run, useStore, type CaptureInfo, type ViewState } from '../store.ts';
import { addFound, LOOKING, lookFor, type Found } from './detect.ts';
import { useProtocols, type Protocols as Known } from './useProtocols.ts';
import { addStack, suggested, useStacks } from './stacks.ts';

const nameOf = (known: Known, id: string): string => known.find((p) => p.id === id)?.name ?? id;

function Find({ capture, known, found, best }: { capture: CaptureInfo; known: Known; found: Found; best: boolean }) {
  const protocol = known.find((p) => p.id === found.protocolId);
  const decoder = decoderFor(capture.decoders, found);
  const label = (key: string) => protocol?.settings.find((s) => s.key === key)?.label ?? key;
  const settings = Object.entries(found.settings).map(([key, value]) => `${label(key)}: ${String(value)}`);
  const why = Object.entries(found.notes)
    .filter(([key]) => !key.startsWith('role:'))
    .map(([key, n]) => `${label(key)}: ${n?.reason ?? ''}`);
  const name = protocol?.name ?? found.protocolId;
  return (
    <li className="find">
      <div className="find__row">
        <div className="find__text">
          <span className="find__name">{name}</span>
          <span className="find__wires">{rolesText(found.roles, protocol?.roles)}</span>
        </div>
        <span className="find__sure">
          {sureness(found.confidence)}
          <b>{percent(found.confidence)}</b>
        </span>
        {decoder ? (
          <Button size="sm" variant="quiet" label={`Open ${decoder.config.name}, decoded already`} onPress={() => inspect({ kind: 'decoder', id: decoder.id })}>
            Open
          </Button>
        ) : (
          <Button size="sm" variant={best ? 'primary' : 'default'} label={`Add ${name} on ${channelList(found.channels)}`} onPress={() => void addFound(capture.id, found)}>
            Add
          </Button>
        )}
      </div>
      {found.warnings.map((w) => (
        <p key={w} className="find__warn">
          <Icon name="warn" size={13} /> {w}
        </p>
      ))}
      <details className="find__more">
        <summary>Why, and its settings</summary>
        {settings.length > 0 && <p className="note">{settings.join(' · ')}</p>}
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
    </li>
  );
}

export function Protocols({ capture, view }: { capture: CaptureInfo; view: ViewState }) {
  const known = useProtocols();
  // what the decoders' data reads as: a flash in SPI frames, an EEPROM in I2C transfers
  const stacks = useStacks(capture);
  const inside = capture.decoders.flatMap((d) => suggested(stacks[d.id]).map((o) => ({ on: d, option: o })));
  const found = useStore((s) => (s.found?.capture === capture.id ? s.found : null));
  const looking = useStore((s) => s.busy.includes(LOOKING));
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
  const [selectionFrom, selectionTo] = selection ? rangeTimes(selection[0], selection[1], rate) : ['', ''];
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
      {capture.decoders.length > 0 && (
        <>
          <div className="hits__head">
            <h3 id="pro-decoders" className="find__title">
              In this capture
            </h3>
          </div>
          <ul className="rows" aria-labelledby="pro-decoders">
            {capture.decoders.map((d) => {
              const problems = Object.values(d.problemCounts).reduce<number>((n, c) => n + (c ?? 0), 0);
              return (
                <li key={d.id} className="rows__item">
                  <button className="rows__main" onClick={() => inspect({ kind: 'decoder', id: d.id })}>
                    <span className="hits__what">{d.config.name}</span>
                    <span className="rows__time">
                      {count(d.frames, 'frame')}
                      {problems ? ` · ${int(problems)} with a problem` : ''}
                    </span>
                  </button>
                  <IconButton label={`Remove ${d.config.name}`} icon="x" onPress={() => void run('decoder.remove', { capture: capture.id, decoder: d.id })} />
                </li>
              );
            })}
          </ul>
        </>
      )}
      {inside.length > 0 && (
        <section className="form" aria-labelledby="pro-inside">
          <div className="form__head">
            <h3 id="pro-inside">Found in what is decoded</h3>
          </div>
          <ul className="finds finds--inner" aria-labelledby="pro-inside">
            {inside.map(({ on, option: o }) => (
              <li key={`${on.id}:${o.protocol}`} className="find">
                <div className="find__row">
                  <div className="find__text">
                    <span className="find__name">{o.name}</span>
                    <span className="find__wires">in {on.config.name}</span>
                  </div>
                  <Button size="sm" variant="primary" label={`Add ${o.name} on ${on.config.name}`} onPress={() => void addStack(capture.id, on.id, o)}>
                    Add
                  </Button>
                </div>
                <p className="find__warn">{o.because}</p>
              </li>
            ))}
          </ul>
        </section>
      )}

      <section className="form" aria-labelledby="pro-look">
        <div className="form__head">
          <h3 id="pro-look">Add a decoder</h3>
        </div>
        <Choice
          label="Look on"
          value={where}
          options={[
            { value: 'all', label: 'All' },
            { value: 'chosen', label: 'Chosen' },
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
            <p className="note">{missing ? 'Choose the channels that belong to one bus.' : 'They are looked at as if the capture had no other channels.'}</p>
          </>
        )}
        {selection && (
          <Switch
            label="Only in the selection"
            note={`${selectionFrom} to ${selectionTo}. Useful when a line carries different things at different times.`}
            value={inSelection}
            onChange={setInSelection}
          />
        )}
        <div className="find__actions">
          <Button variant="primary" icon="search" isDisabled={missing || looking} onPress={look}>
            {where === 'chosen' && !missing ? `Find on ${channelList(chosen)}` : 'Find protocols'}
          </Button>
          <Button variant="quiet" icon="plus" onPress={() => inspect({ kind: 'add-decoder' })}>
            By hand
          </Button>
        </div>
      </section>

      {!found && looking && (
        <p className="note panel__empty" role="status">
          Looking at the signals…
        </p>
      )}
      {found && (
        <>
          <div className="hits__head">
            <span role="status">
              {headline(buses, looked)}
              {found.range ? ` Looked at ${rangeTimes(found.range[0], found.range[1], rate).join(' to ')}.` : ''}
            </span>
            <span className="grow" />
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
          <ul className="finds" aria-label="Protocols found">
            {buses.flatMap((b) => b.chosen).map((d, i) => (
              <Find key={`${d.protocolId}:${d.channels.join(',')}:${i}`} capture={capture} known={known} found={d} best />
            ))}
          </ul>
          {(found.analysis.notes.length > 0 || others.length > 0 || ruledOut.length > 0 || (unexplained.length > 0 && buses.some((b) => b.chosen.length))) && (
            <section className="form" aria-label="More about this look">
              {found.analysis.notes.map((n) => (
                <p key={n} className="note">
                  {n}
                </p>
              ))}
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
                  <ul className="finds finds--inner" aria-label="Other candidates">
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
      )}
    </>
  );
}
