// The device panel (docs/development/ui.md): choose an analyser, how it captures (mode, rate,
// length, threshold, channels), a hardware trigger as steps, and start. The checks of
// captureplan.ts say what is wrong while choosing, not after pressing start. A device's outputs
// are below; they are off until the person switches one on here and confirms it.
import { useEffect, useMemo, useRef, useState } from 'react';
import { Button, Chip, Choice, Confirm, Icon, IconButton, NumberField, Select, Slider, Switch } from '@logica/ui';
import { count, hz, rate, time } from '../format.ts';
import { afterReloadText, beforeReloadText, chipName, heldText } from '../heldinputs.ts';
import { abilityFacts, aboutText, identityFacts, INCAPABLE, incapable, ownFirmware, wentOffText, type Fact } from '../deviceabout.ts';
import { FirmwareBadge } from '../FirmwareBadge.tsx';
import { FirmwareOffer } from '../FirmwareOffer.tsx';
import { activate, isAgent, notify, refresh, run, useDeviceWatch, useStore, who, type Session } from '../store.ts';
import {
  captureToReplace,
  channelLabel,
  configFor,
  DEFAULT_THRESHOLD_VOLTS,
  defaultChoice,
  problems,
  samplesFor,
  lengthFor,
  mostSamples,
  rateNote,
  TRIGGER_COUNT_MAX,
  untilStoppedText,
  withOfferedRate,
  type Caps,
  type Choice as Plan,
  type Length,
  type Mode,
  type TriggerCondition,
  type TriggerKind,
  type TriggerLevel,
} from '../captureplan.ts';
import { alignInput, alongPlan, sharedDefault, togetherProblems, type Along } from '../together.ts';
import { DEFAULT_KEEP, keepInput, keepText, WHOLE, WHOLE_NOTE, type Keep } from '../ring.ts';

type DeviceEntry = Session['devices'][number];

/** What the panel remembers per kind of device. */
interface Stored {
  plan: Plan;
  length: Length;
  unit: Unit;
  /** Keep only the newest part of a capture until stopped (absent in settings stored before). */
  keep?: Keep;
}

type Unit = 'µs' | 'ms' | 's';
const UNIT: Record<Unit, number> = { µs: 1e-6, ms: 1e-3, s: 1 };
const KINDS: { value: TriggerKind; label: string }[] = [
  { value: 'rising', label: 'rises' },
  { value: 'falling', label: 'falls' },
  { value: 'change', label: 'changes' },
  { value: 'high', label: 'is high' },
  { value: 'low', label: 'is low' },
];
/** Where the trigger sits in a Buffer capture when the person has not moved it. */
const DEFAULT_POSITION = 10;

const storeKey = (d: DeviceEntry) => `logica.plan:${d.info.driver}:${d.info.model}`;

/** The remembered settings for this kind of device, when they still fit what it offers. */
function load(d: DeviceEntry): Stored {
  const caps: Caps = d.capabilities;
  const fresh: Stored = { plan: defaultChoice(caps, d.info.model), length: { untilStopped: false, seconds: 0.1 }, unit: 'ms' };
  try {
    const s = JSON.parse(localStorage.getItem(storeKey(d)) ?? 'null') as Stored | null;
    if (!s || !Array.isArray(s.plan?.channels)) return fresh;
    const fits = s.plan.channels.every((c) => caps.channels.includes(c)) && caps.modes.includes(s.plan.mode) && s.unit in UNIT;
    // a rate that is no longer offered (the window once offered slower ones) becomes the lowest offered
    return fits ? { ...s, plan: withOfferedRate({ ...s.plan, title: fresh.plan.title }, caps) } : fresh;
  } catch {
    return fresh;
  }
}

function stateOf(d: DeviceEntry): string {
  if (d.info.problem) return 'Cannot be opened';
  const why = incapable(d.info);
  if (why) return INCAPABLE[why];
  if (d.capturing) return 'Capturing';
  if (d.holder && d.holder !== 'user') return `In use by ${who(d.holder)}`;
  return d.connected ? 'Ready' : 'Found';
}

