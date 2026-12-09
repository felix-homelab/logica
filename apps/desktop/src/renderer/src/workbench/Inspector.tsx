// The inspector (docs/development/ui.md): what is selected, next to the rail, and the tools
// that work on the capture (search, measurements). A decoder with
// its channels and settings, a new decoder being set up, a channel with its name and colour, the
// list of all channels (hidden ones too), or a marker. Every change is a command, so it appears
// in the activity panel and can be undone.
import { useEffect, useRef, useState } from 'react';
import type { Output } from '@logica/api';
import { Button, Icon, IconButton, SearchSelect, Select, Switch, TextField } from '@logica/ui';
import { at, count, int, rangeTimes } from '../format.ts';
import { client } from '../bridge.ts';
import { inspect, jumpTo, notify, run, type CaptureInfo, type Inspected, type ViewState } from '../store.ts';
import { addMarker } from './markers.ts';
import { parseHex } from '../colourhex.ts';
import { regroup } from '../lanes.ts';
import { Protocols } from './Protocols.tsx';
import { lookFor } from './detect.ts';
import { useProtocols, type Protocol } from './useProtocols.ts';
import { addStack, useStacks, type StackOption } from './stacks.ts';
import { Search } from './Search.tsx';
import { Splitter } from '../Splitter.tsx';
import { SettingField } from './SettingField.tsx';
import { AnalogEditor, analogRange, exportAnalog } from './Analog.tsx';
import { Measure } from './Measure.tsx';
import type { DataFormat } from '../lanes.ts';
import { PALETTE } from '../blocks.ts';

type Decoder = CaptureInfo['decoders'][number];
type Setting = string | number | boolean;

/** Colours a channel can be given; the first choice is the palette's own. */
const COLOURS = ['#e54242', '#ff7f00', '#f5b041', '#26ad34', '#4cc3c3', '#007fff', '#c08cff', '#e38fd0'];
const FORMATS: { value: DataFormat; label: string }[] = [
  { value: 'ascii', label: 'ASCII' },
  { value: 'hex', label: 'Hex' },
  { value: 'decimal', label: 'Decimal' },
  { value: 'binary', label: 'Binary' },
];
/** "No channel" in a role's list; channel numbers are never negative. */
const NONE = -1;

const channelName = (c: CaptureInfo['channels'][number]): string => (c.name && c.name !== `CH${c.index}` ? `CH${c.index} ${c.name}` : `CH${c.index}`);

function Roles({
  capture,
  protocol,
  roles,
  onChange,
}: {
  capture: CaptureInfo;
  protocol: Protocol;
  roles: Record<string, number | null>;
  onChange: (key: string, channel: number | null) => void;
}) {
  return (
    <>
      {protocol.roles.map((r) => (
        <Select
          key={r.key}
          label={r.optional ? `${r.label} (optional)` : r.label}
          value={roles[r.key] ?? (r.optional ? NONE : null)}
          placeholder="Choose a channel"
          options={[...(r.optional ? [{ value: NONE, label: 'None' }] : []), ...capture.channels.map((c) => ({ value: c.index, label: channelName(c) }))]}
          onChange={(ch) => onChange(r.key, ch === NONE ? null : ch)}
        />
      ))}
    </>
  );
}

/** A decoder by its name, as a link that opens it. */
function DecoderLink({ decoder: d }: { decoder: Decoder }) {
  return (
    <button className="link" onClick={() => inspect({ kind: 'decoder', id: d.id })}>
      {d.config.name}
    </button>
  );
}

/**
 * The decoders that can read this one (SPI flash on SPI): what its data reads as comes first,
 * with the reason, and any other can be chosen by name. One is added only when the person says so.
 */
