import test from 'node:test';
import assert from 'node:assert/strict';
import { channelList, decoderFor, fresh, headline, percent, rolesText, sureness } from '../src/renderer/src/detections.ts';

const det = (protocolId, roles, confidence = 0.9) => ({ protocolId, roles, settings: {}, confidence, channels: Object.values(roles).filter((c) => typeof c === 'number') });
const bus = (extra = {}) => ({ bus: { channels: [0, 1], reason: '' }, chosen: [], alternatives: [], rejections: [], unexplained: [], ...extra });
const dec = (id, protocol, roles) => ({ id, config: { protocol, roles } });

test('a find has a decoder when one reads the same protocol on the same channels', () => {
  const decoders = [dec('d1', 'i2c', { scl: 0, sda: 1 }), dec('d2', 'uart', { rx: 3, tx: null })];
  assert.equal(decoderFor(decoders, det('i2c', { sda: 1, scl: 0 }))?.id, 'd1');
  // a role without a channel does not tell them apart
  assert.equal(decoderFor(decoders, det('uart', { rx: 3 }))?.id, 'd2');
  assert.equal(decoderFor(decoders, det('i2c', { scl: 1, sda: 0 })), undefined);
  assert.equal(decoderFor(decoders, det('spi', { scl: 0, sda: 1 })), undefined);
});

test('the finds without a decoder are the best ones only', () => {
  const buses = [bus({ chosen: [det('i2c', { scl: 0, sda: 1 }), det('uart', { rx: 3 })], alternatives: [det('spi', { clk: 0 })] })];
  assert.deepEqual(fresh(buses, [dec('d1', 'i2c', { scl: 0, sda: 1 })]).map((d) => d.protocolId), ['uart']);
  assert.deepEqual(fresh(buses, []).map((d) => d.protocolId), ['i2c', 'uart']);
});

test('how sure a find is reads as a number and as a word', () => {
  assert.equal(percent(0.917), '92 %');
  assert.equal(percent(1.4), '100 %');
  assert.deepEqual([0.95, 0.85, 0.7, 0.4, 0.1].map(sureness), ['Very likely', 'Very likely', 'Likely', 'Possible', 'Unlikely']);
});

test('roles read in the order of the protocol, with its labels', () => {
  const specs = [{ key: 'scl', label: 'SCL' }, { key: 'sda', label: 'SDA' }];
  assert.equal(rolesText({ sda: 4, scl: 5 }, specs), 'SCL on CH5, SDA on CH4');
  // without the protocol: by channel, the key in capitals; a role without a channel is left out
  assert.equal(rolesText({ tx: 3, rx: 2, cts: null }), 'RX on CH2, TX on CH3');
});

test('channels read as a list', () => {
  assert.equal(channelList([4]), 'CH4');
  assert.equal(channelList([5, 1]), 'CH1 and CH5');
  assert.equal(channelList([2, 6, 3]), 'CH2, CH3 and CH6');
});

test('a look is summed up in one line, with the reason when nothing was found', () => {
  const found = [bus({ chosen: [det('i2c', { scl: 0, sda: 1 })] }), bus({ chosen: [det('uart', { rx: 3 })] })];
  assert.equal(headline(found, 6), '2 protocols found, on 3 of 6 channels.');
  assert.equal(headline([bus({ chosen: [det('uart', { rx: 3 })] })], 1), '1 protocol found, on 1 of 1 channel.');
  assert.equal(headline([bus({ rejections: [{ protocolId: 'uart', because: 'The pulses have no common width.' }] })], 2), 'No protocol was recognised on 2 channels: The pulses have no common width.');
  assert.equal(headline([bus({ unexplained: [0, 1] })], 2), 'No protocol was recognised on 2 channels: nothing changes on them.');
  assert.equal(headline([], 0), 'No protocol was recognised on 0 channels.');
});
