import test from 'node:test';
import assert from 'node:assert/strict';
import { DEFAULT_KEEP, keepInput, keepText } from '../src/renderer/src/ring.ts';

test('a capture until stopped that keeps its newest part asks the engine for a ring', () => {
  assert.deepEqual(keepInput('stream', true, { on: true, seconds: 30 }), { keep: { seconds: 30 } });
  // off, never chosen, not until stopped, a Buffer capture or no seconds: a whole capture
  assert.deepEqual(keepInput('stream', true, DEFAULT_KEEP), {});
  assert.deepEqual(keepInput('stream', true, undefined), {});
  assert.deepEqual(keepInput('stream', false, { on: true, seconds: 30 }), {});
  assert.deepEqual(keepInput('buffer', true, { on: true, seconds: 30 }), {});
  assert.deepEqual(keepInput('stream', true, { on: true, seconds: 0 }), {});
  assert.deepEqual(keepInput('stream', true, { on: true, seconds: Number.NaN }), {});
  assert.match(keepText(60), /newest 60 s .* count from the start\.$/);
});