function OnThisDecoder({ capture, decoder: d, options }: { capture: CaptureInfo; decoder: Decoder; options: StackOption[] }) {
  const open = options.filter((o) => !o.decoder);
  const [picked, setPicked] = useState<string | null>(null);
  // what the data reads as is the one to add, until the person chooses another
  const chosen = open.find((o) => o.protocol === picked) ?? open.find((o) => o.found) ?? (open.length === 1 ? open[0] : undefined);
  const there = options.flatMap((o) => capture.decoders.filter((x) => x.id === o.decoder));
  return (
    <section className="form" aria-labelledby="insp-on">
      <div className="form__head">
        <h3 id="insp-on">Decoders on this one</h3>
      </div>
      <p className="note">Some protocols are spoken inside what {d.config.name} decoded. Their decoders read this decoder, not channels.</p>
      {there.length > 0 && (
        <p className="note">
          Read by{' '}
          {there.map((r, i) => (
            <span key={r.id}>
              {i > 0 && ', '}
              <DecoderLink decoder={r} />
            </span>
          ))}
          .
        </p>
      )}
      {open.length > 0 && (
        <>
          <SearchSelect
            label="Add"
            value={chosen?.protocol ?? null}
            placeholder="Type a name"
            empty="No decoder for this one has that name."
            options={open.map((o) => ({ value: o.protocol, label: o.name, ...(o.found ? { note: 'found' } : {}) }))}
            onChange={setPicked}
          />
          {chosen && (
            <p className="note" role="status">
              <b>{chosen.found ? 'Found: ' : 'Not found: '}</b>
              {chosen.because}
            </p>
          )}
          <Button variant={chosen?.found ? 'primary' : 'default'} icon="plus" isDisabled={!chosen} onPress={() => chosen && void addStack(capture.id, d.id, chosen)}>
            {chosen ? `Add ${chosen.name}` : 'Add'}
          </Button>
        </>
      )}
    </section>
  );
}

function DecoderView({ capture, decoder: d }: { capture: CaptureInfo; decoder: Decoder }) {
  const options = useStacks(capture)[d.id] ?? [];
  const protocol = useProtocols().find((p) => p.id === d.config.protocol);
  const below = d.config.input ? capture.decoders.find((x) => x.id === d.config.input) : undefined;
  const readers = capture.decoders.filter((x) => x.config.input === d.id);
  const ref = { capture: capture.id, decoder: d.id };
  const problems = Object.entries(d.problemCounts).filter(([, n]) => (n ?? 0) > 0);
  // decoding again can change how many problems there are: say so, since the rows may look the same
  const update = async (change: { settings?: Record<string, Setting>; roles?: Record<string, number | null> }) => {
    const r = await run('decoder.update', { ...ref, ...change });
    if (!r) return;
    const changes = r.problemChanges.map((c) => `${c.code}: ${c.before} → ${c.after}`);
    notify('neutral', changes.length ? `Decoded again. Problems changed: ${changes.join(', ')}.` : 'Decoded again; the problem counts did not change.');
  };
  return (
    <>
      <section className="form">
        <p className="note">
          {count(d.packets, 'packet')} · {count(d.frames, 'frame')} ·{' '}
          {problems.length ? (
            <span className="bad">
              <Icon name="warn" size={13} /> {problems.map(([code, n]) => `${int(n ?? 0)} ${code}`).join(', ')}
            </span>
          ) : (
            'no problems'
          )}
        </p>
        {d.notes.map((n) => (
          <p key={n} className="note">
            {n}
          </p>
        ))}
        <TextField
          label="Name"
          note="Shown above its channels, in the decoded table and to agents."
          value={d.config.name}
          isRequired
          onCommit={(name) => name && void run('decoder.update', { ...ref, name })}
        />
        <Select label="Show data as" value={d.config.dataFormat ?? 'ascii'} options={FORMATS} onChange={(dataFormat) => void run('decoder.update', { ...ref, dataFormat })} />
        <Switch
          label="Show a packet line"
          note="A second line under the data with each whole packet as one text: a UART line, an I2C transaction."
          value={d.config.packetLine ?? false}
          onChange={(packetLine) => void run('decoder.update', { ...ref, packetLine })}
        />
      </section>
      {d.config.input ? (
        <section className="form" aria-labelledby="insp-reads">
          <div className="form__head">
            <h3 id="insp-reads">Reads</h3>
          </div>
          <p className="note">
            {below ? <DecoderLink decoder={below} /> : d.config.input}, not channels: it decodes what that decoder decoded, and again whenever that one changes. To read another decoder, add this one
            from that decoder.
          </p>
        </section>
      ) : (
        protocol && (
          <section className="form" aria-labelledby="insp-channels">
            <div className="form__head">
              <h3 id="insp-channels">Channels</h3>
            </div>
            <Roles capture={capture} protocol={protocol} roles={d.config.roles} onChange={(key, ch) => void update({ roles: { ...d.config.roles, [key]: ch } })} />
          </section>
        )
      )}
      {protocol && protocol.settings.length > 0 && (
        <section className="form" aria-labelledby="insp-settings">
          <div className="form__head">
            <h3 id="insp-settings">Settings</h3>
          </div>
          {protocol.settings.map((s) => (
            <SettingField key={s.key} spec={s} value={d.config.settings[s.key]} onChange={(v) => void update({ settings: { [s.key]: v } })} />
          ))}
        </section>
      )}
      {options.length > 0 && <OnThisDecoder key={d.id} capture={capture} decoder={d} options={options} />}
      <section className="form">
        <Button
          icon="x"
          isDisabled={readers.length > 0}
          onPress={() => {
            void run('decoder.remove', ref);
            inspect(null);
          }}
        >
          Remove this decoder
        </Button>
        {readers.length > 0 ? (
          <p className="note">
            Read by{' '}
            {readers.map((r, i) => (
              <span key={r.id}>
                {i > 0 && ', '}
                <DecoderLink decoder={r} />
              </span>
            ))}
            , which has nothing to read without it: remove that first.
          </p>
        ) : (
          <p className="note">Its frames and its group go; the channels stay. Undo brings it back.</p>
        )}
      </section>
    </>
  );
}

