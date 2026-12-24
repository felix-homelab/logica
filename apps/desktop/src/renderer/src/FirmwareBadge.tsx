// The small mark on an analyser that runs Logica's own firmware (deviceabout.ts says when). It is
// text, so it does not rely on colour, and its meaning is in the tooltip. A screen reader need not
// read a tooltip, so hidden text before the version says that it is the firmware's, not the app's.
import { firmwareBadge, type AboutInfo } from './deviceabout.ts';

export function FirmwareBadge({ info }: { info: Pick<AboutInfo, 'driver' | 'firmware'> }) {
  const badge = firmwareBadge(info);
  if (!badge) return null;
  return (
    <span className="fwtag" title={badge.meaning}>
      <span className="lg-visually-hidden">Firmware: </span>
      {badge.text}
    </span>
  );
}
