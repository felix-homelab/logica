import test from 'node:test';
import assert from 'node:assert/strict';
import { parseHex } from '../src/renderer/src/colourhex.ts';

test('a colour is read with or without the hash, short or long, in either case', () => {
  assert.equal(parseHex('#33aaff'), '#33aaff');
  assert.equal(parseHex('33AAFF'), '#33aaff');
  assert.equal(parseHex(' #3af '), '#33aaff');
  assert.equal(parseHex('3AF'), '#33aaff');
});

test('what is not a colour is refused', () => {
  for (const bad of ['', 'teal', '#12', '#12345', '#1234567', '#gggggg', 'rgb(1,2,3)', '#33aaff80']) assert.equal(parseHex(bad), null, bad);
});
