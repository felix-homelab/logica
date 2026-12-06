// The formatters at the edges of the window: a range keeps its ends apart, and counts read as
// words (docs/development/ui.md).
import test from 'node:test';
import assert from 'node:assert/strict';
import { count, rangeTimes } from '../src/renderer/src/format.ts';

test('a range shows both ends even when they are a few samples apart at a large time', () => {
  const [from, to] = rangeTimes(2_500_000, 2_500_005, 10_000_000);
  assert.equal(from, '250.0000 ms');
  assert.equal(to, '250.0005 ms');
  assert.notEqual(from, to);
});

test('a range from the start says seconds, not a bare 0', () => {
  assert.deepEqual(rangeTimes(0, 10_000_000, 10_000_000), ['0 s', '1 s']);
});

test('a count is singular for one and plural otherwise', () => {
  assert.equal(count(1, 'channel'), '1 channel');
  assert.equal(count(2, 'channel'), '2 channels');
  assert.equal(count(0, 'frame'), '0 frames');
});