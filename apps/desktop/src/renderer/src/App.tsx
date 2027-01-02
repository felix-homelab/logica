// The window (docs/development/ui.md): a top bar with the open captures as tabs, a rail at the right that opens
// one panel at a time, the capture in front (or the start screen), and a status line. The settings
// are a dialog in it.
import { useEffect, useMemo, useState } from 'react';
import { Button, EnglishNumbers, IconButton, Icon, Mark } from '@logica/ui';
import { bridge, mod } from './bridge.ts';
import { count, rate, time } from './format.ts';
import { inspect,
  activate,
  dismiss,
  dismissLost,
  notify,
  openDialog,
  openFiles,
  openSide,
  run,
  setBottomOpen,
  setView,
  showHome,
  toggleMeasuring,
  toggleSide,
  useActive,
  useStore,
  who,
  isAgent,
  type CaptureInfo,
  type Inspected,
} from './store.ts';
import { zoomAt } from './viewmath.ts';
import { Boundary } from './Boundary.tsx';
import { Start } from './Start.tsx';
import { FirmwareNotice } from './FirmwareNotice.tsx';
import { FirmwareUpdate } from './FirmwareUpdate.tsx';
import { LogicaNotice } from './LogicaNotice.tsx';
import { Settings } from './Settings.tsx';
import { Activity } from './panels/Activity.tsx';
import { Device } from './panels/Device.tsx';
import { findProtocols, openDecoders, Workbench } from './workbench/Workbench.tsx';
import { Inspector } from './workbench/Inspector.tsx';
import { addMarker } from './workbench/markers.ts';
import { commandForKey, inDialog } from './commands.ts';
import { CommandPalette, KeyboardMap } from './Palette.tsx';
import { Splitter, useSize } from './Splitter.tsx';
import { Busy } from './Busy.tsx';