/** Another analyser that captures along, with its entry in the session. */
type AlongDevice = Along & { entry: DeviceEntry };

/**
 * Connects if needed, sends the settings and starts; the new capture comes to the front, in a tab
 * of its own or in place of the capture in front (the setting "A new capture"). The
 * analysers in `along` are set up first and capture into the same capture, lined up by `align`.
 */
async function start(d: DeviceEntry, s: Stored, along: AlongDevice[] = [], align?: Record<string, number>): Promise<void> {
  const device = d.info.id;
  // what is in front now, before anything changes: the setting may have the new capture replace it
  const session = useStore.getState();
  const front = session.home ? undefined : (session.session?.captures.find((c) => c.id === session.session?.active) ?? session.session?.captures[0]);
  const replaced = captureToReplace(session.settings?.newCapture ?? 'tab', front);
  if (!d.connected && !(await run('device.connect', { device }))) return;
  if (!(await run('device.configure', { device, config: configFor(d.capabilities, s.plan, s.length) }))) return;
  for (const o of along) {
    const plan = alongPlan(s.plan, o.plan);
    if (!o.entry.connected && !(await run('device.connect', { device: o.id }))) return;
    if (!(await run('device.configure', { device: o.id, config: configFor(o.caps, plan, lengthFor(plan.mode, s.length)) }))) return;
  }
  const r = await run('capture.start', {
    device,
    title: s.plan.title.trim(),
    wait: false,
    ...(along.length ? { with: along.map((o) => o.id) } : {}),
    ...(align ? { align } : {}),
    ...keepInput(s.plan.mode, s.length.untilStopped, s.keep),
  });
  if (r?.capture) activate(r.capture.id);
  // started from the Start screen, the capture would otherwise run behind it, unseen
  else if (r) useStore.setState({ home: false });
  // only once the start was accepted: one that was refused leaves the old capture open. The new
  // capture is in the session from its first data, and comes to the front by itself then.
  if (r && replaced && replaced !== r.capture?.id) await run('capture.close', { capture: replaced });
  refresh();
}

