// What the engine is busy with, where it cannot be missed (docs/development/ui.md): a card at the
// top of the window with the work's name and, once it takes long, for how long it has run. A
// large file takes a while to open, and without this nothing says that it is being opened.
import { useEffect, useState } from 'react';
import { elapsed } from './format.ts';
import { useStore } from './store.ts';

/** Work shorter than this is not announced: a card that flashes by only distracts. */
const AFTER_MS = 400;
/** From here on the card also says how long the work has run. */
const COUNT_FROM_S = 3;

export function Busy() {
  const label = useStore((s) => s.busy[0] ?? null);
  const [since, setSince] = useState<number | null>(null);
  const [now, setNow] = useState(0);

  useEffect(() => {
    if (label === null) {
      setSince(null);
      return;
    }
    const started = Date.now();
    const show = window.setTimeout(() => {
      setSince(started);
      setNow(Date.now());
    }, AFTER_MS);
    const tick = window.setInterval(() => setNow(Date.now()), 1000);
    return () => {
      window.clearTimeout(show);
      window.clearInterval(tick);
    };
  }, [label]);

  if (label === null || since === null) return null;
  const seconds = Math.max(0, (now - since) / 1000);
  return (
    <div className="busy" role="status">
      <i className="busy__spin" aria-hidden="true" />
      <span>{label}</span>
      {seconds >= COUNT_FROM_S && <span className="busy__time">{elapsed(Math.floor(seconds))}</span>}
      <span className="busy__bar" aria-hidden="true" />
    </div>
  );
}
