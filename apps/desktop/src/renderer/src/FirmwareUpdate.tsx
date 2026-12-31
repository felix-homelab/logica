// Updating an analyser's firmware (ADR 0016, 0019): take the firmware that comes with the app or
// choose a file, read what the update would write, start it, watch it, and see how it ended. Nothing is written
// before the person has seen what will be and pressed the button that says so; while it is
// written the dialog cannot be closed.
import { useEffect, useState } from 'react';
import { CommandError } from '@logica/api';
import { Button, Checkbox, Progress, TaskDialog } from '@logica/ui';
import { bridge, client } from './bridge.ts';
import { ownFirmware } from './deviceabout.ts';
import { DOWNLOADED } from '../../main/released.ts';
import { beforeOurs, downloadable, offerFor, replaces, UNSIGNED, whileWriting } from './firmwareoffer.ts';
import { doneText, fate, fileName, fraction, goLabel, mayGo, size, writes, type Stage } from './firmwareupdate.ts';
import { onEngineEvent, refresh, run, useStore } from './store.ts';

const reasonOf = (e: unknown): string => (e instanceof CommandError ? e.message : String(e));

export function FirmwareUpdate() {
  const target = useStore((s) => s.firmware);
  const releases = useStore((s) => s.releases);
  // an update that stops can leave the analyser in its bootloader, where it can have another id
  const still = useStore((s) => s.session?.devices.some((d) => d.info.id === target?.id) ?? false);
  const [stage, setStage] = useState<Stage>({ at: 'choose' });
  const device = target?.id;

  // every analyser starts from the beginning, or with the download the person asked for
  useEffect(() => {
    setStage({ at: 'choose' });
    if (useStore.getState().fetchFirmware) {
      useStore.setState({ fetchFirmware: false });
      void fetchRelease();
    }
  }, [device]);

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

  const offer = offerFor(target, releases);
  const own = ownFirmware(target);
  
  const nameOf = (path: string) =>
    path.startsWith(DOWNLOADED) ? `${path.slice(DOWNLOADED.length)}, downloaded from GitHub and signed by the maintainer,` : fileName(path);
  const version = downloadable(target, releases);

  const choose = async () => {
    const path = await bridge().chooseFirmware();
    if (path) await inspect(path);
  };

  // GitHub is asked for the file only here, after the person's press
  const fetchRelease = async () => {
    const info = useStore.getState().firmware;
    const version = info && downloadable(info, useStore.getState().releases);
    if (!info || !version) return;
    setStage({ at: 'downloading', version });
    const got = await bridge().downloadFirmware(info.model);
    // the dialog may have been closed, or opened for another analyser, while it downloaded
    if (useStore.getState().firmware !== info) return;
    if ('problem' in got) setStage({ at: 'choose', problem: got.problem });
    else await inspect(got.path);
  };

  const inspect = async (path: string) => {
    setStage({ at: 'reading', path });
    try {
      // nothing else may use the analyser while its firmware is written
      const id = useStore.getState().firmware!.id;
      const listed = useStore.getState().session?.devices.find((d) => d.info.id === id);
      if (listed?.connected) await run('device.disconnect', { device: id });
      const plan = await client.run('firmware.inspect', { device: id, path });
      setStage({ at: 'plan', path, plan, confirmed: false });
    } catch (e) {
      setStage({ at: 'choose', problem: reasonOf(e) });
    }
  };

  const update = async (path: string, plan: Extract<Stage, { at: 'plan' }>['plan']) => {
    setStage({ at: 'running', path, plan, progress: null });
    try {
      const r = await client.run('firmware.update', { device: target.id, path, ...(plan.confirm ? { confirmed: true } : {}) });
      setStage({ at: 'done', summary: r.summary });
    } catch (e) {
      bridge().log('error', `firmware.update failed: ${reasonOf(e)}`);
      setStage({ at: 'failed', path, plan, reason: reasonOf(e) });
    }
    refresh();
  };

  const planView = ({ path, plan, confirmed }: Extract<Stage, { at: 'plan' }>) => (
    <>
      {plan.confirm && (
        <section aria-label="Before you install this" className="firmware__confirm">
          <p>{plan.confirm.warning}</p>
          <Checkbox label={plan.confirm.tick} value={confirmed} onChange={(on) => setStage((s) => (s.at === 'plan' ? { ...s, confirmed: on } : s))} />
        </section>
      )}
      <p>{plan.state}</p>
      {replaces(target, plan) && <p>{replaces(target, plan)}</p>}
      <table className="firmware__parts">
        <caption>{nameOf(path)} holds:</caption>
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
      {beforeOurs(target, plan).length > 0 && (
        <section aria-labelledby="firmware-before">
          <h3 id="firmware-before">Before you install Logica&apos;s firmware</h3>
          <ul className="firmware__points">
            {beforeOurs(target, plan).map((p) => (
              <li key={p}>{p}</li>
            ))}
          </ul>
        </section>
      )}
      {whileWriting(plan).map((p) => (
        <p key={p}>{p}</p>
      ))}
      {!path.startsWith(DOWNLOADED) && writes(plan) && <p className="note">{UNSIGNED}</p>}
    </>
  );

  let body;
  let actions;
  switch (stage.at) {
    case 'choose':
    case 'downloading':
    case 'reading':
      body = (
        <>
          <p>{target.waiting || `The ${target.model} runs ${own ? `Logica's firmware ${own.version}` : target.driver === 'fnirsi-dla' && target.firmware ? `FNIRSI's firmware ${target.firmware}` : 'its firmware'}. Logica can write other firmware through its bootloader, if that is Logica's own.`}</p>
          {offer && <p>{offer.text}</p>}
          <p className="note">
            A file for this analyser can be the .bin file from FNIRSI&apos;s firmware download for your model, a firmware package of Logica&apos;s (.fw), or a bootloader image of Logica&apos;s to
            replace the bootloader. Logica reads it first and shows what it would write before anything is written.
          </p>
          {stage.at === 'choose' && stage.problem && (
            <p className="firmware__problem" role="alert">
              {stage.problem}
            </p>
          )}
          {stage.at === 'downloading' && (
            <p className="note" role="status">
              Downloading firmware {stage.version} from GitHub and checking its signature…
            </p>
          )}
          {stage.at === 'reading' && (
            <p className="note" role="status">
              Reading {stage.path.startsWith(DOWNLOADED) ? stage.path.slice(DOWNLOADED.length) : fileName(stage.path)} and comparing it with the analyser…
            </p>
          )}
        </>
      );
      actions = (
        <>
          <Button onPress={close}>Not now</Button>
          <Button variant={version ? 'default' : 'primary'} isDisabled={stage.at !== 'choose'} onPress={() => void choose()}>
            Choose a file…
          </Button>
          {version && (
            <Button variant="primary" isDisabled={stage.at !== 'choose'} onPress={() => void fetchRelease()}>
              Download firmware {version}
            </Button>
          )}
        </>
      );
      break;
    case 'plan':
      body = planView(stage);
      actions = (
        <>
          <Button onPress={close}>Not now</Button>
          <Button onPress={() => void choose()}>Choose another file…</Button>
          <Button variant="primary" isDisabled={!mayGo(stage.plan, stage.confirmed)} onPress={() => void update(stage.path, stage.plan)}>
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
            update again.{!still && ' It is not listed as it was before: close this, and choose "Update firmware…" once it is listed again.'}
          </p>
        </>
      );
      actions = (
        <>
          <Button onPress={close}>Close</Button>
          {/* a tick counts for one try: the plan is shown again, with the tick off */}
          <Button variant="primary" isDisabled={!still} onPress={() => void (stage.plan.confirm ? inspect(stage.path) : update(stage.path, stage.plan))}>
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
