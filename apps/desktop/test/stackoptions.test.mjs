// When a decoder's stacked options are asked for again, and which of them are offered unasked.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { stacksKey, suggested } from '../src/renderer/src/stackoptions.ts';

const dec = (id, extra = {}, config = {}) => ({ id, frames: 80, packets: 4, ...extra, config: { protocol: 'i2c', roles: { scl: 1, sda: 2 }, settings: {}, ...config } });
const option = (protocol, found, decoder = null) => ({ protocol, name: protocol, found, because: '', settings: {}, decoder });

test('the engine is asked again when what a decoder decoded, its settings or its readers change', () => {
  const i2c = dec('i2c-1');
  const key = stacksKey(i2c, [i2c]);
  assert.equal(stacksKey(dec('i2c-1'), [dec('i2c-1')]), key);
  // a name or how its data is written changes nothing that was decoded
  assert.equal(stacksKey(dec('i2c-1', {}, { name: 'Bus', dataFormat: 'hex' }), [i2c]), key);
  assert.notEqual(stacksKey(dec('i2c-1', { frames: 81 }), [i2c]), key);
  assert.notEqual(stacksKey(dec('i2c-1', { packets: 5 }), [i2c]), key);
  assert.notEqual(stacksKey(dec('i2c-1', {}, { settings: { addressBits: 10 } }), [i2c]), key);
  assert.notEqual(stacksKey(dec('i2c-1', {}, { roles: { scl: 2, sda: 1 } }), [i2c]), key);
  // a decoder that reads it is named in the answer
  const eeprom = dec('ee-1', {}, { protocol: 'i2c-eeprom', roles: {}, input: 'i2c-1' });
  assert.notEqual(stacksKey(i2c, [i2c, eeprom]), key);
  // one that reads another decoder is not
  assert.equal(stacksKey(i2c, [i2c, dec('ee-2', {}, { protocol: 'i2c-eeprom', input: 'i2c-9' })]), key);
});

test('only what was found and is not there yet is offered without being asked', () => {
  const all = [option('a', true), option('b', false), option('c', true, 'c-1')];
  assert.deepEqual(
    suggested(all).map((o) => o.protocol),
    ['a'],
  );
  assert.deepEqual(suggested(undefined), []);
});
