import test from 'node:test';
import assert from 'node:assert/strict';
import { COMMANDS, commandForKey, filterEntries, inDialog, keysOf, withoutMod } from '../src/renderer/src/commands.ts';

const press = (key, over = {}) => ({ key, ctrlKey: true, metaKey: false, altKey: false, shiftKey: false, ...over });
const byId = (id) => COMMANDS.find((c) => c.id === id);

test('every command has its own id, and no two share a key', () => {
  assert.equal(new Set(COMMANDS.map((c) => c.id)).size, COMMANDS.length);
  const seen = new Map();
  for (const c of COMMANDS) {
    for (const k of c.keys ?? []) {
      // 'any' takes both the shifted and the plain key
      for (const shift of k.shift === 'any' ? [true, false] : [!!k.shift]) {
        const key = `${k.plain ? '' : 'mod+'}${shift ? 'shift+' : ''}${k.key}`;
        assert.equal(seen.get(key), undefined, `${key} is ${seen.get(key)} and ${c.id}`);
        seen.set(key, c.id);
      }
    }
  }
});

test('a key with Ctrl or Cmd means its command, in either case of the letter', () => {
  assert.equal(commandForKey(press('o')), 'file.open');
  assert.equal(commandForKey(press('O', { ctrlKey: false, metaKey: true })), 'file.open');
  assert.equal(commandForKey(press('k')), 'palette');
  assert.equal(commandForKey(press('f')), 'view.search');
});

test('Shift tells save from save as and undo from redo', () => {
  assert.equal(commandForKey(press('s')), 'file.save');
  assert.equal(commandForKey(press('S', { shiftKey: true })), 'file.saveAs');
  assert.equal(commandForKey(press('z')), 'history.undo');
  assert.equal(commandForKey(press('Z', { shiftKey: true })), 'history.redo');
  assert.equal(commandForKey(press('y')), 'history.redo');
});

test('zoom works with and without Shift, as layouts differ', () => {
  assert.equal(commandForKey(press('=')), 'zoom.in');
  assert.equal(commandForKey(press('+', { shiftKey: true })), 'zoom.in');
  assert.equal(commandForKey(press('-')), 'zoom.out');
  assert.equal(commandForKey(press('0')), 'zoom.all');
});

test('a letter alone, with Alt, or one without a command means nothing', () => {
  assert.equal(commandForKey(press('o', { ctrlKey: false })), null);
  assert.equal(commandForKey(press('o', { altKey: true })), null);
  assert.equal(commandForKey(press('q')), null);
});

test("the waveform's own keys work with AltGr, which arrives as Ctrl and Alt", () => {
  const plain = { key: '[', ctrlKey: false, metaKey: false, altKey: false, shiftKey: false };
  assert.equal(withoutMod(plain), true);
  assert.equal(withoutMod({ ...plain, ctrlKey: true, altKey: true }), true, '"[" on a German keyboard');
  assert.equal(withoutMod({ ...plain, ctrlKey: true }), false);
  assert.equal(withoutMod({ ...plain, metaKey: true }), false);
  assert.equal(withoutMod({ ...plain, altKey: true }), true, 'Alt alone is Option on macOS, which types "[" there');
  assert.equal(withoutMod({ ...plain, ctrlKey: true, altKey: true, metaKey: true }), false);
  // and AltGr never means a command of the window
  assert.equal(commandForKey(press('k', { altKey: true })), null);
});

test('a key pressed in a dialog is told from one pressed in the window', () => {
  const inside = { closest: (selector) => (selector.includes('[role="dialog"]') && selector.includes('[role="alertdialog"]') ? {} : null) };
  const outside = { closest: () => null };
  assert.equal(inDialog(inside), true);
  assert.equal(inDialog(outside), false);
  assert.equal(inDialog(null), false, 'a key with no element as its target');
  assert.equal(inDialog({}), false, 'the window or the document as the target');
});

test('F1 works alone and not with Ctrl', () => {
  assert.equal(commandForKey(press('F1', { ctrlKey: false })), 'help.keys');
  assert.equal(commandForKey(press('F1')), null);
});

test('keys are shown as people read them', () => {
  assert.deepEqual(keysOf(byId('file.saveAs'), 'Ctrl'), ['Ctrl', 'Shift', 'S']);
  assert.deepEqual(keysOf(byId('zoom.in'), '⌘'), ['⌘', '+']);
  assert.deepEqual(keysOf(byId('zoom.out'), 'Ctrl'), ['Ctrl', '−']);
  assert.deepEqual(keysOf(byId('help.keys'), 'Ctrl'), ['F1']);
  assert.equal(keysOf(byId('protocols.find'), 'Ctrl'), undefined);
});

const items = [
  { title: 'Save', group: 'File' },
  { title: 'Save as', group: 'File' },
  { title: 'Search the capture', group: 'Capture', hint: 'Decoded content, edges, pulses', keywords: ['find'] },
  { title: 'Add a marker', group: 'Capture' },
  { title: 'Markers', group: 'Capture' },
  { title: 'reset', group: 'Markers', hint: '250 ms' },
];
const titles = (q) => filterEntries(items, q).map((i) => i.title);

test('an empty query keeps everything in its order', () => {
  assert.deepEqual(filterEntries(items, '  '), items);
});

test('a title that starts with the query comes first, then a word that does, then the rest', () => {
  assert.deepEqual(titles('mark'), ['Markers', 'Add a marker', 'reset']);
  assert.deepEqual(titles('sa'), ['Save', 'Save as']);
});

test('hints, groups and keywords are searched too, in any case', () => {
  assert.deepEqual(titles('FIND'), ['Search the capture']);
  assert.deepEqual(titles('pulses'), ['Search the capture']);
  assert.deepEqual(titles('250'), ['reset']);
});

test('every word of the query must match', () => {
  assert.deepEqual(titles('add marker'), ['Add a marker']);
  assert.deepEqual(titles('save nothing'), []);
});