function AddDecoder({ capture }: { capture: CaptureInfo }) {
  const all = useProtocols();
  // protocols on wires only: a decoder that reads another decoder (SPI flash) is added from that decoder
  const protocols = all.filter((p) => p.hasDecoder && p.stacksOn.length === 0);
  const [id, setId] = useState<string | null>(null);
  const [roles, setRoles] = useState<Record<string, number | null>>({});
  const [name, setName] = useState('');
  const chosen = protocols.find((p) => p.id === id);
  const missing = chosen?.roles.filter((r) => !r.optional && (roles[r.key] ?? null) === null) ?? [];
  const add = async () => {
    if (!chosen) return;
    const r = await run('decoder.add', { capture: capture.id, protocol: chosen.id, roles, ...(name ? { name } : {}) });
    if (r) inspect({ kind: 'decoder', id: r.decoder.id });
  };
  return (
    <section className="form">
      <p className="note">
        Choose the protocol and which channel carries which signal. &quot;Decoders&quot; in the toolbar suggests both when the signals are clear. What is spoken inside a protocol (an SPI flash, an I2C
        EEPROM) is added from that protocol&apos;s decoder.
      </p>
      <SearchSelect
        label="Protocol"
        value={id}
        placeholder="Type a name"
        empty="No protocol with that name reads channels."
        // the list is read from the engine once; until it is here there is nothing to choose
        isDisabled={protocols.length === 0}
        options={protocols.map((p) => ({
          value: p.id,
          label: p.name,
          ...(p.group && p.group !== p.name ? { note: p.group } : {}),
          // also found by what it is known as: RS-485 finds UART
          keywords: `${p.id} ${all.filter((a) => a.aliasOf === p.id).map((a) => a.name).join(' ')}`,
        }))}
        onChange={(next) => {
          setId(next);
          setRoles({});
        }}
      />
      {chosen && <Roles capture={capture} protocol={chosen} roles={roles} onChange={(key, ch) => setRoles({ ...roles, [key]: ch })} />}
      {chosen && <TextField label="Name (optional)" placeholder={chosen.name} note="Says what it is, such as EEPROM bus; the protocol's name otherwise." value={name} onCommit={setName} />}
      {chosen && missing.length > 0 && <p className="note">Still to choose: {missing.map((r) => r.label).join(', ')}.</p>}
      {chosen && (
        <Button variant="primary" icon="plus" isDisabled={missing.length > 0} onPress={() => void add()}>
          Add {chosen.name}
        </Button>
      )}
    </section>
  );
}

/**
 * Any colour for a channel, under the ready-made ones: the system's colour picker, or the colour
 * written as hex. The picker changes the channel when it is closed, not while a colour is tried,
 * so one choice is one entry in the history.
 */