function Trigger({ caps, plan, seconds, onPlan }: { caps: Caps; plan: Plan; seconds: number | null; onPlan: (p: Plan) => void }) {
  const levels = plan.trigger?.levels ?? [];
  const most = caps.triggerLevels ?? 0;
  const position = plan.trigger?.positionPercent ?? DEFAULT_POSITION;
  const channel = plan.channels[0] ?? caps.channels[0] ?? 0;
  const setLevels = (next: TriggerLevel[]) =>
    onPlan({ ...plan, trigger: next.length ? { levels: next, positionPercent: position } : null });
  const setCondition = (li: number, ci: number, c: TriggerCondition | null) =>
    setLevels(
      levels
        .map((l, i) => (i !== li ? l : { ...l, conditions: c ? l.conditions.map((x, j) => (j === ci ? c : x)) : l.conditions.filter((_, j) => j !== ci) }))
        .filter((l) => l.conditions.length > 0),
    );
  const channels = caps.channels.map((ch) => ({ value: ch, label: channelLabel(caps, ch), isDisabled: !plan.channels.includes(ch) }));
  return (
    <section className="form" aria-labelledby="dev-trigger">
      <div className="form__head">
        <h3 id="dev-trigger">Trigger</h3>
        <Button
          size="sm"
          variant="quiet"
          icon="plus"
          isDisabled={levels.length >= most}
          onPress={() => setLevels([...levels, { conditions: [{ channel, kind: 'falling' }], count: 1, continuous: false }])}
        >
          Add step
        </Button>
      </div>
      {levels.length === 0 && <p className="note">No trigger: the capture starts at once. Add a step to wait for an edge or a level first.</p>}
      <ol className="steps">
        {levels.map((l, li) => (
          <li key={li} className="step">
            <span className="step__n">{li + 1}</span>
            <div className="step__body">
              {l.conditions.map((c, ci) => (
                <div key={ci} className="step__row">
                  {ci > 0 && <span className="note">while</span>}
                  <Select label={`Step ${li + 1}, condition ${ci + 1}: channel`} hideLabel value={c.channel} options={channels} onChange={(ch) => setCondition(li, ci, { ...c, channel: ch })} />
                  <Select label={`Step ${li + 1}, condition ${ci + 1}: what it does`} hideLabel value={c.kind} options={KINDS} onChange={(kind) => setCondition(li, ci, { ...c, kind })} />
                  <IconButton label={ci === 0 && l.conditions.length === 1 ? `Remove step ${li + 1}` : 'Remove this condition'} icon="x" onPress={() => setCondition(li, ci, null)} />
                </div>
              ))}
              <Button
                size="sm"
                variant="quiet"
                onPress={() => setLevels(levels.map((x, i) => (i === li ? { ...x, conditions: [...x.conditions, { channel, kind: 'high' }] } : x)))}
              >
                Add a condition
              </Button>
              <div className="step__more">
                <NumberField
                  label={`Step ${li + 1}: count`}
                  note={l.count > 1 ? `It must happen ${l.count} times before ${li === levels.length - 1 ? 'the capture triggers' : 'the next step counts'}.` : 'How often it must happen; once is usual.'}
                  min={1}
                  max={TRIGGER_COUNT_MAX}
                  value={l.count}
                  onChange={(count) => setLevels(levels.map((x, i) => (i === li ? { ...x, count } : x)))}
                />
                <Switch
                  label={`Step ${li + 1} keeps triggering`}
                  note="The trigger stays on this step instead of moving on to the next."
                  value={l.continuous}
                  onChange={(continuous) => setLevels(levels.map((x, i) => (i === li ? { ...x, continuous } : x)))}
                />
              </div>
            </div>
          </li>
        ))}
      </ol>
      {levels.length > 1 && <p className="note">The steps happen one after the other; the capture triggers on the last.</p>}
      {levels.length > 0 && plan.mode === 'buffer' && (
        <>
          <Slider
            label="Position"
            value={position}
            min={1}
            max={99}
            format={(v) => `${v} %`}
            onChange={(positionPercent) => onPlan({ ...plan, trigger: { levels, positionPercent } })}
          />
          {seconds !== null && (
            <p className="note">
              Keeps {time((seconds * position) / 100)} before the trigger and {time((seconds * (100 - position)) / 100)} after it.
            </p>
          )}
        </>
      )}
      {levels.length > 0 && plan.mode === 'stream' && <p className="note">A Stream capture starts at its trigger.</p>}
    </section>
  );
}

