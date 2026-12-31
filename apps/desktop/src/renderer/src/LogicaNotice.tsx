// A newer Logica where the app does not update itself (ADR 0025): a line with the way to the
// download page. It is a link only; nothing is downloaded from here.
import { Button } from '@logica/ui';
import { dismissLogica, useStore } from './store.ts';

export function LogicaNotice() {
  const releases = useStore((s) => s.releases);
  const dismissed = useStore((s) => s.dismissedLogica);
  const newer = releases?.newer;
  if (!newer || newer.version === dismissed) return null;
  return (
    <div className="banner" role="status" aria-label="New Logica">
      <span>
        Logica {newer.version} is available. This is {releases.logica}.
      </span>
      <a href={newer.page} target="_blank" rel="noreferrer">
        Open the download page
      </a>
      <Button size="sm" variant="quiet" onPress={() => dismissLogica(newer.version)}>
        Not this version
      </Button>
    </div>
  );
}
