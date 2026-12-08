// The command palette and the keyboard map (docs/development/ui.md: command palette first).
// The palette finds every command of the window with its key, the open captures, and the
// decoders, channels and markers of the capture in front; the map lists the keys.
import { useMemo, useState } from 'react';
import { Palette, Sheet, type PaletteItem } from '@logica/ui';
import { mod } from './bridge.ts';
import { at, count, rate } from './format.ts';
import { activate, inspect, jumpTo, who, type CaptureInfo, type Session } from './store.ts';
import { COMMANDS, WAVEFORM_KEYS, filterEntries, keysOf, type Entry } from './commands.ts';

type Item = PaletteItem & Entry & { run: () => void };

export function CommandPalette({
  isOpen,
  onClose,
  session,
  active,
  actions,
}: {
  isOpen: boolean;
  onClose: () => void;
  session: Session;
  active: CaptureInfo | undefined;
  actions: Record<string, () => void>;
}) {
  const [query, setQuery] = useState('');
  const items = useMemo<Item[]>(() => {
    const commands: Item[] = COMMANDS.filter((c) => c.id !== 'palette' && actions[c.id]).map((c) => {
      const shortcut = keysOf(c, mod());
      return {
        id: `x:${c.id}`,
        title: c.id === 'agents.pause' ? (session.agentsPaused ? 'Let agents continue' : 'Stop agent actions') : c.title,
        group: c.group,
        ...(c.hint ? { hint: c.hint } : {}),
        ...(c.keywords ? { keywords: c.keywords } : {}),
        ...(shortcut ? { shortcut } : {}),
        ...(c.needsCapture && !active ? { disabledReason: 'No capture is open' } : {}),
        run: actions[c.id]!,
      };
    });
    const captures: Item[] = session.captures.map((c) => ({
      id: `c:${c.id}`,
      title: c.title,
      group: 'Open captures',
      hint: `${rate(c.sampleRateHz)} · ${count(c.channels.length, 'channel')}`,
      run: () => activate(c.id),
    }));
    if (!active) return [...commands, ...captures];
    const decoders: Item[] = active.decoders.map((d) => ({
      id: `d:${d.id}`,
      title: d.config.name,
      group: 'Decoders',
      hint: count(d.frames, 'frame'),
      run: () => inspect({ kind: 'decoder', id: d.id }),
    }));
    const channels: Item[] = active.channels.map((c) => ({
      id: `h:${c.index}`,
      title: c.name && c.name !== `CH${c.index}` ? `CH${c.index} ${c.name}` : `CH${c.index}`,
      group: 'Channels',
      ...(c.hidden ? { hint: 'Hidden' } : {}),
      run: () => inspect({ kind: 'channel', index: c.index }),
    }));
    const analog: Item[] = active.analog.map((a) => ({
      id: `a:${a.id}`,
      title: a.config.name,
      group: 'Virtual analog channels',
      run: () => inspect({ kind: 'analog', id: a.id }),
    }));
    const markers: Item[] = active.markers.map((m) => ({
      id: `m:${m.id}`,
      title: m.label || 'Marker',
      group: 'Markers',
      hint: `${at(m.at, active.sampleRateHz)} · set by ${who(m.by)}`,
      run: () => {
        jumpTo(active, m.at, m.end ?? m.at);
        inspect({ kind: 'marker', id: m.id });
      },
    }));
    return [...commands, ...captures, ...decoders, ...channels, ...analog, ...markers];
  }, [session, active, actions]);
  const found = useMemo(() => filterEntries(items, query).slice(0, 100), [items, query]);
  return (
    <Palette
      isOpen={isOpen}
      onClose={() => {
        onClose();
        setQuery('');
      }}
      label="Search commands"
      placeholder="Search commands, captures, decoders, channels, markers"
      query={query}
      onQuery={setQuery}
      items={found}
      onChoose={(id) => items.find((i) => i.id === id)?.run()}
      empty="Nothing by that name. Try another word, such as zoom, marker or save."
    />
  );
}

export function KeyboardMap({ isOpen, onClose }: { isOpen: boolean; onClose: () => void }) {
  const groups = [...new Set(COMMANDS.map((c) => c.group))];
  return (
    <Sheet isOpen={isOpen} title="Keyboard shortcuts" width="wider" onClose={onClose}>
      <div className="keys">
        {groups.map((g) => {
          const withKeys = COMMANDS.filter((c) => c.group === g && c.keys);
          if (!withKeys.length) return null;
          return (
            <section key={g} aria-label={g}>
              <h3>{g}</h3>
              <dl>
                {withKeys.map((c) => (
                  <div key={c.id}>
                    <dt>{c.title}</dt>
                    <dd>
                      <kbd className="lg-kbd">{keysOf(c, mod())!.join(' ')}</kbd>
                    </dd>
                  </div>
                ))}
              </dl>
            </section>
          );
        })}
        <section aria-label="In the waveform">
          <h3>In the waveform</h3>
          <dl>
            {WAVEFORM_KEYS.map(([what, keys]) => (
              <div key={what}>
                <dt>{what}</dt>
                <dd>
                  <kbd className="lg-kbd">{keys}</kbd>
                </dd>
              </div>
            ))}
          </dl>
        </section>
      </div>
      <p className="note">Everything else is in the command palette ({mod()} K): type what you want to do.</p>
    </Sheet>
  );
}
