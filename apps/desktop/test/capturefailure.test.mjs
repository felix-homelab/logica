import test from 'node:test';
import assert from 'node:assert/strict';
import { captureFailure } from '../src/renderer/src/relevance.ts';

test('a capture that failed before its first data is said, with the reason as a sentence', () => {
  const e = (summary, extra = {}) => ({ event: 'command.executed', command: 'capture.start', entry: null, summary, ...extra });
  assert.equal(captureFailure(e('the capture c3 failed: The device delivered no data.')), 'The capture failed: The device delivered no data.');
  assert.equal(captureFailure(e('the capture c3 failed: the device driver stopped unexpectedly')), 'The capture failed: the device driver stopped unexpectedly.');
  // a capture that started, another command, or an entry in the history is not a failure
  assert.equal(captureFailure(e('started the capture Bench')), null);
  assert.equal(captureFailure(e('the capture c3 failed: x', { command: 'capture.stop' })), null);
  assert.equal(captureFailure(e('the capture c3 failed: x', { entry: 4 })), null);
  assert.equal(captureFailure({ event: 'capture.done', capture: 'c3' }), null);
});
