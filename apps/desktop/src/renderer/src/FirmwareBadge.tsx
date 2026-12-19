// The small mark on an analyser that runs Logica's own firmware (deviceabout.ts says when). It is
// text, so it does not rely on colour, and its meaning is in the tooltip and, for a screen reader,
// in the text of the badge itself.
import { firmwareBadge, type AboutInfo } from './deviceabout.ts';

export function FirmwareBadge({ info }: { info: Pick<AboutInfo, 'driver' | 'firmware'> }) {
  const badge = firmwareBadge(info);
  if (!badge) return null;
  return (
    <span className="fwtag" title={badge.meaning}>
      {badge.text}
    </span>
  );
}
