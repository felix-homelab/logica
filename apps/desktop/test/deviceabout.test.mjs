// "About this analyser": what a device reports about itself, as rows.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { abilityFacts, aboutText, firmwareBadge, identityFacts, incapable, isPlaceholderSerial, ownFirmware, wentOffText } from '../src/renderer/src/deviceabout.ts';

const rate = (sps) => `${sps / 1e6} MS/s`;
const dla = { id: 'usb/2-1.4', driver: 'fnirsi-dla', model: 'FNIRSI DLA-32 Plus', serial: '0123456789', firmware: '1.3.32', port: '2-1.4', linkSpeed: 'SuperSpeed', channels: 32 };
const dlaCaps = {
  channels: Array.from({ length: 32 }, (_, i) => i),
  channelNames: [],
  ratesHz: [1e6, 250e6, 1e9],
  limits: [
    { maxChannels: 1, maxRateHz: 1e9, modes: ['buffer'], maxSamples: 2 ** 32 },
    { maxChannels: 32, maxRateHz: 250e6, modes: ['buffer'], maxSamples: 2 ** 27 },
    { maxChannels: 32, maxRateHz: 50e6, modes: ['stream'], maxSamples: null },
  ],
  maxSamples: 2 ** 40,
  modes: ['buffer', 'stream'],
  threshold: [-5, 5, 0.1],
  triggerLevels: 16,
  outputs: 4,
};
const value = (facts, label) => facts.find((f) => f.label === label)?.value;
const note = (facts, label) => facts.find((f) => f.label === label)?.note;

test('the identity says firmware, serial, connection and port, and what a placeholder serial means', () => {
  const facts = identityFacts(dla);
  assert.equal(value(facts, 'Firmware'), '1.3.32');
  assert.equal(value(facts, 'Connection'), 'SuperSpeed');
  assert.equal(value(facts, 'USB port'), '2-1.4');
  assert.equal(value(facts, 'Driver'), 'FNIRSI DLA (USB)');
  assert.match(note(facts, 'Serial number'), /placeholder/);
  assert.equal(isPlaceholderSerial('0123456789'), true);
  assert.equal(isPlaceholderSerial('0000'), true);
  assert.equal(isPlaceholderSerial('1337'), true);
  assert.equal(isPlaceholderSerial('0123456789ABCDEF'), false);
  assert.equal(isPlaceholderSerial('A1B2C3'), false);
  assert.equal(isPlaceholderSerial('4711'), false);
  assert.equal(isPlaceholderSerial('5025903542'), false);
  assert.equal(isPlaceholderSerial('0011906183'), false);
});

test('what a device does not report is said, not left out or guessed', () => {
  const facts = identityFacts({ id: 'x', driver: 'other', model: 'Thing', channels: 8 });
  assert.equal(value(facts, 'Firmware'), 'Not reported');
  assert.equal(value(facts, 'Serial number'), 'Not reported');
  assert.equal(value(facts, 'Connection'), undefined);
  assert.equal(value(facts, 'USB port'), undefined);
  assert.equal(value(facts, 'Driver'), 'other');
});

test('the abilities give the ranges the driver reported', () => {
  const facts = abilityFacts(dla, dlaCaps, rate);
  assert.equal(value(facts, 'Channels'), '32');
  assert.equal(value(facts, 'Sample rate'), '1 MS/s to 1000 MS/s');
  assert.match(note(facts, 'Sample rate'), /depends/);
  assert.equal(value(facts, 'Modes'), 'Buffer, Stream');
  assert.equal(value(facts, 'Memory'), '134,217,728 to 4,294,967,296 samples per channel');
  assert.match(note(facts, 'Memory'), /share/);
  assert.equal(value(facts, 'Longest stream'), '1,099,511,627,776 samples per channel');
  assert.equal(value(facts, 'Threshold'), '−5 V to +5 V');
  assert.equal(value(facts, 'Trigger'), 'Hardware, up to 16 levels');
  assert.equal(value(facts, 'Outputs'), '4 PWM outputs');
});

test('a simple analyser says what it lacks', () => {
  const caps = { channels: [0, 1], channelNames: [], ratesHz: [1e6], limits: [], modes: ['stream'] };
  const facts = abilityFacts({ ...dla, channels: 2 }, caps, rate);
  assert.equal(value(facts, 'Sample rate'), '1 MS/s');
  assert.equal(value(facts, 'Threshold'), 'Fixed');
  assert.equal(value(facts, 'Trigger'), 'None');
  assert.equal(value(facts, 'Outputs'), 'None');
  assert.equal(value(facts, 'Memory'), undefined);
  assert.equal(value(facts, 'Longest capture'), undefined);
});

test('the text to copy has one line per row', () => {
  const text = aboutText(dla, dlaCaps, rate);
  assert.match(text, /^Model: FNIRSI DLA-32 Plus\nFirmware: 1\.3\.32\n/);
  assert.match(text, /\nOutputs: 4 PWM outputs$/);
});

