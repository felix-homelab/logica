// The live view while capturing (docs/development/ui.md): the waveform follows the newest data
// unless the person scrolls away, and scrolling back to the end follows again. The length comes
// from the engine's progress events (about 20 a second), so following is smooth without reading
// the whole session; only this part of the window updates that often.
import { useEffect, useMemo, useRef, useState } from 'react';
import { Button } from '@logica/ui';
import { elapsed } from '../format.ts';
import { onEngineEvent, run, useStore, type CaptureInfo, type ViewState } from '../store.ts';
import { LIVE_SECONDS, MIN_SPAN, following, liveView } from '../viewmath.ts';
import { Waveform } from './Waveform.tsx';

const same = (a: ViewState, b: ViewState) =>
  a.from === b.from && a.to === b.to && a.cursorA === b.cursorA && a.cursorB === b.cursorB && JSON.stringify(a.selection) === JSON.stringify(b.selection);

export function LiveWaveform({ capture, view, onView }: { capture: CaptureInfo; view: ViewState; onView: (v: ViewState) => void }) {
  const device = useStore((s) => s.session?.running.find((r) => r.capture === capture.id)?.device);
  const rate = capture.sampleRateHz;
  const [count, setCount] = useState(capture.sampleCount);
  // the width followed, or null while the person looks elsewhere
  const [span, setSpan] = useState<number | null>(() => Math.max(MIN_SPAN, Math.round(rate * LIVE_SECONDS)));
  // the last view told to the window; the engine's view at the start is not a change by the person
  const reported = useRef<ViewState | null>(view);

  useEffect(
    () =>
      onEngineEvent((e) => {
        if (e.event === 'capture.progress' && e.capture === capture.id && typeof e.samples === 'number') {
          const n = e.samples;
          setCount((c) => Math.max(c, n));
        }
      }),
    [capture.id],
  );

  const known = Math.max(count, capture.sampleCount);
  const shown: ViewState = span === null ? view : { ...view, ...following(span, known) };
  const live = useMemo(() => ({ ...capture, sampleCount: known }), [capture, known]);
  const shownRef = useRef(shown);
  shownRef.current = shown;

  /** The person (or the toolbar) changed the view. */
  const change = (next: ViewState) => {
    const r = liveView(shownRef.current, next, known, span);
    setSpan(r.span);
    const v = { ...next, ...r.range };
    reported.current = v;
    onView(v);
  };

  // the toolbar's zoom and "whole capture" change the view from outside
  useEffect(() => {
    if (reported.current && same(view, reported.current)) return;
    reported.current = view;
    change(view);
    // only a new view from outside matters here, not every new render of `change`
  }, [view.from, view.to]);

  // while following, tell the rest of the window (status line, agents) once a second
  useEffect(() => {
    if (span === null) return;
    const t = window.setInterval(() => {
      reported.current = shownRef.current;
      onView(shownRef.current);
    }, 1000);
    return () => window.clearInterval(t);
  }, [span, onView]);

  // When the capture ends (this view goes), the window keeps what was shown last. A view that was
  // following ends on the final count: the session read that ended the capture has it, and it can be
  // well past the last progress heard of, which in a short capture may be none at all.
  const onViewRef = useRef(onView);
  onViewRef.current = onView;
  const followedRef = useRef({ span, known });
  followedRef.current = { span, known };
  useEffect(
    () => () => {
      const { span, known } = followedRef.current;
      const ended = useStore.getState().session?.captures.find((c) => c.id === capture.id)?.sampleCount ?? 0;
      onViewRef.current(span === null ? shownRef.current : { ...shownRef.current, ...following(span, Math.max(known, ended)) });
    },
    [capture.id],
  );

  return (
    <>
      <div className="live" role="group" aria-label="Live capture">
        <span className="live__state">
          <i className="led led--live" />
          Live
        </span>
        <span className="live__time">{elapsed(known / rate)} captured</span>
        <span className="note live__note">
          {known === 0
            ? capture.trigger !== null && capture.trigger !== undefined
              ? 'Waiting for the trigger…'
              : 'Waiting for the first data…'
            : span === null
              ? 'You are looking back; new data keeps arriving.'
              : 'Following the newest data.'}
        </span>
        <span className="grow" />
        {span === null ? (
          <Button size="sm" icon="play" onPress={() => change({ ...shown, ...following(shown.to - shown.from, known) })}>
            Follow
          </Button>
        ) : (
          <Button
            size="sm"
            variant="quiet"
            onPress={() => {
              setSpan(null);
              reported.current = shown;
              onView(shown);
            }}
          >
            Stay here
          </Button>
        )}
        {device && (
          <Button size="sm" icon="stop" onPress={() => void run('capture.stop', { device })}>
            Stop capture
          </Button>
        )}
      </div>
      <Waveform capture={live} view={shown} onView={change} follow={span !== null} />
    </>
  );
}
