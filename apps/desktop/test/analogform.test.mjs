import test from 'node:test';
import assert from 'node:assert/strict';
import { addInputs, asBinary, binary, blank, formOf, problems, scalingOf, updateInput, withPreset } from '../src/renderer/src/analogform.ts';

const role = (key, optional = false) => ({ key, label: key.toUpperCase(), noun: `the ${key} line`, help: '', optional });
const pwm = { id: 'pwm', name: 'PWM level', help: '', roles: [role('signal')], settings: [], presets: [], decoders: ['pwm'], decoderSettings: [] };
const chip = {
  id: 'mcp3008',
  name: 'MCP3008 (10 bits, 8 inputs)',
  help: '',
  source: 'spi-adc',
  low: 0,
  high: 3.3,
  unit: 'V',
  settings: { bits: 10 },
  inputs: [
    { name: 'CH0', settings: { input: 0 } },
    { name: 'CH1', settings: { input: 1 } },
  ],
};
const adc = { id: 'spi-adc', name: 'SPI ADC', help: '', roles: [role('clock'), role('data'), role('select', true)], settings: [], presets: [chip], decoders: ['spi'], decoderSettings: ['mode'] };
const math = { id: 'math', name: 'Math', help: '', roles: [], settings: [], presets: [], decoders: [], decoderSettings: [] };

test('a form without a source says so and nothing else', () => {
  assert.deepEqual(problems(blank, undefined), ['Choose where the values come from.']);
});

test('every role that is not optional needs a channel, unless a decoder gives them', () => {
  const f = { ...blank, source: 'spi-adc', roles: { clock: 1 } };
  assert.deepEqual(problems(f, adc), ['Choose a channel for the data line.']);
  assert.deepEqual(problems({ ...f, roles: { clock: 1, data: 2 } }, adc), []);
  assert.deepEqual(problems({ ...f, roles: {}, decoder: 'd1' }, adc), []);
});

test('the scaling needs every number, and a range needs two different ends', () => {
  const f = { ...blank, source: 'pwm', roles: { signal: 1 } };
  assert.deepEqual(scalingOf(f), { kind: 'range', low: 0, high: 3.3, offset: 0 });
  assert.equal(scalingOf({ ...f, high: '' }), null);
  assert.equal(scalingOf({ ...f, offset: '-' }), null);
  assert.deepEqual(problems({ ...f, high: 'x' }, pwm), ['Fill in every number of the scaling.']);
  assert.match(problems({ ...f, low: '5', high: '5' }, pwm)[0], /are the same/);
  // a decimal comma, as many people write it
  assert.deepEqual(scalingOf({ ...f, kind: 'linear', gain: '0,5', offset: '1' }), { kind: 'linear', gain: 0.5, offset: 1 });
});

test('the row height is a whole number from 40 to 800', () => {
  const f = { ...blank, source: 'pwm', roles: { signal: 1 } };
  for (const height of ['39', '801', '100.5', '', 'tall']) assert.equal(problems({ ...f, height }, pwm).length, 1, height);
  for (const height of ['40', '800']) assert.deepEqual(problems({ ...f, height }, pwm), []);
});

test('one channel is one command, with the name and unit only when given', () => {
  const f = { ...blank, source: 'pwm', roles: { signal: 3 }, settings: { measure: 'duty' } };
  assert.deepEqual(addInputs('c1', f, pwm), [
    { capture: 'c1', source: 'pwm', roles: { signal: 3 }, settings: { measure: 'duty' }, scaling: { kind: 'range', low: 0, high: 3.3, offset: 0 }, style: 'step', height: 160 },
  ]);
  const named = addInputs('c1', { ...f, name: ' Fan ', unit: ' % ', decoder: 'd2' }, pwm)[0];
  assert.equal(named.name, 'Fan');
  assert.equal(named.unit, '%');
  assert.equal(named.decoder, 'd2');
});

test('a chip fills settings, scaling and unit, and all its inputs become one channel each', () => {
  const f = withPreset({ ...blank, source: 'spi-adc', roles: { clock: 1, data: 2 } }, chip);
  assert.deepEqual(f.settings, { bits: 10, input: 0 });
  assert.equal(f.unit, 'V');
  const all = addInputs('c1', f, adc);
  assert.deepEqual(all.map((a) => a.name), ['MCP3008 CH0', 'MCP3008 CH1']);
  assert.deepEqual(all.map((a) => a.settings), [{ bits: 10, input: 0 }, { bits: 10, input: 1 }]);
  // one input only: one channel, named after the chip
  const one = addInputs('c1', { ...f, input: '1', settings: { bits: 10, input: 1 } }, adc);
  assert.equal(one.length, 1);
  assert.equal(one[0].name, 'MCP3008');
  assert.deepEqual(one[0].settings, { bits: 10, input: 1 });
  // taking the chip away again keeps what it filled in
  assert.equal(withPreset(f, undefined).preset, '');
});

test('a math channel needs A and B with at least one channel, and sends the formula', () => {
  const f = { ...blank, source: 'math', kind: 'linear' };
  assert.match(problems(f, math)[0], /Choose A and B/);
  assert.equal(binary({ ...f, mathA: '#', numA: '2', mathB: '#', numB: '3' }), null);
  assert.equal(binary({ ...f, mathA: 'analog-1', mathB: '#', numB: '' }), null);
  const done = { ...f, mathA: 'analog-1', op: 'mul', mathB: '#', numB: '2' };
  assert.deepEqual(problems(done, math), []);
  assert.deepEqual(addInputs('c1', done, math)[0].expression, { mul: [{ channel: 'analog-1' }, { constant: 2 }] });
});

test('a formula the builder can show comes back as A, operation and B; any other is kept as it is', () => {
  const simple = { sub: [{ channel: 'analog-3' }, { constant: 1.5 }] };
  assert.deepEqual(asBinary(simple), { mathA: 'analog-3', numA: '1', op: 'sub', mathB: '#', numB: '1.5' });
  const nested = { add: [{ channel: 'analog-1' }, { mul: [{ channel: 'analog-2' }, { constant: 2 }] }] };
  assert.equal(asBinary(nested), null);
  const config = { source: 'math', name: 'Sum', roles: {}, scaling: { kind: 'linear', gain: 1 }, expression: nested };
  const f = formOf(config);
  assert.deepEqual(f.expression, nested);
  assert.deepEqual(problems(f, math), []);
  assert.deepEqual(updateInput('c1', 'analog-9', f, math).expression, nested);
  assert.equal(formOf({ ...config, expression: simple }).expression, null);
});

test('changing a channel replaces its settings and keeps what it reads from', () => {
  const config = { source: 'pwm', name: 'Fan', unit: '%', roles: { signal: 2 }, settings: { measure: 'duty' }, scaling: { kind: 'range', low: 0, high: 100, offset: 0 }, style: 'line', height: 200 };
  const f = formOf(config);
  assert.deepEqual(updateInput('c1', 'analog-1', { ...f, high: '50' }, pwm), {
    capture: 'c1',
    analog: 'analog-1',
    source: 'pwm',
    roles: { signal: 2 },
    settings: { measure: 'duty' },
    replaceSettings: true,
    scaling: { kind: 'range', low: 0, high: 50, offset: 0 },
    style: 'line',
    height: 200,
    name: 'Fan',
    unit: '%',
  });
});
