// The activity panel: every change to the session, newest first, with who made it. Changes can be
// taken back, and agents' capture and output commands can be stopped at once.
import { Button, Icon } from '@logica/ui';
import { isAgent, run, useStore, who } from '../store.ts';

export function Activity() {
  const session = useStore((s) => s.session);
  if (!session) return null;
  // the engine lists the newest first
  const entries = session.recent;
  const canUndo = entries.some((h) => !h.undone && !h.discarded && h.inverse);
  const canRedo = entries.some((h) => h.undone && !h.discarded);
  const agents = entries.some((h) => isAgent(h.actor));
  return (
    <div className="panel">
      <div className="panel__head">
        <h2>Activity</h2>
        <span className="grow" />
        <Button size="sm" icon="undo" isDisabled={!canUndo} onPress={() => void run('history.undo', {})}>
          Undo
        </Button>
        <Button size="sm" icon="redo" isDisabled={!canRedo} onPress={() => void run('history.redo', {})}>
          Redo
        </Button>
      </div>
      {(agents || session.agentsPaused) && (
        <div className="panel__row">
          <span className="note">
            {session.agentsPaused
              ? 'Agents cannot capture or switch outputs until you let them continue. They can still read and add markers.'
              : 'Agents work in this session.'}
          </span>
          <Button size="sm" icon={session.agentsPaused ? 'play' : 'stop'} onPress={() => void run('session.pauseAgents', { paused: !session.agentsPaused })}>
            {session.agentsPaused ? 'Let agents continue' : 'Stop agent actions'}
          </Button>
        </div>
      )}
      {entries.length === 0 && <p className="note panel__empty">Nothing has changed yet. Decoders, markers, names and captures appear here as they are made.</p>}
      <ol className="feed">
        {entries.map((h) => (
          <li key={h.id} className="feed__item" data-agent={isAgent(h.actor) || undefined} data-undone={h.undone || undefined}>
            <Icon name={isAgent(h.actor) ? 'agent' : 'person'} size={14} />
            <span className="feed__text">
              <span>{h.summary}</span>
              <span className="note">
                {who(h.actor)}
                {h.undone ? ' · undone' : ''}
                {h.neverBecause ? ` · cannot be undone: ${h.neverBecause}` : ''}
              </span>
            </span>
          </li>
        ))}
      </ol>
    </div>
  );
}
