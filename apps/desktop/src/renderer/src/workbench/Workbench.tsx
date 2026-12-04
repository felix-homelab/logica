// A capture on screen: the waveform takes the room, with a toolbar above it and the decoded data
// closed to one line below until it is asked for (docs/development/ui.md).
import { useCallback } from 'react';
import { IconButton, Button } from '@logica/ui';
import { hz, tick, time } from '../format.ts';
import { inspect, notify, setView, useStore, type CaptureInfo, type Inspected, type ViewState } from '../store.ts';
import { EVERYWHERE, lookFor } from './detect.ts';
import { zoomAt } from '../viewmath.ts';
import { Boundary } from '../Boundary.tsx';
import { Waveform } from './Waveform.tsx';
import { LiveWaveform } from './Live.tsx';
import { Decoded } from './Decoded.tsx';
import { Inspector } from './Inspector.tsx';

/**
 * Looks for protocols on every channel and adds a decoder for each one found; the Protocols
 * panel opens with what was found and why, unless another panel is in use.
 */
export async function findProtocols(capture: CaptureInfo): Promise<void> {
  // the panel shows what was found and why; another panel the person has open (a search) is
  // not taken away for it, and a notice says where the reasons are
  const open = useStore.getState().inspected;
  const elsewhere = open !== null && open.capture === capture.id && open.what.kind !== 'protocols';
  if (!elsewhere) inspect({ kind: 'protocols' });
  const added = await lookFor(capture, EVERYWHERE, true);
  if (elsewhere && added) notify('neutral', `${added} decoder${added === 1 ? '' : 's'} added. "Protocols and decoders" in the toolbar says what was found and why.`);
}

function Readout({ capture, view }: { capture: CaptureInfo; view: ViewState }) {
  const rate = capture.sampleRateHz;
  const { cursorA: a, cursorB: b } = view;
  if (a === null && b === null) {
    return <span className="readout readout--hint">Click the waveform to set cursor A, Alt and click for B.</span>;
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

export function Workbench({ capture }: { capture: CaptureInfo }) {
  const view = useStore((s) => s.views[capture.id]);
  const inspected = useStore((s) => (s.inspected?.capture === capture.id ? s.inspected.what : null));
  const toggle = (what: Inspected) => inspect(inspected?.kind === what.kind ? null : what);
  const onView = useCallback((v: ViewState) => setView(capture.id, v), [capture.id]);
  if (!view) return null;
  const zoom = (factor: number) => onView({ ...view, ...zoomAt(view, factor, 0.5, capture.sampleCount) });
  return (
    <div className="bench">
      {/* the tab shows the title to the eye; a screen reader finds the view by this heading */}
      <h1 className="lg-visually-hidden">{capture.title}</h1>
      <div className="bench__bar" role="toolbar" aria-label="Waveform">
        <IconButton label="Zoom in" icon="zoomIn" shortcut={['+']} onPress={() => zoom(0.5)} />
        <IconButton label="Zoom out" icon="zoomOut" shortcut={['−']} onPress={() => zoom(2)} />
        <IconButton label="Show the whole capture" icon="fit" onPress={() => onView({ ...view, from: 0, to: capture.sampleCount })} />
        <span className="bench__sep" />
        <Button size="sm" variant="quiet" icon="search" onPress={() => void findProtocols(capture)}>
          Find protocols
        </Button>
        <Button size="sm" variant="quiet" icon="plus" onPress={() => toggle({ kind: 'add-decoder' })}>
          Add decoder
        </Button>
        <span className="bench__sep" />
        <IconButton label="Protocols and decoders" icon="decoders" isSelected={inspected?.kind === 'protocols'} onPress={() => toggle({ kind: 'protocols' })} />
        <IconButton label="Channels" icon="channels" isSelected={inspected?.kind === 'channels'} onPress={() => toggle({ kind: 'channels' })} />
        <IconButton label="Markers" icon="marker" isSelected={inspected?.kind === 'markers'} onPress={() => toggle({ kind: 'markers' })} />
        <IconButton label="Search" icon="search" shortcut={['Ctrl', 'F']} isSelected={inspected?.kind === 'search'} onPress={() => toggle({ kind: 'search' })} />
        <IconButton label="Measurements" icon="analysis" shortcut={['Ctrl', 'M']} isSelected={inspected?.kind === 'measure'} onPress={() => toggle({ kind: 'measure' })} />
        <span className="grow" />
        <Readout capture={capture} view={view} />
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