function OwnColour({ colour, index, onPick }: { colour: string | null; index: number; onPick: (colour: string) => void }) {
  const input = useRef<HTMLInputElement>(null);
  const [bad, setBad] = useState<string | null>(null);
  const pick = useRef(onPick);
  pick.current = onPick;
  // the picker starts from the channel's colour: its own, or the palette's as it is on screen
  const current = parseHex(colour ?? '') ?? parseHex(getComputedStyle(document.documentElement).getPropertyValue(`--ch-${index % PALETTE}`)) ?? '#808080';
  const shown = useRef(current);
  shown.current = current;
  useEffect(() => {
    if (input.current) input.current.value = current;
  }, [current]);
  useEffect(() => {
    const el = input.current;
    if (!el) return;
    const on = () => {
      setBad(null);
      if (el.value.toLowerCase() !== shown.current) pick.current(el.value.toLowerCase());
    };
    el.addEventListener('change', on);
    return () => el.removeEventListener('change', on);
  }, []);
  return (
    <>
      <div className="owncolour">
        <input ref={input} type="color" className="owncolour__pick" defaultValue={current} aria-label="Pick any colour" title="Pick any colour" />
        <TextField
          label="Own colour, as hex"
          placeholder="#rrggbb"
          value={colour ? current : ''}
          onCommit={(text) => {
            const hex = parseHex(text);
            setBad(text && !hex ? text : null);
            if (hex && hex !== colour?.toLowerCase()) onPick(hex);
          }}
        />
      </div>
      {bad && (
        <p className="note" role="status">
          "{bad}" is not a colour. Write it as three or six hex digits, such as #26ad34.
        </p>
      )}
    </>
  );
}

function ChannelView({ capture, channel: c }: { capture: CaptureInfo; channel: CaptureInfo['channels'][number] }) {
  const ref = { capture: capture.id, channel: c.index };
  const users = capture.decoders.filter((d) => Object.values(d.config.roles).includes(c.index));
  return (
    <section className="form">
      <TextField
        label="Name"
        placeholder={`CH${c.index}`}
        note="What is wired to it, such as RESET. Agents see the name too."
        value={c.name === `CH${c.index}` ? '' : c.name}
        onCommit={(name) => void run('channel.rename', { ...ref, name: name || `CH${c.index}` })}
      />
      <div className="form__head">
        <span className="lg-label" id="insp-colour">
          Colour
        </span>
      </div>
      <div className="swatches" role="group" aria-labelledby="insp-colour">
        <button
          className="swatch"
          aria-label="The palette's colour for this channel"
          aria-pressed={!c.colour}
          style={{ ['--c' as string]: `var(--ch-${c.index % PALETTE})` }}
          onClick={() => void run('channel.colour', { ...ref, colour: null })}
        />
        {COLOURS.map((colour) => (
          <button
            key={colour}
            className="swatch"
            aria-label={`Colour ${colour}`}
            aria-pressed={c.colour?.toLowerCase() === colour}
            style={{ ['--c' as string]: colour }}
            onClick={() => void run('channel.colour', { ...ref, colour })}
          />
        ))}
      </div>
      <OwnColour key={c.index} colour={c.colour ?? null} index={c.index} onPick={(colour) => void run('channel.colour', { ...ref, colour })} />
      <TextField
        label="Group"
        placeholder="None"
        note="Channels with the same group sit together under its name, such as Address bus. Empty takes it out. A channel a decoder reads stays with the decoder."
        value={c.group ?? ''}
        onCommit={(name) => {
          const next = regroup(capture.channels, c.index, name);
          if (next) void run('channel.group', { capture: capture.id, ...next });
        }}
      />
      <Switch
        label="Show in the waveform"
        note="A hidden channel is still recorded, decoded and searched; it only takes no room."
        value={!c.hidden}
        onChange={(shown) => void run('channel.hide', { ...ref, hidden: !shown })}
      />
      {users.length > 0 && (
        <p className="note">
          Read by{' '}
          {users.map((d, i) => (
            <span key={d.id}>
              {i > 0 && ', '}
              <button className="link" onClick={() => inspect({ kind: 'decoder', id: d.id })}>
                {d.config.name}
              </button>
            </span>
          ))}
          .
        </p>
      )}
      <Button
        icon="search"
        onPress={() => {
          inspect({ kind: 'protocols' });
          void lookFor(capture, { channels: [c.index], range: null });
        }}
      >
        Look for a protocol on this channel
      </Button>
      <Button variant="quiet" onPress={() => inspect({ kind: 'channels' })}>
        All channels
      </Button>
    </section>
  );
}

