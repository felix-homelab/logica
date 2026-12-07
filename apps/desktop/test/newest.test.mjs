// Reading for a moving view: one read at a time, always the newest asked, and more than the view.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { newest } from '../src/renderer/src/newest.ts';
import { MAX_BUCKETS, readRange } from '../src/renderer/src/viewmath.ts';

/** A reader whose reads end when the test says so. */
function slow() {
  const started = [];
  const ends = [];
  const reader = newest((t, superseded) => {
    started.push(t);
    return new Promise((done) => ends.push(() => done(superseded())));
  });
  /** Ends the oldest read under way and lets what follows start. */
  const end = async () => {
    ends.shift()();
    await new Promise((r) => setImmediate(r));
  };
  return { reader, started, end };
}

test('the first thing asked is read at once', () => {
  const { reader, started } = slow();
  reader.ask('a');
  assert.deepEqual(started, ['a']);
});

test('while a read is under way nothing else starts; then only the newest asked is read', async () => {
  const { reader, started, end } = slow();
  reader.ask('a');
  reader.ask('b');
  reader.ask('c');
  reader.ask('d');
  assert.deepEqual(started, ['a'], 'one at a time');
  await end();
  assert.deepEqual(started, ['a', 'd'], 'b and c were overtaken');
  await end();
  assert.deepEqual(started, ['a', 'd'], 'nothing more was asked');
  reader.ask('e');
  assert.deepEqual(started, ['a', 'd', 'e']);
});

test('a read is told whether something newer was asked since', async () => {
  const seen = [];
  const ends = [];
  const reader = newest((t, superseded) => new Promise((done) => ends.push(() => (seen.push([t, superseded()]), done()))));
  reader.ask('a');
  reader.ask('b');
  ends.shift()();
  await new Promise((r) => setImmediate(r));
  ends.shift()();
  assert.deepEqual(seen, [
    ['a', true],
    ['b', false],
  ]);
});

test('after stop nothing more is read', async () => {
  const { reader, started, end } = slow();
  reader.ask('a');
  reader.ask('b');
  reader.stop();
  await end();
  reader.ask('c');
  assert.deepEqual(started, ['a']);
});

test('a view is read with as much again to either side, at a bucket a pixel', () => {
  assert.deepEqual(readRange({ from: 1000, to: 2000 }, 800, 1e6, true), { from: 0, to: 3000, buckets: 2400 });
  assert.deepEqual(readRange({ from: 5000, to: 6000 }, 800, 1e6, true), { from: 4000, to: 7000, buckets: 2400 });
  // at the ends of the capture there is less to read, and fewer buckets for it
  assert.deepEqual(readRange({ from: 0, to: 1000 }, 800, 1500, true), { from: 0, to: 1500, buckets: 1200 });
  // the whole capture in view: nothing beside it
  assert.deepEqual(readRange({ from: 0, to: 1000 }, 800, 1000, true), { from: 0, to: 1000, buckets: 800 });
});

test('never more buckets than the engine gives, and never an empty range', () => {
  assert.equal(readRange({ from: 1e6, to: 2e6 }, 4000, 1e9, true).buckets, MAX_BUCKETS);
  assert.deepEqual(readRange({ from: 10.4, to: 26.6 }, 800, 1000, false), { from: 10, to: 27, buckets: 840 });
  const r = readRange({ from: 2000, to: 2000 }, 800, 1000, true);
  assert.ok(r.to > r.from && r.to <= 1000 && r.buckets >= 1);
});

test('a live view that follows the newest data reads only itself', () => {
  assert.deepEqual(readRange({ from: 1000, to: 2000 }, 800, 1e6, false), { from: 1000, to: 2000, buckets: 800 });
});