function Outputs({ device }: { device: DeviceEntry }) {
  const [open, setOpen] = useState(false);
  const [confirm, setConfirm] = useState<number | null>(null);
  const [drafts, setDrafts] = useState<Record<number, { hz: number; duty: number }>>({});
  const total = device.capabilities.outputs;
  const state = (i: number) => device.outputs.find((o) => o.index === i);
  // the driver switches every output off when the device is connected or let go
  const isOn = (i: number) => device.connected && (state(i)?.enabled ?? false);
  const wave = (i: number) => drafts[i] ?? { hz: state(i)?.frequencyHz ?? 1000, duty: state(i)?.dutyPercent ?? 50 };
  const on = Array.from({ length: total }, (_, i) => i).filter(isOn);
  // what was on at the last look: what is off now without the switch here was switched off elsewhere
  const wasOn = useRef(on);
  const [wentOff, setWentOff] = useState<number[]>([]);
  useEffect(() => {
    const gone = wasOn.current.filter((i) => !on.includes(i));
    wasOn.current = on;
    if (gone.length > 0 && device.connected) setWentOff(gone);
  }, [on.join()]);

  const send = async (index: number, enabled: boolean, w = wave(index)) => {
    const id = device.info.id;
    setWentOff([]);
    if (!enabled) wasOn.current = wasOn.current.filter((i) => i !== index);
    if (!device.connected && !(await run('device.connect', { device: id }))) return;
    const sent = await run('output.set', { device: id, output: { index, enabled, frequencyHz: w.hz, dutyPercent: w.duty } });
    // the engine's state is the truth from here on
    if (sent) setDrafts(({ [index]: _, ...rest }) => rest);
    refresh();
  };
  // a running output takes new settings as soon as they are entered
  const edit = (index: number, change: Partial<{ hz: number; duty: number }>) => {
    const next = { ...wave(index), ...change };
    setDrafts((all) => ({ ...all, [index]: next }));
    if (isOn(index)) void send(index, true, next);
  };

  return (
    <section className="form" aria-labelledby="dev-outputs">
      <div className="form__head">
        <h3 id="dev-outputs">Outputs</h3>
        <Button size="sm" variant="quiet" onPress={() => setOpen(!open)}>
          {open ? 'Hide' : 'Set up'}
        </Button>
      </div>
      <p className="note">
        {!device.connected && device.disconnectedWhy
          ? device.disconnectedWhy
          : on.length === 0
            ? total === 1
              ? 'The PWM output is off. An output drives its pin, so it is switched on here and confirmed; an agent cannot switch it on.'
              : `All ${total} PWM outputs are off. An output drives its pin, so each is switched on here and confirmed; an agent cannot switch one on.`
            : `On: ${on.map((i) => `output ${i} (${hz(wave(i).hz)}, ${wave(i).duty} %)`).join(', ')}.`}
      </p>
      {device.connected && wentOff.length > 0 && (
        <p className="note" role="status">
          {wentOffText(wentOff)}
        </p>
      )}
      {open &&
        Array.from({ length: total }, (_, i) => (
          <div key={i} className="output" role="group" aria-label={`Output ${i}`}>
            <Switch label={`Output ${i}`} note={isOn(i) ? 'On' : !device.connected && device.disconnectedWhy ? 'Not known' : 'Off'} value={isOn(i)} onChange={(next) => (next ? setConfirm(i) : void send(i, false))} />
            <NumberField label="Frequency (Hz)" min={1} value={wave(i).hz} onChange={(hz) => edit(i, { hz })} />
            <NumberField label="Duty (%)" min={0} max={100} value={wave(i).duty} onChange={(duty) => edit(i, { duty })} />
          </div>
        ))}
      <Confirm
        isOpen={confirm !== null}
        title="Switch this output on?"
        confirmLabel="Switch it on"
        cancelLabel="Keep it off"
        onCancel={() => setConfirm(null)}
        onConfirm={() => {
          if (confirm !== null) void send(confirm, true);
          setConfirm(null);
        }}
      >
        {confirm !== null &&
          `The device drives output ${confirm} at ${hz(wave(confirm).hz)} and ${wave(confirm).duty} % duty while it is on. Make sure whatever is wired to it can take that.`}
      </Confirm>
    </section>
  );
}

/** Inputs the analyser holds HIGH (#449), why that is no signal, and the reload that frees them. */
function Held({ device }: { device: DeviceEntry }) {
  const [confirm, setConfirm] = useState(false);
  const [busy, setBusy] = useState(false);
  // what the last reload did, said while the held inputs are still the ones it left
  const [reloaded, setReloaded] = useState<{ text: string; left: string } | null>(null);
  const held = device.heldInputs ?? [];
  if (held.length === 0 && reloaded === null) return null;
  const name = (ch: number) => channelLabel(device.capabilities, ch);
  const reload = async () => {
    setBusy(true);
    setReloaded(null);
    const r = await run('device.reload', { device: device.info.id });
    if (r) setReloaded({ text: afterReloadText(held, r.held, name), left: r.held.join() });
    setBusy(false);
    await refresh();
  };
  return (
    <section className="form" aria-labelledby="dev-held">
      <div className="form__head">
        <h3 id="dev-held">
          <span className="held-mark" aria-hidden="true" /> Held HIGH
        </h3>
      </div>
      <p className="note" role="status">
        {busy ? 'Reloading the FPGA…' : reloaded?.left === held.join() ? reloaded.text : heldText(held, name)}
      </p>
      {held.length > 0 && (
        <Button size="sm" isDisabled={busy || device.capturing} onPress={() => setConfirm(true)}>
          Reload the FPGA…
        </Button>
      )}
      <Confirm
        isOpen={confirm}
        title="Reload the FPGA?"
        confirmLabel="Reload"
        cancelLabel="Not now"
        onCancel={() => setConfirm(false)}
        onConfirm={() => {
          setConfirm(false);
          void reload();
        }}
      >
        {beforeReloadText(held, name, device.outputs.some((o) => o.enabled))}
      </Confirm>
    </section>
  );
}