function ChannelsView({ capture }: { capture: CaptureInfo }) {
  const hidden = capture.channels.filter((c) => c.hidden).length;
  const all = capture.channels.length;
  const channels = all === 1 ? 'channel' : 'channels';
  return (
    <>
      <section className="form">
        <p className="note">
          {hidden
            ? `${hidden} of ${all} ${channels} ${all === 1 ? 'is' : 'are'} hidden.`
            : `All ${all} ${channels} ${all === 1 ? 'is' : 'are'} shown.`}{' '}
          Choose one for its name and colour.
        </p>
      </section>
      <ul className="rows">
        {capture.channels.map((c) => (
          <li key={c.index} className="rows__item" data-hidden={c.hidden || undefined}>
            <button className="rows__main" onClick={() => inspect({ kind: 'channel', index: c.index })}>
              <i className="dot" style={{ ['--c' as string]: c.colour ?? `var(--ch-${c.index % PALETTE})` }} />
              {channelName(c)}
            </button>
            <IconButton
              label={c.hidden ? `Show ${channelName(c)}` : `Hide ${channelName(c)}`}
              icon="eye"
              isSelected={!c.hidden}
              onPress={() => void run('channel.hide', { capture: capture.id, channel: c.index, hidden: !c.hidden })}
            />
          </li>
        ))}
      </ul>
      <section className="form" aria-labelledby="insp-analog">
        <div className="form__head">
          <h3 id="insp-analog">Virtual analog channels</h3>
        </div>
        <p className="note">Values read out of the digital signals, drawn as a curve: a PWM level, the codes of an ADC on SPI or I2C, parallel pins.</p>
      </section>
      {capture.analog.length > 0 && (
        <ul className="rows">
          {capture.analog.map((a) => (
            <li key={a.id} className="rows__item">
              <button className="rows__main" onClick={() => inspect({ kind: 'analog', id: a.id })}>
                {a.config.name}
                <span className="rows__time">{analogRange(a)}</span>
              </button>
            </li>
          ))}
        </ul>
      )}
      <section className="form">
        <Button icon="plus" onPress={() => inspect({ kind: 'add-analog' })}>
          Add a virtual analog channel
        </Button>
        {capture.analog.length > 0 && (
          <Button icon="export" onPress={() => void exportAnalog(capture)}>
            Export the values as CSV
          </Button>
        )}
      </section>
    </>
  );
}

function MarkerView({ capture, marker: m, view }: { capture: CaptureInfo; marker: CaptureInfo['markers'][number]; view: ViewState }) {
  const ref = { capture: capture.id, marker: m.id };
  const range = m.end !== null && m.end !== undefined;
  const a = view.cursorA;
  const selection = view.selection && view.selection[1] > view.selection[0] ? view.selection : null;
  const agent = m.by.startsWith('agent:');
  const ends = range ? rangeTimes(m.at, m.end!, capture.sampleRateHz) : null;
  return (
    <section className="form">
      <p className="note">
        At{' '}
        {ends
          ? `${ends[0]} (sample ${int(m.at)}), to ${ends[1]} (sample ${int(m.end ?? m.at)}).`
          : `${at(m.at, capture.sampleRateHz)}.`}{' '}
        {agent ? `Set by ${m.by.slice(6)}, an agent.` : 'Set by you.'}
      </p>
      <TextField label="Label" value={m.label} isRequired onCommit={(label) => label && void run('marker.update', { ...ref, label })} />
      <TextField
        label="Note"
        placeholder="What is here"
        value={m.note ?? ''}
        onCommit={(note) => void run('marker.update', note ? { ...ref, note } : { ...ref, clearNote: true })}
      />
      <Button onPress={() => jumpTo(capture, m.at, m.end ?? m.at)}>Show it</Button>
      <div className="form__head">
        <h3>Move it</h3>
      </div>
      <Button isDisabled={a === null || (a === m.at && !range)} onPress={() => a !== null && void run('marker.update', { ...ref, at: a, clearEnd: true })}>
        To cursor A
      </Button>
      <Button isDisabled={!selection} onPress={() => selection && void run('marker.update', { ...ref, at: selection[0], end: selection[1] })}>
        Over the selection
      </Button>
      <p className="note">
        {a === null && !selection
          ? 'Set cursor A with "Measure a stretch" or the [ key, or hold Shift and drag to select a stretch; then the marker can go there.'
          : range
            ? 'It marks a stretch now. "To cursor A" makes it a single place again.'
            : 'Over a selection it marks the whole stretch.'}
      </p>
      <Button
        icon="x"
        onPress={() => {
          void run('marker.remove', ref);
          inspect(null);
        }}
      >
        Remove this marker
      </Button>
      <Button variant="quiet" onPress={() => inspect({ kind: 'markers' })}>
        All markers
      </Button>
    </section>
  );
}

