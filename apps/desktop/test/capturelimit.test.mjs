import test from 'node:test';
import assert from 'node:assert/strict';
import { captureLimit, sessionNeeds } from '../src/renderer/src/relevance.ts';

test('a capture limit is said with the engine\'s sentence, at the warning and at the end', () => {
  const e = (stage, message) => ({ event: 'capture.limit', capture: 'c1', resource: 'disk', stage, amount: 1, threshold: 2, message });
  const warn = 'The disk with the working folder has 9.5 GB free; at this rate the capture ends in about 3 min. Stop it or free space.';
  assert.equal(captureLimit(e('warning', warn)), warn);
  const end = 'The capture was ended after 2 min because the disk with the working folder had 4.9 GB free. Everything until then is kept and can be saved.';
  assert.equal(captureLimit(e('ended', `${end} `)), end);
  // other events, and one without a sentence, say nothing
  assert.equal(captureLimit({ event: 'capture.done', capture: 'c1', message: 'x' }), null);
  assert.equal(captureLimit({ event: 'capture.limit', stage: 'ended' }), null);
  // the summary is fetched again: the capture's notes and its limit changed
  assert.equal(sessionNeeds({ event: 'capture.limit' }), true);
});
