// The notice of new DLA firmware on GitHub (ADR 0025): a line over the window for a connected
// analyser that should be told (firmwareoffer.ts says which), and the release's changelog. Nothing
// is downloaded or written from here without the person asking.
import { useState } from 'react';
import { Button, Sheet } from '@logica/ui';
import { ReleaseNotes } from './ReleaseNotes.tsx';
import { downloadable, offerFor, shown } from './firmwareoffer.ts';
import { dismissFirmware, openFirmware, useStore } from './store.ts';

export function FirmwareNotice() {
  const session = useStore((s) => s.session);
  const releases = useStore((s) => s.releases);
  const dismissed = useStore((s) => s.dismissed);
  const [reading, setReading] = useState(false);
  const release = releases?.firmware;
  if (!release) return null;
  const told = (session?.devices ?? []).flatMap((d) => {
    const offer = offerFor(d.info, releases);
    return offer && shown(offer, releases, dismissed) ? [{ info: d.info, offer, busy: d.capturing }] : [];
  })[0];
  if (!told) return null;
  return (
    <div className="banner" role="status" aria-label="New firmware">
      <span>{told.offer.text}</span>
      <Button size="sm" variant="quiet" onPress={() => setReading(true)}>
        What is new
      </Button>
      <Button size="sm" isDisabled={told.busy} onPress={() => openFirmware(told.info, !!downloadable(told.info, releases))}>
        {downloadable(told.info, releases) ? 'Download…' : 'Update firmware…'}
      </Button>
      {!told.offer.urgent && (
        <Button size="sm" variant="quiet" onPress={() => dismissFirmware(release.version)}>
          Not this version
        </Button>
      )}
      <Sheet
        title={`DLA firmware ${release.version}`}
        isOpen={reading}
        onClose={() => setReading(false)}
      >
        <ReleaseNotes notes={release.news} empty="The release says nothing about what changed." />
        <p>
          <a href={release.page} target="_blank" rel="noreferrer">
            Open the release page
          </a>
        </p>
      </Sheet>
    </div>
  );
}