/** Saves a capture; asks where when it has no .lacap of its own, or when `as` says so. */
async function save(c: CaptureInfo, as: boolean): Promise<void> {
  let path: string | null = null;
  if (as || !c.path?.toLowerCase().endsWith('.lacap')) {
    // a live capture is called "Live: Bench"; a colon cannot be in a file name on Windows
    const stem = c.title.replace(/\.[^.]+$/, '').replace(/[\\/:*?"<>|]/g, '-');
    path = await bridge().chooseSave(`${stem}.lacap`);
    if (!path) return;
  }
  const r = await run('file.save', { capture: c.id, ...(path ? { path } : {}) });
  if (r) {
    notify('ok', `Saved to ${r.path}.`);
    // the file just written belongs in Recent, like one that was opened
    bridge().opened(r.path);
  }
}

/** Closes a capture; one with unsaved work is asked about first. */
function close(c: CaptureInfo): void {
  if (c.unsaved && !window.confirm(`Close ${c.title} without saving? Its decoders, markers and names are lost.`)) return;
  void run('capture.close', { capture: c.id });
}

function Main() {
  const session = useStore((s) => s.session);
  const failure = useStore((s) => s.failure);
  const engine = useStore((s) => s.engine);
  const awake = useStore((s) => s.awake);
  const lost = useStore((s) => s.lost);
  const notices = useStore((s) => s.notices);
  const busy = useStore((s) => s.busy[0] ?? null);
  const side = useStore((s) => s.side);
  const home = useStore((s) => s.home);
  const active = useActive();
  // which of the capture's panels is open next to the waveform, for the rail's buttons
  const inspectedWhat = useStore((s) => (active && s.inspected?.capture === active.id ? s.inspected.what : null));
  const inspected = inspectedWhat?.kind ?? null;
  const panel = (what: Inspected) => inspect(inspected === what.kind ? null : what);
  const view = useStore((s) => (active ? s.views[active.id] : undefined));
  // one panel at a time next to the rail: a panel of the window, or the capture's inspector
  const showInspector = !side && !!active && !!inspectedWhat && !!view;
  const panelWidth = useSize('side');
  const inspectorWidth = useSize('inspector');
  const sideWidth = side ? panelWidth : inspectorWidth;
  const [palette, setPalette] = useState(false);
  const [keys, setKeys] = useState(false);
  const [settings, setSettings] = useState(false);

  // what the menu and the keys do; the window owns both, so a key never fires twice
  const actions = useMemo<Record<string, () => void>>(() => {
    const view = () => (active ? useStore.getState().views[active.id] : undefined);
    const zoom = (factor: number) => {
      const v = view();
      if (active && v) setView(active.id, { ...v, ...zoomAt(v, factor, 0.5, active.sampleCount) });
    };
    return {
      'file.open': () => void openDialog(),
      'file.save': () => active && void save(active, false),
      'file.saveAs': () => active && void save(active, true),
      'capture.close': () => active && close(active),
      'history.undo': () => void run('history.undo', {}),
      'history.redo': () => void run('history.redo', {}),
      'capture.live': () => openSide('device'),
      'view.device': () => toggleSide('device'),
      'view.activity': () => toggleSide('activity'),
      'view.bottom': () => setBottomOpen(!useStore.getState().bottomOpen),
      'view.search': () => active && inspect({ kind: 'search' }),
      'view.measure': () => active && inspect({ kind: 'measure' }),
      'measure.tool': () => active && toggleMeasuring(),
      'view.channels': () => active && inspect({ kind: 'channels' }),
      'view.markers': () => active && inspect({ kind: 'markers' }),
      'decoder.add': () => active && inspect({ kind: 'add-decoder' }),
      'view.protocols': () => active && openDecoders(active),
      'analog.add': () => active && inspect({ kind: 'add-analog' }),
      'protocols.find': () => active && void findProtocols(active),
      'marker.add': () => {
        const v = view();
        if (active && v) void addMarker(active, v);
      },
      'agents.pause': () => void run('session.pauseAgents', { paused: !useStore.getState().session?.agentsPaused }),
      palette: () => setPalette(true),
      'help.keys': () => setKeys(true),
      'zoom.in': () => zoom(0.5),
      'zoom.out': () => zoom(2),
      'zoom.all': () => {
        const v = view();
        if (active && v) setView(active.id, { ...v, from: 0, to: active.sampleCount });
      },
      settings: () => setSettings(true),
    };
  }, [active]);

  useEffect(() => bridge().onMenu((id) => actions[id]?.()), [actions]);
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const id = commandForKey(e);
      // undo in a text field belongs to the field
      const typing = e.target instanceof HTMLInputElement || e.target instanceof HTMLTextAreaElement;
      if (!id || (typing && id.startsWith('history.'))) return;
      // a question that is open is answered first: nothing behind it is closed, saved or undone.
      // The palette's own key stays, so Ctrl K in it does nothing surprising.
      if (inDialog(e.target) && id !== 'palette') return;
      e.preventDefault();
      actions[id]?.();
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [actions]);

  if (!session) {
    return (
      <div className="boot">
        <Mark size={40} />
        {failure || engine.state === 'failed' ? (
          <>
            <p role="alert">
              <b>The engine did not start.</b> {failure ?? engine.reason}
            </p>
            <Button onPress={() => bridge().restartEngine()}>Start it again</Button>
          </>
        ) : (
          <p role="status">Starting the engine…</p>
        )}
      </div>
    );
  }

  const agents = [...new Set(session.recent.map((h) => h.actor).filter(isAgent))];
  const fromAgents = session.recent.filter((h) => isAgent(h.actor) && !h.undone).length;
  // the count on the rail's button, which its accessible name has to contain
  const badge = fromAgents > 0 && side !== 'activity' ? (fromAgents > 99 ? '99+' : String(fromAgents)) : null;
  const connected = session.devices.filter((d) => d.connected);
  const onDrop = (e: React.DragEvent) => {
    e.preventDefault();
    void openFiles([...e.dataTransfer.files].map((f) => bridge().pathOf(f)).filter(Boolean));
  };

  return (
    <div className="app" onDragOver={(e) => e.preventDefault()} onDrop={onDrop}>
      <header className="top">
        <div className="top__brand">
          <Mark size={20} />
        </div>
        <ul className="tabs" aria-label="Open captures">
          <li className="tab tab--start" data-active={home || !active ? true : undefined}>
            <button className="tab__name" aria-current={home || !active ? 'page' : undefined} title="Start" onClick={showHome}>
              <span className="tab__label">Start</span>
            </button>
          </li>
          {session.captures.map((c) => (
            <li
              key={c.id}
              className="tab"
              data-active={c.id === active?.id || undefined}
              // the middle button closes a tab, as in a browser or an editor (and does not start scrolling)
              onMouseDown={(e) => e.button === 1 && e.preventDefault()}
              onAuxClick={(e) => e.button === 1 && close(c)}
            >
              <button
                className="tab__name"
                aria-current={c.id === active?.id ? 'page' : undefined}
                aria-label={c.unsaved ? `${c.title}, not saved` : undefined}
                // two files of the same name are told apart by where they are
                title={c.path ?? c.title}
                onClick={() => activate(c.id)}
              >
                <span className="tab__label">{c.title}</span>
                {c.unsaved && <span className="tab__dot" title="Not saved" aria-hidden="true" />}
              </button>
              <button className="tab__close" aria-label={`Close ${c.title}`} onClick={() => close(c)}>
                <Icon name="x" size={12} />
              </button>
            </li>
          ))}
          <li>
            <IconButton label="Open a file" icon="plus" shortcut={[mod(), 'O']} onPress={() => void openDialog()} />
          </li>
        </ul>
        <span className="grow" />
        <button className="top__search" onClick={() => setPalette(true)}>
          <Icon name="search" size={14} />
          Search commands
          <kbd className="lg-kbd">{mod()} K</kbd>
        </button>
        {agents.length > 0 && (
          <span className="state state--agent">
            <i className="led led--agent" />
            {agents.map(who).join(', ')}
            {session.agentsPaused ? ' (captures and outputs stopped)' : ''}
          </span>
        )}
      </header>

      <div className="main" data-side={side ?? (showInspector ? 'inspector' : undefined)} style={{ ['--side-w' as string]: `${sideWidth}px` }}>
        <nav className="rail" aria-label="Panels">
          <IconButton label="Analyser: capture from a device" icon="device" shortcut={[mod(), 'D']} placement="left" isSelected={side === 'device'} onPress={() => toggleSide('device')} />
          <IconButton label={`Activity: what you and agents did${badge ? `, ${badge} from agents` : ''}`} icon="activity" shortcut={[mod(), 'B']} placement="left" isSelected={side === 'activity'} onPress={() => toggleSide('activity')}>
            {badge && <span className="badge">{badge}</span>}
          </IconButton>
          {/* the panels of the capture in front; they open here, next to the rail, like the
              others, and are not there without a capture */}
          {active && (
            <>
              <span className="rail__sep" />
              <IconButton label="Channels" icon="channels" placement="left" isSelected={inspected === 'channels'} onPress={() => panel({ kind: 'channels' })} />
              <IconButton label="Markers" icon="marker" placement="left" isSelected={inspected === 'markers'} onPress={() => panel({ kind: 'markers' })} />
              <IconButton label="Search" icon="search" shortcut={[mod(), 'F']} placement="left" isSelected={inspected === 'search'} onPress={() => panel({ kind: 'search' })} />
              <IconButton label="Measurements" icon="analysis" shortcut={[mod(), 'M']} placement="left" isSelected={inspected === 'measure'} onPress={() => panel({ kind: 'measure' })} />
            </>
          )}
          <span className="grow" />
          <IconButton label="Settings" icon="settings" shortcut={[mod(), ',']} placement="left" onPress={() => setSettings(true)} />
        </nav>
        {side === 'device' && (
          <aside className="side" aria-label="Analyser">
            <Boundary name="analyser panel">
              <Device />
            </Boundary>
            <Splitter panel="side" edge="left" name="analyser panel" />
          </aside>
        )}
        {side === 'activity' && (
          <aside className="side" aria-label="Activity">
            <Boundary name="activity panel">
              <Activity />
            </Boundary>
            <Splitter panel="side" edge="left" name="activity panel" />
          </aside>
        )}
        {showInspector && (
          <Boundary name="inspector">
            <Inspector capture={active} what={inspectedWhat} view={view} />
          </Boundary>
        )}
        <main className="centre">
          <LogicaNotice />
          <FirmwareNotice />
          {lost && (
            <div className="banner" role="alert">
              <span>
                <b>The engine stopped and was started again.</b>{' '}
                {lost.unsaved.length ? `Work that was not saved is lost: ${lost.unsaved.join(', ')}. ` : ''}
                {lost.files.length ? 'The files that were open can be opened again.' : ''}
              </span>
              {lost.files.length > 0 && (
                <Button
                  size="sm"
                  onPress={() => {
                    void openFiles(lost.files.map((f) => f.path));
                    dismissLost();
                  }}
                >
                  Open them again
                </Button>
              )}
              <Button size="sm" variant="quiet" onPress={dismissLost}>
                Dismiss
              </Button>
            </div>
          )}
          <Boundary name="capture view">{active ? <Workbench key={active.id} capture={active} /> : <Start />}</Boundary>
        </main>
      </div>

      <footer className="status">
        <span>
          <i className="led" data-on={connected.length > 0 || undefined} />
          {connected.length
            ? connected.map((d) => `${d.info.model}${d.capturing ? ' capturing' : ' ready'}`).join(' · ')
            : session.devices.length
              ? `${session.devices.map((d) => d.info.model).join(', ')} found, not connected`
              : 'No analyser connected'}
        </span>
        {active && (
          <span>
            {rate(active.sampleRateHz)} · {time(active.seconds)} · {count(active.channels.length, 'channel')}
          </span>
        )}
        <span className="grow" />
        {awake && (
          <span role="status" title="A capture is under way, so the computer does not go to sleep by itself. The screen may turn off.">
            Keeping the computer awake
          </span>
        )}
        {/* the card at the top (Busy.tsx) announces it; here it is only repeated for the eye */}
        {busy && <span aria-hidden="true">{busy}</span>}
        {engine.state === 'restarting' && <span role="status">The engine is starting again…</span>}
        {active && <span>{active.unsaved ? 'Not saved' : 'Saved'}</span>}
      </footer>

      <CommandPalette isOpen={palette} onClose={() => setPalette(false)} session={session} active={active} actions={actions} />
      <KeyboardMap isOpen={keys} onClose={() => setKeys(false)} />
      <Settings isOpen={settings} onClose={() => setSettings(false)} />
      <FirmwareUpdate />

      <Busy />
      <div className="notices" aria-live="polite">
        {notices.map((n) => (
          <div key={n.id} className="notice" data-tone={n.tone}>
            <span>{n.text}</span>
            <button className="notice__close" aria-label="Dismiss" onClick={() => dismiss(n.id)}>
              <Icon name="x" size={12} />
            </button>
          </div>
        ))}
      </div>
    </div>
  );
}

export function App() {
  return (
    <EnglishNumbers>
      <Boundary name="window">
        <Main />
      </Boundary>
    </EnglishNumbers>
  );
}
