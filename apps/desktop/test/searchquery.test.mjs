import test from 'node:test';
import assert from 'node:assert/strict';
import { buildQuery, parseDuration, parseValue, stepHit } from '../src/renderer/src/searchquery.ts';

const close = (a, b) => assert.ok(Math.abs(a - b) <= Math.abs(b) * 1e-12, `${a} is not ${b}`);
const form = (over) => ({ kind: 'edge', decoder: null, text: '', problemsOnly: false, channel: 1, direction: 'rising', level: 'high', longer: '', shorter: '', analog: null, find: 'crosses', value: '', value2: '', ...over });

test('a time is read with its unit, with or without a space', () => {
  close(parseDuration('80 ns'), 80e-9);
  close(parseDuration('1.5ms'), 1.5e-3);
  close(parseDuration('2 µs'), 2e-6);
  close(parseDuration('2 us'), 2e-6);
  close(parseDuration(' 0.25 S '), 0.25);
  // a decimal comma, as many people write it
  close(parseDuration('1,5 ms'), 1.5e-3);
});

test('an empty time means no limit', () => {
  assert.equal(parseDuration(''), null);
  assert.equal(parseDuration('   '), null);
});

test('a time without a unit, with a wrong unit or without a number says what is wrong', () => {
  assert.match(parseDuration('5').problem, /has no unit/);
  assert.match(parseDuration('5 min').problem, /"min" is not a unit of time/);
  assert.match(parseDuration('fast').problem, /is not a time/);
  assert.match(parseDuration('-3 ms').problem, /is not a time/);
});

test('decoded content is searched in a decoder, with text and problems only when asked', () => {
  assert.deepEqual(buildQuery(form({ kind: 'decoded', decoder: 'd1' })), { query: { decoded: { decoder: 'd1', hasProblem: false } } });
  assert.deepEqual(buildQuery(form({ kind: 'decoded', decoder: 'd1', text: ' 4F ', problemsOnly: true })), {
    query: { decoded: { decoder: 'd1', hasProblem: true, text: '4F' } },
  });
  assert.match(buildQuery(form({ kind: 'decoded' })).problem, /no decoder/);
});

test('edges and pulses need a channel', () => {
  assert.deepEqual(buildQuery(form({ direction: 'any' })), { query: { edge: { channel: 1, direction: 'any' } } });
  assert.match(buildQuery(form({ channel: null })).problem, /Choose the channel/);
  assert.match(buildQuery(form({ kind: 'pulse', channel: null })).problem, /Choose the channel/);
});

test('a pulse search carries only the limits that were given', () => {
  assert.deepEqual(buildQuery(form({ kind: 'pulse', level: 'low' })), { query: { pulse: { channel: 1, level: 'low' } } });
  const q = buildQuery(form({ kind: 'pulse', longer: '1 ms', shorter: '2 ms' })).query.pulse;
  close(q.longerThan, 1e-3);
  close(q.shorterThan, 2e-3);
});

test('a pulse search with unreadable or contradicting limits is not run', () => {
  assert.match(buildQuery(form({ kind: 'pulse', longer: '5' })).problem, /has no unit/);
  assert.match(buildQuery(form({ kind: 'pulse', shorter: 'x' })).problem, /is not a time/);
  assert.match(buildQuery(form({ kind: 'pulse', longer: '2 ms', shorter: '1 ms' })).problem, /both longer/);
  assert.match(buildQuery(form({ kind: 'pulse', longer: '1 ms', shorter: '1 ms' })).problem, /both longer/);
});

test('stepping through hits wraps at both ends', () => {
  assert.equal(stepHit(0, 1, 3), 1);
  assert.equal(stepHit(2, 1, 3), 0);
  assert.equal(stepHit(0, -1, 3), 2);
  assert.equal(stepHit(0, 1, 0), 0);
});

const analog = (over) => form({ kind: 'analog', analog: 'analog-1', ...over });

test('a value is read with a point or a comma, and may be negative', () => {
  assert.equal(parseValue('1.5'), 1.5);
  assert.equal(parseValue(' 1,5 '), 1.5);
  assert.equal(parseValue('-0.2'), -0.2);
  assert.equal(parseValue(''), null);
  assert.equal(parseValue('high'), null);
});

test('analog values: a crossing has a level and a direction', () => {
  assert.deepEqual(buildQuery(analog({ value: '1.65', direction: 'falling' })), { query: { analog: { analog: 'analog-1', crosses: 1.65, direction: 'falling' } } });
});

test('analog values: stretches above, below or between, optionally only long ones', () => {
  assert.deepEqual(buildQuery(analog({ find: 'above', value: '3' })), { query: { analog: { analog: 'analog-1', above: 3 } } });
  const below = buildQuery(analog({ find: 'below', value: '0,5', longer: '2 ms' })).query.analog;
  assert.equal(below.below, 0.5);
  close(below.longerThan, 2e-3);
  assert.deepEqual(buildQuery(analog({ find: 'between', value: '1', value2: '2' })), { query: { analog: { analog: 'analog-1', above: 1, below: 2 } } });
});

test('analog values: what is missing or wrong is said and nothing is searched', () => {
  assert.match(buildQuery(analog({ analog: null, value: '1' })).problem, /no virtual analog channel/);
  assert.match(buildQuery(analog({})).problem, /Fill in the value/);
  assert.match(buildQuery(analog({ value: 'abc' })).problem, /"abc" is not a number/);
  assert.match(buildQuery(analog({ find: 'between', value: '1' })).problem, /Fill in the upper value/);
  assert.match(buildQuery(analog({ find: 'between', value: '2', value2: '1' })).problem, /must be the lower one/);
  assert.match(buildQuery(analog({ find: 'between', value: '2', value2: '2' })).problem, /must be the lower one/);
  assert.match(buildQuery(analog({ find: 'above', value: '1', longer: '5' })).problem, /has no unit/);
});
