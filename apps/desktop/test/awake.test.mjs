// The computer is kept awake while a capture is under way, and only then.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { keepAwake } from '../src/main/awake.ts';

function fake() {
  const calls = [];
  const told = [];
  let next = 0;
  const awake = keepAwake(
    { start: (type) => (calls.push(['start', type]), next++), stop: (id) => (calls.push(['stop', id]), true) },
    (on) => told.push(on),
  );
  return { awake, calls, told };
}

test('one blocker while a capture is under way, whatever is said how often', () => {
  const { awake, calls, told } = fake();
  awake.set(false); // an engine that ends without a capture releases nothing
  assert.deepEqual(calls, []);
  awake.set(true);
  awake.set(true);
  assert.equal(awake.on(), true);
  awake.set(false);
  awake.set(false);
  assert.equal(awake.on(), false);
  // the screen may turn off; the first id is 0, which is a blocker too
  assert.deepEqual(calls, [['start', 'prevent-app-suspension'], ['stop', 0]]);
  assert.deepEqual(told, [true, false]);
});

test('the next capture takes a new blocker and releases that one', () => {
  const { awake, calls } = fake();
  for (const on of [true, false, true, false]) awake.set(on);
  assert.deepEqual(calls.slice(2), [['start', 'prevent-app-suspension'], ['stop', 1]]);
});
