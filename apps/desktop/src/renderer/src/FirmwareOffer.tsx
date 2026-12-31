// The firmware part of the analyser panel: what the app offers for this analyser, or why it offers
// nothing, and the way into the update dialog (firmwareoffer.ts says when). It never starts an
// update, and an offer that was dismissed stays quiet for that version.
import { Button } from '@logica/ui';
import { ownFirmware } from './deviceabout.ts';
import { BOOTLOADER_FACTS, offerFor, shown, type Target } from './firmwareoffer.ts';
import { dismissFirmware, openFirmware, useStore } from './store.ts';

export function FirmwareOffer({ info, busy }: { info: Target; busy: boolean }) {
  const releases = useStore((s) => s.releases);
  const dismissed = useStore((s) => s.dismissed);
  // an analyser in its bootloader is not "updatable": it waits for an update
  const waits = !!info.waiting && !ownFirmware(info);
  if (!info.updatable && !info.needsFirmware && !waits) return null;
  const offer = offerFor(info, releases);
  const offered = offer !== null && shown(offer, releases, dismissed);
  // on FNIRSI's firmware it cannot be seen whether Logica's bootloader is behind it
  const stock = !info.waiting && !ownFirmware(info);
  return (
    <div className="form__row" role="group" aria-label="Firmware of this analyser">
      {offer && (offered || offer.is !== 'offered') && <span className="note note--wrap">{offer.text}</span>}
      <Button size={info.waiting ? 'md' : 'sm'} variant={waits || info.needsFirmware ? 'primary' : 'default'} isDisabled={busy} onPress={() => openFirmware(info)}>
        Update firmware…
      </Button>
      {offered && !offer.urgent && releases?.firmware && (
        <Button size="sm" variant="quiet" onPress={() => dismissFirmware(releases.firmware!.version)}>
          Not this version
        </Button>
      )}
      <span className="note note--wrap">
        {stock && "This needs Logica's bootloader in the analyser. Logica cannot see from here whether it is there; without it, nothing is written. "}
        You see what would be written before anything is.
      </span>
      {/* whatever is offered: a file can be chosen for either model, and needs the bootloader too */}
      {stock && (
        <details className="find__more">
          <summary>What installing Logica&apos;s bootloader means</summary>
          <ul className="firmware__points">
            {BOOTLOADER_FACTS.map((f) => (
              <li key={f}>{f}</li>
            ))}
          </ul>
        </details>
      )}
    </div>
  );
}
