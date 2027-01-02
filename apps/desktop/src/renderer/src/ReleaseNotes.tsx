// A release's changelog with its headings and lists (releasenotes.ts reads it). React elements
// only: whatever the text holds, it is shown and never run.
import { createElement, useMemo, type ReactNode } from 'react';
import { releaseNotes, type Block, type Inline } from './releasenotes.ts';

export function ReleaseNotes({ notes, empty }: { notes: string; empty: string }) {
  const read = useMemo(() => releaseNotes(notes), [notes]);
  return <div className="releasenotes">{read.length ? read.map(block) : <p>{empty}</p>}</div>;
}

function inline(part: Inline, key: number): ReactNode {
  if (part.kind === 'strong') return <strong key={key}>{part.parts.map(inline)}</strong>;
  if (part.kind === 'code') return <code key={key}>{part.text}</code>;
  return part.text;
}

function block(b: Block, key: number): ReactNode {
  if (b.kind === 'heading') return createElement(`h${b.level}`, { key }, b.parts.map(inline));
  if (b.kind === 'paragraph') return <p key={key}>{b.parts.map(inline)}</p>;
  if (b.kind === 'lines') return <pre key={key}>{b.text}</pre>;
  const items = b.items.map((item, n) => (
    // an item of one paragraph is a line of the list, without a paragraph's space
    <li key={n}>{item.length && item[0]!.kind === 'paragraph' ? [item[0]!.parts.map(inline), ...item.slice(1).map((x, i) => block(x, i + 1))] : item.map(block)}</li>
  ));
  return b.ordered ? (
    <ol key={key} start={b.start}>
      {items}
    </ol>
  ) : (
    <ul key={key}>{items}</ul>
  );
}
