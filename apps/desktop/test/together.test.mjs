import test from 'node:test';
import assert from 'node:assert/strict';
import { alignInput, alongPlan, sharedDefault, togetherProblems } from '../src/renderer/src/together.ts';

const caps = (extra = {}) => ({
  channels: [0, 1, 2, 10],
  channelNames: ['TX', 'CH1', 'CH2', 'SYNC'],
  ratesHz: [1e6, 4e6],
  limits: [],
  modes: ['stream'],
  ...extra,
});
const plan = (extra = {}) => ({ channels: [0, 1, 10], rateHz: 4e6, mode: 'stream', thresholdVolts: null, trigger: null, title: 'Capture', ...extra });
const rate = (r) => `${r / 1e6} MS/s`;
const length = { untilStopped: false, seconds: 0.5 };
const second = (extra = {}) => ({ id: 'b', model: 'Second', caps: caps(), plan: plan({ rateHz: 1e6 }), ...extra });

test('an analyser that comes along keeps its channels and takes the rate; it has no trigger of its own', () => {
  const own = plan({ channels: [2], rateHz: 1e6, thresholdVolts: 1.2, trigger: { levels: [] }, title: 'Old' });
  assert.deepEqual(alongPlan(plan({ title: 'Both' }), own), { ...own, rateHz: 4e6, trigger: null, title: 'Both' });
});

test('the shared signal is looked for on a channel named SYNC, else on the first one', () => {
  assert.equal(sharedDefault(caps(), [0, 1, 10]), 10);
  assert.equal(sharedDefault(caps(), [1, 2]), 1);
  assert.equal(sharedDefault(caps(), []), null);
});

test('nothing stands in the way of two analysers that fit', () => {
  assert.deepEqual(togetherProblems({ id: 'a', plan: plan() }, [second()], length, null, rate), []);
  assert.deepEqual(togetherProblems({ id: 'a', plan: plan() }, [second()], length, { a: 10, b: 10 }, rate), []);
});

test('the other analyser must offer the rate and have channels, and is named in what is wrong', () => {
  const slow = second({ caps: caps({ ratesHz: [1e6] }) });
  const p = togetherProblems({ id: 'a', plan: plan() }, [slow], length, null, rate);
  assert.equal(p.length, 1);
  assert.match(p[0], /^Second: 4 MS\/s is not a rate this device offers/);
  const none = second({ plan: plan({ channels: [] }) });
  assert.deepEqual(togetherProblems({ id: 'a', plan: plan() }, [none], length, null, rate), ['Second: Choose at least one channel.']);
});

test('a Buffer analyser cannot come along until stopped', () => {
  const buffer = second({ caps: caps({ modes: ['buffer'] }), plan: plan({ mode: 'buffer' }) });
  const p = togetherProblems({ id: 'a', plan: plan() }, [buffer], { untilStopped: true, seconds: 0.1 }, null, rate);
  assert.deepEqual(p, ['Second captures in Buffer mode and cannot run until it is stopped; choose a duration.']);
});

test('the shared signal needs a captured channel on every analyser', () => {
  const main = { id: 'a', plan: plan({ channels: [0, 1] }) };
  assert.deepEqual(togetherProblems(main, [second()], length, { a: 10, b: null }, rate), [
    'this analyser does not capture channel 10, where the shared signal is; switch the channel on or choose another.',
    'Choose the channel of Second the shared signal is on.',
  ]);
});

test('a capture too short to be lined up by a shared signal is refused, with the reason', () => {
  const short = { untilStopped: false, seconds: 0.1 };
  const main = { id: 'a', plan: plan() };
  const p = togetherProblems(main, [second()], short, { a: 10, b: 10 }, rate);
  assert.equal(p.length, 1);
  assert.match(p[0], /^Lining up by a shared signal needs a capture of at least 250 ms/);
  // lined up at their starts, or until stopped, any length will do
  assert.deepEqual(togetherProblems(main, [second()], short, null, rate), []);
  assert.deepEqual(togetherProblems(main, [second()], { untilStopped: true, seconds: 0.1 }, { a: 10, b: 10 }, rate), []);
});

test('align has a channel for every analyser, or is left out', () => {
  assert.deepEqual(alignInput(['a', 'b'], { a: 10, b: 3 }), { a: 10, b: 3 });
  assert.equal(alignInput(['a', 'b'], null), undefined);
  assert.equal(alignInput(['a'], { a: 10 }), undefined);
  assert.equal(alignInput(['a', 'b'], { a: 10 }), undefined);
});
