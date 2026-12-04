// The settings window: theme, MCP for agents, memory, updates. Every change is saved at once.
import { Button, Choice, NumberField, Switch } from '@logica/ui';
import { bridge, type Settings as S } from './bridge.ts';
import { isAgent, useStore, who } from './store.ts';

export function Settings() {
  const settings = useStore((s) => s.settings);
  const mcp = useStore((s) => s.mcp);
  const session = useStore((s) => s.session);
  if (!settings) return <main className="settings">Loading the settings…</main>;
  // the main process sends the saved settings back to every window
  const save = (next: S) => void bridge().setSettings(next);
  const agents = [...new Set((session?.recent ?? []).map((h) => h.actor).filter(isAgent))];
  return (
    <main className="settings">
      <h1>Settings</h1>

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
          note="Looks for a new version on GitHub Releases at start (Windows and Linux)."
          value={settings.updates}
          onChange={(updates) => save({ ...settings, updates })}
        />
      </section>

      <Button onPress={() => window.close()}>Close</Button>
    </main>
  );
}
