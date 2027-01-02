import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { releaseNotes } from '../src/renderer/src/releasenotes.ts';

/** The text of blocks or parts as it would be read, without the marks. */
const read = (parts) => parts.map((p) => (p.kind === 'strong' ? read(p.parts) : p.text)).join('');
const text = (t) => ({ kind: 'text', text: t });

test("DLA firmware 0.1.0's notes are a heading and a list with whole sentences", () => {
  const notes = readFileSync(new URL('./fixtures/dla-firmware-0.1.0-news.md', import.meta.url), 'utf8');
  const [heading, list, ...rest] = releaseNotes(notes);
  assert.deepEqual(heading, { kind: 'heading', level: 3, parts: [text('Added')] });
  assert.equal(rest.length, 0);
  assert.equal(list.kind, 'list');
  assert.equal(list.ordered, false);
  assert.equal(list.items.length, notes.split('\n').filter((l) => l.startsWith('- ')).length);
  for (const item of list.items) assert.deepEqual(item.map((b) => b.kind), ['paragraph']);
  const first = read(list.items[0][0].parts);
  assert.ok(first.startsWith("The first release: Logica's own firmware"), first);
  assert.ok(first.includes('A capture is sent to the computer while it runs'), first);
  assert.ok(first.endsWith('(#436)'), first);
  assert.ok(!/\n| {2}/.test(first), first);
  // the same from a body with Windows line ends
  assert.deepEqual(releaseNotes(notes.replaceAll('\n', '\r\n')), [heading, list]);
});

test('empty notes are no blocks', () => {
  for (const notes of ['', '  ', '\n\n \r\n']) assert.deepEqual(releaseNotes(notes), []);
});

test('lists in lists, numbers, paragraphs of one item, bold, code and links', () => {
  const blocks = releaseNotes(
    ['## 1.0', '', '#### Fixed', '- **`pwm` works**, see', '  [the page](https://example.org/a).', '  - inner', '    on two lines', '- next', '', '  A second paragraph.', '', 'After the list,', '2026. Not a list.', '', '3. three', '4. four', '### Changed'].join('\n'),
  );
  assert.deepEqual(blocks.map((b) => b.kind), ['heading', 'heading', 'list', 'paragraph', 'list', 'heading']);
  // no level is skipped
  assert.deepEqual([blocks[0], blocks[1], blocks[5]].map((b) => b.level), [3, 4, 4]);
  const [one, two] = blocks[2].items;
  assert.deepEqual(one[0].parts, [{ kind: 'strong', parts: [{ kind: 'code', text: 'pwm' }, text(' works')] }, text(', see the page (https://example.org/a).')]);
  assert.equal(read(one[1].items[0][0].parts), 'inner on two lines');
  assert.deepEqual(two.map((b) => read(b.parts)), ['next', 'A second paragraph.']);
  assert.equal(read(blocks[3].parts), 'After the list, 2026. Not a list.');
  assert.equal(blocks[4].ordered, true);
  assert.equal(blocks[4].start, 3);
});

test('what is not understood stays as it was written', () => {
  assert.deepEqual(releaseNotes('| a | b |\n|---|---|\n\n```\n  ## not a heading\n- nor a list\n```'), [
    { kind: 'lines', text: '| a | b |\n|---|---|' },
    { kind: 'lines', text: '  ## not a heading\n- nor a list' },
  ]);
  const odd = 'an unclosed ** and ` and *one* star';
  assert.deepEqual(releaseNotes(odd), [{ kind: 'paragraph', parts: [text(odd)] }]);
});

test('what looks like HTML or a script is only text', () => {
  const html = '<script>alert(1)</script> <img src=x onerror=alert(1)> &amp;';
  assert.deepEqual(releaseNotes(html), [{ kind: 'paragraph', parts: [text(html)] }]);
  const [p] = releaseNotes('[click](javascript:void)');
  assert.deepEqual(p.parts, [text('click (javascript:void)')]);
});

test('very long and hostile notes are read in good time, and nothing is lost', () => {
  const began = Date.now();
  const long = releaseNotes('- item\n  more\n'.repeat(20_000));
  assert.equal(long[0].items.length, 20_000);
  assert.equal(releaseNotes('word '.repeat(100_000)).length, 1);
  assert.ok(releaseNotes(`${'- '.repeat(50_000)}end`).length);
  releaseNotes('**'.repeat(50_000));
  releaseNotes('['.repeat(50_000));
  releaseNotes('`a'.repeat(50_000));
  assert.ok(Date.now() - began < 20_000);
});
