// The pages of the decoded table: each is added once, where the list ends.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { addPage, againLimit } from '../src/renderer/src/pages.ts';

const page = (from, next) => ({ frames: [from, from + 1], total: 6, next });
const start = () => addPage(null, null, page(0, 2));

test('a next page is added where the list ends', () => {
  const two = addPage(start(), 2, page(2, 4));
  assert.deepEqual(two, { frames: [0, 1, 2, 3], total: 6, next: 4 });
  assert.deepEqual(addPage(two, 4, page(4, null)), { frames: [0, 1, 2, 3, 4, 5], total: 6, next: null });
});

test('the same page asked for twice is added once', () => {
  const two = addPage(start(), 2, page(2, 4));
  assert.equal(addPage(two, 2, page(2, 4)), two);
});

test('a page from further down is not added to a list that was read again', () => {
  const again = start();
  assert.equal(addPage(again, 4, page(4, null)), again, 'it would leave frames out');
});

test('a read from the start replaces the list, and a page without a list is nothing', () => {
  assert.deepEqual(addPage(addPage(start(), 2, page(2, 4)), null, page(0, 2)), page(0, 2));
  assert.equal(addPage(null, 2, page(2, 4)), null);
});

test('a list read again is as long as it was, within what one read gives', () => {
  assert.equal(againLimit(0, 200), 200);
  assert.equal(againLimit(3, 200), 200);
  assert.equal(againLimit(600, 200), 600);
  assert.equal(againLimit(4000, 200), 1000);
});
