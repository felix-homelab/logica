// The settings, a dialog over the window: theme, MCP for agents, memory, updates. Every change is
// saved at once, so the dialog is only closed, never confirmed.
import { useState } from 'react';
import { Button, Choice, NumberField, Sheet, Switch } from '@logica/ui';
import { bridge, type Settings as S } from './bridge.ts';
import { isAgent, useStore, who } from './store.ts';

export function Settings({ isOpen, onClose }: { isOpen: boolean; onClose: () => void }) {
  const settings = useStore((s) => s.settings);
  const mcp = useStore((s) => s.mcp);
  const session = useStore((s) => s.session);
  if (!settings) return null;
  // the main process sends the saved settings back to every window
  const save = (next: S) => void bridge().setSettings(next);
  const agents = [...new Set((session?.recent ?? []).map((h) => h.actor).filter(isAgent))];
  return (
    <Sheet isOpen={isOpen} title="Settings" onClose={onClose}>
      <div className="settings">
      <section>
        <h2>Appearance</h2>
        <Choice
          label="Theme"
          value={settings.theme}
          options={[
            { value: 'system', label: 'Like the system' },
            { value: 'dark', label: 'Dark' },
            { value: 'light', label: 'Light' },
          ]}
          onChange={(theme) => save({ ...settings, theme })}
        />
        <Switch
          label="Show the minimap"
          note="The whole capture in a strip above the waveform, with the part in view marked. Drag in it to move the view."
          value={settings.minimap}
          onChange={(minimap) => save({ ...settings, minimap })}
        />
      </section>

      <section>
        <h2>Capturing</h2>
        <Choice
          label="A new capture"
          value={settings.newCapture}
          options={[
            { value: 'tab', label: 'Opens in a new tab' },
            { value: 'replace', label: 'Replaces the one in front' },
          ]}
          onChange={(newCapture) => save({ ...settings, newCapture })}
        />
        <p className="note">
          {settings.newCapture === 'replace'
            ? 'Starting a capture closes the capture in front, without asking, when that one came from an analyser and was never saved to a file. A capture you saved or opened from a file always stays open.'
            : 'Every capture you start gets its own tab, and the earlier ones stay open until you close them.'}{' '}
          This is about captures started in this window; a capture an agent starts always gets its own tab.
        </p>
      </section>

      <section>
        <h2>Agents</h2>
        <Switch
          label="Let agents connect (MCP)"
          note="Agents such as Claude Code reach Logica on 127.0.0.1 with a token from the lock file; nothing outside this computer can."
          value={settings.mcp}
          onChange={(on) => save({ ...settings, mcp: on })}
        />
        <p className="note" role="status">
          {mcp.port ? `On, at http://127.0.0.1:${mcp.port}/mcp.` : mcp.error ? `Not started: ${mcp.error}` : 'Off.'} Agents seen in this session:{' '}
          {agents.length ? agents.map(who).join(', ') : 'none yet'}.
        </p>
      </section>

      <section>
        <h2>Engine</h2>
        <NumberField
          label="Memory for capture data (MB)"
          note="Data beyond this stays on disk and is read when shown. Takes effect when Logica starts next."
          min={64}
          max={65536}
          step={64}
          value={settings.memoryMb}
          onChange={(memoryMb) => save({ ...settings, memoryMb })}
        />
      </section>

      <section>
        <h2>Updates</h2>
        <Switch
          label="Check for updates"
          note="Asks GitHub for new versions of Logica (Windows and Linux) and of the DLA's firmware, at start and once a day. Nothing about you or your analyser is sent."
          value={settings.updates}
          onChange={(updates) => save({ ...settings, updates })}
        />
        <CheckNow off={!settings.updates} />
      </section>
      </div>
    </Sheet>
  );
}

/** Asks GitHub for new DLA firmware now, and says what came of it. */
function CheckNow({ off }: { off: boolean }) {
  const releases = useStore((s) => s.releases);
  const [asking, setAsking] = useState(false);
  const check = async () => {
    setAsking(true);
    try {
      useStore.setState({ releases: await bridge().checkReleases() });
    } finally {
      setAsking(false);
    }
  };
  const said = off
    ? 'Switched off, Logica asks GitHub nothing.'
    : asking
      ? 'Asking GitHub…'
      : (releases?.problem ??
        (releases?.checkedAt
          ? `${releases.firmware ? `The newest DLA firmware is ${releases.firmware.version}.` : 'There is no DLA firmware release.'} Asked ${new Date(releases.checkedAt).toLocaleString()}.`
          : 'The DLA firmware has not been asked for yet.'));
  return (
    <div className="form__row">
      <Button size="sm" isDisabled={off || asking} onPress={() => void check()}>
        Check now
      </Button>
      <span className="note note--wrap" role="status">
        {said}
      </span>
    </div>
  );
}
