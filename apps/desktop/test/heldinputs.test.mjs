import test from 'node:test';
import assert from 'node:assert/strict';
import { afterReloadText, beforeReloadText, chipName, heldText } from '../src/renderer/src/heldinputs.ts';

const name = (ch) => `CH${ch}`;

test('held inputs are named with why, what to do first and the limit of the look', () => {
  assert.match(heldText([3], name), /^CH3 is held HIGH:/);
  const two = heldText([1, 2, 5], name);
  assert.match(two, /^CH1, CH2 and CH5 are held HIGH:/);
  assert.match(two, /Take the wire off or set it LOW first/);
  assert.match(two, /above 9 V/);
});

test('before a reload the window says what it switches off and that it stays off', () => {
  assert.match(beforeReloadText([1], name, true), /switches the PWM outputs off, and they stay off until you/);
  assert.match(beforeReloadText([1], name, false), /switches every PWM output off/);
  assert.match(beforeReloadText([1], name, false), /set it LOW first/);
  assert.match(beforeReloadText([1], name, false), /may stay held\./);
});

test('after a reload the window says what is free and what is not', () => {
  assert.equal(afterReloadText([1, 2], [], name), 'Looked again: CH1 and CH2 are free.');
  assert.match(afterReloadText([1, 2], [2], name), /^Looked again: CH1 is free\. CH2 is still held HIGH\./);
  assert.match(afterReloadText([2], [2], name), /^Looked again: CH2 is still held HIGH\./);
});

test("a channel's button is named with its number and name, and says when it is held", () => {
  assert.equal(chipName(8, 'CH8', true), '8 CH8, held HIGH');
  assert.equal(chipName(8, 'CH8', false), '8 CH8');
});
