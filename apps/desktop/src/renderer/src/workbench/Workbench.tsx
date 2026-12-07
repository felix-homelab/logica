// A capture on screen: the waveform takes the room, with a toolbar above it and the decoded data
// closed to one line below until it is asked for (docs/development/ui.md).
import { useCallback } from 'react';
import { IconButton, Button } from '@logica/ui';
import { mod } from '../bridge.ts';
import { hz, tick, time } from '../format.ts';
import { COMMANDS, keysOf } from '../commands.ts';
import { inspect, setView, toggleMeasuring, useStore, type CaptureInfo, type Inspected, type ViewState } from '../store.ts';
import { EVERYWHERE, LOOKING, lookFor } from './detect.ts';
import { zoomAt } from '../viewmath.ts';
import { Boundary } from '../Boundary.tsx';
import { Waveform } from './Waveform.tsx';
import { LiveWaveform } from './Live.tsx';
import { Decoded } from './Decoded.tsx';
import { Inspector } from './Inspector.tsx';

/**
 * Looks for protocols on every channel and lists what was found in the Decoders panel, each
 * with its channels and how sure it is. Nothing is decoded until a find is added there.
 */
export async function findProtocols(capture: CaptureInfo): Promise<void> {
  inspect({ kind: 'protocols' });
  await lookFor(capture, EVERYWHERE);
}

/**
 * Opens the Decoders panel. The first time in a capture it looks for protocols right away, so
 * the panel opens with something to add; afterwards it shows what the last look found.
 */
export function openDecoders(capture: CaptureInfo): void {
  const { found, busy } = useStore.getState();
  inspect({ kind: 'protocols' });
  if (found?.capture !== capture.id && !busy.includes(LOOKING)) void lookFor(capture, EVERYWHERE);
}

function Readout({ capture, view, measuring }: { capture: CaptureInfo; view: ViewState; measuring: boolean }) {
  const rate = capture.sampleRateHz;
  const { cursorA: a, cursorB: b } = view;
  if (measuring) {
    // the tool says what its clicks do; it goes off by itself once both ends are placed
    return (
      <span className="readout readout--hint" role="status">
        Click where the stretch starts, then where it ends: the pointer snaps to the edges of the channel it is over. Esc stops measuring.
      </span>
    );
  }
  if (a === null && b === null) {
    return <span className="readout readout--hint">"Measure a stretch" times the signal between two edges.</span>;
  }
  // as many decimals as the view can tell apart: two cursors close together still read differently
  const step = (view.to - view.from) / rate / 1000;
  const between = a !== null && b !== null ? Math.abs(b - a) / rate : null;
  return (
    <span className="readout" role="status">
      {a !== null && (
        <span>
          A <b>{tick(a / rate, step)}</b>
        </span>
      )}
      {b !== null && (
        <span>
          B <b>{tick(b / rate, step)}</b>
        </span>
      )}
      {between !== null && (
        <span>
          B − A <b>{time(between)}</b>
          {between > 0 && <> ({hz(1 / between)})</>}
        </span>
      )}
    </span>
  );
}

/** The keys a command is shown with, from the one list the palette and the key handler use. */
function shortcut(id: string): string[] | undefined {
  const command = COMMANDS.find((c) => c.id === id);
  return command ? keysOf(command, mod()) : undefined;
}

export function Workbench({ capture }: { capture: CaptureInfo }) {
  const view = useStore((s) => s.views[capture.id]);
  const inspected = useStore((s) => (s.inspected?.capture === capture.id ? s.inspected.what : null));
  const measuring = useStore((s) => s.measuring === capture.id);
  const toggle = (what: Inspected) => inspect(inspected?.kind === what.kind ? null : what);
  const onView = useCallback((v: ViewState) => setView(capture.id, v), [capture.id]);
  if (!view) return null;
  const zoom = (factor: number) => onView({ ...view, ...zoomAt(view, factor, 0.5, capture.sampleCount) });
  return (
    <div className="bench">
      {/* the tab shows the title to the eye; a screen reader finds the view by this heading */}
      <h1 className="lg-visually-hidden">{capture.title}</h1>
      <div className="bench__bar" role="toolbar" aria-label="Waveform">
        <IconButton label="Zoom in" icon="zoomIn" shortcut={shortcut('zoom.in')} onPress={() => zoom(0.5)} />
        <IconButton label="Zoom out" icon="zoomOut" shortcut={shortcut('zoom.out')} onPress={() => zoom(2)} />
        <IconButton label="Show the whole capture" icon="fit" shortcut={shortcut('zoom.all')} onPress={() => onView({ ...view, from: 0, to: capture.sampleCount })} />
        <span className="bench__sep" />
        <Button size="sm" variant="quiet" icon="decoders" isSelected={inspected?.kind === 'protocols'} onPress={() => (inspected?.kind === 'protocols' ? inspect(null) : openDecoders(capture))}>
          Decoders
        </Button>
        <span className="bench__sep" />
        <IconButton label="Channels" icon="channels" isSelected={inspected?.kind === 'channels'} onPress={() => toggle({ kind: 'channels' })} />
        <IconButton label="Markers" icon="marker" isSelected={inspected?.kind === 'markers'} onPress={() => toggle({ kind: 'markers' })} />
        <IconButton label="Search" icon="search" shortcut={shortcut('view.search')} isSelected={inspected?.kind === 'search'} onPress={() => toggle({ kind: 'search' })} />
        <IconButton label="Measurements" icon="analysis" shortcut={shortcut('view.measure')} isSelected={inspected?.kind === 'measure'} onPress={() => toggle({ kind: 'measure' })} />
        <span className="bench__sep" />
        <IconButton label="Measure a stretch" icon="measure" shortcut={shortcut('measure.tool')} isSelected={measuring} onPress={toggleMeasuring} />
        <span className="grow" />
        <Readout capture={capture} view={view} measuring={measuring} />
      </div>
      <div className="bench__body">
        <div className="bench__main">
          <Boundary name="waveform">
            {capture.state === 'capturing' ? <LiveWaveform capture={capture} view={view} onView={onView} /> : <Waveform capture={capture} view={view} onView={onView} />}
          </Boundary>
          <Boundary name="decoded data">
            <Decoded capture={capture} />
          </Boundary>
        </div>
        {inspected && (
          <Boundary name="inspector">
            <Inspector capture={capture} what={inspected} view={view} />
          </Boundary>
        )}
      </div>
    </div>
  );
}
