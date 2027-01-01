import test from 'node:test';
import assert from 'node:assert/strict';
import { captureFailure } from '../src/renderer/src/relevance.ts';

test('a failed capture is said once, in the words of the engine', () => {
  const done = (failure, samples = 1000) => ({ event: 'capture.done', capture: 'c3', samples, stopped: true, failure });
  const unplugged = 'The analyser was unplugged. What was captured until then is kept. Detail: the stream failed after 5 bytes.';
  assert.equal(captureFailure(done(unplugged)), `The capture failed: ${unplugged}`);
  // nothing captured: nothing is said to be kept, and it is still said
  assert.equal(captureFailure(done('The device delivered no data.', 0)), 'The capture failed: The device delivered no data.');
  assert.equal(captureFailure(done('no end')), 'The capture failed: no end.');
});

test('what is not a failure says nothing, and the activity does not say it a second time', () => {
  assert.equal(captureFailure({ event: 'capture.done', capture: 'c3' }), null);
  assert.equal(captureFailure({ event: 'capture.done', capture: 'c3', samples: 5, stopped: true }), null);
  assert.equal(captureFailure({ event: 'command.executed', command: 'capture.start', entry: null, summary: 'the capture c3 failed: x' }), null);
});
