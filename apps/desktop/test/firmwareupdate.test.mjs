// The firmware update dialog's wording and progress.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { doneText, fate, fileName, fraction, goLabel, mayGo, size, writes } from '../src/renderer/src/firmwareupdate.ts';

const app = { name: 'MCU application', label: 'APP_DLA32_V1.1_260520.bin', bytes: 48792, installed: false };
const fpga = { name: 'FPGA image', label: 'FPGA_DLA32_V1.0.4_260519.bin', bytes: 757828, installed: true };

test('sizes are written for people', () => {
  assert.equal(size(900), '900 bytes');
  assert.equal(size(48792), '48 KB');
  assert.equal(size(757828), '740 KB');
  assert.equal(size(3 * 1024 * 1024), '3.0 MB');
});

test('the table and the button say what happens to each image', () => {
  assert.equal(fate(app), 'Will be written');
  assert.equal(fate(fpga), 'Already in the analyser, not written again');
  const plan = { state: '', parts: [app, fpga], notes: [] };
  assert.equal(writes(plan), true);
  assert.equal(goLabel(plan), 'Update the firmware');
  const nothing = { state: '', parts: [{ ...app, installed: true }, fpga], notes: [] };
  assert.equal(writes(nothing), false);
  assert.equal(goLabel(nothing), 'Start the firmware');
});

test('firmware that never ran on the model waits for the tick, any other does not', () => {
  const plan = { state: '', parts: [app, fpga], notes: [] };
  assert.equal(mayGo(plan, false), true);
  assert.equal(mayGo({ ...plan, confirm: null }, false), true);
  const asks = { ...plan, confirm: { warning: 'It has never run on this model.', tick: 'I understand.' } };
  assert.equal(mayGo(asks, false), false);
  assert.equal(mayGo(asks, true), true);
});

test('progress is a fraction that stays between nothing and all', () => {
  assert.equal(fraction(null), 0);
  assert.equal(fraction({ step: 'Writing', done: 250, total: 1000 }), 0.25);
  assert.equal(fraction({ step: 'Writing', done: 2000, total: 1000 }), 1);
  assert.equal(fraction({ step: 'Writing', done: -5, total: 1000 }), 0);
  // nothing to write: it only starts the firmware
  assert.equal(fraction({ step: 'Starting the firmware', done: 0, total: 0 }), 1);
});

test('the end says what was done and what the analyser does next', () => {
  assert.equal(
    doneText('FNIRSI DLA-16/32 Plus', 'wrote the MCU application (APP.bin), started the firmware'),
    'Logica wrote the MCU application (APP.bin), started the firmware. The FNIRSI DLA-16/32 Plus restarts and is listed again as soon as it answers.',
  );
  assert.equal(doneText('Pretend analyser', ''), 'The Pretend analyser restarts with its firmware.');
});

test('a path is shown as its file name', () => {
  assert.equal(fileName('C:\\fw\\DLA32.bin'), 'DLA32.bin');
  assert.equal(fileName('/home/me/fw/DLA32.bin'), 'DLA32.bin');
  assert.equal(fileName('DLA32.bin'), 'DLA32.bin');
});
