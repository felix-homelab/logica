// Updating an analyser that waits in its bootloader (ADR 0016): choose the firmware file, read
// what the update would write, start it, watch it, and see how it ended. Nothing is written
// before the person has seen what will be and pressed the button that says so; while it is
// written the dialog cannot be closed.
import { useEffect, useState } from 'react';
import { CommandError } from '@logica/api';
import { Button, Progress, TaskDialog } from '@logica/ui';
import { bridge, client } from './bridge.ts';
import { doneText, fate, fileName, fraction, goLabel, size, writes, type Stage } from './firmwareupdate.ts';
import { onEngineEvent, refresh, run, useStore } from './store.ts';

const reasonOf = (e: unknown): string => (e instanceof CommandError ? e.message : String(e));

export function FirmwareUpdate() {
  const target = useStore((s) => s.firmware);
  const [stage, setStage] = useState<Stage>({ at: 'choose' });
  const device = target?.id;

  // every analyser starts from the beginning
  useEffect(() => setStage({ at: 'choose' }), [device]);

  // the engine says how far it is while firmware.update runs
  useEffect(() => {
    if (!device) return;
    return onEngineEvent((e) => {
      if (e.event !== 'firmware.progress' || e.device !== device) return;
      const progress = { step: e.step ?? '', done: e.done ?? 0, total: e.total ?? 0 };
      setStage((s) => (s.at === 'running' ? { ...s, progress } : s));
    });
  }, [device]);

  if (!target) return null;
  const close = () => {
    useStore.setState({ firmware: null });
    refresh();
  };

  const choose = async () => {
    const path = await bridge().chooseFirmware();
    if (!path) return;
    setStage({ at: 'reading', path });
    try {
      // nothing else may use the analyser while its firmware is written
      const listed = useStore.getState().session?.devices.find((d) => d.info.id === target.id);
      if (listed?.connected) await run('device.disconnect', { device: target.id });
      const plan = await client.run('firmware.inspect', { device: target.id, path });
      setStage({ at: 'plan', path, plan });
    } catch (e) {
      setStage({ at: 'choose', problem: reasonOf(e) });
    }
  };

  const update = async (path: string, plan: Extract<Stage, { at: 'plan' }>['plan']) => {
    setStage({ at: 'running', path, plan, progress: null });
    try {
      const r = await client.run('firmware.update', { device: target.id, path });
      setStage({ at: 'done', summary: r.summary });
    } catch (e) {
      bridge().log('error', `firmware.update failed: ${reasonOf(e)}`);
      setStage({ at: 'failed', path, plan, reason: reasonOf(e) });
    }
    refresh();
  };

  const planView = (path: string, plan: Extract<Stage, { at: 'plan' }>['plan']) => (
    <>
      <p>{plan.state}</p>
      <table className="firmware__parts">
        <caption>{fileName(path)} holds:</caption>
        <tbody>
          {plan.parts.map((p) => (
            <tr key={p.name} data-installed={p.installed || undefined}>
              <th scope="row">
                {p.name}
                {p.label && <span className="note"> {p.label}</span>}
              </th>
              <td>{size(p.bytes)}</td>
              <td>{fate(p)}</td>
            </tr>
          ))}
        </tbody>
      </table>
      {plan.notes.map((n) => (
        <p key={n} className="note">
          {n}
        </p>
      ))}
    </>
  );

  let body;
  let actions;
  switch (stage.at) {
    case 'choose':
    case 'reading':
      body = (
        <>
          <p>{target.waiting || `The ${target.model} runs its firmware. Logica can write other firmware through its bootloader, if that is Logica's own.`}</p>
          <p className="note">
            Choose the firmware file for this analyser: the .bin file from FNIRSI&apos;s firmware download for your model, or a bootloader image of Logica&apos;s to replace the bootloader. Logica
            reads it first and shows what it would write before anything is written.
          </p>
          {stage.at === 'choose' && stage.problem && (
            <p className="firmware__problem" role="alert">
              {stage.problem}
            </p>
          )}
          {stage.at === 'reading' && (
            <p className="note" role="status">
              Reading {fileName(stage.path)} and comparing it with the analyser…
            </p>
          )}
        </>
      );
      actions = (
        <>
          <Button onPress={close}>Not now</Button>
          <Button variant="primary" isDisabled={stage.at === 'reading'} onPress={() => void choose()}>
            Choose the firmware file…
          </Button>
        </>
      );
      break;
    case 'plan':
      body = (
        <>
          {planView(stage.path, stage.plan)}
          {writes(stage.plan) && <p>Keep the analyser plugged in until the update has finished.</p>}
        </>
      );
      actions = (
        <>
          <Button onPress={close}>Not now</Button>
          <Button onPress={() => void choose()}>Choose another file…</Button>
          <Button variant="primary" onPress={() => void update(stage.path, stage.plan)}>
            {goLabel(stage.plan)}
          </Button>
        </>
      );
      break;
    case 'running':
      body = (
        <>
          <Progress label={stage.progress?.step ?? 'Comparing the file with the analyser'} value={fraction(stage.progress)} />
          <p className="note">
            Keep the analyser plugged in until this has finished.
          </p>
        </>
      );
      actions = <Button isDisabled>Updating…</Button>;
      break;
    case 'done':
      body = (
        <p role="status" className="firmware__done">
          {doneText(target.model, stage.summary)}
        </p>
      );
      actions = (
        <Button variant="primary" onPress={close}>
          Close
        </Button>
      );
      break;
    case 'failed':
      body = (
        <>
          <p className="firmware__problem" role="alert">
            The update stopped: {stage.reason}
          </p>
          <p className="note">
            The bootloader starts only firmware that was written whole and checked. If the analyser is listed as waiting for firmware now, plug it in again if it was unplugged and run the
            update again.
          </p>
        </>
      );
      actions = (
        <>
          <Button onPress={close}>Close</Button>
          <Button variant="primary" onPress={() => void update(stage.path, stage.plan)}>
            Try again
          </Button>
        </>
      );
      break;
  }

  return (
    <TaskDialog isOpen title={`Update the firmware of the ${target.model}`} locked={stage.at === 'running'} actions={actions} onClose={close}>
      <div className="firmware">{body}</div>
    </TaskDialog>
  );
}