test('a DLA on Logica\'s firmware is told from one on the stock firmware by the firmware it reports', () => {
  assert.deepEqual(ownFirmware({ driver: 'fnirsi-dla', firmware: 'Logica 0.1.0' }), { version: '0.1.0' });
  assert.deepEqual(ownFirmware({ driver: 'fnirsi-dla', firmware: 'Logica 12.3.45' }), { version: '12.3.45' });
  assert.equal(ownFirmware(dla), null, 'the vendor\'s number');
  assert.equal(ownFirmware({ driver: 'fnirsi-dla', firmware: null }), null, 'waits in a bootloader: no firmware');
  assert.equal(ownFirmware({ driver: 'fnirsi-dla' }), null);
  assert.equal(ownFirmware({ driver: 'vla', firmware: 'Logica 0.1.0' }), null, 'only the DLA has firmware of ours');
  assert.equal(ownFirmware({ driver: 'fnirsi-dla', firmware: 'Logica 0.1' }), null, 'not the shape the driver writes');
  assert.equal(ownFirmware({ driver: 'fnirsi-dla', firmware: 'Logicalx 0.1.0' }), null);
});

test('an analyser that cannot capture waits for firmware in its bootloader, or needs a design or another port under ours', () => {
  const why = 'It cannot capture.';
  assert.equal(incapable({ driver: 'fnirsi-dla', firmware: null, waiting: why }), 'firmware', 'the bootloader has no firmware');
  assert.equal(incapable({ driver: 'fnirsi-dla', firmware: '1.3', waiting: why }), 'firmware', 'the vendor firmware');
  assert.equal(incapable({ driver: 'fnirsi-dla', firmware: 'Logica 0.2.0', waiting: why, needsFirmware: true }), 'design', 'ours: its design is missing');
  assert.equal(incapable({ driver: 'fnirsi-dla', firmware: 'Logica 0.2.0', waiting: why, needsFirmware: false }), 'other', 'ours on USB 2: no update helps');
  assert.equal(incapable({ driver: 'fnirsi-dla', firmware: 'Logica 0.2.0', waiting: null }), null, 'it captures');
  assert.equal(incapable({ driver: 'fnirsi-dla', firmware: null }), null);
});

test('the badge names the firmware and says what it means; the stock firmware has none', () => {
  const badge = firmwareBadge({ driver: 'fnirsi-dla', firmware: 'Logica 0.1.0' });
  assert.equal(badge.text, 'Logica 0.1.0');
  assert.match(badge.meaning, /Logica's own firmware 0\.1\.0, not FNIRSI's/);
  assert.equal(firmwareBadge(dla), null);
});

test('the firmware row says whose firmware it is', () => {
  const ours = identityFacts({ ...dla, firmware: 'Logica 0.1.0' });
  assert.equal(value(ours, 'Firmware'), 'Logica 0.1.0');
  assert.match(note(ours, 'Firmware'), /Logica's own firmware, not FNIRSI's/);
  assert.match(note(identityFacts(dla), 'Firmware'), /FNIRSI's own firmware/);
  assert.equal(note(identityFacts({ id: 'v', driver: 'vla', model: 'V', firmware: '1.0', channels: 8 }), 'Firmware'), undefined);
});

test('the longest stream says how long it lasts at the slowest and the fastest rate offered', () => {
  const caps = { ...dlaCaps, ratesHz: [50e6, 250e6, 1e9], maxSamples: 2 ** 40 - 1 };
  const facts = abilityFacts(dla, caps, rate);
  assert.equal(value(facts, 'Sample rate'), '50 MS/s to 1000 MS/s');
  assert.equal(note(facts, 'Longest stream'), 'That is 6 h 6 min at 50 MS/s, the slowest rate offered, and 18 min at 1000 MS/s.');
  assert.equal(note(abilityFacts(dla, { ...caps, ratesHz: [50e6] }, rate), 'Longest stream'), 'That is 6 h 6 min at 50 MS/s.');
  assert.match(note(abilityFacts(dla, { ...caps, maxSamples: 2 ** 35, ratesHz: [1e3, 1e9] }, rate), 'Longest stream'), /^That is 398 days at 0\.001 MS/);
  assert.match(note(abilityFacts(dla, { ...caps, ratesHz: [1e3, 1e9] }, rate), 'Longest stream'), /^That is 35 years at 0\.001 MS\/s/);
});

test('copied text leaves the serial number out, the window shows it', () => {
  const info = { ...dla, serial: '0011906183' };
  assert.equal(identityFacts(info).find((f) => f.label === 'Serial number').value, '0011906183');
  const text = aboutText(info, dlaCaps, rate);
  assert.doesNotMatch(text, /AABBCCDD/);
  assert.match(text, /Serial number: Reported, left out of copied text/);
  assert.match(aboutText({ ...dla, serial: '0123456789' }, dlaCaps, rate), /Serial number: 0123456789/);
});

test('an output that went off by itself is named, with why', () => {
  assert.match(wentOffText([0]), /^Output 0 is off without being switched off here\..*sleeps.*Nothing switches them on again/);
  assert.match(wentOffText([0, 2]), /^Outputs 0, 2 are off/);
});
