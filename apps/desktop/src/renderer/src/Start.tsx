// The start screen: open a capture, the recent ones, the analysers that were found, and how an
// agent connects.
import { Button, Icon, Mark } from '@logica/ui';
import { count, rate } from './format.ts';
import { openDialog, openFiles, openFirmware, openSide, useDeviceWatch, useStore } from './store.ts';

const fileName = (path: string): string => path.split(/[\\/]/).pop() ?? path;
const folder = (path: string): string => path.slice(0, Math.max(0, path.length - fileName(path).length - 1));

export function Start() {
  const session = useStore((s) => s.session);
  const settings = useStore((s) => s.settings);
  const mcp = useStore((s) => s.mcp);
  const recent = settings?.recent ?? [];
  const devices = session?.devices ?? [];
  // an analyser that waits for firmware cannot capture
  const first = devices.find((d) => !d.info.waiting && !d.info.problem);
  // an analyser plugged in while the start screen is open appears by itself
  useDeviceWatch(true);
  return (
    <div className="start">
      <div>
        <h1>
          <Mark size={30} /> Logica
        </h1>
        <div className="tiles">
          <button className="tile tile--primary" onClick={() => openSide('device')}>
            <Icon name="play" size={20} />
            <b>Capture</b>
            <span className="note">
              {first
                ? `From the ${first.info.model}: choose ${(first.capabilities.triggerLevels ?? 0) > 0 ? 'the rate, the channels and a trigger' : 'the rate and the channels'}.`
                : 'From an analyser, once one is connected.'}
            </span>
          </button>
          <button className="tile" onClick={() => void openDialog()}>
            <Icon name="file" size={20} />
            <b>Open a file</b>
            <span className="note">A .lacap capture, or one from sigrok, a VCD or a FNIRSI .demo file. You can also drop it here.</span>
          </button>
        </div>
        <h2>Recent</h2>
        {recent.length === 0 && <p className="note">Captures you open are listed here.</p>}
        <ul className="list">
          {recent.map((path) => (
            <li key={path}>
              <button className="recent" onClick={() => void openFiles([path])}>
                <Icon name="file" />
                <span className="recent__text">
                  <b>{fileName(path)}</b>
                  <span className="note">{folder(path)}</span>
                </span>
              </button>
            </li>
          ))}
        </ul>
      </div>
      <div>
        <h2>Analysers</h2>
        {devices.length === 0 && (
          <p className="note">None found. Plug in an FNIRSI DLA (DLA-16 or DLA-32 Plus), or start the virtual analyser to try a capture without hardware.</p>
        )}
        <ul className="list">
          {devices.map((d) => (
            <li key={d.info.id} className="device">
              <span className="recent__text">
                <b>{d.info.model}</b>
                {d.info.driver === 'saleae-logic-pro16' && (
                  <span
                    className="device-badge"
                    title="The bitstream upload and configuration are verified; the capture start is still being worked out."
                  >
                    In progress
                  </span>
                )}
                {d.info.problem || d.info.waiting ? (
                  <span className="note note--wrap">{d.info.problem ?? d.info.waiting}</span>
                ) : (
                  <span className="note">
                    {count(d.info.channels, 'channel')} · up to {rate(Math.max(0, ...d.capabilities.ratesHz))}
                  </span>
                )}
              </span>
              {d.info.problem ? (
                <span className="state">Cannot be opened</span>
              ) : d.info.waiting ? (
                <Button onPress={() => openFirmware(d.info)}>Update firmware…</Button>
              ) : (
                <span className="state">
                  <i className="led" data-on={d.connected || undefined} />
                  {d.capturing ? 'Capturing' : d.connected ? 'Ready' : 'Found'}
                </span>
              )}
            </li>
          ))}
        </ul>
        <h2>Work with an AI agent</h2>
        <p className="note">An agent such as Claude Code works in this window with you. You see every step and can undo it.</p>
        <pre className="cmd">claude mcp add logica -- logica mcp</pre>
        <p className="note" role="status">
          {mcp.port
            ? `Agents can connect: Logica answers on 127.0.0.1:${mcp.port}.`
            : mcp.error
              ? `Agents cannot connect: ${mcp.error}`
              : 'Agents cannot connect: it is switched off in the settings.'}
        </p>
      </div>
    </div>
  );
}