function Setup({ device, others }: { device: DeviceEntry; others: DeviceEntry[] }) {
  const caps: Caps = device.capabilities;
  const [stored, setStored] = useState<Stored>(() => load(device));
  const { plan, unit } = stored;
  // only a Stream runs until it is stopped: a Buffer capture keeps its duration
  const length = lengthFor(plan.mode, stored.length);
  const most = mostSamples(caps, plan.channels.length, plan.mode);
  useEffect(() => {
    try {
      localStorage.setItem(storeKey(device), JSON.stringify(stored));
    } catch {
      // a full or closed store only means the settings are not remembered
    }
  }, [stored, device]);
  const setPlan = (next: Plan) => setStored((s) => ({ ...s, plan: next }));
  const taken = !!device.holder && device.holder !== 'user';
  // other analysers captured along into the same capture, and the signal they are lined up by
  const [alongIds, setAlongIds] = useState<string[]>([]);
  const [sharedOn, setSharedOn] = useState(false);
  const [sharedChosen, setSharedChosen] = useState<Record<string, number>>({});
  const busy = (o: DeviceEntry) => (o.capturing ? 'It is capturing now.' : o.holder && o.holder !== 'user' ? `${who(o.holder)} is using it.` : null);
  const alongKey = others
    .filter((o) => alongIds.includes(o.info.id) && !busy(o))
    .map((o) => `${o.info.id}:${o.connected}`)
    .join('|');
  const along = useMemo<AlongDevice[]>(
    () => others.filter((o) => alongIds.includes(o.info.id) && !busy(o)).map((o) => ({ id: o.info.id, model: o.info.model, caps: o.capabilities, plan: load(o).plan, entry: o })),
    // alongKey stands for the analysers chosen and whether they are connected
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [alongKey],
  );
  const sharedAt = (id: string, c: Caps, channels: number[]) => sharedChosen[id] ?? sharedDefault(c, channels);
  const shared = sharedOn && along.length ? Object.fromEntries([[device.info.id, sharedAt(device.info.id, caps, plan.channels)], ...along.map((o) => [o.id, sharedAt(o.id, o.caps, o.plan.channels)])]) : null;
  const wrong = [...problems(caps, plan, length, rate), ...togetherProblems({ id: device.info.id, plan }, along, length, shared, rate)];
  const samples = samplesFor(caps, plan.rateHz, length);
  const toggle = (ch: number, on: boolean) => setPlan({ ...plan, channels: on ? [...plan.channels, ch].sort((a, b) => a - b) : plan.channels.filter((c) => c !== ch) });
  const [low, high, step] = caps.threshold ?? [0, 0, 0];

  return (
    <>
      <div className="panel__scroll">
        {taken && (
          <div className="panel__row">
            <span className="note">
              {who(device.holder!)} is using this analyser{isAgent(device.holder) ? ' (an agent)' : ''}. Taking over stops what it is doing with it.
            </span>
            <Button size="sm" onPress={() => void run('lease.take', { device: device.info.id }).then(refresh)}>
              Take over
            </Button>
          </div>
        )}
        <section className="form" aria-labelledby="dev-capture">
          <div className="form__head">
            <h3 id="dev-capture">Capture</h3>
          </div>
          {caps.modes.length > 1 && (
            <Choice
              label="Mode"
              value={plan.mode}
              options={caps.modes.map((m) => ({ value: m, label: m === 'buffer' ? 'Buffer' : 'Stream' }))}
              onChange={(mode: Mode) => setPlan({ ...plan, mode })}
            />
          )}
          {caps.modes.length > 1 && (
            <p className="note">
              {plan.mode === 'buffer'
                ? 'Buffer records into the analyser at any rate, then reads it out: short and fast.'
                : 'Stream sends the data while it records: long, at the rates the connection keeps up with.'}
            </p>
          )}
          <Select
            label="Sample rate"
            value={plan.rateHz}
            // a rate the device cannot do with this many channels in this mode is offered, but marked
            options={caps.ratesHz.map((r) => {
              const note = rateNote(caps, plan.channels.length, r, plan.mode);
              return { value: r, label: note ? `${rate(r)} (${note})` : rate(r) };
            })}
            onChange={(rateHz) => setPlan({ ...plan, rateHz })}
          />
          {plan.mode === 'stream' && (
            <Switch
              label="Until I stop it"
              value={length.untilStopped}
              onChange={(untilStopped) => setStored((s) => ({ ...s, length: { ...s.length, untilStopped } }))}
            />
          )}
          {plan.mode === 'stream' && length.untilStopped && (
            <>
              <Switch
                label="Keep only the newest part"
                value={stored.keep?.on ?? false}
                onChange={(on) => setStored((s) => ({ ...s, keep: { ...(s.keep ?? DEFAULT_KEEP), on } }))}
              />
              {stored.keep?.on && (
                <>
                  <NumberField
                    label="Seconds to keep"
                    min={1}
                    value={stored.keep.seconds}
                    onChange={(seconds) => setStored((s) => ({ ...s, keep: { ...(s.keep ?? DEFAULT_KEEP), seconds } }))}
                  />
                  <p className="note">{keepText(stored.keep.seconds)}</p>
                  <Switch
                    label={WHOLE}
                    note={WHOLE_NOTE}
                    value={stored.keep.whole ?? false}
                    onChange={(whole) => setStored((s) => ({ ...s, keep: { ...(s.keep ?? DEFAULT_KEEP), whole } }))}
                  />
                </>
              )}
            </>
          )}
          {!(plan.mode === 'stream' && length.untilStopped) && (
            <div className="form__pair">
              <NumberField
                label="Duration"
                min={0}
                value={Number((length.seconds / UNIT[unit]).toPrecision(9))}
                onChange={(v) => setStored((s) => ({ ...s, length: { ...s.length, seconds: v * UNIT[unit] } }))}
              />
              <Select
                label="Unit of the duration"
                hideLabel
                value={unit}
                options={(Object.keys(UNIT) as Unit[]).map((u) => ({ value: u, label: u }))}
                onChange={(u) => setStored((s) => ({ ...s, unit: u, length: { ...s.length, seconds: (s.length.seconds / UNIT[s.unit]) * UNIT[u] } }))}
              />
            </div>
          )}
          <p className="note">
            {plan.mode === 'stream' && length.untilStopped
              ? untilStoppedText(caps, plan.rateHz)
              : // the limit is worth saying where the channels decide it or the capture comes near it
                `${count(samples, 'sample')} per channel${
                  most && (most.byChannels || samples * 1000 >= most.samples)
                    ? ` of at most ${most.samples.toLocaleString('en-US')}${most.byChannels ? ` with ${plan.channels.length} channel${plan.channels.length === 1 ? '' : 's'}: ${time(most.samples / plan.rateHz)} at this rate` : ''}`
                    : ''
                }.`}
          </p>
          {caps.threshold && (
            <>
              <NumberField
                label="Threshold (V)"
                min={low}
                max={high}
                step={step}
                value={plan.thresholdVolts ?? DEFAULT_THRESHOLD_VOLTS}
                onChange={(thresholdVolts) => setPlan({ ...plan, thresholdVolts })}
              />
              <p className="note">A signal above this voltage reads as 1. About half the logic level: 0.9 V for 1.8 V logic, 1.6 V for 3.3 V, 2.5 V for 5 V.</p>
            </>
          )}
          <div className="form__head">
            <span className="lg-label" id="dev-channels">
              Channels
            </span>
            <span className="note">
              {plan.channels.length} of {caps.channels.length}
            </span>
            <span className="grow" />
            <Button size="sm" variant="quiet" onPress={() => setPlan({ ...plan, channels: [...caps.channels] })}>
              All
            </Button>
            {caps.channels.length > 8 && (
              <Button size="sm" variant="quiet" onPress={() => setPlan({ ...plan, channels: caps.channels.slice(0, 8) })}>
                First 8
              </Button>
            )}
          </div>
          <div className="chips" role="group" aria-labelledby="dev-channels">
            {caps.channels.map((ch) => {
              const held = device.heldInputs?.includes(ch) ?? false;
              return (
                <Chip
                  key={ch}
                  label={chipName(ch, channelLabel(caps, ch), held)}
                  {...(held ? { tooltip: `${channelLabel(caps, ch)} held HIGH` } : {})}
                  isSelected={plan.channels.includes(ch)}
                  onChange={(on) => toggle(ch, on)}
                >
                  {ch}
                  {held && <span className="held-mark held-mark--corner" aria-hidden="true" />}
                </Chip>
              );
            })}
          </div>
        </section>
        {device.connected && <Held key={`held ${device.info.id}`} device={device} />}
        {(caps.triggerLevels ?? 0) > 0 && <Trigger caps={caps} plan={plan} seconds={length.untilStopped ? null : length.seconds} onPlan={setPlan} />}
        {others.length > 0 && (
          <section className="form" aria-labelledby="dev-along">
            <div className="form__head">
              <h3 id="dev-along">Other analysers</h3>
            </div>
            <p className="note">
              Captured at the same time into the same capture, after this analyser's channels and named by analyser. Each keeps the channels and threshold it was last set up with
              and captures at this sample rate, without a trigger of its own.
            </p>
            {others.map((o) => {
              const why = busy(o);
              return why ? (
                <p key={o.info.id} className="note">
                  {o.info.model} cannot come along: {why}
                </p>
              ) : (
                <Switch
                  key={o.info.id}
                  label={`Also capture from ${o.info.model}`}
                  value={alongIds.includes(o.info.id)}
                  onChange={(on) => setAlongIds((ids) => (on ? [...ids, o.info.id] : ids.filter((id) => id !== o.info.id)))}
                />
              );
            })}
            {along.length > 0 && (
              <Switch
                label="Line up by a shared signal"
                note="Analysers do not share a clock: lined up at their starts they are close but not exact, and drift apart. Wire one signal to every analyser (any line will do) and Logica lines them up by its rising edges."
                value={sharedOn}
                onChange={(on) => {
                  setSharedOn(on);
                  // the channels offered at first are kept as the choice: switching such a channel off
                  // later is said as a problem, and does not quietly move the signal to another one
                  if (on) {
                    const found = [[device.info.id, sharedAt(device.info.id, caps, plan.channels)] as const, ...along.map((o) => [o.id, sharedAt(o.id, o.caps, o.plan.channels)] as const)];
                    setSharedChosen((s) => ({ ...Object.fromEntries(found.filter((f): f is readonly [string, number] => f[1] !== null)), ...s }));
                  }
                }}
              />
            )}
            {shared &&
              [{ id: device.info.id, model: device.info.model, caps, channels: plan.channels }, ...along.map((o) => ({ id: o.id, model: o.model, caps: o.caps, channels: o.plan.channels }))].map(
                (d) =>
                  d.channels.length > 0 && (
                    <Select
                      key={d.id}
                      label={`Shared signal on ${d.model}`}
                      value={shared[d.id] ?? d.channels[0]!}
                      options={[...new Set([...d.channels, ...(typeof shared[d.id] === 'number' ? [shared[d.id] as number] : [])])]
                        .sort((a, b) => a - b)
                        .map((ch) => ({ value: ch, label: channelLabel(d.caps, ch) }))}
                      onChange={(ch) => setSharedChosen((s) => ({ ...s, [d.id]: ch }))}
                    />
                  ),
              )}
          </section>
        )}
        {device.capabilities.outputs > 0 && <Outputs key={device.info.id} device={device} />}
        <About device={device} />
      </div>
      <div className="panel__foot">
        {wrong.length > 0 && (
          <ul className="problems" aria-label="What stands in the way">
            {wrong.map((w) => (
              <li key={w}>
                <Icon name="warn" size={13} /> {w}
              </li>
            ))}
          </ul>
        )}
        {device.capturing ? (
          <Button icon="stop" onPress={() => void run('capture.stop', { device: device.info.id })}>
            Stop capture
          </Button>
        ) : (
          <Button variant="primary" icon="play" isDisabled={wrong.length > 0 || taken} onPress={() => void start(device, { ...stored, length }, along, alignInput([device.info.id, ...along.map((o) => o.id)], shared))}>
            Capture
          </Button>
        )}
      </div>
    </>
  );
}

