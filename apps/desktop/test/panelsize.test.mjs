import test from 'node:test';
import assert from 'node:assert/strict';
import { INITIAL, LIMITS, fit, mostFor, restore, sizeForKey } from '../src/renderer/src/panelsize.ts';

test('a size stays between the smallest and the largest', () => {
  assert.equal(fit('inspector', 100, 1440), LIMITS.inspector.min);
  assert.equal(fit('inspector', 400.4, 1440), 400);
  assert.equal(fit('inspector', 5000, 1440), 560);
});

test('a panel leaves the waveform room in a small window, but never goes below its smallest', () => {
  // 45 % of 960 pixels
  assert.equal(mostFor('side', 960), 432);
  assert.equal(fit('side', 500, 960), 432);
  // a very small room: the smallest size wins over the share
  assert.equal(mostFor('side', 400), LIMITS.side.min);
  assert.equal(fit('bottom', 600, 500), 350);
});

test('a size that is no number becomes the initial one', () => {
  assert.equal(fit('bottom', NaN, 900), LIMITS.bottom.initial);
  assert.equal(fit('bottom', NaN, 200), 140);
});

test('stored sizes come back; what is missing, wrong or out of range is replaced', () => {
  assert.deepEqual(restore(null), INITIAL);
  assert.deepEqual(restore('not json'), INITIAL);
  assert.deepEqual(restore('[1,2]'), INITIAL);
  assert.deepEqual(restore('{"side":400,"inspector":"wide","bottom":9999}'), { side: 400, inspector: 300, bottom: 720 });
  assert.deepEqual(restore('{"side":10}'), { ...INITIAL, side: 260 });
});

test('the arrow keys move an edge, further with Shift, and stop at the limits', () => {
  const key = (k, shift = false, size = 300) => sizeForKey('inspector', size, 1440, k, shift, 'ArrowLeft', 'ArrowRight');
  assert.equal(key('ArrowLeft'), 316);
  assert.equal(key('ArrowRight'), 284);
  assert.equal(key('ArrowLeft', true), 364);
  assert.equal(key('ArrowRight', false, 262), 260);
  assert.equal(key('ArrowLeft', true, 540), 560);
});

test('Home, End and Enter go to the smallest, the largest and the initial size', () => {
  const key = (k) => sizeForKey('bottom', 400, 1000, k, false, 'ArrowUp', 'ArrowDown');
  assert.equal(key('Home'), 120);
  assert.equal(key('End'), 700);
  assert.equal(key('Enter'), 240);
  assert.equal(key('a'), null);
  assert.equal(key('ArrowLeft'), null);
});
