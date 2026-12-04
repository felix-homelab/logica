import test from 'node:test';
import assert from 'node:assert/strict';
import { LEAST, activity, dragTo, grab, rangeForKey, windowAt } from '../src/renderer/src/minimap.ts';

test('activity counts the edges of all traces per column, the busiest column being 1', () => {
  const a = activity([{ edges: [0, 10, 20, 990] }, { edges: [5] }], 0, 1000, 1, 10);
  assert.equal(a.length, 10);
  assert.equal(a[0], 1);
  assert.ok(a[9] > 0 && a[9] < 1);
  assert.deepEqual(a.slice(1, 9), new Array(8).fill(0));
});

test('activity takes transitions per bucket where the edges are too many to list', () => {
  // four buckets of 250 samples onto two columns
  const a = activity([{ counts: [3, 1, 0, 0] }], 0, 1000, 250, 2);
  assert.deepEqual(a, [1, 0]);
  // a quiet stretch next to a busy one still shows: the scale is logarithmic
  const b = activity([{ counts: [1000, 1] }], 0, 1000, 500, 2);
  assert.ok(b[1] > 0.05);
});

test('activity of nothing is nothing', () => {
  assert.deepEqual(activity([], 0, 1000, 1, 3), [0, 0, 0]);
  assert.deepEqual(activity([{ edges: [1] }], 0, 0, 1, 3), [0, 0, 0]);
  assert.deepEqual(activity([{ edges: [1] }], 0, 10, 1, 0), []);
  assert.deepEqual(activity([{ edges: [], counts: null }], 0, 10, 1, 2), [0, 0]);
});

test('the window sits where the view is, and is never too narrow to take hold of', () => {
  assert.deepEqual(windowAt({ from: 250, to: 500 }, 1000, 400), { x: 100, w: 100 });
  assert.deepEqual(windowAt({ from: 0, to: 1000 }, 1000, 400), { x: 0, w: 400 });
  // a deep zoom: the least width, centred on the view and kept inside
  assert.deepEqual(windowAt({ from: 500, to: 501 }, 1000, 400), { x: 200.2 - LEAST / 2, w: LEAST });
  assert.deepEqual(windowAt({ from: 999, to: 1000 }, 1000, 400), { x: 400 - LEAST, w: LEAST });
  assert.deepEqual(windowAt({ from: 0, to: 0 }, 0, 400), { x: 0, w: 400 });
});

test('a drag inside the window keeps the place under the pointer; outside it centres the view', () => {
  const view = { from: 250, to: 500 };
  // taken at a quarter of the window
  const held = grab(125, view, 1000, 400);
  assert.equal(held, 62.5);
  assert.deepEqual(dragTo(125, held, 250, 1000, 400), { from: 250, to: 500 });
  assert.deepEqual(dragTo(225, held, 250, 1000, 400), { from: 500, to: 750 });
  // outside: the middle of the view goes to the pointer
  assert.equal(grab(300, view, 1000, 400), 125);
  assert.deepEqual(dragTo(300, 125, 250, 1000, 400), { from: 625, to: 875 });
  // and never past the ends
  assert.deepEqual(dragTo(-50, 125, 250, 1000, 400), { from: 0, to: 250 });
  assert.deepEqual(dragTo(900, 125, 250, 1000, 400), { from: 750, to: 1000 });
});

test('keys move the view by a tenth, a half or a whole view, and to the ends', () => {
  const view = { from: 400, to: 600 };
  assert.deepEqual(rangeForKey('ArrowRight', false, view, 1000), { from: 420, to: 620 });
  assert.deepEqual(rangeForKey('ArrowLeft', true, view, 1000), { from: 300, to: 500 });
  assert.deepEqual(rangeForKey('PageDown', false, view, 1000), { from: 600, to: 800 });
  assert.deepEqual(rangeForKey('PageUp', false, view, 1000), { from: 200, to: 400 });
  assert.deepEqual(rangeForKey('Home', false, view, 1000), { from: 0, to: 200 });
  assert.deepEqual(rangeForKey('End', false, view, 1000), { from: 800, to: 1000 });
  assert.equal(rangeForKey('a', false, view, 1000), null);
});