function Facts({ facts, label }: { facts: Fact[]; label: string }) {
  return (
    <dl className="facts" aria-label={label}>
      {facts.map((f) => (
        <div key={f.label} className="facts__group">
          <dt>{f.label}</dt>
          <dd>
            {f.value}
            {f.note && <span className="facts__note">{f.note}</span>}
          </dd>
        </div>
      ))}
    </dl>
  );
}

/** Who the analyser is and what it can do, as its driver reported it; nothing here is set. */
function About({ device }: { device: DeviceEntry }) {
  const { info, capabilities: caps } = device;
  const copy = () =>
    navigator.clipboard.writeText(aboutText(info, caps, rate)).then(
      () => notify('neutral', 'Copied what this analyser says about itself.'),
      () => notify('bad', 'Could not copy: the clipboard did not take the text.'),
    );
  return (
    <section className="form" aria-labelledby="dev-about">
      <div className="form__head">
        <h3 id="dev-about">About this analyser</h3>
        <Button size="sm" variant="quiet" label="Copy what this analyser says about itself" onPress={() => void copy()}>
          Copy
        </Button>
      </div>
      <Facts facts={identityFacts(info)} label="This analyser" />
      <details className="find__more">
        <summary>What it can do</summary>
        <Facts facts={abilityFacts(info, caps, rate)} label="What it can do" />
      </details>
      <FirmwareOffer info={info} busy={device.capturing} />
    </section>
  );
}

