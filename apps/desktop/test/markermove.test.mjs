import test from 'node:test';
import assert from 'node:assert/strict';
import { moved } from '../src/renderer/src/markermove.ts';

const view = { from: 0, to: 1000 };

test('a marker moves by what the pixels are worth in the view', () => {
  assert.deepEqual(moved({ at: 250, end: null }, 100, view, 400, 1000), { at: 500, end: null });
  assert.deepEqual(moved({ at: 250, end: null }, -40, view, 400, 1000), { at: 150, end: null });
  // zoomed in, the same pixels are fewer samples
  assert.deepEqual(moved({ at: 250, end: null }, 100, { from: 200, to: 300 }, 400, 1000), { at: 275, end: null });
});

test('a marker stays inside the capture', () => {
  assert.deepEqual(moved({ at: 250, end: null }, -4000, view, 400, 1000), { at: 0, end: null });
  assert.deepEqual(moved({ at: 250, end: null }, 4000, view, 400, 1000), { at: 999, end: null });
});

test('a stretch keeps its length, also at the ends', () => {
  assert.deepEqual(moved({ at: 200, end: 300 }, 40, view, 400, 1000), { at: 300, end: 400 });
  assert.deepEqual(moved({ at: 200, end: 300 }, 4000, view, 400, 1000), { at: 900, end: 1000 });
  assert.deepEqual(moved({ at: 200, end: 300 }, -4000, view, 400, 1000), { at: 0, end: 100 });
});

test('nothing to measure against leaves the marker where it is', () => {
  assert.deepEqual(moved({ at: 5, end: null }, 10, view, 0, 1000), { at: 5, end: null });
  assert.deepEqual(moved({ at: 5, end: null }, 10, view, 400, 0), { at: 5, end: null });
});