function MarkersView({ capture, view }: { capture: CaptureInfo; view: ViewState }) {
  const markers = [...capture.markers].sort((a, b) => a.at - b.at);
  const where = view.selection ? 'over the selection' : view.cursorA !== null ? 'at cursor A' : 'in the middle of the view';
  return (
    <>
      <section className="form">
        <Button icon="plus" onPress={() => void addMarker(capture, view)}>
          Add a marker
        </Button>
        <p className="note">It is set {where}. A marker names a place in the capture; it is saved with it and agents see it.</p>
      </section>
      {markers.length === 0 ? (
        <p className="note panel__empty">No markers yet.</p>
      ) : (
        <ul className="rows">
          {markers.map((m) => (
            <li key={m.id} className="rows__item">
              <button className="rows__main" onClick={() => inspect({ kind: 'marker', id: m.id })}>
                <Icon name={m.by.startsWith('agent:') ? 'agent' : 'marker'} size={14} />
                {m.label}
                <span className="rows__time">{at(m.at, capture.sampleRateHz)}</span>
              </button>
            </li>
          ))}
        </ul>
      )}
    </>
  );
}

/** The title and the body for what is selected; null when it is gone (removed, undone). */
function content(capture: CaptureInfo, what: Inspected, view: ViewState): { title: string; body: React.ReactNode } | null {
  switch (what.kind) {
    case 'add-analog':
      return { title: 'Add a virtual analog channel', body: <AnalogEditor key="new" capture={capture} /> };
    case 'analog': {
      const a = capture.analog.find((x) => x.id === what.id);
      return a ? { title: a.config.name, body: <AnalogEditor key={a.id} capture={capture} editing={a} /> } : null;
    }
    case 'search':
      return { title: 'Search', body: <Search key={capture.id} capture={capture} /> };
    case 'measure':
      return { title: 'Measurements', body: <Measure key={capture.id} capture={capture} view={view} /> };
    case 'markers':
      return { title: 'Markers', body: <MarkersView capture={capture} view={view} /> };
    case 'add-decoder':
      return { title: 'Add a decoder', body: <AddDecoder capture={capture} /> };
    case 'protocols':
      return { title: 'Decoders', body: <Protocols key={capture.id} capture={capture} view={view} /> };
    case 'channels':
      return { title: 'Channels', body: <ChannelsView capture={capture} /> };
    case 'decoder': {
      const d = capture.decoders.find((x) => x.id === what.id);
      return d ? { title: d.config.name, body: <DecoderView key={d.id} capture={capture} decoder={d} /> } : null;
    }
    case 'channel': {
      const c = capture.channels.find((x) => x.index === what.index);
      return c ? { title: channelName(c), body: <ChannelView key={c.index} capture={capture} channel={c} /> } : null;
    }
    case 'marker': {
      const m = capture.markers.find((x) => x.id === what.id);
      return m ? { title: `Marker ${m.label}`, body: <MarkerView key={m.id} capture={capture} marker={m} view={view} /> } : null;
    }
  }
}

export function Inspector({ capture, what, view }: { capture: CaptureInfo; what: Inspected; view: ViewState }) {
  const shown = content(capture, what, view);
  // what was selected is gone (removed, undone): the panel goes with it. Something just added
  // is not in the session yet when it is selected, so only what was shown once can be gone.
  const key = JSON.stringify(what);
  const seen = useRef<string | null>(null);
  const gone = !shown;
  useEffect(() => {
    if (!gone) seen.current = key;
    else if (seen.current === key) inspect(null);
  }, [gone, key]);
  if (!shown) return null;
  return (
    <aside className="side insp" aria-label="Inspector">
      <Splitter panel="inspector" edge="left" />
      <div className="panel__head">
        <h2>{shown.title}</h2>
        <span className="grow" />
        <IconButton label="Close the inspector" icon="x" onPress={() => inspect(null)} />
      </div>
      <div className="panel__scroll">{shown.body}</div>
    </aside>
  );
}