export function Device() {
  const devices = useStore((s) => s.session?.devices ?? EMPTY);
  const [chosen, setChosen] = useState<string | null>(null);
  useDeviceWatch(true);
  const device = devices.find((d) => d.info.id === chosen) ?? devices[0];
  return (
    <div className="panel">
      <div className="panel__head">
        <h2>{device ? (devices.length > 1 ? 'Analyser' : device.info.model) : 'Analyser'}</h2>
        {device && <FirmwareBadge info={device.info} />}
        <span className="grow" />
        {device && (
          <span className="state" role="status">
            <i className="led" data-on={device.connected || undefined} />
            {stateOf(device)}
          </span>
        )}
      </div>
      {devices.length > 1 && device && (
        <div className="panel__row">
          <Select label="Analyser" hideLabel value={device.info.id} options={devices.map((d) => ({ value: d.info.id, label: ownFirmware(d.info) ? `${d.info.model} (Logica firmware)` : d.info.model }))} onChange={setChosen} />
        </div>
      )}
      {device?.info.problem ? (
        <p className="note panel__empty" role="alert">
          {device.info.problem}
        </p>
      ) : device?.info.waiting ? (
        <div className="panel__empty">
          <p className="note">{device.info.waiting}</p>
          <FirmwareOffer info={device.info} busy={false} />
        </div>
      ) : device ? (
        // settings belong to one device: another device starts from its own
        <Setup key={device.info.id} device={device} others={devices.filter((d) => d.info.id !== device.info.id && !d.info.waiting && !d.info.problem)} />
      ) : (
        <p className="note panel__empty">
          No analyser found. Plug in an FNIRSI DLA (DLA-16 or DLA-32 Plus; on Windows it needs the WinUSB driver), or start the virtual analyser to try a capture without hardware. Logica keeps
          looking while this panel is open.
        </p>
      )}
    </div>
  );
}

const EMPTY: DeviceEntry[] = [];
