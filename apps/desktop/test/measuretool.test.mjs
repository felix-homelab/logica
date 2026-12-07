// The measuring tool: where the pointer snaps to, and what its two clicks set.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { SNAP_EDGES, edgesWithin, place, reach, snapTo } from '../src/renderer/src/measuretool.ts';

const view = { from: 0, to: 1000 };
const WIDTH = 1000; // one sample a pixel
const COUNT = 1000;

test('the reach is 12 pixels to either side, and stays inside the capture', () => {
  assert.deepEqual(reach(500, view, WIDTH, COUNT), { from: 488, to: 513 });
  assert.deepEqual(reach(3, view, WIDTH, COUNT), { from: 0, to: 16 });
  assert.deepEqual(reach(995, view, WIDTH, COUNT), { from: 983, to: 1000 });
  // zoomed out a thousand times, a pixel is a thousand samples
  assert.deepEqual(reach(500_000, { from: 0, to: 1e6 }, WIDTH, 1e6), { from: 488_000, to: 512_001 });
});

test('buckets count every edge of each bucket the stretch touches', () => {
  const counts = [1, 0, 5, 2];
  assert.equal(edgesWithin(counts, 100, 10, 100, 140), 8);
  assert.equal(edgesWithin(counts, 100, 10, 110, 120), 0);
  assert.equal(edgesWithin(counts, 100, 10, 119, 121), 5, 'a bucket touched by one sample counts whole');
  assert.equal(edgesWithin(counts, 100, 10, 0, 105), 1, 'before the data there is nothing');
  assert.equal(edgesWithin(counts, 100, 10, 135, 900), 2);
  assert.equal(edgesWithin(counts, 100, 10, 120, 120), 0, 'an empty stretch');
  assert.equal(edgesWithin(counts, 100, 0, 100, 140), 0);
});

test('with the edges drawn one by one, the pointer snaps to the nearest within reach', () => {
  const drawn = { from: 0, to: 1000, bucket: 1, edges: [100, 300, 320, 900] };
  assert.deepEqual(snapTo(309, 0, drawn, null, view, WIDTH, COUNT), { sample: 300, snapped: true });
  assert.deepEqual(snapTo(311, 0, drawn, null, view, WIDTH, COUNT), { sample: 320, snapped: true });
  assert.deepEqual(snapTo(111.6, 0, drawn, null, view, WIDTH, COUNT), { sample: 100, snapped: true });
  assert.deepEqual(snapTo(113, 0, drawn, null, view, WIDTH, COUNT), { sample: 113, snapped: false }, 'further than 12 pixels');
  assert.deepEqual(snapTo(900.2, 0, drawn, null, view, WIDTH, COUNT), { sample: 900, snapped: true }, 'right on an edge');
  assert.deepEqual(snapTo(500.4, 0, { ...drawn, edges: [] }, null, view, WIDTH, COUNT), { sample: 500, snapped: false });
});

test('nothing drawn yet, or a row without edges, leaves the pointer where it is', () => {
  assert.deepEqual(snapTo(41.7, 0, null, null, view, WIDTH, COUNT), { sample: 42, snapped: false });
  assert.deepEqual(snapTo(-5, 0, null, null, view, WIDTH, COUNT), { sample: 0, snapped: false });
  assert.deepEqual(snapTo(5000, 0, null, null, view, WIDTH, COUNT), { sample: 1000, snapped: false });
});

test('with buckets, the edges near the pointer are read from the engine, further than the reach', () => {
  const wide = { from: 0, to: 1e6 };
  const drawn = { from: 0, to: 1e6, bucket: 1000, counts: Array.from({ length: 1000 }, (_, i) => (i === 500 ? 3 : 0)) };
  // quiet under the pointer: nothing to read
  assert.deepEqual(snapTo(100_000, 0, drawn, null, wide, WIDTH, 1e6), { sample: 100_000, snapped: false });
  // three edges within reach: read 48 pixels to either side
  assert.deepEqual(snapTo(495_000, 0, drawn, null, wide, WIDTH, 1e6), { needs: { from: 447_000, to: 543_001 } });
  // once read, they answer, also for a pointer that moved a little
  const fetched = { channel: 0, from: 447_000, to: 543_001, edges: [500_100, 500_200, 500_900] };
  assert.deepEqual(snapTo(495_000, 0, drawn, fetched, wide, WIDTH, 1e6), { sample: 500_100, snapped: true });
  assert.deepEqual(snapTo(505_000, 0, drawn, fetched, wide, WIDTH, 1e6), { sample: 500_900, snapped: true });
  // another channel's edges are not this one's
  assert.deepEqual(snapTo(495_000, 1, drawn, fetched, wide, WIDTH, 1e6), { needs: { from: 447_000, to: 543_001 } });
  // nor do they reach as far as this pointer
  assert.ok('needs' in snapTo(540_000, 0, { ...drawn, counts: drawn.counts.map((c, i) => (i === 545 ? 1 : c)) }, fetched, wide, WIDTH, 1e6));
});

test('too many edges within reach to point at one: the pointer stays, and nothing is read', () => {
  const wide = { from: 0, to: 1e6 };
  const busy = { from: 0, to: 1e6, bucket: 1000, counts: Array.from({ length: 1000 }, () => 500) };
  assert.deepEqual(snapTo(495_000.3, 0, busy, null, wide, WIDTH, 1e6), { sample: 495_000, snapped: false });
  // few within reach but many a little further: only the reach is read
  const edge = { from: 0, to: 1e6, bucket: 1000, counts: Array.from({ length: 1000 }, (_, i) => (i === 500 ? 2 : i > 520 ? SNAP_EDGES : 0)) };
  assert.deepEqual(snapTo(495_000, 0, edge, null, wide, WIDTH, 1e6), { needs: { from: 483_000, to: 507_001 } });
});

test('the first click places A alone, the second B and the stretch between them', () => {
  assert.deepEqual(place(null, 250), { cursorA: 250, cursorB: null, selection: null });
  assert.deepEqual(place(250, 750), { cursorA: 250, cursorB: 750, selection: [250, 750] });
  assert.deepEqual(place(750, 250), { cursorA: 750, cursorB: 250, selection: [250, 750] }, 'backwards: the stretch is the same');
  assert.deepEqual(place(250, 250), { cursorA: 250, cursorB: 250, selection: null }, 'nothing between them');
});
